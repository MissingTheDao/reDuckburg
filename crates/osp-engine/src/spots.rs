//! The round spots below figures, laid on what is drawn there.
//!
//! The original has one flat square for each. It lies as high and as steep as the solid ground right below the figure, which is not the ground that one sees:
//! on a plate most of the square is under the plate, and beside a step it hangs in the air. And its picture is not empty at the edge, so the square is seen.
//! Here the square is cut out of the triangles that are drawn there, and it fades to nothing towards a circle.

use crate::draw::{transform, Cull, DrawList, Item, Material, PlatePart, Space, Vertex, What, IDENTITY};
use crate::math::hypot;
use crate::scene::SceneNode;
use osp_image::Id;
use std::collections::{BTreeSet, HashMap};

/// A round spot that waits until all is drawn that it can lie on.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub(crate) actor: Id<SceneNode>,
    /// On the solid ground below the actor, and which way up is there.
    pub(crate) center: [f32; 3],
    pub(crate) normal: [f32; 3],
    /// From the center to the middle of two sides of the square, seen from above. They stand upright on each other.
    pub(crate) sides: [[f32; 2]; 2],
    pub(crate) material: Material,
    /// How often the picture is there on the way across the square.
    pub(crate) repeats: f32,
    pub(crate) color: crate::draw::Rgba8,
    pub(crate) opacity: f32,
    /// Its picture is not empty at the edge, so it has to fade towards it.
    pub(crate) fades: bool,
    /// The lowest place of what it was made of.
    pub(crate) lowest: f32,
}

/// So far above what it lies on, as in the original.
const ABOVE: f32 = 0.03;
/// A disc of the scene is large, and its pieces are, too. So it lies on the lowest of what is close together, and above all of it.
const ABOVE_ALL: f32 = 0.09;
/// What is farther above or below the center than this has no part of the spot.
const REACH: [f32; 2] = [-2.0, 0.6];
/// Walls have none, either.
const STEEP: f32 = 0.3;
/// A disc has none on what is steeper than the ground: roots and rocks.
const STEEP_FOR_A_DISC: f32 = 0.8;
/// Cells of the square, from one side to the other: the fading is even within each.
const CELLS: usize = 8;
/// Where it begins to fade, as a share of the way to the edge.
const FADES: f32 = 0.6;

/// So far below its middle the disc of a plate goes under the frame.
const FRAME: f32 = 0.16;

/// A corner by its place in the square, -1 to 1 each, and in the world.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Corner {
    on: [f32; 2],
    at: [f32; 3],
}

impl Spot {
    /// The flat disc that some items of the last view are, if they are one.
    pub(crate) fn of_a_disc(list: &DrawList, items: std::ops::Range<usize>, actor: Id<SceneNode>) -> Option<Self> {
        let view = list.views.last()?;
        let first = view.items.get(items.start)?;
        let all: Vec<[f32; 3]> = view.items[items].iter().flat_map(|i| triangles(list, i)).flatten().collect();
        let bounds = |i: usize| all.iter().fold((f32::MAX, f32::MIN), |(low, high), p| (low.min(p[i]), high.max(p[i])));
        let [x, y, z] = [0, 1, 2].map(bounds);
        let half = |(low, high): (f32, f32)| (high - low) / 2.0;
        let color = list.vertices[list.indices[first.indices.start as usize] as usize].color;
        // Round, so it does not matter how it is turned.
        let radius = half(x).min(half(y));
        (radius > 0.0).then(|| Self {
            actor,
            center: [x, y, z].map(|(low, high)| (low + high) / 2.0),
            normal: [0.0, 0.0, 1.0],
            sides: [[radius, 0.0], [0.0, radius]],
            material: first.material,
            repeats: 1.0,
            color,
            opacity: f32::from(color.0[3]) / 255.0,
            fades: false,
            lowest: z.0,
        })
    }

    /// How far above and below its middle it looks for ground, as a multiple of what Donald's does: a large one needs more on a hill.
    fn reach(&self) -> f32 {
        hypot(self.sides[0][0], self.sides[0][1]).max(1.0)
    }

