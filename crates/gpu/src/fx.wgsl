// FilmCraft GPU effect stage: the standard effects of `filmcraft_render::gpufx::FxOp`, one
// compute pass each, reading the working image (`src`, linear premultiplied RGBA f32) and writing
// the next one (`dst`). The math mirrors `FxOp::apply` (the CPU reference) operation by
// operation; parameters arrive evaluated (keyframes, defaults and clamps applied on the CPU).

struct U {
    i0: vec4<u32>,  // op, width, height, unused
    i1: vec4<u32>,  // integer parameters (box radius, repeat, steps, channel, rect…)
    p0: vec4<f32>,
    p1: vec4<f32>,
    p2: vec4<f32>,
    p3: vec4<f32>,
    p4: vec4<f32>,
    p5: vec4<f32>,
    p6: vec4<f32>,
    p7: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba32float, write>;
// Unsharp Mask: the image before blurring.
@group(0) @binding(3) var aux: texture_2d<f32>;
@group(0) @binding(4) var mask_tex: texture_2d<f32>;

const OP_BRIGHTNESS_CONTRAST: u32 = 1u;
const OP_PROC_AMP: u32 = 2u;
const OP_TINT: u32 = 3u;
const OP_BLACK_WHITE: u32 = 4u;
const OP_COLOR_BALANCE: u32 = 5u;
const OP_LEAVE_COLOR: u32 = 6u;
const OP_CHANGE_TO_COLOR: u32 = 7u;
const OP_COLOR_PASS: u32 = 8u;
const OP_GAMMA: u32 = 9u;
const OP_LEVELS: u32 = 10u;
const OP_EXTRACT: u32 = 11u;
const OP_INVERT: u32 = 12u;
const OP_INVERT_ALPHA: u32 = 13u;
const OP_POSTERIZE: u32 = 14u;
const OP_ASC_CDL: u32 = 15u;
const OP_CHANNEL_MIX: u32 = 16u;
const OP_COLOR_REPLACE: u32 = 17u;
const OP_ALPHA_ADJUST: u32 = 18u;
const OP_VIGNETTE: u32 = 19u;
const OP_BOX: u32 = 20u;
const OP_DIRECTIONAL: u32 = 22u;
const OP_UNSHARP: u32 = 23u;
const OP_CROP: u32 = 24u;
const OP_RESAMPLE: u32 = 25u;
const OP_HFLIP: u32 = 26u;
const OP_VFLIP: u32 = 27u;
const OP_MIRROR: u32 = 28u;
const OP_OFFSET: u32 = 29u;
const OP_VIDEO_LIMITER: u32 = 30u;
const OP_LUMETRI: u32 = 31u;
const OP_BOKEH_DOWN: u32 = 32u;
const OP_BOKEH_BOOST: u32 = 33u;
const OP_BOKEH: u32 = 34u;
const OP_BOKEH_UP: u32 = 35u;
const OP_THREE_WAY: u32 = 36u;
const OP_COLOR_WHEELS: u32 = 37u;
const OP_LUMETRI_LOOK: u32 = 38u;
const OP_LUT_3D: u32 = 39u;
const OP_LUMETRI_CURVES: u32 = 40u;
const OP_HSL_KEY: u32 = 41u;
const OP_HSL_MEDIAN: u32 = 42u;
const OP_HSL_APPLY: u32 = 43u;
const OP_MASK_MIX: u32 = 44u;
const OP_MIDTONE_DETAIL: u32 = 45u;
const OP_COLOR_SLICE: u32 = 46u;
const OP_COLOR_WARPER: u32 = 47u;
const OP_HSL_MORPH: u32 = 48u;
const OP_NODE_KEY_FINISH: u32 = 49u;
const OP_RESTORE_ORIG: u32 = 50u;
const OP_NODE_KEY_MIX: u32 = 51u;
const OP_DAG_KEY_COMBINE: u32 = 52u;
const OP_DAG_PARALLEL: u32 = 53u;
const OP_DAG_LAYER: u32 = 54u;
const OP_DAG_SPLIT: u32 = 55u;
const OP_DAG_COMBINE: u32 = 56u;
const OP_LOG_WHEELS: u32 = 57u;
const OP_HDR_WHEELS: u32 = 58u;
const OP_RGB_MIXER: u32 = 59u;
const OP_CST: u32 = 60u;
const OP_NODE_SIZING: u32 = 61u;
const OP_LUMA_KEY: u32 = 62u;
const OP_COLOR_KEY: u32 = 63u;
const OP_CORNER_PIN: u32 = 64u;
const OP_MOSAIC: u32 = 65u;
const OP_TWIRL: u32 = 66u;
const OP_WAVE_WARP: u32 = 67u;
const OP_LENS_DISTORTION: u32 = 68u;
const OP_SPHERIZE: u32 = 69u;
const OP_SHADOW_PREP: u32 = 70u;
const OP_SHADOW_OVER: u32 = 71u;
const OP_BASIC_3D: u32 = 72u;
const OP_NOISE: u32 = 73u;
const OP_ULTRA_KEY_MATTE: u32 = 74u;
const OP_ULTRA_KEY_CHOKE: u32 = 75u;
const OP_ULTRA_KEY_APPLY: u32 = 76u;
const OP_OPACITY_MASK: u32 = 77u;
const OP_ADJUST_MIX: u32 = 78u;
const OP_DOWNSAMPLE_2X: u32 = 79u;
const OP_DAG_MASK_WHITE: u32 = 80u;
const OP_DAG_ZERO: u32 = 81u;
const OP_DAG_SETTINGS: u32 = 82u;
const OP_DAG_MERGE: u32 = 83u;
const OP_EC_GLOW_EXTRACT: u32 = 84u;
const OP_EC_GLOW_COMBINE: u32 = 85u;
const OP_EC_TURBULENT_DISPLACE: u32 = 86u;
const OP_MOTION_RESAMPLE: u32 = 87u;
const OP_RGB_SPLIT: u32 = 88u;
const OP_LENS_FLARE: u32 = 89u;
const OP_MAGNIFY: u32 = 90u;
const OP_ROUNDED_CROP: u32 = 91u;
const OP_CLONE: u32 = 92u;
const OP_LEVELS_FULL: u32 = 93u;
const OP_FASTBOX_MIX: u32 = 94u;
const OP_SPACER_FINISH: u32 = 95u;
const OP_STROBE: u32 = 96u;
const OP_LOGO_CUTOUT: u32 = 97u;
const OP_RAMP: u32 = 98u;
const OP_FOUR_COLOR_GRADIENT: u32 = 99u;
const OP_GRADIENT: u32 = 100u;
const OP_TURBULENT_DISPLACE: u32 = 101u;
const OP_ACCUM_WEIGHTED: u32 = 102u;
const OP_CHANNEL_COPY: u32 = 103u;
const OP_FOCUS_MIX: u32 = 104u;
const OP_FOCUS_SHOW: u32 = 105u;
const OP_MEDIAN: u32 = 106u;
const OP_LONG_SHADOW_INIT: u32 = 107u;
const OP_LONG_SHADOW_STEP: u32 = 108u;
const OP_LONG_SHADOW_MASK: u32 = 109u;
const OP_LONG_SHADOW_FINISH: u32 = 110u;
const OP_LIGHT_LEAKS: u32 = 111u;
const OP_LIGHTING_EFFECTS: u32 = 112u;
const OP_VFX_HIGHLIGHTS: u32 = 113u;
const OP_LIGHT_COMPOSITE: u32 = 114u;
const OP_SOBEL_EDGE: u32 = 115u;
const OP_EDGE_CLAMP: u32 = 116u;
const OP_EDGE_GLOW_FINISH: u32 = 117u;
const OP_ALPHA_EXTRACT: u32 = 118u;
const OP_ALPHA_GLOW_FINISH: u32 = 119u;
const OP_STREAK_STEP: u32 = 120u;
const OP_VOLUMETRIC_RAYS: u32 = 121u;
const OP_TRACK_MATTE: u32 = 122u;
const OP_EC_BRIGHTNESS_CONTRAST: u32 = 123u;
const OP_EC_TRITONE: u32 = 124u;
const OP_EC_BLACKWHITE: u32 = 125u;
const OP_EC_VIBRANCE: u32 = 126u;
const OP_EC_EXPOSURE: u32 = 127u;
const OP_EC_HUESAT: u32 = 128u;
const OP_EC_CURVES: u32 = 129u;
const OP_EC_UNMULT: u32 = 130u;
const OP_EC_SPILL: u32 = 131u;
const OP_EC_ADV_SPILL_EXCESS: u32 = 132u;
const OP_EC_ADV_SPILL: u32 = 133u;
const OP_EC_CHOKER_MORPH: u32 = 134u;
const OP_EC_CHOKER_APPLY: u32 = 135u;
const OP_EC_FILL: u32 = 136u;
const OP_EC_CC_VIGNETTE: u32 = 137u;
const OP_EC_MOTION_TILE: u32 = 138u;
const OP_EC_CC_RADIAL_FAST: u32 = 139u;
const OP_EC_RADIAL_BLUR: u32 = 140u;
const OP_EC_KEYLIGHT_MATTE: u32 = 141u;
const OP_EC_KEYLIGHT_APPLY: u32 = 142u;
const OP_EC_FRACTAL_NOISE: u32 = 143u;
const OP_EC_ADD_GRAIN: u32 = 144u;

fn size() -> vec2<i32> {
    return vec2<i32>(i32(u.i0.y), i32(u.i0.z));
}

fn kl_get(c: vec3<f32>, i: u32) -> f32 {
    if i == 1u { return c.y; }
    if i == 2u { return c.z; }
    return c.x;
}

fn kl_set(c: vec3<f32>, i: u32, v: f32) -> vec3<f32> {
    if i == 1u { return vec3(c.x, v, c.z); }
    if i == 2u { return vec3(c.x, c.y, v); }
    return vec3(v, c.y, c.z);
}

fn kl_neutralise(c: vec3<f32>, bias: vec3<f32>) -> vec3<f32> {
    let l = max(luma709(bias), 1e-4);
    return c * l / max(bias, vec3(1e-4));
}

fn kl_screen_diff(c: vec3<f32>, pi: u32, o1: u32, o2: u32, bal: f32) -> f32 {
    return kl_get(c, pi) - (bal * kl_get(c, o1) + (1.0 - bal) * kl_get(c, o2));
}

fn kl_correct(c: vec3<f32>, sat: f32, contrast: f32, bright: f32) -> vec3<f32> {
    let l = luma709(c);
    let s = vec3(l) + (c - vec3(l)) * sat;
    return ((s - vec3(0.5)) * contrast + vec3(0.5)) * bright;
}

fn kl_suppress(c_in: vec3<f32>, kind: u32, bal: f32, amt: f32) -> vec3<f32> {
    if kind == 0u || amt <= 0.0 {
        return c_in;
    }
    var c = c_in;
    if kind <= 3u {
        let k = kind - 1u;
        let a = (k + 1u) % 3u;
        let b = (k + 2u) % 3u;
        let lim = kl_get(c, a) * bal + kl_get(c, b) * (1.0 - bal);
        c = kl_set(c, k, kl_get(c, k) - max(kl_get(c, k) - lim, 0.0) * amt);
    } else {
        var third = 2u;
        if kind == 4u { third = 0u; } else if kind == 5u { third = 1u; }
        let a = (third + 1u) % 3u;
        let b = (third + 2u) % 3u;
        let ex = max(min(kl_get(c, a), kl_get(c, b)) - kl_get(c, third), 0.0) * amt;
        c = kl_set(c, a, kl_get(c, a) - ex);
        c = kl_set(c, b, kl_get(c, b) - ex);
    }
    return c;
}

fn ec_lattice_coord(x: f32) -> f32 {
    return clamp(x, -2147483520.0, 2147483520.0);
}

fn ec_scaled_lattice(x: f32, scale: f32) -> f32 {
    let reach = 2.0 * 2147483520.0 / scale;
    return ec_lattice_coord(clamp(x, -reach, reach) * scale);
}

fn ec_lattice_val(ix: i32, iy: i32, iz: i32, seed: u32) -> f32 {
    var h = (u32(ix) * 0x27d4eb2du) ^ (u32(iy) * 0x165667b1u) ^ (u32(iz) * 0x9e3779b9u) ^ (seed * 0x85ebca6bu);
    h = h ^ (h >> 15u);
    h = h * 0x2c1b3c6du;
    h = h ^ (h >> 12u);
    h = h * 0x297a2d39u;
    h = h ^ (h >> 15u);
    return f32(h & 0xffffu) / 65535.0;
}

fn ec_fade(t: f32) -> f32 {
    return t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
}

fn ec_value_noise(x: f32, y: f32, z: f32, seed: u32) -> f32 {
    let cx = ec_lattice_coord(x);
    let cy = ec_lattice_coord(y);
    let cz = ec_lattice_coord(z);
    let x0 = floor(cx);
    let y0 = floor(cy);
    let z0 = floor(cz);
    let ix = i32(x0);
    let iy = i32(y0);
    let iz = i32(z0);
    let fx = ec_fade(cx - x0);
    let fy = ec_fade(cy - y0);
    let fz = ec_fade(cz - z0);
    let c000 = ec_lattice_val(ix, iy, iz, seed);
    let c100 = ec_lattice_val(ix + 1, iy, iz, seed);
    let c010 = ec_lattice_val(ix, iy + 1, iz, seed);
    let c110 = ec_lattice_val(ix + 1, iy + 1, iz, seed);
    let c001 = ec_lattice_val(ix, iy, iz + 1, seed);
    let c101 = ec_lattice_val(ix + 1, iy, iz + 1, seed);
    let c011 = ec_lattice_val(ix, iy + 1, iz + 1, seed);
    let c111 = ec_lattice_val(ix + 1, iy + 1, iz + 1, seed);
    let x00 = c000 + (c100 - c000) * fx;
    let x10 = c010 + (c110 - c010) * fx;
    let x01 = c001 + (c101 - c001) * fx;
    let x11 = c011 + (c111 - c011) * fx;
    let y0v = x00 + (x10 - x00) * fy;
    let y1v = x01 + (x11 - x01) * fy;
    return y0v + (y1v - y0v) * fz;
}

fn ec_catmull(p0: f32, p1: f32, p2: f32, p3: f32, t: f32) -> f32 {
    return 0.5 * (2.0 * p1 + (p2 - p0) * t + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t * t + (3.0 * p1 - p0 - 3.0 * p2 + p3) * t * t * t);
}

fn ec_typed_slice(ix: i32, iy: i32, iz: i32, tx: f32, ty: f32, seed: u32, nt: u32) -> f32 {
    if nt == 0u {
        return ec_lattice_val(ix, iy, iz, seed);
    }
    if nt == 1u {
        let a = ec_lattice_val(ix, iy, iz, seed) + (ec_lattice_val(ix + 1, iy, iz, seed) - ec_lattice_val(ix, iy, iz, seed)) * tx;
        let b = ec_lattice_val(ix, iy + 1, iz, seed) + (ec_lattice_val(ix + 1, iy + 1, iz, seed) - ec_lattice_val(ix, iy + 1, iz, seed)) * tx;
        return a + (b - a) * ty;
    }
    if nt == 2u {
        let sx = 1.0 - tx;
        let wx0 = 0.5 * sx * sx;
        let wx1 = 0.5 + tx * sx;
        let wx2 = 0.5 * tx * tx;
        let sy = 1.0 - ty;
        let wy0 = 0.5 * sy * sy;
        let wy1 = 0.5 + ty * sy;
        let wy2 = 0.5 * ty * ty;
        let rm1 = wx0 * ec_lattice_val(ix - 1, iy - 1, iz, seed) + wx1 * ec_lattice_val(ix, iy - 1, iz, seed) + wx2 * ec_lattice_val(ix + 1, iy - 1, iz, seed);
        let r0 = wx0 * ec_lattice_val(ix - 1, iy, iz, seed) + wx1 * ec_lattice_val(ix, iy, iz, seed) + wx2 * ec_lattice_val(ix + 1, iy, iz, seed);
        let rp1 = wx0 * ec_lattice_val(ix - 1, iy + 1, iz, seed) + wx1 * ec_lattice_val(ix, iy + 1, iz, seed) + wx2 * ec_lattice_val(ix + 1, iy + 1, iz, seed);
        return wy0 * rm1 + wy1 * r0 + wy2 * rp1;
    }
    let rm1 = ec_catmull(ec_lattice_val(ix - 1, iy - 1, iz, seed), ec_lattice_val(ix, iy - 1, iz, seed), ec_lattice_val(ix + 1, iy - 1, iz, seed), ec_lattice_val(ix + 2, iy - 1, iz, seed), tx);
    let r0 = ec_catmull(ec_lattice_val(ix - 1, iy, iz, seed), ec_lattice_val(ix, iy, iz, seed), ec_lattice_val(ix + 1, iy, iz, seed), ec_lattice_val(ix + 2, iy, iz, seed), tx);
    let rp1 = ec_catmull(ec_lattice_val(ix - 1, iy + 1, iz, seed), ec_lattice_val(ix, iy + 1, iz, seed), ec_lattice_val(ix + 1, iy + 1, iz, seed), ec_lattice_val(ix + 2, iy + 1, iz, seed), tx);
    let rp2 = ec_catmull(ec_lattice_val(ix - 1, iy + 2, iz, seed), ec_lattice_val(ix, iy + 2, iz, seed), ec_lattice_val(ix + 1, iy + 2, iz, seed), ec_lattice_val(ix + 2, iy + 2, iz, seed), tx);
    return ec_catmull(rm1, r0, rp1, rp2, ty);
}

fn ec_typed_noise(x: f32, y: f32, z: f32, seed: u32, nt: u32) -> f32 {
    let h = select(0.0, 0.5, nt == 2u);
    let cx = ec_lattice_coord(x + h);
    let cy = ec_lattice_coord(y + h);
    let cz = ec_lattice_coord(z);
    let x0 = floor(cx);
    let y0 = floor(cy);
    let z0 = floor(cz);
    let ix = i32(x0);
    let iy = i32(y0);
    let iz = i32(z0);
    let tx = cx - x0;
    let ty = cy - y0;
    let fz = cz - z0;
    let s0 = ec_typed_slice(ix, iy, iz, tx, ty, seed, nt);
    let s1 = ec_typed_slice(ix, iy, iz + 1, tx, ty, seed, nt);
    let n = s0 + (s1 - s0) * fz;
    if nt == 2u {
        return 0.5 + (n - 0.5) * ((181.0 / 231.0) / 0.55);
    }
    return n;
}

fn ec_noise_layer(u: f32, v: f32, evo: f32, z: f32, seed: u32, nt: u32, has_cycle: bool, cyc: vec3<f32>) -> f32 {
    if has_cycle {
        let a = ec_typed_noise(u, v, cyc.x + z, seed, nt);
        let b = ec_typed_noise(u, v, cyc.x - cyc.y + z, seed, nt);
        return a * (1.0 - cyc.z) + b * cyc.z;
    }
    return ec_typed_noise(u, v, evo + z, seed, nt);
}

fn ec_shape(kind: u32, n: f32) -> f32 {
    let s = n * 2.0 - 1.0;
    if kind == 1u { return 1.0 - s * s; }
    if kind == 2u { return 1.0 - abs(s); }
    if kind == 3u { let t = 1.0 - abs(s); return t * t; }
    if kind == 8u { let t = clamp(abs(s) / 0.12, 0.0, 1.0); return 1.0 - t * t; }
    return n;
}

fn ec_overflow(v: f32, mode: u32) -> f32 {
    if mode == 1u { return clamp(0.5 + 0.5 * tanh(2.0 * (v - 0.5)) / tanh(1.0), 0.0, 1.0); }
    if mode == 2u {
        let t = v - 2.0 * floor(v * 0.5);
        return select(t, 2.0 - t, t > 1.0);
    }
    if mode == 3u { return v; }
    return clamp(v, 0.0, 1.0);
}

fn ec_grain_blend(c: f32, n: f32, mode: u32) -> f32 {
    var r = c + n * (1.0 - 0.5 * c);
    if mode == 1u { r = c * (1.0 + n); }
    else if mode == 2u { r = c + n; }
    else if mode == 3u { r = 1.0 - (1.0 - c) * (1.0 - abs(n)); }
    else if mode == 4u { r = c + n * 4.0 * c * (1.0 - c); }
    return max(r, 0.0);
}

fn ec_noise_blend(orig: vec4<f32>, src: vec4<f32>, mode: u32) -> vec4<f32> {
    if mode == 0u { return src; }
    let da = orig.a;
    let sa = src.a;
    let oa = sa + da * (1.0 - sa);
    if oa <= 1e-6 { return vec4(0.0); }
    var d = vec3(0.0);
    if da > 1e-6 { d = orig.rgb / da; }
    var s = vec3(0.0);
    if sa > 1e-6 { s = src.rgb / sa; }
    var b = s;
    if mode == 2u { return vec4(orig.rgb + src.rgb, clamp(da + sa, 0.0, 1.0)); }
    else if mode == 3u { b = d * s; }
    else if mode == 4u { b = d + s - d * s; }
    else if mode == 5u {
        b = vec3(
            select(1.0 - 2.0 * (1.0 - d.x) * (1.0 - s.x), 2.0 * d.x * s.x, d.x < 0.5),
            select(1.0 - 2.0 * (1.0 - d.y) * (1.0 - s.y), 2.0 * d.y * s.y, d.y < 0.5),
            select(1.0 - 2.0 * (1.0 - d.z) * (1.0 - s.z), 2.0 * d.z * s.z, d.z < 0.5),
        );
    }
    else if mode == 10u { b = min(d, s); }
    else if mode == 11u { b = max(d, s); }
    else if mode == 12u { b = abs(d - s); }
    let rgb = d * da * (1.0 - sa) + s * sa * (1.0 - da) + b * da * sa;
    return vec4(rgb, oa);
}

fn fx_hash3_u32(x: u32, y: u32, z: u32) -> f32 {
    var h = (x * 0x9E3779B9u) ^ (y * 0xC2B2AE3Du) ^ (z * 0x165667B1u);
    h = h ^ (h >> 16u);
    h = h * 0x85EBCA6Bu;
    h = h ^ (h >> 13u);
    h = h * 0xC2B2AE35u;
    h = h ^ (h >> 16u);
    return f32(h >> 8u) / 16777216.0;
}

fn ld(p: vec2<i32>) -> vec4<f32> {
    return textureLoad(src, p, 0);
}

// `Image::get_or_clear`
fn ld_or_clear(p: vec2<i32>) -> vec4<f32> {
    let s = size();
    if p.x < 0 || p.y < 0 || p.x >= s.x || p.y >= s.y {
        return vec4(0.0);
    }
    return textureLoad(src, p, 0);
}

fn sample_affine(a: f32, b: f32, c: f32, d: f32, e: f32, f: f32, pc: vec2<f32>, s: vec2<i32>) -> vec4<f32> {
    let uu = a * pc.x + c * pc.y + e;
    let vv = b * pc.x + d * pc.y + f;
    if uu < -1.0 || vv < -1.0 || uu > f32(s.x) + 1.0 || vv > f32(s.y) + 1.0 {
        return vec4(0.0);
    }
    return sample_bilinear(uu, vv);
}

fn blend_simple_ch(mode: u32, b: f32, s: f32) -> f32 {
    if mode == 1u {
        return b + s;
    }
    if mode == 2u {
        return 1.0 - (1.0 - min(b, 1.0)) * (1.0 - min(s, 1.0));
    }
    if mode == 3u {
        return b * s;
    }
    if mode == 4u {
        if b < 0.5 {
            return 2.0 * b * s;
        }
        return 1.0 - 2.0 * (1.0 - min(b, 1.0)) * (1.0 - min(s, 1.0));
    }
    return s;
}

fn ghost_tr_at(i: u32) -> vec2<f32> {
    switch i {
        case 0u: { return u.p2.xy; }
        case 1u: { return u.p2.zw; }
        case 2u: { return u.p3.xy; }
        case 3u: { return u.p3.zw; }
        case 4u: { return u.p4.xy; }
        case 5u: { return u.p4.zw; }
        case 6u: { return u.p5.xy; }
        default: { return u.p5.zw; }
    }
}

fn ghost_hue(i: u32) -> vec3<f32> {
    switch i & 3u {
        case 0u: { return vec3<f32>(0.4, 0.6, 1.0); }
        case 1u: { return vec3<f32>(1.0, 0.5, 0.3); }
        case 2u: { return vec3<f32>(0.4, 1.0, 0.5); }
        default: { return vec3<f32>(0.9, 0.4, 1.0); }
    }
}

fn ec_dec(c: vec3<f32>) -> vec3<f32> {
    let m = max(c, vec3(0.0));
    return vec3(srgb_to_linear1(m.x), srgb_to_linear1(m.y), srgb_to_linear1(m.z));
}

fn ec_bc_modern(vin: f32, b: f32, c: f32) -> f32 {
    if vin >= 1.0 { return vin; }
    var v = max(vin, 0.0);
    if b != 0.0 {
        let e = powf(2.0, 1.24 * abs(b));
        v = 1.0 - powf(1.0 - v, select(1.0 / e, e, b > 0.0));
    }
    if c != 0.0 {
        var g = max(1.0 + 0.53 * abs(c), 0.05);
        g = select(1.0 / g, g, c > 0.0);
        if v < 0.5 {
            v = 0.5 * powf(2.0 * v, g);
        } else {
            v = 1.0 - 0.5 * powf(max(2.0 - 2.0 * v, 0.0), g);
        }
    }
    return v;
}

fn ec_mirror_pow(v: f32, p: f32) -> f32 {
    let mag = powf(abs(v), p);
    return select(-mag, mag, v >= 0.0);
}

fn ec_bw_tint(tint: vec3<f32>, gray: f32) -> vec3<f32> {
    if gray <= 0.0 { return vec3(0.0); }
    if gray >= 1.0 { return vec3(gray); }
    let w = vec3<f32>(0.3, 0.59, 0.11);
    let d = gray - dot(tint, w);
    var o = tint + vec3(d);
    let l = dot(o, w);
    let n = min(min(o.x, o.y), o.z);
    let x = max(max(o.x, o.y), o.z);
    if n < 0.0 && l - n > 1e-9 {
        o = vec3(l) + (o - vec3(l)) * (l / (l - n));
    }
    if x > 1.0 && x - l > 1e-9 {
        o = vec3(l) + (o - vec3(l)) * ((1.0 - l) / (x - l));
    }
    return o;
}

fn ec_curve_samp(row: i32, v: f32) -> vec4<f32> {
    let t = clamp(v, 0.0, 1.0) * 255.0;
    let i0 = i32(floor(t));
    let i1 = min(i0 + 1, 255);
    let f = t - f32(i0);
    return mix(textureLoad(aux, vec2(i0, row), 0), textureLoad(aux, vec2(i1, row), 0), f);
}

fn ec_adj_sat(s: f32, k: f32) -> f32 {
    return select(s * (1.0 + k), s + (1.0 - s) * k * min(s, 1.0), k >= 0.0);
}

fn ec_adj_light(l: f32, k: f32) -> f32 {
    return select(l * (1.0 + k), l + (1.0 - l) * k, k >= 0.0);
}

fn load_aux_clamped_zero(x: i32, y: i32, sz: vec2<i32>) -> vec4<f32> {
    if x < 0 || y < 0 || x >= sz.x || y >= sz.y {
        return vec4<f32>(0.0);
    }
    return textureLoad(aux, vec2<i32>(x, y), 0);
}

fn sample_aux_bilinear(ox: f32, oy: f32, sz: vec2<i32>) -> vec4<f32> {
    let u0 = ox - 0.5;
    let v0 = oy - 0.5;
    let x0 = i32(floor(u0));
    let y0 = i32(floor(v0));
    let tx = u0 - f32(x0);
    let ty = v0 - f32(y0);
    let a_px = load_aux_clamped_zero(x0, y0, sz);
    let b_px = load_aux_clamped_zero(x0 + 1, y0, sz);
    let c_px = load_aux_clamped_zero(x0, y0 + 1, sz);
    let d_px = load_aux_clamped_zero(x0 + 1, y0 + 1, sz);
    return mix(mix(a_px, b_px, tx), mix(c_px, d_px, tx), ty);
}

// `Image::sample_bilinear`: pixel centres at +0.5, transparent outside.
fn sample_bilinear(x: f32, y: f32) -> vec4<f32> {
    let fx = x - 0.5;
    let fy = y - 0.5;
    let x0 = floor(fx);
    let y0 = floor(fy);
    let tx = fx - x0;
    let ty = fy - y0;
    let i = vec2<i32>(i32(x0), i32(y0));
    let a = ld_or_clear(i);
    let b = ld_or_clear(i + vec2(1, 0));
    let c = ld_or_clear(i + vec2(0, 1));
    let d = ld_or_clear(i + vec2(1, 1));
    let top = a + (b - a) * tx;
    let bot = c + (d - c) * tx;
    return top + (bot - top) * ty;
}

// `Image::sample_bilinear_clamped`
fn sample_clamped(x: f32, y: f32) -> vec4<f32> {
    let s = size();
    let fx = clamp(x - 0.5, 0.0, f32(s.x) - 1.0);
    let fy = clamp(y - 0.5, 0.0, f32(s.y) - 1.0);
    let x0 = i32(floor(fx));
    let y0 = i32(floor(fy));
    let x1 = min(x0 + 1, s.x - 1);
    let y1 = min(y0 + 1, s.y - 1);
    let tx = fx - f32(x0);
    let ty = fy - f32(y0);
    let a = ld(vec2(x0, y0));
    let b = ld(vec2(x1, y0));
    let c = ld(vec2(x0, y1));
    let d = ld(vec2(x1, y1));
    let top = a + (b - a) * tx;
    let bot = c + (d - c) * tx;
    return top + (bot - top) * ty;
}

// ---- Bokeh Blur works on the top-left `r` pixels of the textures (the halved image)

// `Image::get_clamped` within `r`
fn ld_in(p: vec2<i32>, r: vec2<i32>) -> vec4<f32> {
    return textureLoad(src, clamp(p, vec2(0), r - 1), 0);
}

// `Image::get_or_clear` within `r`
fn ld_or_clear_in(p: vec2<i32>, r: vec2<i32>) -> vec4<f32> {
    if p.x < 0 || p.y < 0 || p.x >= r.x || p.y >= r.y {
        return vec4(0.0);
    }
    return textureLoad(src, p, 0);
}

// `Image::sample_bilinear` within `r`
fn sample_bilinear_in(x: f32, y: f32, r: vec2<i32>) -> vec4<f32> {
    let fx = x - 0.5;
    let fy = y - 0.5;
    let x0 = floor(fx);
    let y0 = floor(fy);
    let tx = fx - x0;
    let ty = fy - y0;
    let i = vec2<i32>(i32(x0), i32(y0));
    let a = ld_or_clear_in(i, r);
    let b = ld_or_clear_in(i + vec2(1, 0), r);
    let c = ld_or_clear_in(i + vec2(0, 1), r);
    let d = ld_or_clear_in(i + vec2(1, 1), r);
    let top = a + (b - a) * tx;
    let bot = c + (d - c) * tx;
    return top + (bot - top) * ty;
}

// Bokeh Blur's passes (`vfx::bokeh`); i1.xy = the size of the image they read.
fn bokeh(op: u32, p: vec2<i32>) -> vec4<f32> {
    let r = vec2<i32>(i32(u.i1.x), i32(u.i1.y));
    switch op {
        case OP_BOKEH_DOWN: {
            // `Image::downsample2`: the mean of each 2x2 block (edge-clamped)
            let o = max(r / 2, vec2(1));
            if p.x >= o.x || p.y >= o.y {
                return vec4(0.0);
            }
            let q = p * 2;
            return (ld_in(q, r) + ld_in(q + vec2(1, 0), r) + ld_in(q + vec2(0, 1), r) + ld_in(q + vec2(1, 1), r)) * 0.25;
        }
        case OP_BOKEH_BOOST: {
            if p.x >= r.x || p.y >= r.y {
                return vec4(0.0);
            }
            let o = ld(p);
            if o.a <= 1e-6 {
                return o;
            }
            let l = luma709(enc(o.rgb / o.a));
            let k = 1.0 + u.p0.x * smoothstep_fx(u.p0.y, 1.0, l);
            return vec4(o.rgb * k, o.a);
        }
        case OP_BOKEH: {
            // the iris gather through its kernel (`vfx::bokeh_kernel`): i1.z entries in aux,
            // 64 a row, each (dx, dy, weight); the reads edge-clamped within the halved image
            if p.x >= r.x || p.y >= r.y {
                return vec4(0.0);
            }
            var acc = vec4(0.0);
            for (var k = 0u; k < u.i1.z; k++) {
                let c = textureLoad(aux, vec2(i32(k % 64u), i32(k / 64u)), 0);
                acc += ld_in(p + vec2<i32>(c.xy), r) * c.z;
            }
            return acc;
        }
        default: {
            // OP_BOKEH_UP: `Image::transformed` by the scale back to the whole image
            let pc = vec2<f32>(p) + 0.5;
            let uu = u.p0.x * pc.x + u.p0.z;
            let vv = u.p0.y * pc.y + u.p0.w;
            if uu < -1.0 || vv < -1.0 || uu > f32(r.x) + 1.0 || vv > f32(r.y) + 1.0 {
                return vec4(0.0);
            }
            return sample_bilinear_in(uu, vv, r);
        }
    }
}

// ---- colour helpers (`filmcraft_color`, `effects::enc` / `dec`)

fn linear_to_srgb1(v: f32) -> f32 {
    if v <= 0.0031308 {
        return v * 12.92;
    }
    return 1.055 * pow(v, 1.0 / 2.4) - 0.055;
}

fn srgb_to_linear1(v: f32) -> f32 {
    if v <= 0.04045 {
        return v / 12.92;
    }
    return pow((v + 0.055) / 1.055, 2.4);
}

fn enc(c: vec3<f32>) -> vec3<f32> {
    let m = max(c, vec3(0.0));
    return vec3(linear_to_srgb1(m.x), linear_to_srgb1(m.y), linear_to_srgb1(m.z));
}

fn dec(c: vec3<f32>) -> vec3<f32> {
    let m = clamp(c, vec3(0.0), vec3(1.0));
    return vec3(srgb_to_linear1(m.x), srgb_to_linear1(m.y), srgb_to_linear1(m.z));
}

fn luma709(c: vec3<f32>) -> f32 {
    return 0.2126 * c.x + 0.7152 * c.y + 0.0722 * c.z;
}

// `f32::powf` for x >= 0 (WGSL leaves pow(0, y) undefined).
fn powf(x: f32, y: f32) -> f32 {
    if x == 0.0 {
        if y == 0.0 {
            return 1.0;
        }
        if y > 0.0 {
            return 0.0;
        }
        return 3.0e38;
    }
    return pow(x, y);
}

// `f32::round`: halves away from zero (WGSL `round` rounds them to even).
fn round_away(x: f32) -> f32 {
    let a = abs(x);
    let f = floor(a);
    let r = select(f, f + 1.0, a - f >= 0.5);
    return select(r, -r, x < 0.0);
}

// `rem_euclid(1.0)`
fn fract_euclid(x: f32) -> f32 {
    return x - floor(x);
}

// `vfx::smoothstep` (not WGSL's: a degenerate edge pair divides by 1e-6)
fn smoothstep_fx(e0: f32, e1: f32, x: f32) -> f32 {
    let t = clamp((x - e0) / max(e1 - e0, 1e-6), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

fn rgb_to_hsl(c: vec3<f32>) -> vec3<f32> {
    let r = c.x; let g = c.y; let b = c.z;
    let mx = max(max(r, g), b);
    let mn = min(min(r, g), b);
    let l = (mx + mn) / 2.0;
    if abs(mx - mn) < 1e-7 {
        return vec3(0.0, 0.0, l);
    }
    let d = mx - mn;
    var s: f32;
    if l > 0.5 {
        s = d / (2.0 - mx - mn);
    } else {
        s = d / (mx + mn);
    }
    var h: f32;
    if mx == r {
        h = (g - b) / d + select(0.0, 6.0, g < b);
    } else if mx == g {
        h = (b - r) / d + 2.0;
    } else {
        h = (r - g) / d + 4.0;
    }
    return vec3(h / 6.0, s, l);
}

fn hsl_channel(p: f32, q: f32, t0: f32) -> f32 {
    let t = fract_euclid(t0);
    if t < 1.0 / 6.0 {
        return p + (q - p) * 6.0 * t;
    }
    if t < 0.5 {
        return q;
    }
    if t < 2.0 / 3.0 {
        return p + (q - p) * (2.0 / 3.0 - t) * 6.0;
    }
    return p;
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> vec3<f32> {
    if s <= 0.0 {
        return vec3(l);
    }
    var q: f32;
    if l < 0.5 {
        q = l * (1.0 + s);
    } else {
        q = l + s - l * s;
    }
    let p = 2.0 * l - q;
    return vec3(hsl_channel(p, q, h + 1.0 / 3.0), hsl_channel(p, q, h), hsl_channel(p, q, h - 1.0 / 3.0));
}

fn linear_to_enc_limiter(v: f32) -> f32 {
    if v <= 1.0 {
        return linear_to_srgb1(max(v, 0.0));
    }
    return 1.0 + (v - 1.0) / 2.4;
}

fn enc_to_linear_limiter(v: f32) -> f32 {
    if v <= 1.0 {
        return srgb_to_linear1(max(v, 0.0));
    }
    return 1.0 + (v - 1.0) * 2.4;
}

fn knee_limiter(v: f32, max_val: f32, comp: f32) -> f32 {
    let k = max_val * (1.0 - comp);
    if comp <= 0.0 || v <= k {
        return min(v, max_val);
    }
    let r = max_val - k;
    return k + r * (1.0 - exp(-(v - k) / r));
}

fn to_rgb_709(y: f32, cb: f32, cr: f32) -> vec3<f32> {
    let kr = 0.2126;
    let kb = 0.0722;
    let kg = 1.0 - kr - kb;
    let r = y + 2.0 * (1.0 - kr) * cr;
    let b = y + 2.0 * (1.0 - kb) * cb;
    let g = (y - kr * r - kb * b) / kg;
    return vec3(r, g, b);
}

fn limit_video(v: vec3<f32>, max_val: f32, comp: f32, axis: u32) -> vec3<f32> {
    let kr = 0.2126;
    let kb = 0.0722;
    let kg = 1.0 - kr - kb;
    var y = kr * v.x + kg * v.y + kb * v.z;
    var cb = (v.z - y) / (2.0 * (1.0 - kb));
    var cr = (v.x - y) / (2.0 * (1.0 - kr));

    if axis != 1u {
        y = knee_limiter(max(y, 0.0), max_val, comp);
    }

    if axis != 0u {
        let rgb = to_rgb_709(y, cb, cr);
        var s = 1.0;
        let d = rgb - vec3(y);

        if rgb.x > max_val && d.x > 1e-6 {
            s = min(s, max((max_val - y) / d.x, 0.0));
        }
        if rgb.x < 0.0 && d.x < -1e-6 {
            s = min(s, max(y / (-d.x), 0.0));
        }

        if rgb.y > max_val && d.y > 1e-6 {
            s = min(s, max((max_val - y) / d.y, 0.0));
        }
        if rgb.y < 0.0 && d.y < -1e-6 {
            s = min(s, max(y / (-d.y), 0.0));
        }

        if rgb.z > max_val && d.z > 1e-6 {
            s = min(s, max((max_val - y) / d.z, 0.0));
        }
        if rgb.z < 0.0 && d.z < -1e-6 {
            s = min(s, max(y / (-d.z), 0.0));
        }

        if axis == 3u && s < 1.0 - 1e-4 {
            s = min(knee_limiter(s, 1.0, max(comp, 0.03)), 1.0);
        }
        cb *= s;
        cr *= s;
    }

    let out_rgb = to_rgb_709(y, cb, cr);
    return clamp(out_rgb, vec3(0.0), vec3(max_val));
}

// ---- per-pixel colour effects on straight colour (`Image::map_rgb`)

fn color_op(op: u32, c: vec3<f32>) -> vec3<f32> {
    switch op {
        case OP_BRIGHTNESS_CONTRAST: {
            let br = u.p0.x; let co = u.p0.y;
            return dec((enc(c) - 0.5) * co + 0.5 + br);
        }
        case OP_PROC_AMP: {
            let br = u.p0.x; let co = u.p0.y; let hue = u.p0.z; let sat = u.p0.w;
            var hsl = rgb_to_hsl(enc(c));
            hsl.x = fract_euclid(hsl.x + hue);
            hsl.y = clamp(hsl.y * sat, 0.0, 1.0);
            return dec((hsl_to_rgb(hsl.x, hsl.y, hsl.z) - 0.5) * co + 0.5 + br);
        }
        case OP_TINT: {
            let bl = u.p0.xyz; let wh = u.p1.xyz; let amt = u.p0.w;
            let l = linear_to_srgb1(max(luma709(c), 0.0));
            let t = bl + (wh - bl) * l;
            let e = enc(c);
            return dec(e + (t - e) * amt);
        }
        case OP_BLACK_WHITE: {
            return vec3(luma709(c));
        }
        case OP_COLOR_BALANCE: {
            let e = enc(c);
            let l = 0.2126 * e.x + 0.7152 * e.y + 0.0722 * e.z;
            let ws = (1.0 - l) * (1.0 - l);
            let wh = l * l;
            let wm = 1.0 - ws - wh;
            var o = e + u.p0.xyz * ws + u.p1.xyz * max(wm, 0.0) + u.p2.xyz * wh;
            if u.i1.x != 0u {
                let l2 = 0.2126 * o.x + 0.7152 * o.y + 0.0722 * o.z;
                o = o + (l - l2);
            }
            return dec(o);
        }
        case OP_THREE_WAY: {
            if u.i1.x != 0u {
                return c;
            }
            let e = enc(c);
            let l = 0.2126 * e.x + 0.7152 * e.y + 0.0722 * e.z;
            let ts = clamp((l - u.p3.x) / max(u.p3.y - u.p3.x, 1e-4), 0.0, 1.0);
            let th = clamp((l - u.p3.z) / max(u.p3.w - u.p3.z, 1e-4), 0.0, 1.0);
            var ws = 1.0 - ts * ts * (3.0 - 2.0 * ts);
            var wh = th * th * (3.0 - 2.0 * th);
            var wm = max(1.0 - ws - wh, 0.0);
            let total = ws + wm + wh;
            ws = ws / total;
            wh = wh / total;
            wm = wm / total;
            let lvl = u.p0.w * ws + u.p1.w * wm + u.p2.w * wh;
            let o = e + u.p0.xyz * ws + u.p1.xyz * wm + u.p2.xyz * wh + vec3(lvl);
            let l2 = 0.2126 * o.x + 0.7152 * o.y + 0.0722 * o.z;
            // no upper clamp: HDR values keep their headroom
            let r = max(vec3(l2) + (o - vec3(l2)) * u.p4.x, vec3(0.0));
            return vec3(srgb_to_linear1(r.x), srgb_to_linear1(r.y), srgb_to_linear1(r.z));
        }
        case OP_LEAVE_COLOR: {
            let amt = u.p0.x; let kh = u.p0.y; let tol = u.p0.z; let soft = u.p0.w;
            let h = rgb_to_hsl(enc(c)).x;
            let d = min(abs(h - kh), 1.0 - abs(h - kh)) * 2.0;
            let keep = 1.0 - clamp((d - tol) / soft, 0.0, 1.0);
            let l = luma709(c);
            let k = amt * (1.0 - keep);
            return c + (l - c) * k;
        }
        case OP_CHANGE_TO_COLOR: {
            let fh = u.p0.x; let th = u.p0.y; let tol = u.p0.z; let soft = u.p0.w;
            var hsl = rgb_to_hsl(enc(c));
            let d = min(abs(hsl.x - fh), 1.0 - abs(hsl.x - fh));
            let w = 1.0 - clamp((d - tol) / soft, 0.0, 1.0);
            hsl.x = fract_euclid(hsl.x + (th - fh) * w);
            return dec(hsl_to_rgb(hsl.x, hsl.y, hsl.z));
        }
        case OP_COLOR_PASS: {
            let e = enc(c);
            let k = e - u.p0.xyz;
            let d = sqrt(k.x * k.x + k.y * k.y + k.z * k.z);
            let passes = (d <= u.p0.w * 1.2) != (u.i1.x != 0u);
            if passes {
                return c;
            }
            return vec3(luma709(c));
        }
        case OP_GAMMA: {
            let e = enc(c);
            let g = u.p0.x;
            return dec(vec3(powf(max(e.x, 0.0), g), powf(max(e.y, 0.0), g), powf(max(e.z, 0.0), g)));
        }
        case OP_LEVELS: {
            let ib = u.p0.x; let iw = u.p0.y; let ob = u.p0.z; let ow = u.p0.w; let g = u.p1.x;
            let v = clamp((enc(c) - ib) / (iw - ib), vec3(0.0), vec3(1.0));
            return dec(ob + vec3(powf(v.x, g), powf(v.y, g), powf(v.z, g)) * (ow - ob));
        }
        case OP_EXTRACT: {
            let lo = u.p0.x; let hi = u.p0.y; let soft = u.p0.z;
            let l = linear_to_srgb1(max(luma709(c), 0.0));
            // Hard cutoffs avoid both division by zero and an artificial narrow fade
            // that amplifies transfer-function rounding relative to the CPU reference.
            var inside = select(0.0, 1.0, l > lo && l < hi);
            if soft > 0.0 {
                inside = min(clamp((l - lo) / soft, 0.0, 1.0), clamp((hi - l) / soft, 0.0, 1.0));
            }
            return vec3(select(inside, 1.0 - inside, u.i1.x != 0u));
        }
        case OP_INVERT: {
            let ch = u.i1.x;
            let blend = u.p0.x;
            let e = enc(c);
            var o = e;
            if ch == 0u || ch == 1u { o.x = 1.0 - e.x; }
            if ch == 0u || ch == 2u { o.y = 1.0 - e.y; }
            if ch == 0u || ch == 3u { o.z = 1.0 - e.z; }
            return dec(o + (e - o) * blend);
        }
        case OP_POSTERIZE: {
            let n = u.p0.x;
            let e = enc(c) * n;
            return dec(vec3(round_away(e.x), round_away(e.y), round_away(e.z)) / n);
        }
        case OP_ASC_CDL: {
            let e = enc(c);
            let s = u.p0.xyz; let o = u.p1.xyz; let pw = max(u.p2.xyz, vec3(0.0)); let sat = u.p0.w;
            let q = clamp(e * s + o, vec3(0.0), vec3(1.0));
            let v = vec3(powf(q.x, pw.x), powf(q.y, pw.y), powf(q.z, pw.z));
            let l = luma709(v);
            return dec(clamp(l + sat * (v - l), vec3(0.0), vec3(1.0)));
        }
        case OP_CHANNEL_MIX: {
            let v = enc(c);
            let r = u.p0; let g = u.p1; let b = u.p2;
            return dec(clamp(vec3(r.x * v.x + r.y * v.y + r.z * v.z + r.w, g.x * v.x + g.y * v.y + g.z * v.z + g.w, b.x * v.x + b.y * v.y + b.z * v.z + b.w), vec3(0.0), vec3(1.0)));
        }
        case OP_COLOR_REPLACE: {
            let v = enc(c);
            let t = u.p0.xyz; let sim = u.p0.w;
            let dd = v - t;
            let d = sqrt(dd.x * dd.x + dd.y * dd.y + dd.z * dd.z);
            let k = 1.0 - smoothstep_fx(sim * 0.85, max(sim, 1e-4), d);
            if k <= 0.0 {
                return c;
            }
            var repl = u.p1.xyz;
            if u.i1.x == 0u {
                let rh = u.p2.xyz;
                repl = hsl_to_rgb(rh.x, rh.y, rgb_to_hsl(v).z);
            }
            return dec(v + (repl - v) * k);
        }
        default: {
            return c;
        }
    }
}

fn apply_contrast_pivot_wgsl(v: vec3<f32>, contrast: f32, pivot: f32) -> vec3<f32> {
    let p = clamp(pivot, 0.05, 0.95);
    let k = 1.0 + contrast;
    let q = clamp(v, vec3(0.0), vec3(1.0));
    if k < 1.0 {
        return clamp(vec3(p) + (q - vec3(p)) * k, vec3(0.0), vec3(1.0));
    }
    if abs(p - 0.5) < 1e-4 {
        let sc = q * q * (vec3(3.0) - 2.0 * q);
        return q + (sc - q) * (k - 1.0);
    }
    let gamma = 0.6931471805599453 / (-log(p));
    let w = pow(max(q, vec3(1e-7)), vec3(gamma));
    let sw = w * w * (vec3(3.0) - 2.0 * w);
    let s = select(vec3(0.0), pow(max(sw, vec3(1e-7)), vec3(1.0 / gamma)), q > vec3(0.0));
    return q + (s - q) * (k - 1.0);
}

fn pq_eotf(e: f32) -> f32 {
    let m1 = 0.15930176;
    let m2 = 78.84375;
    let c1 = 0.8359375;
    let c2 = 18.851563;
    let c3 = 18.6875;
    let p = powf(max(e, 0.0), 1.0 / m2);
    return powf(max(p - c1, 0.0) / (c2 - c3 * p), 1.0 / m1);
}

fn pq_inverse_eotf(y: f32) -> f32 {
    let m1 = 0.15930176;
    let m2 = 78.84375;
    let c1 = 0.8359375;
    let c2 = 18.851563;
    let c3 = 18.6875;
    let p = powf(max(y, 0.0), m1);
    return powf((c1 + c2 * p) / (1.0 + c3 * p), m2);
}

fn hlg_oetf(l: f32) -> f32 {
    let a = 0.17883277;
    let b = 0.28466892;
    let c = 0.5599107;
    if l <= 1.0 / 12.0 {
        return sqrt(3.0 * max(l, 0.0));
    }
    return a * log(12.0 * l - b) + c;
}

fn hlg_inverse_oetf(e: f32) -> f32 {
    let a = 0.17883277;
    let b = 0.28466892;
    let c = 0.5599107;
    if e <= 0.5 {
        return e * e / 3.0;
    }
    return (exp((e - c) / a) + b) / 12.0;
}

fn gs_encode(c: vec3<f32>, hdr_mode: u32, pa: f32, pb: f32) -> vec3<f32> {
    if hdr_mode == 1u {
        let norm = max(pa, 1e-6);
        let k = 203.0 / 10000.0;
        return vec3(
            pq_inverse_eotf(min(max(c.x, 0.0) * k, 1.0)) / norm,
            pq_inverse_eotf(min(max(c.y, 0.0) * k, 1.0)) / norm,
            pq_inverse_eotf(min(max(c.z, 0.0) * k, 1.0)) / norm,
        );
    }
    if hdr_mode == 2u {
        let white = max(pa, 100.0);
        let gamma = pb;
        let fd = max(c, vec3(0.0)) * (203.0 / white);
        let yd = 0.2627 * fd.x + 0.6780 * fd.y + 0.0593 * fd.z;
        if yd <= 0.0 {
            return vec3(0.0);
        }
        let k = powf(yd, (1.0 - gamma) / gamma);
        return vec3(hlg_oetf(fd.x * k), hlg_oetf(fd.y * k), hlg_oetf(fd.z * k));
    }
    return enc(c);
}

fn gs_decode(v: vec3<f32>, hdr_mode: u32, pa: f32, pb: f32) -> vec3<f32> {
    if hdr_mode == 1u {
        let norm = pa;
        let k = 10000.0 / 203.0;
        return vec3(
            pq_eotf(clamp(v.x * norm, 0.0, 1.0)) * k,
            pq_eotf(clamp(v.y * norm, 0.0, 1.0)) * k,
            pq_eotf(clamp(v.z * norm, 0.0, 1.0)) * k,
        );
    }
    if hdr_mode == 2u {
        let white = max(pa, 100.0);
        let gamma = pb;
        let es = vec3(
            hlg_inverse_oetf(clamp(v.x, 0.0, 1.5)),
            hlg_inverse_oetf(clamp(v.y, 0.0, 1.5)),
            hlg_inverse_oetf(clamp(v.z, 0.0, 1.5)),
        );
        let ys = 0.2627 * es.x + 0.6780 * es.y + 0.0593 * es.z;
        if ys <= 0.0 {
            return vec3(0.0);
        }
        let k = powf(ys, gamma - 1.0);
        return es * (k * white / 203.0);
    }
    return dec(v);
}

fn lumetri_op(c: vec3<f32>, p: vec2<i32>) -> vec3<f32> {
    let s = size();
    let creative_on = u.i1.x != 0u;
    let vignette_on = u.i1.y != 0u;
    let hdr_mode = u.i1.z;
    let hdr_a = u.p6.x;
    let hdr_b = u.p6.y;
    let hdr_specular = u.p6.z;

    // white balance + exposure in linear light
    let ge = u.p0.xyz;
    let lin = c * ge;
    var v = gs_encode(lin, hdr_mode, hdr_a, hdr_b);

    // whites / blacks: endpoints
    let b0 = u.p0.w;
    let w0 = u.p1.x;
    let denom = max(w0 - b0, 1e-3);
    v = (v - vec3(b0)) / denom;

    // highlights / shadows: luma-weighted lift/compress, hue preserving
    let sh_k = u.p1.y;
    let hl_k = u.p1.z;
    let l = luma709(v);
    let ws_val = clamp(1.0 - l, 0.0, 1.0);
    let ws = ws_val * ws_val * ws_val;
    let whl_val = clamp(l, 0.0, 1.0);
    let whl = whl_val * whl_val * whl_val;
    let nl = max(l + sh_k * ws + hl_k * whl, 0.0);
    // below a luma of 0.02 (LIFT_LUMA_FLOOR in effects.rs) the hue-preserving scale nl / l is held
    // at that luma's and the rest of the lift is added equally (lift_scale in effects.rs)
    var k = 1.0;
    if l > 1e-5 {
        k = min(nl / l, 1.0 + max(nl - l, 0.0) / 0.02);
    }
    let add = nl - max(l, 0.0) * k;
    v = v * k + vec3(add);

    // contrast: smooth S-curve around pivot
    let contrast = u.p1.w;
    let pivot = u.p3.w;
    if abs(contrast) > 1e-4 {
        let vc = apply_contrast_pivot_wgsl(v, contrast, pivot);
        if hdr_mode != 0u {
            v = vec3(
                select(vc.x, v.x, v.x > 1.0),
                select(vc.y, v.y, v.y > 1.0),
                select(vc.z, v.z, v.z > 1.0),
            );
        } else {
            v = vc;
        }
    }
    if hdr_mode != 0u && abs(hdr_specular) > 1e-4 {
        let sp = max(1.0 + hdr_specular, 0.0);
        v = vec3(
            select(v.x, 1.0 + (v.x - 1.0) * sp, v.x > 1.0),
            select(v.y, 1.0 + (v.y - 1.0) * sp, v.y > 1.0),
            select(v.z, 1.0 + (v.z - 1.0) * sp, v.z > 1.0),
        );
    }

    // faded film: lift blacks and compress
    let faded = u.p2.x;
    if faded > 0.0 {
        v = v * (1.0 - 0.25 * faded) + vec3(0.12 * faded);
    }

    // split tone
    if creative_on {
        let st_k = u.p4.xyz;
        let ht_k = u.p5.xyz;
        let l2 = clamp(luma709(v), 0.0, 1.0);
        v = v + st_k * (1.0 - l2) + ht_k * l2;
    }

    // primary hue rotation
    let primary_hue = u.p5.w;
    if abs(primary_hue) > 1e-5 {
        var hh = rgb_to_hsl(clamp(v, vec3(0.0), vec3(1.0)));
        hh.x = fract_euclid(hh.x + primary_hue);
        v = hsl_to_rgb(hh.x, hh.y, hh.z);
    }

    // saturation, vibrance & color boost
    let sat = u.p2.y;
    let vib = u.p2.z;
    let color_boost = u.p4.w;
    let l3 = luma709(v);
    let cur_sat = clamp(max(max(v.x, v.y), v.z) - min(min(v.x, v.y), v.z), 0.0, 1.0);
    let inv_s = 1.0 - cur_sat;
    let sat_mult = max(sat * (1.0 + vib * inv_s + color_boost * inv_s * sqrt(inv_s)), 0.0);
    v = vec3(l3) + (v - vec3(l3)) * sat_mult;

    // vignette
    let va = u.p2.w;
    if vignette_on && abs(va) > 1e-4 {
        let vmid = u.p3.x;
        let vfeather = u.p3.y;
        let vround_aspect = u.p3.z;
        let w = f32(s.x);
        let h = f32(s.y);
        let nx = (f32(p.x) / w - 0.5) * 2.0 * vround_aspect;
        let ny = (f32(p.y) / h - 0.5) * 2.0;
        let d = sqrt(nx * nx + ny * ny) / 1.4142135623730951;
        let edge = clamp((d - vmid * 0.9) / (max(vfeather, 0.01) * 0.9), 0.0, 1.0);
        let e2 = edge * edge * (3.0 - 2.0 * edge);
        let k = 1.0 + va * 0.2 * e2;
        if va < 0.0 {
            v = v * max(k, 0.0);
        } else {
            v = v + (vec3(1.0) - v) * (k - 1.0);
        }
    }

    return gs_decode(v, hdr_mode, hdr_a, hdr_b);
}

fn wheel_smoothstep_wgsl(a: f32, b: f32, x: f32) -> f32 {
    let t = clamp((x - a) / max(b - a, 1e-4), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

fn color_wheels_op(c: vec3<f32>) -> vec3<f32> {
    let grade_model = u.i1.x;
    let hdr_mode = u.i1.y;
    var v = gs_encode(c, hdr_mode, u.p4.x, u.p4.y);
    let lift_k = u.p0.xyz;
    let gamma_k = u.p1.xyz;
    let gain_k = u.p2.xyz;
    let offset_k = u.p3.xyz;

    if grade_model == 0u {
        let g = max(vec3(1.0) + gain_k, vec3(0.01));
        var x = v * g;
        x = x + lift_k * (vec3(1.0) - x);
        let rx = select(x.x, pow(max(x.x, 1e-12), exp2(-gamma_k.x * 2.0)), abs(gamma_k.x) > 1e-6 && x.x > 0.0);
        let ry = select(x.y, pow(max(x.y, 1e-12), exp2(-gamma_k.y * 2.0)), abs(gamma_k.y) > 1e-6 && x.y > 0.0);
        let rz = select(x.z, pow(max(x.z, 1e-12), exp2(-gamma_k.z * 2.0)), abs(gamma_k.z) > 1e-6 && x.z > 0.0);
        v = vec3(rx, ry, rz) + offset_k;
    } else {
        let l = clamp(0.2126 * v.x + 0.7152 * v.y + 0.0722 * v.z, 0.0, 1.0);
        let wsh = (1.0 - l) * (1.0 - l);
        let whi = l * l;
        let wmid = max(1.0 - wsh - whi, 0.0);

        v += lift_k * wsh;
        v += gamma_k * wmid;
        v *= vec3(1.0) + gain_k * whi;
        v += offset_k;
    }

    return gs_decode(v, hdr_mode, u.p4.x, u.p4.y);
}

fn log_wheels_op(c: vec3<f32>) -> vec3<f32> {
    let hdr_mode = u.i1.x;
    var v = gs_encode(c, hdr_mode, u.p4.x, u.p4.y);
    let l = clamp(0.2126 * v.x + 0.7152 * v.y + 0.0722 * v.z, 0.0, 1.0);
    let low_r = u.p0.w;
    let high_r = u.p1.w;
    let w_sh = 1.0 - wheel_smoothstep_wgsl(0.0, low_r, l);
    let w_hi = wheel_smoothstep_wgsl(high_r, 1.0, l);
    let w_mid = clamp(1.0 - w_sh - w_hi, 0.0, 1.0);
    v += u.p0.xyz * w_sh + u.p1.xyz * w_mid + u.p2.xyz * w_hi + u.p3.xyz;
    return gs_decode(v, hdr_mode, u.p4.x, u.p4.y);
}

fn hdr_wheels_op(c: vec3<f32>) -> vec3<f32> {
    let z0 = u.p0.xyz;
    let z1 = vec3(u.p0.w, u.p1.x, u.p1.y);
    let z2 = vec3(u.p1.z, u.p1.w, u.p2.x);
    let z3 = vec3(u.p2.y, u.p2.z, u.p2.w);
    let z4 = u.p3.xyz;
    let z5 = vec3(u.p3.w, u.p4.x, u.p4.y);
    let gl = vec3(u.p4.z, u.p4.w, u.p5.x);
    let sigma = max(u.p5.y, 0.25);
    let wheel_range = u.p5.z;

    let y = max(0.2126 * c.x + 0.7152 * c.y + 0.0722 * c.z, 1e-5);
    let ev = log2(y / 0.18) - wheel_range;
    let inv_2s2 = 0.5 / (sigma * sigma);
    let w0 = 1.0 - wheel_smoothstep_wgsl(-4.5 - sigma, -4.5 + sigma, ev);
    let w1 = exp(-((ev + 2.5) * (ev + 2.5)) * inv_2s2);
    let w2 = exp(-((ev + 1.0) * (ev + 1.0)) * inv_2s2);
    let w3 = exp(-((ev - 0.5) * (ev - 0.5)) * inv_2s2);
    let w4 = exp(-((ev - 2.0) * (ev - 2.0)) * inv_2s2);
    let w5 = wheel_smoothstep_wgsl(3.5 - sigma, 3.5 + sigma, ev);
    let shift = clamp(gl + w0 * z0 + w1 * z1 + w2 * z2 + w3 * z3 + w4 * z4 + w5 * z5, vec3(-12.0), vec3(12.0));
    let out_lin = c * exp2(shift);
    if u.i1.x != 0u {
        return out_lin;
    }
    return dec(enc(out_lin));
}

fn rgb_mixer_op(c: vec3<f32>) -> vec3<f32> {
    let hdr_mode = u.i1.x;
    let v = gs_encode(c, hdr_mode, u.p3.x, u.p3.y);
    let out = vec3(dot(u.p0.xyz, v), dot(u.p1.xyz, v), dot(u.p2.xyz, v));
    return gs_decode(out, hdr_mode, u.p3.x, u.p3.y);
}

fn cst_pq_eotf(e: f32) -> f32 {
    let m1 = 0.1593017578125;
    let m2 = 78.84375;
    let c1 = 0.8359375;
    let c2 = 18.8515625;
    let c3 = 18.6875;
    let p = pow(clamp(e, 0.0, 1.0), 1.0 / m2);
    return pow(max(p - c1, 0.0) / max(c2 - c3 * p, 1e-6), 1.0 / m1);
}

fn cst_pq_inv(y: f32) -> f32 {
    let m1 = 0.1593017578125;
    let m2 = 78.84375;
    let c1 = 0.8359375;
    let c2 = 18.8515625;
    let c3 = 18.6875;
    let p = pow(clamp(y, 0.0, 1.0), m1);
    return pow((c1 + c2 * p) / (1.0 + c3 * p), m2);
}

fn cst_decode_ch(gamma: u32, v: f32) -> f32 {
    switch gamma {
        case 0u, 1u: {
            return select(srgb_to_linear1(v), -srgb_to_linear1(-v), v < 0.0);
        }
        case 2u: {
            return v;
        }
        case 3u: {
            return cst_pq_eotf(v) * 10000.0 / 203.0;
        }
        case 4u: {
            let x = clamp(v, 0.0, 1.0);
            let a = 0.17883277;
            let b = 0.28466892;
            let c = 0.55991073;
            return select((exp((x - c) / a) + b) / 12.0, x * x / 3.0, x <= 0.5);
        }
        case 5u: {
            let di_c = 0.07329248;
            let di_m = 10.44426855;
            return select(exp2(v / di_c - 7.0) - 0.0075, v / di_m, v <= 0.02740668);
        }
        case 6u: {
            let a = 10.5402377416545;
            let b = 0.0729055341958355;
            return select(min(exp2(v * 17.52 - 9.72), 65504.0), (v - b) / a, v <= 0.155251141552511);
        }
        case 7u: {
            return select(
                (v * 1023.0 - 95.0) * 0.01125 / (171.2102946929 - 95.0),
                pow(10.0, (v * 1023.0 - 420.0) / 261.5) * 0.19 - 0.01,
                v >= 171.2102946929 / 1023.0,
            );
        }
        case 8u: {
            return select((v - 0.125) / 5.6, pow(10.0, (v - 0.598206) / 0.241514) - 0.00873, v >= 0.181);
        }
        case 9u: {
            let s = 0.24136077;
            let b = 0.092864125;
            let raw = select(
                -(pow(10.0, (b - v) / s) - 1.0) / 87.09937546,
                (pow(10.0, (v - b) / s) - 1.0) / 87.09937546,
                v >= b,
            );
            return raw * 0.9;
        }
        case 10u: {
            var x = 0.0;
            if v < 0.097465473 {
                x = -(pow(10.0, (0.12783901 - v) / 0.36726845) - 1.0) / 14.98325;
            } else if v <= 0.15277891 {
                x = (v - 0.12512219) / 1.9754798;
            } else {
                x = (pow(10.0, (v - 0.12240537) / 0.36726845) - 1.0) / 14.98325;
            }
            return x * 0.9;
        }
        case 11u: {
            let cut = 0.010591 * 5.367655 + 0.092809;
            return select((v - 0.092809) / 5.367655, (pow(10.0, (v - 0.385537) / 0.247190) - 0.052272) / 5.555556, v > cut);
        }
        case 12u: {
            let a = (262144.0 - 16.0) / 117.45;
            let b = (1023.0 - 95.0) / 1023.0;
            let c = 95.0 / 1023.0;
            let s = (7.0 * 0.6931471805599453 * exp2(7.0 - 14.0 * c / b)) / (a * b);
            let t = (exp2(14.0 * (-c / b) + 6.0) - 64.0) / a;
            return select(v * s + t, (exp2(14.0 * (v - c) / b + 6.0) - 64.0) / a, v >= 0.0);
        }
        case 13u: {
            let r0 = -0.05641088;
            let rt = 0.01;
            let c_al = 47.28711236;
            let pt = c_al * (rt - r0) * (rt - r0);
            if v >= pt {
                return exp2((v - 0.69336945) / 0.08550479) - 0.00964052;
            } else if v >= 0.0 {
                return sqrt(v / c_al) + r0;
            }
            return r0;
        }
        case 14u: {
            return select((v - 0.0929) / 6.025, (pow(10.0, 3.89616 * v - 2.27752) - 0.0108) / 0.9892, v > 0.14);
        }
        case 15u: {
            return select((v - 0.092864) / 8.735631, (pow(10.0, (v - 0.790453) / 0.344676) - 0.009468) / 0.555556, v >= 0.100537775223865);
        }
        default: {
            return select((v - 0.092864) / 8.799461, (pow(10.0, (v - 0.384316) / 0.245281) - 0.064829) / 5.555556, v >= 0.100686685370811);
        }
    }
}

fn cst_encode_ch(gamma: u32, x: f32) -> f32 {
    switch gamma {
        case 0u, 1u: {
            return select(linear_to_srgb1(x), -linear_to_srgb1(-x), x < 0.0);
        }
        case 2u: {
            return x;
        }
        case 3u: {
            return cst_pq_inv(max(x, 0.0) * 203.0 / 10000.0);
        }
        case 4u: {
            let v = clamp(x, 0.0, 1.0);
            return select(0.17883277 * log(max(12.0 * v - 0.28466892, 1e-6)) + 0.55991073, sqrt(3.0 * v), v <= 1.0 / 12.0);
        }
        case 5u: {
            return select((log2(max(x + 0.0075, 1e-6)) + 7.0) * 0.07329248, x * 10.44426855, x <= 0.00262409);
        }
        case 6u: {
            return select((log2(max(x, 1e-6)) + 9.72) / 17.52, 10.5402377416545 * x + 0.0729055341958355, x <= 0.0078125);
        }
        case 7u: {
            return select((x * (171.2102946929 - 95.0) / 0.01125 + 95.0) / 1023.0, (420.0 + log2(max((x + 0.01) / 0.19, 1e-6)) / log2(10.0) * 261.5) / 1023.0, x >= 0.01125);
        }
        case 8u: {
            return select(5.6 * x + 0.125, 0.241514 * log(max(x + 0.00873, 1e-6)) / log(10.0) + 0.598206, x >= 0.01);
        }
        case 9u: {
            let r = x / 0.9;
            return select(-0.24136077 * log(max(-r * 87.09937546 + 1.0, 1e-6)) / log(10.0) + 0.092864125, 0.24136077 * log(max(r * 87.09937546 + 1.0, 1e-6)) / log(10.0) + 0.092864125, r >= 0.0);
        }
        case 10u: {
            let r = x / 0.9;
            if r < -0.014 {
                return -0.36726845 * log(max(-r * 14.98325 + 1.0, 1e-6)) / log(10.0) + 0.12783901;
            } else if r <= 0.014 {
                return 1.9754798 * r + 0.12512219;
            }
            return 0.36726845 * log(max(r * 14.98325 + 1.0, 1e-6)) / log(10.0) + 0.12240537;
        }
        case 11u: {
            return select(5.367655 * x + 0.092809, 0.247190 * log(max(5.555556 * x + 0.052272, 1e-6)) / log(10.0) + 0.385537, x > 0.010591);
        }
        case 12u: {
            let a = (262144.0 - 16.0) / 117.45;
            let b = (1023.0 - 95.0) / 1023.0;
            let c = 95.0 / 1023.0;
            let s = (7.0 * 0.6931471805599453 * exp2(7.0 - 14.0 * c / b)) / (a * b);
            let t = (exp2(14.0 * (-c / b) + 6.0) - 64.0) / a;
            return select((x - t) / s, ((log2(max(a * x + 64.0, 1e-6)) - 6.0) / 14.0) * b + c, x >= t);
        }
        case 13u: {
            if x >= 0.01 {
                return 0.08550479 * log2(max(x + 0.00964052, 1e-6)) + 0.69336945;
            } else if x >= -0.05641088 {
                let d = x + 0.05641088;
                return 47.28711236 * d * d;
            }
            return 0.0;
        }
        case 14u: {
            return select(0.256663 * log(max(x * 0.9892 + 0.0108, 1e-6)) / log(10.0) + 0.584555, 6.025 * x + 0.0929, x <= 0.0078);
        }
        case 15u: {
            return select(8.735631 * x + 0.092864, 0.344676 * log(max(0.555556 * x + 0.009468, 1e-6)) / log(10.0) + 0.790453, x >= 0.00089);
        }
        default: {
            return select(8.799461 * x + 0.092864, 0.245281 * log(max(5.555556 * x + 0.064829, 1e-6)) / log(10.0) + 0.384316, x >= 0.000889);
        }
    }
}

fn cst_bt2390_ratio(lum: f32, src_peak: f32, dst_peak: f32) -> f32 {
    if dst_peak >= src_peak || lum <= 1e-6 {
        return 1.0;
    }
    let nits = lum * 203.0;
    let smax = max(cst_pq_inv(src_peak / 10000.0), 1e-5);
    let e1 = min(cst_pq_inv(nits / 10000.0) / smax, 1.0);
    let max_lum = cst_pq_inv(dst_peak / 10000.0) / smax;
    let ks = 1.5 * max_lum - 0.5;
    var e2 = e1;
    if e1 >= ks {
        let t = (e1 - ks) / max(1.0 - ks, 1e-5);
        let t2 = t * t;
        let t3 = t2 * t;
        e2 = (2.0 * t3 - 3.0 * t2 + 1.0) * ks + (t3 - 2.0 * t2 + t) * (1.0 - ks) + (-2.0 * t3 + 3.0 * t2) * max_lum;
    }
    let mapped_nits = max(cst_pq_eotf(e2 * smax) * 10000.0, 0.0);
    return (mapped_nits / 203.0) / lum;
}

fn cst_compress_ch(v: f32, ach: f32, thr: f32, scale: f32, pwr: f32) -> f32 {
    let dist = (ach - v) / ach;
    if dist <= thr {
        return v;
    }
    let nd = dist - thr;
    let comp = thr + scale * (nd / scale) / pow(1.0 + pow(nd / scale, pwr), 1.0 / pwr);
    return max(ach * (1.0 - comp), 0.0);
}

fn cst_op(c: vec3<f32>) -> vec3<f32> {
    let v = enc(c);
    let in_g = u.i1.x;
    let out_g = u.i1.y;
    let tone_map = u.i1.z;
    let gamut_map = u.i1.w;
    var lin = vec3(cst_decode_ch(in_g, v.x), cst_decode_ch(in_g, v.y), cst_decode_ch(in_g, v.z));
    lin = vec3(dot(u.p0.xyz, lin), dot(u.p1.xyz, lin), dot(u.p2.xyz, lin));
    let out_luma = vec3(u.p0.w, u.p1.w, u.p2.w);

    if tone_map != 0u && u.p3.y < u.p3.x {
        var m = 0.0;
        if tone_map == 1u {
            m = max(max(max(lin.x, lin.y), lin.z), 0.0);
        } else {
            m = max(dot(out_luma, lin), 0.0);
        }
        lin *= cst_bt2390_ratio(m, u.p3.x, u.p3.y);
    }

    if gamut_map == 1u {
        let ach = max(max(lin.x, lin.y), lin.z);
        if ach <= 1e-6 {
            lin = max(lin, vec3(0.0));
        } else {
            let thr = 0.8;
            let lim = 1.25;
            let pwr = 1.2;
            let scale = (lim - thr) / max((1.0 - thr) / pow(max(lim - 1.0, 1e-4) / (lim - thr), -pwr) - 1.0, 1e-5);
            lin = vec3(
                cst_compress_ch(lin.x, ach, thr, scale, pwr),
                cst_compress_ch(lin.y, ach, thr, scale, pwr),
                cst_compress_ch(lin.z, ach, thr, scale, pwr),
            );
        }
    } else if gamut_map == 2u {
        let mn = min(min(lin.x, lin.y), lin.z);
        if mn < 0.0 {
            let y = max(dot(out_luma, lin), 0.0);
            if y <= 1e-6 {
                lin = vec3(0.0);
            } else {
                let k = clamp(y / (y - mn), 0.0, 1.0);
                lin = vec3(y) + (lin - vec3(y)) * k;
            }
        }
    }

    let out_v = vec3(cst_encode_ch(out_g, lin.x), cst_encode_ch(out_g, lin.y), cst_encode_ch(out_g, lin.z));
    return dec(out_v);
}

fn node_sizing_px(p: vec2<i32>) -> vec4<f32> {
    let s = size();
    let w = f32(s.x);
    let h = f32(s.y);
    let cx = w * 0.5;
    let cy = h * 0.5;
    let px = f32(p.x) + 0.5;
    let py = f32(p.y) + 0.5;
    let blanking = u.p1.w;
    if blanking > 0.0 {
        let target_h = min(w / blanking, h);
        let bar = 0.5 * (h - target_h);
        if py < bar || py > h - bar {
            return vec4(0.0, 0.0, 0.0, 1.0);
        }
    }
    let dx = px - cx - u.p0.x * cx;
    let dy = py - cy - u.p0.y * cy;
    let cos_r = u.p0.w;
    let sin_r = u.p1.z;
    let rx = dx * cos_r + dy * sin_r;
    let ry = -dx * sin_r + dy * cos_r;
    let sx_off = rx * u.p0.z * u.p1.x;
    let sy_off = ry * u.p0.z * u.p1.y;
    let sx = cx + select(sx_off, -sx_off, u.i1.x != 0u);
    let sy = cy + select(sy_off, -sy_off, u.i1.y != 0u);
    return sample_bilinear(sx, sy);
}

fn s_curve_wgsl(v: f32, k: f32) -> f32 {
    let x = clamp(v, 0.0, 1.0);
    return x + (x * x * (3.0 - 2.0 * x) - x) * k;
}

fn s_curve3_wgsl(c: vec3<f32>, k: f32) -> vec3<f32> {
    return vec3<f32>(
        s_curve_wgsl(c.x, k),
        s_curve_wgsl(c.y, k),
        s_curve_wgsl(c.z, k),
    );
}

fn apply_look_wgsl(look: u32, c: vec3<f32>) -> vec3<f32> {
    let l = 0.2126 * c.x + 0.7152 * c.y + 0.0722 * c.z;
    switch look {
        case 1u: {
            let shadow = vec3<f32>(0.0, 0.08, 0.1);
            let high = vec3<f32>(0.1, 0.04, -0.06);
            let col = c + shadow * (1.0 - l) + high * l;
            return s_curve3_wgsl(col, 0.35);
        }
        case 2u: {
            let col = vec3<f32>(c.x * 1.06 + 0.02, c.y * 1.0 + 0.01, c.z * 0.9);
            return mix(col, vec3<f32>(l), 0.15) * 0.94 + vec3<f32>(0.04);
        }
        case 3u: {
            let col = vec3<f32>(c.x * 0.9, c.y * 0.98, c.z * 1.1 + 0.02);
            return s_curve3_wgsl(col, 0.2);
        }
        case 4u: {
            let col = mix(c, vec3<f32>(l), 0.55);
            return s_curve3_wgsl(col, 0.6);
        }
        case 5u: {
            let col = mix(c, vec3<f32>(l), 0.25);
            return vec3<f32>(0.08) + col * 0.84;
        }
        case 6u: {
            return s_curve3_wgsl(vec3<f32>(l), 0.3);
        }
        case 7u: {
            let col = vec3<f32>(c.x * 1.1 + 0.03, c.y * 1.02 + 0.01, c.z * 0.82);
            return s_curve3_wgsl(col, 0.15);
        }
        case 8u: {
            let col = vec3<f32>(c.x * 0.75, c.y * 0.85, c.z * 1.15);
            return col * 0.8;
        }
        default: {
            return c;
        }
    }
}

fn lumetri_look_op(c: vec3<f32>) -> vec3<f32> {
    let look = u.i1.x;
    let hdr_mode = u.i1.y;
    var v = gs_encode(c, hdr_mode, u.p0.y, u.p0.z);
    let look_k = u.p0.x;
    let lk = apply_look_wgsl(look, v);
    v = v + (lk - v) * look_k;
    return gs_decode(v, hdr_mode, u.p0.y, u.p0.z);
}

fn lut_at(r: u32, g: u32, b: u32, n: u32) -> vec3<f32> {
    return textureLoad(aux, vec2<i32>(i32(r + g * n), i32(b)), 0).rgb;
}

fn tetra_lut(c: vec3<f32>, n: u32, dmin: vec3<f32>, dmax: vec3<f32>) -> vec3<f32> {
    let m = f32(n - 1u);
    let t = clamp((c - dmin) / (dmax - dmin), vec3(0.0), vec3(1.0)) * m;
    let i = min(vec3<u32>(t), vec3(n - 2u));
    let f = t - vec3<f32>(i);
    let fr = f.x;
    let fg = f.y;
    let fb = f.z;
    let c000 = lut_at(i.x, i.y, i.z, n);
    let c111 = lut_at(i.x + 1u, i.y + 1u, i.z + 1u, n);
    var ca: vec3<f32>;
    var cb: vec3<f32>;
    var w: vec4<f32>;
    if (fr > fg) {
        if (fg > fb) {
            ca = lut_at(i.x + 1u, i.y, i.z, n); cb = lut_at(i.x + 1u, i.y + 1u, i.z, n); w = vec4(1.0 - fr, fr - fg, fg - fb, fb);
        } else if (fr > fb) {
            ca = lut_at(i.x + 1u, i.y, i.z, n); cb = lut_at(i.x + 1u, i.y, i.z + 1u, n); w = vec4(1.0 - fr, fr - fb, fb - fg, fg);
        } else {
            ca = lut_at(i.x, i.y, i.z + 1u, n); cb = lut_at(i.x + 1u, i.y, i.z + 1u, n); w = vec4(1.0 - fb, fb - fr, fr - fg, fg);
        }
    } else if (fb > fg) {
        ca = lut_at(i.x, i.y, i.z + 1u, n); cb = lut_at(i.x, i.y + 1u, i.z + 1u, n); w = vec4(1.0 - fb, fb - fg, fg - fr, fr);
    } else if (fb > fr) {
        ca = lut_at(i.x, i.y + 1u, i.z, n); cb = lut_at(i.x, i.y + 1u, i.z + 1u, n); w = vec4(1.0 - fg, fg - fb, fb - fr, fr);
    } else {
        ca = lut_at(i.x, i.y + 1u, i.z, n); cb = lut_at(i.x + 1u, i.y, i.z, n); w = vec4(1.0 - fg, fg - fr, fr - fb, fb);
    }
    return w.x * c000 + w.y * ca + w.z * cb + w.w * c111;
}

fn lut_3d_op(c: vec3<f32>) -> vec3<f32> {
    let n = u.i1.x;
    let hdr_mode = u.i1.y;
    let dmin = u.p0.xyz;
    let intensity = u.p0.w;
    let dmax = u.p1.xyz;
    let in_c = gs_encode(c, hdr_mode, u.p1.w, u.p2.x);
    let lut_c = tetra_lut(in_c, n, dmin, dmax);
    let blended = in_c + (lut_c - in_c) * intensity;
    return gs_decode(blended, hdr_mode, u.p1.w, u.p2.x);
}

const CURVE_LEN: u32 = 1024u;

fn sample_curve(row: i32, ch: u32, x: f32) -> f32 {
    let p = clamp(x, 0.0, 1.0) * f32(CURVE_LEN - 1u);
    let i = min(u32(p), CURVE_LEN - 1u);
    let j = min(i + 1u, CURVE_LEN - 1u);
    let a = textureLoad(aux, vec2<i32>(i32(i), row), 0)[ch];
    let b = textureLoad(aux, vec2<i32>(i32(j), row), 0)[ch];
    return a + (b - a) * (p - f32(i));
}

fn apply_soft_clip_wgsl(v_in: vec3<f32>, low: f32, high: f32) -> vec3<f32> {
    var v = v_in;
    if low > 1e-5 {
        let kl = clamp(low * 0.35, 1e-5, 0.35);
        let toe = kl * exp(-(kl - v) / kl);
        v = select(v, toe, v < vec3(kl));
    }
    if high > 1e-5 {
        let kh = clamp(high * 0.35, 1e-5, 0.35);
        let s = 1.0 - kh;
        let sh = s + kh * (1.0 - exp(-(v - s) / kh));
        v = select(v, sh, v > vec3(s));
    }
    return v;
}

fn sample_curve_hdr(row: i32, ch: u32, x: f32, hdr: bool) -> f32 {
    if hdr && x > 1.0 {
        return textureLoad(aux, vec2<i32>(i32(CURVE_LEN - 1u), row), 0)[ch] + (x - 1.0);
    }
    return sample_curve(row, ch, x);
}

fn lumetri_curves_op(c: vec3<f32>) -> vec3<f32> {
    let m = u.i1.x;
    let hdr_mode = u.i1.y;
    let is_hdr = hdr_mode != 0u;
    var v = gs_encode(c, hdr_mode, u.p0.z, u.p0.w);
    if (m & 1u) != 0u {
        v = vec3(sample_curve_hdr(0, 0u, v.x, is_hdr), sample_curve_hdr(0, 0u, v.y, is_hdr), sample_curve_hdr(0, 0u, v.z, is_hdr));
    }
    if (m & 2u) != 0u {
        v.x = sample_curve_hdr(0, 1u, v.x, is_hdr);
    }
    if (m & 4u) != 0u {
        v.y = sample_curve_hdr(0, 2u, v.y, is_hdr);
    }
    if (m & 8u) != 0u {
        v.z = sample_curve_hdr(0, 3u, v.z, is_hdr);
    }
    let low_soft = u.p0.x;
    let high_soft = u.p0.y;
    if low_soft > 1e-5 || high_soft > 1e-5 {
        v = apply_soft_clip_wgsl(v, low_soft, high_soft);
    }
    if (m & 0x3F0u) != 0u {
        let uc = clamp(v, vec3(0.0), vec3(1.0));
        var h = rgb_to_hsl(uc);
        let h0 = h.x;
        let s0 = h.y;
        let l0 = h.z;
        if (m & 16u) != 0u {
            h.x = fract_euclid(h.x + (sample_curve(1, 0u, h0) - 0.5));
        }
        var sm = 1.0;
        if (m & 32u) != 0u {
            sm *= sample_curve(1, 1u, h0) * 2.0;
        }
        if (m & 64u) != 0u {
            sm *= sample_curve(1, 2u, l0) * 2.0;
        }
        if (m & 128u) != 0u {
            sm *= sample_curve(1, 3u, s0) * 2.0;
        }
        h.y = clamp(h.y * sm, 0.0, 1.0);
        if (m & 256u) != 0u {
            h.z = clamp(h.z + (sample_curve(2, 0u, h0) - 0.5) * 0.5, 0.0, 1.0);
        }
        if (m & 512u) != 0u {
            h.z = clamp(h.z + (sample_curve(2, 1u, s0) - 0.5) * 0.5, 0.0, 1.0);
        }
        v = hsl_to_rgb(h.x, h.y, h.z);
    }
    return gs_decode(v, hdr_mode, u.p0.z, u.p0.w);
}

fn cs_band_weight(h: f32, center: f32, hw: f32) -> f32 {
    let d0 = abs(h - center);
    let d = min(d0, 1.0 - d0);
    if d >= hw {
        return 0.0;
    }
    return 0.5 + 0.5 * cos(3.141592653589793 * d / hw);
}

fn color_slice_op(c: vec3<f32>) -> vec3<f32> {
    let hdr_mode = u.i1.x;
    var h = rgb_to_hsl(clamp(gs_encode(c, hdr_mode, u.p6.x, u.p6.y), vec3(0.0), vec3(1.0)));
    let gate = smoothstep(0.0, 0.22, h.y);
    if gate <= 1e-5 {
        return c;
    }
    let w0 = cs_band_weight(h.x, 0.0, 1.0 / 6.0) * gate;
    let w1 = cs_band_weight(h.x, 1.0 / 6.0, 1.0 / 6.0) * gate;
    let w2 = cs_band_weight(h.x, 2.0 / 6.0, 1.0 / 6.0) * gate;
    let w3 = cs_band_weight(h.x, 3.0 / 6.0, 1.0 / 6.0) * gate;
    let w4 = cs_band_weight(h.x, 4.0 / 6.0, 1.0 / 6.0) * gate;
    let w5 = cs_band_weight(h.x, 5.0 / 6.0, 1.0 / 6.0) * gate;
    let w6 = cs_band_weight(h.x, 25.0 / 360.0, 32.0 / 360.0) * gate;
    let norm = max(w0 + w1 + w2 + w3 + w4 + w5 + w6, 1.0);
    let sat_d = (w0 * u.p0.x + w1 * u.p0.w + w2 * u.p1.z + w3 * u.p2.y + w4 * u.p3.x + w5 * u.p3.w + w6 * u.p4.z) / norm;
    let den_d = (w0 * u.p0.y + w1 * u.p1.x + w2 * u.p1.w + w3 * u.p2.z + w4 * u.p3.y + w5 * u.p4.x + w6 * u.p4.w) / norm;
    let hue_d = (w0 * u.p0.z + w1 * u.p1.y + w2 * u.p2.x + w3 * u.p2.w + w4 * u.p3.z + w5 * u.p4.y + w6 * u.p5.x) / norm;
    h.x = fract_euclid(h.x + hue_d);
    h.y = clamp(h.y * (1.0 + sat_d), 0.0, 1.0);
    let rgb = hsl_to_rgb(h.x, h.y, h.z);
    let den_scale = clamp(1.0 - den_d * 0.45 * smoothstep(0.0, 0.35, h.y), 0.15, 1.85);
    return gs_decode(rgb * den_scale, hdr_mode, u.p6.x, u.p6.y);
}

const CW_W: u32 = 128u;
const CW_H: u32 = 64u;

fn sample_warper_2d(u_c: f32, v_c: f32) -> vec4<f32> {
    let fx = clamp(u_c, 0.0, 1.0) * f32(CW_W - 1u);
    let fy = clamp(v_c, 0.0, 1.0) * f32(CW_H - 1u);
    let x0 = u32(fx);
    let y0 = u32(fy);
    let x1 = min(x0 + 1u, CW_W - 1u);
    let y1 = min(y0 + 1u, CW_H - 1u);
    let tx = fx - f32(x0);
    let ty = fy - f32(y0);
    let p00 = textureLoad(aux, vec2<i32>(i32(x0), i32(y0)), 0);
    let p10 = textureLoad(aux, vec2<i32>(i32(x1), i32(y0)), 0);
    let p01 = textureLoad(aux, vec2<i32>(i32(x0), i32(y1)), 0);
    let p11 = textureLoad(aux, vec2<i32>(i32(x1), i32(y1)), 0);
    return mix(mix(p00, p10, tx), mix(p01, p11, tx), ty);
}

fn color_warper_op(c: vec3<f32>) -> vec3<f32> {
    let m = u.i1.x;
    let hdr_mode = u.i1.y;
    var h = rgb_to_hsl(clamp(gs_encode(c, hdr_mode, u.p0.x, u.p0.y), vec3(0.0), vec3(1.0)));
    if (m & 1u) != 0u {
        let s = sample_warper_2d(h.x, h.y);
        let s2 = clamp(sqrt(s.x * s.x + s.y * s.y), 0.0, 1.0);
        if s2 > 1e-4 {
            h.x = fract_euclid(atan2(s.y, s.x) / 6.283185307179586);
        }
        h.y = s2;
    }
    if (m & 2u) != 0u {
        let s = sample_warper_2d(h.x, h.z);
        h.y = clamp(h.y * (1.0 + s.z * 1.5), 0.0, 1.0);
        h.z = clamp(h.z + s.w * 0.4, 0.0, 1.0);
    }
    return gs_decode(hsl_to_rgb(h.x, h.y, h.z), hdr_mode, u.p0.x, u.p0.y);
}

fn range_gate_wgsl(val: f32, lo: f32, hi: f32, soft: f32) -> f32 {
    var low_g = 1.0;
    if lo > 0.001 {
        low_g = clamp((val - lo) / soft, 0.0, 1.0);
    }
    var high_g = 1.0;
    if hi < 0.999 {
        high_g = clamp((hi - val) / soft, 0.0, 1.0);
    }
    return min(low_g, high_g);
}

fn hsl_key_px(p: vec2<i32>) -> vec4<f32> {
    let o = ld(p);
    if o.a <= 1e-6 {
        return vec4(0.0, 0.0, 0.0, 1.0);
    }
    let uv = clamp(enc(o.rgb / o.a), vec3(0.0), vec3(1.0));
    let mode = u.i1.x;
    let soft = u.p1.z;
    var m: f32 = 0.0;
    if mode == 1u {
        let r_g = range_gate_wgsl(uv.r, u.p2.y, u.p3.x, u.p3.w);
        let g_g = range_gate_wgsl(uv.g, u.p2.z, u.p3.y, u.p3.w);
        let b_g = range_gate_wgsl(uv.b, u.p2.w, u.p3.z, u.p3.w);
        m = r_g * g_g * b_g;
    } else if mode == 2u {
        let y = luma709(uv);
        m = range_gate_wgsl(y, u.p1.x, u.p1.y, u.p2.x);
    } else if mode == 3u {
        let n_pts = min(u.i1.y, 64u);
        if n_pts > 0u {
            let yp = luma709(uv);
            let cb = uv.b - yp;
            let cr = uv.r - yp;
            var w_pos: f32 = 0.0;
            var w_neg: f32 = 0.0;
            for (var idx = 0u; idx < n_pts; idx++) {
                let s = textureLoad(aux, vec2<i32>(i32(idx), 0), 0);
                let sy = luma709(s.rgb);
                let scb = s.b - sy;
                let scr = s.r - sy;
                let dy = (yp - sy) * 0.45;
                let dcb = cb - scb;
                let dcr = cr - scr;
                let dist = sqrt(dy * dy + dcb * dcb + dcr * dcr);
                let w = 1.0 - clamp((dist - abs(s.w)) / soft, 0.0, 1.0);
                if s.w >= 0.0 {
                    w_pos = max(w_pos, w);
                } else {
                    w_neg = max(w_neg, w);
                }
            }
            m = clamp(w_pos * (1.0 - w_neg), 0.0, 1.0);
        }
    } else {
        let h = rgb_to_hsl(uv);
        let hc = u.p0.x;
        let hr = u.p0.y;
        let smin = u.p0.z;
        let smax = u.p0.w;
        let lmin = u.p1.x;
        let lmax = u.p1.y;
        let sat_soft = u.p1.w;
        let luma_soft = u.p2.x;
        let d0 = abs(h.x - hc);
        let dh = min(d0, 1.0 - d0);
        let mh = 1.0 - clamp((dh - hr * 0.5) / soft, 0.0, 1.0);
        let ms = range_gate_wgsl(h.y, smin, smax, sat_soft);
        let ml = range_gate_wgsl(h.z, lmin, lmax, luma_soft);
        m = mh * ms * ml;
    }
    return vec4(m, 0.0, 0.0, 1.0);
}

fn hsl_morph_px(p: vec2<i32>) -> vec4<f32> {
    let s = size();
    let cur = ld(p);
    let r = clamp(i32(u.i1.x), 1, 16);
    let dilate = u.i1.y != 0u;
    let vertical = u.i1.z != 0u;
    let strength = clamp(u.p0.x, 0.0, 1.0);
    var best = cur.r;
    if !vertical {
        let x0 = max(0, p.x - r);
        let x1 = min(s.x - 1, p.x + r);
        for (var xx = x0; xx <= x1; xx++) {
            let v = ld(vec2(xx, p.y)).r;
            best = select(min(best, v), max(best, v), dilate);
        }
        return vec4(best, cur.r, 0.0, 1.0);
    }
    let y0 = max(0, p.y - r);
    let y1 = min(s.y - 1, p.y + r);
    for (var yy = y0; yy <= y1; yy++) {
        let v = ld(vec2(p.x, yy)).r;
        best = select(min(best, v), max(best, v), dilate);
    }
    let orig_m = cur.g;
    return vec4(orig_m + (best - orig_m) * strength, 0.0, 0.0, 1.0);
}

fn node_key_finish_px(p: vec2<i32>) -> vec4<f32> {
    var m: f32 = 1.0;
    if u.i1.y != 0u {
        m = ld(p).r;
        let clean_b = u.p0.x;
        let clean_w = u.p0.y;
        if clean_b > 1e-4 || clean_w > 1e-4 {
            let lo = clamp(clean_b, 0.0, 0.99) * 0.85;
            let hi = max(lo + 1e-3, 1.0 - clamp(clean_w, 0.0, 0.99) * 0.85);
            m = clamp((m - lo) / (hi - lo), 0.0, 1.0);
        } else {
            m = clamp(m, 0.0, 1.0);
        }
        if u.p0.z > 0.5 {
            m = 1.0 - m;
        }
    }
    if u.i1.x != 0u {
        m *= textureLoad(mask_tex, p, 0).r;
    }
    m = clamp(m * u.p0.w, 0.0, 1.0);
    return vec4(m, 0.0, 0.0, 1.0);
}

fn hsl_median_px(p: vec2<i32>) -> vec4<f32> {
    let s = size();
    let orig_m = ld(p).r;
    let r = clamp(i32(u.i1.x), 1, 6);
    let denoise = clamp(u.p0.x, 0.0, 1.0);
    var win: array<f32, 169>;
    var count: i32 = 0;
    let y0 = max(0, p.y - r);
    let y1 = min(s.y - 1, p.y + r);
    let x0 = max(0, p.x - r);
    let x1 = min(s.x - 1, p.x + r);
    for (var yy = y0; yy <= y1; yy++) {
        for (var xx = x0; xx <= x1; xx++) {
            win[count] = ld(vec2(xx, yy)).r;
            count++;
        }
    }
    if count == 0 {
        return vec4(orig_m, 0.0, 0.0, 1.0);
    }
    let mid_idx = count / 2;
    for (var i = 0; i <= mid_idx; i++) {
        var min_j = i;
        var min_v = win[i];
        for (var j = i + 1; j < count; j++) {
            if win[j] < min_v {
                min_v = win[j];
                min_j = j;
            }
        }
        if min_j != i {
            win[min_j] = win[i];
            win[i] = min_v;
        }
    }
    let med = win[mid_idx];
    return vec4(orig_m + (med - orig_m) * denoise, 0.0, 0.0, 1.0);
}

fn apply_highlight_px(uv: vec3<f32>, m: f32, show_mask: u32) -> vec3<f32> {
    switch show_mask {
        case 1u: {
            let g = rgb_to_hsl(uv).z;
            return vec3(g) + (uv - vec3(g)) * m;
        }
        case 2u: {
            return uv * m;
        }
        case 3u: {
            return vec3(m);
        }
        default: {
            return uv;
        }
    }
}

fn hsl_apply_px(p: vec2<i32>) -> vec4<f32> {
    let full_unmasked = u.i1.y != 0u;
    var o = ld(p);
    var m: f32 = 1.0;
    if !full_unmasked {
        o = textureLoad(aux, p, 0);
        m = ld(p).r;
    }
    let a = o.a;
    if a <= 1e-6 {
        return o;
    }
    let uv = clamp(enc(o.rgb / a), vec3(0.0), vec3(1.0));
    let show_mask = u.i1.x;
    var out_c: vec3<f32>;
    if show_mask > 0u && !full_unmasked {
        out_c = apply_highlight_px(uv, m, show_mask);
    } else {
        let htemp = u.p0.x;
        let htint = u.p0.y;
        let hsat = u.p0.z;
        let hshift = u.p0.w;
        var hh = rgb_to_hsl(uv);
        hh.x = fract_euclid(hh.x + hshift);
        hh.y = clamp(hh.y * hsat, 0.0, 1.0);
        var c2 = hsl_to_rgb(hh.x, hh.y, hh.z);
        c2.x *= 1.0 + 0.25 * htemp;
        c2.z *= 1.0 - 0.25 * htemp;
        c2.y *= 1.0 - 0.2 * htint;
        out_c = uv + (c2 - uv) * m;
    }
    return vec4(dec(out_c) * a, a);
}

fn mask_mix_px(p: vec2<i32>) -> vec4<f32> {
    let cur_px = ld(p);
    let orig_px = textureLoad(aux, p, 0);
    let c = textureLoad(mask_tex, p, 0).r;
    return orig_px + (cur_px - orig_px) * c;
}

fn dag_key_combine_px(p: vec2<i32>) -> vec4<f32> {
    var m: f32 = 1.0;
    if u.i1.x != 0u {
        var qm = ld(p).r;
        let clean_b = u.p0.x;
        let clean_w = u.p0.y;
        if clean_b > 1e-4 || clean_w > 1e-4 {
            let lo = clamp(clean_b, 0.0, 0.99) * 0.85;
            let hi = max(lo + 1e-3, 1.0 - clamp(clean_w, 0.0, 0.99) * 0.85);
            qm = clamp((qm - lo) / (hi - lo), 0.0, 1.0);
        } else {
            qm = clamp(qm, 0.0, 1.0);
        }
        if u.p0.z > 0.5 {
            qm = 1.0 - qm;
        }
        m *= qm;
    }
    if u.i1.y != 0u {
        m *= clamp(textureLoad(mask_tex, p, 0).r, 0.0, 1.0);
    }
    if u.i1.z != 0u {
        var uk = clamp(textureLoad(aux, p, 0).r, 0.0, 1.0);
        if u.i1.w != 0u {
            uk = 1.0 - uk;
        }
        uk = clamp(uk * u.p0.w, 0.0, 1.0);
        m *= uk;
    }
    if u.p1.y > 0.5 {
        m = 1.0 - m;
    }
    m = clamp(m * u.p1.x, 0.0, 1.0);
    return vec4(m, m, m, 1.0);
}

fn dag_parallel_px(p: vec2<i32>) -> vec4<f32> {
    let acc = ld(p);
    let br = textureLoad(aux, p, 0);
    if u.i1.x != 0u {
        let bs = textureLoad(mask_tex, p, 0);
        return vec4(max(acc.rgb + (br.rgb - bs.rgb), vec3(0.0)), acc.a);
    }
    return vec4(acc.rgb + (br.rgb - acc.rgb) * u.p0.x, acc.a);
}

fn dag_blend_ch(b: f32, t: f32, mode: u32) -> f32 {
    let bc = clamp(b, 0.0, 1.0);
    let tc = clamp(t, 0.0, 1.0);
    switch mode {
        case 1u: { return b * t; }
        case 2u: { return 1.0 - (1.0 - bc) * (1.0 - tc); }
        case 3u: { return select(1.0 - 2.0 * (1.0 - bc) * (1.0 - tc), 2.0 * bc * tc, bc < 0.5); }
        case 4u: { return (1.0 - 2.0 * tc) * bc * bc + 2.0 * tc * bc; }
        case 5u: { return select(1.0 - 2.0 * (1.0 - bc) * (1.0 - tc), 2.0 * bc * tc, tc < 0.5); }
        case 6u: { return b + t; }
        case 7u: { return max(b - t, 0.0); }
        case 8u: { return min(b, t); }
        case 9u: { return max(b, t); }
        default: { return t; }
    }
}

fn dag_layer_px(p: vec2<i32>) -> vec4<f32> {
    let bot = ld(p);
    let top = textureLoad(aux, p, 0);
    var k: f32 = 1.0;
    if u.i1.y != 0u {
        k = clamp(textureLoad(mask_tex, p, 0).r, 0.0, 1.0);
        if u.i1.z != 0u {
            k = 1.0 - k;
        }
    }
    k = clamp(k * u.p0.x, 0.0, 1.0);
    let mode = u.i1.x;
    var blended: vec3<f32>;
    if mode == 10u {
        let bh = rgb_to_hsl(clamp(bot.rgb, vec3(0.0), vec3(1.0)));
        let th = rgb_to_hsl(clamp(top.rgb, vec3(0.0), vec3(1.0)));
        blended = hsl_to_rgb(th.x, th.y, bh.z);
    } else if mode == 11u {
        let bh = rgb_to_hsl(clamp(bot.rgb, vec3(0.0), vec3(1.0)));
        let th = rgb_to_hsl(clamp(top.rgb, vec3(0.0), vec3(1.0)));
        blended = hsl_to_rgb(bh.x, bh.y, th.z);
    } else {
        blended = vec3(
            dag_blend_ch(bot.r, top.r, mode),
            dag_blend_ch(bot.g, top.g, mode),
            dag_blend_ch(bot.b, top.b, mode),
        );
    }
    return vec4(bot.rgb + (blended - bot.rgb) * k, bot.a);
}

fn dag_split_px(p: vec2<i32>) -> vec4<f32> {
    let o = ld(p);
    let space = u.i1.x;
    let ch = u.i1.y;
    var v: f32 = 0.0;
    if space == 1u {
        let y = 0.2126 * o.r + 0.7152 * o.g + 0.0722 * o.b;
        if ch == 0u {
            v = y;
        } else if ch == 1u {
            v = ((o.b - y) / 1.8556) + 0.5;
        } else {
            v = ((o.r - y) / 1.5748) + 0.5;
        }
    } else if space == 2u {
        let hsl = rgb_to_hsl(clamp(o.rgb, vec3(0.0), vec3(1.0)));
        v = select(select(hsl.z, hsl.y, ch == 1u), hsl.x, ch == 0u);
    } else {
        v = select(select(o.b, o.g, ch == 1u), o.r, ch == 0u);
    }
    return vec4(v, v, v, o.a);
}

fn dag_combine_px(p: vec2<i32>) -> vec4<f32> {
    let i0 = ld(p);
    let c0 = i0.r;
    let c1 = textureLoad(aux, p, 0).r;
    let c2 = textureLoad(mask_tex, p, 0).r;
    let space = u.i1.x;
    var rgb = vec3(c0, c1, c2);
    if space == 1u {
        let y = c0;
        let cb = c1 - 0.5;
        let cr = c2 - 0.5;
        let r = max(y + 1.5748 * cr, 0.0);
        let b = max(y + 1.8556 * cb, 0.0);
        let g = max((y - 0.2126 * r - 0.0722 * b) / 0.7152, 0.0);
        rgb = vec3(r, g, b);
    } else if space == 2u {
        rgb = hsl_to_rgb(fract_euclid(c0), clamp(c1, 0.0, 1.0), clamp(c2, 0.0, 1.0));
    }
    return vec4(rgb, i0.a);
}

fn node_key_mix_px(p: vec2<i32>) -> vec4<f32> {
    let graded = ld(p);
    let orig = textureLoad(aux, p, 0);
    let show_mask = u.i1.x;
    let has_mask_tex = u.i1.y != 0u;
    var k = u.p0.x;
    if has_mask_tex {
        k *= textureLoad(mask_tex, p, 0).r;
    }
    k = clamp(k, 0.0, 1.0);
    if show_mask > 0u {
        let a = orig.a;
        if a <= 1e-6 {
            return orig;
        }
        let uv = clamp(enc(orig.rgb / a), vec3(0.0), vec3(1.0));
        return vec4(dec(apply_highlight_px(uv, k, show_mask)) * a, a);
    }
    return orig + (graded - orig) * k;
}

// One output pixel of every op but the running-sum box blur.
fn dag_vfx_mask_sample(p: vec2<i32>, mask_kind: u32) -> f32 {
    if mask_kind == 1u {
        return clamp(textureLoad(mask_tex, p, 0).x, 0.0, 1.0);
    }
    let mp = textureLoad(mask_tex, p, 0);
    let raw = select(0.2126 * mp.x + 0.7152 * mp.y + 0.0722 * mp.z, mp.w, mp.w < 0.999);
    return clamp(raw, 0.0, 1.0);
}

fn dag_vfx_apply_settings(
    base: vec4<f32>,
    out_px: vec4<f32>,
    p: vec2<i32>,
    mask_kind: u32,
    ch_bits: u32,
    inv_mask: bool,
    mul_by_mask: bool,
    blend_val: f32,
) -> vec4<f32> {
    var m = 1.0;
    if mask_kind != 0u {
        let raw = dag_vfx_mask_sample(p, mask_kind);
        m = select(raw, 1.0 - raw, inv_mask);
    }
    let k = clamp(blend_val * m, 0.0, 1.0);
    let mul = select(1.0, m, mul_by_mask && mask_kind != 0u);
    var res = base;
    if (ch_bits & 1u) != 0u { res.x = (base.x + (out_px.x - base.x) * k) * mul; }
    if (ch_bits & 2u) != 0u { res.y = (base.y + (out_px.y - base.y) * k) * mul; }
    if (ch_bits & 4u) != 0u { res.z = (base.z + (out_px.z - base.z) * k) * mul; }
    if (ch_bits & 8u) != 0u { res.w = (base.w + (out_px.w - base.w) * k) * mul; }
    return res;
}

fn level_ch_eval(v: f32, ib: f32, iw: f32, g_inv: f32, ob: f32, ow: f32, cb: bool, cw: bool) -> f32 {
    var t = (v - ib) / (iw - ib);
    if cb { t = max(t, 0.0); }
    if cw { t = min(t, 1.0); }
    let g = select(-powf(-t, g_inv), powf(t, g_inv), t >= 0.0);
    return ob + g * (ow - ob);
}

fn levels_full_px(p: vec2<i32>) -> vec4<f32> {
    let o = ld(p);
    let a = o.a;
    let c = select(vec3(0.0), o.rgb / a, a > 1e-6);
    let cm = u.i1.x;
    var e = vec3(
        level_ch_eval(enc(c).x, u.p0.x, u.p0.y, u.p0.z, u.p0.w, u.p1.x, (cm & 1u) != 0u, (cm & 2u) != 0u),
        level_ch_eval(enc(c).y, u.p0.x, u.p0.y, u.p0.z, u.p0.w, u.p1.x, (cm & 1u) != 0u, (cm & 2u) != 0u),
        level_ch_eval(enc(c).z, u.p0.x, u.p0.y, u.p0.z, u.p0.w, u.p1.x, (cm & 1u) != 0u, (cm & 2u) != 0u),
    );
    e.x = level_ch_eval(e.x, u.p1.y, u.p1.z, u.p1.w, u.p2.x, u.p2.y, (cm & 4u) != 0u, (cm & 8u) != 0u);
    e.y = level_ch_eval(e.y, u.p2.z, u.p2.w, u.p3.x, u.p3.y, u.p3.z, (cm & 16u) != 0u, (cm & 32u) != 0u);
    e.z = level_ch_eval(e.z, u.p3.w, u.p4.x, u.p4.y, u.p4.z, u.p4.w, (cm & 64u) != 0u, (cm & 128u) != 0u);
    let na = clamp(level_ch_eval(a, u.p5.x, u.p5.y, u.p5.z, u.p5.w, u.p6.x, (cm & 256u) != 0u, (cm & 512u) != 0u), 0.0, 1.0);
    let out_rgb = dec(e);
    return vec4(out_rgb * na, na);
}

fn glow_sep_ch(op: u32, b: f32, s: f32) -> f32 {
    switch op {
        case 2u: { return b * s; }
        case 3u: { return b + s - b * s; }
        case 4u: { return select(1.0 - 2.0 * (1.0 - b) * (1.0 - s), 2.0 * b * s, b <= 0.5); }
        case 5u: {
            if s <= 0.5 { return b - (1.0 - 2.0 * s) * b * (1.0 - b); }
            let d = select(sqrt(max(b, 0.0)), ((16.0 * b - 12.0) * b + 4.0) * b, b <= 0.25);
            return b + (2.0 * s - 1.0) * (d - b);
        }
        case 6u: { return select(1.0 - 2.0 * (1.0 - s) * (1.0 - b), 2.0 * s * b, s <= 0.5); }
        case 7u: { return select(min(1.0, b / max(1.0 - s, 1e-6)), 1.0, s >= 1.0); }
        case 8u: { return select(1.0 - min(1.0, (1.0 - b) / max(s, 1e-6)), 0.0, s <= 0.0); }
        case 9u: { return min(b, s); }
        case 10u: { return max(b, s); }
        case 11u: { return abs(b - s); }
        case 12u: { return b + s - 2.0 * b * s; }
        default: { return b + s; }
    }
}

fn glow_lum(c: vec3<f32>) -> f32 {
    return 0.2126 * c.x + 0.7152 * c.y + 0.0722 * c.z;
}

fn glow_sat(c: vec3<f32>) -> f32 {
    return max(c.x, max(c.y, c.z)) - min(c.x, min(c.y, c.z));
}

fn glow_clip(c: vec3<f32>) -> vec3<f32> {
    let l = glow_lum(c);
    let n = min(c.x, min(c.y, c.z));
    let x = max(c.x, max(c.y, c.z));
    var r = c;
    if n < 0.0 { r = vec3(l) + (r - vec3(l)) * l / max(l - n, 1e-6); }
    if x > 1.0 { r = vec3(l) + (r - vec3(l)) * (1.0 - l) / max(x - l, 1e-6); }
    return r;
}

fn glow_set_lum(c: vec3<f32>, l: f32) -> vec3<f32> {
    return glow_clip(c + vec3(l - glow_lum(c)));
}

fn glow_set_sat(c: vec3<f32>, s: f32) -> vec3<f32> {
    let mn = min(c.x, min(c.y, c.z));
    let mx = max(c.x, max(c.y, c.z));
    if mx <= mn { return vec3(0.0); }
    return (c - vec3(mn)) * (s / (mx - mn));
}

fn glow_blend_pixel(op: u32, dst: vec4<f32>, src_px: vec4<f32>) -> vec4<f32> {
    let sa = src_px.a;
    let da = dst.a;
    if op == 0u {
        let k = 1.0 - sa;
        return vec4(src_px.rgb + dst.rgb * k, clamp(sa + da * k, 0.0, 1.0));
    }
    if sa <= 0.0 { return dst; }
    if da <= 0.0 { return vec4(src_px.rgb, clamp(sa, 0.0, 1.0)); }
    let cs = clamp(src_px.rgb / sa, vec3(0.0), vec3(1.0));
    let cb = clamp(dst.rgb / da, vec3(0.0), vec3(1.0));
    var b = vec3(0.0);
    if op >= 13u {
        switch op {
            case 13u: { b = glow_set_lum(glow_set_sat(cs, glow_sat(cb)), glow_lum(cb)); }
            case 14u: { b = glow_set_lum(glow_set_sat(cb, glow_sat(cs)), glow_lum(cb)); }
            case 15u: { b = glow_set_lum(cs, glow_lum(cb)); }
            default: { b = glow_set_lum(cb, glow_lum(cs)); }
        }
    } else {
        b = vec3(glow_sep_ch(op, cb.x, cs.x), glow_sep_ch(op, cb.y, cs.y), glow_sep_ch(op, cb.z, cs.z));
    }
    let out_rgb = (1.0 - da) * src_px.rgb + (1.0 - sa) * dst.rgb + sa * da * b;
    return vec4(out_rgb, clamp(sa + da - sa * da, 0.0, 1.0));
}

fn u64_mul(a: vec2<u32>, b: vec2<u32>) -> vec2<u32> {
    let a0 = a.x & 0xFFFFu;
    let a1 = a.x >> 16u;
    let b0 = b.x & 0xFFFFu;
    let b1 = b.x >> 16u;
    let p00 = a0 * b0;
    let p01 = a0 * b1;
    let p10 = a1 * b0;
    let p11 = a1 * b1;
    let mid = (p00 >> 16u) + (p01 & 0xFFFFu) + (p10 & 0xFFFFu);
    let lo = (p00 & 0xFFFFu) | ((mid & 0xFFFFu) << 16u);
    let hi = a.x * b.y + a.y * b.x + p11 + (p01 >> 16u) + (p10 >> 16u) + (mid >> 16u);
    return vec2<u32>(lo, hi);
}

fn u64_shr(a: vec2<u32>, k: u32) -> vec2<u32> {
    if k >= 32u {
        return vec2<u32>(a.y >> (k - 32u), 0u);
    }
    return vec2<u32>((a.x >> k) | (a.y << (32u - k)), a.y >> k);
}

fn u64_from_i32(x: i32) -> vec2<u32> {
    return vec2<u32>(u32(x), select(0u, 0xFFFFFFFFu, x < 0));
}

fn vfx_hash_u(xi: i32, yi: i32, zi: i32, seed: u32) -> vec2<u32> {
    let k0 = vec2<u32>(0x7F4A7C15u, 0x9E3779B9u);
    let k1 = vec2<u32>(0x27D4EB4Fu, 0xC2B2AE3Du);
    let k2 = vec2<u32>(0x9E3779F9u, 0x165667B1u);
    let k3 = vec2<u32>(0x165667C5u, 0x27D4EB2Fu);
    let m1 = vec2<u32>(0x1CE4E5B9u, 0xBF58476Du);
    let m2 = vec2<u32>(0x133111EBu, 0x94D049BBu);
    var h = u64_mul(u64_from_i32(xi), k0) ^ u64_mul(u64_from_i32(yi), k1) ^ u64_mul(u64_from_i32(zi), k2) ^ u64_mul(vec2<u32>(seed, 0u), k3);
    h = h ^ u64_shr(h, 31u);
    h = u64_mul(h, m1);
    h = h ^ u64_shr(h, 29u);
    h = u64_mul(h, m2);
    return h ^ u64_shr(h, 32u);
}

fn vfx_hash01(xi: i32, yi: i32, zi: i32, seed: u32) -> f32 {
    let h = vfx_hash_u(xi, yi, zi, seed);
    return f32(h.y >> 8u) / 16777216.0;
}

fn vfx_fade(t: f32) -> f32 {
    return t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
}

fn vfx_grad3(h: vec2<u32>, x: f32, y: f32, z: f32) -> f32 {
    let m = ((h.y % 12u) * 4u + (h.x % 12u)) % 12u;
    switch m {
        case 0u: { return x + y; }
        case 1u: { return -x + y; }
        case 2u: { return x - y; }
        case 3u: { return -x - y; }
        case 4u: { return x + z; }
        case 5u: { return -x + z; }
        case 6u: { return x - z; }
        case 7u: { return -x - z; }
        case 8u: { return y + z; }
        case 9u: { return -y + z; }
        case 10u: { return y - z; }
        default: { return -y - z; }
    }
}

fn vfx_noise3(x: f32, y: f32, z: f32, seed: u32) -> f32 {
    let fxi = floor(x);
    let fyi = floor(y);
    let fzi = floor(z);
    let xf = x - fxi;
    let yf = y - fyi;
    let zf = z - fzi;
    let xi = i32(fxi);
    let yi = i32(fyi);
    let zi = i32(fzi);
    let u_f = vfx_fade(xf);
    let v_f = vfx_fade(yf);
    let w_f = vfx_fade(zf);
    let g000 = vfx_grad3(vfx_hash_u(xi, yi, zi, seed), xf, yf, zf);
    let g100 = vfx_grad3(vfx_hash_u(xi + 1, yi, zi, seed), xf - 1.0, yf, zf);
    let g010 = vfx_grad3(vfx_hash_u(xi, yi + 1, zi, seed), xf, yf - 1.0, zf);
    let g110 = vfx_grad3(vfx_hash_u(xi + 1, yi + 1, zi, seed), xf - 1.0, yf - 1.0, zf);
    let g001 = vfx_grad3(vfx_hash_u(xi, yi, zi + 1, seed), xf, yf, zf - 1.0);
    let g101 = vfx_grad3(vfx_hash_u(xi + 1, yi, zi + 1, seed), xf - 1.0, yf, zf - 1.0);
    let g011 = vfx_grad3(vfx_hash_u(xi, yi + 1, zi + 1, seed), xf, yf - 1.0, zf - 1.0);
    let g111 = vfx_grad3(vfx_hash_u(xi + 1, yi + 1, zi + 1, seed), xf - 1.0, yf - 1.0, zf - 1.0);
    let x00 = mix(g000, g100, u_f);
    let x10 = mix(g010, g110, u_f);
    let x01 = mix(g001, g101, u_f);
    let x11 = mix(g011, g111, u_f);
    return mix(mix(x00, x10, v_f), mix(x01, x11, v_f), w_f) * 0.9;
}

fn vfx_fbm(x: f32, y: f32, z: f32, octaves: f32, seed: u32) -> f32 {
    let n = clamp(octaves, 1.0, 10.0);
    var sum = 0.0;
    var amp = 1.0;
    var freq = 1.0;
    var norm = 0.0;
    var i: u32 = 0u;
    loop {
        if f32(i) >= n {
            break;
        }
        let k = min(n - f32(i), 1.0);
        sum += vfx_noise3(x * freq, y * freq, z * freq + f32(i) * 17.13, seed + i) * amp * k;
        norm += amp * k;
        amp *= 0.5;
        freq *= 2.0;
        i += 1u;
    }
    return sum / max(norm, 1e-6);
}

fn pixel(op: u32, p: vec2<i32>) -> vec4<f32> {
    let s = size();
    let pc = vec2<f32>(p) + 0.5;
    if op >= OP_BOKEH_DOWN && op <= OP_BOKEH_UP {
        return bokeh(op, p);
    }
    switch op {
        case OP_INVERT_ALPHA: {
            let o = ld(p);
            let a = o.a;
            let na = 1.0 - a;
            // (the CPU's threshold; `na / a` is only used when a > 1e-6)
            var k = 0.0;
            if a > 1e-6 {
                k = na / a;
            }
            let blend = u.p0.x;
            return vec4(o.rgb * k, na * (1.0 - blend) + a * blend);
        }
        case OP_ALPHA_ADJUST: {
            let o = ld(p);
            let c = select(o.rgb / o.a, vec3(0.0), o.a <= 1e-6);
            var a = select(o.a, 1.0, u.i1.x != 0u);
            if u.i1.y != 0u {
                a = 1.0 - a;
            }
            a = clamp(a * u.p0.x, 0.0, 1.0);
            if u.i1.z != 0u {
                return vec4(vec3(srgb_to_linear1(a)), 1.0);
            }
            return vec4(c * a, a);
        }
        case OP_BOX: {
            // one box pass along x (i1.z = 0) or y (1): mean over 2r+1 pixels, clamped to the
            // edge (repeat) or skipping pixels outside, as `effects::box_rows`
            let r = i32(u.i1.x);
            let repeat = u.i1.y != 0u;
            let vertical = u.i1.z != 0u;
            let n = select(s.x, s.y, vertical);
            let x = select(p.x, p.y, vertical);
            var acc = vec4(0.0);
            for (var i = x - r; i <= x + r; i++) {
                if repeat || (i >= 0 && i < n) {
                    let j = clamp(i, 0, n - 1);
                    acc += ld(select(vec2(j, p.y), vec2(p.x, j), vertical));
                }
            }
            return acc * (1.0 / f32(2 * r + 1));
        }
        case OP_DIRECTIONAL: {
            let steps = u.i1.x;
            let dx = u.p0.x; let dy = u.p0.y;
            var acc = vec4(0.0);
            for (var i = 0u; i < steps; i++) {
                let t = f32(i) / f32(steps - 1u) - 0.5;
                acc += sample_clamped(pc.x + dx * t, pc.y + dy * t);
            }
            return acc / f32(steps);
        }
        case OP_UNSHARP: {
            // src: the blurred image, aux: the original. Each colour channel on its own, as
            // `effects::unsharp_boxes`, written as vector math: FXC (DX12 without dxcompiler.dll)
            // aborts on a write to `o[k]` inside a loop ("internal error: compilation aborted
            // unexpectedly"), which took the whole `fx` pipeline down with it.
            let o = textureLoad(aux, p, 0);
            let bq = ld(p);
            let amount = u.p0.x; let th = u.p0.y;
            let d = o.rgb - bq.rgb;
            let sharpened = max(o.rgb + d * amount, vec3(0.0));
            return vec4(select(o.rgb, sharpened, abs(d) >= vec3(th * o.a)), o.a);
        }
        case OP_CROP: {
            let x0 = u.p0.x; let x1 = u.p0.y; let y0 = u.p0.z; let y1 = u.p0.w; let fe = u.p1.x;
            let d = min(min(pc.x - x0, x1 - pc.x), min(pc.y - y0, y1 - pc.y));
            var a: f32;
            if fe > 0.0 {
                a = clamp(d / fe, 0.0, 1.0);
            } else {
                a = clamp(d + 0.5, 0.0, 1.0);
            }
            let o = ld(p);
            return select(o, o * a, a < 1.0);
        }
        case OP_RESAMPLE: {
            // inverse map p0 = (a b c d), p1 = (e f opacity valid); rect i1 = x0 x1 y0 y1; p2.xy = src_size
            if u.p1.w == 0.0 || u32(p.x) < u.i1.x || u32(p.x) >= u.i1.y || u32(p.y) < u.i1.z || u32(p.y) >= u.i1.w {
                return vec4(0.0);
            }
            let src_w = select(f32(s.x), u.p2.x, u.p2.x > 0.0);
            let src_h = select(f32(s.y), u.p2.y, u.p2.y > 0.0);
            let m0 = u.p0; let m1 = u.p1;
            let uu = m0.x * pc.x + m0.z * pc.y + m1.x;
            let vv = m0.y * pc.x + m0.w * pc.y + m1.y;
            if uu < -1.0 || vv < -1.0 || uu > src_w + 1.0 || vv > src_h + 1.0 {
                return vec4(0.0);
            }
            return sample_bilinear_in(uu, vv, vec2<i32>(i32(src_w), i32(src_h))) * m1.z;
        }
        case OP_DOWNSAMPLE_2X: {
            let dst_w = max(u.i1.x / 2u, 1u);
            let dst_h = max(u.i1.y / 2u, 1u);
            if u32(p.x) >= dst_w || u32(p.y) >= dst_h {
                return vec4(0.0);
            }
            let sx = i32(p.x) * 2;
            let sy = i32(p.y) * 2;
            let mw = max(i32(u.i1.x) - 1, 0);
            let mh = max(i32(u.i1.y) - 1, 0);
            let a = ld(vec2(min(sx, mw), min(sy, mh)));
            let b = ld(vec2(min(sx + 1, mw), min(sy, mh)));
            let c = ld(vec2(min(sx, mw), min(sy + 1, mh)));
            let d = ld(vec2(min(sx + 1, mw), min(sy + 1, mh)));
            return (a + b + c + d) * 0.25;
        }
        case OP_HFLIP: {
            return ld(vec2(s.x - 1 - p.x, p.y));
        }
        case OP_VFLIP: {
            return ld(vec2(p.x, s.y - 1 - p.y));
        }
        case OP_MIRROR: {
            let c = u.p0.xy; let nrm = u.p0.zw;
            let d = (pc.x - c.x) * nrm.x + (pc.y - c.y) * nrm.y;
            if d > 0.0 {
                return sample_bilinear(pc.x - 2.0 * d * nrm.x, pc.y - 2.0 * d * nrm.y);
            }
            return ld(p);
        }
        case OP_OFFSET: {
            let w = f32(s.x); let h = f32(s.y);
            // dx, dy in 0..w / 0..h, so the shifted coordinate is within (-w, w + 0.5)
            var uu = pc.x - u.p0.x;
            var vv = pc.y - u.p0.y;
            if uu < 0.0 { uu += w; }
            if uu >= w { uu -= w; }
            if vv < 0.0 { vv += h; }
            if vv >= h { vv -= h; }
            let q = sample_clamped(uu, vv);
            let o = ld(p);
            return q + (o - q) * u.p0.z;
        }
        case OP_VIGNETTE: {
            let o = ld(p);
            let a = o.a;
            if a <= 1e-6 {
                return o;
            }
            let amt = u.p0.x;
            if abs(amt) < 1e-5 {
                return o;
            }
            let mid = u.p0.y;
            let round = u.p0.z;
            let feather = u.p0.w;
            let tgt = u.p1.xyz;
            let w = f32(s.x);
            let h = f32(s.y);
            let aspect = w / h;
            var nx = pc.x / w * 2.0 - 1.0;
            let ny = pc.y / h * 2.0 - 1.0;
            if round > 0.0 {
                nx *= 1.0 + (aspect - 1.0) * round;
            }
            let p_exp = select(2.0, 2.0 + (-round) * 6.0, round < 0.0);
            let d = powf(powf(abs(nx), p_exp) + powf(abs(ny), p_exp), 1.0 / p_exp) / powf(2.0, 1.0 / p_exp);
            let edge = smoothstep_fx(mid - feather * 0.5, mid + feather * 0.5, d);
            let c = o.rgb / a;
            let ec = enc(c);
            let res = dec(ec + (tgt - ec) * (edge * abs(amt)));
            return vec4(res * a, a);
        }
        case OP_VIDEO_LIMITER: {
            let o = ld(p);
            let a = o.a;
            if a <= 1e-6 {
                return o;
            }
            let c = o.rgb / a;
            let v = vec3(linear_to_enc_limiter(c.x), linear_to_enc_limiter(c.y), linear_to_enc_limiter(c.z));
            let max_val = u.p0.x;
            let comp = u.p0.y;
            let axis = u.i1.x;
            let warn = u.i1.y != 0u;
            let wc = u.p0.zw;
            let wc_b = u.p1.x;
            let warning_col = vec3(wc.x, wc.y, wc_b);
            let out_enc = limit_video(v, max_val, comp, axis);
            let diff = abs(v - out_enc);
            if warn && (diff.x > 1e-4 || diff.y > 1e-4 || diff.z > 1e-4) {
                return vec4(warning_col * a, a);
            }
            let res = vec3(enc_to_linear_limiter(out_enc.x), enc_to_linear_limiter(out_enc.y), enc_to_linear_limiter(out_enc.z));
            return vec4(res * a, a);
        }
        case OP_LUMETRI: {
            let o = ld(p);
            let a = o.a;
            if a <= 1e-6 {
                return o;
            }
            let c = o.rgb / a;
            let res = lumetri_op(c, p);
            return vec4(res * a, a);
        }
        case OP_COLOR_WHEELS: {
            let o = ld(p);
            let a = o.a;
            if a <= 1e-6 {
                return o;
            }
            let c = o.rgb / a;
            let res = color_wheels_op(c);
            return vec4(res * a, a);
        }
        case OP_LOG_WHEELS: {
            let o = ld(p);
            let a = o.a;
            if a <= 1e-6 {
                return o;
            }
            let res = log_wheels_op(o.rgb / a);
            return vec4(res * a, a);
        }
        case OP_HDR_WHEELS: {
            let o = ld(p);
            let a = o.a;
            if a <= 1e-6 {
                return o;
            }
            let res = hdr_wheels_op(o.rgb / a);
            return vec4(res * a, a);
        }
        case OP_RGB_MIXER: {
            let o = ld(p);
            let a = o.a;
            if a <= 1e-6 {
                return o;
            }
            let res = rgb_mixer_op(o.rgb / a);
            return vec4(res * a, a);
        }
        case OP_CST: {
            let o = ld(p);
            let a = o.a;
            if a <= 1e-6 {
                return o;
            }
            let res = cst_op(o.rgb / a);
            return vec4(res * a, a);
        }
        case OP_NODE_SIZING: {
            return node_sizing_px(p);
        }
        case OP_LUMA_KEY: {
            let o = ld(p);
            if o.a <= 0.0 {
                return o;
            }
            var l = linear_to_srgb1(max(luma709(o.rgb / o.a), 0.0));
            if u.i1.x != 0u {
                l = 1.0 - l;
            }
            let th = u.p0.x;
            let cut = u.p0.y;
            var a = 1.0;
            if l <= cut {
                a = 0.0;
            } else if l < max(th, cut + 1e-3) {
                a = (l - cut) / max(th - cut, 1e-3);
            }
            return o * a;
        }
        case OP_COLOR_KEY: {
            let o = ld(p);
            if o.a <= 0.0 {
                return o;
            }
            let c = enc(o.rgb / o.a);
            let y = luma709(c);
            let cb = (c.z - y) / 1.8556;
            let cr = (c.x - y) / 1.5748;
            let kycc = u.p0.xyz;
            let tol = u.p0.w;
            let soft = max(u.p1.x, 1e-6);
            let d = sqrt((cb - kycc.y) * (cb - kycc.y) + (cr - kycc.z) * (cr - kycc.z)) + abs(y - kycc.x) * 0.15;
            let alpha = clamp((d - tol) / soft, 0.0, 1.0);
            let a = o.a * alpha;
            return vec4(dec(c) * a, a);
        }
        case OP_CORNER_PIN: {
            let denom = u.p1.z * pc.x + u.p1.w * pc.y + u.p2.x;
            if abs(denom) < 1e-12 {
                return vec4(0.0);
            }
            let uu = (u.p0.x * pc.x + u.p0.y * pc.y + u.p0.z) / denom;
            let vv = (u.p0.w * pc.x + u.p1.x * pc.y + u.p1.y) / denom;
            if uu < -1e-3 || vv < -1e-3 || uu > 1.0 + 1e-3 || vv > 1.0 + 1e-3 {
                return vec4(0.0);
            }
            return sample_bilinear(uu * u.p2.y, vv * u.p2.z);
        }
        case OP_MOSAIC: {
            let bw = u.p0.x;
            let bh = u.p0.y;
            let soft = u.p0.z;
            let nx = i32(u.i1.x);
            let ny = i32(u.i1.y);
            let ti = min(i32(f32(p.x) / bw), nx - 1);
            let tj = min(i32(f32(p.y) / bh), ny - 1);
            let sharp = sample_clamped((f32(ti) + 0.5) * bw, (f32(tj) + 0.5) * bh);
            if soft <= 0.0 {
                return sharp;
            }
            let uu = (f32(p.x) + 0.5) / bw;
            let vv = (f32(p.y) + 0.5) / bh;
            let fx = clamp(uu - 0.5, 0.0, f32(nx - 1));
            let fy = clamp(vv - 0.5, 0.0, f32(ny - 1));
            let x0 = i32(floor(fx));
            let y0 = i32(floor(fy));
            let x1 = min(x0 + 1, nx - 1);
            let y1 = min(y0 + 1, ny - 1);
            let tx = fx - f32(x0);
            let ty = fy - f32(y0);
            let a = sample_clamped((f32(x0) + 0.5) * bw, (f32(y0) + 0.5) * bh);
            let b = sample_clamped((f32(x1) + 0.5) * bw, (f32(y0) + 0.5) * bh);
            let c = sample_clamped((f32(x0) + 0.5) * bw, (f32(y1) + 0.5) * bh);
            let d = sample_clamped((f32(x1) + 0.5) * bw, (f32(y1) + 0.5) * bh);
            let sm = mix(mix(a, b, tx), mix(c, d, tx), ty);
            return mix(sharp, sm, soft);
        }
        case OP_TWIRL: {
            let c = u.p0.xy;
            let ang = u.p0.z;
            let rad = u.p0.w;
            let dxy = pc - c;
            let d = length(dxy);
            if d >= rad {
                return ld(p);
            }
            let k = 1.0 - d / rad;
            let a = ang * k * k;
            let s = sin(a);
            let co = cos(a);
            return sample_bilinear(c.x + dxy.x * co - dxy.y * s, c.y + dxy.x * s + dxy.y * co);
        }
        case OP_WAVE_WARP: {
            let hgt = u.p0.x;
            let wid = u.p0.y;
            let ux = u.p0.z;
            let uy = u.p0.w;
            let phase = u.p1.x;
            let along = pc.x * ux + pc.y * uy;
            let off = hgt * sin(along / wid * 6.283185307 - phase);
            return sample_bilinear(pc.x - uy * off, pc.y + ux * off);
        }
        case OP_LENS_DISTORTION: {
            let k = u.p0.x;
            let c = u.p0.yz;
            let norm = u.p0.w;
            let dxy = (pc - c) / norm;
            let r2 = dot(dxy, dxy);
            let sc = 1.0 - k * r2;
            return sample_bilinear(c.x + dxy.x * sc * norm, c.y + dxy.y * sc * norm);
        }
        case OP_SPHERIZE: {
            let c = u.p0.xy;
            let r = u.p0.z;
            let dxy = pc - c;
            let d = length(dxy);
            if d >= r || d < 1e-9 {
                return ld(p);
            }
            let n = d / r;
            let k = 1.0 - 0.5 * sqrt(1.0 - n * n);
            return sample_bilinear(c.x + dxy.x * k, c.y + dxy.y * k);
        }
        case OP_MOTION_RESAMPLE: {
            let mask = u.i1.x;
            let mode = u.i1.y;
            if mode == 0u {
                var acc = vec4<f32>(0.0);
                if (mask & 1u) != 0u {
                    acc += sample_affine(u.p0.x, u.p0.y, u.p0.z, u.p0.w, u.p1.x, u.p1.y, pc, s);
                }
                if (mask & 2u) != 0u {
                    acc += sample_affine(u.p1.z, u.p1.w, u.p2.x, u.p2.y, u.p2.z, u.p2.w, pc, s);
                }
                if (mask & 4u) != 0u {
                    acc += sample_affine(u.p3.x, u.p3.y, u.p3.z, u.p3.w, u.p4.x, u.p4.y, pc, s);
                }
                if (mask & 8u) != 0u {
                    acc += sample_affine(u.p4.z, u.p4.w, u.p5.x, u.p5.y, u.p5.z, u.p5.w, pc, s);
                }
                if (mask & 16u) != 0u {
                    acc += sample_affine(u.p6.x, u.p6.y, u.p6.z, u.p6.w, u.p7.x, u.p7.y, pc, s);
                }
                return acc * 0.2;
            }
            var acc = vec4<f32>(0.0);
            if (mask & 1u) != 0u {
                acc += sample_affine(u.p0.x, u.p0.y, u.p0.z, u.p0.w, u.p1.x, u.p1.y, pc, s) * u.p6.x;
            }
            if (mask & 2u) != 0u {
                acc += sample_affine(u.p1.z, u.p1.w, u.p2.x, u.p2.y, u.p2.z, u.p2.w, pc, s) * u.p6.y;
            }
            if (mask & 4u) != 0u {
                acc += sample_affine(u.p3.x, u.p3.y, u.p3.z, u.p3.w, u.p4.x, u.p4.y, pc, s) * u.p6.z;
            }
            if (mask & 8u) != 0u {
                acc += sample_affine(u.p4.z, u.p4.w, u.p5.x, u.p5.y, u.p5.z, u.p5.w, pc, s) * u.p6.w;
            }
            let part = acc * (1.0 / 7.0);
            if mode == 2u {
                return textureLoad(mask_tex, p, 0) + part;
            }
            return part;
        }
        case OP_RGB_SPLIT: {
            let amt = u.p0.x;
            if abs(amt) < 1e-3 {
                return ld(p);
            }
            var ox = u.p0.y * amt;
            var oy = u.p0.z * amt;
            if u.i1.x != 0u {
                let maxd = u.p1.z;
                ox = (pc.x - u.p1.x) / maxd * amt;
                oy = (pc.y - u.p1.y) / maxd * amt;
            }
            let r = sample_bilinear(pc.x - ox, pc.y - oy);
            let g = ld(p);
            let b = sample_bilinear(pc.x + ox, pc.y + oy);
            let o = vec4<f32>(r.r, g.g, b.b, max(r.a, max(g.a, b.a)));
            return o + (g - o) * u.p0.w;
        }
        case OP_LENS_FLARE: {
            let c = u.p0.xy;
            let sc = u.p0.z;
            let core_k = u.p0.w;
            let tint_k = u.p1.xyz;
            let lens = u.i1.x;
            let ghosts = u.i1.y;
            let d = length(pc - c) / sc;
            let core = 0.35 * exp(-d * core_k) + 0.08 * exp(-d * 3.0);
            var add = vec3<f32>(core);
            if lens == 1u || lens == 2u {
                let ring = max(1.0 - abs((d - 0.12) / 0.012), 0.0) * 0.08;
                add += vec3<f32>(0.6, 0.8, 1.0) * ring;
            }
            if lens == 3u {
                let st = exp(-(abs(pc.y - c.y) / sc) * 160.0) * exp(-(abs(pc.x - c.x) / sc) * 2.0) * 0.5;
                add += vec3<f32>(0.5, 0.7, 1.0) * st;
            }
            let mid = vec2<f32>(f32(s.x), f32(s.y)) * 0.5;
            for (var i = 0u; i < ghosts; i += 1u) {
                let tr = ghost_tr_at(i);
                let gpos = c + (mid - c) * (2.0 * tr.x);
                let dd = length(pc - gpos) / sc;
                var gf = max(1.0 - abs((dd - tr.y) / 0.01), 0.0) * 0.12;
                if dd < tr.y {
                    gf += 0.05;
                }
                add += ghost_hue(i) * gf;
            }
            let light = add * tint_k;
            let m = clamp(max(light.r, max(light.g, light.b)), 0.0, 1.0);
            let cur = ld(p);
            return vec4<f32>(cur.rgb + light, cur.a + (1.0 - cur.a) * m);
        }
        case OP_MAGNIFY: {
            let c = u.p0.xy;
            let mag = u.p0.z;
            let r = u.p0.w;
            let fe = u.p1.x;
            let op = u.p1.y;
            let sq = u.i1.x != 0u;
            let mode = u.i1.y;
            let dxy = pc - c;
            let d = select(length(dxy), max(abs(dxy.x), abs(dxy.y)), sq);
            let raw_k = select(clamp(r - d + 0.5, 0.0, 1.0), clamp((r - d) / fe, 0.0, 1.0), fe > 0.0);
            let k = raw_k * op;
            let cur = ld(p);
            if k <= 0.0 {
                return cur;
            }
            let sc_px = sample_bilinear(c.x + dxy.x / mag, c.y + dxy.y / mag);
            let base_rgb = select(vec3<f32>(0.0), cur.rgb / cur.a, cur.a > 1e-7);
            let sc_rgb = select(vec3<f32>(0.0), sc_px.rgb / sc_px.a, sc_px.a > 1e-7);
            let mixed = vec3<f32>(
                blend_simple_ch(mode, base_rgb.r, sc_rgb.r),
                blend_simple_ch(mode, base_rgb.g, sc_rgb.g),
                blend_simple_ch(mode, base_rgb.b, sc_rgb.b),
            );
            let out_px = vec4<f32>(mixed * sc_px.a, sc_px.a);
            return cur + (out_px - cur) * k;
        }
        case OP_ROUNDED_CROP: {
            let l = u.p0.x;
            let t = u.p0.y;
            let r = u.p0.z;
            let b = u.p0.w;
            let rad = u.p1.x;
            let fe = u.p1.y;
            let border = u.p1.z;
            let bc = u.p2.xyz;
            let cx = (l + r) * 0.5;
            let cy = (t + b) * 0.5;
            let hw = (r - l) * 0.5 - rad;
            let hh = (b - t) * 0.5 - rad;
            let qx = abs(pc.x - cx) - hw;
            let qy = abs(pc.y - cy) - hh;
            let d = length(vec2<f32>(max(qx, 0.0), max(qy, 0.0))) + min(max(qx, qy), 0.0) - rad;
            var px = ld(p);
            if border > 0.0 {
                let k = clamp(0.5 - d, 0.0, 1.0) - clamp(0.5 - d - border, 0.0, 1.0);
                if k > 0.0 {
                    let src_b = vec4<f32>(bc * k, k);
                    px = src_b + px * (1.0 - k);
                }
            }
            let a = select(clamp(0.5 - d, 0.0, 1.0), clamp(-d / fe, 0.0, 1.0), fe > 0.0);
            return select(px, px * a, a < 1.0);
        }
        case OP_CLONE: {
            let cols = u.i1.x;
            let rows = u.i1.y;
            let mirror = u.i1.z != 0u;
            let gap = u.p0.x;
            let tw = u.p0.y;
            let th = u.p0.z;
            let sc = u.p0.w;
            let fw = f32(s.x);
            let fh = f32(s.y);
            let ci = min(u32(max(floor(pc.x / (tw + gap)), 0.0)), cols - 1u);
            let ri = min(u32(max(floor(pc.y / (th + gap)), 0.0)), rows - 1u);
            let ox = f32(ci) * (tw + gap) + (tw - fw * sc) * 0.5;
            let oy = f32(ri) * (th + gap) + (th - fh * sc) * 0.5;
            var uu = (pc.x - ox) / sc;
            let vv = (pc.y - oy) / sc;
            if mirror && ((ci + ri) & 1u) == 1u {
                uu = fw - uu;
            }
            if uu < 0.0 || vv < 0.0 || uu > fw || vv > fh {
                return vec4<f32>(0.0);
            }
            return sample_bilinear(uu, vv);
        }
        case OP_SHADOW_PREP: {
            let dx = u.p0.x;
            let dy = u.p0.y;
            let op = u.p0.z;
            let lc = u.p1.xyz;
            let a = sample_bilinear(pc.x - dx, pc.y - dy).a * op;
            return vec4(lc * a, a);
        }
        case OP_SHADOW_OVER: {
            let orig = textureLoad(aux, p, 0);
            let sh = ld(p);
            return orig + sh * (1.0 - orig.a);
        }
        case OP_BASIC_3D: {
            let px = pc.x - f32(s.x) * 0.5;
            let py = pc.y - f32(s.y) * 0.5;
            let dir = vec3(px, py, u.p0.w);
            let denom = dot(u.p0.xyz, dir);
            if abs(denom) < 1e-9 {
                return vec4(0.0);
            }
            let tt = u.p2.w / denom;
            if tt <= 0.0 {
                return vec4(0.0);
            }
            let hit = vec3(dir.x * tt, dir.y * tt, dir.z * tt - u.p1.w);
            let su = dot(hit, u.p1.xyz) + f32(s.x) * 0.5;
            let sv = dot(hit, u.p2.xyz) + f32(s.y) * 0.5;
            return sample_bilinear(su, sv);
        }
        case OP_NOISE: {
            let o = ld(p);
            let a = o.a;
            if a <= 0.0 {
                return o;
            }
            let amt = u.p0.x;
            let grain = u.p0.y;
            let colored = u.i1.x != 0u;
            let clip_en = u.i1.y != 0u;
            let seed = u.i1.z;
            let gx = u32(pc.x / grain);
            let gy = u32(pc.y / grain);
            let n0 = fx_hash3_u32(gx, gy, seed) - 0.5;
            var ns = vec3(n0);
            if colored {
                ns = vec3(n0, fx_hash3_u32(gx, gy, seed + 7777u) - 0.5, fx_hash3_u32(gx, gy, seed + 99991u) - 0.5);
            }
            let c = enc(o.rgb / a);
            var out_c = c + ns * amt;
            if clip_en {
                out_c = clamp(out_c, vec3(0.0), vec3(1.0));
            }
            return vec4(dec(out_c) * a, a);
        }
        case OP_ULTRA_KEY_MATTE: {
            let o = ld(p);
            if o.a <= 1e-6 {
                return vec4(0.0, 0.0, 0.0, 1.0);
            }
            let v = enc(o.rgb / o.a);
            let y_l = luma709(v);
            let y_cb = (v.z - y_l) / 1.8556;
            let y_cr = (v.x - y_l) / 1.5748;
            let k = u.p0.xyz;
            let kmag2 = u.p0.w;
            let hl = u.p1.x;
            let sh = u.p1.y;
            let tol = u.p1.z;
            let ped = u.p1.w;
            let gain = u.p2.x;
            let proj = (y_cb * k.y + y_cr * k.z) / kmag2;
            let dc = y_cb - proj * k.y;
            let dr = y_cr - proj * k.z;
            let perp = sqrt(dc * dc + dr * dr) / sqrt(kmag2);
            let keyness = clamp(proj, 0.0, 1.5) * (1.0 - smoothstep_fx(0.0, tol, perp));
            var m = clamp(1.0 - keyness * gain, 0.0, 1.0);
            m += max(y_l - k.x, 0.0) * hl * 2.0 * min(keyness, 1.0);
            m += max(k.x - y_l, 0.0) * sh * 2.0 * min(keyness, 1.0);
            let a = clamp((clamp(m, 0.0, 1.0) - ped) / (1.0 - ped), 0.0, 1.0);
            return vec4(a, a, a, 1.0);
        }
        case OP_ULTRA_KEY_CHOKE: {
            let raw = textureLoad(mask_tex, p, 0).x;
            let bb = ld(p).x;
            let c = u.p0.x;
            let choked = clamp((bb - c) / (1.0 - c), 0.0, 1.0);
            let a = min(raw, choked);
            return vec4(a, a, a, 1.0);
        }
        case OP_ULTRA_KEY_APPLY: {
            let orig = textureLoad(aux, p, 0);
            let src_a = orig.a;
            var a = ld(p).x;
            let contrast = u.p0.x;
            let mid = u.p0.y;
            if contrast > 0.0 {
                let g = 1.0 + contrast * 4.0;
                a = clamp((a - mid) * g + mid, 0.0, 1.0);
            }
            let spill = u.p0.z;
            let desat = u.p0.w;
            let range = u.p1.x;
            let sluma = u.p1.y;
            let cc_s = u.p1.z;
            let cc_h = u.p1.w;
            let cc_l = u.p2.x;
            let out_mode = u.i1.x;
            let dom = u.i1.y;
            let cc = u.i1.z != 0u;
            let straight = select(vec3(0.0), orig.rgb / src_a, src_a > 1e-6);
            var v = enc(straight);
            let vo = select(select(v.xy, v.xz, dom == 1u), v.yz, dom == 0u);
            let vd = select(select(v.z, v.y, dom == 1u), v.x, dom == 0u);
            let limit = max(vo.x, vo.y) * (1.0 - range) + (vo.x + vo.y) * 0.5 * range;
            let excess = max(vd - limit, 0.0);
            if excess > 0.0 && spill > 0.0 {
                let l0 = luma709(v);
                if dom == 0u { v.x -= excess * spill; } else if dom == 1u { v.y -= excess * spill; } else { v.z -= excess * spill; }
                let l1 = luma709(v);
                let lm = luma709(v);
                v = lm + (v - lm) * (1.0 - desat * min(excess * 4.0, 1.0));
                v += (l0 - l1) * sluma;
            }
            if cc {
                var h = rgb_to_hsl(clamp(v, vec3(0.0), vec3(1.0)));
                h.x = h.x + cc_h - floor(h.x + cc_h);
                h.y = clamp(h.y * cc_s, 0.0, 1.0);
                h.z = clamp(h.z * cc_l, 0.0, 1.0);
                v = hsl_to_rgb(h.x, h.y, h.z);
            }
            let l = dec(v);
            if out_mode == 1u {
                let g = srgb_to_linear1(a);
                return vec4(g * src_a, g * src_a, g * src_a, src_a);
            }
            if out_mode == 2u {
                return vec4(l * src_a, src_a);
            }
            let na = a * src_a;
            return vec4(l * na, na);
        }
        case OP_LUMETRI_LOOK: {
            let o = ld(p);
            let a = o.a;
            if a <= 1e-6 {
                return o;
            }
            let c = o.rgb / a;
            let res = lumetri_look_op(c);
            return vec4(res * a, a);
        }
        case OP_LUT_3D: {
            let o = ld(p);
            let a = o.a;
            if a <= 1e-6 {
                return o;
            }
            let c = o.rgb / a;
            let res = lut_3d_op(c);
            return vec4(res * a, a);
        }
        case OP_LUMETRI_CURVES: {
            let o = ld(p);
            let a = o.a;
            if a <= 1e-6 {
                return o;
            }
            let c = o.rgb / a;
            let res = lumetri_curves_op(c);
            return vec4(res * a, a);
        }
        case OP_HSL_KEY: {
            return hsl_key_px(p);
        }
        case OP_HSL_MEDIAN: {
            return hsl_median_px(p);
        }
        case OP_HSL_APPLY: {
            return hsl_apply_px(p);
        }
        case OP_MASK_MIX: {
            return mask_mix_px(p);
        }
        case OP_OPACITY_MASK: {
            return ld(p) * textureLoad(mask_tex, p, 0).x;
        }
        case OP_ADJUST_MIX: {
            let orig = textureLoad(aux, p, 0);
            let adj = ld(p);
            var k = u.p0.x;
            if u.i1.x != 0u {
                k *= textureLoad(mask_tex, p, 0).x;
            }
            return orig + (adj - orig) * k;
        }
        case OP_DAG_MASK_WHITE: {
            let c = clamp(textureLoad(mask_tex, p, 0).x, 0.0, 1.0);
            return vec4(c, c, c, c);
        }
        case OP_DAG_ZERO: {
            return vec4(0.0);
        }
        case OP_DAG_SETTINGS: {
            let base = textureLoad(aux, p, 0);
            let out_px = ld(p);
            return dag_vfx_apply_settings(base, out_px, p, u.i1.x, u.i1.y, u.i1.z != 0u, u.i1.w != 0u, u.p0.x);
        }
        case OP_DAG_MERGE: {
            let bg = textureLoad(aux, p, 0);
            let fg = ld(p);
            let ad = clamp(bg.a, 0.0, 1.0);
            let asrc = clamp(fg.a, 0.0, 1.0);
            let bg_s = select(vec3(0.0), bg.rgb / ad, ad > 1e-7);
            let fg_s = select(vec3(0.0), fg.rgb / asrc, asrc > 1e-7);
            let mode = u.i1.y;
            var blended: vec3<f32>;
            if mode == 0u {
                blended = fg_s;
            } else if mode == 10u {
                let bh = rgb_to_hsl(clamp(bg_s, vec3(0.0), vec3(1.0)));
                let th = rgb_to_hsl(clamp(fg_s, vec3(0.0), vec3(1.0)));
                blended = hsl_to_rgb(th.x, th.y, bh.z);
            } else if mode == 11u {
                let bh = rgb_to_hsl(clamp(bg_s, vec3(0.0), vec3(1.0)));
                let th = rgb_to_hsl(clamp(fg_s, vec3(0.0), vec3(1.0)));
                blended = hsl_to_rgb(bh.x, bh.y, th.z);
            } else {
                blended = vec3(
                    dag_blend_ch(bg_s.x, fg_s.x, mode),
                    dag_blend_ch(bg_s.y, fg_s.y, mode),
                    dag_blend_ch(bg_s.z, fg_s.z, mode),
                );
            }
            var out_a = asrc + ad * (1.0 - asrc);
            var w_overlap = asrc * ad;
            var w_fg = asrc * (1.0 - ad);
            var w_bg = ad * (1.0 - asrc);
            switch u.i1.z {
                case 1u: { out_a = asrc * ad; w_overlap = asrc * ad; w_fg = 0.0; w_bg = 0.0; }
                case 2u: { out_a = asrc * (1.0 - ad); w_overlap = 0.0; w_fg = asrc * (1.0 - ad); w_bg = 0.0; }
                case 3u: { out_a = ad; w_overlap = asrc * ad; w_fg = 0.0; w_bg = ad * (1.0 - asrc); }
                case 4u: { out_a = asrc * (1.0 - ad) + ad * (1.0 - asrc); w_overlap = 0.0; w_fg = asrc * (1.0 - ad); w_bg = ad * (1.0 - asrc); }
                default: {}
            }
            let merged = vec4(w_overlap * blended + w_fg * fg_s + w_bg * bg_s, clamp(out_a, 0.0, 1.0));
            let flags = u.i1.w;
            return dag_vfx_apply_settings(bg, merged, p, u.i1.x, flags & 15u, (flags & 16u) != 0u, (flags & 32u) != 0u, u.p0.x);
        }
        case OP_EC_GLOW_EXTRACT: {
            let px = ld(p);
            let a = px.a;
            if a <= 1e-6 {
                return vec4(0.0);
            }
            let alpha_based = u.i1.x != 0u;
            let use_colors = u.i1.y != 0u;
            let looping = u.i1.z;
            let thr = u.p0.x;
            let l = select(0.2126 * (px.r / a) + 0.7152 * (px.g / a) + 0.0722 * (px.b / a), a, alpha_based);
            let d = max(1.0 - thr, 1e-3);
            let k = clamp((l - thr) / d, 0.0, 1.0);
            let ga = select(a, k * a, alpha_based);
            if use_colors {
                let raw_v = l * u.p0.y + u.p0.z;
                let raw = raw_v - floor(raw_v);
                var uv = 1.0 - raw;
                if looping == 1u {
                    uv = raw;
                } else if looping == 2u {
                    uv = select((1.0 - raw) * 2.0, raw * 2.0, raw < 0.5);
                } else if looping == 3u {
                    uv = select((raw - 0.5) * 2.0, 1.0 - raw * 2.0, raw < 0.5);
                }
                let m = clamp(u.p0.w, 0.01, 0.99);
                let t = select(0.5 + 0.5 * (uv - m) / (1.0 - m), 0.5 * uv / m, uv < m);
                let c = mix(u.p1.rgb, u.p2.rgb, t);
                return vec4(c * (k * a), ga);
            }
            if alpha_based {
                return vec4(px.rgb * k, ga);
            }
            let c = clamp((px.rgb / a - vec3(thr)) / d, vec3(0.0), vec3(1.0)) * a;
            return vec4(c, ga);
        }
        case OP_EC_GLOW_COMBINE: {
            let o = textureLoad(aux, p, 0);
            let g = ld(p);
            let intensity = u.p0.x;
            let alpha_based = u.i1.y != 0u;
            let gs = vec4(g.rgb * intensity, select(g.a, g.a * intensity, alpha_based));
            switch u.i1.x {
                case 1u: {
                    let k = max(1.0 - o.a, 0.0);
                    return vec4(o.rgb + gs.rgb * k, clamp(o.a + gs.a * k, 0.0, 1.0));
                }
                case 2u: {
                    return vec4(gs.rgb, clamp(gs.a, 0.0, 1.0));
                }
                default: {
                    if u.i1.z != 1u {
                        return glow_blend_pixel(u.i1.z, o, gs);
                    }
                    return vec4(o.rgb + gs.rgb, clamp(o.a + gs.a * (1.0 - o.a), 0.0, 1.0));
                }
            }
        }
        case OP_MIDTONE_DETAIL: {
            let o = textureLoad(aux, p, 0);
            if o.a <= 1e-6 {
                return o;
            }
            let bq = ld(p);
            let c = enc(o.rgb / o.a);
            let l = clamp(luma709(c), 0.0, 1.0);
            let gain = u.p0.x * 0.8 * 4.0 * l * (1.0 - l);
            let d = o.rgb - bq.rgb;
            return vec4(max(o.rgb + d * gain, vec3(0.0)), o.a);
        }
        case OP_COLOR_SLICE: {
            let o = ld(p);
            let a = o.a;
            if a <= 1e-6 {
                return o;
            }
            let res = color_slice_op(o.rgb / a);
            return vec4(res * a, a);
        }
        case OP_COLOR_WARPER: {
            let o = ld(p);
            let a = o.a;
            if a <= 1e-6 {
                return o;
            }
            let res = color_warper_op(o.rgb / a);
            return vec4(res * a, a);
        }
        case OP_HSL_MORPH: {
            return hsl_morph_px(p);
        }
        case OP_NODE_KEY_FINISH: {
            return node_key_finish_px(p);
        }
        case OP_RESTORE_ORIG: {
            return textureLoad(aux, p, 0);
        }
        case OP_NODE_KEY_MIX: {
            return node_key_mix_px(p);
        }
        case OP_LEVELS_FULL: {
            return levels_full_px(p);
        }
        case OP_FASTBOX_MIX: {
            let a = select(textureLoad(mask_tex, p, 0), textureLoad(aux, p, 0), u.i1.x != 0u);
            let b = ld(p);
            return a + (b - a) * u.p0.x;
        }
        case OP_SPACER_FINISH: {
            var px = ld(p);
            let rad = u.p1.x;
            if rad > 0.0 {
                let cx = (u.p0.x + u.p0.z) * 0.5;
                let cy = (u.p0.y + u.p0.w) * 0.5;
                let hx = (u.p0.z - u.p0.x) * 0.5 - rad;
                let hy = (u.p0.w - u.p0.y) * 0.5 - rad;
                let qx = abs(pc.x - cx) - hx;
                let qy = abs(pc.y - cy) - hy;
                let d = length(max(vec2(qx, qy), vec2(0.0))) + min(max(qx, qy), 0.0) - rad;
                let a = clamp(0.5 - d, 0.0, 1.0);
                px *= a;
            }
            if u.i1.x != 0u {
                let k = 1.0 - px.a;
                let fc = vec3(u.p1.y, u.p1.z, u.p1.w);
                px = vec4(px.rgb + fc * k, 1.0);
            }
            return px;
        }
        case OP_STROBE: {
            let o = ld(p);
            let a = o.a;
            if a <= 1e-6 {
                return o;
            }
            let c = o.rgb / a;
            let lc = u.p0.xyz;
            let blend = u.p0.w;
            return vec4((lc + (c - lc) * blend) * a, a);
        }
        case OP_LOGO_CUTOUT: {
            let o = ld(p);
            if o.a <= 1e-6 {
                return o;
            }
            let bg = u.p0.xyz;
            let th = u.p0.w;
            let soft = u.p1.x;
            let unmult = u.i1.x != 0u;
            let inv = u.i1.y != 0u;
            let v = enc(o.rgb / o.a);
            var a0 = 0.0;
            for (var k = 0; k < 3; k++) {
                let d = v[k] - bg[k];
                let room = select(bg[k], 1.0 - bg[k], d >= 0.0);
                if room > 1e-6 {
                    a0 = max(a0, abs(d) / room);
                }
            }
            a0 = clamp(a0, 0.0, 1.0);
            var a = clamp((a0 - th) / (max(1.0 - th, 1e-3) * soft), 0.0, 1.0);
            if inv {
                a = 1.0 - a;
            }
            var col = v;
            if unmult && a0 > 1e-4 && !inv {
                col = clamp(bg + (v - bg) / a0, vec3(0.0), vec3(1.0));
            }
            let na = a * o.a;
            return vec4(dec(col) * na, na);
        }
        case OP_RAMP: {
            let o = ld(p);
            let dx = pc.x - u.p0.x;
            let dy = pc.y - u.p0.y;
            let vx = u.p0.z;
            let vy = u.p0.w;
            let len2 = u.p1.x;
            let op = u.p1.y;
            let sc = vec3(u.p1.z, u.p1.w, u.p2.x);
            let ec = vec3(u.p2.y, u.p2.z, u.p2.w);
            var t = 0.0;
            if u.i1.x != 0u {
                t = sqrt(dx * dx + dy * dy) / sqrt(len2);
            } else {
                t = (dx * vx + dy * vy) / len2;
            }
            t = clamp(t, 0.0, 1.0);
            let fg = dec(sc + (ec - sc) * t);
            let k = 1.0 - op;
            return vec4(fg * op + o.rgb * k, op + o.a * k);
        }
        case OP_FOUR_COLOR_GRADIENT: {
            let o = ld(p);
            let blend_exp = u.p2.w;
            let op = u.p3.w;
            let pts = array<vec2<f32>, 4>(u.p0.xy, u.p0.zw, u.p1.xy, u.p1.zw);
            let cols = array<vec3<f32>, 4>(u.p2.xyz, u.p3.xyz, u.p4.xyz, u.p5.xyz);
            var acc = vec3(0.0);
            var wsum = 0.0;
            for (var i = 0; i < 4; i++) {
                let d = max(length(pc - pts[i]), 1.0);
                let wgt = 1.0 / powf(d, blend_exp);
                acc += cols[i] * wgt;
                wsum += wgt;
            }
            let fg = dec(acc / wsum);
            let k = 1.0 - op;
            return vec4(fg * op + o.rgb * k, op + o.a * k);
        }
        case OP_GRADIENT: {
            let o = ld(p);
            let dx = f32(p.x) - u.p0.x;
            let dy = f32(p.y) - u.p0.y;
            let vx = u.p0.z;
            let vy = u.p0.w;
            let l2 = u.p1.x;
            let scatter = u.p1.y;
            let gamma = u.p1.z;
            let blend = u.p1.w;
            let along = (dx * vx + dy * vy) / l2;
            let across = (-dx * vy + dy * vx) / l2;
            var t = along;
            switch u.i1.x {
                case 1u: { t = sqrt(dx * dx + dy * dy) / sqrt(l2); }
                case 2u: { t = abs(along); }
                case 3u: { t = abs(along) + abs(across); }
                default: {}
            }
            if scatter > 0.0 {
                t += (vfx_hash01(p.x, p.y, 0, 13u) - 0.5) * scatter * 0.1;
            }
            t = powf(clamp(t, 0.0, 1.0), gamma);
            let sc = u.p2;
            let ec = u.p3;
            let c = dec(sc.rgb + (ec.rgb - sc.rgb) * t);
            let a = sc.a + (ec.a - sc.a) * t;
            let g = vec4(c * a, a);
            return g + (o - g) * blend;
        }
        case OP_TURBULENT_DISPLACE: {
            let kind = u.i1.x;
            let seed = u.i1.y;
            let pin = u.i1.z;
            let amount = u.p0.x;
            let sz = u.p0.y;
            let ox = u.p0.z;
            let oy = u.p0.w;
            let cplx = u.p1.x;
            let ex = u.p1.y;
            let ey = u.p1.z;
            let ez = u.p1.w;
            let uu = f32(p.x) / sz + ox;
            let vv = f32(p.y) / sz + oy;
            var dx = 0.0;
            var dy = 0.0;
            if kind == 0u || kind == 3u {
                dx = vfx_fbm(uu + ex, vv + ey, ez, cplx, seed);
                dy = vfx_fbm(uu + ex + 31.7, vv + ey, ez + 3.1, cplx, seed);
            } else if kind == 1u || kind == 4u || kind == 2u || kind == 5u {
                let eps = 0.05;
                let gx = (vfx_fbm(uu + eps + ex, vv + ey, ez, cplx, seed) - vfx_fbm(uu - eps + ex, vv + ey, ez, cplx, seed)) / (2.0 * eps);
                let gy = (vfx_fbm(uu + ex, vv + eps + ey, ez, cplx, seed) - vfx_fbm(uu + ex, vv - eps + ey, ez, cplx, seed)) / (2.0 * eps);
                if kind == 1u || kind == 4u {
                    dx = gx * 0.3;
                    dy = gy * 0.3;
                } else {
                    dx = -gy * 0.3;
                    dy = gx * 0.3;
                }
            } else if kind == 6u {
                dy = vfx_fbm(uu + ex, vv + ey, ez, cplx, seed);
            } else if kind == 7u {
                dx = vfx_fbm(uu + ex, vv + ey, ez, cplx, seed);
            } else {
                let q = vfx_fbm(uu + ex, vv + ey, ez, cplx, seed);
                dx = q;
                dy = q;
            }
            let wf = f32(s.x);
            let hf = f32(s.y);
            let px = f32(p.x);
            let py = f32(p.y);
            var kx = 1.0;
            var ky = 1.0;
            if pin == 1u {
                let ex_k = smoothstep(1.0, max(wf * 0.1, 2.0), min(px, wf - px));
                let ey_k = smoothstep(1.0, max(hf * 0.1, 2.0), min(py, hf - py));
                kx = min(ex_k, ey_k);
                ky = kx;
            } else if pin == 2u {
                kx = smoothstep(1.0, max(wf * 0.1, 2.0), min(px, wf - px));
                ky = kx;
            } else if pin == 3u {
                kx = smoothstep(1.0, max(hf * 0.1, 2.0), min(py, hf - py));
                ky = kx;
            }
            let sx = clamp(f32(p.x) - dx * amount * kx + 0.5, 0.5, wf - 0.5);
            let sy = clamp(f32(p.y) - dy * amount * ky + 0.5, 0.5, hf - 0.5);
            return sample_bilinear(sx, sy);
        }
        case OP_DAG_KEY_COMBINE: {
            return dag_key_combine_px(p);
        }
        case OP_DAG_PARALLEL: {
            return dag_parallel_px(p);
        }
        case OP_DAG_LAYER: {
            return dag_layer_px(p);
        }
        case OP_DAG_SPLIT: {
            return dag_split_px(p);
        }
        case OP_DAG_COMBINE: {
            return dag_combine_px(p);
        }
        case OP_EC_TURBULENT_DISPLACE: {
            return ec_turbulent_displace_px(p);
        }
        case OP_ACCUM_WEIGHTED: {
            return textureLoad(aux, p, 0) + ld(p) * u.p0.x;
        }
        case OP_CHANNEL_COPY: {
            let src_px = ld(p);
            let ch = u.i1.x;
            if ch >= 4u {
                return src_px;
            }
            var dst_px = textureLoad(aux, p, 0);
            if ch == 0u {
                dst_px.x = src_px.x;
            } else if ch == 1u {
                dst_px.y = src_px.y;
            } else if ch == 2u {
                dst_px.z = src_px.z;
            } else {
                dst_px.w = src_px.w;
            }
            return dst_px;
        }
        case OP_FOCUS_MIX: {
            let idx = u.i1.x;
            let linear = u.i1.y != 0u;
            let dx = pc.x - u.p0.x;
            let dy = pc.y - u.p0.y;
            let d = select(length(vec2(dx, dy)), abs(-dx * u.p0.z + dy * u.p0.w), linear);
            let a = clamp((d - u.p1.x) / u.p1.y, 0.0, 1.0);
            let lo = u.p1.z;
            let hi = u.p1.w;
            var hit = a >= lo && a < hi;
            if idx == 1u {
                hit = a < hi;
            } else if idx == 4u {
                hit = a >= lo;
            }
            if hit {
                let t = clamp((a - lo) / (hi - lo), 0.0, 1.0);
                return mix(textureLoad(aux, p, 0), ld(p), t);
            }
            if idx == 1u {
                return vec4(0.0);
            }
            return textureLoad(mask_tex, p, 0);
        }
        case OP_FOCUS_SHOW: {
            let linear = u.i1.x != 0u;
            let dx = pc.x - u.p0.x;
            let dy = pc.y - u.p0.y;
            let d = select(length(vec2(dx, dy)), abs(-dx * u.p0.z + dy * u.p0.w), linear);
            let a = clamp((d - u.p1.x) / u.p1.y, 0.0, 1.0);
            let k = (1.0 - a) * 0.35;
            return vec4(k, 0.0, 0.0, k) + ld(p) * (1.0 - k);
        }
        case OP_MEDIAN: {
            let r = clamp(i32(u.i1.x), 1, 6);
            var win: array<f32, 169>;
            var out_px = vec4<f32>(0.0);
            let side = r * 2 + 1;
            let count = side * side;
            let mid_idx = count / 2;
            for (var c = 0; c < 4; c++) {
                var n = 0;
                for (var dy = -r; dy <= r; dy++) {
                    for (var dx = -r; dx <= r; dx++) {
                        let px_c = ld(vec2(clamp(p.x + dx, 0, s.x - 1), clamp(p.y + dy, 0, s.y - 1)));
                        win[n] = px_c[c];
                        n++;
                    }
                }
                for (var i = 0; i <= mid_idx; i++) {
                    var min_j = i;
                    var min_v = win[i];
                    for (var j = i + 1; j < count; j++) {
                        if win[j] < min_v {
                            min_v = win[j];
                            min_j = j;
                        }
                    }
                    if min_j != i {
                        win[min_j] = win[i];
                        win[i] = min_v;
                    }
                }
                out_px[c] = win[mid_idx];
            }
            return out_px;
        }
        case OP_LONG_SHADOW_INIT: {
            let d = select(1e30, 0.0, ld(p).w > 0.5);
            return vec4(d, 0.0, 0.0, 0.0);
        }
        case OP_LONG_SHADOW_STEP: {
            var v = ld(p).x;
            let step_s = u.p0.z;
            let sx = round(f32(p.x) - u.p0.x * step_s);
            let sy = round(f32(p.y) - u.p0.y * step_s);
            if sx >= 0.0 && sy >= 0.0 && sx < f32(s.x) && sy < f32(s.y) {
                let q = ld(vec2(i32(sx), i32(sy))).x + step_s;
                if q < v {
                    v = q;
                }
            }
            return vec4(v, 0.0, 0.0, 0.0);
        }
        case OP_LONG_SHADOW_MASK: {
            let v = ld(p).x;
            let len = u.p0.x;
            let reach = u.p0.y;
            let op = u.p0.z;
            let fade = u.i1.x != 0u;
            var a = 0.0;
            if v <= reach {
                a = select(1.0, 1.0 - v / len, fade) * op;
            }
            return vec4(a, 0.0, 0.0, 0.0);
        }
        case OP_LONG_SHADOW_FINISH: {
            let a = ld(p).x;
            var o = vec4(u.p0.xyz * a, a);
            if u.i1.x == 0u {
                let front = textureLoad(aux, p, 0);
                o = front + o * (1.0 - front.w);
            }
            return o;
        }
        case OP_LIGHT_LEAKS: {
            let o_px = ld(p);
            let c1 = u.p0.xyz;
            let inten = u.p0.w;
            let c2 = u.p1.xyz;
            let scale = u.p1.w;
            let dx = u.p2.x;
            let dy = u.p2.y;
            let t = u.p2.z;
            let seed = u.i1.x;
            let mode = u.i1.y;
            let uu = pc.x / scale;
            let vv = pc.y / scale;
            let along = ((pc.x / f32(s.x) - 0.5) * dx + (pc.y / f32(s.y) - 0.5) * dy) * 2.0;
            let bias = smoothstep_fx(-0.2, 1.0, -along);
            let n = vfx_fbm(uu + dx * t * 0.3, vv + dy * t * 0.3, t * 0.15, 3.0, seed) * 0.5 + 0.5;
            let m = vfx_fbm(uu * 0.7 + 5.2, vv * 0.7, t * 0.1 + 9.0, 2.0, seed) * 0.5 + 0.5;
            let k = smoothstep_fx(0.35, 0.85, n) * bias * inten;
            let light = mix(c1, c2, m) * k;
            let base = select(vec3(0.0), o_px.rgb / o_px.a, o_px.a > 1e-6);
            var col = vec3<f32>(0.0);
            if mode == 1u {
                col = base + light;
            } else if mode == 2u {
                let sv = mix(base, light + vec3(0.5), min(k, 1.0));
                for (var c = 0; c < 3; c++) {
                    col[c] = select(1.0 - 2.0 * (1.0 - min(base[c], 1.0)) * (1.0 - min(sv[c], 1.0)), 2.0 * base[c] * sv[c], base[c] < 0.5);
                }
            } else {
                col = vec3(1.0) - (vec3(1.0) - min(base, vec3(1.0))) * (vec3(1.0) - min(light, vec3(1.0)));
            }
            let a = o_px.a + (1.0 - o_px.a) * min(k, 1.0);
            return vec4(col * a, a);
        }
        case OP_LIGHTING_EFFECTS: {
            let px = ld(p);
            if px.a <= 1e-6 {
                return px;
            }
            let n_lights = u.i1.x;
            let white_high = u.i1.y != 0u;
            let amb = u.p0.xyz;
            let gloss = u.p0.w;
            let material = u.p1.x;
            let exposure = u.p1.y;
            let bump = u.p1.z;
            var gx = 0.0;
            var gy = 0.0;
            if bump != 0.0 {
                let px_xp = ld(vec2(min(p.x + 1, s.x - 1), p.y));
                let px_xm = ld(vec2(max(p.x - 1, 0), p.y));
                let px_yp = ld(vec2(p.x, min(p.y + 1, s.y - 1)));
                let px_ym = ld(vec2(p.x, max(p.y - 1, 0)));
                let lx1 = luma709(select(vec3(0.0), px_xp.rgb / px_xp.a, px_xp.a > 1e-6));
                let lx0 = luma709(select(vec3(0.0), px_xm.rgb / px_xm.a, px_xm.a > 1e-6));
                let ly1 = luma709(select(vec3(0.0), px_yp.rgb / px_yp.a, px_yp.a > 1e-6));
                let ly0 = luma709(select(vec3(0.0), px_ym.rgb / px_ym.a, px_ym.a > 1e-6));
                let bx1 = select(1.0 - lx1, lx1, white_high);
                let bx0 = select(1.0 - lx0, lx0, white_high);
                let by1 = select(1.0 - ly1, ly1, white_high);
                let by0 = select(1.0 - ly0, ly0, white_high);
                gx = (bx1 - bx0) * bump;
                gy = (by1 - by0) * bump;
            }
            var light = amb;
            var spec = vec3<f32>(0.0);
            for (var i = 0u; i < n_lights; i++) {
                let l0 = textureLoad(aux, vec2<i32>(i32(i * 3u), 0), 0);
                let l1 = textureLoad(aux, vec2<i32>(i32(i * 3u + 1u), 0), 0);
                let l2 = textureLoad(aux, vec2<i32>(i32(i * 3u + 2u), 0), 0);
                let kind = u32(l0.x + 0.5);
                let lcol = l0.yzw;
                let dx = pc.x - l1.x;
                let dy = pc.y - l1.y;
                let sr = l2.x;
                let cr = l2.y;
                let inten = l2.z;
                let focus = l2.w;
                let uu = dx * cr + dy * sr;
                let vv = -dx * sr + dy * cr;
                var fall = 1.0;
                if kind == 2u {
                    let d = length(vec2(dx, dy)) / l1.z;
                    let f1 = max(1.0 - d, 0.0);
                    fall = f1 * f1;
                } else if kind != 1u {
                    let d = length(vec2(uu / l1.z, vv / l1.w));
                    fall = 1.0 - smoothstep_fx(focus * 0.95, 1.0, d);
                }
                let lx = select(-dx, cr, kind == 1u);
                let ly = select(-dy, sr, kind == 1u);
                let ln = max(length(vec2(lx, ly)), 1e-6);
                let shade = max(1.0 - (gx * lx + gy * ly) / ln, 0.0);
                let f2 = fall * fall;
                let f4 = f2 * f2;
                let f8 = f4 * f4;
                light += lcol * inten * fall * shade;
                spec += lcol * max(gloss, 0.0) * f8 * max(inten, 0.0);
            }
            let c = px.rgb / px.a;
            let sp = spec * (1.0 - material) + spec * c * material;
            let v = max((c * light + sp) * exposure, vec3(0.0));
            return vec4(v * px.a, px.a);
        }
        case OP_VFX_HIGHLIGHTS: {
            var px = ld(p);
            if px.a <= 1e-6 {
                return vec4(0.0);
            }
            let th = u.p0.x;
            let soft = max(u.p0.y, 1e-3);
            let sat = u.p0.z;
            let l_enc = luma709(enc(px.rgb / px.a));
            let k = smoothstep_fx(th, th + soft, l_enc);
            px *= k;
            if abs(sat - 1.0) >= 1e-4 {
                let l = luma709(px.rgb);
                px = vec4(max(vec3(l) + (px.rgb - vec3(l)) * sat, vec3(0.0)), px.a);
            }
            if u.i1.x != 0u {
                let l = luma709(px.rgb);
                px = vec4(u.p1.xyz * (l * 1.5), px.a);
            }
            return px;
        }
        case OP_LIGHT_COMPOSITE: {
            var light = ld(p);
            let screen = u.i1.x != 0u;
            let only = u.i1.y != 0u;
            let do_tint = u.i1.z != 0u;
            let gain = u.p0.xyz;
            let tint_k = u.p0.w;
            if do_tint && tint_k > 0.0 {
                let l = luma709(light.rgb);
                light = vec4(mix(light.rgb, u.p1.xyz * (l * 1.5), tint_k), light.a);
            }
            var base = select(textureLoad(aux, p, 0), vec4(0.0), only);
            let add = light.rgb * gain;
            if screen {
                let a = min(add, vec3(1.0));
                let rgb = base.rgb + a - min(base.rgb, vec3(1.0)) * a;
                let na = base.a + (1.0 - base.a) * max(max(a.r, a.g), a.b);
                return vec4(rgb, na);
            }
            let m = clamp(max(max(add.r, add.g), add.b), 0.0, 1.0);
            return vec4(base.rgb + add, base.a + (1.0 - base.a) * m);
        }
        case OP_SOBEL_EDGE: {
            let th = u.p0.x;
            let l_at = array<vec2<i32>, 9>(
                vec2(-1, -1), vec2(0, -1), vec2(1, -1),
                vec2(-1,  0), vec2(0,  0), vec2(1,  0),
                vec2(-1,  1), vec2(0,  1), vec2(1,  1),
            );
            var lv: array<f32, 9>;
            for (var i = 0; i < 9; i++) {
                let sp = ld(vec2(clamp(p.x + l_at[i].x, 0, s.x - 1), clamp(p.y + l_at[i].y, 0, s.y - 1)));
                lv[i] = linear_to_srgb1(clamp(luma709(sp.rgb), 0.0, 1.0)) * min(sp.a, 1.0);
            }
            let gx = lv[2] + 2.0 * lv[5] + lv[8] - lv[0] - 2.0 * lv[3] - lv[6];
            let gy = lv[6] + 2.0 * lv[7] + lv[8] - lv[0] - 2.0 * lv[1] - lv[2];
            let mag = sqrt(gx * gx + gy * gy) * 0.25;
            return vec4(smoothstep_fx(th, th + 0.1, mag), 0.0, 0.0, 0.0);
        }
        case OP_EDGE_CLAMP: {
            return vec4(min(ld(p).x * 3.0, 1.0), 0.0, 0.0, 0.0);
        }
        case OP_EDGE_GLOW_FINISH: {
            let core = textureLoad(mask_tex, p, 0).x;
            let halo = ld(p).x;
            let v = (core * 0.6 + halo * 1.6) * u.p0.w;
            let add = u.p0.xyz * v;
            var base = select(textureLoad(aux, p, 0), vec4(0.0), u.i1.x != 0u);
            let m = clamp(max(max(add.r, add.g), add.b), 0.0, 1.0);
            return vec4(base.rgb + add, base.a + (1.0 - base.a) * m);
        }
        case OP_ALPHA_EXTRACT: {
            return vec4(ld(p).w, 0.0, 0.0, 0.0);
        }
        case OP_ALPHA_GLOW_FINISH: {
            let front = textureLoad(aux, p, 0);
            let gv = min(ld(p).x * 2.0, 1.0);
            let bright = u.p0.x;
            let use_end = u.i1.x != 0u;
            let fade = u.i1.y != 0u;
            var k = 0.0;
            if fade {
                k = gv * bright;
            } else if gv > 0.02 {
                k = bright;
            }
            if k <= 0.0 || front.w >= 1.0 {
                return front;
            }
            let sc = u.p0.yzw;
            let ec = u.p1.xyz;
            let col = select(sc, mix(ec, sc, gv), use_end);
            let under = vec4(col * k, k);
            return front + under * (1.0 - front.w);
        }
        case OP_STREAK_STEP: {
            let cur_px = ld(p);
            let q = sample_bilinear(pc.x - u.p0.x, pc.y - u.p0.y);
            return cur_px + q * u.p0.z;
        }
        case OP_VOLUMETRIC_RAYS: {
            let cur_w = i32(u.i1.x);
            let cur_h = i32(u.i1.y);
            if p.x >= cur_w || p.y >= cur_h {
                return vec4(0.0);
            }
            let ccx = u.p0.x;
            let ccy = u.p0.y;
            let len = u.p0.z;
            var acc = vec4<f32>(0.0);
            var wsum = 0.0;
            for (var i = 0; i < 48; i++) {
                let fi = f32(i) / 48.0;
                let t = fi * len;
                let sp = sample_bilinear_in(pc.x + (ccx - pc.x) * t, pc.y + (ccy - pc.y) * t, vec2<i32>(cur_w, cur_h));
                let wgt = 1.0 - fi * 0.6;
                acc += sp * wgt;
                wsum += wgt;
            }
            return acc / wsum;
        }
        case OP_TRACK_MATTE: {
            let mw = i32(u.i1.x);
            let mh = i32(u.i1.y);
            let use_luma = u.i1.z != 0u;
            let reverse = u.i1.w != 0u;
            let ox = u.p0.x * pc.x + u.p0.z * pc.y + u.p1.x;
            let oy = u.p0.y * pc.x + u.p0.w * pc.y + u.p1.y;
            let ms = sample_aux_bilinear(ox, oy, vec2<i32>(mw, mh));
            var mv = select(ms.a, linear_to_srgb1(clamp(luma709(ms.rgb), 0.0, 1.0)), use_luma);
            if reverse {
                mv = 1.0 - mv;
            }
            return ld(p) * clamp(mv, 0.0, 1.0);
        }
        case OP_EC_BRIGHTNESS_CONTRAST: {
            let o = ld(p);
            if o.a <= 1e-6 { return o; }
            let c = enc(o.rgb / o.a);
            let br = u.p0.x;
            let ct = u.p0.y;
            var res = vec3<f32>(0.0);
            if u.i1.x != 0u {
                let k = select(1.0 + ct, 1.0 / (1.0 - ct * 0.99), ct >= 0.0);
                res = max((c + vec3(br - 0.5)) * k + vec3(0.5), vec3(0.0));
            } else {
                res = vec3(ec_bc_modern(c.x, br, ct), ec_bc_modern(c.y, br, ct), ec_bc_modern(c.z, br, ct));
            }
            return vec4(dec(res) * o.a, o.a);
        }
        case OP_EC_TRITONE: {
            let o = ld(p);
            if o.a <= 1e-6 { return o; }
            let c = enc(o.rgb / o.a);
            let l = clamp(0.299 * c.x + 0.587 * c.y + 0.114 * c.z, 0.0, 1.0);
            let hi = u.p0.xyz;
            let mid = u.p1.xyz;
            let sh = u.p2.xyz;
            let t = select(mix(mid, hi, (l - 0.5) * 2.0), mix(sh, mid, l * 2.0), l < 0.5);
            return vec4(dec(mix(c, t, u.p0.w)) * o.a, o.a);
        }
        case OP_EC_BLACKWHITE: {
            let o = ld(p);
            if o.a <= 1e-6 { return o; }
            let c = enc(o.rgb / o.a);
            let hsl = rgb_to_hsl(c);
            let hp = hsl.x * 6.0;
            let idx = i32(floor(hp)) % 6;
            let frac = hp - floor(hp);
            var wt_arr = array<f32, 6>(u.p0.x, u.p0.y, u.p0.z, u.p0.w, u.p1.x, u.p1.y);
            let wt = wt_arr[idx] + (wt_arr[(idx + 1) % 6] - wt_arr[idx]) * frac;
            let mx = max(max(c.x, c.y), c.z);
            let mn = min(min(c.x, c.y), c.z);
            let gray = max(mn + (mx - mn) * wt, 0.0);
            let res = select(vec3(gray), ec_bw_tint(vec3(u.p1.z, u.p1.w, u.p2.x), gray), u.i1.x != 0u);
            return vec4(dec(res) * o.a, o.a);
        }
        case OP_EC_VIBRANCE: {
            let o = ld(p);
            if o.a <= 1e-6 { return o; }
            let c = enc(o.rgb / o.a);
            let hsl = rgb_to_hsl(c);
            let ns = clamp(hsl.y * (1.0 + u.p0.y) + u.p0.x * (1.0 - hsl.y) * min(hsl.y, 0.5), 0.0, 1.0);
            return vec4(dec(hsl_to_rgb(hsl.x, ns, hsl.z)) * o.a, o.a);
        }
        case OP_EC_EXPOSURE: {
            let o = ld(p);
            if o.a <= 1e-6 { return o; }
            let c = enc(o.rgb / o.a);
            let bypass = u.i1.x != 0u;
            var res = vec3<f32>(0.0);
            for (var i = 0; i < 3; i++) {
                let g = u.p0[i];
                let off = u.p1[i];
                let gm = u.p2[i];
                if bypass {
                    res[i] = ec_mirror_pow(c[i] * g + off, 1.0 / gm);
                } else {
                    let lv = ec_mirror_pow(c[i], 2.2);
                    let ov = ec_mirror_pow(lv * g + off, 1.0 / gm);
                    res[i] = ec_mirror_pow(ov, 1.0 / 2.2);
                }
            }
            return vec4(ec_dec(res) * o.a, o.a);
        }
        case OP_EC_HUESAT: {
            let o = ld(p);
            if o.a <= 1e-6 { return o; }
            let c = enc(o.rgb / o.a);
            let hsl = rgb_to_hsl(c);
            var h2 = hsl.x;
            var s2 = hsl.y;
            var l2 = hsl.z;
            if u.i1.x != 0u {
                let cl = u.p1.z;
                h2 = u.p1.x;
                s2 = u.p1.y;
                l2 = clamp(hsl.z + cl * select(hsl.z, 1.0 - hsl.z, cl > 0.0), 0.0, 1.0);
            } else {
                h2 = hsl.x + u.p0.x;
                s2 = ec_adj_sat(hsl.y, u.p0.y);
                l2 = ec_adj_light(hsl.z, u.p0.z);
                let hdeg = hsl.x * 360.0;
                let nr = i32(u.i1.y);
                for (var i = 0; i < nr; i++) {
                    let r0 = textureLoad(aux, vec2(i * 2, 0), 0);
                    let r1 = textureLoad(aux, vec2(i * 2 + 1, 0), 0);
                    let width = (r0.y - r0.x) - floor((r0.y - r0.x) / 360.0) * 360.0;
                    let d = (hdeg - r0.x) - floor((hdeg - r0.x) / 360.0) * 360.0;
                    var w = 1.0;
                    if d > width {
                        let wa = select(0.0, 1.0 - (d - width) / r0.w, r0.w > 0.0);
                        let wb = select(0.0, 1.0 - (360.0 - d) / r0.z, r0.z > 0.0);
                        w = clamp(max(wa, wb), 0.0, 1.0);
                    }
                    w *= min(hsl.y * 20.0, 1.0);
                    if w > 0.0 {
                        h2 += r1.x * w;
                        s2 = ec_adj_sat(clamp(s2, 0.0, 1.0), r1.y * w);
                        l2 = ec_adj_light(l2, r1.z * w);
                    }
                }
                h2 = h2 - floor(h2);
                s2 = clamp(s2, 0.0, 1.0);
            }
            return vec4(dec(hsl_to_rgb(h2, s2, l2)) * o.a, o.a);
        }
        case OP_EC_CURVES: {
            let o = ld(p);
            let na = ec_curve_samp(1, o.a).x;
            if o.a <= 1e-6 { return vec4(0.0, 0.0, 0.0, na); }
            let c = enc(o.rgb / o.a);
            var res = vec3<f32>(0.0);
            for (var i = 0; i < 3; i++) {
                let m = ec_curve_samp(0, c[i]).x;
                res[i] = ec_curve_samp(0, m)[i + 1];
            }
            return vec4(dec(res) * na, na);
        }
        case OP_EC_UNMULT: {
            let o = ld(p);
            if o.a <= 1e-6 { return vec4(0.0); }
            let white = u.i1.x != 0u;
            let decon = u.i1.y != 0u;
            let clip = u.i1.z != 0u;
            let level = u.p0.x;
            let soft = u.p0.y;
            let c = enc(o.rgb / o.a);
            let d = clamp(select(max(max(c.x, c.y), c.z), 1.0 - min(min(c.x, c.y), c.z), white), 0.0, 1.0);
            let start = select(level, 1.0 - level, white);
            let width = soft * (1.0 - start);
            var m = select(0.0, 1.0, d > start);
            if width > 1e-6 {
                m = clamp((d - start) / width, 0.0, 1.0);
            }
            if m <= 1e-6 { return vec4(0.0); }
            let bg = select(0.0, 1.0, white);
            var res = c;
            if decon {
                res = (c - vec3(bg * (1.0 - m))) / m;
            }
            if clip {
                res = clamp(res, vec3(0.0), vec3(1.0));
            }
            let na = o.a * m;
            return vec4(ec_dec(res) * na, na);
        }
        case OP_EC_SPILL: {
            let o = ld(p);
            if o.a <= 1e-6 { return o; }
            let c = enc(o.rgb / o.a);
            let k = u.p0.xyz;
            let amt = u.p0.w;
            if u.i1.x != 0u {
                let kg = (k.x + k.y + k.z) / 3.0;
                let kc = k - vec3(kg);
                let kn = length(kc);
                if kn < 1e-5 { return o; }
                let dir = kc / kn;
                let g = (c.x + c.y + c.z) / 3.0;
                let proj = dot(c - vec3(g), dir);
                if proj <= 0.0 { return o; }
                return vec4(ec_dec(c - dir * (proj * amt)) * o.a, o.a);
            }
            var pi = 0;
            if k.y >= k.x && k.y >= k.z { pi = 1; } else if k.z >= k.x { pi = 2; }
            var res = c;
            if pi == 0 {
                res.x -= max(res.x - max(res.y, res.z), 0.0) * amt;
            } else if pi == 1 {
                res.y -= max(res.y - max(res.x, res.z), 0.0) * amt;
            } else {
                res.z -= max(res.z - max(res.x, res.y), 0.0) * amt;
            }
            return vec4(ec_dec(res) * o.a, o.a);
        }
        case OP_EC_ADV_SPILL_EXCESS: {
            let o = ld(p);
            if o.a <= 1e-6 { return vec4(0.0); }
            let c = enc(o.rgb / o.a);
            return vec4(
                max(c.x - max(c.y, c.z), 0.0) * o.a,
                max(c.y - max(c.x, c.z), 0.0) * o.a,
                max(c.z - max(c.x, c.y), 0.0) * o.a,
                0.0,
            );
        }
        case OP_EC_ADV_SPILL: {
            let o = ld(p);
            if o.a <= 1e-6 { return o; }
            let c = enc(o.rgb / o.a);
            let ultra = u.i1.x != 0u;
            let amt = u.p0.x;
            let range = u.p0.y;
            let luma_k = u.p0.z;
            let tol = u.p0.w;
            let key = u.p1.xyz;
            let key_hue = u.p1.w;
            let desat = u.p2.x;
            let neutral = u.p2.y;
            let ref_c = select(textureLoad(aux, vec2(0, 0), 0).xyz, key, ultra);
            var pi = 0;
            if ref_c.y >= ref_c.x && ref_c.y >= ref_c.z { pi = 1; } else if ref_c.z >= ref_c.x { pi = 2; }
            var w = 1.0;
            if tol < 1.0 {
                let h = rgb_to_hsl(c).x;
                var d = abs(h - key_hue);
                d = min(d, 1.0 - d);
                w = clamp(1.0 - d / max(tol * 0.5, 1e-4), 0.0, 1.0);
            }
            var cp = c.x;
            var o1 = c.y;
            var o2 = c.z;
            var lwp = 0.2126;
            if pi == 1 { cp = c.y; o1 = c.x; o2 = c.z; lwp = 0.7152; }
            else if pi == 2 { cp = c.z; o1 = c.x; o2 = c.y; lwp = 0.0722; }
            let mx = max(o1, o2);
            let avg = 0.5 * (o1 + o2);
            let limit = mx + (avg - mx) * range;
            let spill = max(cp - limit, 0.0) * amt * w;
            var res = c;
            if pi == 0 { res.x -= spill; } else if pi == 1 { res.y -= spill; } else { res.z -= spill; }
            let back = spill * lwp * luma_k + spill * neutral / 3.0;
            res += vec3(back);
            if desat > 0.0 && spill > 0.0 {
                let l = luma709(res);
                let k = min(desat * min(spill * 4.0, 1.0), 1.0);
                res = mix(res, vec3(l), k);
            }
            return vec4(ec_dec(res) * o.a, o.a);
        }
        case OP_EC_CHOKER_MORPH: {
            let r = i32(u.i1.x);
            let dilate = u.i1.y != 0u;
            let vert = u.i1.z != 0u;
            var acc = ld(p).x;
            for (var d = -r; d <= r; d++) {
                let q = select(vec2(clamp(p.x + d, 0, s.x - 1), p.y), vec2(p.x, clamp(p.y + d, 0, s.y - 1)), vert);
                let v = ld(q).x;
                acc = select(min(acc, v), max(acc, v), dilate);
            }
            return vec4(acc, 0.0, 0.0, 0.0);
        }
        case OP_EC_CHOKER_APPLY: {
            let orig = textureLoad(aux, p, 0);
            var na = orig.a;
            if u.i1.x == 0u {
                na = ld(p).x;
            } else if u.i1.x == 1u {
                let a0 = textureLoad(mask_tex, p, 0).x;
                let a1 = ld(p).x;
                na = a0 + (a1 - a0) * u.p0.x;
            }
            if u.i1.y != 0u {
                let la = srgb_to_linear1(clamp(na, 0.0, 1.0));
                return vec4(la, la, la, 1.0);
            }
            if orig.a > 1e-6 {
                let k = na / orig.a;
                return vec4(orig.rgb * k, na);
            }
            return vec4(0.0, 0.0, 0.0, na);
        }
        case OP_EC_FILL: {
            let o = ld(p);
            let a = select(o.a, 1.0 - o.a, u.i1.x != 0u) * u.p0.w;
            return vec4(u.p0.xyz * a, a);
        }
        case OP_EC_CC_VIGNETTE: {
            let o = ld(p);
            if o.a <= 1e-6 { return o; }
            let c = enc(o.rgb / o.a);
            let r = length(vec2(pc.x - u.p0.y, pc.y - u.p0.z)) / u.p0.w;
            let f = 1.0 / (1.0 + r * r);
            var k = 1.0 - u.p0.x * (1.0 - f * f);
            let pin = u.p1.x;
            if pin > 0.0 {
                let l = clamp(luma709(c), 0.0, 1.0);
                k += (1.0 - k) * pin * l;
            }
            return vec4(ec_dec(max(c * k, vec3(0.0))) * o.a, o.a);
        }
        case OP_EC_MOTION_TILE: {
            let mirror = u.i1.x != 0u;
            let hshift = u.i1.y != 0u;
            var tx = (pc.x - u.p0.x) / u.p0.z + 0.5;
            var ty = (pc.y - u.p0.y) / u.p0.w + 0.5;
            let phase = u.p1.x;
            if hshift {
                tx += phase * floor(ty);
            } else {
                ty += phase * floor(tx);
            }
            let ix = floor(tx);
            let iy = floor(ty);
            var fx = tx - ix;
            var fy = ty - iy;
            if mirror {
                let mi = i32(ix) & 1;
                let mj = i32(iy) & 1;
                if mi != 0 { fx = 1.0 - fx; }
                if mj != 0 { fy = 1.0 - fy; }
            }
            return sample_clamped(fx * f32(s.x), fy * f32(s.y));
        }
        case OP_EC_CC_RADIAL_FAST: {
            let mode = u.i1.x;
            let cx = u.p0.x;
            let cy = u.p0.y;
            let sv = u.p0.z;
            let dx = pc.x - cx;
            let dy = pc.y - cy;
            let n = clamp(i32(ceil(length(vec2(dx, dy)) * sv)), 2, 64);
            var acc = vec4<f32>(0.0);
            if mode == 1u { acc = vec4<f32>(-1e30); }
            else if mode == 2u { acc = vec4<f32>(1e30); }
            let denom = f32(n - 1);
            for (var i = 0; i < n; i++) {
                let k = 1.0 - sv * f32(i) / denom;
                let q = sample_bilinear(cx + dx * k, cy + dy * k);
                if mode == 1u { acc = max(acc, q); }
                else if mode == 2u { acc = min(acc, q); }
                else { acc += q / f32(n); }
            }
            acc = vec4(clamp(acc.rgb, vec3(0.0), vec3(acc.a)), clamp(acc.a, 0.0, 1.0));
            return acc;
        }
        case OP_EC_KEYLIGHT_MATTE: {
            let o = ld(p);
            let c = select(vec3(0.0), enc(o.rgb / o.a), o.a > 1e-6);
            let pi = u.i1.x;
            let o1 = u.i1.y;
            let o2 = u.i1.z;
            let gain = u.p0.w;
            let abias = u.p1.xyz;
            let bal = u.p1.w;
            let cb = u.p2.x;
            let cw = u.p2.y;
            let sd = u.p2.z;
            let d = kl_screen_diff(kl_neutralise(c, abias), pi, o1, o2, bal);
            let raw = clamp(1.0 - gain * d / sd, 0.0, 1.0);
            let m = clamp((raw - cb) / max(cw - cb, 1e-4), 0.0, 1.0);
            return vec4(m, raw, 0.0, 0.0);
        }
        case OP_EC_KEYLIGHT_APPLY: {
            let flags = u.i1.x;
            let view = flags & 255u;
            let unpremul_res = (flags & 256u) != 0u;
            let fg_cc = (flags & 512u) != 0u;
            let replace = (flags >> 10u) & 7u;
            let src_alpha_mode = (flags >> 13u) & 3u;
            let sup_kind = u.i1.y;
            let has_frac = u.i1.z != 0u;
            let idx = u.i1.w;
            let pi = idx & 3u;
            let o1 = (idx >> 2u) & 3u;
            let o2 = (idx >> 4u) & 3u;

            let orig = textureLoad(aux, p, 0);
            let sa = clamp(orig.a, 0.0, 1.0);
            let c = select(vec3(0.0), enc(orig.rgb / orig.a), orig.a > 1e-6);
            let screen = u.p0.xyz;
            let gain = u.p0.w;
            let abias = u.p1.xyz;
            let bal = u.p1.w;
            let dbias = u.p2.xyz;
            let sd = u.p2.w;
            let rc = u.p3.xyz;
            let frac_sg = u.p3.w;

            var sm = ld(p).x;
            if has_frac {
                let m0 = textureLoad(mask_tex, p, 0).x;
                sm = m0 + (sm - m0) * frac_sg;
            }
            let raw = clamp(1.0 - gain * kl_screen_diff(kl_neutralise(c, abias), pi, o1, o2, bal) / sd, 0.0, 1.0);
            var a = sm;
            if src_alpha_mode == 1u {
                a = max(a, sa);
            } else if src_alpha_mode == 2u {
                a *= sa;
            }
            a = clamp(a, 0.0, 1.0);

            let ar = max(raw, 0.01);
            var fg = max((c - (1.0 - ar) * screen) / ar, vec3(0.0));
            let nfg = kl_neutralise(fg, dbias);
            let spill = max(kl_screen_diff(nfg, pi, o1, o2, bal), 0.0);
            let l0 = max(luma709(dbias) / max(kl_get(dbias, pi), 1e-4), 1e-4);
            fg = kl_set(fg, pi, kl_get(fg, pi) - spill / l0);
            let intermediate = fg;

            let raised = max(sm - raw, 0.0);
            if raised > 0.0 {
                if replace == 1u {
                    fg = fg + (c - fg) * raised;
                } else if replace == 2u {
                    fg = rc;
                } else if replace == 3u {
                    let l = luma709(c) / max(luma709(rc), 1e-4);
                    fg = fg + (rc * l - fg) * raised;
                }
            }
            if fg_cc {
                fg = kl_correct(fg, u.p4.x, u.p4.y, u.p4.z);
                fg = kl_suppress(fg, sup_kind, u.p4.w, u.p5.w);
                if any(u.p5.xyz != vec3(0.0)) {
                    fg = max(fg + u.p5.xyz, vec3(0.0));
                }
            }
            if view == 1u {
                let v = srgb_to_linear1(sa);
                return vec4(v, v, v, 1.0);
            }
            if view == 2u {
                var cs = kl_neutralise(c, dbias);
                let s2 = max(kl_screen_diff(cs, pi, o1, o2, bal), 0.0);
                cs = kl_set(cs, pi, kl_get(cs, pi) - s2);
                if fg_cc {
                    cs = kl_correct(cs, u.p4.x, u.p4.y, u.p4.z);
                }
                return vec4(ec_dec(cs), 1.0);
            }
            if view == 4u || view == 5u || view == 6u || view == 7u {
                var gv = sm;
                if view == 5u || view == 6u { gv = 0.0; }
                else if view == 7u { gv = a; }
                let lv = srgb_to_linear1(gv);
                return vec4(lv, lv, lv, 1.0);
            }
            if view == 8u {
                var sv = 0.5;
                if a <= 1e-3 { sv = 0.0; } else if a >= 0.999 { sv = 1.0; }
                let lv = srgb_to_linear1(sv);
                return vec4(lv, lv, lv, 1.0);
            }
            if view == 9u {
                return vec4(ec_dec(intermediate) * sm, sm);
            }
            if unpremul_res {
                return vec4(ec_dec(fg) * a, a);
            }
            return vec4(ec_dec(fg * a) * a, a);
        }
        case OP_EC_FRACTAL_NOISE: {
            let flags = u.i1.x;
            let kind = flags & 255u;
            let nt = (flags >> 8u) & 15u;
            let ovf = (flags >> 12u) & 15u;
            let inv = (flags & 65536u) != 0u;
            let has_subrot = (flags & 131072u) != 0u;
            let has_cycle = (flags & 262144u) != 0u;
            let seed_base = u.i1.y;
            let n_oct = u.i1.z;
            let mode = u.i1.w;
            let contrast = u.p0.x;
            let bright = u.p0.y;
            let sr_rot = u.p0.z;
            let cr_rot = u.p0.w;
            let sz = u.p1.xy;
            let norm = max(u.p1.z, 1e-6);
            let opacity = u.p1.w;
            let blend_orig = u.p2.x;
            let cyc = u.p2.yzw;

            var sum = 0.0;
            var best = 0.0;
            for (var o = 0u; o < n_oct; o++) {
                let r0 = textureLoad(aux, vec2(i32(o), 0), 0);
                let r1 = textureLoad(aux, vec2(i32(o), 1), 0);
                let r2 = textureLoad(aux, vec2(i32(o), 2), 0);
                let dx = pc.x - r0.x;
                let dy = pc.y - r0.y;
                var nu = (dx * cr_rot + dy * sr_rot) / sz.x;
                var nv = (-dx * sr_rot + dy * cr_rot) / sz.y;
                if has_subrot {
                    let s = r0.z;
                    let c = r0.w;
                    let tu = nu * c + nv * s;
                    let tv = -nu * s + nv * c;
                    nu = tu;
                    nv = tv;
                }
                nu = ec_scaled_lattice(nu, r1.x);
                nv = ec_scaled_lattice(nv, r1.x);
                let z = r2.x;
                let seed = seed_base + o;
                if kind >= 4u && kind <= 6u {
                    let k = r2.y;
                    let wa = ec_noise_layer(nu * 0.5, nv * 0.5, r1.w, z + 3.1, seed ^ 0x55u, nt, has_cycle, cyc) - 0.5;
                    let wb = ec_noise_layer(nu * 0.5, nv * 0.5, r1.w, z + 5.7, seed ^ 0xaau, nt, has_cycle, cyc) - 0.5;
                    if kind == 5u {
                        let s = sin(wa * 3.0);
                        let c = cos(wa * 3.0);
                        let tu = nu * c - nv * s;
                        let tv = nu * s + nv * c;
                        nu = tu;
                        nv = tv;
                    } else {
                        nu += wa * 1.5 * k;
                        nv += wb * 1.5 * k;
                    }
                }
                let n = ec_shape(kind, ec_noise_layer(nu, nv, r1.w, z, seed, nt, has_cycle, cyc));
                if kind == 7u {
                    best = max(best, n * r1.y);
                }
                sum += n * r1.y * r1.z;
            }
            var val = select(sum / norm, best, kind == 7u);
            val = ec_overflow((val - 0.5) * contrast + 0.5 + bright, ovf);
            if inv { val = 1.0 - val; }

            let o = ld(p);
            let orig_s = vec4(select(vec3(0.0), enc(o.rgb / o.a), o.a > 1e-6) * o.a, o.a);
            let src_s = vec4(val * opacity, val * opacity, val * opacity, opacity);
            let out_s = ec_noise_blend(orig_s, src_s, mode);
            let k = 1.0 - blend_orig;
            let res_s = orig_s * blend_orig + out_s * o.a * k;
            if res_s.a <= 1e-6 { return vec4(0.0, 0.0, 0.0, max(res_s.a, 0.0)); }
            return vec4(ec_dec(res_s.rgb / res_s.a) * res_s.a, res_s.a);
        }
        case OP_EC_ADD_GRAIN: {
            let flags = u.i1.x;
            let view = flags & 15u;
            let mode = (flags >> 4u) & 15u;
            let mono = (flags & 256u) != 0u;
            let show_box = (flags & 512u) != 0u;
            let seed = u.i1.y;
            let amp = u.p0.x;
            let size = u.p0.y;
            let aspect = u.p0.z;
            let sat = u.p0.w;
            let ch_int = u.p1.xyz;
            let tint_amt = u.p1.w;
            let ch_size = u.p2.xyz;
            let mid = u.p2.w;
            let tint = u.p3.xyz;
            let frame = u.p3.w;
            let tones = u.p4.xyz;
            let bal = u.p5.xyz;
            let pr = u.p6;
            let box_c = u.p7.xyz;

            let orig = ld(p);
            if view == 0u && show_box {
                let near_x = abs(pc.x - pr.x) < 0.75 || abs(pc.x - pr.y) < 0.75;
                let near_y = abs(pc.y - pr.z) < 0.75 || abs(pc.y - pr.w) < 0.75;
                let on_box = (near_x && pc.y >= pr.z - 0.75 && pc.y < pr.w + 0.75) || (near_y && pc.x >= pr.x - 0.75 && pc.x < pr.y + 0.75);
                if on_box {
                    return vec4(ec_dec(box_c), 1.0);
                }
            }
            if view == 0u {
                let inside = pc.x >= pr.x && pc.x < pr.y && pc.y >= pr.z && pc.y < pr.w;
                if !inside {
                    return orig;
                }
            }
            let c = select(vec3(0.0), enc(orig.rgb / orig.a), orig.a > 1e-6);
            let l = clamp(luma709(c), 0.0, 1.0);
            let sh = 1.0 - smoothstep(0.0, mid, l);
            let hi = smoothstep(mid, 1.0, l);
            let md = 1.0 - sh - hi;
            let cb0 = textureLoad(aux, vec2(0, 0), 0).xyz;
            let cb1 = textureLoad(aux, vec2(1, 0), 0).xyz;
            let cb2 = textureLoad(aux, vec2(2, 0), 0).xyz;
            let weight = vec3(
                tones.x * cb0.x * sh + tones.y * cb0.y * md + tones.z * cb0.z * hi,
                tones.x * cb1.x * sh + tones.y * cb1.y * md + tones.z * cb1.z * hi,
                tones.x * cb2.x * sh + tones.y * cb2.y * md + tones.z * cb2.z * hi,
            );
            if view == 1u {
                let wv = clamp(weight, vec3(0.0), vec3(1.0));
                return vec4(ec_dec(wv), 1.0);
            }
            if orig.a <= 1e-6 {
                return orig;
            }
            let fx = f32(p.x);
            let fy = f32(p.y);
            var g = vec3(0.0);
            if mono {
                let s0 = max(size, 0.05);
                let n0 = ec_value_noise(fx / (s0 * aspect), fy / s0, frame, seed) - 0.5;
                g = vec3(n0);
            } else {
                let s0 = max(size * max(ch_size.x, 0.05), 0.05);
                let s1 = max(size * max(ch_size.y, 0.05), 0.05);
                let s2 = max(size * max(ch_size.z, 0.05), 0.05);
                g = vec3(
                    ec_value_noise(fx / (s0 * aspect), fy / s0, frame, seed) - 0.5,
                    ec_value_noise(fx / (s1 * aspect), fy / s1, frame, seed + 101u) - 0.5,
                    ec_value_noise(fx / (s2 * aspect), fy / s2, frame, seed + 202u) - 0.5,
                );
                let gm = (g.x + g.y + g.z) / 3.0;
                g = vec3(gm) + (g - vec3(gm)) * sat;
            }
            if tint_amt > 0.0 {
                let tl = max(luma709(tint), 1e-3);
                g *= vec3(1.0 - tint_amt) + tint_amt * tint / tl;
            }
            g *= bal * amp * ch_int * weight;
            let o_s = vec3(
                ec_grain_blend(c.x, g.x, mode),
                ec_grain_blend(c.y, g.y, mode),
                ec_grain_blend(c.z, g.z, mode),
            );
            return vec4(ec_dec(o_s) * orig.a, orig.a);
        }
        case OP_EC_RADIAL_BLUR: {
            let zoom = u.i1.x != 0u;
            let cx = u.p0.x;
            let cy = u.p0.y;
            let amt = u.p0.z;
            let vx = pc.x - cx;
            let vy = pc.y - cy;
            let maxx = max(f32(s.x) - 0.5, 0.5);
            let maxy = max(f32(s.y) - 0.5, 0.5);
            var acc = vec4<f32>(0.0);
            for (var i = 0; i < 32; i++) {
                let t = f32(i) / 31.0 - 0.5;
                var sx = pc.x;
                var sy = pc.y;
                if zoom {
                    var k = 1.0 + t * amt;
                    if abs(amt) > 2.0 { k = (t + 0.5) * (1.0 + abs(amt) * 0.5); }
                    k = max(k, 0.0);
                    sx = cx + vx * k;
                    sy = cy + vy * k;
                } else {
                    let ang = t * amt * 0.017453292519943295;
                    let sn = sin(ang);
                    let cs = cos(ang);
                    sx = cx + vx * cs - vy * sn;
                    sy = cy + vx * sn + vy * cs;
                }
                acc += sample_bilinear(clamp(sx, 0.5, maxx), clamp(sy, 0.5, maxy)) / 32.0;
            }
            return acc;
        }
        default: {
            let o = ld(p);
            let a = o.a;
            if a <= 1e-6 {
                return o;
            }
            return vec4(color_op(op, o.rgb / a) * a, a);
        }
    }
}

@compute @workgroup_size(16, 16)
fn fx_px(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= u.i0.y || id.y >= u.i0.z {
        return;
    }
    let p = vec2<i32>(id.xy);
    textureStore(dst, p, pixel(u.i0.x, p));
}

// A box pass as a running sum along one row (i1.z = 0) or column (1) per invocation: O(1) per
// pixel for any radius, the arithmetic of `effects::box_rows`.
@compute @workgroup_size(64)
fn fx_run(@builtin(global_invocation_id) id: vec3<u32>) {
    let s = size();
    let vertical = u.i1.z != 0u;
    let n = select(s.x, s.y, vertical);
    let lines = select(s.y, s.x, vertical);
    let line = i32(id.x);
    if line >= lines {
        return;
    }
    let r = i32(u.i1.x);
    let repeat = u.i1.y != 0u;
    let inv = 1.0 / f32(2 * r + 1);
    var acc = vec4(0.0);
    for (var i = -r; i <= r; i++) {
        if repeat || (i >= 0 && i < n) {
            let j = clamp(i, 0, n - 1);
            acc += ld(select(vec2(j, line), vec2(line, j), vertical));
        }
    }
    for (var x = 0; x < n; x++) {
        textureStore(dst, select(vec2(x, line), vec2(line, x), vertical), acc * inv);
        let out_i = x - r;
        let in_i = x + r + 1;
        if repeat || out_i >= 0 {
            let j = clamp(out_i, 0, n - 1);
            acc -= ld(select(vec2(j, line), vec2(line, j), vertical));
        }
        if repeat || in_i < n {
            let j = clamp(in_i, 0, n - 1);
            acc += ld(select(vec2(j, line), vec2(line, j), vertical));
        }
    }
}

fn td_lattice(ix: i32, iy: i32, iz: i32, s: u32) -> f32 {
    var h: u32 = (u32(ix) * 0x27d4eb2du) ^ (u32(iy) * 0x165667b1u) ^ (u32(iz) * 0x9e3779b9u) ^ (s * 0x85ebca6bu);
    h ^= h >> 15u;
    h *= 0x2c1b3c6du;
    h ^= h >> 12u;
    h *= 0x297a2d39u;
    h ^= h >> 15u;
    return f32(h & 0xffffu) / 65535.0;
}

fn td_fade(t: f32) -> f32 {
    return t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
}

fn td_noise_lin_z(x: f32, y: f32, z: f32, s: u32) -> f32 {
    let x0 = floor(x);
    let y0 = floor(y);
    let z0 = floor(z);
    let fx = td_fade(x - x0);
    let fy = td_fade(y - y0);
    let fz = z - z0;
    let ix = i32(x0);
    let iy = i32(y0);
    let iz = i32(z0);
    let c000 = td_lattice(ix, iy, iz, s);
    let c100 = td_lattice(ix + 1, iy, iz, s);
    let c010 = td_lattice(ix, iy + 1, iz, s);
    let c110 = td_lattice(ix + 1, iy + 1, iz, s);
    let c001 = td_lattice(ix, iy, iz + 1, s);
    let c101 = td_lattice(ix + 1, iy, iz + 1, s);
    let c011 = td_lattice(ix, iy + 1, iz + 1, s);
    let c111 = td_lattice(ix + 1, iy + 1, iz + 1, s);
    let a = mix(mix(c000, c100, fx), mix(c010, c110, fx), fy);
    let b = mix(mix(c001, c101, fx), mix(c011, c111, fx), fy);
    return mix(a, b, fz);
}

fn td_fbm(u_coord: f32, v_coord: f32, z: f32, s: u32, octaves: f32, falloff: f32) -> f32 {
    let n_oct = max(i32(ceil(octaves)), 1);
    let frac = octaves - floor(octaves);
    var sum = 0.0;
    var norm = 0.0;
    var amp = 1.0;
    var freq = 1.0;
    for (var o = 0; o < n_oct; o++) {
        let w = select(1.0, frac, o + 1 == n_oct && frac > 0.0);
        sum += td_noise_lin_z(u_coord * freq, v_coord * freq, z + f32(o) * 5.17, s + u32(o) * 101u) * amp * w;
        norm += amp * w;
        amp *= falloff;
        freq *= 2.0;
    }
    return sum / max(norm, 1e-6);
}

fn td_sample_n(u_coord: f32, v_coord: f32, s_off: u32) -> f32 {
    let kind = u.i1.x;
    let seed = u.i1.w + s_off;
    let octaves = u.p1.x;
    let evo = u.p1.y;
    let cycle = u.p1.z;
    let falloff = select(0.5, 0.3, kind >= 3u && kind <= 5u);
    if cycle >= 1.0 {
        let z = evo - cycle * floor(evo / cycle);
        let t = z / cycle;
        return (td_fbm(u_coord, v_coord, z, seed, octaves, falloff) * (1.0 - t)
            + td_fbm(u_coord, v_coord, z - cycle, seed, octaves, falloff) * t) - 0.5;
    }
    return td_fbm(u_coord, v_coord, evo, seed, octaves, falloff) - 0.5;
}

fn ec_turbulent_displace_px(p: vec2<i32>) -> vec4<f32> {
    let amount = u.p0.x;
    if abs(amount) < 1e-9 {
        return ld(p);
    }
    let kind = u.i1.x;
    let pin = u.i1.y;
    let locked = u.i1.z != 0u;
    let td_size = u.p0.y;
    let off = u.p0.zw;
    let s = size();
    let lw = f32(s.x);
    let lh = f32(s.y);
    let pc = vec2<f32>(p) + vec2(0.5);
    let uc = (pc.x - off.x) / td_size;
    let vc = (pc.y - off.y) / td_size;
    var dx = 0.0;
    var dy = 0.0;
    if kind == 1u || kind == 2u || kind == 4u || kind == 5u {
        let e = 0.05;
        let gx = (td_sample_n(uc + e, vc, 0u) - td_sample_n(uc - e, vc, 0u)) / (2.0 * e);
        let gy = (td_sample_n(uc, vc + e, 0u) - td_sample_n(uc, vc - e, 0u)) / (2.0 * e);
        let k = amount * 0.25;
        if kind == 1u || kind == 4u {
            dx = gx * k;
            dy = gy * k;
        } else {
            dx = -gy * k;
            dy = gx * k;
        }
    } else if kind == 6u {
        dy = td_sample_n(uc, vc, 17u) * amount;
    } else if kind == 7u {
        dx = td_sample_n(uc, vc, 0u) * amount;
    } else if kind == 8u {
        let a = td_sample_n(uc, vc, 0u) * amount;
        dx = a;
        dy = a;
    } else {
        dx = td_sample_n(uc, vc, 0u) * amount;
        dy = td_sample_n(uc, vc, 17u) * amount;
    }
    let edge = max(min(lw, lh) * select(0.1, 0.25, locked), 1.0);
    let l = clamp((pc.x - 0.5) / edge, 0.0, 1.0);
    let r = clamp((lw - 0.5 - pc.x) / edge, 0.0, 1.0);
    let t = clamp((pc.y - 0.5) / edge, 0.0, 1.0);
    let bt = clamp((lh - 0.5 - pc.y) / edge, 0.0, 1.0);
    var pk = 1.0;
    if pin == 1u {
        pk = min(min(l, r), min(t, bt));
    } else if pin == 2u {
        pk = min(t, bt);
    } else if pin == 3u {
        pk = min(l, r);
    } else if pin == 4u {
        pk = l;
    } else if pin == 5u {
        pk = t;
    } else if pin == 6u {
        pk = r;
    } else if pin == 7u {
        pk = bt;
    }
    var sx = pc.x + dx * pk;
    var sy = pc.y + dy * pk;
    if locked {
        sx = clamp(sx, 0.5, lw - 0.5);
        sy = clamp(sy, 0.5, lh - 0.5);
    }
    return sample_bilinear(sx, sy);
}
