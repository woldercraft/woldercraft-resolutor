use std::f32::consts::{FRAC_PI_2, PI, TAU};

use filmcraft_project::{EffectInstance, ParamValue};
use filmcraft_time::Tick;
use wgpu::util::DeviceExt;

pub(crate) struct PushStage {
    pipeline: wgpu::RenderPipeline,
}

fn param_value(effect: &EffectInstance, id: &str) -> Option<ParamValue> {
    effect.param(id).map(|p| p.value.clone()).or_else(|| effect.def().and_then(|d| d.param(id)).map(|p| p.default.clone()))
}

fn param_num(effect: &EffectInstance, id: &str) -> f32 {
    let v = effect.f64_at(id, Tick::ZERO) as f32;
    if v.is_finite() { v } else { 0.0 }
}

fn param_choice(effect: &EffectInstance, id: &str) -> u32 {
    match param_value(effect, id) {
        Some(ParamValue::Choice(c)) => c,
        _ => 0,
    }
}

fn param_color(effect: &EffectInstance, id: &str) -> [f32; 4] {
    let c = match param_value(effect, id) {
        Some(ParamValue::Color(c)) => c,
        _ => [1.0; 4],
    };
    let l = |v: f32| filmcraft_color::srgb_to_linear(v.clamp(0.0, 1.0));
    [l(c[0]), l(c[1]), l(c[2]), 1.0]
}

fn param_center(effect: &EffectInstance, wf: f32, hf: f32, scale: f32) -> (f32, f32) {
    let v = match param_value(effect, "center") {
        Some(ParamValue::Vec2(v)) => v,
        _ => filmcraft_geom::Vec2::new(f64::NAN, f64::NAN),
    };
    let x = if v.x.is_finite() { v.x as f32 * scale } else { wf / 2.0 };
    let y = if v.y.is_finite() { v.y as f32 * scale } else { hf / 2.0 };
    (x, y)
}

fn param_seed(effect: &EffectInstance) -> u32 {
    param_num(effect, "seed").max(0.0) as u32
}

fn tx_hash(x: i32, y: i32, s: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8DA6_B343) ^ (y as u32).wrapping_mul(0xD816_3841) ^ s.wrapping_mul(0xCB1A_B31F) ^ 0x9E37_79B9;
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h >> 8) as f32 / (1u32 << 24) as f32
}

fn tx_smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    if e1 <= e0 {
        return if x < e0 { 0.0 } else { 1.0 };
    }
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn tx_bell(p: f32) -> f32 {
    let t = 4.0 * p * (1.0 - p);
    t * t * (3.0 - 2.0 * t)
}

fn field_range(w: f32, h: f32, field: &dyn Fn(f32, f32) -> f32) -> (f32, f32) {
    let n = 48;
    let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
    for j in 0..=n {
        for i in 0..=n {
            let v = field(w * i as f32 / n as f32, h * j as f32 / n as f32);
            if v.is_finite() {
                lo = lo.min(v);
                hi = hi.max(v);
            }
        }
    }
    if lo.is_finite() { (lo, hi) } else { (0.0, 1.0) }
}

impl PushStage {
    pub fn supports(id: &str) -> bool {
        filmcraft_render::transitions::gpu_supports(id)
    }