    fn corner(&self, at: [f32; 3]) -> Corner {
        let way = [at[0] - self.center[0], at[1] - self.center[1]];
        Corner { on: self.sides.map(|s| (way[0] * s[0] + way[1] * s[1]) / (s[0] * s[0] + s[1] * s[1])), at }
    }

    /// The flat square of the original.
    fn flat(&self) -> [[Corner; 3]; 2] {
        let at = |a: f32, b: f32| {
            let [dx, dy] = [0, 1].map(|i| self.sides[0][i] * a + self.sides[1][i] * b);
            let [nx, ny, nz] = self.normal;
            Corner { on: [a, b], at: [self.center[0] + dx, self.center[1] + dy, self.center[2] - (dx * nx + dy * ny) / nz] }
        };
        let [a, b, c, d] = [at(1.0, 1.0), at(1.0, -1.0), at(-1.0, -1.0), at(-1.0, 1.0)];
        [[a, d, b], [b, d, c]]
    }

    fn vertex(&self, corner: &Corner) -> Vertex {
        let [a, b] = corner.on;
        let far = hypot(a, b);
        let mut color = self.color;
        if self.fades {
            color.0[3] = (f32::from(color.0[3]) * ((1.0 - far) / (1.0 - FADES)).clamp(0.0, 1.0)).round() as u8;
        }
        let [x, y, z] = corner.at;
        // The original keeps pictures with the lowest row first.
        Vertex { pos: [x, y, z + if self.fades { ABOVE } else { ABOVE_ALL }], uv: [(1.0 - b) / 2.0 * self.repeats, 1.0 - (1.0 - a) / 2.0 * self.repeats], color }
    }
}

/// What of a shape lies on one side of a line: `keeps` is positive there.
fn cut(shape: &mut Vec<Corner>, into: &mut Vec<Corner>, keeps: impl Fn(&Corner) -> f32) {
    into.clear();
    for (i, to) in shape.iter().enumerate() {
        let from = &shape[(i + shape.len() - 1) % shape.len()];
        let (was, is) = (keeps(from), keeps(to));
        if (was < 0.0) != (is < 0.0) {
            // Two triangles have this edge the other way round, and must come to the very same point, or there is a gap between them.
            let ((from, was), (to, is)) = if from.at < to.at { ((from, was), (to, is)) } else { ((to, is), (from, was)) };
            let part = was / (was - is);
            let between = |a: f32, b: f32| a + (b - a) * part;
            into.push(Corner { on: [0, 1].map(|i| between(from.on[i], to.on[i])), at: [0, 1, 2].map(|i| between(from.at[i], to.at[i])) });
        }
        if is >= 0.0 {
            into.push(*to);
        }
    }
    std::mem::swap(shape, into);
}

/// Parts of a spot.
#[derive(Default)]
struct Pieces {
    vertices: Vec<Vertex>,
    /// By the side from which the ground below them is seen.
    triangles: Vec<(Cull, Vec<[u16; 3]>)>,
    /// Where there is a corner already. Pieces beside each other come to it on different ways, and by rounding not to the very same place: dots of light would
    /// be left between them.
    known: HashMap<[i32; 3], u16>,
}

impl Pieces {
    fn corner(&mut self, spot: &Spot, corner: &Corner) -> u16 {
        /// Parts of a unit, a whole number of them in a cell.
        const FINE: f32 = 2048.0;
        let place = [corner.on[0], corner.on[1], corner.at[2] / 8.0].map(|v| (v * FINE).round() as i32);
        *self.known.entry(place).or_insert_with(|| {
            self.vertices.push(spot.vertex(corner));
            (self.vertices.len() - 1) as u16
        })
    }

