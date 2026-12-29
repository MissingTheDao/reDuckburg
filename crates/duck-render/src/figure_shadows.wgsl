// The end of the game's shader for what shadows of figures fall on. See figure_shadows.rs.

struct Figure {
    // Axes of the small pictures; the figure's radius, and how far behind it they reach.
    across: vec4<f32>,
    along: vec4<f32>,
    // The way to the light, and how much of it the shadow takes.
    light: vec4<f32>,
    // Its middle, and how far to the left it reaches on its small picture.
    middle: vec4<f32>,
    // How far behind its middle its first point is, as the light sees it, and how far the figure reaches on its own one to the right, down and up.
    picture: vec4<f32>,
    // Left, top and size of its small picture, and left + top * TEXTURE of the ground's.
    places: vec4<f32>,
};
struct Figures {
    count: vec4<f32>,
    all: array<Figure, 8>,
};
@group(2) @binding(2) var small_pictures: texture_2d<f32>;
@group(2) @binding(3) var small_sampler: sampler;

const TEXTURE: f32 = 2048.0;
// The size of all small pictures of the ground.
const PLAIN: f32 = 256.0;
const NOTHING: f32 = 1.0;

// How far away the small picture shows something, from 0 to 1, at a place from -1 to 1.
fn shown(small: vec3<f32>, at: vec2<f32>) -> f32 {
    if (abs(at.x) >= 1.0 || abs(at.y) >= 1.0) { return NOTHING; }
    let texel = textureLoad(small_pictures, vec2<i32>(small.xy + vec2(at.x * 0.5 + 0.5, 0.5 - at.y * 0.5) * small.z), 0);
    return texel.x + texel.y / 255.0;
}

// How much of the light is taken at a place by what is nearer to it than `far`: between the four texels around it.
fn taken(small: vec3<f32>, at: vec2<f32>, far: f32) -> f32 {
    if (abs(at.x) >= 1.0 || abs(at.y) >= 1.0) { return 0.0; }
    let texel = clamp(vec2(at.x * 0.5 + 0.5, 0.5 - at.y * 0.5) * small.z, vec2(1.0), vec2(small.z - 1.0));
    let uv = (small.xy + texel) / TEXTURE;
    let z = textureGather(0, small_pictures, small_sampler, uv) + textureGather(1, small_pictures, small_sampler, uv) / 255.0;
    let near = select(vec4(0.0), vec4(1.0), z < vec4(far));
    let part = fract(texel - 0.5);
    // Below on the left, below on the right, above on the right, above on the left.
    return mix(mix(near.w, near.z, part.x), mix(near.x, near.y, part.x), part.y);
}

// Evenly over a round field.
fn spread(i: i32, count: i32) -> vec2<f32> {
    let r = sqrt((f32(i) + 0.5) / f32(count));
    let a = f32(i) * 2.3999632;
    return r * vec2(cos(a), sin(a));
}

// One look each. `wide_looks`, `narrow_looks` and `ground_looks` take many of them, evenly over a round field: see `looks` in figure_shadows.rs.

// What stands before the ground by less is the ground itself.
const CLOSE: f32 = 0.04;

// How far away the figure is there, and 1 if it is there at all.
fn wide_look(small: vec3<f32>, at: vec2<f32>, place: vec2<f32>, widest: f32, radius: f32, far: f32) -> vec2<f32> {
    let z = shown(small, at + place * widest);
    let there = (2.0 * z - 1.0) * radius;
    if (z < NOTHING && there < far - CLOSE) { return vec2<f32>(there, 1.0); }
    return vec2<f32>(0.0, 0.0);
}

// How much of the light it takes there.
fn narrow_look(small: vec3<f32>, at: vec2<f32>, place: vec2<f32>, soft: f32, nearest: f32) -> vec2<f32> {
    return vec2<f32>(taken(small, at + place * soft, nearest), 0.0);
}

// 1 if nothing else lies before this ground.
// How far below the first ground something may lie and still count as it. More for large figures, whose shadow would break at every root.
const SAME: f32 = 0.25;

fn ground_look(small: vec3<f32>, at: vec2<f32>, place: vec2<f32>, radius: f32, reach: f32, far: f32) -> vec2<f32> {
    if (shown(small, at + place * 0.04 / radius) * reach > far - max(SAME, SAME * radius * 0.6)) { return vec2<f32>(1.0, 0.0); }
    return vec2<f32>(0.0, 0.0);
}

fn shadow_of(i: i32, seen: vec3<f32>, normal: vec3<f32>) -> f32 {
    let f = look.figures.all[i];
    let own = f.places.xyz;
    let ground = vec3(f.places.w % TEXTURE, floor(f.places.w / TEXTURE), PLAIN);
    let radius = f.across.w;
    let reach = f.along.w;
    let way = seen - f.middle.xyz;
    let far = -dot(way, f.light.xyz);
    let at = vec2(dot(way, f.across.xyz), dot(way, f.along.xyz)) / radius;
    let edge = 1.0 + SOFTEST / radius;
    // Nothing of the figure is nearer to the light than its first point.
    if (far < f.picture.x || far > reach || abs(at.x) > edge || abs(at.y) > edge) { return 0.0; }
    let widest = clamp(SOFT + SOFTER * (far + radius), SOFT, SOFTEST) * WIDER / radius;
    // Where even the farthest look meets nothing of the figure. A little more than that, because a small picture has only so many texels.
    let beside = widest + 4.0 / own.z;
    if (at.x < f.middle.w - beside || at.x > f.picture.y + beside || at.y < f.picture.z - beside || at.y > f.picture.w + beside) { return 0.0; }
    // What looks away from the light is dark already.
    let faces = smoothstep(FACES, 0.35, dot(normal, f.light.xyz));
    if (faces == 0.0) { return 0.0; }

    // How far the figure is above this place: the middle of what is seen of it from here. Few looks would give another answer at each pixel, and grain.
    let above = wide_looks(own, at, widest, radius, far);
    let count = above.y;
    if (count == 0.0) { return 0.0; }

    // Only the first ground behind the figure.
    let open = ground_looks(ground, at, radius, reach, far).x;
    if (open == 0.0) { return 0.0; }

    let between = far - above.x / count;

    let soft = clamp(SOFT + SOFTER * between, SOFT, SOFTEST) / radius;
    let nearest = min(((far - CLOSE) / radius + 1.0) * 0.5, 0.9999);
    var dark = f32(SECOND);
    // Where all looks over the wider field met the figure, all over the narrower one will.
    if (count < f32(FIRST)) {
        dark = narrow_looks(own, at, soft, nearest).x;
    }

    // High above the ground it is lost in the light of the sky.
    let near = (1.0 - smoothstep(14.0, 22.0, between)) * mix(1.0, 0.72, smoothstep(0.0, 2.5, between));
    return f.light.w * faces * near * dark / f32(SECOND) * open / f32(GROUND);
}

// Which way the surface looks at this pixel.
fn turned_to_the_eye(seen: vec3<f32>) -> vec3<f32> {
    let normal = normalize(cross(dpdx(seen), dpdy(seen)));
    if (dot(normal, seen) > 0.0) { return -normal; }
    return normal;
}

fn light_left(seen: vec3<f32>, normal: vec3<f32>) -> f32 {
    var left = 1.0;
    for (var i = 0; i < i32(look.figures.count.x); i++) {
        // Where two shadows meet it does not get twice as dark.
        left = min(left, 1.0 - shadow_of(i, seen, normal));
    }
    return left;
}
