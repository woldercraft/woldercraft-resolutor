//! GPU-vs-CPU parity of the effect stage (`filmcraft_render::gpufx::FxOp::apply` is the
//! reference).
//!
//! Tolerances:
//! - Exact checks ([`gpu_effects_match_cpu_exactly`]): the working image read back as f32 from a
//!   half-float-representable source (so the source draw is lossless) must match the CPU op to
//!   [`EXACT`] per value (f32 arithmetic and the GPU's `pow` / `sqrt` differ in the last bits).
//!   Step functions (Posterize, Color Pass, Leave Color and Change to Color keys, Extract) may
//!   flip a pixel that lands on a threshold; at most [`FLIPS`] of the values may differ by more.
//! - Composited plans ([`gpu_effect_layers_match_cpu_plan`]): the compositor's criterion (p99 of
//!   the per-pixel max 8-bit channel difference ≤ 6, mean < 1.5) away from layer outlines, as for
//!   the blend modes.

use super::blend_tests::{device, interior, ramp_layer, stats8, yuv_frame};
use super::*;
use filmcraft_geom::{Affine, Vec2};
use filmcraft_project::{EffectInstance, ParamValue, find_effect};
use filmcraft_render::effects::FxCtx;
use filmcraft_render::gpufx::FxOp;
use filmcraft_render::plan::{LayerFx, execute_cpu};
use filmcraft_time::Tick;

const EXACT: f32 = 1e-4;
const FLIPS: f64 = 0.01;

fn cx(t: Tick, px_scale: f32) -> FxCtx<'static> {
    FxCtx {
        t,
        px_scale,
        mask_scale: px_scale,
        seconds: 0.0,
        timecode: "",
        clip_name: "",
        project: None,
        env: None,
        frame_rate: 24.0,
        working: filmcraft_color::WorkingSpace::Rec709,
    }
}

fn effect(id: &str, params: &[(&str, ParamValue)]) -> EffectInstance {
    let mut e = find_effect(id).unwrap_or_else(|| panic!("{id}")).instance();
    for (k, v) in params {
        e.params.get_mut(*k).unwrap_or_else(|| panic!("{id}.{k}")).value = v.clone();
    }
    e
}

fn fl(v: f64) -> ParamValue {
    ParamValue::Float(v)
}
fn col(r: f32, g: f32, b: f32) -> ParamValue {
    ParamValue::Color([r, g, b, 1.0])
}
fn ch(c: u32) -> ParamValue {
    ParamValue::Choice(c)
}
fn pt(x: f64, y: f64) -> ParamValue {
    ParamValue::Vec2(Vec2::new(x, y))
}

fn half(v: f32) -> f32 {
    super::blend_tests::f16_to_f32(f32_to_f16(v))
}

/// Linear premultiplied test picture, every value representable in half floats: hue sweep along
/// x, lightness along y, a grey ramp, black and white columns, super-whites (up to 1.6), and
/// alpha 1 / partial / 0 bands.
fn picture(w: u32, h: u32) -> Vec<f32> {
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let fx = x as f32 / (w - 1) as f32;
            let fy = y as f32 / (h - 1) as f32;
            let c = match x % 11 {
                0 => [0.0, 0.0, 0.0],
                1 => [1.0, 1.0, 1.0],
                2 => [fy, fy, fy],
                3 => [1.6 * fy, 1.2 * fy, 0.3],
                _ => {
                    let rgb = filmcraft_color::hsl_to_rgb(fx, 0.25 + 0.75 * ((y % 5) as f32 / 4.0), 0.1 + 0.8 * fy);
                    rgb.map(filmcraft_color::srgb_to_linear)
                }
            };
            let a = match y % 7 {
                0 => 0.0,
                1 | 2 => 0.5 + 0.4 * fx,
                3 => 0.25,
                _ => 1.0,
            };
            px.extend_from_slice(&[c[0] * a, c[1] * a, c[2] * a, a].map(half));
        }
    }
    px
}

/// Max |cpu − gpu| (finite values required) and the share of values off by more than 0.02.
fn compare(cpu: &[f32], gpu: &[f32]) -> (f32, f64) {
    assert_eq!(cpu.len(), gpu.len());
    let mut worst = 0f32;
    let mut flips = 0usize;
    for (a, b) in cpu.iter().zip(gpu) {
        assert!(b.is_finite(), "non-finite GPU value");
        let d = (a - b).abs() / (1.0 + a.abs());
        if d > 0.02 {
            flips += 1;
        } else {
            worst = worst.max(d);
        }
    }
    (worst, flips as f64 / cpu.len() as f64)
}

/// Effect cases: (effect id, parameters, whether a threshold may flip pixels).
fn cases() -> Vec<(&'static str, Vec<(&'static str, ParamValue)>, bool)> {
    vec![
        ("brightness_contrast", vec![("brightness", fl(30.0)), ("contrast", fl(40.0))], false),
        ("brightness_contrast", vec![("brightness", fl(-100.0)), ("contrast", fl(-100.0))], false),
        ("brightness_contrast", vec![("brightness", fl(100.0)), ("contrast", fl(100.0))], false),
        ("brightness_contrast", vec![("brightness", fl(-20.0)), ("contrast", fl(900.0))], false),
        ("proc_amp", vec![("brightness", fl(10.0)), ("contrast", fl(130.0)), ("hue", fl(200.0)), ("saturation", fl(150.0))], false),
        ("proc_amp", vec![("hue", fl(-400.0)), ("saturation", fl(0.0))], false),
        ("tint", vec![], false),
        ("tint", vec![("black", col(0.2, 0.1, 0.5)), ("white", col(1.0, 0.9, 0.3)), ("amount", fl(60.0))], false),
        ("black_white", vec![], false),
        ("color_balance", vec![("shadow_r", fl(50.0)), ("mid_g", fl(-40.0)), ("hi_b", fl(80.0)), ("shadow_b", fl(-100.0)), ("hi_r", fl(100.0))], false),
        ("color_balance", vec![("mid_r", fl(70.0)), ("hi_g", fl(-60.0)), ("preserve", ParamValue::Bool(true))], false),
        (
            "three_way_color",
            vec![
                ("shadow_hue", fl(220.0)),
                ("shadow_balance", fl(60.0)),
                ("hi_hue", fl(30.0)),
                ("hi_balance", fl(80.0)),
                ("mid_level", fl(-30.0)),
                ("saturation", fl(130.0)),
            ],
            false,
        ),
        (
            "three_way_color",
            vec![
                ("shadow_level", fl(50.0)),
                ("hi_level", fl(-40.0)),
                ("shadow_threshold", fl(50.0)),
                ("shadow_softness", fl(0.0)),
                ("hi_threshold", fl(50.0)),
                ("hi_softness", fl(0.0)),
                ("saturation", fl(0.0)),
            ],
            false,
        ),
        // overlapping ranges (shadow edge above the highlight edge)
        (
            "three_way_color",
            vec![
                ("shadow_threshold", fl(80.0)),
                ("hi_threshold", fl(20.0)),
                ("shadow_balance", fl(70.0)),
                ("hi_balance", fl(70.0)),
                ("hi_hue", fl(200.0)),
                ("shadow_level", fl(30.0)),
                ("hi_level", fl(30.0)),
            ],
            false,
        ),
        ("leave_color", vec![("amount", fl(80.0)), ("tolerance", fl(20.0)), ("softness", fl(30.0))], true),
        ("leave_color", vec![("amount", fl(100.0)), ("color", col(0.1, 0.8, 0.2)), ("tolerance", fl(0.0)), ("softness", fl(0.0))], true),
        ("change_to_color", vec![], true),
        ("change_to_color", vec![("hue_tol", fl(30.0)), ("softness", fl(10.0)), ("to", col(0.9, 0.9, 0.1))], true),
        ("color_pass", vec![("similarity", fl(30.0))], true),
        ("color_pass", vec![("similarity", fl(45.0)), ("reverse", ParamValue::Bool(true)), ("color", col(0.2, 0.4, 0.9))], true),
        ("color_key", vec![("color", col(0.1, 0.7, 0.2)), ("tolerance", fl(60.0)), ("feather", fl(15.0))], false),
        ("color_key", vec![("color", col(0.0, 0.0, 1.0)), ("tolerance", fl(0.0)), ("feather", fl(0.0))], false),
        ("luma_key", vec![("threshold", fl(50.0)), ("cutoff", fl(20.0))], false),
        ("luma_key", vec![("threshold", fl(75.0)), ("cutoff", fl(30.0)), ("invert", ParamValue::Bool(true))], false),
        ("ultra_key", vec![("key_color", col(0.0, 0.8, 0.2)), ("choke", fl(20.0)), ("soften", fl(15.0)), ("spill", fl(60.0))], false),
        (
            "ultra_key",
            vec![("key_color", col(0.1, 0.2, 0.9)), ("setting", ch(2)), ("output", ch(1)), ("cc_hue", fl(30.0)), ("cc_saturation", fl(120.0))],
            false,
        ),
        ("gamma_correction", vec![("gamma", fl(5.0))], false),
        ("gamma_correction", vec![("gamma", fl(28.0))], false),
        ("gamma_correction", vec![("gamma", fl(0.0))], false),
        ("gamma_correction", vec![("gamma", fl(-3.0))], false),
        ("levels", vec![("in_black", fl(20.0)), ("in_white", fl(230.0)), ("out_black", fl(10.0)), ("out_white", fl(240.0)), ("gamma", fl(150.0))], false),
        ("levels", vec![("in_black", fl(200.0)), ("in_white", fl(0.0)), ("gamma", fl(5.0)), ("out_white", fl(-50.0))], true),
        ("extract", vec![], true),
        ("extract", vec![("invert", ParamValue::Bool(true))], true),
        ("extract", vec![("black", fl(40.0)), ("white", fl(200.0)), ("softness", fl(30.0))], true),
        ("extract", vec![("black", fl(90.0)), ("white", fl(160.0)), ("invert", ParamValue::Bool(true))], true),
        ("extract", vec![("black", fl(90.0)), ("white", fl(160.0)), ("softness", fl(1.0))], true),
        ("extract", vec![("black", fl(40.0)), ("white", fl(200.0)), ("softness", fl(100.0))], true),
        ("extract", vec![("black", fl(160.0)), ("white", fl(90.0))], true),
        ("extract", vec![("black", fl(90.0)), ("white", fl(90.0))], true),
        ("invert", vec![("blend", fl(30.0))], false),
        ("invert", vec![("channel", ParamValue::Choice(1))], false),
        ("invert", vec![("channel", ParamValue::Choice(2)), ("blend", fl(70.0))], false),
        ("invert", vec![("channel", ParamValue::Choice(3))], false),
        ("invert", vec![("channel", ParamValue::Choice(4)), ("blend", fl(20.0))], false),
        ("invert", vec![("channel", ParamValue::Choice(9))], false),
        ("posterize", vec![("levels", fl(2.0))], true),
        ("posterize", vec![("levels", fl(7.0))], true),
        ("posterize", vec![("levels", fl(255.0))], true),
        ("gaussian_blur", vec![("blurriness", fl(0.0))], false),
        ("gaussian_blur", vec![("blurriness", fl(5.0))], false),
        ("gaussian_blur", vec![("blurriness", fl(5.0)), ("repeat_edge", ParamValue::Bool(true))], false),
        ("gaussian_blur", vec![("blurriness", fl(80.0))], false),
        ("gaussian_blur", vec![("blurriness", fl(80.0)), ("repeat_edge", ParamValue::Bool(true))], false),
        ("gaussian_blur", vec![("blurriness", fl(12.0)), ("dimensions", ParamValue::Choice(1))], false),
        ("gaussian_blur", vec![("blurriness", fl(12.0)), ("dimensions", ParamValue::Choice(2)), ("repeat_edge", ParamValue::Bool(true))], false),
        ("gaussian_blur", vec![("blurriness", fl(3000.0)), ("repeat_edge", ParamValue::Bool(true))], false),
        ("gaussian_blur", vec![("blurriness", fl(1e9))], false),
        ("gaussian_blur", vec![("blurriness", fl(-50.0))], false),
        ("camera_blur", vec![("percent", fl(20.0))], false),
        ("directional_blur", vec![("length", fl(10.0)), ("direction", fl(30.0))], false),
        ("directional_blur", vec![("length", fl(0.2))], false),
        ("directional_blur", vec![("length", fl(1000.0)), ("direction", fl(-100.0))], false),
        ("bokeh_blur", vec![("amount", fl(0.2))], false),
        ("bokeh_blur", vec![("amount", fl(3.0)), ("shape", ch(0)), ("highlight", fl(0.0))], false),
        ("bokeh_blur", vec![("amount", fl(11.0)), ("shape", ch(4)), ("rotation", fl(20.0))], false),
        ("bokeh_blur", vec![("amount", fl(30.0)), ("shape", ch(1)), ("rotation", fl(-75.0)), ("highlight", fl(100.0)), ("threshold", fl(40.0))], false),
        ("bokeh_blur", vec![("amount", fl(60.0)), ("shape", ch(5)), ("highlight", fl(300.0)), ("threshold", fl(0.0))], false),
        ("bokeh_blur", vec![("amount", fl(500.0)), ("shape", ch(2))], false),
        ("sharpen", vec![("amount", fl(80.0))], false),
        ("sharpen", vec![("amount", fl(4000.0))], false),
        ("unsharp_mask", vec![("amount", fl(150.0)), ("radius", fl(3.0)), ("threshold", fl(10.0))], true),
        ("unsharp_mask", vec![("radius", fl(0.1))], false),
        ("unsharp_mask", vec![("amount", fl(300.0)), ("radius", fl(250.0))], false),
        ("crop", vec![("left", fl(10.0)), ("top", fl(5.0)), ("right", fl(20.0)), ("bottom", fl(15.0))], false),
        ("crop", vec![("left", fl(10.0)), ("top", fl(5.0)), ("right", fl(20.0)), ("bottom", fl(15.0)), ("feather", fl(12.0))], false),
        ("crop", vec![("left", fl(12.0)), ("top", fl(5.0)), ("right", fl(20.0)), ("zoom", ParamValue::Bool(true))], false),
        ("crop", vec![("left", fl(70.0)), ("right", fl(70.0)), ("feather", fl(5000.0))], false),
        ("edge_feather", vec![("amount", fl(30.0))], false),
        ("transform", vec![("scale_height", fl(150.0)), ("rotation", fl(30.0)), ("position", pt(30.0, 20.0)), ("opacity", fl(60.0))], false),
        (
            "transform",
            vec![
                ("uniform_scale", ParamValue::Bool(false)),
                ("scale_width", fl(80.0)),
                ("scale_height", fl(120.0)),
                ("skew", fl(20.0)),
                ("skew_axis", fl(45.0)),
                ("anchor", pt(10.0, 30.0)),
            ],
            false,
        ),
        ("horizontal_flip", vec![], false),
        ("vertical_flip", vec![], false),
        ("mirror", vec![("center", pt(20.0, 10.0)), ("angle", fl(30.0))], false),
        ("mirror", vec![("angle", fl(200.0))], false),
        (
            "corner_pin",
            vec![("upper_left", pt(4.0, 3.0)), ("upper_right", pt(50.0, 6.0)), ("lower_right", pt(58.0, 42.0)), ("lower_left", pt(2.0, 45.0))],
            false,
        ),
        ("mosaic", vec![("horizontal", fl(8.0)), ("vertical", fl(6.0))], true),
        ("mosaic", vec![("horizontal", fl(8.0)), ("vertical", fl(6.0)), ("softness", fl(50.0))], false),
        ("twirl", vec![("angle", fl(90.0)), ("radius", fl(40.0)), ("center", pt(32.0, 24.0))], false),
        ("wave_warp", vec![("height", fl(12.0)), ("width", fl(24.0)), ("direction", fl(45.0))], false),
        ("lens_distortion", vec![("curvature", fl(35.0)), ("h_decentering", fl(10.0)), ("v_decentering", fl(-15.0))], false),
        ("spherize", vec![("radius", fl(22.0)), ("center", pt(32.0, 24.0))], false),
        (
            "drop_shadow",
            vec![("distance", fl(6.0)), ("direction", fl(135.0)), ("softness", fl(8.0)), ("opacity", fl(75.0)), ("color", col(0.1, 0.2, 0.4))],
            false,
        ),
        ("drop_shadow", vec![("distance", fl(4.0)), ("softness", fl(0.0)), ("only", ParamValue::Bool(true))], false),
        ("basic_3d", vec![("swivel", fl(25.0)), ("tilt", fl(-15.0)), ("distance", fl(10.0))], false),
        ("noise", vec![("amount", fl(25.0)), ("color", ParamValue::Bool(true)), ("clip", ParamValue::Bool(true))], false),
        ("noise", vec![("amount", fl(40.0)), ("color", ParamValue::Bool(false)), ("grain_size", fl(3.0))], false),
        ("offset", vec![("shift", pt(10.0, 30.0)), ("blend", fl(25.0))], false),
        ("offset", vec![("shift", pt(-1e5, 7.25))], false),
        ("asc_cdl", vec![("r_slope", fl(1.4)), ("g_offset", fl(-0.1)), ("b_power", fl(2.2)), ("saturation", fl(1.6))], false),
        ("asc_cdl", vec![("r_power", fl(0.0)), ("g_slope", fl(0.0)), ("saturation", fl(0.0))], false),
        ("channel_mix", vec![("rr", fl(50.0)), ("rg", fl(60.0)), ("gb", fl(-80.0)), ("bc", fl(30.0))], false),
        ("channel_mix", vec![("rb", fl(120.0)), ("monochrome", ParamValue::Bool(true))], false),
        ("color_replace", vec![("similarity", fl(40.0))], true),
        ("color_replace", vec![("similarity", fl(25.0)), ("solid", ParamValue::Bool(true)), ("target", col(0.3, 0.6, 0.2))], true),
        ("color_replace", vec![("similarity", fl(0.0))], true),
        ("alpha_adjust", vec![("opacity", fl(60.0))], false),
        ("alpha_adjust", vec![("ignore", ParamValue::Bool(true)), ("invert", ParamValue::Bool(true))], false),
        ("alpha_adjust", vec![("invert", ParamValue::Bool(true)), ("mask_only", ParamValue::Bool(true)), ("opacity", fl(150.0))], false),
        ("vignette", vec![], false),
        ("vignette", vec![("amount", fl(-100.0)), ("midpoint", fl(50.0)), ("roundness", fl(0.0)), ("feather", fl(50.0))], false),
        (
            "vignette",
            vec![("amount", fl(-30.0)), ("midpoint", fl(20.0)), ("roundness", fl(-100.0)), ("feather", fl(0.0)), ("color", col(0.1, 0.4, 0.7))],
            false,
        ),
        ("vignette", vec![("amount", fl(40.0)), ("midpoint", fl(90.0)), ("roundness", fl(100.0)), ("feather", fl(100.0))], false),
        ("video_limiter", vec![], false),
        ("video_limiter", vec![("axis", ch(0)), ("clip_level", ch(0)), ("compression", ch(0))], false),
        ("video_limiter", vec![("axis", ch(1)), ("clip_level", ch(9)), ("compression", ch(4))], false),
        ("video_limiter", vec![("axis", ch(2)), ("clip_level", ch(5)), ("compression", ch(2))], false),
        ("video_limiter", vec![("axis", ch(3)), ("clip_level", ch(0)), ("compression", ch(1))], false),
        (
            "video_limiter",
            vec![
                ("axis", ch(2)),
                ("clip_level", ch(0)),
                ("compression", ch(0)),
                ("gamut_warning", ParamValue::Bool(true)),
                ("warning_color", col(0.0, 1.0, 0.0)),
            ],
            false,
        ),
        (
            "lumetri",
            vec![
                ("temperature", fl(20.0)),
                ("tint", fl(-10.0)),
                ("exposure", fl(0.5)),
                ("contrast", fl(15.0)),
                ("highlights", fl(-20.0)),
                ("shadows", fl(25.0)),
                ("whites", fl(10.0)),
                ("blacks", fl(-15.0)),
                ("saturation", fl(110.0)),
                ("creative_on", ParamValue::Bool(false)),
                ("vignette_on", ParamValue::Bool(false)),
            ],
            false,
        ),
        (
            "lumetri",
            vec![
                ("basic_on", ParamValue::Bool(false)),
                ("creative_sat", fl(120.0)),
                ("vibrance", fl(30.0)),
                ("faded_film", fl(25.0)),
                ("shadow_tint", col(0.4, 0.45, 0.6)),
                ("highlight_tint", col(0.6, 0.55, 0.4)),
                ("vignette_on", ParamValue::Bool(false)),
            ],
            false,
        ),
        (
            "lumetri",
            vec![
                ("basic_on", ParamValue::Bool(false)),
                ("creative_on", ParamValue::Bool(false)),
                ("vignette_amount", fl(-3.0)),
                ("vignette_midpoint", fl(45.0)),
                ("vignette_roundness", fl(-30.0)),
                ("vignette_feather", fl(60.0)),
            ],
            false,
        ),
        (
            "lumetri",
            vec![
                ("temperature", fl(-15.0)),
                ("tint", fl(10.0)),
                ("exposure", fl(0.3)),
                ("contrast", fl(20.0)),
                ("highlights", fl(-10.0)),
                ("shadows", fl(15.0)),
                ("whites", fl(-5.0)),
                ("blacks", fl(5.0)),
                ("saturation", fl(105.0)),
                ("creative_sat", fl(110.0)),
                ("vibrance", fl(20.0)),
                ("faded_film", fl(15.0)),
                ("shadow_tint", col(0.48, 0.5, 0.55)),
                ("highlight_tint", col(0.52, 0.5, 0.45)),
                ("vignette_amount", fl(2.0)),
                ("vignette_midpoint", fl(50.0)),
                ("vignette_roundness", fl(20.0)),
                ("vignette_feather", fl(50.0)),
            ],
            false,
        ),
        (
            "lumetri",
            vec![("exposure", fl(4.0)), ("contrast", fl(100.0)), ("temperature", fl(100.0)), ("tint", fl(100.0)), ("whites", fl(100.0)), ("blacks", fl(100.0))],
            false,
        ),
        (
            "lumetri",
            vec![
                ("exposure", fl(-4.0)),
                ("contrast", fl(-100.0)),
                ("temperature", fl(-100.0)),
                ("tint", fl(-100.0)),
                ("whites", fl(-100.0)),
                ("blacks", fl(-100.0)),
            ],
            false,
        ),
        (
            "lumetri",
            vec![
                ("temperature", fl(10.0)),
                ("wheel_shadows", pt(0.3, -0.2)),
                ("wheel_midtones_l", fl(15.0)),
                ("wheel_highlights", pt(-0.2, 0.3)),
                ("wheel_highlights_l", fl(-10.0)),
            ],
            true,
        ),
        ("lumetri", vec![("look", ch(1)), ("look_intensity", fl(80.0))], true),
        ("lumetri", vec![("sharpen", fl(40.0))], true),
        (
            "lumetri",
            vec![("temperature", fl(10.0)), ("look", ch(1)), ("look_intensity", fl(100.0)), ("wheel_shadows", pt(0.2, -0.1)), ("sharpen", fl(30.0))],
            true,
        ),
        ("camera_shake", vec![("amount", fl(12.0)), ("zoom", fl(5.0)), ("motion_blur", fl(0.0))], false),
        ("camera_shake", vec![("amount", fl(16.0)), ("rotation", fl(2.0)), ("zoom", fl(6.0)), ("motion_blur", fl(12.0))], false),
        ("wiggle", vec![("amount", fl(10.0)), ("rotation", fl(3.0)), ("scale", fl(5.0))], false),
        ("rgb_split", vec![("amount", fl(10.0)), ("angle", fl(15.0)), ("mode", ch(0))], false),
        ("rgb_split", vec![("amount", fl(14.0)), ("mode", ch(1)), ("blend", fl(25.0))], false),
        ("lens_flare", vec![("brightness", fl(120.0)), ("size", fl(80.0)), ("lens_type", ch(0)), ("ghosts", fl(5.0))], false),
        ("lens_flare", vec![("brightness", fl(90.0)), ("lens_type", ch(1)), ("ghosts", fl(4.0)), ("blend", fl(20.0))], false),
        ("lens_flare", vec![("brightness", fl(100.0)), ("lens_type", ch(3)), ("ghosts", fl(6.0))], false),
        ("grow", vec![("from", fl(100.0)), ("to", fl(140.0))], false),
        ("shrink", vec![("from", fl(150.0)), ("to", fl(100.0))], false),
        ("spin", vec![("amount", fl(45.0)), ("scale", fl(120.0))], false),
        ("move", vec![("from", pt(0.0, 0.0)), ("to", pt(20.0, -10.0)), ("motion_blur", fl(0.0))], false),
        ("magnify", vec![("magnification", fl(180.0)), ("size", fl(12.0)), ("feather", fl(4.0)), ("shape", ch(0))], false),
        ("magnify", vec![("magnification", fl(150.0)), ("size", fl(10.0)), ("shape", ch(1)), ("mode", ch(1))], false),
        (
            "rounded_crop",
            vec![("left", fl(10.0)), ("top", fl(10.0)), ("right", fl(10.0)), ("bottom", fl(10.0)), ("radius", fl(6.0)), ("border", fl(2.0))],
            false,
        ),
        ("clone", vec![("columns", fl(2.0)), ("rows", fl(2.0)), ("gap", fl(2.0)), ("mirror", ParamValue::Bool(true))], false),
    ]
}

