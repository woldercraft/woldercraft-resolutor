//! The GPU effect stage: standard effects of a plan layer ([`LayerFx`]) run in WGSL (`fx.wgsl`).
//!
//! A layer with effects is first drawn from its source (YUV planes or RGBA, through the
//! compositor's own `fs` shader, so decoding is the same as for a plain layer) into a working
//! texture of the size the CPU decodes it at; each [`FxOp`] then runs as compute passes that
//! ping-pong between two working textures (three for Unsharp Mask, which keeps the original);
//! the last one is drawn into the accumulator with the layer's matrix, opacity and blend mode
//! like any RGBA layer. Working textures are `Rgba32Float` (the CPU reference's precision) and
//! pooled per size; layers without effects never touch any of this.
//!
//! Box blurs (Gaussian Blur, Camera Blur, the blur inside Unsharp / Sharpen) run per pixel for
//! radii up to [`BOX_PER_PIXEL_MAX`] and as a running sum per row / column above, so a huge
//! radius costs O(1) per pixel like on the CPU (radii are capped by `gaussian_boxes`).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use filmcraft_render::effects::{CW_LUT_H, CW_LUT_W, ColorWarperTable};
use filmcraft_render::gpufx::{FxOp, LUMETRI_CURVE_LEN, LumetriCurveTable, MaskCoverage};
use filmcraft_render::plan::LayerFx;

/// Working texture format.
pub(crate) const FX_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;
/// Box radii up to this many pixels are summed per output pixel; larger ones as a running sum.
pub const BOX_PER_PIXEL_MAX: u32 = 32;

const OP_BRIGHTNESS_CONTRAST: u32 = 1;
const OP_PROC_AMP: u32 = 2;
const OP_TINT: u32 = 3;
const OP_BLACK_WHITE: u32 = 4;
const OP_COLOR_BALANCE: u32 = 5;
const OP_LEAVE_COLOR: u32 = 6;
const OP_CHANGE_TO_COLOR: u32 = 7;
const OP_COLOR_PASS: u32 = 8;
const OP_GAMMA: u32 = 9;
const OP_LEVELS: u32 = 10;
const OP_EXTRACT: u32 = 11;
const OP_INVERT: u32 = 12;
const OP_INVERT_ALPHA: u32 = 13;
const OP_POSTERIZE: u32 = 14;
const OP_ASC_CDL: u32 = 15;
const OP_CHANNEL_MIX: u32 = 16;
const OP_COLOR_REPLACE: u32 = 17;
const OP_ALPHA_ADJUST: u32 = 18;
const OP_VIGNETTE: u32 = 19;
const OP_BOX: u32 = 20;
const OP_DIRECTIONAL: u32 = 22;
const OP_UNSHARP: u32 = 23;
const OP_CROP: u32 = 24;
const OP_RESAMPLE: u32 = 25;
const OP_HFLIP: u32 = 26;
const OP_VFLIP: u32 = 27;
const OP_MIRROR: u32 = 28;
const OP_OFFSET: u32 = 29;
const OP_VIDEO_LIMITER: u32 = 30;
const OP_LUMETRI: u32 = 31;
const OP_BOKEH_DOWN: u32 = 32;
const OP_BOKEH_BOOST: u32 = 33;
const OP_BOKEH: u32 = 34;
const OP_BOKEH_UP: u32 = 35;
const OP_THREE_WAY: u32 = 36;
const OP_COLOR_WHEELS: u32 = 37;
const OP_LUMETRI_LOOK: u32 = 38;
const OP_LUT_3D: u32 = 39;
const OP_LUMETRI_CURVES: u32 = 40;
const OP_HSL_KEY: u32 = 41;
const OP_HSL_MEDIAN: u32 = 42;
const OP_HSL_APPLY: u32 = 43;
const OP_MASK_MIX: u32 = 44;
const OP_MIDTONE_DETAIL: u32 = 45;
const OP_COLOR_SLICE: u32 = 46;
const OP_COLOR_WARPER: u32 = 47;
const OP_HSL_MORPH: u32 = 48;
const OP_NODE_KEY_FINISH: u32 = 49;
const OP_RESTORE_ORIG: u32 = 50;
const OP_NODE_KEY_MIX: u32 = 51;
const OP_DAG_KEY_COMBINE: u32 = 52;
const OP_DAG_PARALLEL: u32 = 53;
const OP_DAG_LAYER: u32 = 54;
const OP_DAG_SPLIT: u32 = 55;
const OP_DAG_COMBINE: u32 = 56;
const OP_LOG_WHEELS: u32 = 57;
const OP_HDR_WHEELS: u32 = 58;
const OP_RGB_MIXER: u32 = 59;
const OP_CST: u32 = 60;
const OP_NODE_SIZING: u32 = 61;
const OP_LUMA_KEY: u32 = 62;
const OP_COLOR_KEY: u32 = 63;
const OP_CORNER_PIN: u32 = 64;
const OP_MOSAIC: u32 = 65;
const OP_TWIRL: u32 = 66;
const OP_WAVE_WARP: u32 = 67;
const OP_LENS_DISTORTION: u32 = 68;
const OP_SPHERIZE: u32 = 69;
const OP_SHADOW_PREP: u32 = 70;
const OP_SHADOW_OVER: u32 = 71;
const OP_BASIC_3D: u32 = 72;
const OP_NOISE: u32 = 73;
const OP_ULTRA_KEY_MATTE: u32 = 74;
const OP_ULTRA_KEY_CHOKE: u32 = 75;
const OP_ULTRA_KEY_APPLY: u32 = 76;
const OP_OPACITY_MASK: u32 = 77;
const OP_ADJUST_MIX: u32 = 78;
const OP_DOWNSAMPLE_2X: u32 = 79;
const OP_DAG_MASK_WHITE: u32 = 80;
const OP_DAG_ZERO: u32 = 81;
const OP_DAG_SETTINGS: u32 = 82;
const OP_DAG_MERGE: u32 = 83;
const OP_EC_GLOW_EXTRACT: u32 = 84;
const OP_EC_GLOW_COMBINE: u32 = 85;
const OP_EC_TURBULENT_DISPLACE: u32 = 86;
const OP_MOTION_RESAMPLE: u32 = 87;
const OP_RGB_SPLIT: u32 = 88;
const OP_LENS_FLARE: u32 = 89;
const OP_MAGNIFY: u32 = 90;
const OP_ROUNDED_CROP: u32 = 91;
const OP_CLONE: u32 = 92;
const OP_LEVELS_FULL: u32 = 93;
const OP_FASTBOX_MIX: u32 = 94;
const OP_SPACER_FINISH: u32 = 95;
const OP_STROBE: u32 = 96;
const OP_LOGO_CUTOUT: u32 = 97;
const OP_RAMP: u32 = 98;
const OP_FOUR_COLOR_GRADIENT: u32 = 99;
const OP_GRADIENT: u32 = 100;
const OP_TURBULENT_DISPLACE: u32 = 101;
const OP_ACCUM_WEIGHTED: u32 = 102;
const OP_CHANNEL_COPY: u32 = 103;
const OP_FOCUS_MIX: u32 = 104;
const OP_FOCUS_SHOW: u32 = 105;
const OP_MEDIAN: u32 = 106;
const OP_LONG_SHADOW_INIT: u32 = 107;
const OP_LONG_SHADOW_STEP: u32 = 108;
const OP_LONG_SHADOW_MASK: u32 = 109;
const OP_LONG_SHADOW_FINISH: u32 = 110;
const OP_LIGHT_LEAKS: u32 = 111;
const OP_LIGHTING_EFFECTS: u32 = 112;
const OP_VFX_HIGHLIGHTS: u32 = 113;
const OP_LIGHT_COMPOSITE: u32 = 114;
const OP_SOBEL_EDGE: u32 = 115;
const OP_EDGE_CLAMP: u32 = 116;
const OP_EDGE_GLOW_FINISH: u32 = 117;
const OP_ALPHA_EXTRACT: u32 = 118;
const OP_ALPHA_GLOW_FINISH: u32 = 119;
const OP_STREAK_STEP: u32 = 120;
const OP_VOLUMETRIC_RAYS: u32 = 121;
const OP_TRACK_MATTE: u32 = 122;
const OP_EC_BRIGHTNESS_CONTRAST: u32 = 123;
const OP_EC_TRITONE: u32 = 124;
const OP_EC_BLACKWHITE: u32 = 125;
const OP_EC_VIBRANCE: u32 = 126;
const OP_EC_EXPOSURE: u32 = 127;
const OP_EC_HUESAT: u32 = 128;
const OP_EC_CURVES: u32 = 129;
const OP_EC_UNMULT: u32 = 130;
const OP_EC_SPILL: u32 = 131;
const OP_EC_ADV_SPILL_EXCESS: u32 = 132;
const OP_EC_ADV_SPILL: u32 = 133;
const OP_EC_CHOKER_MORPH: u32 = 134;
const OP_EC_CHOKER_APPLY: u32 = 135;
const OP_EC_FILL: u32 = 136;
const OP_EC_CC_VIGNETTE: u32 = 137;
const OP_EC_MOTION_TILE: u32 = 138;
const OP_EC_CC_RADIAL_FAST: u32 = 139;
const OP_EC_RADIAL_BLUR: u32 = 140;
const OP_EC_KEYLIGHT_MATTE: u32 = 141;
const OP_EC_KEYLIGHT_APPLY: u32 = 142;
const OP_EC_FRACTAL_NOISE: u32 = 143;
const OP_EC_ADD_GRAIN: u32 = 144;

type Target = (wgpu::Texture, wgpu::TextureView);

struct CachedTex<T> {
    _keep: Arc<T>,
    _tex: wgpu::Texture,
    view: wgpu::TextureView,
    last_used: u64,
}

fn evict_lru_tex<K: Eq + std::hash::Hash + Clone, T>(cache: &mut HashMap<K, CachedTex<T>>, limit: usize) {
    while cache.len() >= limit {
        let Some(oldest_key) = cache.iter().min_by_key(|(_, v)| v.last_used).map(|(k, _)| k.clone()) else {
            break;
        };
        cache.remove(&oldest_key);
    }
}

pub(crate) struct FxStage {
    px: wgpu::ComputePipeline,
    run: wgpu::ComputePipeline,
    bgl: wgpu::BindGroupLayout,
    /// Draws a layer's source into a working texture (`composite.wgsl` `fs`, no blending).
    source: wgpu::RenderPipeline,
    pool: HashMap<(u32, u32), Vec<Target>>,
    used: HashSet<(u32, u32)>,
    lut_cache: HashMap<usize, CachedTex<filmcraft_color::Lut3d>>,
    curve_cache: HashMap<usize, CachedTex<Vec<[f32; 4]>>>,
    mask_cache: HashMap<usize, CachedTex<Vec<f32>>>,
    flat_mask_cache: HashMap<(usize, u32, u32), CachedTex<Vec<filmcraft_render::mask::FlatMask>>>,
    gpu_mask: crate::GpuMask,
    cache_tick: u64,
    uniform_buffers: Vec<wgpu::Buffer>,
    uniform_buffer_idx: usize,
    /// Open [`begin_frame`](Self::begin_frame)s.
    frames: u32,
    /// Working textures created so far (a steady stream of frames creates none).
    created: u64,
}

/// One compute pass of a job.
struct Dispatch {
    run: bool,
    bg: wgpu::BindGroup,
    groups: (u32, u32),
}

/// The recorded work of one layer's effects (bind groups made; recorded into the frame's encoder
/// right before the layer is drawn, so layers can share pooled textures).
pub(crate) struct FxJob {
    source_bg: wgpu::BindGroup,
    source_target: wgpu::TextureView,
    dispatches: Vec<Dispatch>,
    /// The texture holding the result.
    pub(crate) result: wgpu::TextureView,
    pub(crate) result_texture: wgpu::Texture,
}

/// One pass before texture routing: entry point, op code, integer and float parameters.
struct Step {
    run: bool,
    code: u32,
    i1: [u32; 4],
    p: [f32; 32],
    /// Combine with the preserved original in `orig` (Unsharp Mask or HSL Secondary apply).
    combine: bool,
    /// Keeps `orig` untouched across intermediate passes (Unsharp blur or HSL key/denoise/blur).
    preserve_orig: bool,
    /// Bokeh Blur's gather: its kernel (`filmcraft_render::vfx::bokeh_kernel`), read as the aux
    /// texture.
    kernel: Vec<(i32, i32, f32)>,
    lut: Option<Arc<filmcraft_color::Lut3d>>,
    curves: Option<LumetriCurveTable>,
    warper: Option<ColorWarperTable>,
    samples_3d: Option<Arc<Vec<[f32; 4]>>>,
    aux_image: Option<filmcraft_render::gpufx::AuxRgbaImage>,
    /// Save `dst` into `saved_key` after this pass.
    save_key: bool,
    /// Bind `saved_key` to `mask_tex` on this pass and release it afterwards.
    use_key: bool,
    /// First pass of a masked op: save `cur` into `mask_stack`.
    mask_save: bool,
    /// Closing pass of a masked op: mix `cur` with saved original from `mask_stack` using `mask`.
    mask_mix: bool,
    mask: Option<MaskCoverage>,
    /// DAG register routing (`ColorDagOp`).
    dag_save_zero: bool,
    dag_load_cur: Option<u8>,
    dag_aux: Option<u8>,
    dag_mask: Option<u8>,
    dag_save: Option<u8>,
    dag_final_cur: Option<u8>,
}

fn step(code: u32, i1: [u32; 4], p: &[f32]) -> Step {
    let mut q = [0.0; 32];
    for (d, s) in q.iter_mut().zip(p) {
        *d = *s;
    }
    Step {
        run: false,
        code,
        i1,
        p: q,
        combine: false,
        preserve_orig: false,
        kernel: Vec::new(),
        lut: None,
        curves: None,
        warper: None,
        samples_3d: None,
        aux_image: None,
        save_key: false,
        use_key: false,
        mask_save: false,
        mask_mix: false,
        mask: None,
        dag_save_zero: false,
        dag_load_cur: None,
        dag_aux: None,
        dag_mask: None,
        dag_save: None,
        dag_final_cur: None,
    }
}

/// Texels a row of a kernel texture holds.
const KERNEL_ROW: usize = 64;

/// Bokeh Blur's kernel as a texture: entry `k` at (`k` % [`KERNEL_ROW`], `k` / [`KERNEL_ROW`]),
/// (dx, dy, weight, 0). At most 2500 entries: 40 rows.
fn kernel_texture(device: &wgpu::Device, queue: &wgpu::Queue, kernel: &[(i32, i32, f32)]) -> wgpu::TextureView {
    let rows = kernel.len().div_ceil(KERNEL_ROW).max(1);
    let mut texels = vec![0f32; rows * KERNEL_ROW * 4];
    for (t, &(dx, dy, wt)) in texels.as_chunks_mut::<4>().0.iter_mut().zip(kernel) {
        *t = [dx as f32, dy as f32, wt, 0.0];
    }
    let size = wgpu::Extent3d { width: KERNEL_ROW as u32, height: rows as u32, depth_or_array_layers: 1 };
    let t = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("filmcraft-fx-kernel"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba32Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let bytes: Vec<u8> = texels.iter().flat_map(|v| v.to_le_bytes()).collect();
    queue.write_texture(
        t.as_image_copy(),
        &bytes,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some((KERNEL_ROW * 16) as u32), rows_per_image: Some(rows as u32) },
        size,
    );
    t.create_view(&Default::default())
}

