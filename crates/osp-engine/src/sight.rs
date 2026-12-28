//! What lies on a line: what hides the target from the camera, and the ground under an actor, for its shadow.

use crate::contacts::flag;
use crate::dynamics::sub;
use crate::intersect::{Aabb, Segment, Sphere};
use crate::math::*;
use crate::scene::SceneNode;
use crate::transform::Transform;
use crate::world::{custom, Content, Standard, World};
use crate::zones;
use osp_image::Id;

/// Whom a look is for: it starts in one of these sectors and ends in the other.
pub struct Between {
    pub own: Id<SceneNode>,
    pub other: Id<SceneNode>,
}

/// What counts for a look.
#[derive(Clone, Copy, Debug)]
pub struct Obstacles {
    pub scenery: bool,
    /// Actors of this rank.
    pub actors: Option<u8>,
}

/// The original looks along lines between whole millimetres.
fn to_millimetres(v: Vec3) -> Vec3 {
    v.map(|x| (Wide::from((Wide::from(x) * 1000.0) as i32) * Wide::from(0.001f32)) as f32)
}

/// Where a line meets the ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ground {
    pub point: Vec3,
    pub normal: Vec3,
    /// What it belongs to.
    pub node: Id<SceneNode>,
}

/// A line that ends at the first thing it met.
/// What a line can meet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Along {
    Scenery,
    Actors,
    Both,
}

/// Scenery that takes no shadows.
pub(crate) const NO_SHADOWS: u32 = 1 << 7;

struct Fall {
    line: Segment,
    ground: Option<Ground>,
}

impl World {
    /// The ground that an actor's shadow falls on: scenery, or an actor that takes shadows. `None` if it is steep or far below.
    pub fn ground_below(&self, node: Id<SceneNode>, sector: Id<SceneNode>) -> Option<Ground> {
        /// The search begins above the actor's place and ends below it.
        const ABOVE: f32 = 1.8;
        const LENGTH: f32 = 14.5;
        const FLAT: f32 = 0.5;
        let [x, y, z] = self.transforms[self.nodes[node.index()].to_world?.index()].position;
        let line = Segment { start: [x, y, z + ABOVE], dir: [0.0, 0.0, -LENGTH] };
        self.takes_shadow_of(node, sector, line).filter(|g| g.normal[2] > FLAT)
    }

    /// Where on a line that begins at an actor its shadow falls, however steep it is there.
    pub(crate) fn takes_shadow_of(&self, node: Id<SceneNode>, sector: Id<SceneNode>, line: Segment) -> Option<Ground> {
        let own = &self.nodes[node.index()];
        let mut fall = Fall { line, ground: None };
        if let Some(carrier) = own.parent.filter(|p| matches!(self.nodes[p.index()].content, Content::Actor(_))) {
            self.fall_on_actor(carrier, &mut fall);
        } else {
            let sector_of = self.sector(sector);
            sector_of.actors.iter().filter(|a| **a != node).for_each(|a| self.fall_on_actor(*a, &mut fall));
            self.fall_on(sector, NO_SHADOWS, &mut fall);
            for near in &sector_of.awake {
                if self.sector(*near).bounds.entry(&fall.line).is_some() {
                    self.sector(*near).actors.iter().for_each(|a| self.fall_on_actor(*a, &mut fall));
                }
            }
            sector_of.neighbours.iter().for_each(|s| self.fall_on(*s, NO_SHADOWS, &mut fall));
        }
        fall.ground
    }

    fn fall_on_actor(&self, node: Id<SceneNode>, fall: &mut Fall) {
        let standard = self.standard(node);
        if standard.custom & custom::TAKES_SHADOWS != 0 && standard.flags & Standard::AWAKE != 0 {
            self.fall_on(node, 0, fall);
        }
    }

    /// Where a line that an actor looks along first meets something. The outer `None` if the start is in no sector.
    pub fn first_on_line(&self, me: Id<SceneNode>, start: Vec3, dir: Vec3, what: Along) -> Option<Option<Vec3>> {
        const NOT_FOR_LINES: u32 = 1 << 6;
        let root = self.sector_root?;
        let sector = self.find_sector(root, start);
        let mut fall = Fall { line: Segment { start, dir }, ground: None };
        if what != Along::Actors {
            self.fall_on(sector.unwrap_or(root), NOT_FOR_LINES, &mut fall);
            let others = sector.into_iter().flat_map(|s| &self.sector(s).in_sight).take_while(|(_, on_demand)| !on_demand);
            for (other, _) in others.filter(|(s, _)| !self.sector(*s).is_virtual) {
                self.fall_on(*other, NOT_FOR_LINES, &mut fall);
            }
        }
        if what != Along::Scenery {
            let own = self.sector(sector?);
            own.actors.iter().for_each(|a| self.line_on_actor(*a, me, &mut fall));
            for near in &own.awake {
                if self.sector(*near).bounds.entry(&fall.line).is_some() {
                    self.sector(*near).actors.iter().for_each(|a| self.line_on_actor(*a, me, &mut fall));
                }
            }
        }
        Some(fall.ground.map(|g| g.point))
    }

    fn line_on_actor(&self, node: Id<SceneNode>, me: Id<SceneNode>, fall: &mut Fall) {
        /// In the level's own bits of an actor.
        const STOPS_LINES: u32 = 1 << 4;
        let standard = self.standard(node);
        if node != me && standard.custom & STOPS_LINES != 0 && standard.flags & Standard::AWAKE != 0 {
            self.fall_on(node, 0, fall);
        }
    }

