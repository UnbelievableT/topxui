struct Uniforms {
    viewport: vec2f,
    offset: vec2f,
    clip_rect: vec4f,
    clip_radii: vec4f,
};

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(1) @binding(0) var mask_atlas: texture_2d<f32>;
@group(1) @binding(1) var color_atlas: texture_2d<f32>;

struct Instance {
    @location(0) rect: vec4f,
    @location(1) radii: vec4f,
    @location(2) color0: vec4f,
    @location(3) color1: vec4f,
    @location(4) border_color: vec4f,
    @location(5) border: vec4f,
    @location(6) params: vec4f,
    @location(7) clip_rect: vec4f,
    @location(8) clip_radii: vec4f,
    @location(9) kind: vec4u,
};

struct Varyings {
    @builtin(position) position: vec4f,
    @location(0) p: vec2f,
    @location(1) @interpolate(flat) rect: vec4f,
    @location(2) @interpolate(flat) radii: vec4f,
    @location(3) @interpolate(flat) color0: vec4f,
    @location(4) @interpolate(flat) color1: vec4f,
    @location(5) @interpolate(flat) border_color: vec4f,
    @location(6) @interpolate(flat) border: vec4f,
    @location(7) @interpolate(flat) params: vec4f,
    @location(8) @interpolate(flat) clip_rect: vec4f,
    @location(9) @interpolate(flat) clip_radii: vec4f,
    @location(10) @interpolate(flat) kind: vec4u,
};

const KIND_QUAD: u32 = 0u;
const KIND_SHADOW: u32 = 1u;
const KIND_MASK_GLYPH: u32 = 2u;
const KIND_COLOR_GLYPH: u32 = 3u;

@vertex
fn vs(@builtin(vertex_index) vi: u32, inst: Instance) -> Varyings {
    let rect = vec4f(inst.rect.xy + u.offset, inst.rect.zw);
    var pad = 1.0;
    if (inst.kind.x == KIND_SHADOW) {
        pad = 3.0 * inst.params.x + 1.0;
    } else if (inst.kind.x >= KIND_MASK_GLYPH) {
        pad = 0.0;
    }
    let bounds = vec4f(rect.xy - vec2f(pad), rect.zw + vec2f(2.0 * pad));
    let corner = vec2f(f32(vi & 1u), f32((vi >> 1u) & 1u));
    let p = bounds.xy + corner * bounds.zw;

    var out: Varyings;
    out.position = vec4f(p.x / u.viewport.x * 2.0 - 1.0, 1.0 - p.y / u.viewport.y * 2.0, 0.0, 1.0);
    out.p = p;
    out.rect = rect;
    out.radii = inst.radii;
    out.color0 = inst.color0;
    out.color1 = inst.color1;
    if (inst.kind.x == KIND_SHADOW && inst.params.z > 0.5) {
        out.color1 = vec4f(inst.color1.xy + u.offset, inst.color1.zw);
    }
    out.border_color = inst.border_color;
    out.border = inst.border;
    out.params = inst.params;
    out.clip_rect = inst.clip_rect;
    if (inst.clip_rect.z >= 0.0) {
        out.clip_rect = vec4f(inst.clip_rect.xy + u.offset, inst.clip_rect.zw);
    }
    out.clip_radii = inst.clip_radii;
    out.kind = inst.kind;
    return out;
}

fn gaussian(x: f32, sigma: f32) -> f32 {
    return exp(-(x * x) / (2.0 * sigma * sigma)) / (2.5066282746 * sigma);
}

fn erf2(x: vec2f) -> vec2f {
    let s = sign(x);
    let a = abs(x);
    var r = 1.0 + (0.278393 + (0.230389 + 0.078108 * (a * a)) * a) * a;
    r = r * r;
    return s - s / (r * r);
}

