//! The wgpu compositor.
//!
//! Executes a [`FramePlan`](filmcraft_render::plan::FramePlan) on the GPU: every layer's source is
//! uploaded as textures (Y/Cb/Cr planes stay YUV — conversion to linear RGB happens per pixel in
//! the shader), drawn as a transformed quad with premultiplied "over" blending into a Rgba16Float
//! accumulator, then resolved over black into an sRGB `Rgba8UnormSrgb` texture that the UI
//! registers as a native texture. Uploads are cached by pixel-buffer identity, so a paused frame or
//! a still costs nothing.
//!
//! Every blend mode of [`filmcraft_render::Blend`] runs here. Normal and Dissolve (whose per-pixel
//! pattern is the CPU's 64-bit hash, reproduced in WGSL) use fixed-function "over" blending. The
//! other 25 modes need the colour under the layer: before such a layer is drawn, the accumulator
//! region under its quad is copied into a backdrop texture, and the fragment shader composites
//! with the CPU reference's math (`filmcraft_render::blend::composite`: sRGB-encoded straight
//! colour, W3C formulas, back to linear) and writes the result. Only those layers pay the copy.
//!
//! A layer carrying standard effects ([`filmcraft_render::plan::LayerFx`]) goes through the
//! effect stage ([`fx`]) first: its source is drawn into an `Rgba32Float` working image, the
//! effects run as compute passes in WGSL with the CPU reference's math
//! (`filmcraft_render::gpufx::FxOp::apply`), and the result is drawn like any RGBA layer. Layers
//! without effects take the single draw above.
//!
//! Layers that need converting before upload (linear f32 RGBA from CPU-rendered layers, 16-bit
//! YUV such as ProRes) are converted to half floats by [`prepare`], which frame workers run off the
//! UI thread; [`GpuCompositor::composite_prepared`] then only copies bytes into textures.
//!
//! The CPU plan executor (`filmcraft_render::plan::execute_cpu`) is the oracle; tests compare.

#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable))]

use std::collections::HashMap;
use std::sync::Arc;

use rayon::prelude::*;

use filmcraft_color::{Matrix, Range, Transfer};
use filmcraft_frame::{Chroma, PixelData, VideoFrame};
use filmcraft_render::Blend;
use filmcraft_render::plan::{DeviceCaps, FramePlan, PlanLayer, PlanStep};

pub mod adapter;
pub mod export_renderer;
pub mod fx;
pub mod lut;
pub mod mask;
mod nv12;
mod transition;
pub use export_renderer::ExportRenderer;
pub use lut::GpuLut;
pub use mask::GpuMask;

/// Output texture format: gamma-encoded RGBA8 (what egui expects of native textures); the resolve
/// shader applies the sRGB encoding.
pub const OUTPUT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const ACCUM_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

const SCOPE_MAX_SIDE: u32 = 240;
const SCOPE_IDLE: u8 = 0;
const SCOPE_PENDING: u8 = 1;
const SCOPE_READY: u8 = 2;
const SCOPE_ERR: u8 = 3;
pub(crate) const READBACK_RING_LEN: usize = nv12::NV12_RING_LEN;

/// Output format requested from [`GpuCompositor::submit_export_prepared`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportReadbackMode {
    /// Linear premultiplied RGBA f32 (from `Rgba16Float` accumulator).
    RgbaF32,
    /// Resolved sRGB RGBA8 over black (`Rgba8Unorm`).
    Rgba8,
    /// Resolved sRGB over black, converted on GPU to BT.709 limited-range NV12.
    Nv12,
}

/// An in-flight GPU export frame whose commands were submitted and whose staging buffer is
/// asynchronously mapping. Pass to [`GpuCompositor::collect_export`] to complete readback.
pub struct InFlightExport {
    kind: InFlightKind,
}

enum InFlightKind {
    AccumF16 { slot: usize, w: u32, h: u32, row: u32, rx: std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>> },
    Rgba8 { slot: usize, w: u32, h: u32, row: u32, rx: std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>> },
    Nv12 { w: u32, h: u32, ticket: nv12::Nv12InFlight },
}

/// Completed export frame read back from the GPU.
pub enum ExportOutput {
    RgbaF32(u32, u32, Vec<f32>),
    Rgba8(u32, u32, Vec<u8>),
    Nv12(u32, u32, Vec<u8>),
}

struct ScopeReadbackSlot {
    buf: wgpu::Buffer,
    row: u32,
    w: u32,
    h: u32,
    mapped_bytes: u64,
    tag: u64,
    ready: Arc<std::sync::atomic::AtomicU8>,
}

#[derive(Clone)]
pub(crate) struct Uploaded {
    /// Y, Cb, Cr (or the RGBA texture) and the alpha plane (the dummy texture when there is none).
    views: [wgpu::TextureView; 4],
    textures: Arc<Vec<(wgpu::Texture, wgpu::TextureView, u32, u32, wgpu::TextureFormat)>>,
    kind: u32,
    code_scale: f32,
    /// Multiplier from the alpha texture's sample to alpha 0..1; 0 when the frame has no alpha plane.
    alpha_scale: f32,
    chroma: (u32, u32),
    last_used: u64,
    /// The uploaded pixel buffers, kept alive while cached: the cache key is the buffer address,
    /// and a freed buffer's address can be reused by a different frame (stale texture).
    _pixels: PixelData,
}

pub(crate) type SharedUploads = Arc<std::sync::Mutex<(u64, HashMap<(usize, u32, u32), Uploaded>)>>;

pub struct GpuCompositor {
    device: wgpu::Device,
    queue: wgpu::Queue,
    layer_pipeline: wgpu::RenderPipeline,
    /// Blend modes that read the destination: `fs_blend`, no fixed-function blending.
    blend_pipeline: wgpu::RenderPipeline,
    final_pipeline: wgpu::RenderPipeline,
    scope_pipeline: wgpu::RenderPipeline,
    layer_bgl: wgpu::BindGroupLayout,
    blend_bgl: wgpu::BindGroupLayout,
    final_bgl: wgpu::BindGroupLayout,
    final_color_buf: wgpu::Buffer,
    final_color_custom: bool,
    #[allow(dead_code)]
    export_pipeline: wgpu::RenderPipeline,
    #[allow(dead_code)]
    export_bgl: wgpu::BindGroupLayout,
    #[allow(dead_code)]
    srgb_lut_buf: wgpu::Buffer,
    accum: Option<(wgpu::Texture, wgpu::TextureView, (u32, u32))>,
    accum_gen: u64,
    final_bg: Option<(wgpu::BindGroup, u64)>,
    /// Copy of the accumulator under a blend-mode layer (allocated on first use).
    backdrop: Option<(wgpu::Texture, wgpu::TextureView, (u32, u32))>,
    output: Option<(wgpu::Texture, wgpu::TextureView, (u32, u32))>,
    output_gen: u64,
    scope_target: Option<(wgpu::Texture, wgpu::TextureView, (u32, u32))>,
    scope_slots: [Option<ScopeReadbackSlot>; 2],
    scope_latest: Option<(u64, u32, u32, Arc<Vec<u8>>)>,
    pending_scope_tag: Option<u64>,
    scope_recorded_slot: Option<(usize, u64)>,
    readback_slots: Vec<Option<(wgpu::Buffer, u64)>>,
    readback_cursor: usize,
    uploads: HashMap<(usize, u32, u32), Uploaded>,
    shared_uploads: Option<SharedUploads>,
    texture_pool: Vec<(wgpu::Texture, wgpu::TextureView, u32, u32, wgpu::TextureFormat)>,
    uniform_buffers: Vec<wgpu::Buffer>,
    uniform_buffer_idx: usize,
    clock: u64,
    dummy: wgpu::TextureView,
    /// The effect stage (None on devices without compute shaders or storage textures: layers
    /// with effects are then rendered on the CPU here).
    fx: Option<fx::FxStage>,
    transition: transition::PushStage,
    /// GPU RGBA8 -> NV12 stage, created on first use (None until then or when the device rejects it).
    nv12: Option<nv12::Nv12Stage>,
    nv12_unavailable: bool,
    transition_inputs: [Option<(wgpu::Texture, wgpu::TextureView, (u32, u32))>; 2],
    pub gpu_transitions: u64,
    pub cpu_transitions: u64,
    /// Adjustment layers ([`PlanStep::Adjust`]) run by the effect stage, and frames with one that
    /// were composited on the CPU here instead: a plan made for another device ([`Self::caps`]), or
    /// the effect stage declining it. Planning with this device's caps keeps the second at zero.
    pub gpu_adjustments: u64,
    pub cpu_adjustments: u64,
    /// Total bytes uploaded (stats).
    pub uploaded_bytes: u64,
    /// Textures reused from recycling pool instead of newly allocated.
    pub textures_reused: u64,
    max_local_uploads: usize,
    max_texture_pool: usize,
    /// 16-bit Y'CbCr planes upload as they are (`R16Unorm`, [`OPTIONAL_FEATURES`]) instead of
    /// being converted to half floats first.
    raw16: bool,
}

/// Device features the compositor uses when the adapter has them; request them with
/// [`optional_features`]. `TEXTURE_FORMAT_16BIT_NORM`: 10- and 12-bit Y'CbCr planes upload as
/// their 16-bit codes, with no per-sample conversion on the CPU.
pub const OPTIONAL_FEATURES: wgpu::Features = wgpu::Features::TEXTURE_FORMAT_16BIT_NORM;

/// The [`OPTIONAL_FEATURES`] `adapter` has, for its `DeviceDescriptor::required_features`.
pub fn optional_features(adapter: &wgpu::Adapter) -> wgpu::Features {
    adapter.features() & OPTIONAL_FEATURES
}

impl GpuCompositor {
    /// Idle textures kept in the recycling pool.
    pub fn texture_pool_len(&self) -> usize {
        self.texture_pool.len()
    }

    /// Number of uniform buffers allocated and pooled.
    pub fn uniform_buffers_len(&self) -> usize {
        self.uniform_buffers.len()
    }
}

fn tex_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

/// f32 → IEEE half (round to nearest even), no dependency needed.
pub fn f32_to_f16(v: f32) -> u16 {
    let x = v.to_bits();
    let sign = ((x >> 16) & 0x8000) as u16;
    let exp = ((x >> 23) & 0xff) as i32;
    let mant = x & 0x7f_ffff;
    if exp == 0xff {
        return sign | 0x7c00 | if mant != 0 { 0x200 } else { 0 };
    }
    let e = exp - 127 + 15;
    if e >= 0x1f {
        return sign | 0x7c00;
    }
    if e <= 0 {
        if e < -10 {
            return sign;
        }
        let m = (mant | 0x80_0000) >> (1 - e);
        let round = (m >> 12) & 1;
        return sign | (((m >> 13) + round) as u16);
    }
    let m = mant >> 13;
    let round_bits = mant & 0x1fff;
    let mut h = (sign as u32) | ((e as u32) << 10) | m;
    if round_bits > 0x1000 || (round_bits == 0x1000 && (m & 1) == 1) {
        h += 1;
    }
    h as u16
}

/// IEEE half → f32 (the inverse of [`f32_to_f16`]), for reading `Rgba16Float` textures back.
pub fn f16_to_f32(h: u16) -> f32 {
    let sign = ((h & 0x8000) as u32) << 16;
    let exp = ((h >> 10) & 0x1f) as u32;
    let mant = (h & 0x03ff) as u32;
    let bits = match exp {
        0 => {
            if mant == 0 {
                sign
            } else {
                // Half subnormal: value = mant × 2⁻²⁴ = (1 + frac) × 2^(b−24) with b the mantissa's
                // highest set bit — renormalise into an f32.
                let b = 31 - mant.leading_zeros();
                let frac = (mant ^ (1 << b)) << (23 - b);
                sign | ((103 + b) << 23) | frac
            }
        }
        0x1f => sign | 0x7f80_0000 | (mant << 13),
        _ => sign | ((exp + 112) << 23) | (mant << 13),
    };
    f32::from_bits(bits)
}

/// [`f16_to_f32`] with a branch-light path for normal numbers and zeros (the bulk of read-back
/// data); subnormals, infinities and NaNs take the general path. Same result for every input.
#[inline(always)]
pub fn f16_to_f32_fast(h: u16) -> f32 {
    let u = u32::from(h);
    let sign = (u & 0x8000) << 16;
    let abs = u & 0x7fff;
    if (0x0400..0x7c00).contains(&abs) {
        // rebias the exponent (127 - 15 = 112) and widen the mantissa
        f32::from_bits(sign | ((abs + (112 << 10)) << 13))
    } else if abs == 0 {
        f32::from_bits(sign)
    } else {
        f16_to_f32(h)
    }
}