    pub fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("push"),
            source: wgpu::ShaderSource::Wgsl(include_str!("transition.wgsl").into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("push"),
            layout: None,
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: super::ACCUM_FORMAT,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self { pipeline }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_mix(&self, (device, queue): (&wgpu::Device, &wgpu::Queue), dst: &wgpu::TextureView, inputs: [&wgpu::TextureView; 2], size: (u32, u32), k: f32) {
        let mut values = [0.0f32; 40];
        values[0] = size.0 as f32;
        values[1] = size.1 as f32;
        values[2] = 0.5;
        values[5] = 34.0;
        values[9] = k;
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        let uniform =
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("push-mix"), contents: &bytes, usage: wgpu::BufferUsages::UNIFORM });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("push-mix"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(inputs[0]) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(inputs[1]) },
                wgpu::BindGroupEntry { binding: 2, resource: uniform.as_entire_binding() },
            ],
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("push-mix") });
        {
            let mut pass = super::accum_pass(&mut encoder, dst, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT));
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bind, &[]);
            pass.draw(0..3, 0..1);
        }
        queue.submit([encoder.finish()]);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        canvas: &wgpu::TextureView,
        inputs: [&wgpu::TextureView; 2],
        size: (u32, u32),
        effect: &EffectInstance,
        progress: f32,
        scale: f32,
    ) {
        let wf = size.0 as f32;
        let hf = size.1 as f32;
        let p = if progress.is_finite() { progress.clamp(0.0, 1.0) } else { 0.0 };
        let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
        let direction = param_choice(effect, "direction");
        let blur = param_num(effect, "motion_blur");
        let blur = (blur / 100.0).clamp(0.0, 1.0);

        let kind = match effect.effect.as_str() {
            "slide" => 1u32,
            "linear_wipe" | "soft_wipe" => 2,
            "clock_wipe" => 3,
            "radial_wipe" => 4,
            "iris_round" => 5,
            "iris_box" => 6,
            "iris_diamond" => 7,
            "iris_cross" => 8,
            "barn_doors" => 9,
            "inset" => 10,
            "cross_zoom" => 11,
            "page_peel" => 12,
            "cube_spin" => 13,
            "film_dissolve" => 14,
            "additive_dissolve" => 15,
            "non_additive_dissolve" => 16,
            "dip_to_color" => 17,
            "venetian_blinds" => 18,
            "checker_wipe" => 19,
            "gradient_wipe" => 20,
            "flip_over" => 21,
            "split" => 22,
            "center_split" => 23,
            "band_slide" => 24,
            "whip" => 25,
            "glitch" => 26,
            "flash" => 27,
            "zoom_blur" => 28,
            "directional_blur_transition" => 29,
            "flare" => 30,
            "light_leak" => 31,
            "blur_dissolve" => 32,
            "glow" => 33,
            _ => 0,
        };

        let mut thr = 0.0f32;
        let mut s = 0.0f32;
        let mut border = 0.0f32;
        let mut param0 = 0.0f32;
        let mut param1 = 0.0f32;
        let mut param2 = 0.0f32;
        let mut border_color = [0.0f32; 4];
        let mut extra = [0.0f32; 24];

        if (2..=10).contains(&kind) {
            let aa = [0.5, 1.0, 1.75, 2.5][param_choice(effect, "antialias").min(3) as usize] * scale.clamp(0.25, 1.0);
            let feather = param_num(effect, "feather").max(0.0) * scale;
            border = param_num(effect, "border_width").max(0.0) * scale;
            border_color = param_color(effect, "border_color");
            s = (feather + aa) * 0.5;
            let margin = border + feather + 2.0 * aa + 1.0;
            let (cx, cy) = param_center(effect, wf, hf, scale);
            let asp = wf / hf.max(1.0);
            let avg_scale = (wf + hf) * 0.5;

            let (lo, hi) = match kind {
                2 => {
                    let r = param_num(effect, "angle").to_radians();
                    let (dx, dy) = (r.sin(), -r.cos());
                    param0 = dx;
                    param1 = dy;
                    field_range(wf, hf, &|x, y| x * dx + y * dy)
                }
                3 => {
                    let start = param_num(effect, "start").to_radians();
                    param0 = cx;
                    param1 = cy;
                    param2 = start;
                    field_range(wf, hf, &|x, y| ((x - cx).atan2(-(y - cy)) - start).rem_euclid(TAU) / TAU * avg_scale)
                }
                4 => {
                    let (ox, oy, a0) = match param_choice(effect, "corner") {
                        1 => (wf, 0.0, FRAC_PI_2),
                        2 => (wf, hf, PI),
                        3 => (0.0, hf, -FRAC_PI_2),
                        _ => (0.0, 0.0, 0.0),
                    };
                    param0 = ox;
                    param1 = oy;
                    param2 = a0;
                    field_range(wf, hf, &|x, y| {
                        let a = ((y - oy).atan2(x - ox) - a0).rem_euclid(TAU);
                        let a = if a > PI * 1.5 { 0.0 } else { a.min(FRAC_PI_2) };
                        a / FRAC_PI_2 * avg_scale
                    })
                }
                5 => {
                    param0 = cx;
                    param1 = cy;
                    field_range(wf, hf, &|x, y| ((x - cx).powi(2) + (y - cy).powi(2)).sqrt())
                }
                6 => {
                    param0 = cx;
                    param1 = cy;
                    param2 = asp;
                    field_range(wf, hf, &|x, y| (x - cx).abs().max((y - cy).abs() * asp))
                }
                7 => {
                    param0 = cx;
                    param1 = cy;
                    param2 = asp;
                    field_range(wf, hf, &|x, y| (x - cx).abs() + (y - cy).abs() * asp)
                }
                8 => {
                    param0 = cx;
                    param1 = cy;
                    param2 = asp;
                    field_range(wf, hf, &|x, y| {
                        let (u, v) = ((x - cx).abs(), (y - cy).abs() * asp);
                        (u / 0.3).max(v).min(u.max(v / 0.3))
                    })
                }
                9 => {
                    let vertical = param_choice(effect, "orientation") == 1;
                    param0 = cx;
                    param1 = cy;
                    param2 = if vertical { -1.0 } else { asp };
                    field_range(wf, hf, &|x, y| if vertical { (x - cx).abs() } else { (y - cy).abs() * asp })
                }
                _ => {
                    let (ox, oy) = match param_choice(effect, "corner") {
                        1 => (wf, 0.0),
                        2 => (wf, hf),
                        3 => (0.0, hf),
                        _ => (0.0, 0.0),
                    };
                    param0 = ox;
                    param1 = oy;
                    param2 = asp;
                    field_range(wf, hf, &|x, y| (x - ox).abs().max((y - oy).abs() * asp))
                }
            };
            let m = margin + (hi - lo) * 0.01;
            thr = lo - m + p * (hi - lo + 2.0 * m);
        } else if kind == 11 {
            let (cx, cy) = param_center(effect, wf, hf, scale);
            let st = param_num(effect, "strength") / 100.0;
            param0 = cx;
            param1 = cy;
            param2 = st;
        } else if kind == 12 {
            let r = (param_num(effect, "radius") * scale).max(1.0);
            let shadow = match param_value(effect, "shadow") {
                Some(ParamValue::Bool(b)) => b,
                _ => true,
            };
            let (ox, oy) = match param_choice(effect, "corner") {
                0 => (0.0, 0.0),
                1 => (wf, 0.0),
                3 => (0.0, hf),
                _ => (wf, hf),
            };
            param0 = ox;
            param1 = oy;
            param2 = r;
            thr = if shadow { 1.0 } else { 0.0 };
        } else {
            match kind {
                17 => {
                    border_color = param_color(effect, "color");
                    param0 = (param_num(effect, "hold") / 100.0).clamp(0.0, 0.9);
                }
                20 => {
                    param0 = (param_num(effect, "softness") / 100.0).max(0.0) + 0.02;
                }
                22 => {
                    param0 = if param_choice(effect, "orientation") == 0 { 1.0 } else { 0.0 };
                }
                25 => {
                    param0 = (param_num(effect, "blur") / 100.0).clamp(0.0, 1.0);
                }
                26 => {
                    param0 = (param_num(effect, "amount") / 100.0).max(0.0);
                    param1 = param_seed(effect) as f32;
                    param2 = hf / 1080.0;
                }
                27 => {
                    border_color = param_color(effect, "color");
                    param0 = (param_num(effect, "intensity") / 100.0).clamp(0.0, 1.0);
                }
                28 => {
                    let (cx, cy) = param_center(effect, wf, hf, scale);
                    param0 = cx;
                    param1 = cy;
                    param2 = param_num(effect, "strength") / 100.0;
                }
                29 => {
                    let r = param_num(effect, "angle").to_radians();
                    param0 = r.sin();
                    param1 = -r.cos();
                    param2 = param_num(effect, "blur").max(0.0) * scale * tx_bell(p);
                }
                30 => {
                    border_color = param_color(effect, "color");
                    let r = (param_num(effect, "angle") + 90.0).to_radians();
                    param0 = r.sin();
                    param1 = -r.cos();
                    param2 = param_num(effect, "amount") / 100.0;
                }
                31 => {
                    let amt = param_num(effect, "amount") / 100.0;
                    let seed = param_seed(effect);
                    let user = param_color(effect, "color");
                    let cols = [user, [user[0], user[1] * 0.8, user[2] * 0.5, 1.0], [1.0, 0.9, 0.7, 1.0]];
                    param0 = amt;
                    for (i, col) in cols.iter().enumerate() {
                        let ii = i as i32;
                        let r0 = tx_hash(ii, 1, seed);
                        let r1 = tx_hash(ii, 2, seed);
                        let cx = wf * ((r1 - 0.5) * 0.4 + (p - 0.5) * (0.8 + r0));
                        let cy = hf * (0.2 + 0.6 * tx_hash(ii, 3, seed) + (p - 0.5) * (r1 - 0.5));
                        let rad = wf.max(hf) * (0.25 + 0.25 * tx_hash(ii, 4, seed));
                        let base = i * 8;
                        extra[base] = cx;
                        extra[base + 1] = cy;
                        extra[base + 2] = rad;
                        extra[base + 4] = col[0];
                        extra[base + 5] = col[1];
                        extra[base + 6] = col[2];
                        extra[base + 7] = col[3];
                    }
                }
                32 => {
                    param0 = tx_smoothstep(0.25, 0.75, p);
                }
                33 => {
                    let inten = param_num(effect, "intensity") / 100.0;
                    param0 = inten * tx_bell(p) * 2.0;
                }
                _ => {}
            }
        }

        let mut values = [0.0f32; 40];
        values[..16].copy_from_slice(&[
            wf,
            hf,
            p,
            blur,
            direction as f32,
            kind as f32,
            thr,
            s,
            border,
            param0,
            param1,
            param2,
            border_color[0],
            border_color[1],
            border_color[2],
            border_color[3],
        ]);
        values[16..40].copy_from_slice(&extra);
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        let uniform =
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("push-params"), contents: &bytes, usage: wgpu::BufferUsages::UNIFORM });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("push"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(inputs[0]) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(inputs[1]) },
                wgpu::BindGroupEntry { binding: 2, resource: uniform.as_entire_binding() },
            ],
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("push") });
        {
            let mut pass = super::accum_pass(&mut encoder, canvas, wgpu::LoadOp::Load);
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bind, &[]);
            pass.draw(0..3, 0..1);
        }
        queue.submit([encoder.finish()]);
    }
}
