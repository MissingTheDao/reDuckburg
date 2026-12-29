//! From a [`DrawList`] to triangles in clip space, in the order they are drawn. No GPU in here.
//!
//! The original's picture is 4:3 in every one of its screen modes, also in those whose pixels are not square then (1280x1024).
//! In a wider picture a view that spans the original's whole width is opened to both sides
//! at the same scale; smaller views stay in the middle and keep their shape.

use crate::figure_shadows::{self, Shadows};
use osp_engine::draw::{
    transform,
    sort_step, Anchor, Blend, Camera, Cull, DrawList, Fills, Fog, Item, Material, Space, TextureId, Vertex, View, Wrap,
};

/// What the GPU gets per corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Corner {
    /// Clip space. Depth is `near / z`: 1 at the near plane, 0 at infinity, so nearer is larger.
    pub clip: [f32; 4],
    pub uv: [f32; 2],
    /// Where the camera sees it: right, down, ahead. Of something flat only the last one counts.
    pub seen: [f32; 3],
    /// Density.
    pub fog: f32,
    pub color: [u8; 4],
}

/// Shapes cut out of a texture are drawn in two parts, so that their edges are smooth.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Part {
    #[default]
    Whole,
    /// What is surely inside: opaque, drawn at once.
    Solid,
    /// The edge around that, one pixel wide: lets through what is behind it, so it is sorted like glass.
    Fringe,
}

/// Who may draw where, in a view that is filled up: see [`DrawList::fills`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Any,
    /// It marks its pixels.
    Marks,
    /// It only shows where there is no mark.
    Unmarked,
    /// Nor in the middle of the picture, as wide as the original's.
    UnmarkedBeside,
}

/// The part of a [`Material`] that decides whether two runs of triangles can be drawn together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    pub texture: Option<TextureId>,
    pub blend: Blend,
    pub cull: Cull,
    pub wrap: [Wrap; 2],
    pub color_key: bool,
    pub depth_test: bool,
    pub depth_write: bool,
    /// Number in [`Frame::fogs`].
    pub fog: Option<u8>,
    pub part: Part,
    /// Whose shadows fall on it: bits, as in [`Shadows::on_items`].
    pub shadows: u32,
    pub place: Place,
}

/// The corners of one item.
pub type Run = std::ops::Range<usize>;

impl State {
    fn of(material: &Material) -> Self {
        Self {
            texture: material.texture,
            blend: material.blend,
            cull: material.cull,
            wrap: material.wrap,
            color_key: material.color_key,
            depth_test: material.depth_test,
            // The original never writes depth while it draws the sorted triangles, and never fogs the adding ones.
            depth_write: material.depth_write && !material.blend.is_sorted(),
            fog: material.fog.filter(|_| material.blend != Blend::Add),
            part: Part::Whole,
            shadows: 0,
            place: Place::Any,
        }
    }

    /// One of each kind that needs a pipeline of its own.
    pub fn all() -> impl Iterator<Item = Self> {
        let blends = [Blend::Opaque, Blend::Cutout, Blend::Alpha, Blend::Add];
        let culls = [Cull::None, Cull::Clockwise, Cull::CounterClockwise];
        let flags = [(false, false), (false, true), (true, false), (true, true)];
        blends.into_iter().flat_map(move |blend| {
            culls.into_iter().flat_map(move |cull| {
                flags.into_iter().flat_map(move |(depth_test, depth_write)| {
                    // Those with a colour key are drawn by another program.
                    [false, true].map(|color_key| Self::of(&Material { blend, cull, depth_test, depth_write, color_key, ..Material::default() }))
                })
            })
        })
    }

    /// Those of them that a view needs which is filled up.
    pub fn all_that_fill() -> impl Iterator<Item = Self> {
        Self::all().filter(|s| s.depth_test && s.depth_write != s.blend.is_sorted()).flat_map(|state| {
            let marks = (!state.blend.is_sorted()).then_some(Self { place: Place::Marks, ..state });
            marks.into_iter().chain([Place::Unmarked, Place::UnmarkedBeside].map(|place| Self { place, ..state }))
        })
    }

    fn is_cut_out(&self) -> bool {
        self.blend == Blend::Cutout || self.color_key && !self.blend.is_sorted()
    }