/// Box passes along x (vertical = false) or y for the radii (radius 0 is a no-op on the CPU).
fn boxes(radii: &[u32], vertical: bool, repeat: bool, out: &mut Vec<Step>) {
    for &r in radii.iter().filter(|r| **r > 0) {
        let mut s = step(OP_BOX, [r, repeat as u32, vertical as u32, 0], &[]);
        s.run = r > BOX_PER_PIXEL_MAX;
        out.push(s);
    }
}

fn motion_resample_step(samples: &[filmcraft_render::gpufx::Resample; 5]) -> Step {
    let mut p = [0.0f32; 32];
    let mut mask = 0u32;
    for (i, r) in samples.iter().enumerate() {
        if let Some(m) = &r.inv {
            mask |= 1u32 << i;
            let base = i * 6;
            p[base] = m.a as f32;
            p[base + 1] = m.b as f32;
            p[base + 2] = m.c as f32;
            p[base + 3] = m.d as f32;
            p[base + 4] = m.e as f32;
            p[base + 5] = m.f as f32;
        }
    }
    step(OP_MOTION_RESAMPLE, [mask, 0, 0, 0], &p)
}

fn motion_resample_chunk(samples: &[filmcraft_render::gpufx::Resample], ops: &[f32], mode: u32) -> Step {
    let mut p = [0.0f32; 32];
    let mut mask = 0u32;
    for (i, (r, &op)) in samples.iter().zip(ops.iter()).enumerate() {
        if let Some(m) = &r.inv {
            mask |= 1u32 << i;
            let base = i * 6;
            p[base] = m.a as f32;
            p[base + 1] = m.b as f32;
            p[base + 2] = m.c as f32;
            p[base + 3] = m.d as f32;
            p[base + 4] = m.e as f32;
            p[base + 5] = m.f as f32;
            p[24 + i] = op;
        }
    }
    step(OP_MOTION_RESAMPLE, [mask, mode, 0, 0], &p)
}

fn rgb_split_steps(radial: bool, p: [f32; 7], out: &mut Vec<Step>) {
    if p[0].abs() >= 1e-3 {
        out.push(step(OP_RGB_SPLIT, [radial as u32, 0, 0, 0], &p));
    }
}

fn lens_flare_step(p0: [f32; 7], lens: u32, ghosts: u32, ghost_tr: &[[f32; 2]; 8]) -> Step {
    let mut p = [0.0f32; 32];
    p[..7].copy_from_slice(&p0);
    for (i, &[t, r]) in ghost_tr.iter().enumerate() {
        p[8 + i * 2] = t;
        p[9 + i * 2] = r;
    }
    step(OP_LENS_FLARE, [lens, ghosts, 0, 0], &p)
}

fn clone_grid_steps(cols: u32, rows: u32, mirror: bool, p: [f32; 4], out: &mut Vec<Step>) {
    if cols > 1 || rows > 1 {
        out.push(step(OP_CLONE, [cols, rows, mirror as u32, 0], &p));
    }
}

/// The passes of an op on a `w`×`h` working image (empty: no-op). Unsharp's blur passes come
/// first, then the combine.
fn fastbox_frac_steps(r: u32, frac: f32, it: usize, dims: u32, repeat: bool, out: &mut Vec<Step>) {
    let rx1 = if dims == 2 { Vec::new() } else { vec![r + 1; it] };
    let ry1 = if dims == 1 { Vec::new() } else { vec![r + 1; it] };
    if r == 0 {
        let start = out.len();
        boxes(&rx1, false, repeat, out);
        boxes(&ry1, true, repeat, out);
        for s in &mut out[start..] {
            s.preserve_orig = true;
        }
        let mut mix = step(OP_FASTBOX_MIX, [1, 0, 0, 0], &[frac]);
        mix.combine = true;
        out.push(mix);
    } else {
        let rx0 = if dims == 2 { Vec::new() } else { vec![r; it] };
        let ry0 = if dims == 1 { Vec::new() } else { vec![r; it] };
        let start0 = out.len();
        boxes(&rx0, false, repeat, out);
        boxes(&ry0, true, repeat, out);
        for s in &mut out[start0..] {
            s.preserve_orig = true;
        }
        if let Some(last) = out.last_mut() {
            last.save_key = true;
        }
        let mut rest = step(OP_RESTORE_ORIG, [0; 4], &[]);
        rest.combine = true;
        out.push(rest);
        boxes(&rx1, false, repeat, out);
        boxes(&ry1, true, repeat, out);
        let mut mix = step(OP_FASTBOX_MIX, [0, 0, 0, 0], &[frac]);
        mix.use_key = true;
        out.push(mix);
    }
}

fn emit_resample_steps(r: &filmcraft_render::gpufx::Resample, w: u32, h: u32, out: &mut Vec<Step>) {
    let op = if (r.opacity - 1.0).abs() < 1e-6 { 1.0 } else { r.opacity };
    match (&r.inv, r.rect[0]) {
        (Some(forward), u32::MAX) => {
            let mut m = *forward;
            let (mut cur_w, mut cur_h) = (w, h);
            for _ in 0..16 {
                let sx = (m.a * m.a + m.b * m.b).sqrt();
                let sy = (m.c * m.c + m.d * m.d).sqrt();
                let minify = 1.0 / sx.min(sy).max(1e-6);
                if !(minify >= 2.0 && cur_w >= 4 && cur_h >= 4) {
                    break;
                }
                out.push(step(OP_DOWNSAMPLE_2X, [cur_w, cur_h, 0, 0], &[]));
                cur_w = (cur_w / 2).max(1);
                cur_h = (cur_h / 2).max(1);
                m = m.then_apply(&filmcraft_geom::Affine::scale(2.0, 2.0));
            }
            if let Some(inv) = m.inverse() {
                let b = m.bounds(&filmcraft_geom::Rect::new(0.0, 0.0, cur_w as f64, cur_h as f64));
                let y0 = (b.y.floor().max(0.0) as u32).min(h);
                let y1 = (b.bottom().ceil().max(0.0) as u32).min(h);
                let x0 = (b.x.floor().max(0.0) as u32).min(w);
                let x1 = (b.right().ceil().max(0.0) as u32).min(w);
                let rect = [x0, x1, y0.min(y1), y1];
                out.push(step(
                    OP_RESAMPLE,
                    rect,
                    &[inv.a as f32, inv.b as f32, inv.c as f32, inv.d as f32, inv.e as f32, inv.f as f32, op, 1.0, cur_w as f32, cur_h as f32],
                ));
            } else {
                out.push(step(OP_RESAMPLE, [0; 4], &[0.0; 8]));
            }
        }
        (Some(m), _) => out.push(step(OP_RESAMPLE, r.rect, &[m.a as f32, m.b as f32, m.c as f32, m.d as f32, m.e as f32, m.f as f32, op, 1.0])),
        (None, _) => out.push(step(OP_RESAMPLE, [0; 4], &[0.0; 8])),
    }
}

fn emit_accum_resamples(samples: &[filmcraft_render::gpufx::Resample], opacities: &[f32], w: u32, h: u32, out: &mut Vec<Step>) {
    let start = out.len();
    let inv_n = 1.0 / samples.len().max(1) as f32;
    let mut z = step(OP_DAG_ZERO, [0; 4], &[]);
    z.dag_save_zero = true;
    z.dag_save = Some(1);
    out.push(z);
    for (r, &op) in samples.iter().zip(opacities.iter()) {
        if r.inv.is_none() {
            continue;
        }
        let s0 = out.len();
        emit_resample_steps(r, w, h, out);
        if let Some(first) = out.get_mut(s0) {
            first.dag_load_cur = Some(0);
        }
        let mut acc = step(OP_ACCUM_WEIGHTED, [0; 4], &[op * inv_n]);
        acc.dag_aux = Some(1);
        acc.dag_save = Some(1);
        out.push(acc);
    }
    if out.len() > start
        && let Some(last) = out.last_mut()
    {
        last.dag_final_cur = Some(1);
    }
}

fn transform_motion_blur_steps(samples: &[filmcraft_render::gpufx::Resample; 7], opacities: &[f32; 7], w: u32, h: u32, out: &mut Vec<Step>) {
    if samples.iter().any(|r| r.rect[0] == u32::MAX) {
        emit_accum_resamples(samples, opacities, w, h, out);
        return;
    }
    let mut s0 = motion_resample_chunk(&samples[..4], &opacities[..4], 1);
    s0.preserve_orig = true;
    s0.save_key = true;
    out.push(s0);
    let mut rest = step(OP_RESTORE_ORIG, [0; 4], &[]);
    rest.combine = true;
    out.push(rest);
    let mut s1 = motion_resample_chunk(&samples[4..], &opacities[4..], 2);
    s1.use_key = true;
    out.push(s1);
}

fn ec_glow_steps(op: &FxOp, out: &mut Vec<Step>) {
    if let FxOp::EcGlow { thr, intensity, alpha_based, use_colors, ca, cb, looping, loops, phase, mid, mode, glow_op, rx, ry } = op {
        let mut ext = step(
            OP_EC_GLOW_EXTRACT,
            [u32::from(*alpha_based), u32::from(*use_colors), *looping, 0],
            &[*thr, *loops, *phase, *mid, ca[0], ca[1], ca[2], 0.0, cb[0], cb[1], cb[2]],
        );
        ext.preserve_orig = true;
        out.push(ext);
        let blur_start = out.len();
        boxes(rx, false, false, out);
        boxes(ry, true, false, out);
        for s in &mut out[blur_start..] {
            s.preserve_orig = true;
        }
        let mut comb = step(OP_EC_GLOW_COMBINE, [*mode, u32::from(*alpha_based), *glow_op, 0], &[*intensity]);
        comb.combine = true;
        out.push(comb);
    }
}

fn channel_blur_steps(rx: &[Vec<u32>; 4], ry: &[Vec<u32>; 4], repeat: bool, out: &mut Vec<Step>) {
    if (0..4).all(|c| rx[c].is_empty() && ry[c].is_empty()) {
        return;
    }
    let mut init = step(OP_CHANNEL_COPY, [4, 0, 0, 0], &[]);
    init.dag_save_zero = true;
    init.dag_save = Some(1);
    out.push(init);
    for ch in 0..4 {
        if rx[ch].is_empty() && ry[ch].is_empty() {
            continue;
        }
        let s0 = out.len();
        boxes(&rx[ch], false, repeat, out);
        boxes(&ry[ch], true, repeat, out);
        if let Some(first) = out.get_mut(s0) {
            first.dag_load_cur = Some(0);
        }
        let mut copy = step(OP_CHANNEL_COPY, [ch as u32, 0, 0, 0], &[]);
        copy.dag_aux = Some(1);
        copy.dag_save = Some(1);
        out.push(copy);
    }
    if let Some(last) = out.last_mut() {
        last.dag_final_cur = Some(1);
    }
}

#[allow(clippy::too_many_arguments)]
fn focus_blur_steps(
    active: bool,
    levels: &[(Vec<u32>, Vec<u32>); 4],
    cx: f32,
    cy: f32,
    linear: bool,
    sin_a: f32,
    cos_a: f32,
    size: f32,
    feather: f32,
    show: bool,
    out: &mut Vec<Step>,
) {
    if active {
        let lv = [0.0f32, 0.125, 0.25, 0.5, 1.0];
        let mut prev_slot = 0u8;
        let mut started = false;
        for (idx, (bx, by)) in levels.iter().enumerate() {
            let i = idx + 1;
            let cur_slot = if bx.is_empty() && by.is_empty() {
                0u8
            } else {
                let target = if i % 2 == 1 { 1u8 } else { 3u8 };
                let s0 = out.len();
                boxes(bx, false, true, out);
                boxes(by, true, true, out);
                if let Some(first) = out.get_mut(s0) {
                    if !started {
                        first.dag_save_zero = true;
                        started = true;
                    }
                    first.dag_load_cur = Some(0);
                }
                if let Some(last) = out.last_mut() {
                    last.dag_save = Some(target);
                }
                target
            };
            let mut mix = step(OP_FOCUS_MIX, [i as u32, u32::from(linear), 0, 0], &[cx, cy, sin_a, cos_a, size, feather, lv[idx], lv[i]]);
            if !started {
                mix.dag_save_zero = true;
                started = true;
            }
            mix.dag_load_cur = Some(cur_slot);
            mix.dag_aux = Some(prev_slot);
            if i > 1 {
                mix.dag_mask = Some(2);
            }
            mix.dag_save = Some(2);
            out.push(mix);
            prev_slot = cur_slot;
        }
        if show {
            let mut sh = step(OP_FOCUS_SHOW, [u32::from(linear), 0, 0, 0], &[cx, cy, sin_a, cos_a, size, feather]);
            sh.dag_load_cur = Some(2);
            out.push(sh);
        } else if let Some(last) = out.last_mut() {
            last.dag_final_cur = Some(2);
        }
    } else if show {
        out.push(step(OP_FOCUS_SHOW, [u32::from(linear), 0, 0, 0], &[cx, cy, sin_a, cos_a, size, feather]));
    }
}

#[allow(clippy::too_many_arguments)]
fn long_shadow_steps(
    active: bool,
    dx: f32,
    dy: f32,
    len: f32,
    reach: f32,
    color: [f32; 3],
    opacity: f32,
    fade: bool,
    only: bool,
    blur_rx: &[u32],
    blur_ry: &[u32],
    out: &mut Vec<Step>,
) {
    if !active {
        return;
    }
    let mut init = step(OP_LONG_SHADOW_INIT, [0; 4], &[]);
    init.dag_save_zero = true;
    out.push(init);
    let mut s = 1.0f32;
    while s <= reach * 2.0 {
        out.push(step(OP_LONG_SHADOW_STEP, [0; 4], &[dx, dy, s]));
        s *= 2.0;
    }
    out.push(step(OP_LONG_SHADOW_MASK, [u32::from(fade), 0, 0, 0], &[len, reach, opacity]));
    boxes(blur_rx, false, false, out);
    boxes(blur_ry, true, false, out);
    let mut fin = step(OP_LONG_SHADOW_FINISH, [u32::from(only), 0, 0, 0], &[color[0], color[1], color[2]]);
    fin.dag_aux = Some(0);
    out.push(fin);
}

