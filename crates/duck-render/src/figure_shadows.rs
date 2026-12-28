//! Shadows in the shape of the figures: what the graphics card needs for them. No GPU in here.
//!
//! Each figure is looked at from its light, twice: itself alone, and the first ground behind it. Both small pictures say how far away
//! from the light something is, and lie side by side in one texture. While the game's picture is drawn, every pixel of the ground asks there whether a figure
//! stands between it and the light, and whether it is itself the first ground behind that figure: nothing falls through a floor.
//!
//! Everything is measured in the space of the camera, as the corners of the picture are.

use crate::frame::{Corner, Run};
use osp_engine::draw::{Blend, Camera, DrawList, FigureShadow, Item, Space, TextureId, Wrap};

/// Pixels of the texture on each side, and how many small pictures lie on a side of it.
pub const TEXTURE: u32 = 2048;
pub const PICTURES: u32 = 8;
/// Figures in one picture. The others are farther away and throw none.
pub const MOST: usize = (PICTURES * PICTURES / 2) as usize;
/// Shadows that can meet on one item; more of them are left out.
pub const MOST_ON_ONE: usize = 8;
/// How far behind a figure's middle the ground can lie.
const REACH: f32 = 16.0;
/// Numbers for each figure in the shader's `Figure`.
pub const NUMBERS: usize = 20;

/// How many looks the shader takes for one pixel: at the figure over a wide field and over a narrow one, and at the first ground. With the
/// shader's name for the number, for the function that takes one look, and for what that one wants to know besides the place.
const LOOKS: [(&str, &str, &[&str], usize); 3] = [
    ("FIRST", "wide", &["widest", "radius", "far"], 24),
    ("SECOND", "narrow", &["soft", "nearest"], 40),
    ("GROUND", "ground", &["radius", "reach", "far"], 5),
];

type Vec3 = [f32; 3];

/// For each kind of look a function that takes all of them and adds up what they give, as text for the shader.
///
/// Their places never change, and the shader works them out anew at every pixel all the same. A table of them made here gives other last digits than
/// the card's own sine and cosine: at a few pixels in the soft edge of a shadow one look of 40 then meets the other side of something, which is 4 to 5
/// steps of 255 (measured at 3440x1440, 27 December 2026).
pub fn looks() -> String {
    let all = |(count, name, wanted, n): (&str, &str, &[&str], usize)| {
        let parameters: String = wanted.iter().map(|w| format!(", {w}: f32")).collect();
        let handed: String = wanted.iter().map(|w| format!(", {w}")).collect();
        format!("const {count}: i32 = {n};\nfn {name}_looks(picture: i32, at: vec2<f32>{parameters}) -> vec2<f32> {{\n    var sum = vec2<f32>(0.0, 0.0);\n    for (var k = 0; k < {n}; k++) {{ sum += {name}_look(picture, at, spread(k, {n}){handed}); }}\n    return sum;\n}}\n")
    };
    LOOKS.into_iter().map(all).collect()
}

/// A corner in one of the small pictures.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SmallCorner {
    pub clip: [f32; 4],
    pub uv: [f32; 2],
}

/// Triangles of one of the small pictures that are drawn together.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// Its place in the texture.
    pub picture: u32,
    /// Its holes count.
    pub texture: Option<(TextureId, [Wrap; 2])>,
    pub corners: std::ops::Range<u32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shadows {
    pub view: usize,
    pub corners: Vec<SmallCorner>,
    pub parts: Vec<Part>,
    pub figures: Vec<[f32; NUMBERS]>,
    /// For every item of the view: whose shadows can fall on it, a bit for each.
    pub on_items: Vec<u32>,
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(v: Vec3) -> Vec3 {
    let length = dot(v, v).sqrt().max(f32::EPSILON);
    v.map(|c| c / length)
}

fn from(a: Vec3, b: Vec3) -> Vec3 {
    [b[0] - a[0], b[1] - a[1], b[2] - a[2]]
}

/// A ball around some points.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Ball {
    middle: Vec3,
    radius: f32,
}