/// Every effect case on the GPU against its CPU reference, on the working image read back as f32.
#[test]
fn gpu_effects_match_cpu_exactly() {
    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    effects_match_cpu_exactly(&dev, &q);
}

/// The same on DX12 with FXC, wgpu's shader compiler when `dxcompiler.dll` is not shipped (as in
/// FilmCraft's builds). FXC aborted on the effect stage ("internal error: compilation aborted
/// unexpectedly"), so every Windows device on DX12 rendered effects, previews and exports on the
/// CPU. WARP stands in when there is no GPU.
#[cfg(windows)]
#[test]
fn gpu_effects_match_cpu_exactly_with_fxc() {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::DX12;
    desc.backend_options.dx12.shader_compiler = wgpu::Dx12Compiler::Fxc;
    let instance = wgpu::Instance::new(desc);
    let adapter = [false, true].into_iter().find_map(|force_fallback_adapter| {
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { force_fallback_adapter, ..Default::default() })).ok()
    });
    let Some(adapter) = adapter else {
        eprintln!("no DX12 adapter; skipping");
        return;
    };
    eprintln!("DX12 + FXC on {}", adapter.get_info().name);
    let (dev, q) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).expect("DX12 device");
    effects_match_cpu_exactly(&dev, &q);
}

fn effects_match_cpu_exactly(dev: &wgpu::Device, q: &wgpu::Queue) {
    let mut c = GpuCompositor::new(dev, q);
    assert!(c.fx.is_some(), "the effect stage did not build on this device (see the log for the pipeline error)");
    let (w, h) = (67u32, 41u32);
    let px = picture(w, h);
    let frame = VideoFrame::rgba_f32(w, h, px.clone());
    let mut failures = Vec::new();
    for (id, params, steps) in cases() {
        let e = effect(id, &params);
        let op = FxOp::eval(&e, &cx(Tick::ZERO, 1.0), w as usize, h as usize).unwrap_or_else(|| panic!("{id} has no GPU op"));
        assert!(op.gpu_ok(), "{id} {params:?}: not GPU-capable");
        let mut cpu = filmcraft_render::Image { w: w as usize, h: h as usize, px: px.clone() };
        op.apply(&mut cpu);
        let fx = LayerFx { size: (w, h), decimation: 1, turns: 0, ops: vec![op] };
        let (_, _, gpu) = c.effect_image(&frame, &fx).expect("effect image");
        let (worst, flips) = compare(&cpu.px, &gpu);
        eprintln!("{id} {params:?}: max rel diff {worst:.2e}, {:.3}% flipped", flips * 100.0);
        if worst > EXACT || flips > if steps { FLIPS } else { 0.0 } {
            failures.push(format!("{id} {params:?}: {worst:.2e}, flips {flips:.4}"));
        }
    }
    assert!(failures.is_empty(), "GPU effects differ from the CPU:\n{}", failures.join("\n"));
}

/// #3465 review: a neutral Three-Way Color Corrector leaves every value alone on both paths,
/// negative and HDR channels included.
#[test]
fn gpu_neutral_three_way_leaves_negative_and_hdr_values() {
    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut c = GpuCompositor::new(&dev, &q);
    let (w, h) = (16u32, 8u32);
    let mut px = picture(w, h);
    for (i, p) in px.chunks_mut(4).enumerate() {
        p[3] = 1.0;
        if i % 3 == 0 {
            p[0] = -0.1;
        }
        if i % 5 == 0 {
            p[1] = 2.0;
        }
    }
    let frame = VideoFrame::rgba_f32(w, h, px.clone());
    let e = effect("three_way_color", &[]);
    let op = FxOp::eval(&e, &cx(Tick::ZERO, 1.0), w as usize, h as usize).expect("three_way_color has a GPU op");
    assert!(op.is_identity_three_way());
    let mut cpu = filmcraft_render::Image { w: w as usize, h: h as usize, px: px.clone() };
    op.apply(&mut cpu);
    assert_eq!(cpu.px, px, "the CPU leaves a neutral corrector's input untouched");
    let (_, _, gpu) = c.effect_image(&frame, &LayerFx { size: (w, h), decimation: 1, turns: 0, ops: vec![op] }).expect("effect image");
    let (worst, flips) = compare(&px, &gpu);
    assert!(worst <= EXACT && flips == 0.0, "the GPU changed a neutral corrector's input: {worst:.2e}, {flips:.4} of the values");
}

#[test]
fn gpu_extract_zero_softness_has_no_fractional_edge() {
    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut c = GpuCompositor::new(&dev, &q);
    let (w, h) = (67, 41);
    let px = picture(w, h);
    let frame = VideoFrame::rgba_f32(w, h, px.clone());
    let mut masks = Vec::new();
    for invert in [false, true] {
        let e = effect("extract", &[("black", fl(90.0)), ("white", fl(160.0)), ("invert", ParamValue::Bool(invert))]);
        let op = FxOp::eval(&e, &cx(Tick::ZERO, 1.0), w as usize, h as usize).unwrap();
        let (_, _, gpu) = c.effect_image(&frame, &LayerFx { size: (w, h), decimation: 1, turns: 0, ops: vec![op] }).unwrap();
        for (src, out) in px.as_chunks::<4>().0.iter().zip(gpu.as_chunks::<4>().0.iter()) {
            assert_eq!(out[3], src[3], "Extract must preserve alpha");
            assert!(out[0] == 0.0 || out[0] == out[3], "zero softness produced a fractional edge: {out:?}");
            assert_eq!(out[0], out[1]);
            assert_eq!(out[0], out[2]);
        }
        masks.push(gpu);
    }
    for ((normal, inverted), src) in masks[0].as_chunks::<4>().0.iter().zip(masks[1].as_chunks::<4>().0.iter()).zip(px.as_chunks::<4>().0.iter()) {
        assert_eq!(normal[0] + inverted[0], src[3], "inversion must complement the premultiplied mask");
    }
}

/// Chains run in order (and Unsharp keeps its original while blurring, between other blurs).
#[test]
fn gpu_effect_chains_match_cpu() {
    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut c = GpuCompositor::new(&dev, &q);
    let (w, h) = (96u32, 54u32);
    let px = picture(w, h);
    let frame = VideoFrame::rgba_f32(w, h, px.clone());
    let chains: Vec<Vec<EffectInstance>> = vec![
        vec![
            effect("brightness_contrast", &[("brightness", fl(20.0)), ("contrast", fl(30.0))]),
            effect("gaussian_blur", &[("blurriness", fl(8.0))]),
            effect("tint", &[("amount", fl(50.0))]),
        ],
        vec![
            effect("gaussian_blur", &[("blurriness", fl(90.0)), ("repeat_edge", ParamValue::Bool(true))]),
            effect("unsharp_mask", &[("amount", fl(200.0)), ("radius", fl(4.0))]),
            effect("gaussian_blur", &[("blurriness", fl(3.0)), ("dimensions", ParamValue::Choice(1))]),
            effect("sharpen", &[("amount", fl(50.0))]),
        ],
        vec![
            effect("crop", &[("left", fl(10.0)), ("bottom", fl(20.0)), ("feather", fl(4.0))]),
            effect("transform", &[("rotation", fl(-15.0)), ("scale_height", fl(110.0))]),
            effect("horizontal_flip", &[]),
            effect("levels", &[("in_black", fl(15.0)), ("gamma", fl(80.0))]),
            effect("offset", &[("shift", pt(70.0, 10.0))]),
            effect("invert", &[("channel", ParamValue::Choice(4))]),
            effect("directional_blur", &[("length", fl(6.0)), ("direction", fl(90.0))]),
        ],
    ];
    for chain in chains {
        let ops: Vec<FxOp> = chain.iter().filter_map(|e| FxOp::eval(e, &cx(Tick::ZERO, 1.0), w as usize, h as usize)).collect();
        assert!(ops.iter().all(FxOp::gpu_ok));
        let mut cpu = filmcraft_render::Image { w: w as usize, h: h as usize, px: px.clone() };
        for op in &ops {
            op.apply(&mut cpu);
        }
        let names: Vec<&str> = chain.iter().map(|e| e.effect.as_str()).collect();
        let (_, _, gpu) = c.effect_image(&frame, &LayerFx { size: (w, h), decimation: 1, turns: 0, ops }).expect("effect image");
        let (worst, flips) = compare(&cpu.px, &gpu);
        eprintln!("{names:?}: max rel diff {worst:.2e}, {:.3}% flipped", flips * 100.0);
        assert!(worst < EXACT * 2.0 && flips == 0.0, "{names:?}: {worst}, {flips}");
    }
}