#[allow(clippy::too_many_arguments)]
fn wonder_glow_steps(
    threshold: f32,
    sat: f32,
    use_color: bool,
    color: [f32; 3],
    boxes_arr: &[(Vec<u32>, Vec<u32>); 3],
    inten: f32,
    screen: bool,
    out: &mut Vec<Step>,
) {
    let mut hi = step(OP_VFX_HIGHLIGHTS, [u32::from(use_color), 0, 0, 0], &[threshold, 0.15, sat, 0.0, color[0], color[1], color[2]]);
    hi.dag_save_zero = true;
    hi.dag_save = Some(1);
    out.push(hi);
    let mut z = step(OP_DAG_ZERO, [0; 4], &[]);
    z.dag_save = Some(2);
    out.push(z);
    for (wgt, (bx, by)) in [0.45f32, 0.35, 0.2].iter().zip(boxes_arr.iter()) {
        let s0 = out.len();
        boxes(bx, false, false, out);
        boxes(by, true, false, out);
        let mut acc = step(OP_ACCUM_WEIGHTED, [0; 4], &[*wgt]);
        acc.dag_aux = Some(2);
        acc.dag_save = Some(2);
        if out.len() > s0 {
            out[s0].dag_load_cur = Some(1);
        } else {
            acc.dag_load_cur = Some(1);
        }
        out.push(acc);
    }
    let mut comp = step(OP_LIGHT_COMPOSITE, [u32::from(screen), 0, 0, 0], &[inten * 1.5, inten * 1.5, inten * 1.5]);
    comp.dag_load_cur = Some(2);
    comp.dag_aux = Some(0);
    out.push(comp);
}

fn echo_glow_steps(threshold: f32, echoes: &[(Vec<u32>, Vec<u32>, f32)], norm: f32, color: [f32; 3], out: &mut Vec<Step>) {
    let mut hi = step(OP_VFX_HIGHLIGHTS, [0; 4], &[threshold, 0.1, 1.0]);
    hi.dag_save_zero = true;
    hi.dag_save = Some(1);
    out.push(hi);
    let mut z = step(OP_DAG_ZERO, [0; 4], &[]);
    z.dag_save = Some(2);
    out.push(z);
    for (bx, by, wgt) in echoes {
        let s0 = out.len();
        boxes(bx, false, false, out);
        boxes(by, true, false, out);
        let mut acc = step(OP_ACCUM_WEIGHTED, [0; 4], &[*wgt]);
        acc.dag_aux = Some(2);
        acc.dag_save = Some(2);
        if out.len() > s0 {
            out[s0].dag_load_cur = Some(1);
        } else {
            acc.dag_load_cur = Some(1);
        }
        out.push(acc);
    }
    let mut comp = step(OP_LIGHT_COMPOSITE, [0, 0, 1, 0], &[norm, norm, norm, 1.0, color[0], color[1], color[2]]);
    comp.dag_load_cur = Some(2);
    comp.dag_aux = Some(0);
    out.push(comp);
}

#[allow(clippy::too_many_arguments)]
fn edge_glow_steps(
    threshold: f32,
    width_rx: &[u32],
    width_ry: &[u32],
    halo_rx: &[u32],
    halo_ry: &[u32],
    inten: f32,
    color: [f32; 3],
    only: bool,
    out: &mut Vec<Step>,
) {
    let mut edge = step(OP_SOBEL_EDGE, [0; 4], &[threshold]);
    edge.dag_save_zero = true;
    out.push(edge);
    if !width_rx.is_empty() || !width_ry.is_empty() {
        boxes(width_rx, false, false, out);
        boxes(width_ry, true, false, out);
        out.push(step(OP_EDGE_CLAMP, [0; 4], &[]));
    }
    if let Some(last) = out.last_mut() {
        last.dag_save = Some(1);
    }
    let s0 = out.len();
    boxes(halo_rx, false, false, out);
    boxes(halo_ry, true, false, out);
    let mut fin = step(OP_EDGE_GLOW_FINISH, [u32::from(only), 0, 0, 0], &[color[0], color[1], color[2], inten]);
    if out.len() > s0 {
        out[s0].dag_load_cur = Some(1);
    } else {
        fin.dag_load_cur = Some(1);
    }
    fin.dag_aux = Some(0);
    fin.dag_mask = Some(1);
    out.push(fin);
}

#[allow(clippy::too_many_arguments)]
fn glint_steps(threshold: f32, rays: u32, len: f32, reach: f32, rot: f32, gain: [f32; 3], color: [f32; 3], colorize: f32, out: &mut Vec<Step>) {
    let mut hi = step(OP_VFX_HIGHLIGHTS, [0; 4], &[threshold, 0.08, 1.0]);
    hi.dag_save_zero = true;
    hi.dag_save = Some(1);
    out.push(hi);
    let mut z = step(OP_DAG_ZERO, [0; 4], &[]);
    z.dag_save = Some(2);
    out.push(z);
    let decay_len = (len * 0.35).max(1.0);
    let a = (-1.0 / decay_len).exp();
    let norm = 1.0 - a;
    let ray_reach = reach * 0.35;
    for i in 0..rays {
        let ang = rot + std::f32::consts::TAU * i as f32 / rays as f32;
        let (dx0, dy0) = (ang.cos(), ang.sin());
        let s0 = out.len();
        let mut n = 1.0f32;
        while n < ray_reach * 3.0 {
            let k = a.powf(n);
            out.push(step(OP_STREAK_STEP, [0; 4], &[dx0 * n, dy0 * n, k]));
            n *= 2.0;
        }
        let mut acc = step(OP_ACCUM_WEIGHTED, [0; 4], &[norm]);
        acc.dag_aux = Some(2);
        acc.dag_save = Some(2);
        if out.len() > s0 {
            out[s0].dag_load_cur = Some(1);
        } else {
            acc.dag_load_cur = Some(1);
        }
        out.push(acc);
    }
    let mut comp = step(OP_LIGHT_COMPOSITE, [0, 0, u32::from(colorize > 0.0), 0], &[gain[0], gain[1], gain[2], colorize, color[0], color[1], color[2]]);
    comp.dag_load_cur = Some(2);
    comp.dag_aux = Some(0);
    out.push(comp);
}

fn volumetric_rays_steps(threshold: f32, center: (f32, f32), len: f32, gain: [f32; 3], only: bool, size: (u32, u32), out: &mut Vec<Step>) {
    let (cx, cy) = center;
    let (w, h) = size;
    let mut hi = step(OP_VFX_HIGHLIGHTS, [0; 4], &[threshold, 0.1, 1.0]);
    hi.dag_save_zero = true;
    out.push(hi);
    let (mut cur_w, mut cur_h) = (w, h);
    let mut down = 1.0f32;
    for _ in 0..16 {
        if cur_w <= 960 {
            break;
        }
        out.push(step(OP_DOWNSAMPLE_2X, [cur_w, cur_h, 0, 0], &[]));
        cur_w = (cur_w / 2).max(1);
        cur_h = (cur_h / 2).max(1);
        down *= 2.0;
    }
    out.push(step(OP_VOLUMETRIC_RAYS, [cur_w, cur_h, 0, 0], &[cx / down, cy / down, len]));
    if down > 1.0 {
        let m = filmcraft_geom::Affine::scale(w as f64 / cur_w as f64, h as f64 / cur_h as f64);
        if let Some(inv) = m.inverse() {
            out.push(step(
                OP_RESAMPLE,
                [0, w, 0, h],
                &[inv.a as f32, inv.b as f32, inv.c as f32, inv.d as f32, inv.e as f32, inv.f as f32, 1.0, 1.0, cur_w as f32, cur_h as f32],
            ));
        }
    }
    let mut comp = step(OP_LIGHT_COMPOSITE, [0, u32::from(only), 0, 0], &[gain[0], gain[1], gain[2]]);
    comp.dag_aux = Some(0);
    out.push(comp);
}

fn spacer_steps(op: &FxOp, w: u32, h: u32, out: &mut Vec<Step>) {
    if let FxOp::Spacer { resample, x0, y0, x1, y1, radius, fill, fill_color } = op {
        emit_resample_steps(resample, w, h, out);
        if *radius > 0.0 || *fill {
            out.push(step(OP_SPACER_FINISH, [u32::from(*fill), 0, 0, 0], &[*x0, *y0, *x1, *y1, *radius, fill_color[0], fill_color[1], fill_color[2]]));
        }
    }
}

fn ec_color_and_blur_steps(op: &FxOp, out: &mut Vec<Step>) {
    match op {
        FxOp::EcBrightnessContrast { br, ct, legacy } if *br != 0.0 || *ct != 0.0 => {
            out.push(step(OP_EC_BRIGHTNESS_CONTRAST, [u32::from(*legacy), 0, 0, 0], &[*br, *ct]));
        }
        FxOp::EcTritone { hi, mid, sh, blend } => {
            out.push(step(OP_EC_TRITONE, [0; 4], &[hi[0], hi[1], hi[2], *blend, mid[0], mid[1], mid[2], 0.0, sh[0], sh[1], sh[2]]));
        }
        FxOp::EcBlackWhite { weights, tint, tint_color } => {
            out.push(step(
                OP_EC_BLACKWHITE,
                [u32::from(*tint), 0, 0, 0],
                &[weights[0], weights[1], weights[2], weights[3], weights[4], weights[5], tint_color[0], tint_color[1], tint_color[2]],
            ));
        }
        FxOp::EcVibrance { vib, sat } => out.push(step(OP_EC_VIBRANCE, [0; 4], &[*vib, *sat])),
        FxOp::EcExposure { gain, offset, gamma, bypass } => {
            out.push(step(
                OP_EC_EXPOSURE,
                [u32::from(*bypass), 0, 0, 0],
                &[gain[0], gain[1], gain[2], 0.0, offset[0], offset[1], offset[2], 0.0, gamma[0], gamma[1], gamma[2]],
            ));
        }
        FxOp::EcHueSat { hue, sat, light, colorize, ch, cs, cl, ranges, n_ranges } => {
            let mut s = step(OP_EC_HUESAT, [u32::from(*colorize), *n_ranges, 0, 0], &[*hue, *sat, *light, 0.0, *ch, *cs, *cl]);
            s.samples_3d = ranges.clone();
            out.push(s);
        }
        FxOp::EcCurves { lut: Some(aux) } => {
            let mut s = step(OP_EC_CURVES, [0; 4], &[]);
            s.aux_image = Some(aux.clone());
            out.push(s);
        }
        FxOp::EcUnmult { white, level, soft, decon, clip } => {
            out.push(step(OP_EC_UNMULT, [u32::from(*white), u32::from(*decon), u32::from(*clip), 0], &[*level, *soft]));
        }
        FxOp::EcSpill { key, amt, accurate } => {
            out.push(step(OP_EC_SPILL, [u32::from(*accurate), 0, 0, 0], &[key[0], key[1], key[2], *amt]));
        }
        FxOp::EcFill { color, invert, opacity } => {
            out.push(step(OP_EC_FILL, [u32::from(*invert), 0, 0, 0], &[color[0], color[1], color[2], *opacity]));
        }
        FxOp::EcCcVignette { amt, cx, cy, dist, pin } if *amt != 0.0 => {
            out.push(step(OP_EC_CC_VIGNETTE, [0; 4], &[*amt, *cx, *cy, *dist, *pin]));
        }
        FxOp::EcMotionTile { tcx, tcy, tw, th, mirror, phase, hshift } => {
            out.push(step(OP_EC_MOTION_TILE, [u32::from(*mirror), u32::from(*hshift), 0, 0], &[*tcx, *tcy, *tw, *th, *phase]));
        }
        FxOp::EcCcRadialFast { cx, cy, s, mode } if *s > 0.0 => {
            out.push(step(OP_EC_CC_RADIAL_FAST, [*mode, 0, 0, 0], &[*cx, *cy, *s]));
        }
        FxOp::EcRadialBlur { cx, cy, amount, zoom } if amount.abs() >= 1e-6 => {
            out.push(step(OP_EC_RADIAL_BLUR, [u32::from(*zoom), 0, 0, 0], &[*cx, *cy, *amount]));
        }
        _ => {}
    }
}

fn ec_adv_spill_steps(op: &FxOp, w: u32, h: u32, out: &mut Vec<Step>) {
    let FxOp::EcAdvSpill { ultra, amt, range, luma, key, key_hue, tol, desat, neutral } = op else { return };
    if *ultra {
        out.push(step(OP_EC_ADV_SPILL, [1, 0, 0, 0], &[*amt, *range, *luma, *tol, key[0], key[1], key[2], *key_hue, *desat, *neutral]));
        return;
    }
    let mut ex = step(OP_EC_ADV_SPILL_EXCESS, [0; 4], &[]);
    ex.dag_save_zero = true;
    out.push(ex);
    let (mut cur_w, mut cur_h) = (w, h);
    for _ in 0..16 {
        if cur_w <= 1 && cur_h <= 1 {
            break;
        }
        out.push(step(OP_DOWNSAMPLE_2X, [cur_w, cur_h, 0, 0], &[]));
        cur_w = (cur_w / 2).max(1);
        cur_h = (cur_h / 2).max(1);
    }
    if let Some(last) = out.last_mut() {
        last.dag_save = Some(1);
    }
    let mut ap = step(OP_EC_ADV_SPILL, [0, 0, 0, 0], &[*amt, *range, *luma, *tol, key[0], key[1], key[2], *key_hue, *desat, *neutral]);
    ap.dag_load_cur = Some(0);
    ap.dag_aux = Some(1);
    out.push(ap);
}

fn ec_simple_choker_steps(choke: f32, matte_view: bool, out: &mut Vec<Step>) {
    if choke.abs() <= 1e-6 {
        if matte_view {
            let mut ap = step(OP_EC_CHOKER_APPLY, [2, 1, 0, 0], &[0.0]);
            ap.dag_save_zero = true;
            ap.dag_aux = Some(0);
            out.push(ap);
        }
        return;
    }
    let dilate = u32::from(choke < 0.0);
    let rad = choke.abs();
    let r0 = rad.floor() as u32;
    let frac = rad - r0 as f32;
    let mut init = step(OP_ALPHA_EXTRACT, [0; 4], &[]);
    init.dag_save_zero = true;
    init.dag_save = Some(1);
    out.push(init);
    if r0 > 0 {
        out.push(step(OP_EC_CHOKER_MORPH, [r0, dilate, 0, 0], &[]));
        out.push(step(OP_EC_CHOKER_MORPH, [r0, dilate, 1, 0], &[]));
    }
    if let Some(last) = out.last_mut() {
        last.dag_save = Some(2);
    }
    if frac >= 1e-4 {
        let mut mx = step(OP_EC_CHOKER_MORPH, [r0 + 1, dilate, 0, 0], &[]);
        mx.dag_load_cur = Some(1);
        out.push(mx);
        out.push(step(OP_EC_CHOKER_MORPH, [r0 + 1, dilate, 1, 0], &[]));
        let mut ap = step(OP_EC_CHOKER_APPLY, [1, u32::from(matte_view), 0, 0], &[frac]);
        ap.dag_aux = Some(0);
        ap.dag_mask = Some(2);
        out.push(ap);
    } else {
        let mut ap = step(OP_EC_CHOKER_APPLY, [0, u32::from(matte_view), 0, 0], &[0.0]);
        ap.dag_load_cur = Some(2);
        ap.dag_aux = Some(0);
        out.push(ap);
    }
}

fn ec_fractal_noise_steps(n: &filmcraft_render::gpufx::EcFractalNoiseOp, out: &mut Vec<Step>) {
    let flags = n.kind
        | (n.noise_type << 8)
        | (n.overflow << 12)
        | (u32::from(n.invert) << 16)
        | (u32::from(n.sub_rotation) << 17)
        | (u32::from(n.cycle.is_some()) << 18);
    let cyc = n.cycle.unwrap_or([0.0, 1.0, 0.0]);
    let mut st = step(
        OP_EC_FRACTAL_NOISE,
        [flags, n.seed, n.n_oct, n.mode],
        &[n.contrast, n.brightness, n.rot.0, n.rot.1, n.size[0], n.size[1], n.norm, n.opacity, n.blend, cyc[0], cyc[1], cyc[2]],
    );
    st.aux_image = Some(n.octaves.clone());
    out.push(st);
}