    /// Cuts a triangle to the circle, in cells, and leaves out those whose middle is not wanted, and everything below `lowest`.
    fn add(&mut self, spot: &Spot, cull: Cull, triangle: &[Corner; 3], lowest: f32, is_out: impl Fn(&Corner) -> bool) {
        let (mut shape, mut spare) = (vec![], vec![]);
        let side = self.triangles.iter().position(|t| t.0 == cull).unwrap_or_else(|| {
            self.triangles.push((cull, vec![]));
            self.triangles.len() - 1
        });
        const SIZE: f32 = 2.0 / CELLS as f32;
        let cells = [0, 1].map(|i| {
            let (low, high) = triangle.iter().fold((f32::MAX, f32::MIN), |(low, high), c| (low.min(c.on[i]), high.max(c.on[i])));
            let cell = |on: f32| ((on + 1.0) / SIZE).clamp(0.0, CELLS as f32);
            cell(low).floor() as usize..cell(high).ceil() as usize
        });
        for i in cells[0].clone() {
            for k in cells[1].clone() {
                let [low_a, low_b] = [i, k].map(|n| n as f32 * SIZE - 1.0);
                let nearest = [low_a, low_b].map(|low| if low >= 0.0 { low } else { -(low + SIZE) });
                if hypot(nearest[0], nearest[1]) >= 1.0 {
                    continue;
                }
                shape.clear();
                shape.extend_from_slice(triangle);
                cut(&mut shape, &mut spare, |c| c.on[0] - low_a);
                cut(&mut shape, &mut spare, |c| low_a + SIZE - c.on[0]);
                cut(&mut shape, &mut spare, |c| c.on[1] - low_b);
                cut(&mut shape, &mut spare, |c| low_b + SIZE - c.on[1]);
                if lowest > f32::MIN {
                    cut(&mut shape, &mut spare, |c| c.at[2] - lowest);
                }
                if shape.len() < 3 || self.vertices.len() + shape.len() > usize::from(u16::MAX) {
                    continue;
                }
                let share = 1.0 / shape.len() as f32;
                let middle = Corner { on: [0, 1].map(|i| shape.iter().map(|c| c.on[i]).sum::<f32>() * share), at: [0, 1, 2].map(|i| shape.iter().map(|c| c.at[i]).sum::<f32>() * share) };
                if is_out(&middle) {
                    continue;
                }
                let first = self.corner(spot, &shape[0]);
                for pair in shape[1..].windows(2) {
                    let triangle = [first, self.corner(spot, &pair[0]), self.corner(spot, &pair[1])];
                    // Slivers can be left where a line of the cells goes just by a corner.
                    if triangle[0] != triangle[1] && triangle[1] != triangle[2] && triangle[2] != triangle[0] {
                        self.triangles[side].1.push(triangle);
                    }
                }
            }
        }
    }
}

/// The see-through things that a spot lies on.
#[derive(Default)]
struct Glass {
    /// By the number of the item.
    below: Vec<(usize, Cull, [Corner; 3])>,
}

impl Glass {
    /// So far below each other are the layers at the most.
    const CLOSE: f32 = 0.3;

    /// The discs of the plates have two layers of glass, one close above the other. Only the upper one has the spot, or it would be there twice.
    fn is_covered(&self, item: usize, middle: &Corner) -> bool {
        let above = self.below.iter().filter(|(other, ..)| *other != item).filter_map(|(.., t)| height_at(t, middle.on));
        above.map(|z| z - middle.at[2]).any(|above| above > 0.0 && above < Self::CLOSE)
    }

    /// Whether what is at this height under the middle of the spot lies close below glass.
    fn covers(&self, height: f32) -> bool {
        /// The vortex is so far below the upper layer at the most.
        const DEEP: f32 = 0.3;
        self.below.iter().filter_map(|(.., t)| height_at(t, [0.0; 2])).any(|z| z > height && z < height + DEEP)
    }
}

