// Signed distance from `p` (relative to the center) to a rectangle of half size `half`
// with corner radii `r` (top left, top right, bottom right, bottom left; y points down).
fn sd_round_rect(p: vec2f, half: vec2f, r: vec4f) -> f32 {
    var rr = r.x;
    if (p.x >= 0.0) {
        if (p.y < 0.0) { rr = r.y; } else { rr = r.z; }
    } else if (p.y >= 0.0) {
        rr = r.w;
    }
    rr = min(rr, min(half.x, half.y));
    let q = abs(p) - half + vec2f(rr);
    return min(max(q.x, q.y), 0.0) + length(max(q, vec2f(0.0))) - rr;
}

// How much of the pixel at `p` lies inside the rounded rectangle `rect` (x, y, w, h).
fn coverage_rr(p: vec2f, rect: vec4f, radii: vec4f) -> f32 {
    let half = rect.zw * 0.5;
    let d = sd_round_rect(p - (rect.xy + half), half, radii);
    return clamp(0.5 - d, 0.0, 1.0);
}

// A clip whose width is negative clips nothing.
fn clip_coverage(p: vec2f, rect: vec4f, radii: vec4f) -> f32 {
    if (rect.z < 0.0) {
        return 1.0;
    }
    return coverage_rr(p, rect, radii);
}