fn ec_add_grain_steps(g: &filmcraft_render::gpufx::EcAddGrainOp, out: &mut Vec<Step>) {
    if g.intensity <= 0.0 && g.view != 1 {
        return;
    }
    let flags = g.view | (g.mode << 4) | (u32::from(g.mono) << 8) | (u32::from(g.show_box) << 9);
    let cb_data = vec![
        [g.channel_balance[0][0], g.channel_balance[0][1], g.channel_balance[0][2], 0.0],
        [g.channel_balance[1][0], g.channel_balance[1][1], g.channel_balance[1][2], 0.0],
        [g.channel_balance[2][0], g.channel_balance[2][1], g.channel_balance[2][2], 0.0],
    ];
    let mut st = step(
        OP_EC_ADD_GRAIN,
        [flags, g.seed, 0, 0],
        &[
            g.intensity * 0.25,
            g.size,
            g.aspect,
            g.saturation,
            g.channel_intensity[0],
            g.channel_intensity[1],
            g.channel_intensity[2],
            g.tint_amount,
            g.channel_size[0],
            g.channel_size[1],
            g.channel_size[2],
            g.midpoint,
            g.tint[0],
            g.tint[1],
            g.tint[2],
            g.frame,
            g.tones[0],
            g.tones[1],
            g.tones[2],
            0.0,
            g.balance[0],
            g.balance[1],
            g.balance[2],
            0.0,
            g.preview_rect[0],
            g.preview_rect[1],
            g.preview_rect[2],
            g.preview_rect[3],
            g.box_color[0],
            g.box_color[1],
            g.box_color[2],
            0.0,
        ],
    );
    st.aux_image = Some(filmcraft_render::gpufx::AuxRgbaImage { w: 3, h: 1, texels: Arc::new(cb_data) });
    out.push(st);
}

fn ec_keylight_steps(k: &filmcraft_render::gpufx::EcKeylightOp, out: &mut Vec<Step>) {
    if k.view == 0 {
        return;
    }
    let s = k.screen;
    let pi = if s[1] >= s[0] && s[1] >= s[2] {
        1usize
    } else if s[2] >= s[0] {
        2
    } else {
        0
    };
    let (a, b) = match pi {
        0 => (1usize, 2usize),
        1 => (0, 2),
        _ => (0, 1),
    };
    let (o1, o2) = if s[a] >= s[b] { (a, b) } else { (b, a) };
    let luma = |c: [f32; 3]| c[0] * 0.2126 + c[1] * 0.7152 + c[2] * 0.0722;
    let neut = |c: [f32; 3], bias: [f32; 3]| {
        let l = luma(bias).max(1e-4);
        [c[0] * l / bias[0].max(1e-4), c[1] * l / bias[1].max(1e-4), c[2] * l / bias[2].max(1e-4)]
    };
    let sa = neut(s, k.abias);
    let sd = (sa[pi] - (k.bal * sa[o1] + (1.0 - k.bal) * sa[o2])).max(1e-3);

    let mut matte = step(
        OP_EC_KEYLIGHT_MATTE,
        [pi as u32, o1 as u32, o2 as u32, 0],
        &[s[0], s[1], s[2], k.gain, k.abias[0], k.abias[1], k.abias[2], k.bal, k.cb, k.cw, sd, 0.0],
    );
    matte.dag_save_zero = true;
    out.push(matte);

    let mut has_frac = 0u32;
    let mut frac = 0.0f32;
    if k.sg.abs() > 1e-4 {
        let dilate = u32::from(k.sg > 0.0);
        let rad = k.sg.abs();
        let r0 = rad.floor() as u32;
        frac = rad - r0 as f32;
        if let Some(last) = out.last_mut() {
            last.dag_save = Some(1);
        }
        if r0 > 0 {
            out.push(step(OP_EC_CHOKER_MORPH, [r0, dilate, 0, 0], &[]));
            out.push(step(OP_EC_CHOKER_MORPH, [r0, dilate, 1, 0], &[]));
        }
        if frac >= 1e-4 {
            if let Some(last) = out.last_mut() {
                last.dag_save = Some(2);
            }
            let mut mx = step(OP_EC_CHOKER_MORPH, [r0 + 1, dilate, 0, 0], &[]);
            mx.dag_load_cur = Some(1);
            out.push(mx);
            out.push(step(OP_EC_CHOKER_MORPH, [r0 + 1, dilate, 1, 0], &[]));
            has_frac = 1;
        }
    }
    if has_frac == 0 {
        boxes(&k.rx, false, true, out);
        boxes(&k.ry, true, true, out);
    }

    let flags = k.view | (u32::from(k.unpremultiply) << 8) | (u32::from(k.fg_cc) << 9) | (k.replace << 10) | (k.src_alpha_mode << 13);
    let idx_pack = (pi as u32) | ((o1 as u32) << 2) | ((o2 as u32) << 4);
    let mut apply = step(
        OP_EC_KEYLIGHT_APPLY,
        [flags, k.fg_sup.0, has_frac, idx_pack],
        &[
            s[0],
            s[1],
            s[2],
            k.gain,
            k.abias[0],
            k.abias[1],
            k.abias[2],
            k.bal,
            k.dbias[0],
            k.dbias[1],
            k.dbias[2],
            sd,
            k.rc[0],
            k.rc[1],
            k.rc[2],
            frac,
            k.fs,
            k.fc,
            k.fbr,
            k.fg_sup.1,
            k.fg_bal[0],
            k.fg_bal[1],
            k.fg_bal[2],
            k.fg_sup.2,
        ],
    );
    apply.dag_aux = Some(0);
    if has_frac != 0 {
        apply.dag_mask = Some(2);
    }
    out.push(apply);
}

fn drop_shadow_steps(op: &FxOp, out: &mut Vec<Step>) {
    if let FxOp::DropShadow { dx, dy, color, opacity, rx, ry, only } = op {
        let start = out.len();
        out.push(step(OP_SHADOW_PREP, [0; 4], &[*dx, *dy, *opacity, 0.0, color[0], color[1], color[2]]));
        boxes(rx, false, false, out);
        boxes(ry, true, false, out);
        if !*only {
            for s in &mut out[start..] {
                s.preserve_orig = true;
            }
            let mut over = step(OP_SHADOW_OVER, [0; 4], &[]);
            over.combine = true;
            out.push(over);
        }
    }
}

