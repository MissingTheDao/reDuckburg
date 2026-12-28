// The part of the game's shader for shapes that are cut out of their texture: some pixels are not drawn at all. Then the card cannot settle
// the depth before it has worked out the colour, so nothing else is drawn with this.

// How far a shape is there, taken from more texels than usual (a cubic B-spline out of four samples). The textures only know holes
// and no holes; close to the eye their steps become lines and arcs this way.
fn rounded(uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, size: vec2<f32>) -> f32 {
    let at = uv * size - 0.5;
    let f = fract(at);
    let middle = floor(at) + 0.5;
    let g = 1.0 - f;
    let w0 = g * g * g / 6.0;
    let w1 = (4.0 - 6.0 * f * f + 3.0 * f * f * f) / 6.0;
    let w3 = f * f * f / 6.0;
    let w2 = 1.0 - w0 - w1 - w3;
    let first = w0 + w1;
    let second = w2 + w3;
    let low = (middle - 1.0 + w1 / first) / size;
    let high = (middle + 1.0 + w3 / second) / size;
    let a = textureSampleGrad(texels, texel_sampler, vec2(low.x, low.y), dx, dy).a;
    let b = textureSampleGrad(texels, texel_sampler, vec2(high.x, low.y), dx, dy).a;
    let c = textureSampleGrad(texels, texel_sampler, vec2(low.x, high.y), dx, dy).a;
    let d = textureSampleGrad(texels, texel_sampler, vec2(high.x, high.y), dx, dy).a;
    return first.y * (first.x * a + second.x * b) + second.y * (first.x * c + second.x * d);
}

// The texel as its shape has it, with how far the shape is there in the alpha.
fn cut_out(plain: vec4<f32>, in: Corner) -> vec4<f32> {
    var texel = plain;
    if (look.round == 1u) {
        let size = vec2<f32>(textureDimensions(texels));
        let dx = dpdx(in.uv);
        let dy = dpdy(in.uv);
        // Texels for a pixel, in the direction in which they are largest on the screen. From half a pixel's worth on they
        // begin to be seen.
        let a = dx * size;
        let b = dy * size;
        let area = abs(a.x * b.y - a.y * b.x);
        let fewest = area / max(max(length(a), length(b)), 0.0001);
        let share = 1.0 - smoothstep(0.25, 0.5, fewest);
        // Four more reads, which count only close to the eye.
        if (share > 0.0) { texel.a = mix(texel.a, rounded(in.uv, dx, dy, size), share); }
    }
    // How far the shape is there, where it ends, and by how much that changes from this pixel to the next.
    var there = texel.a;
    var limit = 0.5;
    if (look.color_key == 0u) { there = texel.a * in.color.a; limit = look.cutout; }
    let change = fwidth(there);
    if (look.fringe == 1u) {
        if (there >= limit) { discard; }
        // From 1 at the end of the shape down to 0 a pixel farther, and never anything where the texture has nothing.
        let cover = min(1.0 - (limit - there) / max(change, 0.0001), there / limit);
        if (cover <= 0.0) { discard; }
        texel.a = cover;
    } else if (look.color_key == 1u) {
        if (texel.a < 0.5) { discard; }
        texel.a = 1.0;
    }
    return texel;
}

fn left_of(color: f32, texel: f32) -> f32 {
    if (look.fringe == 1u) { return texel; }
    if (color < look.cutout) { discard; }
    return color;
}