impl Ball {
    fn around<'a>(points: impl Iterator<Item = &'a Corner> + Clone) -> Option<Self> {
        let (mut low, mut high) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for p in points.clone() {
            for i in 0..3 {
                (low[i], high[i]) = (low[i].min(p.seen[i]), high[i].max(p.seen[i]));
            }
        }
        let middle: Vec3 = std::array::from_fn(|i| (low[i] + high[i]) / 2.0);
        let squared = points.map(|p| from(middle, p.seen)).map(|v| dot(v, v)).reduce(f32::max)?;
        Some(Self { middle, radius: squared.sqrt() })
    }
}

/// A figure as its light sees it.
struct Lit {
    ball: Ball,
    to_light: Vec3,
    across: Vec3,
    along: Vec3,
    dark: f32,
}

impl Lit {
    fn new(ball: Ball, to_light: Vec3, dark: f32) -> Self {
        // Any direction that is not the light's own.
        let other = if to_light[1].abs() < 0.9 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] };
        let across = unit(cross(other, to_light));
        // Room for the soft edge of what is sampled beside it.
        let ball = Ball { radius: ball.radius * 1.05, ..ball };
        Self { ball, to_light, across, along: cross(to_light, across), dark }
    }

    /// Across and along the small picture, from -1 to 1, and how far behind the figure's middle.
    fn place(&self, p: Vec3) -> Vec3 {
        let v = from(self.ball.middle, p);
        [dot(v, self.across) / self.ball.radius, dot(v, self.along) / self.ball.radius, -dot(v, self.to_light)]
    }

    /// Whether something in a ball can be the ground behind it.
    fn falls_on(&self, ball: &Ball) -> bool {
        let [x, y, far] = self.place(ball.middle);
        let near = 1.0 + ball.radius / self.ball.radius;
        x.hypot(y) < near * std::f32::consts::SQRT_2 && far > -ball.radius && far < REACH + ball.radius
    }

    /// `[left, right, down, up]`: how far what is drawn of it reaches on its small picture.
    fn numbers(&self, [left, right, down, up]: [f32; 4]) -> [f32; NUMBERS] {
        let ([a, b, c], [d, e, f], [g, h, i], [x, y, z]) = (self.across, self.along, self.to_light, self.ball.middle);
        [a, b, c, self.ball.radius, d, e, f, REACH, g, h, i, self.dark, x, y, z, left, 0.0, right, down, up]
    }
}