fn steps(op: &FxOp, w: u32, h: u32) -> Vec<Step> {
    let mut out = Vec::new();
    match op {
        FxOp::BrightnessContrast { br, co } => out.push(step(OP_BRIGHTNESS_CONTRAST, [0; 4], &[*br, *co])),
        FxOp::ProcAmp { br, co, hue, sat } => out.push(step(OP_PROC_AMP, [0; 4], &[*br, *co, *hue, *sat])),
        FxOp::Tint { black, white, amount } => {
            out.push(step(OP_TINT, [0; 4], &[black[0], black[1], black[2], *amount, white[0], white[1], white[2]]));
        }
        FxOp::BlackWhite => out.push(step(OP_BLACK_WHITE, [0; 4], &[])),
        FxOp::ColorBalance { sh, md, hi, preserve } => {
            out.push(step(OP_COLOR_BALANCE, [*preserve as u32, 0, 0, 0], &[sh[0], sh[1], sh[2], 0.0, md[0], md[1], md[2], 0.0, hi[0], hi[1], hi[2]]))
        }
        FxOp::ThreeWay { sh, md, hi, range, sat } => out.push(step(
            OP_THREE_WAY,
            [op.is_identity_three_way() as u32, 0, 0, 0],
            &[sh[0], sh[1], sh[2], sh[3], md[0], md[1], md[2], md[3], hi[0], hi[1], hi[2], hi[3], range[0], range[1], range[2], range[3], *sat],
        )),
        FxOp::LeaveColor { amount, key_hue, tol, soft } => out.push(step(OP_LEAVE_COLOR, [0; 4], &[*amount, *key_hue, *tol, *soft])),
        FxOp::ChangeToColor { from_hue, to_hue, tol, soft } => out.push(step(OP_CHANGE_TO_COLOR, [0; 4], &[*from_hue, *to_hue, *tol, *soft])),
        FxOp::ColorPass { key, sim, reverse } => out.push(step(OP_COLOR_PASS, [*reverse as u32, 0, 0, 0], &[key[0], key[1], key[2], *sim])),
        FxOp::ColorKey { kycc, tol, soft } => out.push(step(OP_COLOR_KEY, [0; 4], &[kycc[0], kycc[1], kycc[2], *tol, *soft])),
        FxOp::LumaKey { th, cut, invert } => out.push(step(OP_LUMA_KEY, [*invert as u32, 0, 0, 0], &[*th, *cut])),
        FxOp::Gamma { g } => out.push(step(OP_GAMMA, [0; 4], &[*g])),
        FxOp::Levels { ib, iw, ob, ow, g } => out.push(step(OP_LEVELS, [0; 4], &[*ib, *iw, *ob, *ow, *g])),
        FxOp::LevelsFull { channels, clip_mask } => {
            let mut p = [0.0f32; 25];
            for (i, ch) in channels.iter().enumerate() {
                p[i * 5..i * 5 + 5].copy_from_slice(ch);
            }
            out.push(step(OP_LEVELS_FULL, [*clip_mask, 0, 0, 0], &p));
        }
        FxOp::Extract { lo, hi, soft, invert } => out.push(step(OP_EXTRACT, [*invert as u32, 0, 0, 0], &[*lo, *hi, *soft])),
        FxOp::Invert { channel: 4, blend } => out.push(step(OP_INVERT_ALPHA, [0; 4], &[*blend])),
        FxOp::Invert { channel, blend } => out.push(step(OP_INVERT, [*channel, 0, 0, 0], &[*blend])),
        FxOp::Posterize { n } => out.push(step(OP_POSTERIZE, [0; 4], &[*n])),
        FxOp::Gaussian { rx, ry, repeat } => {
            boxes(rx, false, *repeat, &mut out);
            boxes(ry, true, *repeat, &mut out);
        }
        FxOp::FastBoxFrac { r, frac, it, dims, repeat } => fastbox_frac_steps(*r, *frac, *it, *dims, *repeat, &mut out),
        FxOp::DirectionalBlur { dx, dy, steps } => {
            if *steps >= 2 {
                out.push(step(OP_DIRECTIONAL, [*steps, 0, 0, 0], &[*dx, *dy]));
            }
        }
        FxOp::Bokeh { levels, boost, threshold, sides, rot, rr, rings } => {
            if *rings > 0 {
                // `vfx::bokeh` on the top-left part of the working textures: each halving writes
                // the half-size image there, the boost and the gather work in place, and the
                // last pass scales it back up to the whole image.
                let (mut ww, mut wh) = (w, h);
                for _ in 0..*levels {
                    out.push(step(OP_BOKEH_DOWN, [ww, wh, 0, 0], &[]));
                    (ww, wh) = ((ww / 2).max(1), (wh / 2).max(1));
                }
                if *boost > 0.0 {
                    out.push(step(OP_BOKEH_BOOST, [ww, wh, 0, 0], &[*boost, *threshold]));
                }
                let kernel = filmcraft_render::vfx::bokeh_kernel(*sides, *rot, *rr, *rings);
                let mut gather = step(OP_BOKEH, [ww, wh, kernel.len() as u32, 0], &[]);
                gather.kernel = kernel;
                out.push(gather);
                if *levels > 0 {
                    // `Image::transformed` by scale(w / ww, h / wh): its inverse, in f64 as there
                    let m = filmcraft_geom::Affine::scale(w as f64 / ww as f64, h as f64 / wh as f64);
                    if let Some(inv) = m.inverse() {
                        out.push(step(OP_BOKEH_UP, [ww, wh, 0, 0], &[inv.a as f32, inv.d as f32, inv.e as f32, inv.f as f32]));
                    }
                }
            }
        }
        FxOp::Unsharp { rx, ry, amount, threshold } => {
            boxes(rx, false, true, &mut out);
            boxes(ry, true, true, &mut out);
            for s in &mut out {
                s.preserve_orig = true;
            }
            let mut s = step(OP_UNSHARP, [0; 4], &[*amount, *threshold]);
            s.combine = true;
            out.push(s);
        }
        FxOp::Crop { x0, x1, y0, y1, feather } => out.push(step(OP_CROP, [0; 4], &[*x0, *x1, *y0, *y1, *feather])),
        FxOp::Resample(r) => emit_resample_steps(r, w, h, &mut out),
        FxOp::HFlip => out.push(step(OP_HFLIP, [0; 4], &[])),
        FxOp::VFlip => out.push(step(OP_VFLIP, [0; 4], &[])),
        FxOp::Mirror { cx, cy, nx, ny } => out.push(step(OP_MIRROR, [0; 4], &[*cx, *cy, *nx, *ny])),
        FxOp::Offset { dx, dy, blend } => out.push(step(OP_OFFSET, [0; 4], &[*dx, *dy, *blend])),
        FxOp::CornerPin { inv: Some(m), w, h } => {
            out.push(step(OP_CORNER_PIN, [0; 4], &[m[0], m[1], m[2], m[3], m[4], m[5], m[6], m[7], m[8], *w, *h]));
        }
        FxOp::CornerPin { inv: None, .. } => {}
        FxOp::Mosaic { bw, bh, nx, ny, soft } => out.push(step(OP_MOSAIC, [*nx, *ny, 0, 0], &[*bw, *bh, *soft])),
        FxOp::Twirl { cx, cy, ang, rad } => out.push(step(OP_TWIRL, [0; 4], &[*cx, *cy, *ang, *rad])),
        FxOp::WaveWarp { hgt, wid, ux, uy, phase } => out.push(step(OP_WAVE_WARP, [0; 4], &[*hgt, *wid, *ux, *uy, *phase])),
        FxOp::LensDistortion { k, cx, cy, norm } => out.push(step(OP_LENS_DISTORTION, [0; 4], &[*k, *cx, *cy, *norm])),
        FxOp::Spherize { cx, cy, r } => {
            if *r >= 0.5 {
                out.push(step(OP_SPHERIZE, [0; 4], &[*cx, *cy, *r]));
            }
        }
        FxOp::MotionResample(samples) => {
            if samples.iter().any(|r| r.rect[0] == u32::MAX) {
                emit_accum_resamples(samples.as_slice(), &[1.0; 5], w, h, &mut out);
            } else {
                out.push(motion_resample_step(samples));
            }
        }
        FxOp::TransformMotionBlur { samples, opacities } => transform_motion_blur_steps(samples, opacities, w, h, &mut out),
        FxOp::Spacer { .. } => spacer_steps(op, w, h, &mut out),
        FxOp::Strobe { active, color, blend } if *active => out.push(step(OP_STROBE, [0; 4], &[color[0], color[1], color[2], *blend])),
        FxOp::Strobe { .. } => {}
        FxOp::LogoCutout { bg, th, soft, unmult, invert } => {
            out.push(step(OP_LOGO_CUTOUT, [u32::from(*unmult), u32::from(*invert), 0, 0], &[bg[0], bg[1], bg[2], *th, *soft]));
        }
        FxOp::Ramp { sx, sy, vx, vy, len2, sc, ec, radial, opacity } => {
            out.push(step(OP_RAMP, [u32::from(*radial), 0, 0, 0], &[*sx, *sy, *vx, *vy, *len2, *opacity, sc[0], sc[1], sc[2], ec[0], ec[1], ec[2]]));
        }
        FxOp::FourColorGradient { pts, cols, blend_exp, opacity } => {
            out.push(step(
                OP_FOUR_COLOR_GRADIENT,
                [0; 4],
                &[
                    pts[0][0], pts[0][1], pts[1][0], pts[1][1], pts[2][0], pts[2][1], pts[3][0], pts[3][1], cols[0][0], cols[0][1], cols[0][2], *blend_exp,
                    cols[1][0], cols[1][1], cols[1][2], *opacity, cols[2][0], cols[2][1], cols[2][2], 0.0, cols[3][0], cols[3][1], cols[3][2], 0.0,
                ],
            ));
        }
        FxOp::Gradient { sx, sy, vx, vy, l2, sc, ec, shape, scatter, gamma, blend } => {
            out.push(step(
                OP_GRADIENT,
                [*shape, 0, 0, 0],
                &[*sx, *sy, *vx, *vy, *l2, *scatter, *gamma, *blend, sc[0], sc[1], sc[2], sc[3], ec[0], ec[1], ec[2], ec[3]],
            ));
        }
        FxOp::TurbulentDisplace { kind, amount, size, ox, oy, cplx, ex, ey, ez, seed, pin } if amount.abs() >= 1e-4 => {
            out.push(step(OP_TURBULENT_DISPLACE, [*kind, *seed, *pin, 0], &[*amount, *size, *ox, *oy, *cplx, *ex, *ey, *ez]));
        }
        FxOp::TurbulentDisplace { .. } => {}
        FxOp::ChannelBlur { rx, ry, repeat } => channel_blur_steps(rx, ry, *repeat, &mut out),
        FxOp::FocusBlur { active, levels, cx, cy, linear, sin_a, cos_a, size, feather, show } => {
            focus_blur_steps(*active, levels, *cx, *cy, *linear, *sin_a, *cos_a, *size, *feather, *show, &mut out);
        }
        FxOp::Median { r } if *r > 0 => out.push(step(OP_MEDIAN, [*r, 0, 0, 0], &[])),
        FxOp::Median { .. } => {}
        FxOp::LongShadow { active, dx, dy, len, reach, color, opacity, fade, only, blur_rx, blur_ry } => {
            long_shadow_steps(*active, *dx, *dy, *len, *reach, *color, *opacity, *fade, *only, blur_rx, blur_ry, &mut out);
        }
        FxOp::LightLeaks { c1, c2, inten, scale, dx, dy, t, seed, mode } => {
            out.push(step(OP_LIGHT_LEAKS, [*seed, *mode, 0, 0], &[c1[0], c1[1], c1[2], *inten, c2[0], c2[1], c2[2], *scale, *dx, *dy, *t]));
        }
        FxOp::LightingEffects { lights, n_lights, amb, gloss, material, exposure, bump, white_high } => {
            let mut s = step(OP_LIGHTING_EFFECTS, [*n_lights, u32::from(*white_high), 0, 0], &[amb[0], amb[1], amb[2], *gloss, *material, *exposure, *bump]);
            if *n_lights > 0 {
                s.samples_3d = Some(lights.clone());
            }
            out.push(s);
        }
        FxOp::AlphaGlow { rx, ry, bright, sc, ec, use_end, fade } if !rx.is_empty() || !ry.is_empty() => {
            let mut ext = step(OP_ALPHA_EXTRACT, [0; 4], &[]);
            ext.dag_save_zero = true;
            out.push(ext);
            boxes(rx, false, false, &mut out);
            boxes(ry, true, false, &mut out);
            let mut fin = step(OP_ALPHA_GLOW_FINISH, [u32::from(*use_end), u32::from(*fade), 0, 0], &[*bright, sc[0], sc[1], sc[2], ec[0], ec[1], ec[2]]);
            fin.dag_aux = Some(0);
            out.push(fin);
        }
        FxOp::AlphaGlow { .. } => {}
        FxOp::WonderGlow { threshold, sat, use_color, color, boxes: bx, inten, screen } => {
            wonder_glow_steps(*threshold, *sat, *use_color, *color, bx, *inten, *screen, &mut out);
        }
        FxOp::EchoGlow { threshold, echoes, norm, color } => echo_glow_steps(*threshold, echoes, *norm, *color, &mut out),
        FxOp::EdgeGlow { threshold, width_rx, width_ry, halo_rx, halo_ry, inten, color, only } => {
            edge_glow_steps(*threshold, width_rx, width_ry, halo_rx, halo_ry, *inten, *color, *only, &mut out);
        }
        FxOp::Glint { threshold, rays, len, reach, rot, gain, color, colorize } => {
            glint_steps(*threshold, *rays, *len, *reach, *rot, *gain, *color, *colorize, &mut out);
        }
        FxOp::VolumetricRays { threshold, cx, cy, len, gain, only } => {
            volumetric_rays_steps(*threshold, (*cx, *cy), *len, *gain, *only, (w, h), &mut out);
        }
        FxOp::TrackMatte { matte: Some(aux), m, use_luma, reverse } => {
            let mut s = step(OP_TRACK_MATTE, [aux.w, aux.h, u32::from(*use_luma), u32::from(*reverse)], m);
            s.aux_image = Some(aux.clone());
            out.push(s);
        }
        FxOp::TrackMatte { matte: None, .. } => {}
        FxOp::EcBrightnessContrast { .. }
        | FxOp::EcTritone { .. }
        | FxOp::EcBlackWhite { .. }
        | FxOp::EcVibrance { .. }
        | FxOp::EcExposure { .. }
        | FxOp::EcHueSat { .. }
        | FxOp::EcCurves { .. }
        | FxOp::EcUnmult { .. }
        | FxOp::EcSpill { .. }
        | FxOp::EcFill { .. }
        | FxOp::EcCcVignette { .. }
        | FxOp::EcMotionTile { .. }
        | FxOp::EcCcRadialFast { .. }
        | FxOp::EcRadialBlur { .. } => ec_color_and_blur_steps(op, &mut out),
        FxOp::EcAdvSpill { .. } => ec_adv_spill_steps(op, w, h, &mut out),
        FxOp::EcKeylight(k) => ec_keylight_steps(k, &mut out),
        FxOp::EcFractalNoise(n) => ec_fractal_noise_steps(n, &mut out),
        FxOp::EcAddGrain(g) => ec_add_grain_steps(g, &mut out),
        FxOp::EcSimpleChoker { choke, matte_view } => ec_simple_choker_steps(*choke, *matte_view, &mut out),
        FxOp::RgbSplit { amt, radial, ux, uy, cx, cy, maxd, blend } => rgb_split_steps(*radial, [*amt, *ux, *uy, *blend, *cx, *cy, *maxd], &mut out),
        FxOp::LensFlare { cx, cy, scale, core_k, tint_k, lens, ghosts, ghost_tr } => {
            out.push(lens_flare_step([*cx, *cy, *scale, *core_k, tint_k[0], tint_k[1], tint_k[2]], *lens, *ghosts, ghost_tr));
        }
        FxOp::Magnify { cx, cy, mag, r, fe, op, square, mode } => {
            out.push(step(OP_MAGNIFY, [*square as u32, *mode, 0, 0], &[*cx, *cy, *mag, *r, *fe, *op]));
        }
        FxOp::RoundedCrop { l, t, r, b, rad, fe, border, bc } => {
            out.push(step(OP_ROUNDED_CROP, [0; 4], &[*l, *t, *r, *b, *rad, *fe, *border, 0.0, bc[0], bc[1], bc[2]]));
        }
        FxOp::CloneGrid { cols, rows, gap, mirror, tw, th, scale } => clone_grid_steps(*cols, *rows, *mirror, [*gap, *tw, *th, *scale], &mut out),
        FxOp::DropShadow { .. } => drop_shadow_steps(op, &mut out),
        FxOp::Basic3d { n, u, v, focal, z0 } => {
            out.push(step(OP_BASIC_3D, [0; 4], &[n[0], n[1], n[2], *focal, u[0], u[1], u[2], *z0, v[0], v[1], v[2], n[2] * z0]))
        }
        FxOp::Noise { amt, colored, clip, grain, seed } => {
            if *amt > 0.0 {
                out.push(step(OP_NOISE, [*colored as u32, *clip as u32, *seed, 0], &[*amt, *grain]));
            }
        }
        FxOp::UltraKey(uk) => {
            let mut matte = step(OP_ULTRA_KEY_MATTE, [0; 4], &[uk.k[0], uk.k[1], uk.k[2], uk.kmag2, uk.highlight, uk.shadow, uk.tol, uk.pedestal, uk.gain]);
            matte.preserve_orig = true;
            matte.save_key = !uk.choke_rx.is_empty() || !uk.choke_ry.is_empty();
            out.push(matte);
            if !uk.choke_rx.is_empty() || !uk.choke_ry.is_empty() {
                let start = out.len();
                boxes(&uk.choke_rx, false, false, &mut out);
                boxes(&uk.choke_ry, true, false, &mut out);
                for s in &mut out[start..] {
                    s.preserve_orig = true;
                }
                let mut choke = step(OP_ULTRA_KEY_CHOKE, [0; 4], &[uk.choke * 0.5]);
                choke.preserve_orig = true;
                choke.use_key = true;
                out.push(choke);
            }
            if !uk.soften_rx.is_empty() || !uk.soften_ry.is_empty() {
                let start = out.len();
                boxes(&uk.soften_rx, false, false, &mut out);
                boxes(&uk.soften_ry, true, false, &mut out);
                for s in &mut out[start..] {
                    s.preserve_orig = true;
                }
            }
            let mut apply = step(
                OP_ULTRA_KEY_APPLY,
                [uk.output, uk.dom, uk.cc as u32, 0],
                &[uk.contrast, uk.mid, uk.spill, uk.desat, uk.range, uk.sluma, uk.cc_s, uk.cc_h, uk.cc_l],
            );
            apply.combine = true;
            out.push(apply);
        }
        FxOp::AscCdl { slope: s, offset: o, power: p, sat } => {
            out.push(step(OP_ASC_CDL, [0; 4], &[s[0], s[1], s[2], *sat, o[0], o[1], o[2], 0.0, p[0], p[1], p[2]]));
        }
        FxOp::ChannelMix { m } => {
            let p: Vec<f32> = m.iter().flatten().copied().collect();
            out.push(step(OP_CHANNEL_MIX, [0; 4], &p));
        }
        FxOp::ColorReplace { sim, solid, target: t, replace: r, replace_hsl: h } => {
            out.push(step(OP_COLOR_REPLACE, [*solid as u32, 0, 0, 0], &[t[0], t[1], t[2], *sim, r[0], r[1], r[2], 0.0, h[0], h[1], h[2]]))
        }
        FxOp::AlphaAdjust { opacity, ignore, invert, mask_only } => {
            out.push(step(OP_ALPHA_ADJUST, [*ignore as u32, *invert as u32, *mask_only as u32, 0], &[*opacity]));
        }
        FxOp::Vignette { amount, midpoint, roundness, feather, target } => {
            if amount.abs() >= 1e-5 {
                out.push(step(OP_VIGNETTE, [0; 4], &[*amount, *midpoint, *roundness, *feather, target[0], target[1], target[2]]));
            }
        }
        FxOp::VideoLimiter { max, comp, axis, warn, warning_color } => {
            out.push(step(OP_VIDEO_LIMITER, [*axis, *warn as u32, 0, 0], &[*max, *comp, warning_color[0], warning_color[1], warning_color[2]]));
        }
        FxOp::Lumetri(op) => push_lumetri_steps(op, false, &mut out),
        FxOp::ColorDag(dag) => push_color_dag_steps(dag, &mut out),
        FxOp::VfxDag(dag) => push_vfx_dag_steps(dag, w, h, &mut out),
        FxOp::EcGlow { .. } => ec_glow_steps(op, &mut out),
        FxOp::EcTurbulentDisplace { kind, amount, size, off_x, off_y, octaves, evo, cycle, seed, pin, locked } => {
            out.push(step(OP_EC_TURBULENT_DISPLACE, [*kind, *pin, u32::from(*locked), *seed], &[*amount, *size, *off_x, *off_y, *octaves, *evo, *cycle]));
        }
        FxOp::Masked { inner, mask } => {
            if mask.is_valid_for(w, h) {
                let mut inner_steps = steps(inner, w, h);
                if let Some(first) = inner_steps.first_mut() {
                    first.mask_save = true;
                    out.extend(inner_steps);
                    let mut mix_step = step(OP_MASK_MIX, [0; 4], &[]);
                    mix_step.mask_mix = true;
                    mix_step.mask = Some(mask.clone());
                    out.push(mix_step);
                }
            }
        }
        FxOp::OpacityMask(mask) => {
            if mask.is_valid_for(w, h) {
                let mut s = step(OP_OPACITY_MASK, [0; 4], &[]);
                s.mask = Some(mask.clone());
                out.push(s);
            }
        }
        FxOp::AdjustMix { inner, opacity, mask } => {
            let mut inner_steps = Vec::new();
            for op in inner {
                inner_steps.extend(steps(op, w, h));
            }
            if let Some(first) = inner_steps.first_mut() {
                first.mask_save = true;
                out.extend(inner_steps);
                let has_mask = mask.as_ref().is_some_and(|m| m.is_valid_for(w, h));
                let mut mix_step = step(OP_ADJUST_MIX, [u32::from(has_mask), 0, 0, 0], &[opacity.clamp(0.0, 1.0)]);
                mix_step.mask_mix = true;
                if has_mask {
                    mix_step.mask = mask.clone();
                }
                out.push(mix_step);
            }
        }
    }
    out
}