/// Keyframed parameters are evaluated at the layer's time on the CPU: the GPU result follows them.
#[test]
fn keyframed_effects_follow_time() {
    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut c = GpuCompositor::new(&dev, &q);
    let (w, h) = (48u32, 32u32);
    let px = picture(w, h);
    let frame = VideoFrame::rgba_f32(w, h, px.clone());
    let mut blur = effect("gaussian_blur", &[]);
    let mut bc = effect("brightness_contrast", &[]);
    let p = blur.params.get_mut("blurriness").expect("blurriness");
    p.put_keyframe(Tick::ZERO, fl(0.0));
    p.put_keyframe(Tick::from_seconds_f64(1.0), fl(30.0));
    let p = bc.params.get_mut("brightness").expect("brightness");
    p.put_keyframe(Tick::ZERO, fl(-50.0));
    p.put_keyframe(Tick::from_seconds_f64(1.0), fl(60.0));
    let mut last: Option<Vec<f32>> = None;
    for s in [0.0, 0.3, 0.75, 1.0] {
        let cx = cx(Tick::from_seconds_f64(s), 1.0);
        let ops: Vec<FxOp> = [&bc, &blur].iter().filter_map(|e| FxOp::eval(e, &cx, w as usize, h as usize)).collect();
        let mut cpu = filmcraft_render::Image { w: w as usize, h: h as usize, px: px.clone() };
        for op in &ops {
            op.apply(&mut cpu);
        }
        let (_, _, gpu) = c.effect_image(&frame, &LayerFx { size: (w, h), decimation: 1, turns: 0, ops }).expect("effect image");
        let (worst, flips) = compare(&cpu.px, &gpu);
        assert!(worst < EXACT && flips == 0.0, "t = {s}: {worst}, {flips}");
        assert_ne!(last.as_ref(), Some(&gpu), "t = {s}: the keyframes change the picture");
        last = Some(gpu);
    }
}

/// Hostile values: non-finite parameters stay on the CPU (`gpu_ok` is false), huge radii and
/// sizes are capped as on the CPU and run in bounded time on the GPU.
#[test]
fn hostile_parameters_are_bounded() {
    let (w, h) = (40usize, 24usize);
    let nan = [
        effect("brightness_contrast", &[("brightness", fl(f64::NAN))]),
        effect("gaussian_blur", &[("blurriness", fl(f64::INFINITY))]),
        effect("directional_blur", &[("length", fl(f64::NAN))]),
        effect("bokeh_blur", &[("rotation", fl(f64::NAN))]),
        effect("bokeh_blur", &[("highlight", fl(f64::INFINITY))]),
        effect("transform", &[("rotation", fl(f64::NAN))]),
        effect("crop", &[("left", fl(f64::NAN))]),
        effect("offset", &[("shift", pt(f64::INFINITY, 0.0))]),
        effect("levels", &[("in_black", fl(f64::NEG_INFINITY))]),
        effect("transform", &[("scale_height", fl(1e300))]),
        effect("transform", &[("scale_height", fl(0.0))]),
        effect("vignette", &[("amount", fl(f64::NAN))]),
        effect("vignette", &[("midpoint", fl(f64::INFINITY))]),
        effect("vignette", &[("roundness", fl(f64::NAN))]),
        effect("vignette", &[("feather", fl(f64::NAN))]),
        effect("video_limiter", &[("clip_level", fl(f64::NAN))]),
        effect("video_limiter", &[("compression", fl(f64::INFINITY))]),
        effect("video_limiter", &[("axis", fl(f64::NAN))]),
        effect("video_limiter", &[("warning_color", ParamValue::Color([f32::NAN, 0.0, 0.0, 1.0]))]),
        effect("lumetri", &[("exposure", fl(f64::NAN))]),
        effect("lumetri", &[("temperature", fl(f64::INFINITY))]),
        effect("lumetri", &[("contrast", fl(f64::NAN))]),
        effect("lumetri", &[("vignette_amount", fl(f64::NAN))]),
    ];
    for e in &nan {
        let op = FxOp::eval(e, &cx(Tick::ZERO, 1.0), w, h);
        // gaussian with an infinite radius is capped (no blur), which the GPU runs
        if e.effect == "gaussian_blur" {
            assert!(op.as_ref().is_some_and(FxOp::gpu_ok));
            continue;
        }
        assert!(op.as_ref().is_some_and(|o| !o.gpu_ok()), "{}: {op:?}", e.effect);
        // and the CPU reference copes
        let mut img = filmcraft_render::Image::filled(w, h, [0.3, 0.2, 0.1, 1.0]);
        if let Some(op) = op {
            op.apply(&mut img);
        }
    }
    // huge radii: box radii capped by the image size
    let op = FxOp::eval(&effect("gaussian_blur", &[("blurriness", fl(1e30))]), &cx(Tick::ZERO, 1.0), w, h);
    let Some(FxOp::Gaussian { rx, ry, .. }) = op else { panic!("{op:?}") };
    assert!(rx.iter().chain(&ry).all(|r| *r as usize <= 4 * w.max(h).max(8)), "{rx:?} {ry:?}");
    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut c = GpuCompositor::new(&dev, &q);
    let frame = VideoFrame::rgba_f32(w as u32, h as u32, picture(w as u32, h as u32));
    let ops = vec![
        FxOp::eval(&effect("gaussian_blur", &[("blurriness", fl(1e30))]), &cx(Tick::ZERO, 1.0), w, h).expect("op"),
        FxOp::eval(&effect("unsharp_mask", &[("radius", fl(1e30)), ("amount", fl(1e30))]), &cx(Tick::ZERO, 1.0), w, h).expect("op"),
        FxOp::eval(&effect("directional_blur", &[("length", fl(1e30))]), &cx(Tick::ZERO, 1.0), w, h).expect("op"),
        FxOp::eval(&effect("bokeh_blur", &[("amount", fl(1e30))]), &cx(Tick::ZERO, 1.0), w, h).expect("op"),
        FxOp::eval(&effect("bokeh_blur", &[("amount", fl(f64::NAN))]), &cx(Tick::ZERO, 1.0), w, h).expect("op"),
    ];
    let t0 = std::time::Instant::now();
    let (_, _, gpu) = c.effect_image(&frame, &LayerFx { size: (w as u32, h as u32), decimation: 1, turns: 0, ops }).expect("effect image");
    assert!(t0.elapsed().as_secs() < 30);
    assert_eq!(gpu.len(), w * h * 4);
    // a working image larger than any texture is refused, not attempted
    assert!(c.effect_image(&frame, &LayerFx { size: (1 << 20, 4), decimation: 1, turns: 0, ops: vec![FxOp::BlackWhite] }).is_none());
    // and the refusal ends its frame: the next frame, which uses no effect, releases the working
    // images the first one pooled
    c.composite(&FramePlan::Layers { width: w, height: h, layers: vec![PlanLayer::new(Arc::new(frame), Affine::IDENTITY, 1.0, Blend::Normal)] });
    assert!(c.fx.as_ref().is_some_and(|f| f.is_idle()), "working images kept after a refused effect image");
}

#[test]
fn lumetri_unsupported_sections_fall_back() {
    let (w, h) = (40usize, 24usize);
    // sharpen > 0 and input LUT (explicitly required by brief)
    let e = effect("lumetri", &[("sharpen", fl(10.0)), ("input_lut", ParamValue::Text("custom.cube".into()))]);
    let op = FxOp::eval(&e, &cx(Tick::ZERO, 1.0), w, h);
    assert!(op.as_ref().is_some_and(|o| !o.gpu_ok()), "sharpen > 0 and input_lut must fall back to CPU");

    // sharpen alone (GPU supported)
    let e = effect("lumetri", &[("sharpen", fl(20.0))]);
    let op = FxOp::eval(&e, &cx(Tick::ZERO, 1.0), w, h);
    assert!(op.as_ref().is_some_and(FxOp::gpu_ok));

    // input_lut alone
    let e = effect("lumetri", &[("input_lut", ParamValue::Text("test.cube".into()))]);
    let op = FxOp::eval(&e, &cx(Tick::ZERO, 1.0), w, h);
    assert!(op.as_ref().is_some_and(|o| !o.gpu_ok()));

    // look_lut
    let e = effect("lumetri", &[("look_lut", ParamValue::Text("look.cube".into()))]);
    let op = FxOp::eval(&e, &cx(Tick::ZERO, 1.0), w, h);
    assert!(op.as_ref().is_some_and(|o| !o.gpu_ok()));

    // look 1..=8 (GPU supported)
    let e = effect("lumetri", &[("look", ch(1))]);
    let op = FxOp::eval(&e, &cx(Tick::ZERO, 1.0), w, h);
    assert!(op.as_ref().is_some_and(FxOp::gpu_ok));

    // look > 8 (identity on GPU)
    let e = effect("lumetri", &[("look", ch(9))]);
    let op = FxOp::eval(&e, &cx(Tick::ZERO, 1.0), w, h);
    assert!(op.as_ref().is_some_and(FxOp::gpu_ok));

    // curve_luma modified (SDR: GPU supported)
    let e = effect("lumetri", &[("curve_luma", ParamValue::Curve(vec![[0.0, 0.1], [1.0, 0.9]]))]);
    let op = FxOp::eval(&e, &cx(Tick::ZERO, 1.0), w, h);
    assert!(op.as_ref().is_some_and(FxOp::gpu_ok));

    // hue_vs_sat non-empty (SDR: GPU supported)
    let e = effect("lumetri", &[("hue_vs_sat", ParamValue::Curve(vec![[0.5, 0.5]]))]);
    let op = FxOp::eval(&e, &cx(Tick::ZERO, 1.0), w, h);
    assert!(op.as_ref().is_some_and(FxOp::gpu_ok));

    // wheel offset (GPU supported)
    let e = effect("lumetri", &[("wheel_shadows", pt(0.5, 0.0))]);
    let op = FxOp::eval(&e, &cx(Tick::ZERO, 1.0), w, h);
    assert!(op.as_ref().is_some_and(FxOp::gpu_ok));

    // wheel lightness (GPU supported)
    let e = effect("lumetri", &[("wheel_midtones_l", fl(20.0))]);
    let op = FxOp::eval(&e, &cx(Tick::ZERO, 1.0), w, h);
    assert!(op.as_ref().is_some_and(FxOp::gpu_ok));

    // HSL secondary on (SDR: GPU supported when median radius <= 3)
    let e = effect("lumetri", &[("hsl_on", ParamValue::Bool(true))]);
    let op = FxOp::eval(&e, &cx(Tick::ZERO, 1.0), w, h);
    assert!(op.as_ref().is_some_and(FxOp::gpu_ok));

    // HSL secondary with denoise radius <= 6 (GPU supported); > 6 (falls back to CPU)
    let e = effect("lumetri", &[("hsl_on", ParamValue::Bool(true)), ("hsl_denoise", fl(100.0))]);
    let op = FxOp::eval(&e, &cx(Tick::ZERO, 2.0), w, h);
    assert!(op.as_ref().is_some_and(FxOp::gpu_ok));
    let op_huge = FxOp::eval(&e, &cx(Tick::ZERO, 3.0), w, h);
    assert!(op_huge.as_ref().is_some_and(|o| !o.gpu_ok()));

    // HDR working space: basic and secondary Lumetri run on GPU
    let mut cx_hdr = cx(Tick::ZERO, 1.0);
    cx_hdr.working = filmcraft_color::WorkingSpace::Rec2100Pq;
    let e = effect("lumetri", &[]);
    let op = FxOp::eval(&e, &cx_hdr, w, h);
    assert!(op.as_ref().is_some_and(FxOp::gpu_ok));
    let e_sec = effect("lumetri", &[("wheel_midtones_l", fl(20.0))]);
    let op_sec = FxOp::eval(&e_sec, &cx_hdr, w, h);
    assert!(op_sec.as_ref().is_some_and(FxOp::gpu_ok));
}

/// Layers with effect chains in a composited plan — YUV and RGBA sources, a decimated working
/// image, rotated / scaled placement, partial opacity and alpha, blend modes — match the CPU plan
/// executor.
#[test]
fn gpu_effect_layers_match_cpu_plan() {
    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut c = GpuCompositor::new(&dev, &q);
    let (w, h) = (320usize, 180usize);
    let ops = |list: &[EffectInstance], lw: u32, lh: u32, px_scale: f32| -> Vec<FxOp> {
        list.iter().filter_map(|e| FxOp::eval(e, &cx(Tick::ZERO, px_scale), lw as usize, lh as usize)).collect()
    };
    let chain_a = [
        effect("brightness_contrast", &[("brightness", fl(15.0)), ("contrast", fl(25.0))]),
        effect("gaussian_blur", &[("blurriness", fl(6.0))]),
        effect("tint", &[("amount", fl(40.0))]),
    ];
    let chain_b = [
        effect("crop", &[("left", fl(8.0)), ("right", fl(12.0)), ("feather", fl(6.0))]),
        effect("unsharp_mask", &[("amount", fl(120.0)), ("radius", fl(2.0))]),
        effect("color_balance", &[("hi_b", fl(60.0)), ("shadow_r", fl(40.0))]),
    ];
    let chain_c = [effect("mirror", &[("angle", fl(90.0))]), effect("gaussian_blur", &[("blurriness", fl(50.0)), ("dimensions", ParamValue::Choice(1))])];
    let ramp = ramp_layer(160, 120, 0);
    for mode in [Blend::Normal, Blend::Screen, Blend::Multiply, Blend::Overlay] {
        let plan = FramePlan::Layers {
            width: w,
            height: h,
            layers: vec![
                // YUV source decoded at half size (decimation 2) with effects, filling the output
                PlanLayer {
                    frame: yuv_frame(640, 360),
                    matrix: Affine::IDENTITY,
                    opacity: 1.0,
                    blend: Blend::Normal,
                    fx: Some(Arc::new(LayerFx { size: (320, 180), decimation: 2, turns: 0, ops: ops(&chain_c, 320, 180, 0.5) })),
                    input: None,
                },
                PlanLayer {
                    frame: ramp.clone(),
                    matrix: Affine::motion(Vec2::new(170.0, 95.0), Vec2::new(1.1, 1.1), 17.0, Vec2::new(80.0, 60.0)),
                    opacity: 0.8,
                    blend: mode,
                    fx: Some(Arc::new(LayerFx { size: (160, 120), decimation: 1, turns: 0, ops: ops(&chain_a, 160, 120, 1.0) })),
                    input: None,
                },
                PlanLayer::new(ramp.clone(), Affine::translate(10.0, 20.0), 0.5, Blend::Normal),
                PlanLayer {
                    frame: yuv_frame(320, 180),
                    matrix: Affine::motion(Vec2::new(250.0, 70.0), Vec2::new(0.45, 0.45), -9.0, Vec2::new(160.0, 90.0)),
                    opacity: 0.7,
                    blend: mode,
                    fx: Some(Arc::new(LayerFx { size: (320, 180), decimation: 1, turns: 0, ops: ops(&chain_b, 320, 180, 1.0) })),
                    input: None,
                },
            ],
        };
        let cpu = execute_cpu(&plan).over_black_rgba8();
        c.composite(&plan);
        let (_, _, gpu) = c.read_output().expect("readback");
        let keep = interior(&plan);
        let (p99, mean, max) = stats8(&cpu, &gpu, &keep);
        let (ap99, amean, _) = stats8(&cpu, &gpu, &vec![true; keep.len()]);
        eprintln!("{mode:?}: interior 8-bit p99 {p99} mean {mean:.3} max {max}; with edges p99 {ap99} mean {amean:.3}");
        assert!(p99 <= 6 && mean < 1.5, "{mode:?}: p99 {p99}, mean {mean}");
    }
}

/// Plans without effects never create working textures.
#[test]
fn plain_layers_skip_the_effect_stage() {
    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut c = GpuCompositor::new(&dev, &q);
    let plan = FramePlan::Layers { width: 64, height: 36, layers: vec![PlanLayer::new(yuv_frame(64, 36), Affine::IDENTITY, 1.0, Blend::Normal)] };
    c.composite(&plan);
    assert!(c.fx.as_ref().is_some_and(fx::FxStage::is_idle));
    let fx = LayerFx { size: (64, 36), decimation: 1, turns: 0, ops: vec![FxOp::BlackWhite] };
    let with = FramePlan::Layers {
        width: 64,
        height: 36,
        layers: vec![PlanLayer { fx: Some(Arc::new(fx)), ..PlanLayer::new(yuv_frame(64, 36), Affine::IDENTITY, 1.0, Blend::Normal) }],
    };
    c.composite(&with);
    assert!(!c.fx.as_ref().is_some_and(fx::FxStage::is_idle));
    // and they are released once no layer needs them
    c.composite(&plan);
    assert!(c.fx.as_ref().is_some_and(fx::FxStage::is_idle));
}