/// Half-float texel data for one frame (one byte vector per plane), converted off the UI thread.
/// 8-bit frames need no conversion and have none.
#[derive(Clone, Debug, Default)]
pub struct Prepared {
    planes: Vec<Arc<Vec<u8>>>,
}

impl Prepared {
    pub fn bytes(&self) -> usize {
        self.planes.iter().map(|p| p.len()).sum()
    }
}

impl Drop for Prepared {
    fn drop(&mut self) {
        for p in self.planes.drain(..) {
            filmcraft_frame::pool::give_u8(p);
        }
    }
}

/// [`Prepared`] data for every layer of a plan (index-aligned with its layers), or for the
/// fallback image of a [`FramePlan::Image`].
#[derive(Clone, Debug, Default)]
pub struct PreparedPlan {
    layers: Vec<Option<Prepared>>,
    image: Option<Prepared>,
    children: Vec<PreparedPlan>,
}

impl PreparedPlan {
    pub fn bytes(&self) -> usize {
        self.layers.iter().flatten().chain(&self.image).map(Prepared::bytes).sum::<usize>() + self.children.iter().map(Self::bytes).sum::<usize>()
    }
}

/// Values per parallel chunk when converting.
const CHUNK: usize = 1 << 15;

fn f32_to_f16_bytes(v: &[f32]) -> Arc<Vec<u8>> {
    let mut out = filmcraft_frame::pool::take_u8_overwritten(v.len() * 2);
    out.par_chunks_mut(CHUNK * 2).zip(v.par_chunks(CHUNK)).for_each(|(o, s)| {
        for (o, x) in o.as_chunks_mut::<2>().0.iter_mut().zip(s) {
            o.copy_from_slice(&f32_to_f16(*x).to_le_bytes());
        }
    });
    Arc::new(out)
}

/// Half floats of `code / 2^bits` for every 16-bit code (built once per bit depth).
fn code_table(bits: u32) -> &'static [[u8; 2]] {
    static TABLES: [std::sync::OnceLock<Vec<[u8; 2]>>; 17] = [const { std::sync::OnceLock::new() }; 17];
    let bits = bits.min(16);
    TABLES[bits as usize].get_or_init(|| {
        let scale = (1u32 << bits) as f32;
        (0..=u16::MAX as u32).map(|c| f32_to_f16(c as f32 / scale).to_le_bytes()).collect()
    })
}

/// `code / 2^bits` as half floats, through a per-code table (same values as converting each sample).
fn codes_to_f16_bytes(v: &[u16], bits: u32) -> Arc<Vec<u8>> {
    let table = code_table(bits);
    let mut out = filmcraft_frame::pool::take_u8_overwritten(v.len() * 2);
    out.par_chunks_mut(CHUNK * 2).zip(v.par_chunks(CHUNK)).for_each(|(o, s)| {
        for (o, c) in o.as_chunks_mut::<2>().0.iter_mut().zip(s) {
            o.copy_from_slice(&table[*c as usize]);
        }
    });
    Arc::new(out)
}

/// Convert a frame's texels for upload (None when it uploads as it is).
pub fn prepare_frame(f: &VideoFrame) -> Option<Prepared> {
    match &f.data {
        PixelData::RgbaF32(d) => Some(Prepared { planes: vec![f32_to_f16_bytes(d)] }),
        PixelData::Yuv16 { planes, bits, alpha, .. } => {
            Some(Prepared { planes: planes.iter().chain(alpha.as_ref()).map(|p| codes_to_f16_bytes(p, *bits)).collect() })
        }
        PixelData::Rgba8(_) | PixelData::Yuv8 { .. } => None,
    }
}

/// Convert every layer of a plan for upload. Thread-safe and GPU-free: run it on a worker.
pub fn prepare(plan: &FramePlan) -> PreparedPlan {
    prepare_with(plan, false)
}

/// [`prepare`] for a compositor that uploads 16-bit planes as they are
/// ([`GpuCompositor::uploads_raw_16bit`]): those are left unconverted. A mismatch is harmless:
/// a converted plane uploads as half floats on any device, an unconverted one is converted at
/// upload where the device has no 16-bit normalized textures.
pub fn prepare_with(plan: &FramePlan, raw16: bool) -> PreparedPlan {
    let prepare_layers = |layers: &[PlanLayer]| prepare_layers(layers, raw16);
    match plan {
        FramePlan::Layers { layers, .. } => prepare_layers(layers),
        FramePlan::Image(img) => PreparedPlan { image: Some(Prepared { planes: vec![f32_to_f16_bytes(&img.px)] }), ..Default::default() },
        FramePlan::Composite { steps, .. } => PreparedPlan {
            children: steps
                .iter()
                .flat_map(|s| match s {
                    PlanStep::Layers(layers) => vec![prepare_layers(layers)],
                    PlanStep::Transition { inputs, .. } => inputs.iter().map(|ls| prepare_layers(ls)).collect(),
                    PlanStep::Adjust { .. } | PlanStep::Display(_) => Vec::new(),
                })
                .collect(),
            ..Default::default()
        },
    }
}

fn prepare_layers(layers: &[PlanLayer], raw16: bool) -> PreparedPlan {
    let prepare = |f: &VideoFrame| if raw16 && matches!(f.data, PixelData::Yuv16 { .. }) { None } else { prepare_frame(f) };
    PreparedPlan { layers: layers.iter().map(|l| prepare(&l.frame)).collect(), ..Default::default() }
}

/// Export resolve pass: converts the `Rgba16Float` accumulator to `Rgba8Unorm` over black through
/// [`filmcraft_color::linear_to_srgb_u8_table`] (4096 entries, index `clamp(v, 0.0, 1.0) * 4095.0 + 0.5`,
/// `NaN` -> `0`), matching [`filmcraft_render::Image::over_black_rgba8`].
const EXPORT_RESOLVE_WGSL: &str = "
@group(0) @binding(0) var accum: texture_2d<f32>;
@group(0) @binding(1) var<uniform> srgb_lut: array<vec4<u32>, 256>;