fn push_lumetri_steps(op: &filmcraft_render::gpufx::LumetriOp, dag_unmasked: bool, out: &mut Vec<Step>) {
    let filmcraft_render::gpufx::LumetriOp {
        input_lut,
        look_lut,
        gains,
        exposure,
        contrast,
        pivot,
        color_boost,
        midtone_detail,
        midtone_rx,
        midtone_ry,
        primary_hue,
        hl,
        sh,
        wh,
        bl,
        sat,
        creative_on,
        faded,
        vib,
        st,
        ht,
        vignette_on,
        va,
        vmid,
        vround,
        vfeather,
        aspect,
        look,
        look_k,
        sharpen,
        sharpen_rx,
        sharpen_ry,
        wheels_on,
        grade_model,
        ws,
        wm,
        wh_rgb,
        wo,
        ls,
        lm,
        lh,
        lo,
        log_wheels,
        hdr_wheels,
        rgb_mixer,
        cst,
        sizing,
        curves,
        low_soft,
        high_soft,
        color_slice,
        warper,
        hsl,
        key_gain,
        show_mask,
        node_mask,
        grade_space,
        curves_grade_space,
        hdr_specular,
        ..
    } = op;

    let is_node_key = hsl.as_ref().is_some_and(|h| h.key_scope == 0);
    let is_legacy_sec = hsl.as_ref().is_some_and(|h| h.key_scope == 1);
    let node_highlight = if !dag_unmasked && !is_legacy_sec && (is_node_key || node_mask.is_some()) { *show_mask } else { 0 };
    let need_outer_blend = !dag_unmasked && (is_node_key || node_mask.is_some() || *key_gain < 0.9999 || node_highlight > 0);
    let start_idx = out.len();

    if !dag_unmasked
        && is_node_key
        && let Some(hsl) = hsl
    {
        push_qualifier_refine_steps(hsl, out);
        let mut finish =
            step(OP_NODE_KEY_FINISH, [u32::from(node_mask.is_some()), 1, 0, 0], &[hsl.clean_black, hsl.clean_white, f32::from(hsl.invert_key), *key_gain]);
        finish.preserve_orig = true;
        finish.save_key = true;
        finish.mask = node_mask.clone();
        out.push(finish);
        let mut restore = step(OP_RESTORE_ORIG, [0; 4], &[]);
        restore.combine = true;
        out.push(restore);
    }

    if let Some(lut) = input_lut {
        let mut s = step(
            OP_LUT_3D,
            [lut.size as u32, 0, 0, 0],
            &[lut.domain_min[0], lut.domain_min[1], lut.domain_min[2], 1.0, lut.domain_max[0], lut.domain_max[1], lut.domain_max[2], 0.0],
        );
        s.lut = Some(lut.clone());
        out.push(s);
    }

    let ge = [gains[0] * exposure, gains[1] * exposure, gains[2] * exposure];
    let b0 = -bl * 0.15;
    let w0 = 1.0 - wh * 0.15;
    let sh_k = sh * 0.35;
    let hl_k = hl * 0.35;
    let vround_aspect = filmcraft_render::gpufx::lumetri_vignette_aspect(*aspect, *vround);
    let st_k = [(st[0] - 0.5) * 0.3, (st[1] - 0.5) * 0.3, (st[2] - 0.5) * 0.3];
    let ht_k = [(ht[0] - 0.5) * 0.3, (ht[1] - 0.5) * 0.3, (ht[2] - 0.5) * 0.3];

    let (hdr_mode, hdr_a, hdr_b) = match grade_space {
        filmcraft_color::GradeSpace::Sdr => (0u32, 0.0f32, 0.0f32),
        filmcraft_color::GradeSpace::Pq { norm, .. } => (1u32, *norm, 0.0f32),
        filmcraft_color::GradeSpace::Hlg { white, gamma } => (2u32, *white, *gamma),
    };
    let (chdr_mode, chdr_a, chdr_b) = match curves_grade_space {
        filmcraft_color::GradeSpace::Sdr => (0u32, 0.0f32, 0.0f32),
        filmcraft_color::GradeSpace::Pq { norm, .. } => (1u32, *norm, 0.0f32),
        filmcraft_color::GradeSpace::Hlg { white, gamma } => (2u32, *white, *gamma),
    };
    let p = [
        ge[0],
        ge[1],
        ge[2],
        b0,
        w0,
        sh_k,
        hl_k,
        *contrast,
        *faded,
        *sat,
        *vib,
        *va,
        *vmid,
        *vfeather,
        vround_aspect,
        *pivot,
        st_k[0],
        st_k[1],
        st_k[2],
        *color_boost,
        ht_k[0],
        ht_k[1],
        ht_k[2],
        *primary_hue,
        hdr_a,
        hdr_b,
        *hdr_specular,
        0.0,
    ];
    out.push(step(OP_LUMETRI, [*creative_on as u32, *vignette_on as u32, hdr_mode, 0], &p));

    if let Some(lut) = look_lut {
        if look_k.abs() > 1e-5 {
            let mut s = step(
                OP_LUT_3D,
                [lut.size as u32, chdr_mode, 0, 0],
                &[lut.domain_min[0], lut.domain_min[1], lut.domain_min[2], *look_k, lut.domain_max[0], lut.domain_max[1], lut.domain_max[2], chdr_a, chdr_b],
            );
            s.lut = Some(lut.clone());
            out.push(s);
        }
    } else if *look > 0 && *look <= 8 && look_k.abs() > 1e-5 {
        out.push(step(OP_LUMETRI_LOOK, [*look, chdr_mode, 0, 0], &[*look_k, chdr_a, chdr_b]));
    }

    let lift_k = [ws[0] * 0.3 + ls * 0.3, ws[1] * 0.3 + ls * 0.3, ws[2] * 0.3 + ls * 0.3];
    let gamma_k = [wm[0] * 0.3 + lm * 0.3, wm[1] * 0.3 + lm * 0.3, wm[2] * 0.3 + lm * 0.3];
    let gain_k = [wh_rgb[0] * 0.5 + lh * 0.5, wh_rgb[1] * 0.5 + lh * 0.5, wh_rgb[2] * 0.5 + lh * 0.5];
    let offset_k = [wo[0] * 0.3 + lo * 0.3, wo[1] * 0.3 + lo * 0.3, wo[2] * 0.3 + lo * 0.3];
    let wheels_active = *wheels_on && lift_k.iter().chain(&gamma_k).chain(&gain_k).chain(&offset_k).any(|v| v.abs() > 1e-5);
    if wheels_active {
        let wheels_p = [
            lift_k[0],
            lift_k[1],
            lift_k[2],
            0.0,
            gamma_k[0],
            gamma_k[1],
            gamma_k[2],
            0.0,
            gain_k[0],
            gain_k[1],
            gain_k[2],
            0.0,
            offset_k[0],
            offset_k[1],
            offset_k[2],
            0.0,
            chdr_a,
            chdr_b,
        ];
        out.push(step(OP_COLOR_WHEELS, [*grade_model, chdr_mode, 0, 0], &wheels_p));
    }

    if let Some(lw) = log_wheels.as_deref() {
        let log_p = [
            lw.shadows[0],
            lw.shadows[1],
            lw.shadows[2],
            lw.low_range,
            lw.midtones[0],
            lw.midtones[1],
            lw.midtones[2],
            lw.high_range,
            lw.highlights[0],
            lw.highlights[1],
            lw.highlights[2],
            0.0,
            lw.offset[0],
            lw.offset[1],
            lw.offset[2],
            0.0,
            chdr_a,
            chdr_b,
        ];
        out.push(step(OP_LOG_WHEELS, [chdr_mode, 0, 0, 0], &log_p));
    }

    if let Some(hw) = hdr_wheels.as_deref() {
        let hdr_p = [
            hw.zones[0][0],
            hw.zones[0][1],
            hw.zones[0][2],
            hw.zones[1][0],
            hw.zones[1][1],
            hw.zones[1][2],
            hw.zones[2][0],
            hw.zones[2][1],
            hw.zones[2][2],
            hw.zones[3][0],
            hw.zones[3][1],
            hw.zones[3][2],
            hw.zones[4][0],
            hw.zones[4][1],
            hw.zones[4][2],
            hw.zones[5][0],
            hw.zones[5][1],
            hw.zones[5][2],
            hw.global[0],
            hw.global[1],
            hw.global[2],
            hw.sigma,
            hw.wheel_range,
            0.0,
            chdr_a,
            chdr_b,
        ];
        out.push(step(OP_HDR_WHEELS, [chdr_mode, 0, 0, 0], &hdr_p));
    }

    if let Some(rm) = rgb_mixer.as_deref() {
        let mix_p = [
            rm.mat[0][0],
            rm.mat[0][1],
            rm.mat[0][2],
            0.0,
            rm.mat[1][0],
            rm.mat[1][1],
            rm.mat[1][2],
            0.0,
            rm.mat[2][0],
            rm.mat[2][1],
            rm.mat[2][2],
            0.0,
            chdr_a,
            chdr_b,
        ];
        out.push(step(OP_RGB_MIXER, [chdr_mode, 0, 0, 0], &mix_p));
    }

    let active_mask = curves.as_ref().map_or(0, |ct| ct.active_mask);
    if active_mask != 0 || *low_soft > 1e-5 || *high_soft > 1e-5 {
        let mut s = step(OP_LUMETRI_CURVES, [active_mask, chdr_mode, 0, 0], &[*low_soft, *high_soft, chdr_a, chdr_b]);
        s.curves = curves.clone();
        out.push(s);
    }

    if let Some(cs) = color_slice {
        let mut p = [0.0f32; 26];
        for (i, band) in cs.0.iter().enumerate() {
            p[i * 3] = band[0];
            p[i * 3 + 1] = band[1];
            p[i * 3 + 2] = band[2];
        }
        p[24] = chdr_a;
        p[25] = chdr_b;
        out.push(step(OP_COLOR_SLICE, [chdr_mode, 0, 0, 0], &p));
    }

    if let Some(cw) = warper
        && cw.active_mask != 0
    {
        let mut s = step(OP_COLOR_WARPER, [cw.active_mask, chdr_mode, 0, 0], &[chdr_a, chdr_b]);
        s.warper = Some(cw.clone());
        out.push(s);
    }

    if let Some(c) = cst.as_deref() {
        let p = [
            c.mat[0][0],
            c.mat[0][1],
            c.mat[0][2],
            c.out_luma[0],
            c.mat[1][0],
            c.mat[1][1],
            c.mat[1][2],
            c.out_luma[1],
            c.mat[2][0],
            c.mat[2][1],
            c.mat[2][2],
            c.out_luma[2],
            c.src_peak_nits,
            c.dst_peak_nits,
            0.0,
            0.0,
        ];
        out.push(step(OP_CST, [c.in_gamma, c.out_gamma, c.tone_map, c.gamut_map], &p));
    }

    if let Some(sz) = sizing.as_deref() {
        let p = [sz.pan, sz.tilt, sz.zoom_inv, sz.cos_r, sz.width_inv, sz.height_inv, sz.sin_r, sz.blanking_aspect];
        out.push(step(OP_NODE_SIZING, [u32::from(sz.flip_h), u32::from(sz.flip_v), 0, 0], &p));
    }

    if is_node_key
        && let Some(hsl) = hsl
        && (hsl.htemp.abs() > 1e-4 || hsl.htint.abs() > 1e-4 || (hsl.hsat - 1.0).abs() > 1e-4 || hsl.hshift.abs() > 1e-4)
    {
        out.push(step(OP_HSL_APPLY, [0, 1, 0, 0], &[hsl.htemp, hsl.htint, hsl.hsat, hsl.hshift]));
    } else if !is_node_key && let Some(hsl) = hsl {
        push_qualifier_refine_steps(hsl, out);
        if hsl.clean_black > 1e-4 || hsl.clean_white > 1e-4 || hsl.invert_key {
            let mut finish = step(OP_NODE_KEY_FINISH, [0, 1, 0, 0], &[hsl.clean_black, hsl.clean_white, f32::from(hsl.invert_key), 1.0]);
            finish.preserve_orig = true;
            out.push(finish);
        }
        let mut apply_step = step(OP_HSL_APPLY, [hsl.show_mask, 0, 0, 0], &[hsl.htemp, hsl.htint, hsl.hsat, hsl.hshift]);
        apply_step.combine = true;
        out.push(apply_step);
    }

    if midtone_detail.abs() > 1e-3 && !midtone_rx.is_empty() {
        let start = out.len();
        boxes(midtone_rx, false, true, out);
        boxes(midtone_ry, true, true, out);
        for s in &mut out[start..] {
            s.preserve_orig = true;
        }
        let mut s = step(OP_MIDTONE_DETAIL, [0; 4], &[*midtone_detail]);
        s.combine = true;
        out.push(s);
    }

    if sharpen.abs() > 1e-3 && !sharpen_rx.is_empty() {
        let start = out.len();
        boxes(sharpen_rx, false, true, out);
        boxes(sharpen_ry, true, true, out);
        for s in &mut out[start..] {
            s.preserve_orig = true;
        }
        let mut s = step(OP_UNSHARP, [0; 4], &[sharpen.max(-1.0), 0.0]);
        s.combine = true;
        out.push(s);
    }

    if need_outer_blend {
        if let Some(first) = out.get_mut(start_idx) {
            first.mask_save = true;
        }
        let mut mix_step =
            step(OP_NODE_KEY_MIX, [node_highlight, u32::from(is_node_key || node_mask.is_some()), 0, 0], &[if is_node_key { 1.0 } else { *key_gain }]);
        mix_step.mask_mix = true;
        mix_step.use_key = is_node_key;
        if !is_node_key {
            mix_step.mask = node_mask.clone();
        }
        out.push(mix_step);
    }
}

