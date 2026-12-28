//! The search for contacts: what the balls of an actor's shape meet on their way.

use crate::chain::Chain;
use crate::collide::{Ball, Mesh, Part, Surface};
use crate::dynamics::contact::{Contact, Hit};
use crate::figure::ObjectList;
use crate::intersect::{capsule_side_entry, Aabb, Segment, Sphere, Triangle};
use crate::math::*;
use crate::scene::SceneNode;
use crate::transform::Transform;
use crate::world::{custom, Content, Standard, World};
use crate::zones::{self, Force, Zones};
use osp_image::{Field, Id, Image, LayoutError, Link, OrigLayout};
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

/// The original has room for this many.
pub const MOST: usize = 75;

/// Shapes of an actor's zones, by their numbers.
pub type ZoneShapes = Chain<Option<Id<Mesh>>>;

/// A sphere or a box around something, to see quickly whether it can be met: centre and radius, or lowest and highest
/// corner. Which of the two it is says whoever has it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds(pub [f32; 6]);

/// What the search needs to know of a level's solid things.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Solids {
    /// They never change, so copies of a world share them.
    pub meshes: Vec<Arc<Mesh>>,
    pub bounds: Vec<Bounds>,
    pub zone_shapes: Vec<ZoneShapes>,
    /// The mesh that is met in place of something visible, by the address of that.
    pub of_visible: BTreeMap<u32, Option<Id<Mesh>>>,
    /// What one sees of something visible, by the address of that: it hides what is behind it.
    pub seen: BTreeMap<u32, Option<Id<Mesh>>>,
}

/// Flags of a surface for this search.
mod surface {
    /// Meets only what is [`FOR_PICKY`].
    pub const PICKY: u16 = 0x8;
    pub const FOR_PICKY: u16 = 0x4;
}

/// Bits of [`SceneNode::flags`].
pub(crate) mod flag {
    /// Nobody meets it, nor what is below it.
    pub const NOT_SOLID: u32 = 0x1;
    pub const HIDDEN: u32 = 0x2;
    /// Its transform does not scale.
    pub const UNSCALED: u32 = 0x4;
    /// The bounds are a box in the world's directions.
    pub const BOX: u32 = 0x10;
    /// The bounds do not hold for what is below.
    pub const CHILDREN_APART: u32 = 0x200;
}

/// Bits of [`Zones::flags`].
mod zone {
    pub const NO_SCENERY: u8 = 0x01;
    pub const NO_MARKED_ACTORS: u8 = 0x02;
    pub const NO_ACTORS: u8 = 0x04;
    pub const NO_HERO: u8 = 0x08;
    pub const OWN_SECTOR_ONLY: u8 = 0x20;
}

/// Contacts so far: early ones first, and among those of one moment by the normal.
#[derive(Default)]
struct Found(Vec<Contact>);

/// In [`Contact::flags`] during the search.
const OF_ACTOR: u32 = 1;
const TWICE: u32 = 2;

impl Found {
    fn add(&mut self, new: Contact) {
        if new.own.has(surface::PICKY) && !new.other.has(surface::FOR_PICKY) {
            return;
        }
        let near = |a: f32, b: f32, most: f64| f64::from(a - b).abs() < most;
        if matches!(new.hit, Hit::Edge | Hit::Corner) {
            // Two triangles share an edge.
            let same = |c: &&mut Contact| {
                c.hit == new.hit
                    && c.node == new.node
                    && near(c.time, new.time, 0.001)
                    && (0..3).all(|i| near(c.point[i], new.point[i], 0.005) && near(c.normal[i], new.normal[i], 0.005))
            };
            if let Some(old) = self.0.iter_mut().find(same) {
                old.flags |= TWICE;
                return;
            }
        }
        let goes_before = |c: &Contact| {
            if near(new.time, c.time, f64::from(1e-4f32)) { c.normal[0] > new.normal[0] } else { new.time < c.time }
        };
        let at = self.0.iter().position(goes_before).unwrap_or(self.0.len());
        self.0.insert(at, new);
        self.0.truncate(MOST);
    }
}