@vertex
fn vs_full(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let x = f32((vi << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(vi & 2u) * 2.0 - 1.0;
    return vec4(x, y, 0.0, 1.0);
}

fn srgb_lut_channel(v: f32) -> f32 {
    let bits = bitcast<u32>(v);
    var idx = 0u;
    if bits > 0u && bits <= 0x7f800000u {
        if bits >= 0x3f800000u {
            idx = 4095u;
        } else {
            idx = u32(v * 4095.0 + 0.5);
        }
    }
    let word = srgb_lut[idx >> 4u][(idx >> 2u) & 3u];
    let code = (word >> ((idx & 3u) * 8u)) & 0xffu;
    return f32(code) / 255.0;
}

@fragment
fn fs_export(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let c = textureLoad(accum, vec2<i32>(pos.xy), 0).rgb;
    return vec4(srgb_lut_channel(c.r), srgb_lut_channel(c.g), srgb_lut_channel(c.b), 1.0);
}
";

const MAX_SHARED_UPLOADS: usize = 32;
const MAX_LOCAL_UPLOADS: usize = 32;
const MAX_TEXTURE_POOL: usize = 48;

impl GpuCompositor {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("filmcraft-composite"),
            source: wgpu::ShaderSource::Wgsl(include_str!("composite.wgsl").into()),
        });
        let export_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("filmcraft-export-resolve"),
            source: wgpu::ShaderSource::Wgsl(EXPORT_RESOLVE_WGSL.into()),
        });
        let layer_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("layer"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                tex_entry(1),
                tex_entry(2),
                tex_entry(3),
                tex_entry(5),
            ],
        });
        let blend_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("blend-layer"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                tex_entry(1),
                tex_entry(2),
                tex_entry(3),
                tex_entry(4),
                tex_entry(5),
            ],
        });
        let final_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("final"),
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, ..tex_entry(0) },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
            ],
        });
        let final_color_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("final-color"),
            size: 64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&final_color_buf, 0, &[0u8; 64]);
        let export_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("export-resolve"),
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, ..tex_entry(0) },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
            ],
        });
        let srgb_lut_table = filmcraft_color::linear_to_srgb_u8_table();
        let srgb_lut_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("export-srgb-lut"),
            size: srgb_lut_table.len() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&srgb_lut_buf, 0, srgb_lut_table);
        let pl =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("layer"), bind_group_layouts: &[Some(&layer_bgl)], immediate_size: 0 });
        let layer_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("layer"),
            layout: Some(&pl),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: ACCUM_FORMAT,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let bpl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("blend-layer"),
            bind_group_layouts: &[Some(&blend_bgl)],
            immediate_size: 0,
        });
        let blend_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("blend-layer"),
            layout: Some(&bpl),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_blend"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: ACCUM_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let fpl =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("final"), bind_group_layouts: &[Some(&final_bgl)], immediate_size: 0 });
        let final_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("final"),
            layout: Some(&fpl),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_full"), compilation_options: Default::default(), buffers: &[] },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_full"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: OUTPUT_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let scope_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("scope-downsample"),
            layout: Some(&fpl),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_scope"), compilation_options: Default::default(), buffers: &[] },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_scope"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: OUTPUT_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let epl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("export-resolve"),
            bind_group_layouts: &[Some(&export_bgl)],
            immediate_size: 0,
        });
        let export_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("export-resolve"),
            layout: Some(&epl),
            vertex: wgpu::VertexState { module: &export_shader, entry_point: Some("vs_full"), compilation_options: Default::default(), buffers: &[] },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &export_shader,
                entry_point: Some("fs_export"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: OUTPUT_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let dummy_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("dummy"),
            size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let dummy = dummy_tex.create_view(&Default::default());
        // The effect stage's pipelines can still be invalid on a device that passes the limits
        // check (Rgba32Float is not renderable everywhere, e.g. software Vulkan/GL). Validation
        // errors would panic, so they are captured: without the stage, effects render on the CPU.
        let fx = fx::FxStage::supported(device)
            .then(|| {
                let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
                let stage = fx::FxStage::new(device, queue, &shader, &layer_bgl);
                match poll_now(scope.pop()) {
                    Some(None) => Some(stage),
                    Some(Some(e)) => {
                        log::warn!("GPU effects unavailable on this device, rendering them on the CPU: {e}");
                        None
                    }
                    None => None,
                }
            })
            .flatten();
        Self {
            device: device.clone(),
            queue: queue.clone(),
            layer_pipeline,
            blend_pipeline,
            final_pipeline,
            scope_pipeline,
            layer_bgl,
            blend_bgl,
            final_bgl,
            final_color_buf,
            final_color_custom: false,
            export_pipeline,
            export_bgl,
            srgb_lut_buf,
            accum: None,
            accum_gen: 0,
            final_bg: None,
            backdrop: None,
            output: None,
            output_gen: 0,
            scope_target: None,
            scope_slots: [None, None],
            scope_latest: None,
            pending_scope_tag: None,
            scope_recorded_slot: None,
            readback_slots: (0..READBACK_RING_LEN).map(|_| None).collect(),
            readback_cursor: 0,
            uploads: HashMap::new(),
            shared_uploads: None,
            texture_pool: Vec::new(),
            uniform_buffers: Vec::new(),
            uniform_buffer_idx: 0,
            clock: 0,
            dummy,
            fx,
            transition: transition::PushStage::new(device),
            nv12: None,
            nv12_unavailable: false,
            transition_inputs: [None, None],
            gpu_transitions: 0,
            cpu_transitions: 0,
            gpu_adjustments: 0,
            cpu_adjustments: 0,
            uploaded_bytes: 0,
            textures_reused: 0,
            max_local_uploads: MAX_LOCAL_UPLOADS,
            max_texture_pool: MAX_TEXTURE_POOL,
            raw16: device.features().contains(wgpu::Features::TEXTURE_FORMAT_16BIT_NORM),
        }
    }

    pub fn with_export_limits(mut self) -> Self {
        self.max_local_uploads = 8;
        self.max_texture_pool = 12;
        self
    }

    pub(crate) fn with_shared_uploads(mut self, shared: SharedUploads) -> Self {
        self.shared_uploads = Some(shared);
        self
    }

    pub(crate) fn clear_uploads(&mut self) {
        self.uploads.clear();
    }

    /// Whether 16-bit Y'CbCr planes upload as they are (the device has 16-bit normalized
    /// textures): pass it to [`prepare_with`].
    pub fn uploads_raw_16bit(&self) -> bool {
        self.raw16
    }
    fn target(
        device: &wgpu::Device,
        slot: &mut Option<(wgpu::Texture, wgpu::TextureView, (u32, u32))>,
        w: u32,
        h: u32,
        format: wgpu::TextureFormat,
        extra: wgpu::TextureUsages,
    ) -> wgpu::TextureView {
        if let Some(s) = slot.as_ref().filter(|s| s.2 == (w, h)) {
            return s.1.clone();
        }
        let t = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("filmcraft-target"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | extra,
            view_formats: &[],
        });
        let v = t.create_view(&Default::default());
        *slot = Some((t, v.clone(), (w, h)));
        v
    }

    fn plane_texture(&mut self, w: u32, h: u32, format: wgpu::TextureFormat, bytes: &[u8], bpp: u32) -> (wgpu::Texture, wgpu::TextureView) {
        let (t, v) = if let Some(pos) = self.texture_pool.iter().position(|(_, _, pw, ph, pf)| *pw == w && *ph == h && *pf == format) {
            self.textures_reused += 1;
            let (t, v, _, _, _) = self.texture_pool.swap_remove(pos);
            (t, v)
        } else {
            let t = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("filmcraft-plane"),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let v = t.create_view(&Default::default());
            (t, v)
        };
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &t, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            bytes,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * bpp), rows_per_image: Some(h) },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        self.uploaded_bytes += bytes.len() as u64;
        (t, v)
    }

    /// Upload (or reuse) the textures of a frame, using `prep` when it was converted beforehand.
    fn upload(&mut self, f: &VideoFrame, prep: Option<&Prepared>) -> (usize, u32, u32) {
        let id = match &f.data {
            PixelData::Rgba8(d) => Arc::as_ptr(d) as *const u8 as usize,
            PixelData::RgbaF32(d) => Arc::as_ptr(d) as *const u8 as usize,
            PixelData::Yuv8 { planes, .. } => Arc::as_ptr(&planes[0]) as *const u8 as usize,
            PixelData::Yuv16 { planes, .. } => Arc::as_ptr(&planes[0]) as *const u8 as usize,
        };
        let key = (id, f.width, f.height);
        self.clock += 1;
        if let Some(u) = self.uploads.get_mut(&key) {
            u.last_used = self.clock;
            return key;
        }
        let shared_hit = self.shared_uploads.as_ref().and_then(|shared| {
            let mut guard = shared.lock().ok()?;
            guard.0 += 1;
            let clk = guard.0;
            let u = guard.1.get_mut(&key)?;
            u.last_used = clk;
            let mut cloned = u.clone();
            cloned.last_used = self.clock;
            Some(cloned)
        });
        if let Some(cloned) = shared_hit {
            self.uploads.insert(key, cloned);
            self.trim_uploads();
            return key;
        }
        let (w, h) = (f.width, f.height);
        let d0 = self.dummy.clone();
        let dummy = || d0.clone();
        let up = match &f.data {
            PixelData::Rgba8(d) => {
                let (t, v) = self.plane_texture(w, h, wgpu::TextureFormat::Rgba8UnormSrgb, d, 4);
                let texs = Arc::new(vec![(t, v.clone(), w, h, wgpu::TextureFormat::Rgba8UnormSrgb)]);
                Uploaded {
                    views: [v, dummy(), dummy(), dummy()],
                    textures: texs,
                    kind: 0,
                    code_scale: 1.0,
                    alpha_scale: 0.0,
                    chroma: (w, h),
                    last_used: self.clock,
                    _pixels: f.data.clone(),
                }
            }
            PixelData::RgbaF32(d) => {
                let owned;
                let p = match prep {
                    Some(p) => p,
                    None => {
                        owned = Prepared { planes: vec![f32_to_f16_bytes(d)] };
                        &owned
                    }
                };
                let (t, v) = self.plane_texture(w, h, wgpu::TextureFormat::Rgba16Float, &p.planes[0], 8);
                let texs = Arc::new(vec![(t, v.clone(), w, h, wgpu::TextureFormat::Rgba16Float)]);
                Uploaded {
                    views: [v, dummy(), dummy(), dummy()],
                    textures: texs,
                    kind: 1,
                    code_scale: 1.0,
                    alpha_scale: 0.0,
                    chroma: (w, h),
                    last_used: self.clock,
                    _pixels: f.data.clone(),
                }
            }
            PixelData::Yuv8 { planes, chroma, alpha } => {
                let (sx, sy) = chroma.shifts();
                let (cw, ch) = (w.div_ceil(1 << sx), h.div_ceil(1 << sy));
                let (ty, vy) = self.plane_texture(w, h, wgpu::TextureFormat::R8Unorm, &planes[0], 1);
                let (tu, vu) = self.plane_texture(cw, ch, wgpu::TextureFormat::R8Unorm, &planes[1], 1);
                let (tv, vv) = self.plane_texture(cw, ch, wgpu::TextureFormat::R8Unorm, &planes[2], 1);
                let mut texs = vec![
                    (ty, vy.clone(), w, h, wgpu::TextureFormat::R8Unorm),
                    (tu, vu.clone(), cw, ch, wgpu::TextureFormat::R8Unorm),
                    (tv, vv.clone(), cw, ch, wgpu::TextureFormat::R8Unorm),
                ];
                let a = alpha.as_ref().map(|a| {
                    let (ta, va) = self.plane_texture(w, h, wgpu::TextureFormat::R8Unorm, a, 1);
                    texs.push((ta, va.clone(), w, h, wgpu::TextureFormat::R8Unorm));
                    va
                });
                let alpha_scale = if a.is_some() { 1.0 } else { 0.0 };
                Uploaded {
                    views: [vy, vu, vv, a.unwrap_or_else(dummy)],
                    textures: Arc::new(texs),
                    kind: 2,
                    code_scale: 255.0,
                    alpha_scale,
                    chroma: (cw, ch),
                    last_used: self.clock,
                    _pixels: f.data.clone(),
                }
            }
            PixelData::Yuv16 { planes, chroma, bits, alpha } => {
                let (sx, sy) = chroma.shifts();
                let (cw, ch) = (w.div_ceil(1 << sx), h.div_ceil(1 << sy));
                let scale = (1u32 << bits) as f32;
                // (full-resolution alpha plane: its codes span 0..2^bits - 1, hence its scale)
                let (texs, vy, vu, vv, a, code_scale, alpha_scale) = if prep.is_none() && self.raw16 {
                    // the codes as they are: R16Unorm samples are code / 65535
                    let (ty, vy) = self.plane_texture(w, h, wgpu::TextureFormat::R16Unorm, bytemuck::cast_slice(&planes[0]), 2);
                    let (tu, vu) = self.plane_texture(cw, ch, wgpu::TextureFormat::R16Unorm, bytemuck::cast_slice(&planes[1]), 2);
                    let (tv, vv) = self.plane_texture(cw, ch, wgpu::TextureFormat::R16Unorm, bytemuck::cast_slice(&planes[2]), 2);
                    let mut texs = vec![
                        (ty, vy.clone(), w, h, wgpu::TextureFormat::R16Unorm),
                        (tu, vu.clone(), cw, ch, wgpu::TextureFormat::R16Unorm),
                        (tv, vv.clone(), cw, ch, wgpu::TextureFormat::R16Unorm),
                    ];
                    let a = alpha.as_ref().map(|a| {
                        let (ta, va) = self.plane_texture(w, h, wgpu::TextureFormat::R16Unorm, bytemuck::cast_slice(a), 2);
                        texs.push((ta, va.clone(), w, h, wgpu::TextureFormat::R16Unorm));
                        va
                    });
                    let alpha_scale = if a.is_some() { 65535.0 / (scale - 1.0) } else { 0.0 };
                    (texs, vy, vu, vv, a, 65535.0, alpha_scale)
                } else {
                    let owned;
                    let p = match prep {
                        Some(p) => p,
                        None => {
                            owned = Prepared { planes: planes.iter().chain(alpha.as_ref()).map(|p| codes_to_f16_bytes(p, *bits)).collect() };
                            &owned
                        }
                    };
                    let (ty, vy) = self.plane_texture(w, h, wgpu::TextureFormat::R16Float, &p.planes[0], 2);
                    let (tu, vu) = self.plane_texture(cw, ch, wgpu::TextureFormat::R16Float, &p.planes[1], 2);
                    let (tv, vv) = self.plane_texture(cw, ch, wgpu::TextureFormat::R16Float, &p.planes[2], 2);
                    let mut texs = vec![
                        (ty, vy.clone(), w, h, wgpu::TextureFormat::R16Float),
                        (tu, vu.clone(), cw, ch, wgpu::TextureFormat::R16Float),
                        (tv, vv.clone(), cw, ch, wgpu::TextureFormat::R16Float),
                    ];
                    let a = alpha.as_ref().and_then(|_| p.planes.get(3)).map(|b| {
                        let (ta, va) = self.plane_texture(w, h, wgpu::TextureFormat::R16Float, b, 2);
                        texs.push((ta, va.clone(), w, h, wgpu::TextureFormat::R16Float));
                        va
                    });
                    let alpha_scale = if a.is_some() { scale / (scale - 1.0) } else { 0.0 };
                    (texs, vy, vu, vv, a, scale, alpha_scale)
                };
                let _ = Chroma::C420;
                Uploaded {
                    views: [vy, vu, vv, a.unwrap_or_else(dummy)],
                    textures: Arc::new(texs),
                    kind: 2,
                    code_scale,
                    alpha_scale,
                    chroma: (cw, ch),
                    last_used: self.clock,
                    _pixels: f.data.clone(),
                }
            }
        };
        if let Some(shared) = &self.shared_uploads
            && let Ok(mut guard) = shared.lock()
        {
            guard.0 += 1;
            let mut shared_up = up.clone();
            shared_up.last_used = guard.0;
            guard.1.insert(key, shared_up);
            let shared_limit = if self.max_local_uploads < MAX_LOCAL_UPLOADS { 16 } else { MAX_SHARED_UPLOADS };
            if guard.1.len() > shared_limit {
                let remove_n = guard.1.len() - shared_limit;
                let mut v: Vec<(u64, (usize, u32, u32))> = guard.1.iter().map(|(k, u)| (u.last_used, *k)).collect();
                v.sort_unstable();
                for (_, k) in v.into_iter().take(remove_n) {
                    guard.1.remove(&k);
                }
            }
        }
        self.uploads.insert(key, up);
        self.trim_uploads();
        key
    }

    fn trim_uploads(&mut self) {
        // keep the most recent uploads (enough for several stacked layers + playback lookahead)
        if self.uploads.len() > self.max_local_uploads {
            let mut v: Vec<(u64, (usize, u32, u32))> = self.uploads.iter().map(|(k, u)| (u.last_used, *k)).collect();
            v.sort_unstable();
            for (_, k) in v.into_iter().take(self.uploads.len() - self.max_local_uploads) {
                if let Some(u) = self.uploads.remove(&k)
                    && let Ok(texs) = Arc::try_unwrap(u.textures)
                {
                    for item in texs {
                        if self.texture_pool.len() < self.max_texture_pool {
                            self.texture_pool.push(item);
                        }
                    }
                }
            }
        }
    }

    /// Free all cached texture uploads and clear the shared upload table, releasing memory to the OS.
    pub fn trim_all_uploads(&mut self) {
        self.uploads.clear();
        self.texture_pool.clear();
        self.uniform_buffers.clear();
        self.uniform_buffer_idx = 0;
        if let Some(fx) = self.fx.as_mut() {
            fx.trim_uploads();
        }
        if let Some(shared) = &self.shared_uploads
            && let Ok(mut guard) = shared.lock()
        {
            guard.1.clear();
        }
    }

    /// The source description of an uploaded frame.
    fn src_info(&self, f: &VideoFrame, key: (usize, u32, u32)) -> Option<SrcInfo> {
        let up = self.uploads.get(&key)?;
        let code_levels = match &f.data {
            PixelData::Yuv8 { .. } => 256.0,
            PixelData::Yuv16 { bits, .. } => (*bits as f32).exp2(),
            _ => 1.0,
        };
        Some(SrcInfo {
            kind: up.kind,
            code_scale: up.code_scale,
            code_levels,
            alpha: up.alpha_scale,
            chroma: up.chroma,
            size: (f.width, f.height),
            color: f.color,
            input: None,
        })
    }

    /// The uniforms drawing `frame` onto `fx`'s working image: box-decimated, then turned.
    fn fx_source_uniforms(src: &SrcInfo, frame: &VideoFrame, fx: &filmcraft_render::plan::LayerFx) -> [f32; UNIFORM_FLOATS] {
        let n = fx.decimation.max(1) as f64;
        let m = filmcraft_geom::Affine::scale(1.0 / n, 1.0 / n).then_apply(&filmcraft_render::plan::quarter_turns(
            fx.turns,
            frame.width as f64,
            frame.height as f64,
        ));
        let mut su = Self::uniforms(src, &m, 1.0, Blend::Normal, (fx.size.0.max(1), fx.size.1.max(1)));
        // Effect sources use the working pixel center, avoiding interpolated vertex coordinates.
        su[26] = n as f32;
        su[27] = (fx.turns % 4) as f32;
        su
    }

    fn uniforms(src: &SrcInfo, m: &filmcraft_geom::Affine, opacity: f32, blend: Blend, out: (u32, u32)) -> [f32; UNIFORM_FLOATS] {
        let (kr, kb) = src.color.matrix.kr_kb();
        let bits_scale = src.code_levels / 256.0; // 2^(bits - 8), independent of texture encoding
        let (yo, ys, co, cs) = match (src.color.range, src.kind) {
            (Range::Limited, 2) => (16.0 * bits_scale, 219.0 * bits_scale, 128.0 * bits_scale, 224.0 * bits_scale),
            (Range::Full, 2) => (0.0, src.code_levels - 1.0, src.code_levels / 2.0, src.code_levels - 1.0),
            _ => (0.0, 1.0, 0.0, 1.0),
        };
        let transfer = match src.color.transfer {
            Transfer::Linear => 1.0,
            Transfer::Pq => 2.0,
            Transfer::Hlg => 3.0,
            _ => 0.0,
        };
        // source pixels per output pixel → supersampling taps
        let sx = (m.a * m.a + m.b * m.b).sqrt();
        let sy = (m.c * m.c + m.d * m.d).sqrt();
        let footprint = (1.0 / sx.min(sy).max(1e-6)) as f32;
        let taps = if footprint > 1.25 { footprint.ceil().min(4.0) } else { 1.0 };
        let _ = Matrix::Bt709;
        // colour management (q0..q5), stage by stage as `InputTransform::apply`
        let q = src.input.map_or([0.0; 24], |p| {
            let curve = match p.curve {
                filmcraft_color::GpuCurve::Sdr => 0.0,
                filmcraft_color::GpuCurve::Linear => 1.0,
                filmcraft_color::GpuCurve::Pq => 2.0,
                filmcraft_color::GpuCurve::Hlg => 3.0,
            };
            let (hl, hk) = p.hlg.unwrap_or(([0.0; 3], 0.0));
            let mx = p.matrix.unwrap_or([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
            let (sp, dp) = p.tone.unwrap_or((0.0, 0.0));
            let dl = p.desaturate.unwrap_or([0.0; 3]);
            let on = |b: bool| if b { 1.0 } else { 0.0 };
            #[rustfmt::skip]
            let q = [
                1.0, curve, hk, filmcraft_color::REFERENCE_WHITE_NITS as f32,
                hl[0], hl[1], hl[2], on(p.matrix.is_some()),
                mx[0][0], mx[0][1], mx[0][2], on(p.tone.is_some()),
                mx[1][0], mx[1][1], mx[1][2], sp,
                mx[2][0], mx[2][1], mx[2][2], dp,
                dl[0], dl[1], dl[2], on(p.desaturate.is_some()),
            ];
            q
        });
        let base = [
            m.a as f32,
            m.b as f32,
            m.c as f32,
            m.d as f32,
            m.e as f32,
            m.f as f32,
            out.0 as f32,
            out.1 as f32,
            src.size.0 as f32,
            src.size.1 as f32,
            src.chroma.0 as f32,
            src.chroma.1 as f32,
            opacity,
            src.kind as f32,
            taps,
            transfer,
            yo,
            ys,
            co,
            cs,
            kr,
            kb,
            src.code_scale,
            footprint.max(1.0),
            blend.index() as f32,
            src.alpha,
            0.0,
            0.0,
        ];
        let mut u = [0.0; UNIFORM_FLOATS];
        u[..28].copy_from_slice(&base);
        u[28..].copy_from_slice(&q);
        u
    }

    fn uniform_buffer(&mut self, u: &[f32; UNIFORM_FLOATS]) -> wgpu::Buffer {
        let mut bytes = [0u8; UNIFORM_FLOATS * 4];
        for (i, v) in u.iter().enumerate() {
            bytes[i * 4..(i + 1) * 4].copy_from_slice(&v.to_le_bytes());
        }
        let idx = self.uniform_buffer_idx;
        self.uniform_buffer_idx += 1;
        if idx >= self.uniform_buffers.len() {
            let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("layer-u"),
                size: bytes.len() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.uniform_buffers.push(buf);
        }
        let buf = self.uniform_buffers[idx].clone();
        self.queue.write_buffer(&buf, 0, &bytes);
        buf
    }

    /// Composite a plan; returns the output view (sRGB, over black) and its size.
    pub fn composite(&mut self, plan: &FramePlan) -> (wgpu::TextureView, (u32, u32)) {
        self.composite_prepared(plan, None)
    }

    /// [`composite`](Self::composite) with texel conversions already done by [`prepare`] (the
    /// result is identical; only the upload work on this thread differs).
    pub fn composite_prepared(&mut self, plan: &FramePlan, prep: Option<&PreparedPlan>) -> (wgpu::TextureView, (u32, u32)) {
        self.uniform_buffer_idx = 0;
        self.pending_scope_tag = None;
        self.render_plan(plan, prep, true, true)
    }

    /// Composite a plan and optionally schedule a non-blocking downsampled scope readback for `scope_tag`.
    pub fn composite_prepared_with_scope(&mut self, plan: &FramePlan, prep: Option<&PreparedPlan>, scope_tag: Option<u64>) -> (wgpu::TextureView, (u32, u32)) {
        let _ = self.poll_scope_frame();
        self.uniform_buffer_idx = 0;
        self.pending_scope_tag = scope_tag.filter(|&tag| !self.has_scope_tag(tag));
        let res = self.render_plan(plan, prep, true, true);
        self.pending_scope_tag = None;
        res
    }

    /// True if `tag` is already the latest completed scope frame or currently in flight on the GPU.
    pub fn has_scope_tag(&self, tag: u64) -> bool {
        if self.scope_latest.as_ref().is_some_and(|x| x.0 == tag) {
            return true;
        }
        self.scope_slots.iter().flatten().any(|s| s.tag == tag && s.ready.load(std::sync::atomic::Ordering::Acquire) != SCOPE_IDLE)
    }

    /// True if any asynchronous scope readback is currently in flight.
    pub fn scope_pending(&self) -> bool {
        self.scope_slots.iter().flatten().any(|s| s.ready.load(std::sync::atomic::Ordering::Acquire) == SCOPE_PENDING)
    }

    /// Poll completed GPU scope readbacks without blocking the UI thread, returning the latest completed
    /// `(tag, width, height, rgba8_pixels)` if available.
    pub fn poll_scope_frame(&mut self) -> Option<(u64, u32, u32, Arc<Vec<u8>>)> {
        use std::sync::atomic::Ordering;
        let _ = self.device.poll(wgpu::PollType::Poll);
        for slot in self.scope_slots.iter_mut().flatten() {
            let state = slot.ready.load(Ordering::Acquire);
            if state == SCOPE_READY {
                if let Ok(data) = slot.buf.slice(..slot.mapped_bytes).get_mapped_range() {
                    let row_bytes = (slot.w as usize).saturating_mul(4);
                    let mut out = Vec::with_capacity(row_bytes.saturating_mul(slot.h as usize));
                    for y in 0..slot.h {
                        let start = (y as usize).saturating_mul(slot.row as usize);
                        let end = start.saturating_add(row_bytes);
                        if let Some(row_slice) = data.get(start..end) {
                            out.extend_from_slice(row_slice);
                        }
                    }
                    drop(data);
                    slot.buf.unmap();
                    slot.ready.store(SCOPE_IDLE, Ordering::Release);
                    if !out.is_empty() {
                        self.scope_latest = Some((slot.tag, slot.w, slot.h, Arc::new(out)));
                    }
                } else {
                    slot.buf.unmap();
                    slot.ready.store(SCOPE_IDLE, Ordering::Release);
                }
            } else if state == SCOPE_ERR {
                slot.ready.store(SCOPE_IDLE, Ordering::Release);
            }
        }
        self.scope_latest.clone()
    }

    /// Capture a downsampled SDR scope image from the already-rendered accumulator when paused.
    pub fn capture_scope_now(&mut self, tag: u64) {
        let _ = self.poll_scope_frame();
        if self.has_scope_tag(tag) {
            return;
        }
        let Some((_, accum_view, (w, h))) = self.accum.as_ref() else {
            return;
        };
        let (w, h) = (*w, *h);
        let final_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scope-now"),
            layout: &self.final_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(accum_view) },
                wgpu::BindGroupEntry { binding: 1, resource: self.final_color_buf.as_entire_binding() },
            ],
        });
        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("filmcraft-scope-now") });
        self.pending_scope_tag = Some(tag);
        self.record_scope_capture(&mut enc, &final_bg, (w, h));
        self.pending_scope_tag = None;
        if self.scope_recorded_slot.is_some() {
            self.queue.submit([enc.finish()]);
            self.start_scope_map();
        }
    }

    fn record_scope_capture(&mut self, enc: &mut wgpu::CommandEncoder, final_bg: &wgpu::BindGroup, (w, h): (u32, u32)) {
        use std::sync::atomic::{AtomicU8, Ordering};
        let Some(tag) = self.pending_scope_tag else {
            return;
        };
        if self.has_scope_tag(tag) || self.scope_recorded_slot.is_some() {
            return;
        }
        let idle_idx = (0..self.scope_slots.len()).find(|&i| match &self.scope_slots[i] {
            None => true,
            Some(s) => s.ready.load(Ordering::Acquire) == SCOPE_IDLE,
        });
        let Some(idx) = idle_idx else {
            return;
        };
        let (w, h) = (w.max(1), h.max(1));
        let (sw, sh) = if w >= h {
            let sw = w.clamp(1, SCOPE_MAX_SIDE);
            let sh = ((u64::from(h) * u64::from(sw)) / u64::from(w)).max(1) as u32;
            (sw, sh)
        } else {
            let sh = h.clamp(1, SCOPE_MAX_SIDE);
            let sw = ((u64::from(w) * u64::from(sh)) / u64::from(h)).max(1) as u32;
            (sw, sh)
        };
        let scope_view = Self::target(&self.device, &mut self.scope_target, sw, sh, OUTPUT_FORMAT, wgpu::TextureUsages::COPY_SRC);
        let Some(scope_tex) = self.scope_target.as_ref().map(|t| t.0.clone()) else {
            return;
        };
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scope-downsample"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &scope_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.scope_pipeline);
            pass.set_bind_group(0, final_bg, &[]);
            pass.draw(0..3, 0..1);
        }
        let row = (sw.saturating_mul(4)).div_ceil(256).saturating_mul(256);
        let needed = u64::from(row).saturating_mul(u64::from(sh));
        if needed == 0 {
            return;
        }
        let need_new = match &self.scope_slots[idx] {
            Some(s) => s.buf.size() < needed,
            None => true,
        };
        if need_new {
            let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("scope-readback"),
                size: needed,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            self.scope_slots[idx] = Some(ScopeReadbackSlot { buf, row, w: sw, h: sh, mapped_bytes: needed, tag, ready: Arc::new(AtomicU8::new(SCOPE_IDLE)) });
        } else if let Some(s) = self.scope_slots[idx].as_mut() {
            s.row = row;
            s.w = sw;
            s.h = sh;
            s.mapped_bytes = needed;
            s.tag = tag;
        }
        if let Some(s) = &self.scope_slots[idx] {
            enc.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo { texture: &scope_tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                wgpu::TexelCopyBufferInfo {
                    buffer: &s.buf,
                    layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(sh) },
                },
                wgpu::Extent3d { width: sw, height: sh, depth_or_array_layers: 1 },
            );
            self.scope_recorded_slot = Some((idx, needed));
        }
    }

    fn start_scope_map(&mut self) {
        use std::sync::atomic::Ordering;
        let Some((idx, needed)) = self.scope_recorded_slot.take() else {
            return;
        };
        if let Some(Some(slot)) = self.scope_slots.get_mut(idx) {
            slot.ready.store(SCOPE_PENDING, Ordering::Release);
            let flag = slot.ready.clone();
            slot.buf.slice(..needed).map_async(wgpu::MapMode::Read, move |res| {
                flag.store(if res.is_ok() { SCOPE_READY } else { SCOPE_ERR }, Ordering::Release);
            });
        }
    }

    fn render_plan(&mut self, plan: &FramePlan, prep: Option<&PreparedPlan>, clear: bool, resolve: bool) -> (wgpu::TextureView, (u32, u32)) {
        if let FramePlan::Composite { width, height, steps } = plan {
            return self.composite_steps(*width, *height, steps, prep, resolve);
        }
        if self.final_color_custom {
            self.queue.write_buffer(&self.final_color_buf, 0, &[0u8; 64]);
            self.final_color_custom = false;
        }
        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("filmcraft-composite") });
        let res = self.record_plan(&mut enc, plan, prep, clear, resolve);
        self.queue.submit([enc.finish()]);
        self.start_scope_map();
        res
    }

    fn record_plan(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        plan: &FramePlan,
        prep: Option<&PreparedPlan>,
        clear: bool,
        resolve: bool,
    ) -> (wgpu::TextureView, (u32, u32)) {
        let owned;
        let (w, h, layers): (u32, u32, &[PlanLayer]) = match plan {
            FramePlan::Layers { width, height, layers } => (*width as u32, *height as u32, layers.as_slice()),
            FramePlan::Image(img) => {
                let frame = match prep.and_then(|p| p.image.as_ref()) {
                    // The texels come from `prep`; the frame only carries size and colour.
                    Some(_) => VideoFrame {
                        width: img.w as u32,
                        height: img.h as u32,
                        data: PixelData::RgbaF32(Arc::new(Vec::new())),
                        ..VideoFrame::rgba_f32(1, 1, vec![0.0; 4])
                    },
                    None => VideoFrame::rgba_f32(img.w as u32, img.h as u32, img.px.clone()),
                };
                owned =
                    [PlanLayer { frame: Arc::new(frame), matrix: filmcraft_geom::Affine::IDENTITY, opacity: 1.0, blend: Blend::Normal, fx: None, input: None }];
                (img.w as u32, img.h as u32, &owned[..])
            }
            FramePlan::Composite { width, height, steps } => return self.composite_steps(*width, *height, steps, prep, resolve),
        };
        let (w, h) = (w.max(1), h.max(1));
        let accum_recreated = self.accum.as_ref().is_none_or(|s| s.2 != (w, h));
        let accum_view = Self::target(&self.device, &mut self.accum, w, h, ACCUM_FORMAT, wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST);
        if accum_recreated {
            self.accum_gen = self.accum_gen.wrapping_add(1);
        }
        let backdrop_view = if layers.iter().any(|l| l.blend.reads_destination()) {
            Some(Self::target(&self.device, &mut self.backdrop, w, h, ACCUM_FORMAT, wgpu::TextureUsages::COPY_DST))
        } else {
            None
        };
        let out_recreated = self.output.as_ref().is_none_or(|s| s.2 != (w, h));
        let out_view = Self::target(&self.device, &mut self.output, w, h, OUTPUT_FORMAT, wgpu::TextureUsages::COPY_SRC);
        if out_recreated {
            self.output_gen = self.output_gen.wrapping_add(1);
        }
        // Layers whose effects the GPU stage can't run (no stage on this device, or a working image
        // larger than a texture) are rendered on the CPU here and drawn as plain RGBA layers.
        let max_side = self.device.limits().max_texture_dimension_2d;
        let cpu_fx: Vec<Option<PlanLayer>> = layers
            .iter()
            .map(|l| {
                let lfx = l.fx.as_ref()?;
                if self.fx.is_some() && lfx.size.0.max(lfx.size.1) <= max_side {
                    return None;
                }
                let img = filmcraft_render::plan::effect_image(&l.frame, lfx);
                Some(PlanLayer::new(Arc::new(VideoFrame::rgba_f32(img.w as u32, img.h as u32, img.px)), l.matrix, l.opacity, l.blend))
            })
            .collect();
        let resolved: Vec<&PlanLayer> = layers.iter().zip(&cpu_fx).map(|(l, c)| c.as_ref().unwrap_or(l)).collect();
        let layers = resolved;
        let keys: Vec<(usize, u32, u32)> = layers
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let p = prep.and_then(|p| if matches!(plan, FramePlan::Image(_)) { p.image.as_ref() } else { p.layers.get(i).and_then(Option::as_ref) });
                // (texels converted beforehand belong to the plan's own frame)
                let p = if cpu_fx.get(i).is_some_and(Option::is_some) { None } else { p };
                self.upload(&l.frame, p)
            })
            .collect();
        // (bind group, None for a fixed-function layer or Some(region of the accumulator to copy
        // into the backdrop) for a layer that reads the destination; Some(None): off the output)
        let mut bind_groups = Vec::with_capacity(layers.len());
        // the effect stage of each layer with effects (recorded right before its draw)
        let mut jobs: Vec<Option<fx::FxJob>> = Vec::with_capacity(layers.len());
        if let Some(f) = self.fx.as_mut() {
            f.begin_frame();
        }
        for (l, k) in layers.iter().zip(&keys) {
            // (every frame was just uploaded; a missing upload draws transparent texels)
            let src = self.src_info(&l.frame, *k).unwrap_or(SrcInfo {
                kind: 1,
                code_scale: 1.0,
                code_levels: 1.0,
                alpha: 0.0,
                chroma: (1, 1),
                size: (l.frame.width, l.frame.height),
                color: l.frame.color,
                input: None,
            });
            // HDR / wide-gamut Y'CbCr: the planner's input transform, in the shader (#965)
            let src = SrcInfo { input: l.input.as_ref().filter(|_| src.kind == 2).and_then(|t| t.gpu_params()), ..src };
            let views = self.uploads.get(k).map_or_else(|| std::array::from_fn(|_| self.dummy.clone()), |up| up.views.clone());
            let job = match &l.fx {
                Some(lfx) => {
                    // the source drawn onto the working image (box-decimated by n, as the CPU decodes)
                    let su = Self::fx_source_uniforms(&src, &l.frame, lfx);
                    let sbuf = self.uniform_buffer(&su);
                    let sbg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("fx-source"),
                        layout: &self.layer_bgl,
                        entries: &[
                            wgpu::BindGroupEntry { binding: 0, resource: sbuf.as_entire_binding() },
                            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&views[0]) },
                            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&views[1]) },
                            wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&views[2]) },
                            wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&views[3]) },
                        ],
                    });
                    match self.fx.as_mut() {
                        Some(f) => f.job(&self.device, &self.queue, lfx, sbg, &self.dummy),
                        None => None,
                    }
                }
                None => None,
            };
            // what the layer draws: the effect result (linear premultiplied RGBA) or the frame
            let (u, tex) = match &job {
                Some(j) => {
                    let s =
                        SrcInfo { kind: 1, code_scale: 1.0, code_levels: 1.0, alpha: 0.0, chroma: l.size(), size: l.size(), color: l.frame.color, input: None };
                    (Self::uniforms(&s, &l.matrix, l.opacity, l.blend, (w, h)), [j.result.clone(), self.dummy.clone(), self.dummy.clone(), self.dummy.clone()])
                }
                None => {
                    // (a layer with effects only gets here if its job failed, which the CPU
                    // fallback above rules out; it is then drawn without them, where the working
                    // image would be)
                    let m = match &l.fx {
                        Some(lfx) => {
                            let n = 1.0 / lfx.decimation.max(1) as f64;
                            l.matrix.then_apply(&filmcraft_geom::Affine::scale(n, n)).then_apply(&filmcraft_render::plan::quarter_turns(
                                lfx.turns,
                                l.frame.width as f64,
                                l.frame.height as f64,
                            ))
                        }
                        None => l.matrix,
                    };
                    (Self::uniforms(&src, &m, l.opacity, l.blend, (w, h)), views)
                }
            };
            jobs.push(job);
            let buf = self.uniform_buffer(&u);
            let mut entries = vec![
                wgpu::BindGroupEntry { binding: 0, resource: buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&tex[0]) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&tex[1]) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&tex[2]) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&tex[3]) },
            ];
            let (layout, region) = match (&backdrop_view, l.blend.reads_destination()) {
                (Some(b), true) => {
                    entries.push(wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(b) });
                    (&self.blend_bgl, Some(quad_bounds(l, w, h)))
                }
                _ => (&self.layer_bgl, None),
            };
            let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("layer"), layout, entries: &entries });
            bind_groups.push((bg, region));
        }
        if let Some(f) = self.fx.as_mut() {
            f.end_frame();
        }
        if self.final_bg.as_ref().is_none_or(|(_, g)| *g != self.accum_gen) {
            let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("final"),
                layout: &self.final_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&accum_view) },
                    wgpu::BindGroupEntry { binding: 1, resource: self.final_color_buf.as_entire_binding() },
                ],
            });
            self.final_bg = Some((bg, self.accum_gen));
        }
        let final_bg = self.final_bg.as_ref().map(|(bg, _)| bg).cloned();
        // Runs of fixed-function layers draw in one pass. A layer that reads the destination
        // ends it, copies the accumulator under its quad into the backdrop and draws on its own.
        let accum_tex = self.accum.as_ref().map(|a| a.0.clone());
        let backdrop_tex = self.backdrop.as_ref().map(|b| b.0.clone());
        let mut cleared = !clear;
        let mut i = 0;
        while i < bind_groups.len() || !cleared {
            // a layer's effects run right before it is drawn (pooled working textures are reused
            // by the next layer with effects)
            if let (Some(Some(job)), Some(f)) = (jobs.get(i), self.fx.as_ref()) {
                f.record(enc, job);
            }
            if let Some((bg, Some(region))) = bind_groups.get(i) {
                i += 1;
                let (Some(rect), Some(src), Some(dst)) = (region, &accum_tex, &backdrop_tex) else { continue };
                if !cleared {
                    accum_pass(enc, &accum_view, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT));
                    cleared = true;
                }
                let origin = wgpu::Origin3d { x: rect.0, y: rect.1, z: 0 };
                enc.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo { texture: src, mip_level: 0, origin, aspect: wgpu::TextureAspect::All },
                    wgpu::TexelCopyTextureInfo { texture: dst, mip_level: 0, origin, aspect: wgpu::TextureAspect::All },
                    wgpu::Extent3d { width: rect.2, height: rect.3, depth_or_array_layers: 1 },
                );
                let mut pass = accum_pass(enc, &accum_view, wgpu::LoadOp::Load);
                pass.set_pipeline(&self.blend_pipeline);
                pass.set_bind_group(0, bg, &[]);
                pass.draw(0..6, 0..1);
                continue;
            }
            // a run of fixed-function layers, up to the next one that reads the destination or
            // has effects to run first
            let breaks = |j: &usize| bind_groups.get(*j).is_some_and(|(_, r)| r.is_some()) || jobs.get(*j).is_some_and(Option::is_some);
            let end = (i + 1..bind_groups.len()).find(breaks).unwrap_or(bind_groups.len()).max(i);
            let load = if cleared { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT) };
            let mut pass = accum_pass(enc, &accum_view, load);
            cleared = true;
            pass.set_pipeline(&self.layer_pipeline);
            for (bg, _) in bind_groups.get(i..end).unwrap_or_default() {
                pass.set_bind_group(0, bg, &[]);
                pass.draw(0..6, 0..1);
            }
            i = end;
        }
        if resolve && let Some(final_bg) = final_bg.as_ref() {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("resolve"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &out_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.final_pipeline);
            pass.set_bind_group(0, final_bg, &[]);
            pass.draw(0..3, 0..1);
            drop(pass);
            self.record_scope_capture(enc, final_bg, (w, h));
        }
        (if resolve { out_view } else { accum_view }, (w, h))
    }

    fn composite_steps(
        &mut self,
        width: usize,
        height: usize,
        steps: &[PlanStep],
        prep: Option<&PreparedPlan>,
        resolve: bool,
    ) -> (wgpu::TextureView, (u32, u32)) {
        let cpu = |c: &mut Self| {
            let plan = FramePlan::Composite { width, height, steps: steps.to_vec() };
            c.render_plan(&FramePlan::Image(filmcraft_render::plan::execute_cpu(&plan)), None, true, resolve)
        };
        if steps.iter().any(|s| matches!(s, PlanStep::Transition { effect, .. } if !transition::PushStage::supports(&effect.effect))) {
            self.cpu_transitions += 1;
            return cpu(self);
        }
        if steps.iter().any(|s| matches!(s, PlanStep::Transition { effect, .. } if matches!(effect.effect.as_str(), "blur_dissolve" | "glow")))
            && (self.fx.is_none() || width.max(height) > self.device.limits().max_texture_dimension_2d as usize)
        {
            self.cpu_transitions += 1;
            return cpu(self);
        }
        // plan_frame makes Adjust steps only for this device's caps, so the monitor and the export
        // never get here; a plan made for another device still gets the right picture
        if steps.iter().any(|s| matches!(s, PlanStep::Adjust { .. })) && !self.caps().adjusts(width, height) {
            self.cpu_adjustments += 1;
            return cpu(self);
        }
        // one frame for the effect stage's pool: the adjustment steps' working textures stay
        // pooled with those of the layers between them
        if let Some(f) = self.fx.as_mut() {
            f.begin_frame();
        }
        let empty = FramePlan::Layers { width, height, layers: Vec::new() };
        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("filmcraft-composite-steps") });
        let (canvas, dims) = self.record_plan(&mut enc, &empty, None, true, false);
        let mut children = prep.map(|p| p.children.iter());
        // counted once the frame is done on the GPU: a frame that falls back to the CPU half way
        // throws away the steps drawn so far
        let (mut transitions, mut adjustments) = (0u64, 0u64);
        for step in steps {
            match step {
                PlanStep::Layers(layers) => {
                    let p = children.as_mut().and_then(Iterator::next);
                    self.record_plan(&mut enc, &FramePlan::Layers { width, height, layers: layers.clone() }, p, false, false);
                }
                PlanStep::Transition { inputs, effect, progress, scale } => {
                    let mut views = [self.dummy.clone(), self.dummy.clone()];
                    for (index, layers) in inputs.iter().enumerate() {
                        let p = children.as_mut().and_then(Iterator::next);
                        // Isolate each clip; queued draws keep the parent accumulator and blend order.
                        std::mem::swap(&mut self.accum, &mut self.transition_inputs[index]);
                        self.accum_gen = self.accum_gen.wrapping_add(1);
                        let (view, _) = self.record_plan(&mut enc, &FramePlan::Layers { width, height, layers: layers.clone() }, p, true, false);
                        std::mem::swap(&mut self.accum, &mut self.transition_inputs[index]);
                        self.accum_gen = self.accum_gen.wrapping_add(1);
                        views[index] = view;
                    }
                    self.queue.submit([enc.finish()]);
                    if effect.effect == "blur_dissolve" {
                        let p = if progress.is_finite() { progress.clamp(0.0, 1.0) } else { 0.0 };
                        let sc = if scale.is_finite() && *scale > 0.0 { *scale } else { 1.0 };
                        let sigma = (effect.f64_at("blur", filmcraft_time::Tick::ZERO) as f32).max(0.0) * sc * 0.5;
                        let smooth = |e0: f32, e1: f32, x: f32| {
                            let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
                            t * t * (3.0 - 2.0 * t)
                        };
                        let k = smooth(0.25, 0.75, p);
                        let sa = sigma * smooth(0.0, 0.6, p);
                        let sb = sigma * (1.0 - smooth(0.4, 1.0, p));
                        if sa > 0.3
                            && k < 1.0
                            && let Some(blurred) = self.blur_accum_view(&views[0], dims, sa)
                        {
                            views[0] = blurred;
                        }
                        if sb > 0.3
                            && k > 0.0
                            && let Some(blurred) = self.blur_accum_view(&views[1], dims, sb)
                        {
                            views[1] = blurred;
                        }
                        self.transition.draw((&self.device, &self.queue), &canvas, [&views[0], &views[1]], dims, effect, *progress, *scale);
                    } else if effect.effect == "glow" {
                        let p = if progress.is_finite() { progress.clamp(0.0, 1.0) } else { 0.0 };
                        let sc = if scale.is_finite() && *scale > 0.0 { *scale } else { 1.0 };
                        let t = ((p - 0.3) / 0.4).clamp(0.0, 1.0);
                        let k = t * t * (3.0 - 2.0 * t);
                        let r = (effect.f64_at("radius", filmcraft_time::Tick::ZERO) as f32).max(1.0) * sc;
                        let base_tex = self.device.create_texture(&wgpu::TextureDescriptor {
                            label: Some("tx-glow-base"),
                            size: wgpu::Extent3d { width: dims.0, height: dims.1, depth_or_array_layers: 1 },
                            mip_level_count: 1,
                            sample_count: 1,
                            dimension: wgpu::TextureDimension::D2,
                            format: ACCUM_FORMAT,
                            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                            view_formats: &[],
                        });
                        let base_view = base_tex.create_view(&Default::default());
                        self.transition.draw_mix((&self.device, &self.queue), &base_view, [&views[0], &views[1]], dims, k);
                        let blur_view = self.blur_accum_view(&base_view, dims, r * 0.5).unwrap_or_else(|| base_view.clone());
                        self.transition.draw((&self.device, &self.queue), &canvas, [&base_view, &blur_view], dims, effect, *progress, *scale);
                    } else {
                        self.transition.draw((&self.device, &self.queue), &canvas, [&views[0], &views[1]], dims, effect, *progress, *scale);
                    }
                    enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("filmcraft-composite-steps") });
                    transitions += 1;
                }
                PlanStep::Adjust { ops, opacity, blend, mask } => {
                    if self.adjust(&mut enc, &canvas, dims, ops, *opacity, *blend, mask.as_ref()).is_none() {
                        if let Some(f) = self.fx.as_mut() {
                            f.end_frame();
                        }
                        self.cpu_adjustments += 1;
                        return cpu(self);
                    }
                    adjustments += 1;
                }
                PlanStep::Display(_) => {}
            }
        }
        let display_pipe = steps.iter().rev().find_map(|s| match s {
            PlanStep::Display(p) => Some(p),
            _ => None,
        });
        if let Some(pipe) = display_pipe.filter(|p| !p.is_plain() && !filmcraft_render::colorman::display_is_identity(p)) {
            let o = filmcraft_render::colorman::display_transform(pipe);
            let floats = o.gpu_uniform();
            let bytes: Vec<u8> = floats.iter().flat_map(|v| v.to_le_bytes()).collect();
            self.queue.write_buffer(&self.final_color_buf, 0, &bytes);
            self.final_color_custom = true;
        } else if self.final_color_custom {
            self.queue.write_buffer(&self.final_color_buf, 0, &[0u8; 64]);
            self.final_color_custom = false;
        }
        self.gpu_transitions += transitions;
        self.gpu_adjustments += adjustments;
        let out = self.record_plan(&mut enc, &empty, None, false, resolve);
        self.queue.submit([enc.finish()]);
        self.start_scope_map();
        if let Some(f) = self.fx.as_mut() {
            f.end_frame();
        }
        out
    }

    fn blur_accum_view(&mut self, src: &wgpu::TextureView, (w, h): (u32, u32), sigma: f32) -> Option<wgpu::TextureView> {
        let (rx, ry) = filmcraft_render::effects::gaussian_boxes(w as usize, h as usize, sigma, sigma);
        if rx.is_empty() && ry.is_empty() {
            return Some(src.clone());
        }
        let rgba = SrcInfo {
            kind: 1,
            code_scale: 1.0,
            code_levels: 1.0,
            alpha: 0.0,
            chroma: (w, h),
            size: (w, h),
            color: filmcraft_color::ColorInfo::SRGB_FULL,
            input: None,
        };
        let identity = filmcraft_geom::Affine::IDENTITY;
        let mut su = Self::uniforms(&rgba, &identity, 1.0, Blend::Normal, (w, h));
        su[26] = 1.0;
        let sbuf = self.uniform_buffer(&su);
        let sbg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("tx-blur-source"),
            layout: &self.layer_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: sbuf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(src) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&self.dummy) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&self.dummy) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&self.dummy) },
            ],
        });
        let lfx = filmcraft_render::plan::LayerFx {
            size: (w, h),
            decimation: 1,
            turns: 0,
            ops: vec![filmcraft_render::gpufx::FxOp::Gaussian { rx, ry, repeat: true }],
        };
        let job = self.fx.as_mut()?.job(&self.device, &self.queue, &lfx, sbg, &self.dummy)?;
        let out_tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("tx-blur-out"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: ACCUM_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let out_view = out_tex.create_view(&Default::default());
        let buf = self.uniform_buffer(&Self::uniforms(&rgba, &identity, 1.0, Blend::Normal, (w, h)));
        let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("tx-blur-result"),
            layout: &self.layer_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&job.result) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&self.dummy) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&self.dummy) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&self.dummy) },
            ],
        });
        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("tx-blur") });
        self.fx.as_ref()?.record(&mut enc, &job);
        {
            let mut pass = accum_pass(&mut enc, &out_view, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT));
            pass.set_pipeline(&self.layer_pipeline);
            pass.set_bind_group(0, &bg, &[]);
            pass.draw(0..6, 0..1);
        }
        self.queue.submit([enc.finish()]);
        Some(out_view)
    }

    /// What this device runs, for planning its frames ([`filmcraft_render::plan::plan_frame`]):
    /// adjustment layers up to its texture limit when it has an effect stage.
    pub fn caps(&self) -> DeviceCaps {
        DeviceCaps { adjust_side: if self.fx.is_some() { self.device.limits().max_texture_dimension_2d } else { 0 } }
    }

    /// The adjustment layer `ops` on the accumulator (`canvas`, of size `w`×`h`): it is drawn
    /// into the effect stage's working image as a linear premultiplied RGBA source, the effects
    /// run there, and the result replaces the accumulator. None when the stage can't run them
    /// (nothing is drawn then).
    #[allow(clippy::too_many_arguments)]
    fn adjust(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        canvas: &wgpu::TextureView,
        (w, h): (u32, u32),
        ops: &[filmcraft_render::gpufx::FxOp],
        opacity: f32,
        blend: Blend,
        mask: Option<&filmcraft_render::gpufx::MaskCoverage>,
    ) -> Option<()> {
        if blend == Blend::Normal && (ops.is_empty() || opacity <= 1e-6) {
            return Some(());
        }
        let eff_ops: Vec<filmcraft_render::gpufx::FxOp> = if blend == Blend::Normal {
            if opacity < 1.0 - 1e-6 || mask.is_some() {
                vec![filmcraft_render::gpufx::FxOp::AdjustMix { inner: ops.to_vec(), opacity, mask: mask.cloned() }]
            } else {
                ops.to_vec()
            }
        } else {
            let mut v = ops.to_vec();
            if let Some(m) = mask {
                v.push(filmcraft_render::gpufx::FxOp::OpacityMask(m.clone()));
            }
            v
        };
        let rgba = SrcInfo {
            kind: 1,
            code_scale: 1.0,
            code_levels: 1.0,
            alpha: 0.0,
            chroma: (w, h),
            size: (w, h),
            color: filmcraft_color::ColorInfo::SRGB_FULL,
            input: None,
        };
        let identity = filmcraft_geom::Affine::IDENTITY;
        let job = if eff_ops.is_empty() {
            None
        } else {
            let mut su = Self::uniforms(&rgba, &identity, 1.0, Blend::Normal, (w, h));
            // (the effect source draw's integer decimation: the canvas is the working image)
            su[26] = 1.0;
            let sbuf = self.uniform_buffer(&su);
            let sbg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("adjust-source"),
                layout: &self.layer_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: sbuf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(canvas) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&self.dummy) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&self.dummy) },
                    wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&self.dummy) },
                ],
            });
            let lfx = filmcraft_render::plan::LayerFx { size: (w, h), decimation: 1, turns: 0, ops: eff_ops };
            Some(self.fx.as_mut()?.job(&self.device, &self.queue, &lfx, sbg, &self.dummy)?)
        };

        if blend == Blend::Normal {
            let job = job?;
            let buf = self.uniform_buffer(&Self::uniforms(&rgba, &identity, 1.0, Blend::Normal, (w, h)));
            let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("adjust-result"),
                layout: &self.layer_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&job.result) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&self.dummy) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&self.dummy) },
                    wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&self.dummy) },
                ],
            });
            self.fx.as_ref()?.record(enc, &job);
            // cleared, then drawn "over" nothing: the adjusted picture replaces the canvas
            let mut pass = accum_pass(enc, canvas, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT));
            pass.set_pipeline(&self.layer_pipeline);
            pass.set_bind_group(0, &bg, &[]);
            pass.draw(0..6, 0..1);
            return Some(());
        }

        if let Some(job) = &job {
            self.fx.as_ref()?.record(enc, job);
        }
        Self::target(&self.device, &mut self.backdrop, w, h, ACCUM_FORMAT, wgpu::TextureUsages::COPY_DST);
        let accum_tex = self.accum.as_ref()?.0.clone();
        let (backdrop_tex, backdrop_view) = self.backdrop.as_ref().map(|b| (b.0.clone(), b.1.clone()))?;
        enc.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo { texture: &accum_tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyTextureInfo { texture: &backdrop_tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        let src_view = job.as_ref().map_or(&backdrop_view, |j| &j.result);
        let buf = self.uniform_buffer(&Self::uniforms(&rgba, &identity, opacity, blend, (w, h)));
        let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("adjust-blend"),
            layout: &self.blend_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(src_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&self.dummy) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&self.dummy) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&backdrop_view) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&self.dummy) },
            ],
        });
        let mut pass = accum_pass(enc, canvas, wgpu::LoadOp::Load);
        pass.set_pipeline(&self.blend_pipeline);
        pass.set_bind_group(0, &bg, &[]);
        pass.draw(0..6, 0..1);
        Some(())
    }

    /// Submit an export frame to the GPU and start asynchronous staging readback without waiting.
    /// Pair with [`collect_export`](Self::collect_export) (up to `READBACK_RING_LEN` frames can be
    /// in flight at once so the GPU stays busy while previous frames are read back).
    pub fn submit_export_prepared(&mut self, plan: &FramePlan, prep: Option<&PreparedPlan>, mode: ExportReadbackMode) -> Option<InFlightExport> {
        let slot = self.readback_cursor;
        self.readback_cursor = (self.readback_cursor + 1) % self.readback_slots.len().max(1);
        match mode {
            ExportReadbackMode::RgbaF32 => {
                self.uniform_buffer_idx = 0;
                let t = std::time::Instant::now();
                let (w, h, row) = if matches!(plan, FramePlan::Composite { .. }) {
                    self.render_plan(plan, prep, true, false);
                    let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("filmcraft-composite-export") });
                    let size = self.copy_accumulator_slot(&mut enc, slot)?;
                    self.queue.submit([enc.finish()]);
                    size
                } else {
                    let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("filmcraft-composite-export") });
                    self.record_plan(&mut enc, plan, prep, true, false);
                    let size = self.copy_accumulator_slot(&mut enc, slot)?;
                    self.queue.submit([enc.finish()]);
                    size
                };
                export_renderer::timing::add_submit(t.elapsed());
                let (buf, _) = self.readback_slots.get(slot)?.as_ref()?;
                let slice = buf.slice(..);
                let (tx, rx) = std::sync::mpsc::channel();
                slice.map_async(wgpu::MapMode::Read, move |r| {
                    let _ = tx.send(r);
                });
                Some(InFlightExport { kind: InFlightKind::AccumF16 { slot, w, h, row, rx } })
            }
            ExportReadbackMode::Rgba8 => {
                self.uniform_buffer_idx = 0;
                let t = std::time::Instant::now();
                let (w, h, row) = if matches!(plan, FramePlan::Composite { .. }) {
                    self.render_plan(plan, prep, true, false);
                    let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("filmcraft-composite-export-rgba8") });
                    self.resolve_export_rgba8(&mut enc)?;
                    let size = self.copy_output_staging_slot(&mut enc, slot)?;
                    self.queue.submit([enc.finish()]);
                    size
                } else {
                    let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("filmcraft-composite-export-rgba8") });
                    self.record_plan(&mut enc, plan, prep, true, false);
                    self.resolve_export_rgba8(&mut enc)?;
                    let size = self.copy_output_staging_slot(&mut enc, slot)?;
                    self.queue.submit([enc.finish()]);
                    size
                };
                export_renderer::timing::add_submit(t.elapsed());
                let (buf, _) = self.readback_slots.get(slot)?.as_ref()?;
                let needed = u64::from(row).checked_mul(u64::from(h))?;
                let slice = buf.slice(..needed);
                let (tx, rx) = std::sync::mpsc::channel();
                slice.map_async(wgpu::MapMode::Read, move |r| {
                    let _ = tx.send(r);
                });
                Some(InFlightExport { kind: InFlightKind::Rgba8 { slot, w, h, row, rx } })
            }
            ExportReadbackMode::Nv12 => {
                if matches!(plan, FramePlan::Composite { .. }) || self.nv12_unavailable {
                    return None;
                }
                self.uniform_buffer_idx = 0;
                let t = std::time::Instant::now();
                let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("filmcraft-composite-export-nv12") });
                let (_, (w, h)) = self.record_plan(&mut enc, plan, prep, true, true);
                if !nv12::Nv12Stage::fits(w, h) {
                    return None;
                }
                if self.nv12.is_none() {
                    let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
                    let stage = nv12::Nv12Stage::new(&self.device);
                    match poll_now(scope.pop()) {
                        Some(None) => self.nv12 = Some(stage),
                        _ => {
                            log::warn!("GPU NV12 conversion unavailable on this device, converting on the CPU");
                            self.nv12_unavailable = true;
                            return None;
                        }
                    }
                }
                let src = self.output.as_ref()?.1.clone();
                let output_gen = self.output_gen;
                let size = self.nv12.as_mut()?.record_slot(&self.device, &self.queue, &mut enc, &src, output_gen, w, h, slot)?;
                self.queue.submit([enc.finish()]);
                export_renderer::timing::add_submit(t.elapsed());
                let ticket = self.nv12.as_ref()?.start_map(slot, size)?;
                Some(InFlightExport { kind: InFlightKind::Nv12 { w, h, ticket } })
            }
        }
    }

    /// Wait for and copy back a frame previously submitted with [`submit_export_prepared`](Self::submit_export_prepared).
    pub fn collect_export(&mut self, ticket: InFlightExport) -> Option<ExportOutput> {
        match ticket.kind {
            InFlightKind::AccumF16 { slot, w, h, row, rx } => {
                let (w, h, px) = self.finish_accumulator_map(slot, (w, h, row), &rx, wait_mapped)?;
                Some(ExportOutput::RgbaF32(w, h, px))
            }
            InFlightKind::Rgba8 { slot, w, h, row, rx } => {
                let (w, h, px) = self.finish_output_staging_map(slot, (w, h, row), &rx)?;
                Some(ExportOutput::Rgba8(w, h, px))
            }
            InFlightKind::Nv12 { w, h, ticket } => {
                let t = std::time::Instant::now();
                let out = self.nv12.as_mut()?.collect_map(&self.device, ticket)?;
                export_renderer::timing::add_map_wait(t.elapsed());
                Some(ExportOutput::Nv12(w, h, out))
            }
        }
    }

    /// Export rendering: `plan` composited into the linear float accumulator and read back as
    /// premultiplied RGBA f32 (the sRGB resolve is skipped). Layer plans and composites
    /// (`plan_frame` composites only the transitions and adjustment layers the device draws);
    /// None on a failed read-back.
    pub fn render_export_prepared(&mut self, plan: &FramePlan, prep: Option<&PreparedPlan>) -> Option<(u32, u32, Vec<f32>)> {
        let ticket = self.submit_export_prepared(plan, prep, ExportReadbackMode::RgbaF32)?;
        match self.collect_export(ticket)? {
            ExportOutput::RgbaF32(w, h, px) => Some((w, h, px)),
            _ => None,
        }
    }

    /// Fast-path SDR export rendering over black: composites `plan` and resolves it on the GPU
    /// (`fs_full`, `Rgba8Unorm`), cutting read-back bandwidth in half (4 B/px instead of 8 B/px)
    /// and avoiding the intermediate CPU `Vec<f32>` buffer and CPU sRGB conversion.
    pub fn render_export_rgba8_prepared(&mut self, plan: &FramePlan, prep: Option<&PreparedPlan>) -> Option<(u32, u32, Vec<u8>)> {
        let ticket = self.submit_export_prepared(plan, prep, ExportReadbackMode::Rgba8)?;
        match self.collect_export(ticket)? {
            ExportOutput::Rgba8(w, h, px) => Some((w, h, px)),
            _ => None,
        }
    }

    /// Like [`render_export_rgba8_prepared`](Self::render_export_rgba8_prepared), but the picture
    /// is converted on the GPU to BT.709 limited-range NV12 and only that is read back
    /// (`w * h * 3 / 2` bytes). `None` when the size does not fit the stage or the device cannot
    /// run it; the caller then asks for RGBA8.
    pub fn render_export_nv12_prepared(&mut self, plan: &FramePlan, prep: Option<&PreparedPlan>) -> Option<(u32, u32, Vec<u8>)> {
        let ticket = self.submit_export_prepared(plan, prep, ExportReadbackMode::Nv12)?;
        match self.collect_export(ticket)? {
            ExportOutput::Nv12(w, h, px) => Some((w, h, px)),
            _ => None,
        }
    }

    /// Run the effect stage of a layer alone: `frame` decoded into its working image and `fx`
    /// applied, read back as linear premultiplied RGBA f32 (what `LayerFx` ops produce on the
    /// CPU from the same frame). None when the working image does not fit in a texture.
    pub fn effect_image(&mut self, frame: &VideoFrame, fx: &filmcraft_render::plan::LayerFx) -> Option<(u32, u32, Vec<f32>)> {
        self.uniform_buffer_idx = 0;
        let key = self.upload(frame, None);
        let src = self.src_info(frame, key)?;
        let views = self.uploads.get(&key)?.views.clone();
        let (w, h) = (fx.size.0.max(1), fx.size.1.max(1));
        let su = Self::fx_source_uniforms(&src, frame, fx);
        let sbuf = self.uniform_buffer(&su);
        let sbg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-source"),
            layout: &self.layer_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: sbuf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&views[0]) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&views[1]) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&views[2]) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&views[3]) },
            ],
        });
        let row = (w * 16).div_ceil(256) * 256;
        let needed = (row as u64).checked_mul(h as u64)?;
        self.ensure_readback_slot(0, needed)?;
        let stage = self.fx.as_mut()?;
        stage.begin_frame();
        let Some(job) = stage.job(&self.device, &self.queue, fx, sbg, &self.dummy) else {
            stage.end_frame();
            return None;
        };
        let buf = &self.readback_slots.first()?.as_ref()?.0;
        let mut enc = self.device.create_command_encoder(&Default::default());
        stage.record(&mut enc, &job);
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &job.result_texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) } },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        let submission = self.queue.submit([enc.finish()]);
        stage.end_frame();
        let slice = buf.slice(..needed);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        wait_submission_mapped(&self.device, Some(submission), &rx)?;
        let data = slice.get_mapped_range().ok()?;
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        let mut line = Vec::with_capacity((w * 16) as usize);
        for y in 0..h {
            let r = data.get((y * row) as usize..(y * row + w * 16) as usize)?;
            copy_mapped(r, &mut line);
            out.extend(line.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)));
        }
        drop(data);
        buf.unmap();
        Some((w, h, out))
    }

    /// Read the **linear float accumulator** back as premultiplied RGBA f32 (export rendering):
    /// the display texture this crate's [`read_output`](Self::read_output) resolves is sRGB 8-bit
    /// and would clip the working-space data HDR exports need. The accumulator must have been
    /// composited first ([`composite`](Self::composite) / [`composite_prepared`](Self::composite_prepared)).
    pub fn read_accumulator(&mut self) -> Option<(u32, u32, Vec<f32>)> {
        let mut enc = self.device.create_command_encoder(&Default::default());
        let size = self.copy_accumulator(&mut enc)?;
        let submission = self.queue.submit([enc.finish()]);
        self.map_accumulator(size, submission)
    }

    fn ensure_readback_slot(&mut self, slot: usize, needed: u64) -> Option<()> {
        if self.readback_slots.get(slot)?.as_ref().is_none_or(|(_, size)| *size < needed) {
            let b = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("accum-readback"),
                size: needed,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            *self.readback_slots.get_mut(slot)? = Some((b, needed));
        }
        Some(())
    }

    /// Record a copy of the resolved RGBA8 output into `readback_slots[slot]`.
    fn copy_output_staging_slot(&mut self, enc: &mut wgpu::CommandEncoder, slot: usize) -> Option<(u32, u32, u32)> {
        let (_, _, (w, h)) = self.output.as_ref()?;
        let (w, h) = (*w, *h);
        let row = w.checked_mul(4)?.div_ceil(256).checked_mul(256)?;
        let needed = u64::from(row).checked_mul(u64::from(h))?;
        self.ensure_readback_slot(slot, needed)?;
        let (tex, _, _) = self.output.as_ref()?;
        let (buf, _) = self.readback_slots.get(slot)?.as_ref()?;
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) } },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        Some((w, h, row))
    }

    /// Wait for the staging buffer in `readback_slots[slot]` and copy out the tight RGBA8 pixels.
    fn finish_output_staging_map(
        &mut self,
        slot: usize,
        (w, h, row): (u32, u32, u32),
        rx: &std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
    ) -> Option<(u32, u32, Vec<u8>)> {
        if w == 0 || h == 0 {
            return None;
        }
        let t = std::time::Instant::now();
        let (buf, capacity) = self.readback_slots.get_mut(slot)?.take()?;
        wait_mapped(&self.device, rx)?;
        export_renderer::timing::add_map_wait(t.elapsed());
        let t = std::time::Instant::now();
        let needed = u64::from(row).checked_mul(u64::from(h))?;
        let slice = buf.slice(..needed);
        let (width, height, row) = (w as usize, h as usize, row as usize);
        let row_bytes = width.checked_mul(4)?;
        let total = row_bytes.checked_mul(height)?;
        let data = slice.get_mapped_range().ok()?;
        let mut line = Vec::with_capacity(row);
        let out = if row == row_bytes {
            copy_mapped(data.get(..total)?, &mut line);
            line
        } else {
            let mut v = Vec::with_capacity(total);
            for y in 0..height {
                copy_mapped(data.get(y * row..y * row + row_bytes)?, &mut line);
                v.extend_from_slice(&line);
            }
            v
        };
        drop(data);
        buf.unmap();
        if let Some(s) = self.readback_slots.get_mut(slot) {
            *s = Some((buf, capacity));
        }
        export_renderer::timing::add_convert(t.elapsed());
        Some((w, h, out))
    }

    /// Record a copy of the accumulator into `readback_slots[slot]` (grown when too small, reused
    /// otherwise); returns its width, height and row pitch in bytes.
    fn copy_accumulator_slot(&mut self, enc: &mut wgpu::CommandEncoder, slot: usize) -> Option<(u32, u32, u32)> {
        let (_, _, (w, h)) = self.accum.as_ref()?;
        let (w, h) = (*w, *h);
        let row = w.checked_mul(8)?.div_ceil(256).checked_mul(256)?;
        let needed = u64::from(row).checked_mul(u64::from(h))?;
        self.ensure_readback_slot(slot, needed)?;
        let (tex, _, _) = self.accum.as_ref()?;
        let (buf, _) = self.readback_slots.get(slot)?.as_ref()?;
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) } },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        Some((w, h, row))
    }

    fn copy_accumulator(&mut self, enc: &mut wgpu::CommandEncoder) -> Option<(u32, u32, u32)> {
        self.copy_accumulator_slot(enc, 0)
    }

    /// Wait for the staging buffer filled by [`copy_accumulator`](Self::copy_accumulator) and
    /// convert its half floats to f32.
    fn map_accumulator(&mut self, dimensions: (u32, u32, u32), submission: wgpu::SubmissionIndex) -> Option<(u32, u32, Vec<f32>)> {
        self.map_accumulator_with_wait(dimensions, |device, rx| wait_submission_mapped(device, Some(submission), rx))
    }

    /// Keep the wait injectable so failure cleanup can be checked without stalling a driver.
    fn map_accumulator_with_wait(
        &mut self,
        (w, h, row): (u32, u32, u32),
        wait: impl FnOnce(&wgpu::Device, &std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>) -> Option<()>,
    ) -> Option<(u32, u32, Vec<f32>)> {
        if w == 0 || h == 0 {
            return None;
        }
        let (buf, _) = self.readback_slots.first()?.as_ref()?;
        let slice = buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.finish_accumulator_map(0, (w, h, row), &rx, wait)
    }

    fn finish_accumulator_map(
        &mut self,
        slot: usize,
        (w, h, row): (u32, u32, u32),
        rx: &std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
        wait: impl FnOnce(&wgpu::Device, &std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>) -> Option<()>,
    ) -> Option<(u32, u32, Vec<f32>)> {
        if w == 0 || h == 0 {
            return None;
        }
        let t = std::time::Instant::now();
        // A failed map may already be unmapped; public unmap would report another error.
        // Own the staging buffer for this attempt and cache it again only after success.
        // Otherwise drop it so the next copy creates fresh storage instead of reusing it.
        let (buf, capacity) = self.readback_slots.get_mut(slot)?.take()?;
        wait(&self.device, rx)?;
        export_renderer::timing::add_map_wait(t.elapsed());
        let t = std::time::Instant::now();
        let slice = buf.slice(..);
        let (width, row) = (w as usize, row as usize);
        let mut out = filmcraft_frame::pool::take_f32_overwritten(width.checked_mul(h as usize)?.checked_mul(4)?);
        let data = slice.get_mapped_range().ok()?;
        // every row must be there: the pooled output holds stale values until written
        let converted = f16_rows_to_f32(&data, &mut out, width, row);
        drop(data);
        if !converted {
            return None;
        }
        buf.unmap();
        if let Some(s) = self.readback_slots.get_mut(slot) {
            *s = Some((buf, capacity));
        }
        export_renderer::timing::add_convert(t.elapsed());
        Some((w, h, out))
    }

    /// Export rendering of a frame the export only needs as opaque 8-bit sRGB: `plan` composited
    /// into the linear float accumulator and resolved over black into the output texture through
    /// [`filmcraft_color::linear_to_srgb_u8_table`] (the 4096-entry LUT that
    /// [`Image::over_black_rgba8`](filmcraft_render::Image::over_black_rgba8) uses on the
    /// [`render_export_prepared`] floats), then read back as RGBA8 rows for half the read-back
    /// bytes and no conversion on the CPU. Layer plans and composites (`plan_frame` composites
    /// only the transitions and adjustment layers the device draws); `None` on a failed read-back.
    /// Resolve `accum` (`Rgba16Float`) over black into `output` (`Rgba8Unorm`) through the
    /// 4096-entry sRGB LUT (`filmcraft_color::linear_to_srgb_u8_table`).
    pub(crate) fn resolve_export_rgba8(&self, enc: &mut wgpu::CommandEncoder) -> Option<()> {
        let (_, accum_view, _) = self.accum.as_ref()?;
        let (_, out_view, _) = self.output.as_ref()?;
        let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("export-resolve"),
            layout: &self.export_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(accum_view) },
                wgpu::BindGroupEntry { binding: 1, resource: self.srgb_lut_buf.as_entire_binding() },
            ],
        });
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("export-resolve"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: out_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.export_pipeline);
        pass.set_bind_group(0, &bg, &[]);
        pass.draw(0..3, 0..1);
        Some(())
    }

    /// Read the output back as RGBA8 (tests / screenshots / thumbnails).
    pub fn read_output(&self) -> Option<(u32, u32, Vec<u8>)> {
        let (tex, _, (w, h)) = self.output.as_ref()?;
        let row = (w * 4).div_ceil(256) * 256;
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: (row * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(*h) } },
            wgpu::Extent3d { width: *w, height: *h, depth_or_array_layers: 1 },
        );
        let submission = self.queue.submit([enc.finish()]);
        let slice = buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        wait_submission_mapped(&self.device, Some(submission), &rx)?;
        let data = slice.get_mapped_range().ok()?;
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..*h {
            out.extend_from_slice(&data[(y * row) as usize..(y * row + w * 4) as usize]);
        }
        drop(data);
        buf.unmap();
        Some((*w, *h, out))
    }
}