// The blurred coverage of one horizontal line of a rounded box (after Evan Wallace,
// "Fast Rounded Rectangle Shadows").
fn shadow_x(x: f32, y: f32, sigma: f32, corner: f32, half: vec2f) -> f32 {
    let delta = min(half.y - corner - abs(y), 0.0);
    let curved = half.x - corner + sqrt(max(0.0, corner * corner - delta * delta));
    let integral = 0.5 + 0.5 * erf2((vec2f(x) + vec2f(-curved, curved)) * (0.7071067812 / sigma));
    return integral.y - integral.x;
}

fn shadow_coverage(p: vec2f, rect: vec4f, radii: vec4f, sigma: f32) -> f32 {
    let half = rect.zw * 0.5;
    let q = p - (rect.xy + half);
    var corner = radii.x;
    if (q.x >= 0.0) {
        if (q.y < 0.0) { corner = radii.y; } else { corner = radii.z; }
    } else if (q.y >= 0.0) {
        corner = radii.w;
    }
    corner = min(corner, min(half.x, half.y));
    let low = q.y - half.y;
    let high = q.y + half.y;
    let start = clamp(-3.0 * sigma, low, high);
    let end = clamp(3.0 * sigma, low, high);
    let step = (end - start) / 4.0;
    var y = start + step * 0.5;
    var value = 0.0;
    for (var i = 0; i < 4; i++) {
        value += shadow_x(q.x, q.y - y, sigma, corner, half) * gaussian(y, sigma) * step;
        y += step;
    }
    return value;
}

@fragment
fn fs(v: Varyings) -> @location(0) vec4f {
    var color = vec4f(0.0);
    if (v.kind.x == KIND_QUAD) {
        let outer = coverage_rr(v.p, v.rect, v.radii);
        var fill = v.color0;
        if (v.params.y > 0.5) {
            let a = v.params.x;
            let dir = vec2f(sin(a), -cos(a));
            let len = abs(v.rect.z * sin(a)) + abs(v.rect.w * cos(a));
            let center = v.rect.xy + v.rect.zw * 0.5;
            let t = clamp(dot(v.p - center, dir) / max(len, 0.0001) + 0.5, 0.0, 1.0);
            fill = mix(v.color0, v.color1, t);
        }
        let bw = v.border;
        if (max(max(bw.x, bw.y), max(bw.z, bw.w)) > 0.0) {
            let inner_rect = vec4f(
                v.rect.x + bw.w,
                v.rect.y + bw.x,
                max(v.rect.z - bw.w - bw.y, 0.0),
                max(v.rect.w - bw.x - bw.z, 0.0),
            );
            let ir = max(
                v.radii - vec4f(max(bw.w, bw.x), max(bw.y, bw.x), max(bw.y, bw.z), max(bw.w, bw.z)),
                vec4f(0.0),
            );
            var inner = 0.0;
            if (inner_rect.z > 0.0 && inner_rect.w > 0.0) {
                inner = coverage_rr(v.p, inner_rect, ir);
            }
            let b = 1.0 - inner;
            fill = fill * (1.0 - b * v.border_color.a) + v.border_color * b;
        }
        color = fill * outer;
    } else if (v.kind.x == KIND_SHADOW) {
        let sigma = v.params.x;
        var a = 0.0;
        if (sigma < 0.5) {
            a = coverage_rr(v.p, v.rect, v.radii);
        } else {
            a = shadow_coverage(v.p, v.rect, v.radii, sigma);
        }
        if (v.params.z > 0.5) {
            a *= 1.0 - coverage_rr(v.p, v.color1, v.border);
        }
        color = v.color0 * a;
    } else if (v.kind.x == KIND_MASK_GLYPH) {
        let t = vec2i(v.color1.xy + floor(v.p - v.rect.xy));
        color = v.color0 * textureLoad(mask_atlas, t, 0).r;
    } else if (v.kind.x == KIND_COLOR_GLYPH) {
        let t = vec2i(v.color1.xy + floor(v.p - v.rect.xy));
        color = textureLoad(color_atlas, t, 0) * v.color0.a;
    }
    color *= clip_coverage(v.p, v.clip_rect, v.clip_radii) * clip_coverage(v.p, u.clip_rect, u.clip_radii);
    return color;
}