    /// Ends the line at a node or at something that hangs at it. Scenery with one of the flags `skipped` does not count.
    fn fall_on(&self, id: Id<SceneNode>, skipped: u32, fall: &mut Fall) {
        let node = &self.nodes[id.index()];
        let is_actor = matches!(node.content, Content::Actor(_));
        if node.flags & flag::NOT_SOLID != 0 || !is_actor && node.flags & skipped != 0 {
            return;
        }
        let at = &self.transforms[node.to_world.expect("a transform").index()];
        let is_near = self.is_near(node, at, &fall.line);
        if is_near {
            let zone_mesh;
            let mesh = match node.content {
                Content::Actor(actor) => {
                    zone_mesh = self.actors[actor.index()].zones.as_deref().map(|z| self.zone_mesh(z, zones::Kind::Three));
                    zone_mesh.as_ref()
                }
                content => self.solid_of(content.shape_address().or(content.scenery_address()).unwrap_or(0)),
            };
            if let Some((mesh, contact)) = mesh.and_then(|m| Some((m, m.contacts_in_world(&own_line(node, at, &fall.line), at, 0).first().copied()?))) {
                let normal = normalized(at.direction(mesh.normal_at(contact.item, || at.inverse().point(contact.point))));
                fall.line.dir = sub(contact.point, fall.line.start);
                fall.ground = Some(Ground { point: contact.point, normal, node: id });
            }
        }
        if is_near || node.flags & flag::CHILDREN_APART != 0 {
            self.children(id).for_each(|c| self.fall_on(c, skipped, fall));
        }
    }

    /// Whether a line comes near everything that a node shows.
    fn is_near(&self, node: &SceneNode, at: &Transform, line: &Segment) -> bool {
        self.bounds_of(node).is_none_or(|b| {
            let [x, y, z, radius, e, f] = b.0;
            if node.flags & flag::BOX != 0 {
                let of = |corner: Vec3| add(corner, at.position);
                return Aabb { min: of([x, y, z]), max: of([radius, e, f]) }.entry(line).is_some();
            }
            let center = add(at.position, apply(&at.rotation, [x, y, z]));
            Sphere { center, radius: (at.largest_scale() * Wide::from(radius)) as f32 }.touches_segment(line)
        })
    }

    /// Whether something in two sectors and those next to them lies between two points.
    pub fn is_hidden(&self, from: Vec3, to: Vec3, between: &Between, what: Obstacles) -> bool {
        if from == to {
            return false;
        }
        let from = to_millimetres(from);
        let line = Segment { start: from, dir: sub(to_millimetres(to), from) };
        let mut sectors = vec![between.other, between.own];
        for sector in [between.other, between.own] {
            sectors.extend(&self.sector(sector).neighbours);
        }
        let mut seen = vec![];
        sectors.into_iter().any(|sector| {
            let is_new = !seen.contains(&sector);
            seen.push(sector);
            is_new && (what.scenery && self.hides(sector, &line) || what.actors.is_some_and(|rank| self.actors_hide(sector, &line, rank)))
        })
    }

    fn actors_hide(&self, sector: Id<SceneNode>, line: &Segment, rank: u8) -> bool {
        /// In the level's own bits of an actor: one never looks through it.
        const HIDES: u32 = 1 << 25;
        self.sector(sector).actors.iter().any(|node| {
            let actor = &self.actors[self.actor_id(*node).index()];
            let counts = actor.zones.as_ref().is_some_and(|z| z.rank == rank)
                || actor.standard.as_ref().is_some_and(|s| s.custom & HIDES != 0);
            counts && self.nodes[node.index()].child_count != 0 && self.hides(*node, line)
        })
    }

    /// Whether a node, or something that hangs at it and is no actor, lies on a line.
    pub(crate) fn hides(&self, id: Id<SceneNode>, line: &Segment) -> bool {
        let node = &self.nodes[id.index()];
        let at = &self.transforms[node.to_world.expect("a transform").index()];
        let is_near = self.is_near(node, at, line);
        if is_near {
            let is_on_line = match node.content {
                Content::Actor(actor) => {
                    let zones = self.actors[actor.index()].zones.as_deref();
                    zones.is_some_and(|z| self.zone_mesh(z, zones::Kind::Three).blocks(&own_line(node, at, line)))
                }
                content => {
                    let visible = content.shape_address().or(content.scenery_address());
                    let mesh = visible.and_then(|at| self.solids.seen.get(&at).copied().flatten());
                    mesh.is_some_and(|m| self.solids.meshes[m.index()].blocks(&own_line(node, at, line)))
                }
            };
            if is_on_line {
                return true;
            }
        } else if node.flags & flag::CHILDREN_APART == 0 {
            return false;
        }
        self.children(id).any(|c| !matches!(self.nodes[c.index()].content, Content::Actor(_)) && self.hides(c, line))
    }
}

/// A line in a node's own space.
fn own_line(node: &SceneNode, at: &Transform, line: &Segment) -> Segment {
    if node.flags & flag::UNSCALED != 0 {
        // Turned neither: such nodes are in the world's own directions.
        return Segment { start: sub(line.start, at.position), dir: line.dir };
    }
    let inverse = at.inverse();
    Segment { start: inverse.point(line.start), dir: inverse.direction(line.dir) }
}
