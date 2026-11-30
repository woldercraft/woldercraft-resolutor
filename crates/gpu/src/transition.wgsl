struct Params {
    image: vec4<f32>,
    direction: vec4<f32>,
    wipe_a: vec4<f32>,
    border_color: vec4<f32>,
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
@fragment
fn fs(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let p = params.image.z;
    if p <= 0.0 { return pixel(0u,vec2<u32>(at.xy)); }
    if p >= 1.0 { return pixel(1u,vec2<u32>(at.xy)); }
    let kind = u32(params.direction.y);
    if kind == 11u {
        return cross_zoom_eval(at.xy, p);
    }
    if kind == 12u {
        return page_peel_eval(at.xy, p);
    }
    if kind == 13u {
        return cube_spin_eval(at.xy, p);
    }
    if kind >= 2u {
        return wipe_eval(at.xy, kind);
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
