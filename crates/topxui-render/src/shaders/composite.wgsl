// Draws a texture (an isolated layer or a blurred backdrop) into its parent.
struct Composite {
    viewport: vec2f,
    size: vec2f,
    // The local-to-target transform: a, b, c, d and then tx, ty.
    m0: vec4f,
    m1: vec4f,
    // The texture's rectangle in its own uv space.
    src_uv: vec4f,
    // The rounded rectangle that masks the drawing, in local pixels.
    mask_rect: vec4f,
    mask_radii: vec4f,
    clip_rect: vec4f,
    clip_radii: vec4f,
    opacity: vec4f,
};

@group(0) @binding(0) var<uniform> c: Composite;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;

struct Varyings {
    @builtin(position) position: vec4f,
    @location(0) local: vec2f,
    @location(1) target_p: vec2f,
};

@vertex
fn vs(@builtin(vertex_index) vi: u32) -> Varyings {
    let corner = vec2f(f32(vi & 1u), f32((vi >> 1u) & 1u));
    let local = corner * (c.size + vec2f(2.0)) - vec2f(1.0);
    let t = vec2f(
        c.m0.x * local.x + c.m0.z * local.y + c.m1.x,
        c.m0.y * local.x + c.m0.w * local.y + c.m1.y,
    );
    var out: Varyings;
    out.position = vec4f(t.x / c.viewport.x * 2.0 - 1.0, 1.0 - t.y / c.viewport.y * 2.0, 0.0, 1.0);
    out.local = local;
    out.target_p = t;
    return out;
}

@fragment
fn fs(v: Varyings) -> @location(0) vec4f {
    let uv = c.src_uv.xy + clamp(v.local / c.size, vec2f(0.0), vec2f(1.0)) * c.src_uv.zw;
    let color = textureSampleLevel(tex, samp, uv, 0.0);
    let mask = coverage_rr(v.local, c.mask_rect, c.mask_radii);
    return color * mask * c.opacity.x * clip_coverage(v.target_p, c.clip_rect, c.clip_radii);
}