/// Without an effect stage (devices without compute shaders) the compositor renders a layer's
/// effects on the CPU itself: the picture is the same.
#[test]
fn layers_with_effects_fall_back_to_the_cpu_without_a_stage() {
    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let ops: Vec<FxOp> = [effect("tint", &[("amount", fl(70.0))]), effect("gaussian_blur", &[("blurriness", fl(10.0))])]
        .iter()
        .filter_map(|e| FxOp::eval(e, &cx(Tick::ZERO, 1.0), 160, 120))
        .collect();
    let plan = FramePlan::Layers {
        width: 200,
        height: 150,
        layers: vec![
            PlanLayer::new(yuv_frame(200, 150), Affine::IDENTITY, 1.0, Blend::Normal),
            PlanLayer {
                fx: Some(Arc::new(LayerFx { size: (160, 120), decimation: 1, turns: 0, ops })),
                ..PlanLayer::new(
                    ramp_layer(160, 120, 2),
                    Affine::motion(Vec2::new(100.0, 75.0), Vec2::new(0.9, 0.9), 8.0, Vec2::new(80.0, 60.0)),
                    0.8,
                    Blend::Screen,
                )
            },
        ],
    };
    let cpu = execute_cpu(&plan).over_black_rgba8();
    for stage in [true, false] {
        let mut c = GpuCompositor::new(&dev, &q);
        if !stage {
            c.fx = None;
        }
        c.composite(&plan);
        let (_, _, gpu) = c.read_output().expect("readback");
        let (p99, mean, _) = stats8(&cpu, &gpu, &interior(&plan));
        eprintln!("effect stage {stage}: interior p99 {p99}, mean {mean:.3}");
        assert!(p99 <= 6 && mean < 1.5, "stage {stage}: p99 {p99}, mean {mean}");
    }
}

/// The half-float upload is lossless for this input, so a 1:1 effect source draw must be too.
/// Odd dimensions expose interpolation drift that can invent opacity before any effect runs.
#[test]
fn effect_source_identity_preserves_odd_sized_half_float_texels() {
    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut c = GpuCompositor::new(&dev, &q);
    for (w, h) in [(67u32, 41u32), (96, 54), (64, 32)] {
        let px = picture(w, h);
        let frame = VideoFrame::rgba_f32(w, h, px.clone());
        for n in [0, 1] {
            let (ow, oh, gpu) = c.effect_image(&frame, &LayerFx { size: (w, h), decimation: n, turns: 0, ops: Vec::new() }).expect("source image");
            assert_eq!((ow, oh, gpu.len()), (w, h, px.len()));
            for (i, (expected, actual)) in px.iter().zip(&gpu).enumerate() {
                assert_eq!(actual.to_bits(), expected.to_bits(), "{w}x{h} n{n} source component{i}: {actual} != {expected}");
            }
        }
    }
}

#[test]
fn alpha_invert_does_not_amplify_invented_opacity_at_odd_source_pixels() {
    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut c = GpuCompositor::new(&dev, &q);
    let (w, h) = (67, 41);
    let px = picture(w, h);
    let frame = VideoFrame::rgba_f32(w, h, px.clone());
    let op = FxOp::Invert { channel: 4, blend: 0.2 };
    let mut cpu = filmcraft_render::Image { w: w as usize, h: h as usize, px: px.clone() };
    op.apply(&mut cpu);
    let (_, _, gpu) = c.effect_image(&frame, &LayerFx { size: (w, h), decimation: 1, turns: 0, ops: vec![op] }).expect("alpha invert image");
    assert_eq!(gpu.len(), px.len());
    let (worst, flips) = compare(&cpu.px, &gpu);
    assert!(worst <= EXACT && flips == 0.0, "alpha invert: {worst}, {flips}");
    let mut transparent = 0;
    for (source, result) in px.as_chunks::<4>().0.iter().zip(gpu.as_chunks::<4>().0.iter()) {
        if source[3] == 0.0 {
            transparent += 1;
            assert_eq!(&result[..3], &[0.0; 3], "a transparent source must not acquire neighboring RGB");
            assert!((result[3] - 0.8).abs() <= f32::EPSILON);
        }
    }
    assert_eq!(transparent, 402);
}

/// A turned working image (display rotation) matches the CPU's: decimated, then turned.
#[test]
fn effect_source_quarter_turns_match_the_cpu() {
    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut c = GpuCompositor::new(&dev, &q);
    for (w, h) in [(67u32, 41u32), (96, 54)] {
        let frame = VideoFrame::rgba_f32(w, h, picture(w, h));
        for n in [1, 2, 4] {
            for turns in 1..4u8 {
                let (dw, dh) = ((w / n) as usize, (h / n) as usize);
                let size = if turns % 2 == 1 { (dh as u32, dw as u32) } else { (dw as u32, dh as u32) };
                let fx = LayerFx { size, decimation: n, turns, ops: Vec::new() };
                let cpu = filmcraft_render::plan::effect_image(&frame, &fx);
                let (gw, gh, gpu) = c.effect_image(&frame, &fx).expect("turned source image");
                assert_eq!((gw as usize, gh as usize, gpu.len()), (cpu.w, cpu.h, cpu.px.len()));
                let (worst, flips) = compare(&cpu.px, &gpu);
                assert!(worst <= EXACT && flips == 0.0, "{w}x{h} n{n} turns{turns}: {worst}, {flips}");
            }
        }
    }
}

/// The exact source grid keeps the existing box-minification behavior at non-unit factors.
#[test]
fn effect_source_integer_decimation_preserves_cpu_box_oracle() {
    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut c = GpuCompositor::new(&dev, &q);
    for (w, h) in [(67u32, 41u32), (96, 54)] {
        let frame = VideoFrame::rgba_f32(w, h, picture(w, h));
        for n in [2, 4, 8] {
            let (ow, oh, cpu) = frame.to_linear_f32_decimated(n as usize);
            let (gw, gh, gpu) =
                c.effect_image(&frame, &LayerFx { size: (ow as u32, oh as u32), decimation: n, turns: 0, ops: Vec::new() }).expect("decimated source image");
            assert_eq!((gw as usize, gh as usize, gpu.len()), (ow, oh, cpu.len()));
            let (worst, flips) = compare(&cpu, &gpu);
            assert!(worst <= EXACT && flips == 0.0, "{w}x{h} n{n} source box: {worst}, {flips}");
        }
    }
}

/// GPU vs CPU parity for SDR Lumetri Curves (RGB + Hue/Luma/Sat curves) and HSL Secondary
/// (including median denoise, Gaussian mask blur, color adjust, and mask views).
#[test]
fn gpu_lumetri_curves_and_hsl_match_cpu() {
    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut c = GpuCompositor::new(&dev, &q);
    let (w, h) = (67u32, 41u32);
    let px = picture(w, h);
    let frame = VideoFrame::rgba_f32(w, h, px.clone());
    let cases: Vec<(&str, Vec<(&str, ParamValue)>)> = vec![
        (
            "rgb_and_luma_curves",
            vec![
                ("curve_luma", ParamValue::Curve(vec![[0.0, 0.05], [0.5, 0.58], [1.0, 0.95]])),
                ("curve_red", ParamValue::Curve(vec![[0.0, 0.0], [0.4, 0.5], [1.0, 1.0]])),
                ("curve_green", ParamValue::Curve(vec![[0.0, 0.02], [0.6, 0.52], [1.0, 0.98]])),
                ("curve_blue", ParamValue::Curve(vec![[0.0, 0.0], [0.5, 0.42], [1.0, 1.0]])),
            ],
        ),
        (
            "hsl_curves",
            vec![
                ("hue_vs_hue", ParamValue::Curve(vec![[0.1, 0.55], [0.5, 0.4], [0.9, 0.6]])),
                ("hue_vs_sat", ParamValue::Curve(vec![[0.2, 0.7], [0.7, 0.3]])),
                ("luma_vs_sat", ParamValue::Curve(vec![[0.2, 0.3], [0.8, 0.75]])),
                ("sat_vs_sat", ParamValue::Curve(vec![[0.2, 0.65], [0.8, 0.4]])),
                ("hue_vs_luma", ParamValue::Curve(vec![[0.3, 0.62], [0.7, 0.38]])),
                ("sat_vs_luma", ParamValue::Curve(vec![[0.2, 0.62], [0.8, 0.35]])),
                ("curve_low_soft", fl(35.0)),
                ("curve_high_soft", fl(40.0)),
            ],
        ),
        (
            "resolve_primaries_extra",
            vec![
                ("contrast", fl(40.0)),
                ("contrast_pivot", fl(35.0)),
                ("color_boost", fl(45.0)),
                ("midtone_detail", fl(50.0)),
                ("primary_hue", fl(56.0)),
                ("lum_mix", fl(25.0)),
                ("wheel_shadows", ParamValue::Vec2(filmcraft_geom::Vec2::new(0.4, -0.2))),
            ],
        ),
        (
            "color_slice",
            vec![
                ("cs_on", ParamValue::Bool(true)),
                ("cs_red_sat", fl(40.0)),
                ("cs_red_den", fl(-25.0)),
                ("cs_red_hue", fl(15.0)),
                ("cs_yellow_sat", fl(-30.0)),
                ("cs_yellow_den", fl(35.0)),
                ("cs_yellow_hue", fl(-10.0)),
                ("cs_green_sat", fl(25.0)),
                ("cs_cyan_den", fl(30.0)),
                ("cs_blue_sat", fl(50.0)),
                ("cs_blue_den", fl(-40.0)),
                ("cs_magenta_hue", fl(20.0)),
                ("cs_skin_sat", fl(-20.0)),
                ("cs_skin_den", fl(15.0)),
                ("cs_skin_hue", fl(-12.0)),
            ],
        ),
        (
            "color_warper",
            vec![
                ("cw_on", ParamValue::Bool(true)),
                (
                    "cw_hs_grid",
                    ParamValue::Curve(
                        (0..48)
                            .map(|i| {
                                let s = i / 4;
                                let r = i % 4;
                                let dh = if s == 2 && r >= 2 { 0.06 } else { -0.02 * ((s % 3) as f32) };
                                let ds = if r == 2 { 0.14 } else { -0.05 };
                                [dh, ds]
                            })
                            .collect(),
                    ),
                ),
                (
                    "cw_cl_grid",
                    ParamValue::Curve(
                        (0..48)
                            .map(|i| {
                                let s = i / 4;
                                let r = i % 4;
                                let dc = if s % 4 == 1 { 0.09 } else { -0.04 };
                                let dl = if r >= 2 { 0.08 } else { -0.03 };
                                [dc, dl]
                            })
                            .collect(),
                    ),
                ),
            ],
        ),
        (
            "qualifier_node_key_hsl_masks_primaries",
            vec![
                ("hsl_on", ParamValue::Bool(true)),
                ("hsl_key_scope", ch(0)),
                ("hsl_hue", fl(120.0)),
                ("hsl_hue_range", fl(90.0)),
                ("hsl_sat_max", fl(85.0)),
                ("hsl_clean_black", fl(15.0)),
                ("hsl_clean_white", fl(10.0)),
                ("hsl_in_out", fl(40.0)),
                ("key_gain", fl(80.0)),
                ("exposure", fl(1.5)),
                ("contrast", fl(45.0)),
            ],
        ),
        (
            "qualifier_rgb_inverted",
            vec![
                ("hsl_on", ParamValue::Bool(true)),
                ("hsl_key_scope", ch(0)),
                ("hsl_mode", ch(1)),
                ("hsl_r_min", fl(30.0)),
                ("hsl_r_max", fl(90.0)),
                ("hsl_g_max", fl(65.0)),
                ("hsl_invert_key", ParamValue::Bool(true)),
                ("temperature", fl(-45.0)),
            ],
        ),
        (
            "qualifier_luma_in_out_highlight",
            vec![
                ("hsl_on", ParamValue::Bool(true)),
                ("hsl_key_scope", ch(0)),
                ("hsl_mode", ch(2)),
                ("hsl_luma_min", fl(25.0)),
                ("hsl_luma_max", fl(75.0)),
                ("hsl_in_out", fl(-50.0)),
                ("hsl_show_mask", ch(1)),
            ],
        ),
        (
            "qualifier_3d_samples",
            vec![
                ("hsl_on", ParamValue::Bool(true)),
                ("hsl_key_scope", ch(0)),
                ("hsl_mode", ch(3)),
                ("hsl_3d_samples", ParamValue::Text("[[0.85,0.2,0.2,0.18],[0.2,0.8,0.2,-0.15]]".into())),
                ("hsl_blur", fl(15.0)),
                ("saturation", fl(20.0)),
            ],
        ),
        (
            "hsl_secondary_color",
            vec![
                ("hsl_on", ParamValue::Bool(true)),
                ("hsl_hue", fl(120.0)),
                ("hsl_hue_range", fl(90.0)),
                ("hsl_sat_min", fl(10.0)),
                ("hsl_luma_min", fl(5.0)),
                ("hsl_luma_max", fl(95.0)),
                ("hsl_soft", fl(35.0)),
                ("hsl_temp", fl(30.0)),
                ("hsl_tint", fl(-20.0)),
                ("hsl_sat", fl(140.0)),
                ("hsl_hue_shift", fl(45.0)),
                ("hsl_denoise", fl(60.0)),
                ("hsl_blur", fl(25.0)),
            ],
        ),
        ("hsl_secondary_mask_gray", vec![("hsl_on", ParamValue::Bool(true)), ("hsl_hue", fl(200.0)), ("hsl_show_mask", ch(1)), ("hsl_denoise", fl(40.0))]),
        ("hsl_secondary_mask_black", vec![("hsl_on", ParamValue::Bool(true)), ("hsl_hue", fl(40.0)), ("hsl_show_mask", ch(2))]),
        ("hsl_secondary_mask_white", vec![("hsl_on", ParamValue::Bool(true)), ("hsl_hue", fl(310.0)), ("hsl_show_mask", ch(3))]),
    ];

    for (name, params) in cases {
        let e = effect("lumetri", &params);
        let op = FxOp::eval(&e, &cx(Tick::ZERO, 1.0), w as usize, h as usize).unwrap_or_else(|| panic!("{name}: no op"));
        assert!(op.gpu_ok(), "{name}: must be gpu_ok");
        let mut cpu = filmcraft_render::Image { w: w as usize, h: h as usize, px: px.clone() };
        op.apply(&mut cpu);
        let fx = LayerFx { size: (w, h), decimation: 1, turns: 0, ops: vec![op] };
        let (_, _, gpu) = c.effect_image(&frame, &fx).unwrap_or_else(|| panic!("{name}: effect image returned None (fx={})", c.fx.is_some()));
        let (worst, flips) = compare(&cpu.px, &gpu);
        eprintln!("{name}: max rel diff {worst:.2e}, {:.3}% flipped", flips * 100.0);
        assert!(worst <= EXACT && flips <= FLIPS, "{name}: {worst}, {flips}");
    }
}