    /// Whether some of its pixels are not drawn at all. Glass can have holes, too.
    pub fn has_holes(&self) -> bool {
        self.blend == Blend::Cutout || self.color_key
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Batch {
    pub state: State,
    pub indices: std::ops::Range<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ViewFrame {
    /// Left, top, width, height in parts of the picture.
    pub rect: [f32; 4],
    pub clear: Option<[u8; 4]>,
    pub batches: Vec<Batch>,
}

impl ViewFrame {
    pub fn covers_all(&self) -> bool {
        self.rect == [0.0, 0.0, 1.0, 1.0]
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    pub views: Vec<ViewFrame>,
    pub fogs: Vec<Fog>,
    pub corners: Vec<Corner>,
    pub indices: Vec<u32>,
    /// Sorted triangles left out because of the limit.
    pub dropped: usize,
    /// Some view is filled up: see [`Place`].
    pub has_marks: bool,
    /// How much of the width the middle takes, if something keeps out of it.
    pub middle: Option<f32>,
    pub shadows: Option<Shadows>,
}

impl Frame {
    /// Where the depth counts in a view: around everything that is tested against it, in parts of the picture, as [`ViewFrame::rect`].
    /// `None` if nothing is.
    pub fn depth_counts_in(&self, view: &ViewFrame) -> Option<[f32; 4]> {
        let tested = view.batches.iter().filter(|b| b.state.depth_test);
        let corners = tested.flat_map(|b| &self.indices[b.indices.start as usize..b.indices.end as usize]).map(|i| self.corners[*i as usize].clip);
        let mut all: Option<[f32; 4]> = None;
        for [x, y, _, w] in corners {
            // What reaches behind the eye can be anywhere.
            if w <= 0.0 {
                return Some(view.rect);
            }
            let [x, y] = [(x / w + 1.0) / 2.0, (1.0 - y / w) / 2.0].map(|v| v.clamp(0.0, 1.0));
            let [left, top, right, bottom] = all.unwrap_or([x, y, x, y]);
            all = Some([left.min(x), top.min(y), right.max(x), bottom.max(y)]);
        }
        all.map(|[left, top, right, bottom]| [left, top, right - left, bottom - top])
    }
}

/// How the picture relates to the original's screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    /// Pixels of the picture.
    pub size: (u32, u32),
    /// Width by height of the picture as it is seen.
    pub aspect: f32,
    /// Pixel centres on whole numbers, as in the original's graphics system.
    pub shifted_pixels: bool,
    /// Cut-out shapes in two parts, see [`Part`].
    pub smooth_cutouts: bool,
    /// The display over the picture reaches to the edges of a wide one.
    pub display_at_edges: bool,
    /// Sorted triangles kept per view.
    pub sorted_limit: usize,
}

/// Fog density at a view depth, as the original's driver computes it: a straight line through the two given points that
/// goes on in front of `near` until it reaches zero, and `density[1]` from `far` on.
pub fn fog_density(fog: &Fog, depth: f32) -> f32 {
    let [first, last] = fog.density;
    if depth >= fog.far {
        return last;
    }
    let length = fog.far - fog.near;
    if length == 0.0 {
        return 0.0;
    }
    let start = if first == 0.0 { fog.near } else { (last * fog.near - first * fog.far) / (last - first) };
    if depth <= start {
        return 0.0;
    }
    ((depth - start) * (last - first) / length).clamp(0.0, 1.0)
}


/// Maps positions on the original's screen to clip space for one view.
struct Screen {
    size: [f32; 2],
    /// Width of the picture in the original's pixels, and how much of it lies left of the original's screen.
    width: f32,
    side: f32,
    /// Added in clip units per unit of w.
    shift: [f32; 2],
    left_top: [f32; 2],
    full_width: bool,
}

impl Screen {
    fn new(list: &DrawList, view: &View, shape: &Shape) -> Self {
        let size = list.screen;
        let (w, h) = (shape.size.0 as f32, shape.size.1 as f32);
        let width = size[0] * shape.aspect / (4.0 / 3.0);
        let half_pixel = if shape.shifted_pixels { [1.0 / w, -1.0 / h] } else { [0.0; 2] };
        Self {
            size,
            width,
            side: (width - size[0]) / 2.0,
            shift: half_pixel,
            left_top: [view.rect[0], view.rect[1]],
            full_width: view.rect[0] <= 0.0 && view.rect[0] + view.rect[2] >= size[0],
        }
    }

    /// `at` is a position in the viewport times `w`.
    fn clip(&self, at: [f32; 2], w: f32, z: f32) -> [f32; 4] {
        let x = at[0] + (self.left_top[0] + self.side) * w;
        let y = at[1] + self.left_top[1] * w;
        [2.0 * x / self.width - w + self.shift[0] * w, w - 2.0 * y / self.size[1] + self.shift[1] * w, z, w]
    }

    fn world(&self, camera: &Camera, v: [f32; 3], decal: bool) -> [f32; 4] {
        let at = [0, 1].map(|i| v[i] * camera.scale[i] + camera.center[i] * v[2]);
        let pull = if decal { DECAL_PULL * 4.0 * camera.near } else { 0.0 };
        self.clip(at, v[2], camera.near + pull * v[2])
    }

    fn flat(&self, pos: [f32; 3], anchor: Anchor, depth: f32, near: f32) -> [f32; 4] {
        let side = if self.full_width { self.side } else { 0.0 };
        let x = match anchor {
            Anchor::Center => pos[0],
            Anchor::Left => pos[0] - side,
            Anchor::Right => pos[0] + side,
            Anchor::Stretch => pos[0] * (self.size[0] + 2.0 * side) / self.size[0] - side,
        };
        let z = if depth > near { near / depth } else { 1.0 };
        self.clip([x, pos[1]], 1.0, z)
    }

    /// Moves something of the display along with the edge of a wide picture, as far as it belongs there: see [`Item::edge`].
    fn to_the_edge(&self, edge: f32, corners: &mut [Corner]) {
        // From the edge of the original's screen to that of the picture, in clip units.
        let way = 1.0 - self.size[0] / self.width;
        if self.side > 0.0 && edge != 0.0 {
            corners.iter_mut().for_each(|c| c.clip[0] += edge * way * c.clip[3]);
        }
    }

    fn rect(&self, view: &View) -> [f32; 4] {
        let [mut left, top, mut width, height] = view.rect;
        if self.full_width {
            (left, width) = (0.0, self.width);
        } else {
            left += self.side;
        }
        [left / self.width, top / self.size[1], width / self.width, height / self.size[1]]
    }
}

/// What the original adds to the depth value of a decal, which is a quarter of the reciprocal view depth. So a decal wins by
/// little near the eye and by much far away.
const DECAL_PULL: f32 = 0.0001;

/// View depth a decal counts as.
fn pulled(depth: f32) -> f32 {
    0.25 / (0.25 / depth + DECAL_PULL)
}

/// Turns every item of a view into corners of the frame. Returns the first corner's index for item-relative numbering.
fn corners(frame: &mut Frame, list: &DrawList, view: &View, item: &Item, screen: &Screen) {
    let camera = &view.camera;
    let decal = item.material.decal;
    let to_view = |p: [f32; 3]| transform(&camera.world_to_view, p);
    let fog = item.material.fog.map(|i| list.fogs[usize::from(i)]);
    for &index in &list.indices[range(item)] {
        let Vertex { pos, uv, color } = list.vertices[index as usize];
        let (clip, seen) = match item.space {
            Space::World { object_to_world } => {
                let v = to_view(transform(&object_to_world, pos));
                (screen.world(camera, v, decal), v)
            }
            Space::Billboard { center } => {
                let c = to_view(center);
                let v = [c[0] + pos[0], c[1] + pos[1], c[2]];
                (screen.world(camera, v, decal), v)
            }
            Space::Screen { anchor, depth } => (screen.flat(pos, anchor, depth, camera.near), [0.0, 0.0, depth]),
        };
        let density = fog.map_or(0.0, |f| fog_density(&f, seen[2]));
        frame.corners.push(Corner { clip, uv, seen, fog: density, color: color.0 });
    }
}

fn range(item: &Item) -> std::ops::Range<usize> {
    item.indices.start as usize..item.indices.end as usize
}

/// Whether anything of a triangle can appear: it is not completely beyond one edge, and not turned away.
fn can_appear(corners: &[Corner], cull: Cull) -> bool {
    let c: [[f32; 4]; 3] = [corners[0].clip, corners[1].clip, corners[2].clip];
    let beyond = |outside: fn(&[f32; 4]) -> bool| c.iter().all(outside);
    if beyond(|p| p[2] > p[3]) || beyond(|p| p[0] < -p[3]) || beyond(|p| p[0] > p[3]) {
        return false;
    }
    if beyond(|p| p[1] < -p[3]) || beyond(|p| p[1] > p[3]) {
        return false;
    }
    if cull == Cull::None || c.iter().any(|p| p[3] <= 0.0) {
        return true;
    }
    let [a, b, d] = c.map(|p| [p[0] / p[3], p[1] / p[3]]);
    // Clip space has y up, so a positive area is counter-clockwise on the picture.
    let area = (b[0] - a[0]) * (d[1] - a[1]) - (d[0] - a[0]) * (b[1] - a[1]);
    match cull {
        Cull::Clockwise => area > 0.0,
        Cull::CounterClockwise => area < 0.0,
        Cull::None => true,
    }
}

/// Place of a sorted triangle: far before near, and among equals the last added first. What has no depth comes after
/// everything else and keeps its order, because it was laid out as a stack of layers.
fn sort_place(corners: &[Corner], decal: bool, after: Option<f32>, added: u32) -> (u32, u32) {
    if let Some(step) = after.and_then(sort_step) {
        return (u32::from(step), u32::MAX);
    }
    let farthest = corners.iter().fold(f32::MIN, |far, c| far.max(c.seen[2]));
    match sort_step(if decal { pulled(farthest) } else { farthest }) {
        Some(step) => (u32::from(step), u32::MAX - added),
        None => (u32::MAX, added),
    }
}

fn push_batch(batches: &mut Vec<Batch>, state: State, indices: std::ops::Range<u32>) {
    match batches.last_mut() {
        Some(last) if last.state == state && last.indices.end == indices.start => last.indices.end = indices.end,
        _ => batches.push(Batch { state, indices }),
    }
}

/// # Panics
/// If the list has views but no screen size, or an item's range is not made of triangles: mistakes of whoever built it.
pub fn build(list: &DrawList, shape: &Shape) -> Frame {
    let mut frame = Frame { fogs: list.fogs.clone(), ..Default::default() };
    for (number, view) in list.views.iter().enumerate() {
        assert!(list.screen[0] > 0.0 && list.screen[1] > 0.0, "a draw list needs the size of its screen");
        let screen = Screen::new(list, view, shape);
        let has_shadows = list.figure_shadows.iter().any(|f| f.view == number);
        let is_filled = view.items.iter().any(|item| !item.fills.is_own());
        frame.has_marks |= is_filled;
        if view.items.iter().any(|item| item.fills == Fills::Beside) {
            frame.middle = Some((4.0 / 3.0 / shape.aspect).min(1.0));
        }
        // As narrow as the original's, the picture is as if what the game does not show yet were not in the list.
        let is_wide = shape.aspect > 4.0 / 3.0 + 0.001;
        let mut batches = vec![];
        let mut runs = Vec::<Run>::with_capacity(view.items.len());
        let mut sorted: Vec<((u32, u32), State, u32)> = vec![];
        for item in &view.items {
            assert_eq!(item.indices.len() % 3, 0, "an item is made of triangles");
            let start = frame.corners.len() as u32;
            if is_wide || item.fills != Fills::OwnIfWide {
                corners(&mut frame, list, view, item, &screen);
            }
            // Flat things have their anchor already.
            if shape.display_at_edges && !matches!(item.space, Space::Screen { .. }) {
                screen.to_the_edge(item.edge, &mut frame.corners[start as usize..]);
            }
            runs.push(start as usize..frame.corners.len());
        }
        if has_shadows {
            frame.shadows = Some(figure_shadows::build(list, number, &frame.corners, &runs)).filter(|s| !s.figures.is_empty());
        }
        let on_triangles = frame.shadows.as_ref().filter(|s| s.view == number).map(|s| s.on_triangles.clone());
        let shadows_on = |first: u32| on_triangles.as_ref().map_or(0, |on| on[first as usize / 3]);
        // What fills comes after the rest, so that the marks are all there.
        let turn = |fills: bool| view.items.iter().enumerate().filter(move |(_, item)| item.fills.is_own() != fills);
        for (i, item) in turn(false).chain(turn(true)) {
            let (start, end) = (runs[i].start as u32, runs[i].end as u32);
            let mut state = State::of(&item.material);
            // Letters and symbols stay as they are: a view without a background of its own lies over another one.
            let is_flat = matches!(item.space, Space::Screen { .. }) || view.clear.is_none();
            // Not the picture that lies behind a level: a room at the side stands before it.
            let is_solid = !item.material.blend.is_sorted() && !matches!(item.space, Space::Screen { .. });
            state.place = match () {
                _ if item.fills == Fills::Everywhere => Place::Unmarked,
                _ if item.fills == Fills::Beside => Place::UnmarkedBeside,
                _ if is_filled && is_solid => Place::Marks,
                _ => Place::Any,
            };
            let is_split = shape.smooth_cutouts && !is_flat && state.is_cut_out();
            if !item.material.blend.is_sorted() {
                state.part = if is_split { Part::Solid } else { Part::Whole };
                for first in (start..end).step_by(3) {
                    let at = frame.indices.len() as u32;
                    frame.indices.extend(first..first + 3);
                    push_batch(&mut batches, State { shadows: shadows_on(first), ..state }, at..at + 3);
                }
                if !is_split {
                    continue;
                }
                let place = if state.place == Place::Marks { Place::Any } else { state.place };
                state = State { part: Part::Fringe, depth_write: false, place, ..state };
            }
            for first in (start..end).step_by(3) {
                let triangle = &frame.corners[first as usize..][..3];
                if !can_appear(triangle, state.cull) {
                    continue;
                }
                if sorted.len() >= shape.sorted_limit {
                    frame.dropped += 1;
                    continue;
                }
                sorted.push((sort_place(triangle, item.material.decal, item.sorts_after, sorted.len() as u32), State { shadows: shadows_on(first), ..state }, first));
            }
        }
        sorted.sort_unstable_by_key(|&(place, ..)| place);
        for (_, state, first) in sorted {
            let at = frame.indices.len() as u32;
            frame.indices.extend(first..first + 3);
            push_batch(&mut batches, state, at..at + 3);
        }
        // Every view begins with an empty depth. Where nothing leaves any there is nothing to be tested against, and nothing to be emptied: so it is with
        // most of what hangs on the display. Some card or driver kept old depth there now and then, and cut corners out of it.
        if !batches.iter().any(|b| b.state.depth_write) {
            batches.iter_mut().for_each(|b| b.state.depth_test = false);
        }
        frame.views.push(ViewFrame {
            rect: screen.rect(view),
            clear: view.clear.map(|c| c.0),
            batches,
        });
    }
    frame
}

#[cfg(test)]
mod tests {
    use super::*;
    use osp_engine::draw::{Rgba8, IDENTITY};

    const CAMERA: Camera = Camera { world_to_view: IDENTITY, scale: [400.0, 400.0], center: [320.0, 240.0], near: 0.5 };

    fn list() -> DrawList {
        let view = View { rect: [0.0, 0.0, 640.0, 480.0], camera: CAMERA, clear: None, items: vec![] };
        DrawList { screen: [640.0, 480.0], views: vec![view], ..Default::default() }
    }

    fn shape(w: u32, h: u32) -> Shape {
        Shape { size: (w, h), aspect: w as f32 / h as f32, shifted_pixels: false, smooth_cutouts: false, display_at_edges: false, sorted_limit: usize::MAX }
    }

    fn corner(x: f32, y: f32, z: f32) -> Vertex {
        Vertex { pos: [x, y, z], uv: [0.0; 2], color: Rgba8::WHITE }
    }

    /// A triangle around the middle of the picture at depths `z`.
    fn triangle(z: [f32; 3]) -> [Vertex; 3] {
        [corner(-0.1, 0.1, z[0]), corner(0.1, 0.1, z[1]), corner(0.0, -0.1, z[2])]
    }

    fn add(list: &mut DrawList, blend: Blend, z: [f32; 3]) {
        let material = Material { blend, ..Default::default() };
        list.push(Space::World { object_to_world: IDENTITY }, material, &triangle(z), &[[0, 1, 2]]);
    }

    /// Where a corner lands in pixels of the picture.
    fn pixel(c: &Corner, size: (u32, u32)) -> [f32; 2] {
        let [x, y, _, w] = c.clip;
        [(x / w + 1.0) / 2.0 * size.0 as f32, (1.0 - y / w) / 2.0 * size.1 as f32]
    }

    fn close(a: [f32; 2], b: [f32; 2]) {
        assert!((a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01, "{a:?} {b:?}");
    }

    #[test]
    fn projection_is_the_original_s_and_grows_to_the_sides() {
        let mut l = list();
        l.push(Space::World { object_to_world: IDENTITY }, Material::default(), &[corner(1.0, -0.5, 4.0); 3], &[[0, 1, 2]]);
        // px = 1 / 4 * 400 + 320, py = -0.5 / 4 * 400 + 240.
        close(pixel(&build(&l, &shape(640, 480)).corners[0], (640, 480)), [420.0, 190.0]);
        // 1120x480 is 7:3: 240 more pixels on either side at the same scale.
        close(pixel(&build(&l, &shape(1120, 480)).corners[0], (1120, 480)), [660.0, 190.0]);
        // Twice the size, twice the position.
        close(pixel(&build(&l, &shape(2240, 960)).corners[0], (2240, 960)), [1320.0, 380.0]);
    }

    #[test]
    fn a_screen_of_other_proportions_is_still_a_4_3_picture() {
        let mut l = list();
        l.screen = [1280.0, 1024.0];
        l.views[0].rect = [0.0, 0.0, 1280.0, 1024.0];
        let flat = Space::Screen { anchor: Anchor::Center, depth: 0.0 };
        l.push(flat, Material::default(), &[corner(1280.0, 1024.0, 0.0); 3], &[[0, 1, 2]]);
        close(pixel(&build(&l, &shape(640, 480)).corners[0], (640, 480)), [640.0, 480.0]);
        close(pixel(&build(&l, &shape(1120, 480)).corners[0], (1120, 480)), [880.0, 480.0]);
    }

    #[test]
    fn shifted_pixels_move_by_half_a_pixel_of_the_picture() {
        let mut l = list();
        l.push(Space::World { object_to_world: IDENTITY }, Material::default(), &[corner(0.0, 0.0, 1.0); 3], &[[0, 1, 2]]);
        let shifted = Shape { shifted_pixels: true, ..shape(1280, 960) };
        close(pixel(&build(&l, &shifted).corners[0], (1280, 960)), [640.5, 480.5]);
    }

    #[test]
    fn flat_things_keep_their_edge() {
        let at = |anchor, x| {
            let mut l = list();
            l.push(Space::Screen { anchor, depth: 0.0 }, Material::default(), &[corner(x, 20.0, 0.0); 3], &[[0, 1, 2]]);
            let f = build(&l, &shape(1120, 480));
            assert_eq!(f.corners[0].clip[2], 1.0, "in front of everything");
            pixel(&f.corners[0], (1120, 480))
        };
        close(at(Anchor::Left, 10.0), [10.0, 20.0]);
        close(at(Anchor::Center, 10.0), [250.0, 20.0]);
        close(at(Anchor::Right, 630.0), [1110.0, 20.0]);
        close(at(Anchor::Stretch, 0.0), [0.0, 20.0]);
        close(at(Anchor::Stretch, 640.0), [1120.0, 20.0]);
    }

    #[test]
    fn a_small_view_stays_in_the_middle() {
        let mut l = list();
        l.views[0].rect = [100.0, 50.0, 200.0, 100.0];
        l.push(Space::Screen { anchor: Anchor::Left, depth: 0.0 }, Material::default(), &[corner(0.0, 0.0, 0.0); 3], &[[0, 1, 2]]);
        let f = build(&l, &shape(1120, 480));
        close(pixel(&f.corners[0], (1120, 480)), [340.0, 50.0]);
        let r = f.views[0].rect;
        close([r[0] * 1120.0, r[1] * 480.0], [340.0, 50.0]);
        close([r[2] * 1120.0, r[3] * 480.0], [200.0, 100.0]);
    }

    fn drawn_depths(f: &Frame) -> Vec<f32> {
        f.indices.iter().step_by(3).map(|&i| f.corners[i as usize].seen[2]).collect()
    }

    #[test]
    fn opaque_first_then_far_to_near_by_the_farthest_corner() {
        let mut l = list();
        add(&mut l, Blend::Alpha, [2.0, 2.0, 2.0]);
        add(&mut l, Blend::Alpha, [3.0, 3.0, 40.0]); // its first corner is near, its last one far
        add(&mut l, Blend::Opaque, [1.0, 1.0, 1.0]);
        add(&mut l, Blend::Add, [10.0, 10.0, 10.0]);
        let f = build(&l, &shape(640, 480));
        assert_eq!(drawn_depths(&f), [1.0, 3.0, 10.0, 2.0]);
        assert_eq!(f.views[0].batches.len(), 4);
    }

    #[test]
    fn equal_steps_last_added_first_but_layers_in_order() {
        let mut l = list();
        for u in [1.0, 2.0, 3.0] {
            let v = triangle([5.0; 3]).map(|v| Vertex { uv: [u, 0.0], ..v });
            let m = Material { blend: Blend::Alpha, ..Default::default() };
            l.push(Space::World { object_to_world: IDENTITY }, m, &v, &[[0, 1, 2]]);
            let flat = [corner(10.0, 10.0, 0.0), corner(50.0, 10.0, 0.0), corner(10.0, 50.0, 0.0)];
            let flat = flat.map(|v| Vertex { uv: [u + 10.0, 0.0], ..v });
            l.push(Space::Screen { anchor: Anchor::Left, depth: 0.0 }, m, &flat, &[[0, 1, 2]]);
        }
        let f = build(&l, &shape(640, 480));
        let order: Vec<f32> = f.indices.iter().step_by(3).map(|&i| f.corners[i as usize].uv[0]).collect();
        assert_eq!(order, [3.0, 2.0, 1.0, 11.0, 12.0, 13.0]);
        assert_eq!(f.views[0].batches.len(), 1, "one material, one batch");
    }

    #[test]
    fn the_limit_drops_the_last_added_and_counts_only_what_can_appear() {
        let mut l = list();
        add(&mut l, Blend::Alpha, [-1.0, -1.0, -1.0]);
        for z in [9.0, 8.0, 7.0] {
            add(&mut l, Blend::Alpha, [z; 3]);
        }
        let limited = Shape { sorted_limit: 2, ..shape(640, 480) };
        let f = build(&l, &limited);
        assert_eq!((drawn_depths(&f), f.dropped), (vec![9.0, 8.0], 1));
        let all = build(&l, &shape(640, 480));
        assert_eq!((drawn_depths(&all).len(), all.dropped), (3, 0));
    }

    #[test]
    fn the_display_reaches_the_edges_of_a_wide_picture() {
        // Three small triangles: at the left, in the middle, at the right.
        let middles = |at_edges: bool| {
            let mut l = list();
            l.views[0].clear = None;
            for x in [-0.7, 0.0, 0.7] {
                l.edge = if x == 0.0 { 0.0 } else { f32::signum(x) };
                let v = [[x - 0.01, 0.0, 1.0], [x + 0.01, 0.0, 1.0], [x, 0.01, 1.0]];
                let v = v.map(|pos| Vertex { pos, uv: [0.0; 2], color: Rgba8::WHITE });
                l.push(Space::World { object_to_world: IDENTITY }, Material::default(), &v, &[[0, 1, 2]]);
            }
            let f = build(&l, &Shape { display_at_edges: at_edges, ..shape(1280, 480) });
            [2, 5, 8].map(|i| f.corners[i].clip[0] / f.corners[i].clip[3])
        };
        let (usual, moved) = (middles(false), middles(true));
        assert!((usual[1] - moved[1]).abs() < 1e-6, "the middle stays");
        // Twice as wide as the original's screen: a quarter of the picture on each side.
        assert!((moved[0] - (usual[0] - 0.5)).abs() < 1e-5 && (moved[2] - (usual[2] + 0.5)).abs() < 1e-5, "{usual:?} {moved:?}");
        assert!(moved[0] >= -1.0 && moved[2] <= 1.0);
    }

    #[test]
    fn sorted_triangles_neither_write_depth_nor_fog_when_adding() {
        let m = Material { blend: Blend::Add, fog: Some(0), ..Default::default() };
        let s = State::of(&m);
        assert!(!s.depth_write && s.fog.is_none() && s.depth_test);
        assert!(State::of(&Material { fog: Some(0), ..Default::default() }).fog.is_some());
    }

    #[test]
    fn what_is_drawn_in_two_parts_has_holes() {
        for color_key in [false, true] {
            for blend in [Blend::Opaque, Blend::Cutout, Blend::Alpha, Blend::Add] {
                let state = State::of(&Material { blend, color_key, ..Material::default() });
                // What is drawn in two parts is always cut out. What the shader is told of it: see `look` in lib.rs.
                assert!(state.has_holes() || !state.is_cut_out(), "{state:?}");
            }
        }
    }

    #[test]
    fn what_only_lets_light_through_is_not_tested_against_an_empty_depth() {
        let mut l = list();
        add(&mut l, Blend::Alpha, [4.0; 3]);
        add(&mut l, Blend::Add, [5.0; 3]);
        let frame = build(&l, &shape(640, 480));
        assert!(frame.views[0].batches.iter().all(|b| !b.state.depth_test));
        assert_eq!(frame.depth_counts_in(&frame.views[0]), None, "so nothing is cleared for it");
        // One solid thing, and all are tested again: it can stand before the others.
        add(&mut l, Blend::Opaque, [4.5; 3]);
        let frame = build(&l, &shape(640, 480));
        assert!(frame.views[0].batches.iter().all(|b| b.state.depth_test));
    }

    #[test]
    fn what_fills_comes_after_the_rest_and_the_rest_leaves_marks_for_it() {
        let mut l = list();
        l.fills = Fills::Everywhere;
        add(&mut l, Blend::Opaque, [2.0; 3]);
        add(&mut l, Blend::Alpha, [2.0; 3]);
        l.fills = Fills::No;
        add(&mut l, Blend::Opaque, [4.0; 3]);
        add(&mut l, Blend::Alpha, [3.0; 3]);
        let frame = build(&l, &shape(640, 480));
        assert!(frame.has_marks && frame.middle.is_none());
        let places: Vec<_> = frame.views[0].batches.iter().map(|b| (b.state.place, frame.corners[frame.indices[b.indices.start as usize] as usize].seen[2])).collect();
        assert_eq!(places, [(Place::Marks, 4.0), (Place::Unmarked, 2.0), (Place::Any, 3.0), (Place::Unmarked, 2.0)]);
        // Nobody asks for marks where nothing fills.
        l.views[0].items.retain(|item| item.fills == Fills::No);
        let frame = build(&l, &shape(640, 480));
        assert!(!frame.has_marks && frame.views[0].batches.iter().all(|b| b.state.place == Place::Any));
    }

    #[test]
    fn what_the_game_does_not_show_yet_stands_among_its_own() {
        let mut l = list();
        l.fills = Fills::Beside;
        add(&mut l, Blend::Opaque, [2.0; 3]);
        l.fills = Fills::OwnIfWide;
        add(&mut l, Blend::Opaque, [3.0; 3]);
        l.fills = Fills::No;
        add(&mut l, Blend::Opaque, [4.0; 3]);
        let frame = build(&l, &shape(1280, 480));
        assert!(frame.has_marks && frame.middle == Some(0.5));
        // Corners for each place: the two of its own are drawn as one.
        let places = |frame: &Frame| frame.views[0].batches.iter().map(|b| (b.state.place, b.indices.len())).collect::<Vec<_>>();
        assert_eq!(places(&frame), [(Place::Marks, 6), (Place::UnmarkedBeside, 3)]);
        // And in the original's own shape nowhere, nor its shadow.
        // The light is where the eye is, so the shadow falls on the last one.
        l.views[0].items[2].takes_shadows = true;
        l.figure_shadows.push(osp_engine::draw::FigureShadow { view: 0, items: 1..2, to_light: [0.0, 0.0, -1.0], dark: 1.0, is_main: false });
        assert_eq!(build(&l, &shape(1280, 480)).shadows.map(|s| s.figures.len()), Some(1));
        let narrow = build(&l, &shape(640, 480));
        assert_eq!(places(&narrow), [(Place::Marks, 3), (Place::UnmarkedBeside, 3)]);
        assert!(narrow.shadows.is_none());
    }

    #[test]
    fn depth_is_only_cleared_where_something_looks_at_it() {
        let mut l = list();
        let flat = Material { depth_test: false, depth_write: false, ..Default::default() };
        l.push(Space::World { object_to_world: IDENTITY }, flat, &[corner(-1.0, -1.0, 4.0), corner(1.0, -1.0, 4.0), corner(0.0, 1.0, 4.0)], &[[0, 1, 2]]);
        let count = |l: &DrawList| {
            let frame = build(l, &shape(640, 480));
            frame.depth_counts_in(&frame.views[0])
        };
        assert_eq!(count(&l), None);
        // 0.25 * 400 pixels to each side of the middle, 0.125 * 400 up and down.
        l.push(Space::World { object_to_world: IDENTITY }, Material::default(), &[corner(-1.0, -0.5, 4.0), corner(1.0, -0.5, 4.0), corner(0.0, 0.5, 4.0)], &[[0, 1, 2]]);
        let [left, top, width, height] = count(&l).expect("one that is tested");
        close([left * 640.0, top * 480.0], [220.0, 190.0]);
        close([width * 640.0, height * 480.0], [200.0, 100.0]);
        l.push(Space::World { object_to_world: IDENTITY }, Material::default(), &[corner(0.0, 0.0, 4.0), corner(1.0, 0.0, 4.0), corner(0.0, 0.0, -1.0)], &[[0, 1, 2]]);
        assert_eq!(count(&l), Some([0.0, 0.0, 1.0, 1.0]));
    }

    #[test]
    fn fog_line() {
        let fog = |near, far, density| Fog { near, far, density, color: [0.0; 3] };
        let plain = fog(10.0, 30.0, [0.0, 0.8]);
        let at = |f: &Fog, z| (fog_density(f, z) * 1000.0).round() / 1000.0;
        assert_eq!([5.0, 10.0, 20.0, 30.0, 99.0].map(|z| at(&plain, z)), [0.0, 0.0, 0.4, 0.8, 0.8]);
        // 0.2 at 10 and 0.6 at 30: the line reaches zero at depth 0, not at 10.
        let early = fog(10.0, 30.0, [0.2, 0.6]);
        assert_eq!([0.0, 5.0, 10.0, 20.0, 40.0].map(|z| at(&early, z)), [0.0, 0.1, 0.2, 0.4, 0.6]);
        let step = fog(10.0, 10.0, [0.5, 0.5]);
        assert_eq!([9.0, 10.0].map(|z| at(&step, z)), [0.0, 0.5]);
    }

    #[test]
    fn culling_follows_the_picture() {
        let f = build(
            &{
                let mut l = list();
                add(&mut l, Blend::Opaque, [2.0; 3]);
                l
            },
            &shape(640, 480),
        );
        // Lower left, lower right, top on the picture: counter-clockwise.
        assert!(can_appear(&f.corners, Cull::Clockwise));
        assert!(!can_appear(&f.corners, Cull::CounterClockwise));
    }

    #[test]
    fn a_decal_lies_in_front_of_its_surface_and_sorts_there() {
        let mut l = list();
        let world = Space::World { object_to_world: IDENTITY };
        let glass = Material { blend: Blend::Alpha, ..Default::default() };
        l.push(world, glass, &triangle([60.0; 3]), &[[0, 1, 2]]);
        // Added last, so without the pull it would be drawn first among equals.
        l.push(world, Material { decal: true, ..glass }, &triangle([60.0; 3]), &[[0, 1, 2]]);
        let f = build(&l, &shape(640, 480));
        assert_eq!(f.indices, [0, 1, 2, 3, 4, 5]);
        let depth = |i: usize| f.corners[i].clip[2] / f.corners[i].clip[3];
        // Camera near 0.5: the original's value 0.25 / z, times two.
        assert!((depth(3) - 2.0 * (0.25 / 60.0 + 0.0001)).abs() < 1e-7);
        assert!((depth(0) - 2.0 * 0.25 / 60.0).abs() < 1e-7);
    }

    #[test]
    fn nothing_in_nothing_out() {
        assert_eq!(build(&DrawList::default(), &shape(640, 480)), Frame::default());
    }
}