/// Convert read-back `Rgba16Float` rows (`row` bytes apart, `width` pixels each) into `out` as
/// f32; false when a row is missing (the caller then renders the frame on the CPU).
fn f16_rows_to_f32(bytes: &[u8], out: &mut [f32], width: usize, row: usize) -> bool {
    let row_len = width.saturating_mul(4);
    if row_len == 0 {
        return false;
    }
    let mut line = Vec::with_capacity(width.saturating_mul(8));
    out.chunks_exact_mut(row_len).enumerate().all(|(y, d)| {
        let start = y.saturating_mul(row);
        let Some(src) = bytes.get(start..start.saturating_add(width.saturating_mul(8))) else { return false };
        copy_mapped(src, &mut line);
        for (d, s) in d.iter_mut().zip(line.as_chunks::<2>().0) {
            *d = f16_to_f32_fast(u16::from_le_bytes(*s));
        }
        true
    })
}

/// How long a GPU read-back waits, for the poll and then for the callback. Eight seconds is far
/// longer than a healthy map.
const MAP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(8);

/// Wait for the last submission and take its `map_async` callback, within a bound.
///
/// Export readback used `PollType::wait_indefinitely`. On radv that can never return after a failed
/// hardware-encode attempt (#1058), so the export never finishes. Giving the poll an eight second
/// timeout is not a bound on its own, though, and that is why an export could still stop for good: a
/// fence that has not signalled inside the timeout is reported to wgpu as `Ok(false)`, and wgpu
/// deliberately ignores it (`Device::maintain`: "we do not care if the wait succeeded or not, and
/// the `Ok(bool)` variant is ignored"), so `poll` returns `Ok(…)` and a GPU that has not finished
/// looks exactly like one that has. The callback then never arrives, and the blocking `recv` that
/// follows parks the export thread forever — no progress, no CPU, no error.
///
/// So the callback is taken with a timeout of our own. Anything late is `None`: the CPU renderer
/// takes the frame, which is what the poll's timeout was always meant to arrange.
fn wait_mapped<T>(device: &wgpu::Device, rx: &std::sync::mpsc::Receiver<Result<(), T>>) -> Option<()> {
    wait_submission_mapped(device, None, rx)
}