/// GPU vs CPU parity for Masked Lumetri (Power Window) combining HSL Secondary + Sharpen
/// (requiring both `orig` and `mask_orig` simultaneously -> 4 pooled textures) AND composited
/// `FramePlan` execution plus uniform buffer pool reuse across repeated frames.
#[test]
fn gpu_masked_lumetri_and_hsl_match_cpu() {
    use filmcraft_project::{Mask, MaskPath};
    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut c = GpuCompositor::new(&dev, &q);
    let (w, h) = (96usize, 54usize);
    let px = picture(w as u32, h as u32);
    let frame = Arc::new(VideoFrame::rgba_f32(w as u32, h as u32, px.clone()));

    let mut e = effect(
        "lumetri",
        &[
            ("exposure", fl(1.0)),
            ("contrast", fl(30.0)),
            ("saturation", fl(140.0)),
            ("curve_luma", ParamValue::Curve(vec![[0.0, 0.05], [0.5, 0.65], [1.0, 0.95]])),
            ("hsl_on", ParamValue::Bool(true)),
            ("hsl_hue", fl(150.0)),
            ("hsl_hue_range", fl(120.0)),
            ("hsl_sat", fl(150.0)),
            ("hsl_denoise", fl(50.0)),
            ("hsl_blur", fl(20.0)),
            ("sharpen", fl(35.0)),
        ],
    );
    let mut mask = Mask::new("power-window", MaskPath::ellipse(Vec2::new(48.0, 27.0), Vec2::new(28.0, 16.0)));
    mask.feather.value = ParamValue::Float(6.0);
    e.masks.push(mask);

    let op = FxOp::eval_masked(&e, &cx(Tick::ZERO, 1.0), w, h).expect("masked lumetri op");
    assert!(op.gpu_ok(), "masked lumetri must be gpu_ok");

    let mut cpu = filmcraft_render::Image { w, h, px: px.clone() };
    op.apply(&mut cpu);
    let fx = LayerFx { size: (w as u32, h as u32), decimation: 1, turns: 0, ops: vec![op.clone()] };
    let (_, _, gpu) = c.effect_image(&frame, &fx).expect("masked effect image");
    let (worst, flips) = compare(&cpu.px, &gpu);
    assert!(worst <= EXACT && flips <= FLIPS, "masked lumetri direct: {worst}, {flips}");

    // Also test inside a full FramePlan::Layers composite, repeated twice to verify uniform pool reuse.
    let plan = FramePlan::Layers {
        width: w,
        height: h,
        layers: vec![PlanLayer { frame: frame.clone(), matrix: Affine::IDENTITY, opacity: 1.0, blend: Blend::Normal, fx: Some(Arc::new(fx)), input: None }],
    };
    let cpu_plan = execute_cpu(&plan).over_black_rgba8();
    c.composite(&plan);
    let (_, _, gpu_plan) = c.read_output().expect("plan readback");
    let keep = vec![true; w * h];
    let (p99, mean, max) = stats8(&cpu_plan, &gpu_plan, &keep);
    assert!(p99 <= 2 && mean < 0.5, "masked lumetri plan: p99={p99} mean={mean} max={max}");

    let pool_after_first = c.fx.as_ref().map_or(0, |f| f.uniform_pool_len());
    assert!(pool_after_first > 0);
    c.composite(&plan);
    let (_, _, gpu_plan2) = c.read_output().expect("plan readback 2");
    assert_eq!(gpu_plan, gpu_plan2);
    assert_eq!(c.fx.as_ref().map_or(0, |f| f.uniform_pool_len()), pool_after_first, "uniform buffer pool grew on repeated frame");

    // Also test Node Key + Gradient Power Window + Highlight White/Black mode parity
    let mut e_hi = effect(
        "lumetri",
        &[
            ("hsl_on", ParamValue::Bool(true)),
            ("hsl_key_scope", ParamValue::Choice(0)),
            ("hsl_hue", fl(120.0)),
            ("hsl_hue_range", fl(90.0)),
            ("hsl_show_mask", ParamValue::Choice(3)),
            ("key_gain", fl(75.0)),
        ],
    );
    e_hi.masks.push(Mask::gradient("grad", Vec2::new(40.0, 20.0), Vec2::new(60.0, 45.0), 12.0));
    let op_hi = FxOp::eval_masked(&e_hi, &cx(Tick::ZERO, 1.0), w, h).expect("highlight op");
    assert!(op_hi.gpu_ok());
    let mut cpu_hi = filmcraft_render::Image { w, h, px };
    op_hi.apply(&mut cpu_hi);
    let fx_hi = LayerFx { size: (w as u32, h as u32), decimation: 1, turns: 0, ops: vec![op_hi] };
    let (_, _, gpu_hi) = c.effect_image(&frame, &fx_hi).expect("highlight effect image");
    let (worst_hi, flips_hi) = compare(&cpu_hi.px, &gpu_hi);
    assert!(worst_hi <= EXACT && flips_hi <= FLIPS, "highlight node_key+grad: {worst_hi}, {flips_hi}");
}

#[test]
fn gpu_color_dag_outside_parallel_layer_and_splitter_match_cpu() {
    use filmcraft_project::{ColorGraph, LayerBlendMode, Mask, MaskPath, ParamValue, SplitSpace};
    use filmcraft_render::color_graph::compile_color_graph;

    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut c = GpuCompositor::new(&dev, &q);
    let (w, h) = (80usize, 48usize);
    let px = picture(w as u32, h as u32);
    let frame = Arc::new(VideoFrame::rgba_f32(w as u32, h as u32, px.clone()));
    let ctx = cx(Tick::ZERO, 1.0);

    // 1. Outside Node: Node 1 grades inside an ellipse window (+ qualifiers), Outside grades the exterior
    {
        let mut g = ColorGraph::new();
        let mut inside_fx = effect(
            "lumetri",
            &[("exposure", fl(0.9)), ("temperature", fl(40.0)), ("hsl_on", ParamValue::Bool(true)), ("hsl_hue", fl(20.0)), ("hsl_hue_range", fl(90.0))],
        );
        inside_fx.masks.push(Mask::new("win", MaskPath::ellipse(Vec2::new(40.0, 24.0), Vec2::new(22.0, 14.0))));
        let n1 = g.add_serial_node(None, inside_fx).unwrap();
        let outside_fx = effect("lumetri", &[("exposure", fl(-0.8)), ("saturation", fl(35.0)), ("tint", fl(-30.0))]);
        let _n_out = g.add_outside_node(n1, outside_fx).unwrap();

        let ops = compile_color_graph(&g, &std::collections::BTreeMap::new(), &ctx, w, h).expect("compile outside dag");
        assert_eq!(ops.len(), 1);
        assert!(ops[0].gpu_ok());
        let mut cpu = filmcraft_render::Image { w, h, px: px.clone() };
        ops[0].apply(&mut cpu);
        let fx = LayerFx { size: (w as u32, h as u32), decimation: 1, turns: 0, ops };
        let (_, _, gpu) = c.effect_image(&frame, &fx).expect("gpu outside dag");
        let (worst, flips) = compare(&cpu.px, &gpu);
        assert!(worst <= EXACT && flips <= FLIPS, "Outside DAG parity: worst={worst}, flips={flips}");
    }

    // 2. ParallelMixer + LayerMixer with Screen blend & Window Key
    {
        let mut g = ColorGraph::new();
        let n1 = g.add_serial_node(None, effect("lumetri", &[("exposure", fl(0.35)), ("contrast", fl(15.0))])).unwrap();
        let (_p_branch, p_mix) = g.add_branched_node(n1, effect("lumetri", &[("temperature", fl(-35.0)), ("vibrance", fl(25.0))]), false).unwrap();
        let mut top_fx = effect("lumetri", &[("exposure", fl(0.75)), ("tint", fl(25.0))]);
        top_fx.masks.push(Mask::gradient("g", Vec2::new(20.0, 10.0), Vec2::new(60.0, 38.0), 8.0));
        let (_l_branch, l_mix) = g.add_branched_node(p_mix, top_fx, true).unwrap();
        if let Some(mn) = g.node_mut(l_mix)
            && let filmcraft_project::ColorNodeKind::LayerMixer { blend_modes, gains, .. } = &mut mn.kind
        {
            blend_modes[1] = LayerBlendMode::Screen;
            gains[1] = 0.85;
        }

        let ops = compile_color_graph(&g, &std::collections::BTreeMap::new(), &ctx, w, h).expect("compile parallel+layer dag");
        assert!(ops[0].gpu_ok());
        let mut cpu = filmcraft_render::Image { w, h, px: px.clone() };
        ops[0].apply(&mut cpu);
        let fx = LayerFx { size: (w as u32, h as u32), decimation: 1, turns: 0, ops };
        let (_, _, gpu) = c.effect_image(&frame, &fx).expect("gpu parallel+layer dag");
        let (worst, flips) = compare(&cpu.px, &gpu);
        assert!(worst <= EXACT && flips <= FLIPS, "Parallel+Layer DAG parity: worst={worst}, flips={flips}");
    }

    // 3. Splitter / Combiner in YCbCr space grading Luma (Y) independently from Chroma (Cb, Cr)
    {
        let mut g = ColorGraph::new();
        let (_spl, chs, _cmb) = g.add_splitter_combiner(None, SplitSpace::YCbCr).unwrap();
        if let Some(y_node) = g.node_mut(chs[0])
            && let Some(ef) = y_node.kind.effect_mut()
        {
            ef.params.insert("contrast".into(), filmcraft_project::Param::new(fl(30.0)));
        }
        let ops = compile_color_graph(&g, &std::collections::BTreeMap::new(), &ctx, w, h).expect("compile splitter dag");
        assert!(ops[0].gpu_ok());
        let mut cpu = filmcraft_render::Image { w, h, px };
        ops[0].apply(&mut cpu);
        let fx = LayerFx { size: (w as u32, h as u32), decimation: 1, turns: 0, ops };
        let (_, _, gpu) = c.effect_image(&frame, &fx).expect("gpu splitter dag");
        let (worst, flips) = compare(&cpu.px, &gpu);
        assert!(worst <= EXACT && flips <= FLIPS, "Splitter/Combiner DAG parity: worst={worst}, flips={flips}");
    }
}

#[test]
fn gpu_lumetri_phase2_wheels_and_rgb_mixer_match_cpu() {
    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut c = GpuCompositor::new(&dev, &q);
    let (w, h) = (64u32, 48u32);
    let px = picture(w, h);
    let frame = VideoFrame::rgba_f32(w, h, px.clone());
    let ctx = cx(Tick::ZERO, 1.0);

    let cases: Vec<(&str, Vec<(&str, ParamValue)>)> = vec![
        (
            "resolve_lgg_wheels_with_offset",
            vec![
                ("grade_model", ParamValue::Choice(0)),
                ("wheel_shadows", ParamValue::Vec2(Vec2::new(0.4, -0.2))),
                ("wheel_shadows_l", fl(12.0)),
                ("wheel_midtones", ParamValue::Vec2(Vec2::new(-0.25, 0.3))),
                ("wheel_midtones_l", fl(-10.0)),
                ("wheel_highlights", ParamValue::Vec2(Vec2::new(0.2, 0.25))),
                ("wheel_highlights_l", fl(15.0)),
                ("wheel_offset", ParamValue::Vec2(Vec2::new(-0.15, 0.1))),
                ("wheel_offset_l", fl(8.0)),
            ],
        ),
        (
            "log_wheels_custom_ranges",
            vec![
                ("log_shadows", ParamValue::Vec2(Vec2::new(-0.3, 0.2))),
                ("log_shadows_l", fl(-8.0)),
                ("log_midtones", ParamValue::Vec2(Vec2::new(0.25, 0.1))),
                ("log_highlights", ParamValue::Vec2(Vec2::new(0.15, -0.3))),
                ("log_offset_l", fl(5.0)),
                ("log_low_range", fl(28.0)),
                ("log_high_range", fl(64.0)),
            ],
        ),
        (
            "hdr_wheels_zones_and_global",
            vec![
                ("hdr_w_black_exp", fl(-0.5)),
                ("hdr_w_dark", ParamValue::Vec2(Vec2::new(0.2, -0.15))),
                ("hdr_w_shadow_exp", fl(0.35)),
                ("hdr_w_light", ParamValue::Vec2(Vec2::new(-0.15, 0.25))),
                ("hdr_w_highlight_exp", fl(0.6)),
                ("hdr_w_specular_exp", fl(-0.4)),
                ("hdr_w_global_exp", fl(0.2)),
                ("hdr_zone_falloff", fl(40.0)),
                ("hdr_wheel_range", fl(0.25)),
            ],
        ),
        (
            "rgb_mixer_preserve_luma_and_mono",
            vec![
                ("mix_rr", fl(130.0)),
                ("mix_rg", fl(-20.0)),
                ("mix_rb", fl(10.0)),
                ("mix_gr", fl(15.0)),
                ("mix_gg", fl(95.0)),
                ("mix_gb", fl(-10.0)),
                ("mix_br", fl(-15.0)),
                ("mix_bg", fl(25.0)),
                ("mix_bb", fl(110.0)),
                ("mix_preserve_lum", ParamValue::Bool(true)),
            ],
        ),
    ];

    for (name, params) in cases {
        let e = effect("lumetri", &params);
        let op = FxOp::eval(&e, &ctx, w as usize, h as usize).unwrap_or_else(|| panic!("{name}: eval None"));
        assert!(op.gpu_ok(), "{name}: expected gpu_ok");
        let mut cpu = filmcraft_render::Image { w: w as usize, h: h as usize, px: px.clone() };
        op.apply(&mut cpu);
        let fx = LayerFx { size: (w, h), decimation: 1, turns: 0, ops: vec![op] };
        let (_, _, gpu) = c.effect_image(&frame, &fx).unwrap_or_else(|| panic!("{name}: gpu returned None"));
        let (worst, flips) = compare(&cpu.px, &gpu);
        assert!(worst <= EXACT && flips <= FLIPS, "{name}: CPU/GPU mismatch worst={worst:.2e}, flips={flips:.4}");
    }
}

#[test]
fn gpu_lumetri_phase5_cst_and_sizing_match_cpu() {
    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut c = GpuCompositor::new(&dev, &q);
    let (w, h) = (80u32, 48u32);
    let px = picture(w, h);
    let frame = VideoFrame::rgba_f32(w, h, px.clone());
    let ctx = cx(Tick::ZERO, 1.0);

    let cases: Vec<(&str, Vec<(&str, ParamValue)>)> = vec![
        (
            "cst_slog3_to_rec709_bt2390",
            vec![
                ("cst_on", ParamValue::Bool(true)),
                ("cst_in_space", ParamValue::Choice(5)),
                ("cst_in_gamma", ParamValue::Choice(7)),
                ("cst_out_space", ParamValue::Choice(0)),
                ("cst_out_gamma", ParamValue::Choice(0)),
                ("cst_tone_map", ParamValue::Choice(1)),
                ("cst_gamut_map", ParamValue::Choice(1)),
            ],
        ),
        (
            "cst_davinci_wg_to_acescct",
            vec![
                ("cst_on", ParamValue::Bool(true)),
                ("cst_in_space", ParamValue::Choice(3)),
                ("cst_in_gamma", ParamValue::Choice(5)),
                ("cst_out_space", ParamValue::Choice(4)),
                ("cst_out_gamma", ParamValue::Choice(6)),
                ("cst_tone_map", ParamValue::Choice(0)),
                ("cst_gamut_map", ParamValue::Choice(2)),
            ],
        ),
        (
            "node_sizing_zoom_rotate_blanking",
            vec![
                ("sizing_pan", fl(8.0)),
                ("sizing_tilt", fl(-5.0)),
                ("sizing_zoom", fl(118.0)),
                ("sizing_rotate", fl(12.5)),
                ("sizing_flip_h", ParamValue::Bool(true)),
                ("sizing_blanking", ParamValue::Choice(4)),
            ],
        ),
    ];

    for (name, params) in cases {
        let e = effect("lumetri", &params);
        let op = FxOp::eval(&e, &ctx, w as usize, h as usize).unwrap_or_else(|| panic!("{name}: eval None"));
        assert!(op.gpu_ok(), "{name}: expected gpu_ok");
        let mut cpu = filmcraft_render::Image { w: w as usize, h: h as usize, px: px.clone() };
        op.apply(&mut cpu);
        let fx = LayerFx { size: (w, h), decimation: 1, turns: 0, ops: vec![op] };
        let (_, _, gpu) = c.effect_image(&frame, &fx).unwrap_or_else(|| panic!("{name}: gpu returned None"));
        let (worst, flips) = compare(&cpu.px, &gpu);
        assert!(worst <= EXACT && flips <= FLIPS, "{name}: CPU/GPU mismatch worst={worst:.2e}, flips={flips:.4}");
    }
}

#[test]
fn gpu_lumetri_hdr_matches_cpu() {
    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut c = GpuCompositor::new(&dev, &q);
    let (w, h) = (16u32, 12u32);
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let v = (y as f32 + 0.5) / h as f32;
            // Range spanning 0.05..12.0 (SDR through HDR specular highlights).
            px.extend_from_slice(&[0.05 + u * 8.0, 0.1 + v * 12.0, 0.2 + (u * v) * 4.0, 1.0]);
        }
    }
    let frame = VideoFrame::rgba_f32(w, h, px.clone());
    let e = effect("lumetri", &[("exposure", fl(0.5)), ("contrast", fl(40.0)), ("hdr_specular", fl(-50.0))]);

    for working in [filmcraft_color::WorkingSpace::Rec2100Pq, filmcraft_color::WorkingSpace::Rec2100Hlg] {
        let ctx = FxCtx {
            t: Tick::ZERO,
            px_scale: 1.0,
            seconds: 0.0,
            timecode: "",
            clip_name: "",
            project: None,
            env: None,
            frame_rate: 24.0,
            working,
            mask_scale: 1.0,
        };
        let op = FxOp::eval(&e, &ctx, w as usize, h as usize).expect("HDR basic Lumetri runs on GPU");
        assert!(op.gpu_ok(), "{working:?}: expected gpu_ok");
        let mut cpu = filmcraft_render::Image { w: w as usize, h: h as usize, px: px.clone() };
        filmcraft_render::effects::apply(&mut cpu, &e, &ctx);
        let fx = LayerFx { size: (w, h), decimation: 1, turns: 0, ops: vec![op] };
        let (_, _, gpu) = c.effect_image(&frame, &fx).expect("gpu returned None");
        let (worst, flips) = compare(&cpu.px, &gpu);
        assert!(worst <= 5e-3 && flips <= FLIPS, "{working:?}: HDR CPU/GPU mismatch worst={worst:.2e}, flips={flips:.4}");
    }
}