/// The discs of the plates go on below their frame, down to the floor, and are no more to be seen there: this is how low one is to be seen.
/// `grounds`: the middles of the dark grounds of the plates. Other glass, such as water, is not over one.
fn seen_from(list: &DrawList, item: &Item, grounds: &[[f32; 3]]) -> f32 {
    /// The ground is so far below the disc at the most.
    const DEEP: f32 = 0.3;
    let at = |t: [[f32; 3]; 3]| t.map(|at| Corner { on: [at[0], at[1]], at });
    let disc = triangles(list, item).map(at).flat_map(|t| grounds.iter().filter_map(move |g| height_at(&t, [g[0], g[1]]).filter(|z| (g[2]..g[2] + DEEP).contains(z))));
    disc.reduce(f32::max).map_or(f32::MIN, |middle| middle - FRAME)
}

/// The discs of plates in a view, by the numbers of their items, and whether each is open.
pub fn discs(list: &DrawList, view: usize) -> Vec<(usize, bool)> {
    let items = &list.views[view].items;
    let middles = |part: PlatePart| -> Vec<[f32; 3]> {
        items.iter().filter(|i| i.plate == Some(part)).filter_map(|item| {
            let (sum, count) = triangles(list, item).flatten().fold(([0.0; 3], 0.0), |(sum, count), p| ([0, 1, 2].map(|i| sum[i] + p[i]), count + 1.0));
            (count > 0.0).then(|| sum.map(|v: f32| v / count))
        }).collect()
    };
    let (grounds, vortexes) = (middles(PlatePart::Ground), middles(PlatePart::Vortex));
    if grounds.is_empty() {
        return vec![];
    }
    let is_over = |item: &Item, of: &[[f32; 3]]| seen_from(list, item, of) > f32::MIN;
    items.iter().enumerate().filter(|(_, i)| i.is_ground && i.material.depth_write && i.material.blend.is_sorted() && is_over(i, &grounds)).map(|(n, i)| (n, is_over(i, &vortexes))).collect()
}

/// Twice the area of a triangle on the square: less than 0 if it is turned the other way round.
fn turn([a, b, c]: &[Corner; 3]) -> f32 {
    (b.on[0] - a.on[0]) * (c.on[1] - a.on[1]) - (b.on[1] - a.on[1]) * (c.on[0] - a.on[0])
}

/// In some places two pieces of ground lie on each other, or hardly apart. Then the spot has to be on one of them only, or it is twice as dark there: on the
/// upper one, and on the first of two that are equally high.
fn is_doubled(solid: &[(Cull, [Corner; 3])], number: usize, middle: &Corner, on_the_lowest: bool) -> bool {
    const SAME: f32 = 0.002;
    let (cull, own) = &solid[number];
    solid.iter().enumerate().any(|(i, (other_cull, other))| {
        // What is turned away from the eye covers nothing.
        let is_alike = i != number && other_cull == cull && (*cull == Cull::None || turn(other) * turn(own) > 0.0);
        let above = is_alike.then(|| height_at(other, middle.on)).flatten().map(|z| if on_the_lowest { middle.at[2] - z } else { z - middle.at[2] });
        above.is_some_and(|above| above > SAME && above < ABOVE * 2.0 || above.abs() <= SAME && i < number)
    })
}

/// Whether a place on the square is in a triangle, and how high it is there.
fn height_at([a, b, c]: &[Corner; 3], [x, y]: [f32; 2]) -> Option<f32> {
    let is_beside = |i: usize, at: f32| [a, b, c].iter().all(|c| c.on[i] < at) || [a, b, c].iter().all(|c| c.on[i] > at);
    if is_beside(0, x) || is_beside(1, y) {
        return None;
    }
    let cross = |p: &Corner, q: &Corner| (p.on[0] - x) * (q.on[1] - y) - (p.on[1] - y) * (q.on[0] - x);
    let parts = [cross(b, c), cross(c, a), cross(a, b)];
    let whole: f32 = parts.iter().sum();
    let is_in = whole != 0.0 && parts.iter().all(|p| p * whole >= 0.0);
    is_in.then(|| (parts[0] * a.at[2] + parts[1] * b.at[2] + parts[2] * c.at[2]) / whole)
}