#[allow(clippy::cognitive_complexity)]
fn push_color_dag_steps(dag: &filmcraft_render::color_graph::ColorDagOp, out: &mut Vec<Step>) {
    use filmcraft_project::{LayerBlendMode, SplitSpace};
    use filmcraft_render::color_graph::{DagInstr, MAX_DAG_SLOTS};

    let dag_start = out.len();
    // Temporary key register when a Corrector needs a key mix but does not export an `out_key` slot.
    let scratch_key_slot = (dag.num_slots as usize).min(MAX_DAG_SLOTS - 1) as u8;

    for instr in &dag.instrs {
        match instr {
            DagInstr::Corrector { in_rgb, in_key, out_rgb, out_key, op, key_input_gain, key_output_gain, key_invert } => {
                let is_node_key = op.hsl.as_ref().is_some_and(|h| h.key_scope == 0);
                let is_legacy_sec = op.hsl.as_ref().is_some_and(|h| h.key_scope == 1);
                let has_local_mask = is_node_key || op.node_mask.is_some();
                let need_key = out_key.is_some()
                    || has_local_mask
                    || in_key.is_some()
                    || *key_invert
                    || (*key_output_gain * op.key_gain) < 0.9999
                    || (!is_legacy_sec && op.show_mask > 0);
                let key_slot = out_key.unwrap_or(scratch_key_slot);

                if need_key {
                    let k_start = out.len();
                    let (clean_b, clean_w, hsl_inv) = if is_node_key && let Some(hsl) = op.hsl.as_deref() {
                        push_qualifier_refine_steps(hsl, out);
                        (hsl.clean_black, hsl.clean_white, hsl.invert_key)
                    } else {
                        (0.0, 0.0, false)
                    };
                    for s in &mut out[k_start..] {
                        s.preserve_orig = false;
                    }
                    let inv_edge = in_key.is_some_and(|(_, inv)| inv);
                    let in_gain = key_input_gain.clamp(0.0, 2.0);
                    let out_gain = (*key_output_gain * op.key_gain).clamp(0.0, 1.0);
                    let mut k_comb = step(
                        OP_DAG_KEY_COMBINE,
                        [u32::from(is_node_key), u32::from(op.node_mask.is_some()), u32::from(in_key.is_some()), u32::from(inv_edge)],
                        &[clean_b, clean_w, f32::from(hsl_inv), in_gain, out_gain, f32::from(*key_invert)],
                    );
                    k_comb.mask = op.node_mask.clone();
                    k_comb.dag_aux = in_key.map(|(ks, _)| ks);
                    k_comb.dag_save = Some(key_slot);
                    out.push(k_comb);
                    if let Some(first_k) = out.get_mut(k_start) {
                        first_k.dag_load_cur = Some(*in_rgb);
                    }
                }

                let rgb_start = out.len();
                push_lumetri_steps(op, true, out);
                if let Some(first_rgb) = out.get_mut(rgb_start) {
                    first_rgb.dag_load_cur = Some(*in_rgb);
                }

                if need_key {
                    let show_mask = if !is_legacy_sec { op.show_mask } else { 0 };
                    let mut mix_s = step(OP_NODE_KEY_MIX, [show_mask, 1, 0, 0], &[1.0]);
                    mix_s.dag_aux = Some(*in_rgb);
                    mix_s.dag_mask = Some(key_slot);
                    mix_s.dag_save = Some(*out_rgb);
                    out.push(mix_s);
                } else if let Some(last_rgb) = out.last_mut() {
                    last_rgb.dag_save = Some(*out_rgb);
                }
            }
            DagInstr::ParallelCombine { base_rgb, branches, out_rgb } => {
                let Some(&first) = branches.first() else { continue };
                let p_start = out.len();
                for (idx, &b_slot) in branches.iter().enumerate().skip(1) {
                    let w_branch = 1.0 / (idx + 1) as f32;
                    let mut s = step(OP_DAG_PARALLEL, [u32::from(base_rgb.is_some()), 0, 0, 0], &[w_branch]);
                    s.dag_aux = Some(b_slot);
                    s.dag_mask = *base_rgb;
                    out.push(s);
                }
                if let Some(first_s) = out.get_mut(p_start) {
                    first_s.dag_load_cur = Some(first);
                }
                if let Some(last_s) = out.last_mut() {
                    last_s.dag_save = Some(*out_rgb);
                }
            }
            DagInstr::LayerComposite { branches, out_rgb } => {
                let Some(&(first_rgb, _, _, _)) = branches.first() else { continue };
                let l_start = out.len();
                for &(top_rgb, top_key, mode, gain) in branches.iter().skip(1) {
                    let mode_code = match mode {
                        LayerBlendMode::Normal => 0,
                        LayerBlendMode::Multiply => 1,
                        LayerBlendMode::Screen => 2,
                        LayerBlendMode::Overlay => 3,
                        LayerBlendMode::SoftLight => 4,
                        LayerBlendMode::HardLight => 5,
                        LayerBlendMode::Add => 6,
                        LayerBlendMode::Subtract => 7,
                        LayerBlendMode::Darken => 8,
                        LayerBlendMode::Lighten => 9,
                        LayerBlendMode::Color => 10,
                        LayerBlendMode::Luminosity => 11,
                    };
                    let inv_k = top_key.is_some_and(|(_, inv)| inv);
                    let mut s = step(OP_DAG_LAYER, [mode_code, u32::from(top_key.is_some()), u32::from(inv_k), 0], &[gain]);
                    s.dag_aux = Some(top_rgb);
                    s.dag_mask = top_key.map(|(ks, _)| ks);
                    out.push(s);
                }
                if let Some(first_s) = out.get_mut(l_start) {
                    first_s.dag_load_cur = Some(first_rgb);
                }
                if let Some(last_s) = out.last_mut() {
                    last_s.dag_save = Some(*out_rgb);
                }
            }
            DagInstr::SplitChannel { in_rgb, space, channel, out_rgb } => {
                let sp = match space {
                    SplitSpace::Rgb => 0,
                    SplitSpace::YCbCr => 1,
                    SplitSpace::Hsl => 2,
                };
                let mut s = step(OP_DAG_SPLIT, [sp, u32::from(*channel), 0, 0], &[]);
                s.dag_load_cur = Some(*in_rgb);
                s.dag_save = Some(*out_rgb);
                out.push(s);
            }
            DagInstr::CombineChannels { in_ch, space, out_rgb } => {
                let sp = match space {
                    SplitSpace::Rgb => 0,
                    SplitSpace::YCbCr => 1,
                    SplitSpace::Hsl => 2,
                };
                let mut s = step(OP_DAG_COMBINE, [sp, 0, 0, 0], &[]);
                s.dag_load_cur = Some(in_ch[0]);
                s.dag_aux = Some(in_ch[1]);
                s.dag_mask = Some(in_ch[2]);
                s.dag_save = Some(*out_rgb);
                out.push(s);
            }
        }
    }
    if let Some(first) = out.get_mut(dag_start) {
        first.dag_save_zero = true;
    }
    if let Some(last) = out.last_mut() {
        last.dag_final_cur = Some(dag.out_rgb);
    }
}

