// One shader for everything the game draws. Positions arrive in clip space, colours are lit. `cut_out` and `left_of` come from holes.wgsl or
// no_holes.wgsl, `light_left` from figure_shadows.wgsl or no_shadows.wgsl.

struct Unused { view: mat4x4<f32>, proj: mat4x4<f32>, screen: vec4<f32> };
@group(0) @binding(0) var<uniform> unused: Unused;

struct Look {
    fog_color: vec4<f32>,
    // Depth where the fog begins, density per depth, depth of its end, density from there on.
    fog_line: vec4<f32>,
    // Fog: 0 none, 1 from the corners, 2 at every pixel.
    fog: u32,
    // Texels under this alpha are left out; 0 keeps all.
    cutout: f32,
    // 1: texels in the key colour have alpha 0 and are left out.
    color_key: u32,
    // 1: the texture alone, without the colour of the corners.
    texture_only: u32,
    // 1: only the edge of a cut-out shape, see `Part::Fringe`.
    fringe: u32,
    // 1: a cut-out shape of which single texels can be seen gets a round outline.
    round: u32,
    // 1: lies over the picture and lets it through. If shadows fall there it is one itself.
    lies_over: u32,
    pad1: u32,
    // Who throws a shadow here; this and `light_left` come from one of two files behind this one.
    figures: Figures,
};
@group(1) @binding(0) var<uniform> look: Look;
@group(2) @binding(0) var texels: texture_2d<f32>;
@group(2) @binding(1) var texel_sampler: sampler;

struct Corner {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) uv: vec2<f32>,
    // Where the camera sees it, and fog density.
    @location(2) seen: vec3<f32>,
    @location(3) fog: f32,
};

@vertex
fn corner(@location(0) clip: vec4<f32>, @location(2) color: vec4<f32>, @location(3) uv: vec2<f32>,
          @location(4) seen_fog: vec4<f32>) -> Corner {
    return Corner(clip, color, uv, seen_fog.xyz, seen_fog.w);
}

@fragment
fn pixel(in: Corner) -> @location(0) vec4<f32> {
    // First of all, because it looks at the pixels beside this one.
    let normal = turned_to_the_eye(in.seen);
    var texel = textureSample(texels, texel_sampler, in.uv);
    texel = cut_out(texel, in);
    var color = texel * in.color;
    if (look.texture_only == 1u) { color = texel; }
    color.a = left_of(color.a, texel.a);
    // Shadows cost the most by far, so they come last: not for a pixel that is left out, nor for one of a layer that lets everything through.
    var left = 1.0;
    if (look.lies_over == 0u || color.a > 0.0) { left = light_left(in.seen, normal); }

    if (look.lies_over == 0u) {
        color = vec4(color.rgb * left, color.a);
    } else if (left < 1.0) {
        // Below it the light is less already. Together they shall be as dark as the darker one, and not darker.
        color.a = max(1.0 - (1.0 - color.a) / max(left, 0.001), 0.0);
    }

    var density = 0.0;
    if (look.fog == 1u) {
        density = in.fog;
    } else if (look.fog == 2u) {
        density = clamp((in.seen.z - look.fog_line.x) * look.fog_line.y, 0.0, 1.0);
        if (in.seen.z >= look.fog_line.z) { density = look.fog_line.w; }
    }
    return vec4<f32>(mix(color.rgb, look.fog_color.rgb, density), color.a);
}