/// A ball on its way, in the space of what it may meet.
struct Moving {
    from: Vec3,
    goal: Vec3,
    /// From the goal back to where it was.
    back: Vec3,
    radius: f32,
    /// A ball around the whole way, for quick tests.
    whole: Sphere,
    /// The quick test of a ball uses the ball at the goal instead, for a short way and if what came before was looked at
    /// closely. So the original can miss a ball that lies on the way, but not at its end.
    is_close: bool,
}

impl Moving {
    fn new(from: Vec3, goal: Vec3, radius: f32) -> Self {
        let back = sub(from, goal);
        let squared = dot(back, back);
        let is_close = squared < f64::from(0.001f32);
        let mut whole = Sphere { center: goal, radius };
        if !is_close {
            let length = squared.sqrt();
            let half = ((Wide::from(radius) + Wide::from(radius) + length) * 0.5) as f32;
            let share = (Wide::from(half) - Wide::from(radius)) / length;
            whole.center = std::array::from_fn(|i| goal[i] + (Wide::from(back[i]) * share) as f32);
            whole.radius = half;
        }
        Self { from, goal, back, radius, whole, is_close }
    }

    fn quick(&self) -> Sphere {
        if self.is_close { Sphere { center: self.goal, radius: self.radius } } else { self.whole }
    }

    fn step(&self) -> Segment {
        Segment { start: self.from, dir: self.back.map(|x| -x) }
    }
}

fn dot(a: Vec3, b: Vec3) -> Wide {
    mul(a[0], b[0]) + mul(a[1], b[1]) + mul(a[2], b[2])
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] - b[i])
}

fn times(v: Vec3, s: f32) -> Vec3 {
    v.map(|x| x * s)
}

/// Something that may be met.
enum Target<'a> {
    Mesh(&'a Mesh),
    Balls(&'a Mesh),
}

struct Meeting<'a> {
    at: &'a Transform,
    /// How much `at` stretches.
    scale: f32,
    node: Id<SceneNode>,
    flags: u32,
    found: &'a mut Found,
}

/// What a kind of contact says about itself, in the world.
struct Touching {
    time: f32,
    rest: Vec3,
    point: Vec3,
    normal: Vec3,
    hit: Hit,
}

