// A figure, or the ground behind it, as the light sees it: only how far away it is, in 16 bits.

struct Unused { view: mat4x4<f32>, proj: mat4x4<f32>, screen: vec4<f32> };
@group(0) @binding(0) var<uniform> unused: Unused;
// Texels under this alpha are holes.
struct Holes { limit: vec4<f32> };
@group(1) @binding(0) var<uniform> holes: Holes;
@group(2) @binding(0) var texels: texture_2d<f32>;
@group(2) @binding(1) var texel_sampler: sampler;

struct Corner {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn corner(@location(0) clip: vec4<f32>, @location(3) uv: vec2<f32>) -> Corner {
    return Corner(clip, uv);
}

@fragment
fn pixel(in: Corner) -> @location(0) vec4<f32> {
    if (textureSample(texels, texel_sampler, in.uv).a < holes.limit.x) { discard; }
    let far = in.clip.z * 255.0;
    return vec4(floor(far) / 255.0, fract(far), 0.0, 1.0);
}