/// Lays the spots of the last view on what is in it by now.
pub(crate) fn lay(list: &mut DrawList) {
    let spots = std::mem::take(&mut list.spots);
    let Some(view) = list.views.last().filter(|_| !spots.is_empty()) else { return };
    let to_view = view.camera.world_to_view;
    let mut solid: Vec<Vec<(Cull, [Corner; 3])>> = spots.iter().map(|_| vec![]).collect();
    let mut glass: Vec<Glass> = spots.iter().map(|_| Glass::default()).collect();
    let mut is_there = vec![false; spots.len()];
    let mut vortex: Vec<Option<f32>> = vec![None; spots.len()];
    for (number, item) in view.items.iter().enumerate().filter(|(_, i)| i.is_ground && i.material.depth_write) {
        for at in triangles(list, item) {
            for ((((spot, solid), glass), is_there), vortex) in spots.iter().zip(&mut solid).zip(&mut glass).zip(&mut is_there).zip(&mut vortex) {
                let [low, high] = REACH.map(|r| r * spot.reach() + spot.center[2]);
                if at.iter().all(|p| p[2] < low) || at.iter().all(|p| p[2] > high) {
                    continue;
                }
                let corners = at.map(|p| spot.corner(p));
                let is_beside = |i: usize| corners.iter().all(|c| c.on[i] <= -1.0) || corners.iter().all(|c| c.on[i] >= 1.0);
                if is_beside(0) || is_beside(1) || is_steep(&at, if spot.fades { STEEP } else { STEEP_FOR_A_DISC }) {
                    continue;
                }
                const NEAR: f32 = 0.5;
                *is_there |= height_at(&corners, [0.0; 2]).is_some_and(|z| (z - spot.center[2]).abs() < NEAR * spot.reach());
                if item.plate == Some(PlatePart::Vortex) {
                    *vortex = vortex.or(height_at(&corners, [0.0; 2]));
                }
                if item.material.blend.is_sorted() {
                    glass.below.push((number, item.material.cull, corners));
                } else {
                    solid.push((item.material.cull, corners));
                }
            }
        }
    }
    // Glass is drawn from far to near, one triangle after the other, and leaves no depth. So what lies on it has to come after all of it, or the next triangle
    // hides it, and what lies on the solid ground below it before all of it.
    let grounds: Vec<[f32; 3]> = view.items.iter().filter(|i| i.plate == Some(PlatePart::Ground)).filter_map(|item| {
        let (sum, count) = triangles(list, item).flatten().fold(([0.0; 3], 0.0), |(sum, count), p| ([0, 1, 2].map(|i| sum[i] + p[i]), count + 1.0));
        (count > 0.0).then(|| sum.map(|v| v / count))
    }).collect();
    let lowest: HashMap<usize, f32> = glass.iter().flat_map(|g| &g.below).map(|g| (g.0, seen_from(list, &view.items[g.0], &grounds))).collect();
    let mut order = vec![];
    for glass in &glass {
        let numbers: BTreeSet<usize> = glass.below.iter().map(|g| g.0).collect();
        let (mut nearest, mut farthest) = (f32::MAX, f32::MIN);
        for at in numbers.into_iter().flat_map(|n| triangles(list, &view.items[n])) {
            let depth = at.iter().map(|p| transform(&to_view, *p)[2]).fold(f32::MIN, f32::max);
            (nearest, farthest) = (nearest.min(depth), farthest.max(depth));
        }
        const BEYOND: f32 = 1.05;
        order.push((Some(nearest), Some(farthest * BEYOND).filter(|_| !glass.below.is_empty())));
    }
    for (((((spot, solid), glass), is_there), vortex), (after, before)) in spots.into_iter().zip(solid).zip(glass).zip(is_there).zip(vortex).zip(order) {
        let (mut below, mut upon) = (Pieces::default(), Pieces::default());
        // While somebody comes out of a plate or goes into it, there is nothing for it to lie on, and it would be over their feet.
        let is_open = vortex.is_some_and(|height| glass.covers(height));
        if is_there && !is_open {
            for (i, (cull, corners)) in solid.iter().enumerate() {
                below.add(&spot, *cull, corners, f32::MIN, |middle| is_doubled(&solid, i, middle, !spot.fades));
            }
            glass.below.iter().for_each(|(item, cull, corners)| upon.add(&spot, *cull, corners, lowest[item], |middle| glass.is_covered(*item, middle)));
        } else if !is_open {
            // Nothing is drawn where the solid ground is: then it lies there alone, as in the original.
            spot.flat().iter().for_each(|t| below.add(&spot, Cull::None, t, f32::MIN, |_| false));
        }
        let first = list.item_count();
        // It must know the shadows in own shapes that lie there, too: where both are, the darker one counts.
        list.takes_shadows = true;
        for (pieces, sorts_after) in [(below, before), (upon, after)] {
            list.sorts_after = sorts_after;
            for (cull, triangles) in &pieces.triangles {
                list.push(Space::World { object_to_world: IDENTITY }, Material { cull: *cull, ..spot.material }, &pieces.vertices, triangles);
            }
        }
        (list.takes_shadows, list.sorts_after) = (false, None);
        list.note(What::Shadow(spot.actor), spot.opacity, first);
    }
}