impl Meeting<'_> {
    fn add(&mut self, ball: &Ball, moving: &Moving, other: Surface, t: Touching) {
        const FROM_SEARCH: u16 = 3;
        self.found.add(Contact {
            time: t.time,
            normal: t.normal,
            point: t.point,
            own: ball.surface,
            other,
            node: Some(self.node),
            flags: self.flags,
            unknown_2c: FROM_SEARCH,
            hit: t.hit,
            rest: t.rest,
            way: self.at.direction(moving.step().dir),
            center: self.at.point(moving.goal),
            radius: ball.radius,
            friction: 0.0,
            bounce: 0.0,
        });
    }

    /// Whether the ball stops on the triangle's face.
    fn face(&mut self, ball: &Ball, moving: &mut Moving, other: Surface, triangle: &Triangle) -> bool {
        let n = triangle.normal;
        // Straight through the ball, from the side that the normal points to.
        let through = |center: Vec3, radius: f32| {
            let offset = n.map(|x| x * radius);
            Segment { start: add(center, offset), dir: offset.map(|x| x * -2.0) }
        };
        moving.is_close = false;
        let quick = moving.whole;
        if !triangle.is_crossed(&through(quick.center, quick.radius)) {
            return false;
        }
        moving.is_close = true;
        let step = moving.step();
        let normal = apply(&self.at.rotation, n);
        if triangle.is_crossed(&through(moving.from, moving.radius)) {
            let height = dot(n, sub(triangle.corners[0], moving.goal)) as f32;
            let depth = moving.radius + height;
            if depth <= 0.0 {
                return false;
            }
            let point = add(moving.goal, times(n, height));
            if !triangle.contains(point) {
                return false;
            }
            let rest = self.at.direction(times(n, depth));
            self.add(ball, moving, other, Touching { time: -1.0, rest, point: self.at.point(point), normal, hit: Hit::One });
            return true;
        }
        let start = std::array::from_fn(|i| (mul(n[i], -moving.radius) + Wide::from(moving.from[i])) as f32);
        let fall = dot(n, step.dir) as f32;
        if let Some(hit) = triangle.crossing_or_touch(&Segment { start, dir: step.dir }, fall) {
            let point = self.at.point(hit.point);
            self.add(ball, moving, other, Touching { time: hit.t, rest: [0.0; 3], point, normal, hit: Hit::One });
        }
        // The original does not say that it found something here, so the edges are looked at, too.
        false
    }

    /// `third` is the corner that does not belong to the edge.
    fn edge(&mut self, ball: &Ball, moving: &mut Moving, other: Surface, edge: &Segment, third: Vec3, normal: Vec3) {
        moving.is_close = false;
        let quick = moving.whole;
        let touches = |center: Vec3, radius: f32| Sphere { center, radius }.touches_segment(edge);
        if !touches(quick.center, quick.radius) {
            return;
        }
        moving.is_close = true;
        let normal = apply(&self.at.rotation, normal);
        let hit = |p: Vec3| if third[2] < p[2] { Hit::Corner } else { Hit::Edge };
        // Share of the edge that is nearest to the goal.
        let share = (dot(edge.dir, sub(moving.goal, edge.start)) / dot(edge.dir, edge.dir)) as f32;
        if touches(moving.from, moving.radius) {
            let on_edge = edge.at(if share < 0.002 { 0.002 } else if share > 0.998 { 0.998 } else { share });
            let d = self.at.direction(sub(moving.goal, on_edge));
            let depth = mul(self.scale, moving.radius) - dot(d, normal);
            let rest = normal.map(|x| (depth * Wide::from(x)) as f32);
            let point = self.at.point(on_edge);
            self.add(ball, moving, other, Touching { time: -1.0, rest, point, normal, hit: hit(on_edge) });
        } else if let Some((entry, on_edge)) =
            capsule_side_entry(&moving.step(), edge, moving.radius)
        {
            let point = self.at.point(on_edge);
            self.add(ball, moving, other, Touching { time: entry.t, rest: [0.0; 3], point, normal, hit: hit(on_edge) });
        } else if touches(moving.goal, moving.radius) {
            const AFTER_THE_STEP: f32 = 1.5;
            let on_edge = edge.at(share);
            let d = self.at.direction(sub(moving.goal, on_edge));
            let one = 1.0 / dot(d, d).sqrt();
            let rest = d.map(|x| {
                let unit = (one * Wide::from(x)) as f32;
                (mul(unit, moving.radius) + Wide::from(-x)) as f32
            });
            let point = self.at.point(on_edge);
            self.add(ball, moving, other, Touching { time: AFTER_THE_STEP, rest, point, normal, hit: Hit::Corner });
        }
    }

    fn ball(&mut self, ball: &Ball, moving: &mut Moving, other: Surface, met: &Sphere) {
        let quick = moving.quick();
        let around = |radius: f32| Sphere { center: met.center, radius: met.radius + radius };
        if !around(quick.radius).contains(quick.center) {
            return;
        }
        moving.is_close = true;
        let sum = around(moving.radius);
        if sum.contains(moving.from) {
            const GAP: f64 = 0.001;
            let d = self.at.direction(sub(moving.goal, met.center));
            let one = 1.0 / dot(d, d).sqrt();
            let normal = d.map(|x| (one * Wide::from(x)) as f32);
            let center = self.at.point(met.center);
            let point = std::array::from_fn(|i| (mul(normal[i], met.radius) + Wide::from(center[i])) as f32);
            let out = Wide::from(sum.radius) + Wide::from(GAP as f32);
            let rest = std::array::from_fn(|i| (out * Wide::from(normal[i])) as f32 - d[i]);
            self.add(ball, moving, other, Touching { time: -1.0, rest, point, normal, hit: Hit::Three });
        } else if let Some((hit, normal)) = sum.entry(&moving.step()) {
            let share = moving.radius / sum.radius;
            let point = std::array::from_fn(|i| {
                let [center, on_sum] = [met.center[i], hit.point[i]].map(Wide::from);
                ((center - on_sum) * Wide::from(share) + on_sum) as f32
            });
            let normal = apply(&self.at.rotation, normal);
            let point = self.at.point(point);
            self.add(ball, moving, other, Touching { time: hit.t, rest: [0.0; 3], point, normal, hit: Hit::Three });
        }
    }

    fn triangle(&mut self, ball: &Ball, moving: &mut Moving, other: Surface, triangle: &Triangle) {
        for i in 0..3 {
            let [a, b, third] = [0, 1, 2].map(|k| triangle.corners[(i + k) % 3]);
            self.edge(ball, moving, other, &Segment { start: a, dir: sub(b, a) }, third, triangle.normal);
        }
    }
}