#[test]
fn gpu_flat_effect_and_opacity_masks_match_cpu() {
    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut c = GpuCompositor::new(&dev, &q);
    let (w, h) = (32u32, 24u32);
    let px = picture(w, h);
    let frame = VideoFrame::rgba_f32(w, h, px.clone());
    let ctx = cx(Tick::ZERO, 1.0);

    let mut inv = effect("invert", &[]);
    let mut m = filmcraft_project::Mask::new("Rect", filmcraft_project::MaskPath::rect(4.0, 4.0, 24.0, 18.0));
    m.feather.value = fl(3.0);
    inv.masks.push(m.clone());

    let op_masked = FxOp::eval_masked(&inv, &ctx, w as usize, h as usize).expect("eval_masked");
    assert!(op_masked.gpu_ok());
    let flat_cov = filmcraft_render::mask::prepare(&[m], Tick::ZERO, 1.0);
    let op_opacity = FxOp::OpacityMask(filmcraft_render::gpufx::MaskCoverage::from_flat(w, h, std::sync::Arc::new(flat_cov)));
    assert!(op_opacity.gpu_ok());

    let mut cpu = filmcraft_render::Image { w: w as usize, h: h as usize, px: px.clone() };
    op_masked.apply(&mut cpu);
    op_opacity.apply(&mut cpu);

    let fx = LayerFx { size: (w, h), decimation: 1, turns: 0, ops: vec![op_masked, op_opacity] };
    let (_, _, gpu) = c.effect_image(&frame, &fx).expect("gpu returned None");
    let (worst, flips) = compare(&cpu.px, &gpu);
    assert!(worst <= EXACT && flips <= FLIPS, "GPU mask mismatch worst={worst:.2e}, flips={flips:.4}");
}

#[test]
fn gpu_minifying_transform_and_crop_match_cpu() {
    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut c = GpuCompositor::new(&dev, &q);
    let (w, h) = (64u32, 48u32);
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let v = (y as f32 + 0.5) / h as f32;
            px.extend_from_slice(&[u, v, ((x + y) % 5) as f32 * 0.2, 1.0]);
        }
    }
    let frame = VideoFrame::rgba_f32(w, h, px.clone());
    let ctx = cx(Tick::ZERO, 1.0);
    let mut tr = effect("transform", &[("scale_height", fl(20.0)), ("rotation", fl(15.0))]);
    tr.param_mut("uniform_scale").unwrap().value = ParamValue::Bool(true);
    let mut cr = effect("crop", &[("left", fl(-60.0)), ("right", fl(-60.0))]);
    cr.param_mut("zoom").unwrap().value = ParamValue::Bool(true);

    for (name, e) in [("minify_transform_20pct", tr), ("minify_crop_zoom", cr)] {
        let op = FxOp::eval(&e, &ctx, w as usize, h as usize).expect(name);
        assert!(op.gpu_ok(), "{name} should be gpu_ok");
        let mut cpu = filmcraft_render::Image { w: w as usize, h: h as usize, px: px.clone() };
        op.apply(&mut cpu);
        let fx = LayerFx { size: (w, h), decimation: 1, turns: 0, ops: vec![op] };
        let (_, _, gpu) = c.effect_image(&frame, &fx).expect("gpu returned None");
        let (worst, flips) = compare(&cpu.px, &gpu);
        assert!(worst <= EXACT && flips <= FLIPS, "{name}: CPU/GPU mismatch worst={worst:.2e}, flips={flips:.4}");
    }
}

#[test]
fn gpu_vfx_dag_matches_cpu() {
    use filmcraft_geom::Vec2;
    use filmcraft_project::{
        LayerBlendMode, Mask, MaskPath, MergeOperator, Param, VfxEdge, VfxEndpoint, VfxGraph, VfxInputSlot, VfxNode, VfxNodeId, VfxNodeKind, VfxNodeSettings,
        VfxPortKind,
    };

    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut c = GpuCompositor::new(&dev, &q);
    let (w, h) = (48u32, 32u32);
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let v = (y as f32 + 0.5) / h as f32;
            px.extend_from_slice(&[u * 0.8 + 0.1, v * 0.7 + 0.15, 0.4, 1.0]);
        }
    }
    let frame = VideoFrame::rgba_f32(w, h, px.clone());
    let ctx = cx(Tick::ZERO, 1.0);

    // Build a diamond DAG:
    // MediaIn -> Invert (n1) -\
    //         -> Tint (n2)   --> Merge (Screen, scale 0.6, Mask n4) -> MediaOut
    let mut g = VfxGraph::new();
    let mut mask = Mask::new("Mask 1", MaskPath::rect(0.2, 0.2, 0.8, 0.8));
    mask.feather.value = fl(4.0);
    g.nodes = vec![
        VfxNode {
            id: VfxNodeId(1),
            kind: VfxNodeKind::Effect(effect("invert", &[])),
            label: Some("Invert".into()),
            pos: [0.0; 2],
            enabled: true,
            settings: VfxNodeSettings::default(),
        },
        VfxNode {
            id: VfxNodeId(2),
            kind: VfxNodeKind::Effect(effect("tint", &[("amount", fl(75.0))])),
            label: Some("Tint".into()),
            pos: [0.0; 2],
            enabled: true,
            settings: VfxNodeSettings::default(),
        },
        VfxNode {
            id: VfxNodeId(3),
            kind: VfxNodeKind::Merge {
                blend_mode: LayerBlendMode::Screen,
                operator: MergeOperator::Over,
                center: Param::new(ParamValue::Vec2(Vec2::new(0.55, 0.45))),
                size: Param::new(ParamValue::Float(0.6)),
                angle: Param::new(ParamValue::Float(12.0)),
            },
            label: Some("Merge".into()),
            pos: [0.0; 2],
            enabled: true,
            settings: VfxNodeSettings::default(),
        },
        VfxNode {
            id: VfxNodeId(4),
            kind: VfxNodeKind::Mask(mask),
            label: Some("Mask".into()),
            pos: [0.0; 2],
            enabled: true,
            settings: VfxNodeSettings::default(),
        },
    ];
    g.edges = vec![
        VfxEdge { from: VfxEndpoint::MediaIn, to: VfxEndpoint::Node(VfxNodeId(1)), to_slot: VfxInputSlot::Main, kind: VfxPortKind::Image },
        VfxEdge { from: VfxEndpoint::MediaIn, to: VfxEndpoint::Node(VfxNodeId(2)), to_slot: VfxInputSlot::Main, kind: VfxPortKind::Image },
        VfxEdge { from: VfxEndpoint::Node(VfxNodeId(1)), to: VfxEndpoint::Node(VfxNodeId(3)), to_slot: VfxInputSlot::Main, kind: VfxPortKind::Image },
        VfxEdge { from: VfxEndpoint::Node(VfxNodeId(2)), to: VfxEndpoint::Node(VfxNodeId(3)), to_slot: VfxInputSlot::Foreground, kind: VfxPortKind::Image },
        VfxEdge { from: VfxEndpoint::Node(VfxNodeId(4)), to: VfxEndpoint::Node(VfxNodeId(3)), to_slot: VfxInputSlot::EffectMask, kind: VfxPortKind::Mask },
        VfxEdge { from: VfxEndpoint::Node(VfxNodeId(3)), to: VfxEndpoint::MediaOut, to_slot: VfxInputSlot::Main, kind: VfxPortKind::Image },
    ];

    assert!(filmcraft_render::vfx_dag::vfx_graph_gpu_ok(&g));
    let dag = filmcraft_render::vfx_dag::compile_vfx_graph(&g, &ctx, w as usize, h as usize).expect("compile_vfx_graph");
    let op = FxOp::VfxDag(std::sync::Arc::new(dag));
    assert!(op.gpu_ok());

    let mut cpu = filmcraft_render::Image { w: w as usize, h: h as usize, px };
    filmcraft_render::vfx_graph::apply_vfx_graph_cpu(&g, &mut cpu, &ctx, VfxEndpoint::MediaOut);

    let fx = LayerFx { size: (w, h), decimation: 1, turns: 0, ops: vec![op] };
    let (_, _, gpu) = c.effect_image(&frame, &fx).expect("gpu returned None");
    let (worst, flips) = compare(&cpu.px, &gpu);
    assert!(worst <= EXACT && flips <= FLIPS, "VfxDag CPU/GPU mismatch worst={worst:.2e}, flips={flips:.4}");
}

#[test]
fn gpu_ec_fastbox_matches_cpu() {
    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut c = GpuCompositor::new(&dev, &q);
    let (w, h) = (32u32, 24u32);
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let v = (y as f32 + 0.5) / h as f32;
            px.extend_from_slice(&[u, v, 0.3, 1.0]);
        }
    }
    let frame = VideoFrame::rgba_f32(w, h, px.clone());
    let ctx = cx(Tick::ZERO, 1.0);
    let mut e = effect("ec.blur.fastbox", &[("radius", fl(3.0)), ("iterations", fl(2.0))]);
    e.param_mut("repeatEdge").unwrap().value = ParamValue::Bool(true);
    let op = FxOp::eval(&e, &ctx, w as usize, h as usize).expect("ec.blur.fastbox eval");
    assert!(op.gpu_ok());
    let mut cpu = filmcraft_render::Image { w: w as usize, h: h as usize, px };
    op.apply(&mut cpu);
    let fx = LayerFx { size: (w, h), decimation: 1, turns: 0, ops: vec![op] };
    let (_, _, gpu) = c.effect_image(&frame, &fx).expect("gpu returned None");
    let (worst, flips) = compare(&cpu.px, &gpu);
    assert!(worst <= EXACT && flips <= FLIPS, "ec.blur.fastbox CPU/GPU mismatch worst={worst:.2e}, flips={flips:.4}");
}

#[test]
fn gpu_ec_glow_matches_cpu() {
    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut c = GpuCompositor::new(&dev, &q);
    let (w, h) = (32u32, 24u32);
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let bright = if (10..22).contains(&x) && (6..18).contains(&y) { 0.95 } else { 0.2 };
            px.extend_from_slice(&[bright, bright * 0.6, 0.2, 1.0]);
        }
    }
    let frame = VideoFrame::rgba_f32(w, h, px.clone());
    let ctx = cx(Tick::ZERO, 1.0);
    for (colors, op_mode) in [(0u32, 0u32), (1, 1), (1, 2)] {
        let mut e = effect("ec.stylize.glow", &[("threshold", fl(50.0)), ("radius", fl(8.0)), ("intensity", fl(1.5))]);
        e.param_mut("colors").unwrap().value = ParamValue::Choice(colors);
        e.param_mut("operation").unwrap().value = ParamValue::Choice(op_mode);
        let op = FxOp::eval(&e, &ctx, w as usize, h as usize).expect("ec.stylize.glow eval");
        assert!(op.gpu_ok());
        let mut cpu = filmcraft_render::Image { w: w as usize, h: h as usize, px: px.clone() };
        op.apply(&mut cpu);
        let fx = LayerFx { size: (w, h), decimation: 1, turns: 0, ops: vec![op] };
        let (_, _, gpu) = c.effect_image(&frame, &fx).expect("gpu returned None");
        let (worst, flips) = compare(&cpu.px, &gpu);
        assert!(worst <= 1e-3 && flips <= FLIPS, "ec.stylize.glow ({colors}, {op_mode}) CPU/GPU mismatch worst={worst:.2e}, flips={flips:.4}");
    }
}

#[test]
fn gpu_ec_turbulentdisplace_matches_cpu() {
    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut c = GpuCompositor::new(&dev, &q);
    let (w, h) = (32u32, 24u32);
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let v = (y as f32 + 0.5) / h as f32;
            px.extend_from_slice(&[u, v, 0.3, 1.0]);
        }
    }
    let frame = VideoFrame::rgba_f32(w, h, px.clone());
    let ctx = cx(Tick::ZERO, 1.0);
    for (kind, pin, cycle_on) in [(0u32, 1u32, false), (1, 0, true), (2, 8, false), (3, 4, true)] {
        let mut e = effect("ec.distort.turbulentdisplace", &[("amount", fl(35.0)), ("size", fl(16.0)), ("complexity", fl(2.5)), ("evolution", fl(45.0))]);
        e.param_mut("displacement").unwrap().value = ParamValue::Choice(kind);
        e.param_mut("pinning").unwrap().value = ParamValue::Choice(pin);
        e.param_mut("evolutionOptions/cycleEvolution").unwrap().value = ParamValue::Bool(cycle_on);
        let op = FxOp::eval(&e, &ctx, w as usize, h as usize).expect("ec.distort.turbulentdisplace eval");
        assert!(op.gpu_ok());
        let mut cpu = filmcraft_render::Image { w: w as usize, h: h as usize, px: px.clone() };
        op.apply(&mut cpu);
        let fx = LayerFx { size: (w, h), decimation: 1, turns: 0, ops: vec![op] };
        let (_, _, gpu) = c.effect_image(&frame, &fx).expect("gpu returned None");
        let (worst, flips) = compare(&cpu.px, &gpu);
        assert!(
            worst <= 5e-4 && flips <= FLIPS,
            "ec.distort.turbulentdisplace ({kind}, {pin}, {cycle_on}) CPU/GPU mismatch worst={worst:.2e}, flips={flips:.4}"
        );
    }
}

#[test]
fn gpu_stage0_fallback_closures_match_cpu() {
    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut c = GpuCompositor::new(&dev, &q);
    let (w, h) = (32u32, 24u32);
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let v = (y as f32 + 0.5) / h as f32;
            let a = (0.3 + 0.7 * u).min(1.0);
            px.extend_from_slice(&[u * a, v * a, 0.4 * a, a]);
        }
    }
    let frame = VideoFrame::rgba_f32(w, h, px.clone());
    let ctx = cx(Tick::ZERO, 1.0);

    let cases: Vec<(&str, EffectInstance, f32)> = vec![
        (
            "ec.color.levels (per-channel + unclipped)",
            effect("ec.color.levels", &[("redInBlack", fl(0.2)), ("alphaOutWhite", fl(0.8)), ("clipToOutputBlack", ParamValue::Choice(0))]),
            2e-4,
        ),
        (
            "ec.stylize.glow (Multiply)",
            effect("ec.stylize.glow", &[("threshold", fl(20.0)), ("radius", fl(6.0)), ("glowOperation", ParamValue::Choice(2))]),
            5e-4,
        ),
        (
            "ec.stylize.glow (Color)",
            effect("ec.stylize.glow", &[("threshold", fl(20.0)), ("radius", fl(6.0)), ("glowOperation", ParamValue::Choice(15))]),
            1e-2,
        ),
        ("ec.blur.fastbox (fractional 2.5)", effect("ec.blur.fastbox", &[("radius", fl(2.5)), ("iterations", fl(2.0))]), 5e-4),
        (
            "transform (shutter motion blur)",
            effect("transform", &[("position", ParamValue::Vec2(Vec2::new(20.0, 14.0))), ("shutter_override", ParamValue::Bool(true))]),
            5e-4,
        ),
    ];

    for (label, e, tol) in cases {
        let op = FxOp::eval(&e, &ctx, w as usize, h as usize).unwrap_or_else(|| panic!("{label}: eval returned None"));
        assert!(op.gpu_ok(), "{label}: not gpu_ok");
        let mut cpu = filmcraft_render::Image { w: w as usize, h: h as usize, px: px.clone() };
        op.apply(&mut cpu);
        let fx = LayerFx { size: (w, h), decimation: 1, turns: 0, ops: vec![op] };
        let (_, _, gpu) = c.effect_image(&frame, &fx).unwrap_or_else(|| panic!("{label}: gpu returned None"));
        let (worst, flips) = compare(&cpu.px, &gpu);
        assert!(worst <= tol && flips <= FLIPS, "{label}: worst={worst:.2e}, flips={flips:.4}");
    }
}

