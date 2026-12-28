// The end of the game's shader where no shadows of figures can fall.
struct Figures { none: vec4<f32> };

fn turned_to_the_eye(seen: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(0.0);
}

fn light_left(seen: vec3<f32>, normal: vec3<f32>) -> f32 {
    return 1.0;
}