/// Wait for `submission_index` (or the latest submission when `None`) and take its `map_async`
/// callback within [`MAP_TIMEOUT`]. Only the caller's own submission when known: export renderers
/// share one device, and waiting for the device's latest submission made each renderer wait for
/// the frames the others had queued.
fn wait_submission_mapped<T>(
    device: &wgpu::Device,
    submission_index: Option<wgpu::SubmissionIndex>,
    rx: &std::sync::mpsc::Receiver<Result<(), T>>,
) -> Option<()> {
    device.poll(wgpu::PollType::Wait { submission_index, timeout: Some(MAP_TIMEOUT) }).ok()?;
    rx.recv_timeout(MAP_TIMEOUT).ok()?.ok()
}

/// Copy a row of a mapped read-back buffer into `line` (ordinary memory) in one go, before
/// anything reads it sample by sample. Mapped staging memory can be uncached (Mesa's Intel driver
/// maps it so): reading a 1080p half-float frame there two bytes at a time took 650 ms, a bulk copy
/// of it 85 ms; on cached memory the copy of a row that stays in the CPU cache costs next to nothing.
pub(crate) fn copy_mapped(src: &[u8], line: &mut Vec<u8>) {
    line.clear();
    line.extend_from_slice(src);
}

/// Shader source: kind (0 RGBA8 sRGB, 1 linear premultiplied RGBA, 2 YUV), sampling scales, dimensions, color.
struct SrcInfo {
    kind: u32,
    /// Texture sample -> code units: 255 for R8Unorm, 2^bits for R16Float, 65535 for R16Unorm.
    code_scale: f32,
    /// YUV quantization levels: 2^bits; R8Unorm's decoding scale is one less.
    code_levels: f32,
    /// Alpha texture sample → alpha (0: the frame has no alpha plane).
    alpha: f32,
    chroma: (u32, u32),
    size: (u32, u32),
    color: filmcraft_color::ColorInfo,
    /// Colour management beyond the default decode (a Y'CbCr layer's [`PlanLayer::input`]).
    input: Option<filmcraft_color::GpuInputParams>,
}