#[test]
fn gpu_lumetri_hdr_secondary_and_large_hsl_match_cpu() {
    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut c = GpuCompositor::new(&dev, &q);
    let (w, h) = (32u32, 24u32);
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let v = (y as f32 + 0.5) / h as f32;
            px.extend_from_slice(&[u * 2.5, v * 1.8, 0.4 + 0.8 * u, 1.0]);
        }
    }
    let frame = VideoFrame::rgba_f32(w, h, px.clone());

    // 1. HDR (PQ) + secondary wheels + curves + look + look > 8 fallback identity
    let mut e_hdr = effect(
        "lumetri",
        &[
            ("hdr_white", fl(1000.0)),
            ("exposure", fl(0.5)),
            ("creative_on", ParamValue::Bool(true)),
            ("look", ParamValue::Choice(2)),
            ("look_intensity", fl(75.0)),
            ("wheels_on", ParamValue::Bool(true)),
            ("wheel_shadows", ParamValue::Vec2(Vec2::new(0.2, -0.1))),
            ("wheel_highlights_l", fl(15.0)),
            ("curves_on", ParamValue::Bool(true)),
            ("curve_luma", ParamValue::Curve(vec![[0.0, 0.0], [0.5, 0.6], [1.0, 1.0]])),
        ],
    );
    let op_hdr = FxOp::eval(&e_hdr, &cx(Tick::ZERO, 1.0), w as usize, h as usize).expect("hdr secondary eval");
    assert!(op_hdr.gpu_ok(), "HDR + secondary stages must be gpu_ok");
    let mut cpu_hdr = filmcraft_render::Image { w: w as usize, h: h as usize, px: px.clone() };
    op_hdr.apply(&mut cpu_hdr);
    let (_, _, gpu_hdr) = c.effect_image(&frame, &LayerFx { size: (w, h), decimation: 1, turns: 0, ops: vec![op_hdr] }).expect("hdr gpu");
    let (worst_hdr, flips_hdr) = compare(&cpu_hdr.px, &gpu_hdr);
    assert!(worst_hdr <= 1e-3 && flips_hdr <= FLIPS, "lumetri HDR secondary: worst={worst_hdr:.2e}, flips={flips_hdr:.4}");

    // 2. look > 8 stays on GPU as identity
    e_hdr.param_mut("look").unwrap().value = ParamValue::Choice(12);
    let op_look = FxOp::eval(&e_hdr, &cx(Tick::ZERO, 1.0), w as usize, h as usize).expect("look > 8 eval");
    assert!(op_look.gpu_ok(), "look > 8 must stay gpu_ok");

    // 3. Large HSL denoise/morph radius (px_scale = 2.0 -> denoise_r = 6, in_out_r = 6)
    let e_hsl = effect(
        "lumetri",
        &[
            ("hsl_on", ParamValue::Bool(true)),
            ("hsl_hue", fl(60.0)),
            ("hsl_hue_range", fl(90.0)),
            ("hsl_denoise", fl(100.0)),
            ("hsl_in_out", fl(100.0)),
            ("hsl_sat", fl(150.0)),
        ],
    );
    let op_hsl = FxOp::eval(&e_hsl, &cx(Tick::ZERO, 2.0), w as usize, h as usize).expect("large hsl eval");
    assert!(op_hsl.gpu_ok(), "large HSL denoise/morph must be gpu_ok");
    let mut cpu_hsl = filmcraft_render::Image { w: w as usize, h: h as usize, px };
    op_hsl.apply(&mut cpu_hsl);
    let (_, _, gpu_hsl) = c.effect_image(&frame, &LayerFx { size: (w, h), decimation: 1, turns: 0, ops: vec![op_hsl] }).expect("hsl gpu");
    let (worst_hsl, flips_hsl) = compare(&cpu_hsl.px, &gpu_hsl);
    assert!(worst_hsl <= 5e-4 && flips_hsl <= FLIPS, "large HSL: worst={worst_hsl:.2e}, flips={flips_hsl:.4}");
}

#[test]
fn gpu_batch_1b1_native_effects_match_cpu() {
    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut c = GpuCompositor::new(&dev, &q);
    let (w, h) = (32u32, 24u32);
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let v = (y as f32 + 0.5) / h as f32;
            let a = (0.35 + 0.65 * u).min(1.0);
            px.extend_from_slice(&[u * a, v * a, 0.5 * a, a]);
        }
    }
    let frame = VideoFrame::rgba_f32(w, h, px.clone());
    let ctx = cx(Tick::ZERO, 1.0);

    let cases: Vec<(&str, EffectInstance, f32)> = vec![
        ("rotate_3d", effect("rotate_3d", &[("rot_x", fl(25.0)), ("rot_y", fl(-15.0)), ("perspective", fl(50.0))]), 5e-4),
        ("rotate_3d (hide_back)", effect("rotate_3d", &[("rot_y", fl(180.0)), ("hide_back", ParamValue::Bool(true))]), EXACT),
        ("spacer (radius + fill)", effect("spacer", &[("left", fl(4.0)), ("radius", fl(4.0)), ("fill", ParamValue::Bool(true))]), 5e-4),
        ("strobe (active)", effect("strobe", &[("period", fl(1.0)), ("duration", fl(0.5)), ("blend", fl(40.0))]), 2e-4),
        ("logo_cutout", effect("logo_cutout", &[("background", ParamValue::Choice(0)), ("unmultiply", ParamValue::Bool(true))]), 1e-3),
        ("ramp (radial)", effect("ramp", &[("shape", ParamValue::Choice(1)), ("blend", fl(25.0))]), 2e-4),
        ("four_color_gradient", effect("four_color_gradient", &[("blend", fl(120.0)), ("opacity", fl(80.0))]), 2e-4),
        ("gradient (diamond + scatter)", effect("gradient", &[("shape", ParamValue::Choice(3)), ("scatter", fl(35.0)), ("blend", fl(30.0))]), 2e-4),
        (
            "turbulent_displace (bulge + pin)",
            effect("turbulent_displace", &[("displacement", ParamValue::Choice(1)), ("amount", fl(25.0)), ("pinning", ParamValue::Choice(1))]),
            5e-4,
        ),
    ];

    for (label, e, tol) in cases {
        let op = FxOp::eval(&e, &ctx, w as usize, h as usize).unwrap_or_else(|| panic!("{label}: eval returned None"));
        assert!(op.gpu_ok(), "{label}: not gpu_ok");
        let mut cpu = filmcraft_render::Image { w: w as usize, h: h as usize, px: px.clone() };
        op.apply(&mut cpu);
        let fx = LayerFx { size: (w, h), decimation: 1, turns: 0, ops: vec![op] };
        let (_, _, gpu) = c.effect_image(&frame, &fx).unwrap_or_else(|| panic!("{label}: gpu returned None"));
        let (worst, flips) = compare(&cpu.px, &gpu);
        assert!(worst <= tol && flips <= FLIPS, "{label}: worst={worst:.2e}, flips={flips:.4}");
    }
}

#[test]
fn gpu_minifying_resamples_match_cpu() {
    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut c = GpuCompositor::new(&dev, &q);
    let (w, h) = (64u32, 48u32);
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let v = (y as f32 + 0.5) / h as f32;
            let checker = if ((x / 3) + (y / 3)) % 2 == 0 { 0.85 } else { 0.15 };
            px.extend_from_slice(&[u * checker, v * checker, 0.4, 1.0]);
        }
    }
    let frame = VideoFrame::rgba_f32(w, h, px.clone());
    let ctx = cx(Tick::ZERO, 1.0);

    let cases: Vec<(&str, EffectInstance, f32)> = vec![
        ("spacer (minified 1 mip)", effect("spacer", &[("left", fl(20.0)), ("radius", fl(3.0)), ("fill", ParamValue::Bool(true))]), 5e-4),
        ("spacer (minified 2 mips)", effect("spacer", &[("left", fl(26.0)), ("fill", ParamValue::Bool(false))]), 5e-4),
        ("transform (minified 0.22x)", effect("transform", &[("scale_height", fl(22.0)), ("rotation", fl(12.0))]), 5e-4),
        (
            "transform motion blur (minified)",
            effect(
                "transform",
                &[("scale_height", fl(35.0)), ("rotation", fl(18.0)), ("shutter_override", ParamValue::Bool(true)), ("shutter_angle", fl(180.0))],
            ),
            5e-4,
        ),
        ("camera_shake motion blur (minified)", effect("camera_shake", &[("zoom", fl(-70.0)), ("motion_blur", fl(80.0)), ("amount", fl(4.0))]), 5e-4),
    ];

    for (label, e, tol) in cases {
        let op = FxOp::eval(&e, &ctx, w as usize, h as usize).unwrap_or_else(|| panic!("{label}: eval returned None"));
        assert!(op.gpu_ok(), "{label}: not gpu_ok");
        let mut cpu = filmcraft_render::Image { w: w as usize, h: h as usize, px: px.clone() };
        op.apply(&mut cpu);
        let fx = LayerFx { size: (w, h), decimation: 1, turns: 0, ops: vec![op] };
        let (_, _, gpu) = c.effect_image(&frame, &fx).unwrap_or_else(|| panic!("{label}: gpu returned None"));
        let (worst, flips) = compare(&cpu.px, &gpu);
        assert!(worst <= tol && flips <= FLIPS, "{label}: worst={worst:.2e}, flips={flips:.4}");
    }
}

#[test]
fn gpu_stage2_and_stage3_match_cpu() {
    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut c = GpuCompositor::new(&dev, &q);
    let (w, h) = (40u32, 30u32);
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let v = (y as f32 + 0.5) / h as f32;
            let dot = if (x as i32 - 20).abs() < 6 && (y as i32 - 15).abs() < 5 { 1.0 } else { 0.0 };
            let noise = (((x * 37 + y * 17) % 13) as f32 / 12.0) * 0.6;
            let a = if (x as i32 - 16).abs() < 7 && (y as i32 - 13).abs() < 6 { 0.9 } else { 0.25 * dot };
            px.extend_from_slice(&[(u * 0.5 + noise * 0.5) * a, (v * 0.6 + dot * 0.4) * a, 0.3 * a, a]);
        }
    }
    let frame = VideoFrame::rgba_f32(w, h, px.clone());
    let ctx = cx(Tick::ZERO, 1.0);

    let cases: Vec<(&str, EffectInstance, f32)> = vec![
        ("reduce_interlace_flicker", effect("reduce_interlace_flicker", &[("softness", fl(2.5))]), 3e-4),
        (
            "channel_blur (RGBA repeat)",
            effect("channel_blur", &[("red", fl(6.0)), ("green", fl(2.0)), ("blue", fl(10.0)), ("alpha", fl(4.0)), ("repeat_edge", ParamValue::Bool(true))]),
            5e-4,
        ),
        ("channel_blur (horiz only)", effect("channel_blur", &[("red", fl(8.0)), ("dimensions", ParamValue::Choice(1))]), 5e-4),
        (
            "focus_blur (radial + show)",
            effect("focus_blur", &[("amount", fl(12.0)), ("size", fl(8.0)), ("feather", fl(10.0)), ("show", ParamValue::Bool(true))]),
            5e-4,
        ),
        (
            "focus_blur (linear)",
            effect("focus_blur", &[("amount", fl(10.0)), ("shape", ParamValue::Choice(1)), ("angle", fl(30.0)), ("size", fl(4.0)), ("feather", fl(8.0))]),
            5e-4,
        ),
        ("median (r=1)", effect("median", &[("radius", fl(1.0))]), 2e-4),
        ("median (r=3)", effect("median", &[("radius", fl(3.0))]), 2e-4),
        ("long_shadow (fade)", effect("long_shadow", &[("angle", fl(135.0)), ("length", fl(18.0)), ("opacity", fl(70.0))]), 5e-4),
        (
            "long_shadow (only, no fade)",
            effect("long_shadow", &[("angle", fl(45.0)), ("length", fl(25.0)), ("fade", ParamValue::Bool(false)), ("only", ParamValue::Bool(true))]),
            5e-4,
        ),
    ];

    for (label, e, tol) in cases {
        let op = FxOp::eval(&e, &ctx, w as usize, h as usize).unwrap_or_else(|| panic!("{label}: eval returned None"));
        assert!(op.gpu_ok(), "{label}: not gpu_ok");
        let mut cpu = filmcraft_render::Image { w: w as usize, h: h as usize, px: px.clone() };
        op.apply(&mut cpu);
        let fx = LayerFx { size: (w, h), decimation: 1, turns: 0, ops: vec![op] };
        let (_, _, gpu) = c.effect_image(&frame, &fx).unwrap_or_else(|| panic!("{label}: gpu returned None"));
        let (worst, flips) = compare(&cpu.px, &gpu);
        assert!(worst <= tol && flips <= FLIPS, "{label}: worst={worst:.2e}, flips={flips:.4}");
    }

    // median r > 6 falls back to CPU
    assert!(FxOp::eval(&effect("median", &[("radius", fl(7.0))]), &ctx, w as usize, h as usize).is_none());
}

#[test]
fn gpu_stage4_lights_and_glows_match_cpu() {
    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut c = GpuCompositor::new(&dev, &q);
    let (w, h) = (40u32, 30u32);
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let v = (y as f32 + 0.5) / h as f32;
            let hot = if (x as i32 - 20).abs() < 4 && (y as i32 - 15).abs() < 4 { 1.0 } else { 0.0 };
            let a = if (x as i32 - 18).abs() < 9 && (y as i32 - 15).abs() < 8 { 0.9 } else { 0.3 };
            px.extend_from_slice(&[(u * 0.4 + hot * 0.6) * a, (v * 0.5 + hot * 0.5) * a, (0.3 + hot * 0.7) * a, a]);
        }
    }
    let frame = VideoFrame::rgba_f32(w, h, px.clone());
    let ctx = cx(Tick::from_seconds_f64(1.2), 1.0);

    let cases: Vec<(&str, EffectInstance, f32)> = vec![
        ("light_leaks (screen)", effect("light_leaks", &[("intensity", fl(60.0)), ("mode", ParamValue::Choice(0))]), 5e-4),
        ("light_leaks (overlay)", effect("light_leaks", &[("intensity", fl(60.0)), ("mode", ParamValue::Choice(2))]), 5e-4),
        (
            "lighting_effects",
            effect(
                "lighting_effects",
                &[
                    ("l1_type", ParamValue::Choice(3)),
                    ("l1_intensity", fl(25.0)),
                    ("l2_type", ParamValue::Choice(2)),
                    ("l2_intensity", fl(15.0)),
                    ("gloss", fl(40.0)),
                    ("bump_height", fl(20.0)),
                ],
            ),
            1e-3,
        ),
        (
            "alpha_glow (fade + end)",
            effect("alpha_glow", &[("glow", fl(8.0)), ("use_end", ParamValue::Bool(true)), ("fade_out", ParamValue::Bool(true))]),
            5e-4,
        ),
        (
            "wonder_glow (screen)",
            effect("wonder_glow", &[("radius", fl(12.0)), ("threshold", fl(35.0)), ("intensity", fl(80.0)), ("mode", ParamValue::Choice(1))]),
            5e-4,
        ),
        ("echo_glow", effect("echo_glow", &[("echoes", fl(4.0)), ("radius", fl(6.0)), ("threshold", fl(40.0)), ("intensity", fl(70.0))]), 5e-4),
        (
            "edge_glow (width + only)",
            effect("edge_glow", &[("threshold", fl(15.0)), ("width", fl(3.0)), ("radius", fl(6.0)), ("only", ParamValue::Bool(true))]),
            5e-4,
        ),
        ("glint", effect("glint", &[("rays", ParamValue::Choice(1)), ("length", fl(14.0)), ("threshold", fl(35.0)), ("colorize", fl(50.0))]), 5e-4),
        ("volumetric_rays", effect("volumetric_rays", &[("threshold", fl(35.0)), ("length", fl(50.0)), ("intensity", fl(80.0))]), 5e-4),
    ];

    for (label, e, tol) in cases {
        let op = FxOp::eval(&e, &ctx, w as usize, h as usize).unwrap_or_else(|| panic!("{label}: eval returned None"));
        assert!(op.gpu_ok(), "{label}: not gpu_ok");
        let mut cpu = filmcraft_render::Image { w: w as usize, h: h as usize, px: px.clone() };
        op.apply(&mut cpu);
        let fx = LayerFx { size: (w, h), decimation: 1, turns: 0, ops: vec![op] };
        let (_, _, gpu) = c.effect_image(&frame, &fx).unwrap_or_else(|| panic!("{label}: gpu returned None"));
        let (worst, flips) = compare(&cpu.px, &gpu);
        assert!(worst <= tol && flips <= FLIPS, "{label}: worst={worst:.2e}, flips={flips:.4}");
    }
}

#[test]
fn gpu_stage5_track_matte_matches_cpu() {
    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut c = GpuCompositor::new(&dev, &q);
    let (w, h) = (32u32, 24u32);
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    let mut matte_texels = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let v = (y as f32 + 0.5) / h as f32;
            px.extend_from_slice(&[u, v, 0.5, 1.0]);
            let ma = if x < w / 2 { (u * 1.8).clamp(0.0, 1.0) } else { 0.85 };
            matte_texels.push([u * ma, v * ma, (1.0 - u) * ma, ma]);
        }
    }
    let frame = VideoFrame::rgba_f32(w, h, px.clone());
    let aux = filmcraft_render::gpufx::AuxRgbaImage { w, h, texels: Arc::new(matte_texels) };

    let cases: Vec<(&str, FxOp, f32)> = vec![
        ("track_matte (alpha)", FxOp::TrackMatte { matte: Some(aux.clone()), m: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], use_luma: false, reverse: false }, 2e-4),
        ("track_matte (luma reverse)", FxOp::TrackMatte { matte: Some(aux.clone()), m: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], use_luma: true, reverse: true }, 2e-4),
        ("track_matte (transformed)", FxOp::TrackMatte { matte: Some(aux), m: [0.8, 0.1, -0.1, 0.8, 4.0, 2.0], use_luma: false, reverse: false }, 2e-4),
        ("track_matte (none)", FxOp::TrackMatte { matte: None, m: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], use_luma: false, reverse: false }, 2e-4),
    ];

    for (label, op, tol) in cases {
        assert!(op.gpu_ok(), "{label}: not gpu_ok");
        let mut cpu = filmcraft_render::Image { w: w as usize, h: h as usize, px: px.clone() };
        op.apply(&mut cpu);
        let fx = LayerFx { size: (w, h), decimation: 1, turns: 0, ops: vec![op] };
        let (_, _, gpu) = c.effect_image(&frame, &fx).unwrap_or_else(|| panic!("{label}: gpu returned None"));
        let (worst, flips) = compare(&cpu.px, &gpu);
        assert!(worst <= tol && flips <= FLIPS, "{label}: worst={worst:.2e}, flips={flips:.4}");
    }
}

