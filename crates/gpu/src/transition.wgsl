struct Params {
    image: vec4<f32>,
    direction: vec4<f32>,
    wipe_a: vec4<f32>,
    border_color: vec4<f32>,
    extra0: vec4<f32>,
    extra1: vec4<f32>,
    extra2: vec4<f32>,
    extra3: vec4<f32>,
    extra4: vec4<f32>,
    extra5: vec4<f32>,
}
@group(0) @binding(0) var a: texture_2d<f32>;
@group(0) @binding(1) var b: texture_2d<f32>;
@group(0) @binding(2) var<uniform> params: Params;

const PI: f32 = 3.14159265359;
const FRAC_PI_2: f32 = 1.57079632679;
const TAU: f32 = 6.28318530718;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = array<vec2<f32>, 3>(vec2(-1.0,-1.0), vec2(3.0,-1.0), vec2(-1.0,3.0));
    return vec4(p[i],0.0,1.0);
}
fn pixel(side: u32, at: vec2<u32>) -> vec4<f32> {
    if side == 0u { return textureLoad(a,vec2<i32>(at),0); }
    return textureLoad(b,vec2<i32>(at),0);
}
fn sample_clamped(side: u32, at: vec2<f32>) -> vec4<f32> {
    let f = clamp(at-vec2(0.5), vec2(0.0), params.image.xy-vec2(1.0));
    let lo = vec2<u32>(floor(f));
    let hi = min(lo+vec2(1u), vec2<u32>(params.image.xy)-vec2(1u));
    let k = f-vec2<f32>(lo);
    let va = pixel(side,lo); let vb = pixel(side,vec2(hi.x,lo.y));
    let vc = pixel(side,vec2(lo.x,hi.y)); let vd = pixel(side,hi);
    let top = va+(vb-va)*k.x; let bot = vc+(vd-vc)*k.x;
    return top+(bot-top)*k.y;
}
fn card(side: u32, offset: vec2<f32>, xy: vec2<f32>) -> vec4<f32> {
    // CPU Card::hit order preserves rounding at moving edges.
    let eye = vec3(params.image.xy/2.0, -max(params.image.x,params.image.y)*6.0);
    let ex = vec3(1.0,0.0,0.0); let ey = vec3(0.0,1.0,0.0);
    let d = vec3(xy,0.0)-eye; let rhs = eye-vec3(offset,0.0); let nd = -d;
    let det = dot(ex,cross(ey,nd));
    let local = vec2(dot(rhs,cross(ey,nd)),dot(ex,cross(rhs,nd)))/det;
    let edge = min(min(local.x,params.image.x-local.x),min(local.y,params.image.y-local.y));
    let coverage = clamp(edge+0.5,0.0,1.0);
    if coverage <= 0.0 { return vec4(0.0); }
    return sample_clamped(side,local)*coverage;
}
fn eased(q: f32) -> f32 {
    if q < 0.5 { return 4.0*q*q*q; }
    let v = -2.0*q+2.0;
    return 1.0-v*v*v/2.0;
}
fn rem_euclid(x: f32, m: f32) -> f32 {
    return x - floor(x / m) * m;
}
fn wipe_eval(xy: vec2<f32>, kind: u32) -> vec4<f32> {
    let u = vec2<u32>(xy);
    let pa = pixel(0u, u);
    let pb = pixel(1u, u);
    let p0 = params.wipe_a.y;
    let p1 = params.wipe_a.z;
    let p2 = params.wipe_a.w;
    let avg_scale = (params.image.x + params.image.y) * 0.5;
    var f = 0.0;
    switch kind {
        case 2u: {
            f = xy.x * p0 + xy.y * p1;
        }
        case 3u: {
            let a = rem_euclid(atan2(xy.x - p0, -(xy.y - p1)) - p2, TAU);
            f = a / TAU * avg_scale;
        }
        case 4u: {
            var a = rem_euclid(atan2(xy.y - p1, xy.x - p0) - p2, TAU);
            a = select(min(a, FRAC_PI_2), 0.0, a > PI * 1.5);
            f = a / FRAC_PI_2 * avg_scale;
        }
        case 5u: {
            f = length(xy - vec2(p0, p1));
        }
        case 6u: {
            f = max(abs(xy.x - p0), abs(xy.y - p1) * p2);
        }
        case 7u: {
            f = abs(xy.x - p0) + abs(xy.y - p1) * p2;
        }
        case 8u: {
            let ux = abs(xy.x - p0);
            let vy = abs(xy.y - p1) * p2;
            f = min(max(ux / 0.3, vy), max(ux, vy / 0.3));
        }
        case 9u: {
            if p2 < 0.0 {
                f = abs(xy.x - p0);
            } else {
                f = abs(xy.y - p1) * p2;
            }
        }
        default: {
            f = max(abs(xy.x - p0), abs(xy.y - p1) * p2);
        }
    }
    let d = f - params.direction.z;
    let s = max(params.direction.w, 1e-4);
    let border = params.wipe_a.x;
    let kb = 1.0 - smoothstep(-s, s, d);
    var ko = kb;
    if border > 0.0 {
        ko = max(kb, 1.0 - smoothstep(border - s, border + s, d));
    }
    return pa * (1.0 - ko) + params.border_color * (ko - kb) + pb * kb;
}
fn ease_in(t: f32) -> f32 {
    let c = clamp(t, 0.0, 1.0);
    return c * c * c;
}
fn ease_out(t: f32) -> f32 {
    let v = 1.0 - clamp(t, 0.0, 1.0);
    return 1.0 - v * v * v;
}
fn bell(p: f32) -> f32 {
    let t = 4.0 * p * (1.0 - p);
    return t * t * (3.0 - 2.0 * t);
}
fn line_blur(side: u32, x: f32, y: f32, dx: f32, dy: f32, n: u32) -> vec4<f32> {
    if n <= 1u || (abs(dx) < 1e-4 && abs(dy) < 1e-4) {
        return sample_clamped(side, vec2(x, y));
    }
    var acc = vec4(0.0);
    let denom = max(f32(n - 1u), 1.0);
    for (var i = 0u; i < n; i++) {
        let t = (f32(i) / denom - 0.5) * 2.0;
        acc += sample_clamped(side, vec2(x + dx * t, y + dy * t));
    }
    return acc / f32(n);
}
fn zoom_blur(side: u32, x: f32, y: f32, cx: f32, cy: f32, k: f32, n: u32) -> vec4<f32> {
    let dx = (x - cx) * k * 0.5;
    let dy = (y - cy) * k * 0.5;
    return line_blur(side, x - dx, y - dy, dx, dy, n);
}
fn cross_zoom_eval(xy: vec2<f32>, p: f32) -> vec4<f32> {
    let cx = params.wipe_a.y;
    let cy = params.wipe_a.z;
    let st = params.wipe_a.w;
    let za = 1.0 + 3.0 * st * ease_in(min(p / 0.5, 1.0));
    let zb = 1.0 + 3.0 * st * (1.0 - ease_out(clamp((p - 0.5) / 0.5, 0.0, 1.0)));
    let blur = st * bell(p) * 0.6;
    let n = clamp(u32(ceil(abs(blur * max(params.image.x, params.image.y) * 0.5) * 0.5)), 1u, 40u);
    let k = smoothstep(0.3, 0.7, p);
    var va = vec4(0.0);
    var vb = vec4(0.0);
    if k < 1.0 {
        va = zoom_blur(0u, (xy.x - cx) / za + cx, (xy.y - cy) / za + cy, cx, cy, blur, n);
    }
    if k > 0.0 {
        vb = zoom_blur(1u, (xy.x - cx) / zb + cx, (xy.y - cy) / zb + cy, cx, cy, blur, n);
    }
    return mix(va, vb, k);
}
fn page_peel_back(c: vec4<f32>, light: f32) -> vec4<f32> {
    let m = mix(c, vec4(c.a, c.a, c.a, c.a), 0.6);
    return vec4(m.rgb * light, m.a);
}
fn page_peel_eval(xy: vec2<f32>, p: f32) -> vec4<f32> {
    let w = params.image.x;
    let h = params.image.y;
    let ox = params.wipe_a.y;
    let oy = params.wipe_a.z;
    let r = max(params.wipe_a.w, 1.0);
    let shadow = params.direction.z > 0.5;
    var n = vec2(w * 0.5 - ox, h * 0.5 - oy);
    let nl = max(length(n), 1e-3);
    n = n / nl;
    let smax = abs(w - 2.0 * ox) * abs(n.x) + abs(h - 2.0 * oy) * abs(n.y);
    let f = -1.0 + p * (smax + r * 1.2 + 2.0);
    let s = (xy.x - ox) * n.x + (xy.y - oy) * n.y;
    if s >= f {
        let so = 2.0 * f - s - PI * r;
        let pt = xy - n * (s - so);
        if pt.x >= 0.0 && pt.y >= 0.0 && pt.x < w && pt.y < h {
            return page_peel_back(sample_clamped(0u, pt), 0.95);
        }
    }
    let d = f - s;
    if d >= 0.0 && d < r {
        let phi_b = PI - asin(d / r);
        let pt_b = xy - n * (s - (f - r * phi_b));
        if pt_b.x >= 0.0 && pt_b.y >= 0.0 && pt_b.x < w && pt_b.y < h {
            return page_peel_back(sample_clamped(0u, pt_b), 0.75 + 0.25 * sin(phi_b));
        }
        let phi_f = asin(d / r);
        let pt_f = xy - n * (s - (f - r * phi_f));
        if pt_f.x >= 0.0 && pt_f.y >= 0.0 && pt_f.x < w && pt_f.y < h {
            let c = sample_clamped(0u, pt_f);
            let l = 1.0 - 0.45 * (phi_f / FRAC_PI_2);
            return vec4(c.rgb * l, c.a);
        }
    }
    if s >= f {
        return pixel(0u, vec2<u32>(xy));
    }
    let b = pixel(1u, vec2<u32>(xy));
    if shadow {
        let k = 1.0 - 0.45 * exp(-max(d - r, 0.0) / (r * 1.5)) * smoothstep(0.0, 0.05, p) * (1.0 - smoothstep(0.9, 1.0, p));
        return vec4(b.rgb * k, b.a);
    }
    return b;
}
fn cube_spin_eval(xy: vec2<f32>, p: f32) -> vec4<f32> {
    let w = params.image.x;
    let h = params.image.y;
    let split = w * (1.0 - p);
    var va = vec4(0.0);
    if xy.x < split && (1.0 - p) > 1e-4 {
        let sx = xy.x / (1.0 - p);
        if sx >= 0.0 && sx < w && xy.y >= 0.0 && xy.y < h {
            va = sample_clamped(0u, vec2(sx, xy.y));
        }
    }
    var vb = vec4(0.0);
    if xy.x >= split && p > 1e-4 {
        let sx = (xy.x - split) / max(p, 0.001);
        if sx >= 0.0 && sx < w && xy.y >= 0.0 && xy.y < h {
            vb = sample_clamped(1u, vec2(sx, xy.y));
        }
    }
    return vb + va * (1.0 - vb.a);
}
fn sample_zero(side: u32, at: vec2<f32>) -> vec4<f32> {
    let w = params.image.x;
    let h = params.image.y;
    if at.x < -1.0 || at.y < -1.0 || at.x > w + 1.0 || at.y > h + 1.0 {
        return vec4(0.0);
    }
    let u0 = at.x - 0.5;
    let v0 = at.y - 0.5;
    let x0 = i32(floor(u0));
    let y0 = i32(floor(v0));
    let tx = u0 - f32(x0);
    let ty = v0 - f32(y0);
    let wi = i32(w);
    let hi = i32(h);
    var va = vec4(0.0);
    var vb = vec4(0.0);
    var vc = vec4(0.0);
    var vd = vec4(0.0);
    if x0 >= 0 && y0 >= 0 && x0 < wi && y0 < hi { va = pixel(side, vec2<u32>(u32(x0), u32(y0))); }
    if x0 + 1 >= 0 && y0 >= 0 && x0 + 1 < wi && y0 < hi { vb = pixel(side, vec2<u32>(u32(x0 + 1), u32(y0))); }
    if x0 >= 0 && y0 + 1 >= 0 && x0 < wi && y0 + 1 < hi { vc = pixel(side, vec2<u32>(u32(x0), u32(y0 + 1))); }
    if x0 + 1 >= 0 && y0 + 1 >= 0 && x0 + 1 < wi && y0 + 1 < hi { vd = pixel(side, vec2<u32>(u32(x0 + 1), u32(y0 + 1))); }
    return mix(mix(va, vb, tx), mix(vc, vd, tx), ty);
}
fn tx_luma(c: vec4<f32>) -> f32 {
    return 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
}
fn tx_add_light(c: vec4<f32>, rgb: vec4<f32>, k: f32) -> vec4<f32> {
    return vec4(c.rgb + rgb.rgb * k, min(c.a + max(k, 0.0), 1.0));
}
fn tx_blob(x: f32, y: f32, cx: f32, cy: f32, r: f32) -> f32 {
    let d2 = ((x - cx) * (x - cx) + (y - cy) * (y - cy)) / max(r * r, 1e-6);
    return exp(-d2);
}
fn tx_step(edge: f32, x: f32) -> f32 {
    return clamp((x - edge) / 0.004 + 0.5, 0.0, 1.0);
}
fn tx_hash(x: i32, y: i32, s: u32) -> f32 {
    var h = (u32(x) * 0x8DA6B343u) ^ (u32(y) * 0xD8163841u) ^ (s * 0xCB1AB31Fu) ^ 0x9E3779B9u;
    h = h ^ (h >> 15u);
    h = h * 0x2C1B3C6Du;
    h = h ^ (h >> 12u);
    h = h * 0x297A2D39u;
    h = h ^ (h >> 15u);
    return f32(h >> 8u) / 16777216.0;
}
fn dir_vec() -> vec2<f32> {
    switch u32(params.direction.x) {
        case 1u: { return vec2(-1.0, 0.0); }
        case 2u: { return vec2(0.0, -1.0); }
        case 3u: { return vec2(1.0, 0.0); }
        default: { return vec2(0.0, 1.0); }
    }
}
fn card_clipped(side: u32, offset: vec2<f32>, xy: vec2<f32>, clip_r: vec4<f32>) -> vec4<f32> {
    let eye = vec3(params.image.xy / 2.0, -max(params.image.x, params.image.y) * 6.0);
    let ex = vec3(1.0, 0.0, 0.0);
    let ey = vec3(0.0, 1.0, 0.0);
    let d = vec3(xy, 0.0) - eye;
    let rhs = eye - vec3(offset, 0.0);
    let nd = -d;
    let det = dot(ex, cross(ey, nd));
    let local = vec2(dot(rhs, cross(ey, nd)), dot(ex, cross(rhs, nd))) / det;
    let edge = min(min(local.x - clip_r.x, clip_r.z - local.x), min(local.y - clip_r.y, clip_r.w - local.y));
    let coverage = clamp(edge + 0.5, 0.0, 1.0);
    if coverage <= 0.0 { return vec4(0.0); }
    return sample_clamped(side, local) * coverage;
}
fn over_px(dst: vec4<f32>, src: vec4<f32>) -> vec4<f32> {
    return src + dst * (1.0 - src.a);
}
fn whip_sig(u: f32) -> f32 {
    return 1.0 / (1.0 + exp(-(u - 0.5) * 14.0));
}
fn whip_push_at(xy: vec2<f32>, d: vec2<f32>, travel: f32, e: f32) -> vec4<f32> {
    let w = params.image.x;
    let h = params.image.y;
    let cx = clamp(xy.x, 0.5, w - 0.5);
    let cy = clamp(xy.y, 0.5, h - 0.5);
    let va = card(0u, d * travel * e, vec2(cx, cy));
    let vb = card(1u, d * travel * (e - 1.0), vec2(cx, cy));
    return vb + va * (1.0 - vb.a);
}
fn split_rgb_tx(x: f32, y: f32, off: f32, kk: f32) -> vec4<f32> {
    let g = mix(sample_clamped(0u, vec2(x, y)), sample_clamped(1u, vec2(x, y)), kk);
    if abs(off) < 0.25 { return g; }
    let r = mix(sample_clamped(0u, vec2(x + off, y)), sample_clamped(1u, vec2(x + off, y)), kk);
    let b = mix(sample_clamped(0u, vec2(x - off, y)), sample_clamped(1u, vec2(x - off, y)), kk);
    return vec4(r.r, g.g, b.b, max(g.a, max(r.a, b.a)));
}
fn zoom_blur_eval(xy: vec2<f32>, p: f32, zooms: bool) -> vec4<f32> {
    let cx = params.wipe_a.y;
    let cy = params.wipe_a.z;
    let st = params.wipe_a.w;
    let za = select(1.0 + 0.1 * st * ease_in(p), 1.0 + 3.0 * st * ease_in(min(p / 0.5, 1.0)), zooms);
    let zb = select(1.0 + 0.1 * st * (1.0 - ease_out(p)), 1.0 + 3.0 * st * (1.0 - ease_out(clamp((p - 0.5) / 0.5, 0.0, 1.0))), zooms);
    let blur = st * bell(p) * 0.6;
    let n = clamp(u32(ceil(abs(blur * max(params.image.x, params.image.y) * 0.5) * 0.5)), 1u, 40u);
    let k = smoothstep(0.3, 0.7, p);
    var va = vec4(0.0);
    var vb = vec4(0.0);
    if k < 1.0 {
        va = zoom_blur(0u, (xy.x - cx) / za + cx, (xy.y - cy) / za + cy, cx, cy, blur, n);
    }
    if k > 0.0 {
        vb = zoom_blur(1u, (xy.x - cx) / zb + cx, (xy.y - cy) / zb + cy, cx, cy, blur, n);
    }
    return mix(va, vb, k);
}
@fragment
fn fs(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let p = params.image.z;
    if p <= 0.0 { return pixel(0u,vec2<u32>(at.xy)); }
    if p >= 1.0 { return pixel(1u,vec2<u32>(at.xy)); }
    let kind = u32(params.direction.y);
    let w = params.image.x;
    let h = params.image.y;
    let xy = at.xy;
    let ucoord = vec2<u32>(xy);
    if kind == 11u {
        return cross_zoom_eval(xy, p);
    }
    if kind == 12u {
        return page_peel_eval(xy, p);
    }
    if kind == 13u {
        return cube_spin_eval(xy, p);
    }
    if kind == 14u {
        let pa = max(pixel(0u, ucoord), vec4(0.0));
        let pb = max(pixel(1u, ucoord), vec4(0.0));
        let g = 1.0 / 2.2;
        let v = pow(pa, vec4(g)) * (1.0 - p) + pow(pb, vec4(g)) * p;
        return pow(max(v, vec4(0.0)), vec4(2.2));
    }
    if kind == 15u {
        let ka = min(2.0 * (1.0 - p), 1.0);
        let kb = min(2.0 * p, 1.0);
        return min(pixel(0u, ucoord) * ka + pixel(1u, ucoord) * kb, vec4(1.0));
    }
    if kind == 16u {
        let pa = pixel(0u, ucoord) * min(2.0 * (1.0 - p), 1.0);
        let pb = pixel(1u, ucoord) * min(2.0 * p, 1.0);
        return select(pb, pa, tx_luma(pa) >= tx_luma(pb));
    }
    if kind == 17u {
        let hold = params.wipe_a.y;
        let half = (1.0 - hold) * 0.5;
        let col = params.border_color;
        if p < half { return mix(pixel(0u, ucoord), col, p / half); }
        if p > 1.0 - half { return mix(col, pixel(1u, ucoord), (p - (1.0 - half)) / half); }
        return col;
    }
    if kind == 18u {
        let m = 1.0 - tx_step(p, fract(xy.y / h * 10.0));
        return mix(pixel(0u, ucoord), pixel(1u, ucoord), m);
    }
    if kind == 19u {
        let uu = xy.x / w;
        let vv = xy.y / h;
        let cxv = i32(floor(uu * 8.0)) + i32(floor(vv * 8.0));
        let off = select(0.5, 0.0, (cxv & 1) == 0);
        let m = 1.0 - tx_step(clamp(p * 2.0 - off, 0.0, 1.0), fract(uu * 8.0));
        return mix(pixel(0u, ucoord), pixel(1u, ucoord), m);
    }
    if kind == 20u {
        let soft = params.wipe_a.y;
        let g = clamp((xy.x / w) * 0.7 + (xy.y / h) * 0.3, 0.0, 1.0);
        let m = clamp((p * (1.0 + soft) - g) / soft, 0.0, 1.0);
        return mix(pixel(0u, ucoord), pixel(1u, ucoord), m);
    }
    if kind == 21u {
        let side = select(1u, 0u, p < 0.5);
        let k = max(select((p - 0.5) * 2.0, 1.0 - p * 2.0, p < 0.5), 0.001);
        let sx = (xy.x - w * 0.5) / k + w * 0.5;
        if k > 0.5 {
            return sample_zero(side, vec2(sx, xy.y));
        }
        let span = 0.5 / k;
        let nt = clamp(i32(ceil(span * 2.0)), 2, 8);
        var acc = vec4(0.0);
        for (var i = 0; i < nt; i++) {
            let t = (f32(i) + 0.5) / f32(nt) - 0.5;
            acc += sample_zero(side, vec2(sx + t * span * 2.0, xy.y));
        }
        return acc / f32(nt);
    }
    if kind == 22u {
        let vertical_cut = params.wipe_a.y > 0.5;
        let blur = params.image.w;
        var count = 1u;
        if blur > 0.0 { count = clamp(u32(ceil(blur * 12.0)), 2u, 12u); }
        let hl = select(vec4(0.0, 0.0, w, h * 0.5), vec4(0.0, 0.0, w * 0.5, h), vertical_cut);
        let hr = select(vec4(0.0, h * 0.5, w, h), vec4(w * 0.5, 0.0, w, h), vertical_cut);
        var sum = vec4(0.0);
        for (var s = 0u; s < count; s++) {
            var q = p;
            if count > 1u { q = clamp(p + (f32(s) / f32(count - 1u) - 0.5) * (0.12 * blur), 0.0, 1.0); }
            let e = eased(q);
            let off = select(vec2(0.0, h * 0.5 * e), vec2(w * 0.5 * e, 0.0), vertical_cut);
            var c = pixel(1u, ucoord);
            c = over_px(c, card_clipped(0u, -off, xy, hl));
            c = over_px(c, card_clipped(0u, off, xy, hr));
            sum += c;
        }
        return sum / f32(count);
    }
    if kind == 23u {
        var out_px = pixel(1u, ucoord);
        let ox = w * 0.5 * p;
        let oy = h * 0.5 * p;
        for (var qi = 0; qi < 4; qi++) {
            let sx = select(1.0, -1.0, (qi & 1) == 0);
            let sy = select(1.0, -1.0, qi < 2);
            let qx = select(0.5, 0.0, (qi & 1) == 0);
            let qy = select(0.5, 0.0, qi < 2);
            let src_xy = vec2(xy.x - sx * ox, xy.y - sy * oy);
            let u0 = src_xy.x / w;
            let v0 = src_xy.y / h;
            if u0 >= qx && u0 < qx + 0.5 && v0 >= qy && v0 < qy + 0.5 {
                out_px = over_px(out_px, sample_zero(0u, src_xy));
            }
        }
        return out_px;
    }
    if kind == 24u {
        var out_px = pixel(0u, ucoord);
        for (var i = 0; i < 6; i++) {
            let sign = select(-1.0, 1.0, (i & 1) == 0);
            let src_xy = vec2(xy.x - sign * w * (1.0 - p), xy.y);
            let band = i32(floor((src_xy.y / h) * 6.0));
            if band == i {
                out_px = over_px(out_px, sample_zero(1u, src_xy));
            }
        }
        return out_px;
    }
    if kind == 25u {
        let d = dir_vec();
        let travel = max(dot(abs(d), params.image.xy), 1.0);
        let e = (whip_sig(p) - whip_sig(0.0)) / (whip_sig(1.0) - whip_sig(0.0));
        let len = params.wipe_a.y * bell(p) * travel * 0.18;
        if len < 0.75 {
            return whip_push_at(xy, d, travel, e);
        }
        let n = clamp(u32(ceil(abs(len * 2.0 * 0.5))), 1u, 40u);
        var acc = vec4(0.0);
        let denom = max(f32(n - 1u), 1.0);
        for (var i = 0u; i < n; i++) {
            let t = (f32(i) / denom - 0.5) * 2.0;
            acc += whip_push_at(xy + d * len * t, d, travel, e);
        }
        return acc / f32(n);
    }
    if kind == 26u {
        let amt = params.wipe_a.y;
        let sd = u32(params.wipe_a.z + 0.5);
        let unit = params.wipe_a.w;
        let env = bell(p);
        let k = smoothstep(0.3, 0.7, p);
        let frame = u32(floor(p * 24.0));
        let band_h = max(h / (6.0 + 18.0 * tx_hash(i32(frame), 0, sd)), 1.0);
        let band = i32(floor(xy.y / band_h));
        let r = tx_hash(band, i32(frame), sd);
        let ox = select(0.0, (tx_hash(band, i32(frame), sd + 1u) - 0.5) * amt * env * w * 0.25, r > 0.6);
        let tau = 0.4 + 0.2 * tx_hash(band, 9, sd);
        let kk = select(0.0, 1.0, p > tau) * env + k * (1.0 - env);
        let c = split_rgb_tx(xy.x - ox, xy.y, amt * env * 18.0 * unit * max(r - 0.3, 0.0) * 2.0, kk);
        let bx = i32(floor(xy.x / (24.0 * max(unit, 0.2))));
        let by = i32(floor(xy.y / (12.0 * max(unit, 0.2))));
        if tx_hash(bx, by, sd + frame * 3u) > 1.0 - 0.04 * amt * env {
            let v = tx_hash(bx, by, sd + 77u);
            return mix(c, vec4(v, 1.0 - v, v * 0.5, 1.0), 0.8);
        }
        return c;
    }
    if kind == 27u {
        let inten = params.wipe_a.y;
        let cut = smoothstep(0.45, 0.55, p);
        let f = inten * exp(-pow((p - 0.5) / 0.12, 2.0)) * smoothstep(0.0, 0.2, bell(p));
        return mix(mix(pixel(0u, ucoord), pixel(1u, ucoord), cut), params.border_color, f);
    }
    if kind == 28u {
        return zoom_blur_eval(xy, p, false);
    }
    if kind == 29u {
        let dx = params.wipe_a.y;
        let dy = params.wipe_a.z;
        let len = params.wipe_a.w;
        let n = clamp(u32(ceil(abs(len * 2.0 * 0.5))), 1u, 40u);
        let shift = len * 0.5;
        let k = smoothstep(0.3, 0.7, p);
        var va = vec4(0.0);
        var vb = vec4(0.0);
        if k < 1.0 { va = line_blur(0u, xy.x - dx * shift * p, xy.y - dy * shift * p, dx * len, dy * len, n); }
        if k > 0.0 { vb = line_blur(1u, xy.x + dx * shift * (1.0 - p), xy.y + dy * shift * (1.0 - p), dx * len, dy * len, n); }
        return mix(va, vb, k);
    }
    if kind == 30u {
        let dx = params.wipe_a.y;
        let dy = params.wipe_a.z;
        let amt = params.wipe_a.w;
        let diag = sqrt(w * w + h * h);
        let fx = w * 0.5 + dx * diag * (p - 0.5) * 0.9;
        let fy = h * 0.5 + dy * diag * (p - 0.5) * 0.9;
        let unit = max(h, 1.0);
        let c = mix(pixel(0u, ucoord), pixel(1u, ucoord), smoothstep(0.3, 0.7, p));
        let rx = xy.x - fx;
        let ry = xy.y - fy;
        let along = rx * dx + ry * dy;
        let across = -rx * dy + ry * dx;
        let core = tx_blob(xy.x, xy.y, fx, fy, unit * 0.06) * 3.0 + tx_blob(xy.x, xy.y, fx, fy, unit * 0.35) * 0.6;
        let streak = exp(-abs(across) / (unit * 0.01)) * exp(-abs(along) / (diag * 0.35)) * 1.5;
        let gx = w - fx;
        let gy = h - fy;
        let ghost = tx_blob(xy.x, xy.y, gx, gy, unit * 0.08) * 0.4 + tx_blob(xy.x, xy.y, (gx + fx) * 0.5, (gy + fy) * 0.5, unit * 0.05) * 0.3;
        return tx_add_light(c, params.border_color, (core + streak + ghost) * amt * bell(p));
    }
    if kind == 31u {
        let amt = params.wipe_a.y * bell(p) * 0.7;
        var c = mix(pixel(0u, ucoord), pixel(1u, ucoord), smoothstep(0.3, 0.7, p));
        c = tx_add_light(c, params.extra1, tx_blob(xy.x, xy.y, params.extra0.x, params.extra0.y, params.extra0.z) * amt);
        c = tx_add_light(c, params.extra3, tx_blob(xy.x, xy.y, params.extra2.x, params.extra2.y, params.extra2.z) * amt);
        c = tx_add_light(c, params.extra5, tx_blob(xy.x, xy.y, params.extra4.x, params.extra4.y, params.extra4.z) * amt);
        return c;
    }
    if kind == 32u || kind == 34u {
        return mix(pixel(0u, ucoord), pixel(1u, ucoord), params.wipe_a.y);
    }
    if kind == 33u {
        let c = pixel(0u, ucoord);
        let gl = pixel(1u, ucoord);
        let gain = params.wipe_a.y;
        return vec4(c.rgb + gl.rgb * gain, max(c.a, gl.a * min(gain, 1.0)));
    }
    if kind >= 2u {
        return wipe_eval(xy, kind);
    }
    var direction = vec2(0.0,1.0);
    switch u32(params.direction.x) { case 1u: { direction=vec2(-1.0,0.0); } case 2u: { direction=vec2(0.0,-1.0); } case 3u: { direction=vec2(1.0,0.0); } default: {} }
    let travel = max(dot(abs(direction),params.image.xy),1.0);
    // CPU shutter: 12 taps at full blur, 0.12 timeline fraction exposure.
    let blur = params.image.w; var count=1u;
    if blur > 0.0 { count=clamp(u32(ceil(blur*12.0)),2u,12u); }
    var sum=vec4(0.0);
    for(var s=0u;s<count;s++) {
        var q=p;
        if count>1u { q=clamp(p+(f32(s)/f32(count-1u)-0.5)*(0.12*blur),0.0,1.0); }
        let e=eased(q);
        let va=select(card(0u,direction*travel*e,at.xy), pixel(0u,vec2<u32>(at.xy)), kind == 1u);
        let vb=card(1u,direction*travel*(e-1.0),at.xy);
        sum+=vb+va*(1.0-vb.a);
    }
    return sum*(1.0/f32(count));
}
