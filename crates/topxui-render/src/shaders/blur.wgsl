// One pass of a separable Gaussian blur, or a plain resampling copy when `taps` is 0.
struct Blur {
    src_uv: vec4f,
    texel: vec2f,
    sigma: f32,
    taps: f32,
};

@group(0) @binding(0) var<uniform> b: Blur;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;

struct Varyings {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
};

@vertex
fn vs(@builtin(vertex_index) vi: u32) -> Varyings {
    let corner = vec2f(f32(vi & 1u), f32((vi >> 1u) & 1u));
    var out: Varyings;
    out.position = vec4f(corner.x * 2.0 - 1.0, 1.0 - corner.y * 2.0, 0.0, 1.0);
    out.uv = corner;
    return out;
}

@fragment
fn fs(v: Varyings) -> @location(0) vec4f {
    let uv = b.src_uv.xy + v.uv * b.src_uv.zw;
    let n = i32(b.taps);
    if (n == 0) {
        return textureSampleLevel(tex, samp, uv, 0.0);
    }
    var sum = vec4f(0.0);
    var weights = 0.0;
    for (var i = -n; i <= n; i++) {
        let x = f32(i);
        let w = exp(-(x * x) / (2.0 * b.sigma * b.sigma));
        sum += textureSampleLevel(tex, samp, uv + b.texel * x, 0.0) * w;
        weights += w;
    }
    return sum / weights;
}