#[test]
fn gpu_phase1d_lote1_color_match_cpu() {
    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut c = GpuCompositor::new(&dev, &q);
    let (w, h) = (32u32, 24u32);
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let v = (y as f32 + 0.5) / h as f32;
            let a = (0.4 + 0.6 * u).min(1.0);
            px.extend_from_slice(&[u * a, v * a, (1.0 - u) * 0.8 * a, a]);
        }
    }
    let frame = VideoFrame::rgba_f32(w, h, px.clone());
    let ctx = cx(Tick::ZERO, 1.0);

    let cases: Vec<(&str, EffectInstance, f32)> = vec![
        ("bc modern", effect("ec.color.brightnesscontrast", &[("brightness", fl(35.0)), ("contrast", fl(40.0))]), 5e-4),
        ("bc legacy", effect("ec.color.brightnesscontrast", &[("brightness", fl(-20.0)), ("contrast", fl(30.0)), ("useLegacy", ParamValue::Bool(true))]), 5e-4),
        ("tritone", effect("ec.color.tritone", &[("blend", fl(25.0))]), 5e-4),
        ("blackwhite + tint", effect("ec.color.blackwhite", &[("reds", fl(80.0)), ("tint", ParamValue::Bool(true))]), 5e-4),
        ("vibrance", effect("ec.color.vibrance", &[("vibrance", fl(60.0)), ("saturation", fl(20.0))]), 5e-4),
        ("exposure linear", effect("ec.color.exposure", &[("master/exposure", fl(0.75)), ("master/offset", fl(0.02)), ("master/gamma", fl(1.3))]), 5e-4),
        (
            "exposure individual bypass",
            effect(
                "ec.color.exposure",
                &[
                    ("channels", ParamValue::Choice(1)),
                    ("red/redExposure", fl(0.5)),
                    ("blue/blueGamma", fl(0.8)),
                    ("bypassLinearLight", ParamValue::Bool(true)),
                ],
            ),
            5e-4,
        ),
        ("huesat master+range", effect("ec.color.huesaturation", &[("hue", fl(20.0)), ("redsHue", fl(-35.0)), ("bluesSaturation", fl(40.0))]), 5e-4),
        ("huesat colorize", effect("ec.color.huesaturation", &[("colorize", ParamValue::Bool(true)), ("colorizeHue", fl(140.0))]), 5e-4),
        (
            "curves",
            {
                let mut e = find_effect("ec.color.curves").unwrap().instance();
                for (k, v) in [("rgb", "0,0 0.5,0.75 1,1"), ("red", "0,0.1 1,0.9")] {
                    e.params.insert(k.to_string(), filmcraft_project::Param::new(ParamValue::Text(v.into())));
                }
                e
            },
            1e-3,
        ),
    ];

    for (label, e, tol) in cases {
        let op = FxOp::eval(&e, &ctx, w as usize, h as usize).unwrap_or_else(|| panic!("{label}: eval returned None"));
        assert!(op.gpu_ok(), "{label}: not gpu_ok");
        let mut cpu = filmcraft_render::Image { w: w as usize, h: h as usize, px: px.clone() };
        assert!(filmcraft_render::effectcraft_bridge::apply(&mut cpu, &e, &ctx), "{label}: bridge returned false");
        let fx = LayerFx { size: (w, h), decimation: 1, turns: 0, ops: vec![op] };
        let (_, _, gpu) = c.effect_image(&frame, &fx).unwrap_or_else(|| panic!("{label}: gpu returned None"));
        let (worst, flips) = compare(&cpu.px, &gpu);
        assert!(worst <= tol && flips <= FLIPS, "{label}: worst={worst:.2e}, flips={flips:.4}");
    }
}

#[test]
fn gpu_phase1d_lote2_keying_match_cpu() {
    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut c = GpuCompositor::new(&dev, &q);
    let (w, h) = (32u32, 24u32);
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let v = (y as f32 + 0.5) / h as f32;
            let inside = (x as i32 - 16).abs() < 7 && (y as i32 - 12).abs() < 6;
            let a = if inside { 1.0 } else { 0.2 };
            let r = if inside { u * 0.6 + 0.2 } else { 0.05 };
            let g = if inside { 0.85 } else { 0.05 };
            let b = if inside { v * 0.5 + 0.1 } else { 0.05 };
            px.extend_from_slice(&[r * a, g * a, b * a, a]);
        }
    }
    let frame = VideoFrame::rgba_f32(w, h, px.clone());
    let ctx = cx(Tick::ZERO, 1.0);

    let cases: Vec<(&str, EffectInstance, f32)> = vec![
        ("unmult black", effect("ec.key.unmult", &[("blackLevel", fl(10.0)), ("softness", fl(80.0))]), 5e-4),
        ("unmult white", effect("ec.key.unmult", &[("backgroundColor", ParamValue::Choice(1)), ("whiteLevel", fl(90.0))]), 5e-4),
        ("spill faster", effect("ec.key.spill", &[("colorToSuppress", col(0.0, 1.0, 0.0)), ("suppression", fl(80.0))]), 5e-4),
        (
            "spill better",
            effect("ec.key.spill", &[("colorToSuppress", col(0.1, 0.9, 0.2)), ("colorAccuracy", ParamValue::Choice(1)), ("suppression", fl(90.0))]),
            5e-4,
        ),
        ("adv spill standard", effect("ec.key.advancedspill", &[("suppression", fl(100.0))]), 5e-4),
        (
            "adv spill ultra",
            effect(
                "ec.key.advancedspill",
                &[("method", ParamValue::Choice(1)), ("ultraSettings/desaturate", fl(35.0)), ("ultraSettings/spillColorCorrection", fl(25.0))],
            ),
            5e-4,
        ),
        ("simplechoker erode", effect("ec.matte.simplechoker", &[("chokeMatte", fl(2.5))]), 5e-4),
        ("simplechoker dilate + matte", effect("ec.matte.simplechoker", &[("chokeMatte", fl(-1.5)), ("view", ParamValue::Choice(1))]), 5e-4),
    ];

    for (label, e, tol) in cases {
        let op = FxOp::eval(&e, &ctx, w as usize, h as usize).unwrap_or_else(|| panic!("{label}: eval returned None"));
        assert!(op.gpu_ok(), "{label}: not gpu_ok");
        let mut cpu = filmcraft_render::Image { w: w as usize, h: h as usize, px: px.clone() };
        assert!(filmcraft_render::effectcraft_bridge::apply(&mut cpu, &e, &ctx), "{label}: bridge returned false");
        let fx = LayerFx { size: (w, h), decimation: 1, turns: 0, ops: vec![op] };
        let (_, _, gpu) = c.effect_image(&frame, &fx).unwrap_or_else(|| panic!("{label}: gpu returned None"));
        let (worst, flips) = compare(&cpu.px, &gpu);
        assert!(worst <= tol && flips <= FLIPS, "{label}: worst={worst:.2e}, flips={flips:.4}");
    }
}

#[test]
fn gpu_phase1d_lote3_blur_stylize_match_cpu() {
    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut c = GpuCompositor::new(&dev, &q);
    let (w, h) = (32u32, 24u32);
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let v = (y as f32 + 0.5) / h as f32;
            let inside = (x as i32 - 16).abs() < 7 && (y as i32 - 12).abs() < 5;
            let a = if inside { 1.0 } else { 0.35 };
            px.extend_from_slice(&[u * a, v * a, (1.0 - u) * 0.6 * a, a]);
        }
    }
    let frame = VideoFrame::rgba_f32(w, h, px.clone());
    let ctx = cx(Tick::ZERO, 1.0);

    let cases: Vec<(&str, EffectInstance, f32)> = vec![
        ("fill", effect("ec.generate.fill", &[("color", col(0.2, 0.7, 0.9)), ("opacity", fl(75.0))]), 5e-4),
        ("fill invert", effect("ec.generate.fill", &[("invert", ParamValue::Bool(true)), ("opacity", fl(50.0))]), 5e-4),
        ("ccvignette", effect("ec.stylize.ccvignette", &[("amount", fl(65.0)), ("pinHighlights", fl(25.0))]), 5e-4),
        (
            "motiontile mirror",
            effect("ec.stylize.motiontile", &[("tileWidth", fl(50.0)), ("tileHeight", fl(50.0)), ("mirrorEdges", ParamValue::Bool(true))]),
            2e-3,
        ),
        (
            "dropshadow",
            effect("ec.perspective.dropshadow", &[("distance", fl(4.0)), ("softness", fl(0.0)), ("opacity", fl(60.0)), ("shadowOnly", ParamValue::Bool(true))]),
            1e-3,
        ),
        ("ccradialfast standard", effect("ec.blur.ccradialfast", &[("amount", fl(50.0))]), 5e-3),
        ("ccradialfast brightest", effect("ec.blur.ccradialfast", &[("amount", fl(40.0)), ("zoom", ParamValue::Choice(1))]), 5e-3),
        ("radial blur spin", effect("ec.blur.radial", &[("amount", fl(25.0)), ("type", ParamValue::Choice(0))]), 8e-3),
        ("radial blur zoom", effect("ec.blur.radial", &[("amount", fl(30.0)), ("type", ParamValue::Choice(1))]), 8e-3),
    ];

    for (label, e, tol) in cases {
        let op = FxOp::eval(&e, &ctx, w as usize, h as usize).unwrap_or_else(|| panic!("{label}: eval returned None"));
        assert!(op.gpu_ok(), "{label}: not gpu_ok");
        let mut cpu = filmcraft_render::Image { w: w as usize, h: h as usize, px: px.clone() };
        assert!(filmcraft_render::effectcraft_bridge::apply(&mut cpu, &e, &ctx), "{label}: bridge returned false");
        let fx = LayerFx { size: (w, h), decimation: 1, turns: 0, ops: vec![op] };
        let (_, _, gpu) = c.effect_image(&frame, &fx).unwrap_or_else(|| panic!("{label}: gpu returned None"));
        let (worst, flips) = compare(&cpu.px, &gpu);
        assert!(worst <= tol && flips <= FLIPS, "{label}: worst={worst:.2e}, flips={flips:.4}");
    }
}

#[test]
fn gpu_phase1d_lote4_keylight_match_cpu() {
    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut c = GpuCompositor::new(&dev, &q);
    let (w, h) = (32u32, 24u32);
    // Green screen with red foreground square and semi-transparent edge strip.
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let srgb = if (8..18).contains(&x) && (6..18).contains(&y) {
                [0.8, 0.2, 0.1, 1.0]
            } else if (18..22).contains(&x) && (6..18).contains(&y) {
                [0.4, 0.6, 0.05, 1.0]
            } else {
                [0.1, 0.9, 0.1, 1.0]
            };
            let lin = [
                filmcraft_color::to_linear(srgb[0], filmcraft_color::Transfer::Srgb),
                filmcraft_color::to_linear(srgb[1], filmcraft_color::Transfer::Srgb),
                filmcraft_color::to_linear(srgb[2], filmcraft_color::Transfer::Srgb),
            ];
            px.extend_from_slice(&[lin[0], lin[1], lin[2], srgb[3]]);
        }
    }
    let frame = VideoFrame::rgba_f32(w, h, px.clone());
    let ctx = cx(Tick::ZERO, 1.0);
    let green = col(0.1, 0.9, 0.1);
    let cases: Vec<(&str, EffectInstance, f32)> = vec![
        ("keylight default", effect("ec.keying.keylight", &[("screenColour", green.clone())]), 1e-3),
        (
            "keylight clip+soft",
            effect(
                "ec.keying.keylight",
                &[
                    ("screenColour", green.clone()),
                    ("screenMatte/clipBlack", fl(10.0)),
                    ("screenMatte/clipWhite", fl(85.0)),
                    ("screenMatte/screenSoftness", fl(4.0)),
                ],
            ),
            1e-3,
        ),
        ("keylight shrink", effect("ec.keying.keylight", &[("screenColour", green.clone()), ("screenMatte/screenShrinkGrow", fl(-1.5))]), 1e-3),
        ("keylight matte view", effect("ec.keying.keylight", &[("screenColour", green.clone()), ("view", ParamValue::Choice(4))]), 1e-3),
        ("keylight status view", effect("ec.keying.keylight", &[("screenColour", green.clone()), ("view", ParamValue::Choice(8))]), 1e-3),
        (
            "keylight fg cc",
            effect(
                "ec.keying.keylight",
                &[
                    ("screenColour", green),
                    ("foregroundColourCorrection/enableColourCorrection", ParamValue::Bool(true)),
                    ("foregroundColourCorrection/saturation", fl(130.0)),
                    ("foregroundColourCorrection/colourSuppression", ParamValue::Choice(1)),
                    ("foregroundColourCorrection/suppressionAmount", fl(50.0)),
                ],
            ),
            1e-3,
        ),
    ];

    for (label, e, tol) in cases {
        let op = FxOp::eval(&e, &ctx, w as usize, h as usize).unwrap_or_else(|| panic!("{label}: eval returned None"));
        assert!(op.gpu_ok(), "{label}: not gpu_ok");
        let mut cpu = filmcraft_render::Image { w: w as usize, h: h as usize, px: px.clone() };
        assert!(filmcraft_render::effectcraft_bridge::apply(&mut cpu, &e, &ctx), "{label}: bridge returned false");
        let fx = LayerFx { size: (w, h), decimation: 1, turns: 0, ops: vec![op] };
        let (_, _, gpu) = c.effect_image(&frame, &fx).unwrap_or_else(|| panic!("{label}: gpu returned None"));
        let (worst, flips) = compare(&cpu.px, &gpu);
        assert!(worst <= tol && flips <= FLIPS, "{label}: worst={worst:.2e}, flips={flips:.4}");
    }
}

#[test]
fn gpu_phase1d_lote5_noise_match_cpu() {
    let Some((dev, q)) = device() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut c = GpuCompositor::new(&dev, &q);
    let (w, h) = (32u32, 24u32);
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let v = (y as f32 + 0.5) / h as f32;
            px.extend_from_slice(&[u * 0.6 + 0.1, v * 0.5 + 0.1, 0.3, 1.0]);
        }
    }
    let frame = VideoFrame::rgba_f32(w, h, px.clone());
    let ctx = cx(Tick::ZERO, 1.0);
    let cases: Vec<(&str, EffectInstance, f32)> = vec![
        ("fractal default", effect("ec.noise.fractal", &[]), 1e-3),
        (
            "fractal turb spline",
            effect(
                "ec.noise.fractal",
                &[
                    ("fractalType", ParamValue::Choice(1)),
                    ("noiseType", ParamValue::Choice(3)),
                    ("blendingMode", ParamValue::Choice(0)),
                    ("complexity", fl(4.0)),
                ],
            ),
            1e-3,
        ),
        (
            "fractal dynamic screen",
            effect(
                "ec.noise.fractal",
                &[("fractalType", ParamValue::Choice(5)), ("blendingMode", ParamValue::Choice(4)), ("opacity", fl(70.0)), ("transform/scale", fl(60.0))],
            ),
            1e-3,
        ),
        ("addgrain final", effect("ec.noise.addgrain", &[("viewingMode", ParamValue::Choice(2))]), 1e-3),
        (
            "addgrain mono overlay",
            effect(
                "ec.noise.addgrain",
                &[
                    ("viewingMode", ParamValue::Choice(2)),
                    ("color/monochromatic", ParamValue::Bool(true)),
                    ("application/blendingMode", ParamValue::Choice(4)),
                    ("tweaking/intensity", fl(1.5)),
                ],
            ),
            1e-3,
        ),
        ("addgrain matte", effect("ec.noise.addgrain", &[("viewingMode", ParamValue::Choice(1))]), 1e-3),
    ];

    for (label, e, tol) in cases {
        let op = FxOp::eval(&e, &ctx, w as usize, h as usize).unwrap_or_else(|| panic!("{label}: eval returned None"));
        assert!(op.gpu_ok(), "{label}: not gpu_ok");
        let mut cpu = filmcraft_render::Image { w: w as usize, h: h as usize, px: px.clone() };
        assert!(filmcraft_render::effectcraft_bridge::apply(&mut cpu, &e, &ctx), "{label}: bridge returned false");
        let fx = LayerFx { size: (w, h), decimation: 1, turns: 0, ops: vec![op] };
        let (_, _, gpu) = c.effect_image(&frame, &fx).unwrap_or_else(|| panic!("{label}: gpu returned None"));
        let (worst, flips) = compare(&cpu.px, &gpu);
        assert!(worst <= tol && flips <= FLIPS, "{label}: worst={worst:.2e}, flips={flips:.4}");
    }
}