#[allow(clippy::cognitive_complexity)]
fn push_vfx_dag_steps(dag: &filmcraft_render::vfx_dag::VfxDagOp, w: u32, h: u32, out: &mut Vec<Step>) {
    use filmcraft_project::{LayerBlendMode, MergeOperator};
    use filmcraft_render::vfx_dag::{VfxDagInstr, VfxDagMask, VfxDagSettings};

    let dag_start = out.len();
    let apply_mask = |s: &mut Step, settings: &VfxDagSettings| -> u32 {
        match &settings.mask {
            None => 0,
            Some(VfxDagMask::Coverage(cov)) => {
                s.mask = Some(cov.clone());
                1
            }
            Some(VfxDagMask::ImageSlot(slot)) => {
                s.dag_mask = Some(*slot);
                2
            }
        }
    };
    let channels_bits = |ch: [bool; 4]| -> u32 { u32::from(ch[0]) | (u32::from(ch[1]) << 1) | (u32::from(ch[2]) << 2) | (u32::from(ch[3]) << 3) };

    for instr in &dag.instrs {
        match instr {
            VfxDagInstr::Zero { out_slot } => {
                let mut s = step(OP_DAG_ZERO, [0; 4], &[]);
                s.dag_save = Some(*out_slot);
                out.push(s);
            }
            VfxDagInstr::MaskWhite { cov, out_slot } => {
                let mut s = step(OP_DAG_MASK_WHITE, [0; 4], &[]);
                s.mask = Some(cov.clone());
                s.dag_save = Some(*out_slot);
                out.push(s);
            }
            VfxDagInstr::Effect { in_slot, ops, settings, out_slot } => {
                let mut inner = Vec::new();
                for op in ops {
                    inner.extend(steps(op, w, h));
                }
                if let Some(first) = inner.first_mut() {
                    first.dag_load_cur = Some(*in_slot);
                    if settings.is_identity() {
                        if let Some(last) = inner.last_mut() {
                            last.dag_save = Some(*out_slot);
                        }
                        out.extend(inner);
                    } else {
                        out.extend(inner);
                        let mut s = step(
                            OP_DAG_SETTINGS,
                            [0, channels_bits(settings.channels), u32::from(settings.invert_mask), u32::from(settings.multiply_by_mask)],
                            &[settings.blend],
                        );
                        s.i1[0] = apply_mask(&mut s, settings);
                        s.dag_aux = Some(*in_slot);
                        s.dag_save = Some(*out_slot);
                        out.push(s);
                    }
                } else if !settings.is_identity() {
                    let mut s = step(
                        OP_DAG_SETTINGS,
                        [0, channels_bits(settings.channels), u32::from(settings.invert_mask), u32::from(settings.multiply_by_mask)],
                        &[settings.blend],
                    );
                    s.i1[0] = apply_mask(&mut s, settings);
                    s.dag_load_cur = Some(*in_slot);
                    s.dag_aux = Some(*in_slot);
                    s.dag_save = Some(*out_slot);
                    out.push(s);
                }
            }
            VfxDagInstr::Merge { bg_slot, fg_slot, fg_xform, blend_mode, operator, settings, out_slot } => {
                let had_xform = if let Some(xf) = fg_xform {
                    let mut xf_steps = steps(xf, w, h);
                    if let Some(first) = xf_steps.first_mut() {
                        first.dag_load_cur = Some(*fg_slot);
                        out.extend(xf_steps);
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };
                let mode_code = match blend_mode {
                    LayerBlendMode::Normal => 0,
                    LayerBlendMode::Multiply => 1,
                    LayerBlendMode::Screen => 2,
                    LayerBlendMode::Overlay => 3,
                    LayerBlendMode::SoftLight => 4,
                    LayerBlendMode::HardLight => 5,
                    LayerBlendMode::Add => 6,
                    LayerBlendMode::Subtract => 7,
                    LayerBlendMode::Darken => 8,
                    LayerBlendMode::Lighten => 9,
                    LayerBlendMode::Color => 10,
                    LayerBlendMode::Luminosity => 11,
                };
                let op_code = match operator {
                    MergeOperator::Over => 0,
                    MergeOperator::In => 1,
                    MergeOperator::Out => 2,
                    MergeOperator::Atop => 3,
                    MergeOperator::Xor => 4,
                };
                let flags = channels_bits(settings.channels) | (u32::from(settings.invert_mask) << 4) | (u32::from(settings.multiply_by_mask) << 5);
                let mut s = step(OP_DAG_MERGE, [0, mode_code, op_code, flags], &[settings.blend]);
                s.i1[0] = apply_mask(&mut s, settings);
                if !had_xform {
                    s.dag_load_cur = Some(*fg_slot);
                }
                s.dag_aux = Some(*bg_slot);
                s.dag_save = Some(*out_slot);
                out.push(s);
            }
        }
    }

    if let Some(first) = out.get_mut(dag_start) {
        first.dag_save_zero = true;
    }
    if let Some(last) = out.last_mut() {
        last.dag_final_cur = Some(dag.output_slot);
    }
}

fn push_qualifier_refine_steps(hsl: &filmcraft_render::gpufx::HslSecondaryParams, out: &mut Vec<Step>) {
    let sample_count = hsl.samples_3d.len().min(64) as u32;
    let p = [
        hsl.hc,
        hsl.hr,
        hsl.smin,
        hsl.smax,
        hsl.lmin,
        hsl.lmax,
        hsl.soft,
        hsl.sat_soft,
        hsl.luma_soft,
        hsl.rgb_min[0],
        hsl.rgb_min[1],
        hsl.rgb_min[2],
        hsl.rgb_max[0],
        hsl.rgb_max[1],
        hsl.rgb_max[2],
        hsl.rgb_soft,
    ];
    let mut key_step = step(OP_HSL_KEY, [hsl.mode, sample_count, 0, 0], &p);
    key_step.preserve_orig = true;
    if hsl.mode == 3 && !hsl.samples_3d.is_empty() {
        key_step.samples_3d = Some(hsl.samples_3d.clone());
    }
    out.push(key_step);
    if hsl.denoise > 0.0 && hsl.denoise_r > 0 {
        let mut med_step = step(OP_HSL_MEDIAN, [hsl.denoise_r, 0, 0, 0], &[hsl.denoise]);
        med_step.preserve_orig = true;
        out.push(med_step);
    }
    if hsl.in_out.abs() > 1e-3 && hsl.in_out_r > 0 {
        let mut mx = step(OP_HSL_MORPH, [hsl.in_out_r, u32::from(hsl.in_out > 0.0), 0, 0], &[hsl.in_out.abs().min(1.0)]);
        mx.preserve_orig = true;
        out.push(mx);
        let mut my = step(OP_HSL_MORPH, [hsl.in_out_r, u32::from(hsl.in_out > 0.0), 1, 0], &[hsl.in_out.abs().min(1.0)]);
        my.preserve_orig = true;
        out.push(my);
    }
    if !hsl.blur_rx.is_empty() || !hsl.blur_ry.is_empty() {
        let blur_start = out.len();
        boxes(&hsl.blur_rx, false, true, out);
        boxes(&hsl.blur_ry, true, true, out);
        for bs in &mut out[blur_start..] {
            bs.preserve_orig = true;
        }
    }
}

impl FxStage {
    /// Whether `device` can run the stage: compute shaders with 16×16 workgroups and a storage
    /// texture (WebGL2-class devices can't; they render effects on the CPU).
    pub(crate) fn supported(device: &wgpu::Device) -> bool {
        let l = device.limits();
        l.max_storage_textures_per_shader_stage >= 1
            && l.max_compute_invocations_per_workgroup >= 256
            && l.max_compute_workgroup_size_x >= 64
            && l.max_compute_workgroup_size_y >= 16
            && l.max_compute_workgroups_per_dimension >= 1
    }

    pub(crate) fn new(device: &wgpu::Device, queue: &wgpu::Queue, composite: &wgpu::ShaderModule, layer_bgl: &wgpu::BindGroupLayout) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("filmcraft-fx"),
            source: wgpu::ShaderSource::Wgsl(include_str!("fx.wgsl").into()),
        });
        let tex = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                tex(1),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: FX_FORMAT,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
                tex(3),
                tex(4),
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("fx"), bind_group_layouts: &[Some(&bgl)], immediate_size: 0 });
        let compute = |entry: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("fx"),
                layout: Some(&pl),
                module: &shader,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let spl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fx-source"),
            bind_group_layouts: &[Some(layer_bgl)],
            immediate_size: 0,
        });
        let source = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("fx-source"),
            layout: Some(&spl),
            vertex: wgpu::VertexState { module: composite, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: composite,
                entry_point: Some("fs_fx_source"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: FX_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            px: compute("fx_px"),
            run: compute("fx_run"),
            bgl,
            source,
            pool: HashMap::new(),
            used: HashSet::new(),
            lut_cache: HashMap::new(),
            curve_cache: HashMap::new(),
            mask_cache: HashMap::new(),
            flat_mask_cache: HashMap::new(),
            gpu_mask: crate::GpuMask::new(device, queue),
            cache_tick: 0,
            uniform_buffers: Vec::new(),
            uniform_buffer_idx: 0,
            frames: 0,
            created: 0,
        }
    }

    /// Clear pooled textures and cached LUT / curve / mask textures.
    pub(crate) fn trim_uploads(&mut self) {
        self.lut_cache.clear();
        self.curve_cache.clear();
        self.mask_cache.clear();
        self.flat_mask_cache.clear();
        self.pool.clear();
    }

    fn next_cache_tick(&mut self) -> u64 {
        self.cache_tick = self.cache_tick.wrapping_add(1);
        self.cache_tick
    }

    fn lut_texture(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, lut: &Arc<filmcraft_color::Lut3d>) -> wgpu::TextureView {
        let key = Arc::as_ptr(lut) as usize;
        let tick = self.next_cache_tick();
        if let Some(entry) = self.lut_cache.get_mut(&key) {
            entry.last_used = tick;
            return entry.view.clone();
        }
        evict_lru_tex(&mut self.lut_cache, 32);
        let size = lut.size as u32;
        let width = size * size;
        let height = size;
        let row_bytes = width * 16;
        let aligned_row_bytes = row_bytes.div_ceil(256) * 256;
        let mut texels = vec![0u8; (aligned_row_bytes * height) as usize];
        for b in 0..size as usize {
            let row_offset = b * (aligned_row_bytes as usize);
            for g in 0..size as usize {
                for r in 0..size as usize {
                    let lut_idx = r + g * (size as usize) + b * (size as usize) * (size as usize);
                    let c = lut.data.get(lut_idx).copied().unwrap_or([0.0, 0.0, 0.0]);
                    let x = (r + g * (size as usize)) * 16;
                    let dst_slice = &mut texels[row_offset + x..row_offset + x + 16];
                    dst_slice[0..4].copy_from_slice(&c[0].to_le_bytes());
                    dst_slice[4..8].copy_from_slice(&c[1].to_le_bytes());
                    dst_slice[8..12].copy_from_slice(&c[2].to_le_bytes());
                    dst_slice[12..16].copy_from_slice(&1.0f32.to_le_bytes());
                }
            }
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("filmcraft-fx-lut3d"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            texture.as_image_copy(),
            &texels,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(aligned_row_bytes), rows_per_image: Some(height) },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
        let view = texture.create_view(&Default::default());
        self.lut_cache.insert(key, CachedTex { _keep: lut.clone(), _tex: texture, view: view.clone(), last_used: tick });
        view
    }

    fn rgba32f_table_texture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texels: &Arc<Vec<[f32; 4]>>,
        width: u32,
        height: u32,
        label: &'static str,
    ) -> wgpu::TextureView {
        let key = Arc::as_ptr(texels) as usize;
        let tick = self.next_cache_tick();
        if let Some(entry) = self.curve_cache.get_mut(&key) {
            entry.last_used = tick;
            return entry.view.clone();
        }
        evict_lru_tex(&mut self.curve_cache, 64);
        let w = width as usize;
        let row_bytes = width * 16;
        let aligned_row_bytes = row_bytes.div_ceil(256) * 256;
        let mut bytes = vec![0u8; (aligned_row_bytes * height) as usize];
        for row in 0..height as usize {
            let row_off = row * (aligned_row_bytes as usize);
            let src_start = row * w;
            for x in 0..w {
                if let Some(c) = texels.get(src_start + x) {
                    let off = row_off + x * 16;
                    if let Some(dst) = bytes.get_mut(off..off + 16) {
                        dst[0..4].copy_from_slice(&c[0].to_le_bytes());
                        dst[4..8].copy_from_slice(&c[1].to_le_bytes());
                        dst[8..12].copy_from_slice(&c[2].to_le_bytes());
                        dst[12..16].copy_from_slice(&c[3].to_le_bytes());
                    }
                }
            }
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            texture.as_image_copy(),
            &bytes,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(aligned_row_bytes), rows_per_image: Some(height) },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
        let view = texture.create_view(&Default::default());
        self.curve_cache.insert(key, CachedTex { _keep: texels.clone(), _tex: texture, view: view.clone(), last_used: tick });
        view
    }

    fn curve_texture(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, ct: &LumetriCurveTable) -> wgpu::TextureView {
        self.rgba32f_table_texture(device, queue, &ct.texels, LUMETRI_CURVE_LEN as u32, 3, "filmcraft-fx-curves")
    }

    fn warper_texture(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, cw: &ColorWarperTable) -> wgpu::TextureView {
        self.rgba32f_table_texture(device, queue, &cw.texels, CW_LUT_W as u32, CW_LUT_H as u32, "filmcraft-fx-warper")
    }

    fn samples_3d_texture(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, pts: &Arc<Vec<[f32; 4]>>) -> wgpu::TextureView {
        let width = pts.len().clamp(1, 64) as u32;
        self.rgba32f_table_texture(device, queue, pts, width, 1, "filmcraft-fx-3d-samples")
    }

    fn mask_texture(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, mask: &MaskCoverage) -> wgpu::TextureView {
        if let Some(flat) = &mask.flat {
            let (width, height) = (mask.w.max(1), mask.h.max(1));
            let key = (Arc::as_ptr(flat) as usize, width, height);
            let tick = self.next_cache_tick();
            if let Some(entry) = self.flat_mask_cache.get_mut(&key) {
                entry.last_used = tick;
                return entry.view.clone();
            }
            evict_lru_tex(&mut self.flat_mask_cache, 32);
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("filmcraft-fx-gpu-mask"),
                size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FX_FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            self.gpu_mask.render_to_texture(flat, width, height, &view);
            self.flat_mask_cache.insert(key, CachedTex { _keep: flat.clone(), _tex: texture, view: view.clone(), last_used: tick });
            return view;
        }
        let key = Arc::as_ptr(&mask.cov) as usize;
        let tick = self.next_cache_tick();
        if let Some(entry) = self.mask_cache.get_mut(&key) {
            entry.last_used = tick;
            return entry.view.clone();
        }
        evict_lru_tex(&mut self.mask_cache, 32);
        let (width, height) = (mask.w.max(1), mask.h.max(1));
        let row_bytes = width * 4;
        let aligned_row_bytes = row_bytes.div_ceil(256) * 256;
        let mut bytes = vec![0u8; (aligned_row_bytes * height) as usize];
        for y in 0..height as usize {
            let row_off = y * (aligned_row_bytes as usize);
            let src_off = y * (width as usize);
            for x in 0..width as usize {
                if let Some(&v) = mask.cov.get(src_off + x) {
                    let off = row_off + x * 4;
                    if let Some(dst) = bytes.get_mut(off..off + 4) {
                        dst.copy_from_slice(&v.to_le_bytes());
                    }
                }
            }
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("filmcraft-fx-mask"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            texture.as_image_copy(),
            &bytes,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(aligned_row_bytes), rows_per_image: Some(height) },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
        let view = texture.create_view(&Default::default());
        self.mask_cache.insert(key, CachedTex { _keep: mask.cov.clone(), _tex: texture, view: view.clone(), last_used: tick });
        view
    }

    fn uniform_buffer(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, bytes: &[u8]) -> wgpu::Buffer {
        let idx = self.uniform_buffer_idx;
        self.uniform_buffer_idx = idx.saturating_add(1);
        let size = bytes.len() as u64;
        let needs_new = self.uniform_buffers.get(idx).is_none_or(|b| b.size() < size);
        if needs_new {
            let buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("fx-u"),
                size,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            if let Some(slot) = self.uniform_buffers.get_mut(idx) {
                *slot = buf;
            } else {
                self.uniform_buffers.push(buf);
            }
        }
        let buf = match self.uniform_buffers.get(idx) {
            Some(b) => b.clone(),
            None => device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("fx-u"),
                size,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
        };
        queue.write_buffer(&buf, 0, bytes);
        buf
    }

    /// Start a frame: pooled textures of sizes no layer uses by [`end_frame`](Self::end_frame)
    /// are released then. Frames nest (a composite of several steps is one frame around the
    /// layers of each step): the pool is trimmed when the outermost one ends.
    pub(crate) fn begin_frame(&mut self) {
        if self.frames == 0 {
            self.used.clear();
            self.uniform_buffer_idx = 0;
        }
        self.frames = self.frames.saturating_add(1);
    }

    pub(crate) fn end_frame(&mut self) {
        self.frames = self.frames.saturating_sub(1);
        if self.frames == 0 {
            let used = &self.used;
            self.pool.retain(|k, _| used.contains(k));
        }
    }

    #[cfg(test)]
    pub(crate) fn created(&self) -> u64 {
        self.created
    }

    /// No working textures held.
    #[cfg(test)]
    pub(crate) fn is_idle(&self) -> bool {
        self.pool.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn uniform_pool_len(&self) -> usize {
        self.uniform_buffers.len()
    }

    fn targets(&mut self, device: &wgpu::Device, size: (u32, u32), n: usize) -> Vec<Target> {
        self.used.insert(size);
        let v = self.pool.entry(size).or_default();
        while v.len() < n {
            let t = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("filmcraft-fx"),
                size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FX_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::STORAGE_BINDING
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let view = t.create_view(&Default::default());
            v.push((t, view));
            self.created = self.created.saturating_add(1);
        }
        v.iter().take(n).cloned().collect()
    }

    /// Prepare the passes of `fx`, whose source draw uses `source_bg` (a layer bind group whose
    /// uniforms map the frame onto the working image). None when the working image does not fit
    /// in a texture (the layer is then drawn without its effects — never larger than the source
    /// frame, which would not have uploaded either).
    #[allow(clippy::cognitive_complexity)]
    pub(crate) fn job(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        fx: &LayerFx,
        source_bg: wgpu::BindGroup,
        dummy: &wgpu::TextureView,
    ) -> Option<FxJob> {
        let (w, h) = (fx.size.0.max(1), fx.size.1.max(1));
        let max = device.limits().max_texture_dimension_2d;
        if w > max || h > max {
            return None;
        }
        let all: Vec<Step> = fx.ops.iter().flat_map(|op| steps(op, w, h)).collect();
        let mut n = 2usize;
        let mut sim_orig = false;
        let mut sim_mask_depth = 0usize;
        let mut sim_key = false;
        let mut max_dag_slot = 0usize;
        for s in &all {
            for slot in [s.dag_load_cur, s.dag_aux, s.dag_mask, s.dag_save, s.dag_final_cur].into_iter().flatten() {
                max_dag_slot = max_dag_slot.max(slot as usize + 1);
            }
            if (s.preserve_orig || s.combine) && !sim_orig {
                sim_orig = true;
            }
            if s.mask_save {
                sim_mask_depth = sim_mask_depth.saturating_add(1);
            }
            if s.save_key {
                sim_key = true;
            }
            n = n.max(2 + usize::from(sim_orig) + sim_mask_depth + usize::from(sim_key) + max_dag_slot);
            if s.combine {
                sim_orig = false;
            }
            if s.mask_mix {
                sim_mask_depth = sim_mask_depth.saturating_sub(1);
            }
            if s.use_key {
                sim_key = false;
            }
        }
        let targets = self.targets(device, (w, h), n);
        let views: Vec<wgpu::TextureView> = targets.iter().map(|t| t.1.clone()).collect();
        let mut dispatches = Vec::with_capacity(all.len());
        let mut cur = 0usize;
        // Preserved original for two-stage effects (Unsharp Mask, HSL Secondary).
        let mut orig: Option<usize> = None;
        // Saved key matte produced by `OP_NODE_KEY_FINISH` before Lumetri RGB passes.
        let mut saved_key: Option<usize> = None;
        // Saved originals before masked effects (Power Windows / effect masks).
        let mut mask_stack: Vec<usize> = Vec::new();
        // Virtual register file for non-linear ColorDag execution.
        let mut dag_regs: [Option<usize>; filmcraft_render::color_graph::MAX_DAG_SLOTS] = [None; filmcraft_render::color_graph::MAX_DAG_SLOTS];
        for s in &all {
            if s.dag_save_zero {
                dag_regs = [None; filmcraft_render::color_graph::MAX_DAG_SLOTS];
                dag_regs[0] = Some(cur);
            }
            if let Some(slot) = s.dag_load_cur
                && let Some(reg_tex) = dag_regs.get(slot as usize).copied().flatten()
            {
                cur = reg_tex;
            }
            if s.mask_save {
                mask_stack.push(cur);
            }
            if (s.preserve_orig || s.combine) && orig.is_none() {
                orig = Some(cur);
            }
            let keep_orig = if s.preserve_orig || s.combine { orig } else { None };
            let dst =
                (0..n).find(|k| *k != cur && Some(*k) != keep_orig && Some(*k) != saved_key && !mask_stack.contains(k) && !dag_regs.contains(&Some(*k)))?;
            let kernel = (!s.kernel.is_empty()).then(|| kernel_texture(device, queue, &s.kernel));
            let lut_tex = s.lut.as_ref().map(|l| self.lut_texture(device, queue, l));
            let curve_tex = s
                .curves
                .as_ref()
                .map(|c| self.curve_texture(device, queue, c))
                .or_else(|| s.warper.as_ref().map(|cw| self.warper_texture(device, queue, cw)))
                .or_else(|| s.samples_3d.as_ref().map(|pts| self.samples_3d_texture(device, queue, pts)))
                .or_else(|| {
                    s.aux_image.as_ref().map(|img| self.rgba32f_table_texture(device, queue, &img.texels, img.w.max(1), img.h.max(1), "filmcraft-fx-aux-image"))
                });
            let mask_tex_view = if let Some(ms) = s.dag_mask {
                dag_regs.get(ms as usize).copied().flatten().and_then(|ti| views.get(ti).cloned())
            } else if s.use_key {
                saved_key.take().and_then(|ki| views.get(ki).cloned())
            } else {
                s.mask.as_ref().map(|m| self.mask_texture(device, queue, m))
            };
            let mask_orig = if s.mask_mix { mask_stack.pop() } else { None };
            let dag_aux_tex = s.dag_aux.and_then(|aslot| dag_regs.get(aslot as usize).copied().flatten());
            let aux = if let Some(at) = dag_aux_tex {
                views.get(at)?
            } else {
                match (s.mask_mix, mask_orig, s.combine, orig, &kernel, &lut_tex, &curve_tex) {
                    (true, Some(mo), _, _, _, _, _) => views.get(mo)?,
                    (_, _, true, Some(o), _, _, _) => views.get(o)?,
                    (_, _, _, _, Some(k), _, _) => k,
                    (_, _, _, _, _, Some(lt), _) => lt,
                    (_, _, _, _, _, _, Some(ct)) => ct,
                    _ => dummy,
                }
            };
            let mask_view = mask_tex_view.as_ref().unwrap_or(dummy);
            let mut bytes = Vec::with_capacity(160);
            for v in [s.code, w, h, 0].iter().chain(&s.i1) {
                bytes.extend_from_slice(&v.to_le_bytes());
            }
            for v in &s.p {
                bytes.extend_from_slice(&v.to_le_bytes());
            }
            let buf = self.uniform_buffer(device, queue, &bytes);
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fx"),
                layout: &self.bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(views.get(cur)?) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(views.get(dst)?) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(aux) },
                    wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(mask_view) },
                ],
            });
            let groups = if s.run {
                let lines = if s.i1[2] != 0 { w } else { h };
                (lines.div_ceil(64), 1)
            } else {
                (w.div_ceil(16), h.div_ceil(16))
            };
            dispatches.push(Dispatch { run: s.run, bg, groups });
            cur = dst;
            if s.save_key {
                saved_key = Some(cur);
            }
            if s.combine {
                orig = None;
            }
            if let Some(slot) = s.dag_save
                && let Some(reg) = dag_regs.get_mut(slot as usize)
            {
                *reg = Some(cur);
            }
            if let Some(slot) = s.dag_final_cur
                && let Some(reg_tex) = dag_regs.get(slot as usize).copied().flatten()
            {
                cur = reg_tex;
            }
        }
        Some(FxJob {
            source_bg,
            source_target: views.first()?.clone(),
            dispatches,
            result: views.get(cur)?.clone(),
            result_texture: targets.get(cur)?.0.clone(),
        })
    }

    /// Record a job (source draw, then its compute passes) into `enc`.
    pub(crate) fn record(&self, enc: &mut wgpu::CommandEncoder, job: &FxJob) {
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("fx-source"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &job.source_target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.source);
            pass.set_bind_group(0, &job.source_bg, &[]);
            pass.draw(0..6, 0..1);
        }
        if job.dispatches.is_empty() {
            return;
        }
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("fx"), timestamp_writes: None });
        for d in &job.dispatches {
            pass.set_pipeline(if d.run { &self.run } else { &self.px });
            pass.set_bind_group(0, &d.bg, &[]);
            pass.dispatch_workgroups(d.groups.0, d.groups.1, 1);
        }
    }
}
