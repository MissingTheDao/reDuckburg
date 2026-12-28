// The part of the game's shader for what has no holes.

fn cut_out(texel: vec4<f32>, in: Corner) -> vec4<f32> {
    return texel;
}

fn left_of(color: f32, texel: f32) -> f32 {
    return color;
}