/// Those of an item, in the world. Only things that stand in the world have any.
fn triangles<'a>(list: &'a DrawList, item: &'a Item) -> impl Iterator<Item = [[f32; 3]; 3]> + 'a {
    let place = if let Space::World { object_to_world } = &item.space { Some(object_to_world) } else { None };
    let indices = &list.indices[item.indices.start as usize..item.indices.end as usize];
    place.into_iter().flat_map(move |place| indices.as_chunks::<3>().0.iter().map(move |t| t.map(|i| transform(place, list.vertices[i as usize].pos))))
}

fn is_steep([a, b, c]: &[[f32; 3]; 3], limit: f32) -> bool {
    let [p, q] = [b, c].map(|v| [v[0] - a[0], v[1] - a[1], v[2] - a[2]]);
    let normal = [p[1] * q[2] - p[2] * q[1], p[2] * q[0] - p[0] * q[2], p[0] * q[1] - p[1] * q[0]];
    let length = normal.iter().map(|n| n * n).sum::<f32>().sqrt();
    normal[2].abs() <= limit * length
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{Camera, Rgba8, View};

    /// Flat ground from one x to another, 20 wide, so high.
    fn ground(list: &mut DrawList, [from, to]: [f32; 2], z: f32) {
        let corner = |x: f32, y: f32| Vertex { pos: [x, y, z], uv: [0.0; 2], color: Rgba8::WHITE };
        list.is_ground = true;
        list.push(Space::World { object_to_world: IDENTITY }, Material::default(), &[corner(from, -10.0), corner(to, -10.0), corner(to, 10.0), corner(from, 10.0)], &[[0, 1, 2], [0, 2, 3]]);
        list.is_ground = false;
    }

    /// What a spot of radius 1 at the origin becomes: its triangles' corners.
    fn laid(steps: &[([f32; 2], f32)]) -> Vec<[Vertex; 3]> {
        let camera = Camera { world_to_view: IDENTITY, scale: [1.0; 2], center: [0.0; 2], near: 1.0 };
        let mut list = DrawList { views: vec![View { rect: [0.0, 0.0, 640.0, 480.0], camera, clear: None, items: vec![] }], ..Default::default() };
        steps.iter().for_each(|(way, z)| ground(&mut list, *way, *z));
        let drawn = list.indices.len();
        let sides = [[1.0, 0.0], [0.0, 1.0]];
        list.spots.push(Spot { actor: Id::new(0), center: [0.0; 3], normal: [0.0, 0.0, 1.0], sides, material: Material::default(), repeats: 2.0, color: Rgba8([0, 0, 0, 200]), opacity: 1.0, fades: true, lowest: 0.0 });
        lay(&mut list);
        assert_eq!(list.shown.len(), 1);
        list.indices[drawn..].as_chunks::<3>().0.iter().map(|t| t.map(|i| list.vertices[i as usize])).collect()
    }

    fn area(of: &[[Vertex; 3]]) -> f32 {
        of.iter().map(|[a, b, c]| ((b.pos[0] - a.pos[0]) * (c.pos[1] - a.pos[1]) - (b.pos[1] - a.pos[1]) * (c.pos[0] - a.pos[0])).abs() / 2.0).sum()
    }

    #[test]
    fn it_is_round_and_empty_at_its_edge() {
        let spot = laid(&[([-10.0, 10.0], 0.0)]);
        for v in spot.iter().flatten() {
            let [x, y, z] = v.pos;
            let far = x.hypot(y);
            assert!((z - ABOVE).abs() < 1e-6);
            assert_eq!(v.color.0[3] == 200, far <= FADES, "{far}");
            assert!(far < 1.0 || v.color.0[3] == 0);
            // As the original's: its upper left corner is at 1, 1.
            assert!((v.uv[0] - (1.0 - y)).abs() < 1e-5 && (v.uv[1] - x).abs() < 1e-5, "{:?} at {x} {y}", v.uv);
        }
        // The square without the four cells at its corners.
        assert!((area(&spot) - (4.0 - 4.0 / 16.0)).abs() < 1e-3, "{}", area(&spot));
    }

    #[test]
    fn it_lies_on_both_sides_of_a_step_and_not_in_the_air() {
        let whole = area(&laid(&[([-10.0, 10.0], 0.0)]));
        let step = laid(&[([-10.0, 0.3], 0.0), ([0.3, 10.0], -0.5)]);
        assert!((area(&step) - whole).abs() < 1e-3);
        assert!(step.iter().flatten().all(|v| v.pos[2] == ABOVE && v.pos[0] <= 0.3001 || v.pos[2] == ABOVE - 0.5 && v.pos[0] >= 0.2999));
        let edge = laid(&[([-10.0, 0.3], 0.0), ([0.3, 10.0], -5.0)]);
        assert!(edge.iter().flatten().all(|v| v.pos[0] <= 0.3001) && area(&edge) > 2.0);
    }

    #[test]
    fn it_lies_on_a_plate_that_is_drawn_higher_than_it_is_solid() {
        let spot = laid(&[([-10.0, 10.0], -0.2), ([-10.0, 10.0], 0.1)]);
        assert!(spot.iter().flatten().any(|v| v.pos[2] == 0.1 + ABOVE));
    }

    #[test]
    fn of_two_layers_of_glass_the_upper_one_has_it() {
        let camera = Camera { world_to_view: IDENTITY, scale: [1.0; 2], center: [0.0; 2], near: 1.0 };
        let mut list = DrawList { views: vec![View { rect: [0.0, 0.0, 640.0, 480.0], camera, clear: None, items: vec![] }], ..Default::default() };
        ground(&mut list, [-10.0, 10.0], -0.1);
        ground(&mut list, [-10.0, 10.0], 0.0);
        list.views[0].items.iter_mut().for_each(|i| i.material.blend = crate::draw::Blend::Alpha);
        let drawn = list.indices.len();
        let sides = [[1.0, 0.0], [0.0, 1.0]];
        list.spots.push(Spot { actor: Id::new(0), center: [0.0; 3], normal: [0.0, 0.0, 1.0], sides, material: Material::default(), repeats: 2.0, color: Rgba8([0, 0, 0, 200]), opacity: 1.0, fades: true, lowest: 0.0 });
        lay(&mut list);
        assert!(list.indices.len() > drawn && list.indices[drawn..].iter().all(|i| list.vertices[*i as usize].pos[2] == ABOVE));
        assert!(list.views[0].items[2..].iter().all(|i| i.sorts_after == Some(-0.1)));
    }

    #[test]
    fn over_an_open_plate_there_is_none() {
        // Over the same place without a vortex, as water has it, and over a vortex without glass, there is one.
        for (is_vortex, has_glass, is_there) in [(true, true, false), (false, true, true), (true, false, true)] {
            let camera = Camera { world_to_view: IDENTITY, scale: [1.0; 2], center: [0.0; 2], near: 1.0 };
            let mut list = DrawList { views: vec![View { rect: [0.0, 0.0, 640.0, 480.0], camera, clear: None, items: vec![] }], ..Default::default() };
            ground(&mut list, [-10.0, 10.0], -0.16);
            list.views[0].items[0].plate = is_vortex.then_some(PlatePart::Vortex);
            if has_glass {
                ground(&mut list, [-10.0, 10.0], 0.0);
                list.views[0].items[1].material.blend = crate::draw::Blend::Alpha;
            }
            let ground = list.views[0].items.len();
            let sides = [[1.0, 0.0], [0.0, 1.0]];
            list.spots.push(Spot { actor: Id::new(0), center: [0.0; 3], normal: [0.0, 0.0, 1.0], sides, material: Material::default(), repeats: 2.0, color: Rgba8([0, 0, 0, 200]), opacity: 1.0, fades: true, lowest: 0.0 });
            lay(&mut list);
            if has_glass && is_there {
                assert!(list.vertices[ground * 4..].iter().any(|v| v.pos[2] == ABOVE), "on shallow water, too");
            }
            assert_eq!(list.views[0].items.len() > ground, is_there, "{is_vortex} {has_glass}");
        }
    }

    #[test]
    fn where_the_ground_is_there_twice_the_spot_is_there_once() {
        let once = area(&laid(&[([-10.0, 10.0], 0.0)]));
        for height in [0.0, 0.02] {
            let twice = laid(&[([-10.0, 10.0], 0.0), ([0.0, 10.0], height)]);
            assert!((area(&twice) - once).abs() < 1e-3, "{height}: {} is not {once}", area(&twice));
        }
    }

    #[test]
    fn a_large_flat_disc_lies_whole_on_a_slope() {
        let camera = Camera { world_to_view: IDENTITY, scale: [1.0; 2], center: [0.0; 2], near: 1.0 };
        let mut list = DrawList { views: vec![View { rect: [0.0, 0.0, 640.0, 480.0], camera, clear: None, items: vec![] }], ..Default::default() };
        // It rises by a half for each unit.
        let corner = |x: f32, y: f32, z: f32| Vertex { pos: [x, y, z], uv: [0.0; 2], color: Rgba8([0, 0, 0, 200]) };
        list.is_ground = true;
        list.push(Space::World { object_to_world: IDENTITY }, Material::default(), &[corner(-9.0, -9.0, -4.5), corner(9.0, -9.0, 4.5), corner(9.0, 9.0, 4.5), corner(-9.0, 9.0, -4.5)], &[[0, 1, 2], [0, 2, 3]]);
        list.is_ground = false;
        list.push(Space::World { object_to_world: IDENTITY }, Material::default(), &[corner(-4.0, -4.0, 0.1), corner(4.0, -4.0, 0.1), corner(4.0, 4.0, 0.1), corner(-4.0, 4.0, 0.1)], &[[0, 1, 2], [0, 2, 3]]);
        let spot = Spot::of_a_disc(&list, 1..2, Id::new(0)).expect("a disc");
        assert_eq!((spot.sides, spot.color.0[3]), ([[4.0, 0.0], [0.0, 4.0]], 200));
        let drawn = list.indices.len();
        list.spots.push(spot);
        lay(&mut list);
        let laid: Vec<[Vertex; 3]> = list.indices[drawn..].as_chunks::<3>().0.iter().map(|t| t.map(|i| list.vertices[i as usize])).collect();
        assert!(laid.iter().flatten().all(|v| (v.pos[2] - ABOVE_ALL - v.pos[0] / 2.0).abs() < 1e-3 && v.color.0[3] == 200));
        assert!((area(&laid) - (64.0 - 4.0)).abs() < 1e-2, "{}", area(&laid));
    }

    #[test]
    fn where_nothing_is_drawn_it_lies_on_the_solid_ground() {
        assert!((area(&laid(&[])) - 3.75).abs() < 1e-3);
    }
}