/// The way of a shape made of balls. `points` holds their centres.
struct Way<'a> {
    points: &'a [Vec3],
    balls: &'a [Ball],
    from: &'a Transform,
    to: &'a Transform,
}

impl Way<'_> {
    fn meet(&self, target: Target, mut meeting: Meeting) {
        let inverse = meeting.at.inverse();
        let (from, to) = (inverse.then_after(self.from), inverse.then_after(self.to));
        let scale = meeting.scale;
        let moving = |ball: &Ball| {
            let center = self.points[usize::from(ball.center)];
            let radius = ball.radius / scale;
            Moving::new(from.point(center), to.point(center), radius)
        };
        let (Target::Mesh(mesh) | Target::Balls(mesh)) = target;
        if let Some(root) = &mesh.octree {
            for ball in self.balls {
                let moving = &mut moving(ball);
                let cells = root.touching(&Aabb::around(&moving.quick()));
                let mut seen = HashSet::new();
                for (part, i) in cells.iter().flat_map(|c| &c.items).filter(|i| seen.insert(**i)) {
                    let i = usize::from(*i);
                    match &mesh.parts[usize::from(*part)] {
                        Part::Triangles { surface, faces } => {
                            let triangle = mesh.triangle(&faces[i]);
                            if !meeting.face(ball, moving, *surface, &triangle) {
                                meeting.triangle(ball, moving, *surface, &triangle);
                            }
                        }
                        Part::Spheres(balls) => {
                            meeting.ball(ball, moving, balls[i].surface, &mesh.sphere(&balls[i]));
                        }
                        _ => {}
                    }
                }
            }
            return;
        }
        for part in &mesh.parts {
            for ball in self.balls {
                let moving = &mut moving(ball);
                match part {
                    Part::Triangles { surface, faces } => {
                        for face in faces {
                            let triangle = mesh.triangle(face);
                            meeting.face(ball, moving, *surface, &triangle);
                            meeting.triangle(ball, moving, *surface, &triangle);
                        }
                    }
                    Part::Spheres(balls) => {
                        for met in balls {
                            meeting.ball(ball, moving, met.surface, &mesh.sphere(met));
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

impl Bounds {
    /// The same, larger by a way.
    fn along(&self, way: Vec3, is_box: bool) -> Self {
        let mut b = self.0;
        if is_box {
            for i in 0..3 {
                b[if way[i] > 0.0 { i + 3 } else { i }] += way[i];
            }
        } else {
            b[3] = (dot(way, way).sqrt() + Wide::from(b[3])) as f32;
        }
        Self(b)
    }

    /// Whether something with these bounds at `place` can meet something with others. The mover's always count as a sphere,
    /// also if they are a box: so it is in the original.
    fn can_meet(&self, place: &Transform, other: &Self, node: &SceneNode, at: &Transform, may_be_box: bool) -> bool {
        let [x, y, z, radius, ..] = self.0;
        let center = place.point([x, y, z]);
        let radius = place.largest_scale() * Wide::from(radius);
        let [a, b, c, d, e, f] = other.0;
        if may_be_box && node.flags & flag::BOX != 0 {
            let of = |corner: Vec3| add(at.position, corner);
            let theirs = Aabb { min: of([a, b, c]), max: of([d, e, f]) };
            return Aabb::around(&Sphere { center, radius: radius as f32 }).overlaps(&theirs);
        }
        let (their_center, their_radius) = if node.flags & flag::UNSCALED != 0 {
            (add([a, b, c], at.position), d)
        } else {
            (at.point([a, b, c]), (at.largest_scale() * Wide::from(d)) as f32)
        };
        let reach = radius + Wide::from(their_radius);
        let apart = |i: usize| {
            let d = Wide::from(center[i]) - Wide::from(their_center[i]);
            d * d
        };
        reach * reach >= apart(0) + apart(1) + apart(2)
    }
}

/// Which shapes of a kind are on, with their numbers: those of the state, unless a script says otherwise.
pub(crate) fn chosen(
    zones: &Zones,
    kind: zones::Kind,
    shapes: &ZoneShapes,
    current: &[u16],
) -> Vec<(u16, Id<Mesh>)> {
    let shape = |i: u16| Some((i, shapes.get(usize::from(i)).copied().flatten()?));
    if zones.forced(kind) == 0 {
        return current.iter().filter_map(|i| shape(*i)).collect();
    }
    let is_on = |i: &u16| match zones.force_of(kind, (*i).into()) {
        Force::On => true,
        Force::No => current.contains(i),
        _ => false,
    };
    (0..shapes.len() as u16).filter(is_on).filter_map(shape).collect()
}

impl World {
    /// The shapes of an actor's zones that are on, as one mesh with their balls.
    pub(crate) fn zone_mesh(&self, zones: &Zones, kind: zones::Kind) -> Mesh {
        let mut all = Mesh::default();
        let Some(shapes) = zones.shapes(kind) else { return all };
        let current = zones.current(kind).map_or(&[][..], |c| &self.zone_selections[c.index()]);
        let mut balls = vec![];
        for (_, mesh) in chosen(zones, kind, &self.solids.zone_shapes[shapes.index()], current) {
            let mesh = &self.solids.meshes[mesh.index()];
            let first = all.points.len() as u16;
            all.points.extend(&mesh.points);
            for part in &mesh.parts {
                if let Part::Spheres(own) = part {
                    balls.extend(own.iter().map(|b| Ball { center: b.center + first, ..*b }));
                }
            }
        }
        all.parts = vec![Part::Spheres(balls)];
        all
    }

    pub(crate) fn bounds_of(&self, node: &SceneNode) -> Option<&Bounds> {
        node.bounds.map(|b| &self.solids.bounds[b.index()])
    }

    pub(crate) fn solid_of(&self, visible: u32) -> Option<&Mesh> {
        self.solids.of_visible.get(&visible).copied().flatten().map(|m| &*self.solids.meshes[m.index()])
    }

    /// Everything that the shape of an actor meets on its way between two places.
    pub fn find_contacts(&self, node: Id<SceneNode>, from: &Transform, to: &Transform) -> Vec<Contact> {
        let actor = &self.actors[self.actor_id(node).index()];
        let Some(zones) = actor.zones.as_deref() else { return vec![] };
        if zones.shapes(zones::Kind::One).is_none() {
            return vec![];
        }
        let shape = self.zone_mesh(zones, zones::Kind::One);
        let [Part::Spheres(balls)] = &shape.parts[..] else { unreachable!("made so above") };
        let mut found = Found::default();
        let way = Way { points: &shape.points, balls, from, to };
        let step = sub(to.position, from.position);
        let own = &self.nodes[node.index()];
        let bounds = self.bounds_of(own).map(|b| b.along(step, own.flags & flag::BOX != 0));
        let mover = Mover { node, zones, bounds, way };

        let sector = actor.whereabouts.as_ref().and_then(|w| w.sector).expect("a sector");
        let near = if zones.flags & zone::OWN_SECTOR_ONLY == 0 { &self.sector(sector).neighbours[..] } else { &[] };
        const NOBODY: u8 = zone::NO_MARKED_ACTORS | zone::NO_ACTORS | zone::NO_HERO;
        if zones.flags & NOBODY != NOBODY {
            for sector in std::iter::once(&sector).chain(near) {
                for other in self.sector(*sector).actors.iter().filter(|o| **o != node) {
                    self.meet_actor(&mover, *other, &mut found);
                }
            }
        }
        if zones.flags & zone::NO_SCENERY == 0 && !self.sector(sector).is_virtual {
            for sector in std::iter::once(&sector).chain(near.iter().filter(|s| !self.sector(**s).is_virtual)) {
                self.meet_scenery(&mover, *sector, &mut found);
            }
        }
        for contact in &mut found.0 {
            const ACTOR: u32 = 2;
            const SCENERY: u32 = 1;
            const SHARED_EDGE: u32 = 4;
            let of = |bit: u32, yes: u32, no: u32| if contact.flags & bit != 0 { yes } else { no };
            contact.flags = of(OF_ACTOR, ACTOR, SCENERY) | of(TWICE, SHARED_EDGE, 0);
            [contact.friction, contact.bounce] = contact.other.grip;
        }
        found.0
    }

    fn meet(&self, mover: &Mover, target: Target, node: Id<SceneNode>, flags: u32, found: &mut Found) {
        let own = &self.nodes[node.index()];
        let at = &self.transforms[own.to_world.expect("a transform").index()];
        let scale = if own.flags & flag::UNSCALED != 0 { 1.0 } else { at.largest_scale() as f32 };
        mover.way.meet(target, Meeting { at, scale, node, flags, found });
    }

    fn can_meet(&self, mover: &Mover, node: &SceneNode, may_be_box: bool) -> bool {
        let (Some(own), Some(other)) = (&mover.bounds, self.bounds_of(node)) else { return true };
        let at = &self.transforms[node.to_world.expect("a transform").index()];
        own.can_meet(mover.way.to, other, node, at, may_be_box)
    }

    fn meet_actor(&self, mover: &Mover, other: Id<SceneNode>, found: &mut Found) {
        let standard = self.standard(other);
        let node = &self.nodes[other.index()];
        if standard.flags & Standard::AWAKE == 0 || node.flags & flag::NOT_SOLID != 0 {
            return;
        }
        let actor = &self.actors[self.actor_id(other).index()];
        let theirs = actor.zones.as_deref();
        // The higher number does not notice the lower one.
        if theirs.map_or(0, |z| z.rank) > mover.zones.rank {
            return;
        }
        let refuses = |zones: &Zones, whom: Id<SceneNode>| {
            let standard = self.standard(whom);
            let has = |bit: u8| zones.flags & bit != 0;
            has(zone::NO_MARKED_ACTORS) && standard.custom & custom::MARKED != 0
                || if self.play.hero == Some(whom) {
                    has(zone::NO_HERO)
                } else {
                    has(zone::NO_ACTORS) && standard.flags & Standard::FROM_POOL == 0
                }
        };
        if refuses(mover.zones, other) || theirs.is_some_and(|z| refuses(z, mover.node)) {
            return;
        }
        if !self.can_meet(mover, node, false) {
            return;
        }
        if let Some(zones) = theirs {
            let shape = self.zone_mesh(zones, zones::Kind::Three);
            self.meet(mover, Target::Balls(&shape), other, OF_ACTOR, found);
        }
        let Some(figure) = &actor.figure else { return };
        for limb in figure.limbs.used.iter().map(|l| &figure.limbs.all[usize::from(*l)]) {
            let Some(id) = limb.inner.or(limb.node) else { continue };
            let node = &self.nodes[id.index()];
            if let Some(shape) = node.content.shape_address().filter(|_| node.flags & flag::HIDDEN == 0) {
                if let Some(mesh) = self.solid_of(shape) {
                    self.meet(mover, Target::Mesh(mesh), id, OF_ACTOR, found);
                }
            }
        }
    }

    fn meet_scenery(&self, mover: &Mover, id: Id<SceneNode>, found: &mut Found) {
        let node = &self.nodes[id.index()];
        if node.flags & flag::NOT_SOLID != 0 {
            return;
        }
        let is_near = self.can_meet(mover, node, true);
        if is_near {
            if let Some(mesh) = node.content.scenery_address().and_then(|at| self.solid_of(at)) {
                self.meet(mover, Target::Mesh(mesh), id, 0, found);
            }
        }
        if is_near || node.flags & flag::CHILDREN_APART != 0 {
            let mut child = node.first_child;
            while let Some(id) = child {
                self.meet_scenery(mover, id, found);
                child = self.nodes[id.index()].next;
            }
        }
    }
}

struct Mover<'a> {
    node: Id<SceneNode>,
    zones: &'a Zones,
    bounds: Option<Bounds>,
    way: Way<'a>,
}

impl Solids {
    /// Notes the meshes of everything visible that the world knows. They are read with the next [`World::load`].
    pub(crate) fn connect<'a>(
        &mut self,
        nodes: impl Iterator<Item = &'a SceneNode> + Clone,
        lists: &[ObjectList],
        image: &Image,
        link: &mut Link,
    ) -> Result<(), LayoutError> {
        const TO_MESH: u32 = 0xc;
        let word = |at: u32| -> Result<u32, LayoutError> { Ok(u32::from_le_bytes(image.read(at)?)) };
        let shapes = nodes.clone().filter_map(|n| n.content.shape_address());
        let listed = lists.iter().flat_map(|l| &l.now).filter(|o| o.kind & 0xffff == 0 && o.shape != 0).map(|o| o.shape);
        let scenery = nodes.filter_map(|n| n.content.scenery_address());
        // A piece of scenery has one more thing between itself and what it consists of.
        let all: Vec<(u32, bool)> = shapes.chain(listed).map(|at| (at, false)).chain(scenery.map(|at| (at, true))).collect();
        for (at, is_scenery) in all {
            if self.of_visible.contains_key(&at) {
                continue;
            }
            let object = if is_scenery { word(at)? } else { at };
            let parts = if object == 0 { 0 } else { word(object + 4)? };
            let mesh = if parts == 0 { None } else { link.id::<Mesh>(word(parts + TO_MESH)?) };
            self.of_visible.insert(at, mesh);
            // In several degrees of detail; the finest is the first.
            const COUNT: u32 = 4;
            const MESHES: u32 = 0xc;
            let versions = if object == 0 { 0 } else { word(object)? };
            let has_any = versions != 0 && i16::from_le_bytes(image.read(versions + COUNT)?) > 0;
            let meshes = if has_any { word(versions + MESHES)? } else { 0 };
            let seen = if meshes == 0 { None } else { link.id::<Mesh>(word(meshes)?) };
            self.seen.insert(at, seen);
        }
        Ok(())
    }
}

impl Content {
    fn address(&self, kinds: u32) -> Option<u32> {
        match self {
            Self::Other { kind, at } if kind & kinds != 0 && *at != 0 => Some(*at),
            _ => None,
        }
    }

    /// A part of a figure.
    pub(crate) fn shape_address(&self) -> Option<u32> {
        self.address(0x8)
    }

    pub(crate) fn scenery_address(&self) -> Option<u32> {
        self.address(0x60)
    }
}

impl OrigLayout for Bounds {
    const SIZE: u32 = 0x10;
    const FIELDS: &'static [Field] = &[];
    fn from_image(image: &Image, at: u32, link: &mut Link) -> Result<Self, LayoutError> {
        let [a, b, c, d] = <[f32; 4]>::from_image(image, at, link)?;
        // A sphere ends here, and nothing may follow.
        let [e, f] = <[f32; 2]>::from_image(image, at + 0x10, link).unwrap_or_default();
        Ok(Self([a, b, c, d, e, f]))
    }
    /// They never change.
    fn to_image(&self, _: &mut Image, _: u32, _: &Link) -> Result<(), LayoutError> {
        Ok(())
    }
}

impl OrigLayout for Mesh {
    const SIZE: u32 = 0x44;
    const FIELDS: &'static [Field] = &[];
    fn from_image(image: &Image, at: u32, link: &mut Link) -> Result<Self, LayoutError> {
        Self::read(image, at, link)
    }
    fn to_image(&self, _: &mut Image, _: u32, _: &Link) -> Result<(), LayoutError> {
        Ok(())
    }
}