fn darker_near(distance: f32, all: f32, none: f32) -> f32 {
    let t = ((none - distance) / (none - all).max(f32::EPSILON)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// `runs` says which corners belong to which item of the view.
pub fn build(list: &DrawList, view: usize, corners: &[Corner], runs: &[Run]) -> Shadows {
    /// From the first of these distances on shadows grow fainter, and at the second there are none.
    const FAR: [f32; 2] = [45.0, 65.0];
    let items = &list.views[view].items;
    let camera = &list.views[view].camera;
    let mut near: Vec<(f32, &FigureShadow, Ball)> = list
        .figure_shadows
        .iter()
        .filter(|f| f.view == view)
        .filter_map(|f| {
            let ball = Ball::around(f.items.clone().flat_map(|i| &corners[runs[i].clone()]))?;
            let distance = dot(ball.middle, ball.middle).sqrt();
            // Behind the eye by more than a shadow is long.
            (distance < FAR[1] && ball.middle[2] > -REACH).then_some((distance, f, ball))
        })
        .collect();
    // Who has no room any more does not go out at once: the last ones are faint already. And who has just come and is still faint
    // counts as farther away, so that nobody is pushed out at once.
    let place_in_line = |(distance, figure, _): &(f32, &FigureShadow, Ball)| distance / figure.dark.max(f32::EPSILON);
    near.sort_by(|a, b| place_in_line(a).total_cmp(&place_in_line(b)));
    let end = near.get(MOST).map_or(f32::INFINITY, place_in_line);

    let mut out = Shadows { view, on_items: vec![0; items.len()], ..Shadows::default() };
    let mut grounds: Vec<Option<Option<Ball>>> = vec![None; items.len()];
    for nearest in near.into_iter().take(MOST) {
        let in_line = if end.is_finite() { darker_near(place_in_line(&nearest), 0.8 * end, end) } else { 1.0 };
        let (distance, figure, ball) = nearest;
        let lit = Lit::new(ball, unit(turned(camera, figure.to_light)), figure.dark * darker_near(distance, FAR[0], FAR[1]) * in_line);
        if lit.dark < 0.01 {
            continue;
        }
        let number = out.figures.len() as u32;
        let picture = 2 * number;
        let (own, parts) = (out.corners.len(), out.parts.len());
        for i in figure.items.clone().filter(|i| is_solid(&items[*i]) && matches!(items[*i].space, Space::World { .. })) {
            let m = &items[i].material;
            let radius = lit.ball.radius;
            let holes = m.texture.filter(|_| m.color_key || m.blend == Blend::Cutout).map(|t| (t, m.wrap));
            out.add(picture, holes, corners[runs[i].clone()].iter().map(|c| {
                let [x, y, far] = lit.place(c.seen);
                SmallCorner { clip: [x, y, (far + radius) / (2.0 * radius), 1.0], uv: c.uv }
            }));
        }
        // One that shows nothing solid reaches nowhere.
        let reaches = out.corners[own..].iter().fold([2.0f32, -2.0, 2.0, -2.0], |[l, r, d, u], c| {
            let [x, y, ..] = c.clip;
            [l.min(x), r.max(x), d.min(y), u.max(y)]
        });
        // Nobody throws a shadow on themselves: that is what the light on them is for. Rooms that fill a picture have shadows among themselves only: theirs
        // would change the game's own picture, and their floor can lie over another one, out of sight.
        let is_own = |item: &Item| item.fills.is_own();
        let fills = !is_own(&items[figure.items.start]);
        for (i, item) in items.iter().enumerate().filter(|(i, item)| item.takes_shadows && is_own(item) != fills && !figure.items.contains(i)) {
            let ball = grounds[i].get_or_insert_with(|| Ball::around(corners[runs[i].clone()].iter()));
            if !ball.is_some_and(|ball| lit.falls_on(&ball)) {
                continue;
            }
            out.on_items[i] |= 1 << number;
            // Grass and railings with holes let the light through, and so does the round spot.
            if !is_solid(item) || item.material.color_key || item.material.blend == Blend::Cutout {
                continue;
            }
            let triangles = corners[runs[i].clone()].as_chunks::<3>().0.iter().map(|t| t.each_ref().map(|c| lit.place(c.seen)));
            let beside = |t: &[Vec3; 3]| {
                (0..2).any(|i| t.iter().all(|p| p[i] < -1.0) || t.iter().all(|p| p[i] > 1.0)) || t.iter().all(|p| p[2] < 0.0) || t.iter().all(|p| p[2] > REACH)
            };
            out.add(picture + 1, None, triangles.filter(|t| !beside(t)).flatten().map(|[x, y, far]| SmallCorner { clip: [x, y, far / REACH, 1.0], uv: [0.0; 2] }));
        }
        if out.on_items.iter().all(|on| on & 1 << number == 0) {
            // Nobody will look at its small pictures.
            out.corners.truncate(own);
            out.parts.truncate(parts);
            continue;
        }
        out.figures.push(lit.numbers(reaches));
    }
    out
}

fn turned(camera: &Camera, v: Vec3) -> Vec3 {
    camera.world_to_view.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
}

fn is_solid(item: &Item) -> bool {
    !item.material.blend.is_sorted() && item.material.depth_write
}

impl Shadows {
    fn add(&mut self, picture: u32, texture: Option<(TextureId, [Wrap; 2])>, corners: impl Iterator<Item = SmallCorner>) {
        let first = self.corners.len() as u32;
        self.corners.extend(corners);
        let end = self.corners.len() as u32;
        match self.parts.last_mut() {
            _ if first == end => {}
            Some(last) if (last.picture, last.texture) == (picture, texture) => last.corners.end = end,
            _ => self.parts.push(Part { picture, texture, corners: first..end }),
        }
    }
}

/// Left, top, width and height of a small picture in pixels of the texture.
pub fn place_of(picture: u32) -> [u32; 4] {
    let size = TEXTURE / PICTURES;
    [picture % PICTURES * size, picture / PICTURES * size, size, size]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::{build as frame_of, Shape};
    use osp_engine::draw::{Material, Rgba8, Vertex, View, IDENTITY};

    const CAMERA: Camera = Camera { world_to_view: IDENTITY, scale: [400.0, 400.0], center: [320.0, 240.0], near: 0.5 };
    const SHAPE: Shape =
        Shape { size: (640, 480), aspect: 4.0 / 3.0, shifted_pixels: false, smooth_cutouts: false, display_at_edges: false, sorted_limit: usize::MAX };

    fn list() -> DrawList {
        let view = View { rect: [0.0, 0.0, 640.0, 480.0], camera: CAMERA, clear: Some(Rgba8::WHITE), items: vec![] };
        DrawList { screen: [640.0, 480.0], views: vec![view], wants_figure_shadows: true, ..Default::default() }
    }

    /// A flat square across the way of the view at a height below the eye.
    fn square(list: &mut DrawList, at: Vec3, half: f32, takes: bool) {
        let corner = |x: f32, z: f32| Vertex { pos: [at[0] + x * half, at[1], at[2] + z * half], uv: [0.0; 2], color: Rgba8::WHITE };
        list.takes_shadows = takes;
        list.push(Space::World { object_to_world: IDENTITY }, Material::default(), &[corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0)], &[[0, 1, 2], [0, 2, 3]]);
    }

    /// The view's y points down: the light comes from above.
    fn figure(list: &mut DrawList, at: Vec3) {
        let first = list.views[0].items.len();
        square(list, at, 1.0, false);
        list.figure_shadows.push(FigureShadow { view: 0, items: first..first + 1, to_light: [0.0, -1.0, 0.0], dark: 0.5 });
    }

    #[test]
    fn the_shader_takes_as_many_looks_as_it_counts_with() {
        let text = looks();
        for (number, name, _, count) in LOOKS {
            assert!(text.contains(&format!("const {number}: i32 = {count};")), "{number}");
            let taken = format!("for (var k = 0; k < {count}; k++) {{ sum += {name}_look(picture, at, spread(k, {count}), ");
            assert_eq!(text.matches(&taken).count(), 1, "{name}");
        }
    }

    #[test]
    fn the_ground_behind_a_figure_is_found_and_nothing_else() {
        let mut l = list();
        figure(&mut l, [0.0, 0.0, 10.0]);
        square(&mut l, [0.0, 2.0, 10.0], 5.0, true);
        square(&mut l, [0.0, -2.0, 10.0], 5.0, true);
        square(&mut l, [0.0, 3.0, 10.0], 5.0, false);
        square(&mut l, [20.0, 2.0, 10.0], 5.0, true);
        let shadows = frame_of(&l, &SHAPE).shadows.expect("a shadow");
        assert_eq!(shadows.figures.len(), 1);
        let ground = &shadows.parts[1];
        assert_eq!((ground.picture, ground.corners.len()), (1, 6), "only the square below: above, beside, and what takes no shadows do not count");
        assert!((shadows.corners[ground.corners.start as usize].clip[2] - 2.0 / REACH).abs() < 1e-6);
        let own = &shadows.corners[..6];
        assert!(own.iter().all(|c| c.clip[..2].iter().all(|v| v.abs() < 1.0) && (c.clip[2] - 0.5).abs() < 1e-6));
    }

    #[test]
    fn the_box_in_which_the_shader_looks_is_as_large_as_the_figure() {
        let mut l = list();
        // Four times as long as it is wide, so that no side can stand for another one.
        let corner = |x: f32, z: f32| Vertex { pos: [2.0 * x, 0.0, 10.0 + 0.5 * z], uv: [0.0; 2], color: Rgba8::WHITE };
        l.push(Space::World { object_to_world: IDENTITY }, Material::default(), &[corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0)], &[[0, 1, 2], [0, 2, 3]]);
        l.figure_shadows.push(FigureShadow { view: 0, items: 0..1, to_light: [0.0, -1.0, 0.0], dark: 0.5 });
        square(&mut l, [0.0, 2.0, 10.0], 5.0, true);
        let shadows = frame_of(&l, &SHAPE).shadows.expect("a shadow");
        let figure = shadows.figures[0];
        let radius = figure[3];
        let [left, right, down, up] = [15, 17, 18, 19].map(|i| figure[i] * radius);
        // Along which way of the view each axis of the small picture lies; both begin a group of four numbers.
        let reach = |axis: usize| (2.0 * figure[axis]).abs() + (0.5 * figure[axis + 2]).abs();
        assert!((right - reach(0)).abs() < 1e-5 && (left + reach(0)).abs() < 1e-5, "{left} {right}");
        assert!((up - reach(4)).abs() < 1e-5 && (down + reach(4)).abs() < 1e-5, "{down} {up}");
        assert!((right - up).abs() > 1.0);
    }

    #[test]
    fn the_nearest_have_shadows_and_the_last_of_them_are_faint() {
        let mut l = list();
        square(&mut l, [0.0, 2.0, 20.0], 60.0, true);
        (0..MOST + 4).rev().for_each(|i| figure(&mut l, [0.0, 0.0, 6.0 + i as f32]));
        let shadows = frame_of(&l, &SHAPE).shadows.expect("shadows");
        let dark: Vec<f32> = shadows.figures.iter().map(|f| f[11]).collect();
        assert!(dark.len() <= MOST && dark.len() >= MOST - 1, "{dark:?}");
        assert_eq!(dark[0], 0.5);
        assert!(dark.windows(2).all(|d| d[0] >= d[1]) && dark[dark.len() - 1] < 0.4, "{dark:?}");
    }

    #[test]
    fn who_comes_faintly_pushes_nobody_out() {
        let mut l = list();
        square(&mut l, [0.0, 2.0, 20.0], 60.0, true);
        (0..MOST).for_each(|i| figure(&mut l, [0.0, 0.0, 6.0 + i as f32]));
        let dark = |l: &DrawList| frame_of(l, &SHAPE).shadows.expect("shadows").figures.iter().map(|f| f[11]).collect::<Vec<_>>();
        let before = dark(&l);
        figure(&mut l, [0.0, 0.0, 6.0]);
        l.figure_shadows.last_mut().expect("just pushed").dark = 0.001;
        assert_eq!(dark(&l), before);
    }

    #[test]
    fn a_thing_throws_on_others_but_not_on_itself() {
        let mut l = list();
        l.takes_shadows = true;
        figure(&mut l, [0.0, 0.0, 10.0]);
        l.views[0].items[0].takes_shadows = true;
        square(&mut l, [0.0, 2.0, 10.0], 5.0, true);
        let shadows = frame_of(&l, &SHAPE).shadows.expect("a shadow");
        assert_eq!(shadows.on_items, [0, 1]);
    }

    #[test]
    fn who_throws_on_nothing_is_not_looked_at_from_the_light() {
        let mut l = list();
        // The first and the last stand above the ground, the one between them, also by its distance, beside it.
        figure(&mut l, [0.0, 0.0, 10.0]);
        figure(&mut l, [11.0, 0.0, 1.0]);
        figure(&mut l, [0.0, 0.0, 12.0]);
        square(&mut l, [0.0, 2.0, 11.0], 5.0, true);
        let shadows = frame_of(&l, &SHAPE).shadows.expect("shadows");
        assert_eq!(shadows.figures.len(), 2);
        assert_eq!(shadows.on_items, [0, 0, 0, 0b11]);
        assert_eq!(shadows.parts.iter().map(|p| p.picture).collect::<Vec<_>>(), [0, 1, 2, 3]);
        assert_eq!(shadows.parts.last().map(|p| p.corners.end as usize), Some(shadows.corners.len()));
    }

    #[test]
    fn nobody_who_wants_none_gets_any() {
        let mut l = list();
        square(&mut l, [0.0, 2.0, 10.0], 5.0, true);
        assert_eq!(frame_of(&l, &SHAPE).shadows, None);
    }
}