/// Floats in a layer's uniform block (`U` in `composite.wgsl`: 13 vec4).
const UNIFORM_FLOATS: usize = 52;

/// Poll a future once: wgpu's native error scopes resolve immediately. `None` if it is still
/// pending (then the caller assumes the worst).
fn poll_now<F: std::future::Future>(f: F) -> Option<F::Output> {
    let mut f = std::pin::pin!(f);
    match f.as_mut().poll(&mut std::task::Context::from_waker(std::task::Waker::noop())) {
        std::task::Poll::Ready(v) => Some(v),
        std::task::Poll::Pending => None,
    }
}

/// A render pass drawing into the accumulator.
fn accum_pass<'e>(enc: &'e mut wgpu::CommandEncoder, view: &wgpu::TextureView, load: wgpu::LoadOp<wgpu::Color>) -> wgpu::RenderPass<'e> {
    enc.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("layers"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

/// The output pixels a layer's quad can touch, as (x, y, width, height) clamped to the `w`×`h`
/// output with a one-pixel margin; None when it touches none. A non-finite matrix covers it all.
fn quad_bounds(l: &PlanLayer, w: u32, h: u32) -> Option<(u32, u32, u32, u32)> {
    let m = &l.matrix;
    let (fw, fh) = (l.size().0 as f64, l.size().1 as f64);
    let pts = [(0.0, 0.0), (fw, 0.0), (0.0, fh), (fw, fh)].map(|(x, y)| (m.a * x + m.c * y + m.e, m.b * x + m.d * y + m.f));
    if pts.iter().any(|p| !p.0.is_finite() || !p.1.is_finite()) {
        return Some((0, 0, w, h));
    }
    let (mut x0, mut y0, mut x1, mut y1) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for (x, y) in pts {
        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
    }
    // in range before the cast (`as` saturates anyway; NaN is excluded above)
    let px = |v: f64, hi: u32| v.max(0.0).min(hi as f64) as u32;
    let (x0, y0) = (px(x0.floor() - 1.0, w), px(y0.floor() - 1.0, h));
    let (x1, y1) = (px(x1.ceil() + 1.0, w), px(y1.ceil() + 1.0, h));
    (x1 > x0 && y1 > y0).then(|| (x0, y0, x1 - x0, y1 - y0))
}

#[cfg(test)]
mod blend_tests;
#[cfg(test)]
mod fx_tests;
#[cfg(test)]
mod tests;
