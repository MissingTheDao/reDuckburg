//! What a body touches, and which of it counts. Collision finds more contacts than there are walls: every filter here
//! drops some of them.

use super::{does, dot, is_small, state, sub, Advanced, Basic, Body, SMALL};
use crate::collide::Surface;
use crate::math::*;
use crate::scene::SceneNode;
use osp_image::{orig_enum, orig_struct, Id};

/// Flags of collision materials, as far as they matter here.
pub mod surface {
    pub const SLIDES: u16 = 0x01;
    pub const BOUNCES: u16 = 0x02;
    /// On the body's own shape: it does not stand on this one.
    pub const NO_GROUND: u16 = 0x10;
    pub const HANG: u16 = 0x20;
    pub const CLIMB: u16 = 0x40;
    /// Needs both sides to have it.
    pub const SPECIAL: u16 = 0x4000;
    /// `HANG` or `CLIMB` count only without this.
    pub const NOT_NOW: u16 = 0x8000;
}

orig_enum! {
    /// Which parts met.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum Hit: u16 {
        #[default]
        None = 0,
        One = 1, Two = 2, Three = 3, Four = 4, Five = 5, Six = 6,
        Edge = 7,
        Corner = 8,
        Nine = 9, Ten = 10, Eleven = 11, Twelve = 12,
        /// Sorted out.
        Dropped = 99,
    }
}

orig_struct! {
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Contact: 0x68 {
        /// When in the step, 0 to 1. Negative: they already were inside each other.
        0x00 time: f32,
        0x04 normal: Vec3,
        0x10 point: Vec3,
        /// Of the body's shape and of what it met.
        0x1c own: Surface,
        0x20 other: Surface,
        0x24 node: Option<Id<SceneNode>>,
        0x28 flags: u32,
        /// Set by the search, read by nobody we know.
        0x2c unknown_2c: u16,
        0x2e hit: Hit,
        /// From the end of the step back to the contact: the way out.
        0x30 rest: Vec3,
        /// From the shape's centre to the contact, or the step if it was one.
        0x3c way: Vec3,
        0x48 center: Vec3,
        0x54 radius: f32,
        0x58 friction: f32,
        0x5c bounce: f32,
    }
}

impl Contact {
    pub const NONE: Self = Self {
        time: 0.0,
        normal: [0.0; 3],
        point: [0.0; 3],
        own: Surface::NONE,
        other: Surface::NONE,
        node: None,
        flags: 0,
        unknown_2c: 0,
        hit: Hit::None,
        rest: [0.0; 3],
        way: [0.0; 3],
        center: [0.0; 3],
        radius: 0.0,
        friction: 0.0,
        bounce: 0.0,
    };
    /// In `flags`: an edge between two triangles that lie flat against each other. The rest of the flags say what was met.
    pub(super) const INNER_EDGE: u32 = 4;

    pub fn is_dropped(&self) -> bool {
        self.hit == Hit::Dropped
    }

    pub(super) fn is_edge(&self) -> bool {
        matches!(self.hit, Hit::Edge | Hit::Corner)
    }

    pub(super) fn drop_now(&mut self) {
        self.hit = Hit::Dropped;
    }

    fn drop_if(&mut self, wrong: bool) {
        if wrong {
            self.hit = Hit::Dropped;
        }
    }

    pub(super) fn is_special(&self) -> bool {
        self.own.has(surface::SPECIAL) && self.other.has(surface::SPECIAL)
    }

    /// Whether the surface is meant for hanging or climbing just now.
    pub(super) fn invites(&self, to: u16) -> bool {
        self.other.has(to) && !self.other.has(surface::NOT_NOW)
    }

    /// Works out what is left of the step after the contact, or for one that began outside the step, its point.
    fn complete(&mut self, step: Vec3) {
        if self.time > 1.0 {
            self.time = 1.0;
            let s = 1.0 / length_squared(self.way).sqrt();
            let [x, y, z] = self.way.map(Wide::from);
            let toward = [
                self.radius * (x * s) as f32,
                self.radius * (y * s) as f32,
                (Wide::from(self.radius) * (s * z)) as f32,
            ];
            self.point = add(toward, self.center);
        } else if self.time >= 0.0 {
            self.rest = super::scale_wide(step, 1.0 - Wide::from(self.time));
        }
    }
}

fn alive(contacts: &mut [Contact]) -> impl Iterator<Item = &mut Contact> {
    contacts.iter_mut().filter(|c| !c.is_dropped())
}

pub fn complete(contacts: &mut [Contact], step: Vec3) {
    alive(contacts).for_each(|c| c.complete(step));
}

/// Drops contacts after which nothing of the step is left.
pub fn drop_finished(contacts: &mut [Contact]) {
    alive(contacts).for_each(|c| c.drop_if(is_small(c.rest)));
}

impl Basic {
    pub fn is_wall(&self, normal: Vec3) -> bool {
        -self.floor_normal < normal[2] && normal[2] < self.floor_normal
    }

    pub fn is_floor(&self, normal: Vec3) -> bool {
        self.floor_normal <= normal[2]
    }

    pub fn is_ceiling(&self, normal: Vec3) -> bool {
        normal[2] < -self.floor_normal
    }

    /// How much of the movement along a surface goes on.
    pub fn friction_at(&self, contact: Option<&Contact>) -> f32 {
        self.surface_value(contact, surface::SLIDES, |c| c.friction, self.friction)
    }

    /// How much of the movement against a surface comes back.
    pub fn bounce_at(&self, contact: Option<&Contact>) -> f32 {
        self.surface_value(contact, surface::BOUNCES, |c| c.bounce, self.bounce)
    }

    fn surface_value(&self, contact: Option<&Contact>, all: u16, of: fn(&Contact) -> f32, own: f32) -> f32 {
        match contact {
            None => 0.0,
            Some(_) if self.does(does::OWN_SURFACE) => own,
            Some(c) if c.other.has_mechanics => of(c),
            Some(c) if c.other.has(all) => 1.0,
            Some(_) => 0.0,
        }
    }

    /// A wall met at a corner counts only once: drops corners where another wall is met at the same point. After the
    /// first corner that stays because of that, all later ones stay too; the original forgets to ask anew.
    pub fn drop_wall_corners(&self, contacts: &mut [Contact]) {
        let mut alone = true;
        for i in 0..contacts.len() {
            let c = contacts[i];
            if c.hit != Hit::Corner || !self.is_wall(c.normal) || c.flags & Contact::INNER_EDGE != 0 {
                continue;
            }
            let mut others = contacts.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, o)| o);
            if others.any(|o| o.is_edge() && self.is_wall(o.normal) && is_small(sub(c.point, o.point))) {
                alone = false;
            }
            contacts[i].drop_if(alone);
        }
    }

    /// Drops walls that lie behind the edge of the floor the body stands on.
    pub fn drop_walls_below(&self, contacts: &mut [Contact], floor: &Contact) {
        let edge = |c: &&Contact| {
            !c.is_dropped() && self.is_floor(c.normal) && c.is_edge() && c.point[2] <= floor.point[2]
        };
        let from = contacts.iter().find(edge).unwrap_or(floor).point;
        for c in alive(contacts).filter(|c| self.is_wall(c.normal)) {
            let height = (mul(floor.normal[1], c.point[1] - from[1])
                + mul(floor.normal[0], c.point[0] - from[0])
                + mul(floor.normal[2], c.point[2] - from[2])) as f32;
            c.drop_if(height <= 0.0);
        }
    }

    /// The floor to stand on, by its place in the list, and whether it is the first one. A lower floor in front of a
    /// step counts instead if it faces the way the body goes.
    pub fn choose_floor(&self, contacts: &[Contact], way: Vec3) -> (Option<usize>, bool) {
        const MIDDLE: f32 = 0.5;
        const STEP: f32 = 0.45;
        let mut chosen: Option<usize> = None;
        let mut distance = 0.0;
        let mut is_first = true;
        for (i, c) in contacts.iter().enumerate().filter(|(_, c)| !c.is_dropped() && self.is_floor(c.normal)) {
            let Some(best) = chosen.map(|b| &contacts[b]) else {
                if self.is(state::NEW_KIND) && c.time >= 0.0 {
                    return (Some(i), is_first);
                }
                distance = (c.time - MIDDLE).abs();
                chosen = Some(i);
                continue;
            };
            let below = best.point[2] - c.point[2];
            if below <= STEP || dot(c.normal, way) >= Wide::from(SMALL) {
                continue;
            }
            let far = length_squared(way).sqrt() as f32;
            let whole = (mul(far, far) + mul(below, below)).sqrt() as f32;
            let flat = if whole == 0.0 { 1.0 } else { Wide::from(far) / Wide::from(whole) };
            if flat < dot(best.normal, c.normal) && (c.time - MIDDLE).abs() < distance {
                distance = (c.time - MIDDLE).abs();
                chosen = Some(i);
                is_first = false;
            }
        }
        (chosen, is_first)
    }

    /// Whether the edge `of` belongs to a step that the body can go up: a wall at the same point that it goes away
    /// from, and a floor at most a step lower.
    pub fn is_step(&self, contacts: &[Contact], of: usize, way: Vec3) -> bool {
        const STEP: f32 = 0.45;
        let edge = &contacts[of];
        if !edge.is_edge() {
            return false;
        }
        let (mut found, mut has_wall) = (false, false);
        for (i, c) in contacts.iter().enumerate().filter(|(i, c)| *i != of && !c.is_dropped()) {
            let from = sub(edge.point, c.point);
            if self.is_wall(c.normal) {
                let away = (mul(c.normal[0], way[0]) + mul(way[1], c.normal[1]) + mul(way[2], c.normal[2])) as f32;
                has_wall |= from == [0.0; 3] && away < 0.0;
            } else if self.is_floor(c.normal) && from[2] < STEP && from != [0.0; 3] && has_wall && i > of {
                found = true;
                has_wall = false;
            }
        }
        found
    }

    /// While hanging, only ceilings to hang on count, and walls in the way.
    pub fn keep_for_hanging(&self, contacts: &mut [Contact], way: Vec3) {
        for c in alive(contacts) {
            let wrong = if c.invites(surface::HANG) {
                c.normal[2] > 0.0
            } else {
                self.is_ceiling(c.normal) || self.is_wall(c.normal) && dot(c.normal, way) > 0.0
            };
            c.drop_if(wrong);
        }
    }

    /// While climbing, drops walls behind the body and what it moves away from.
    pub fn keep_for_climbing(&self, contacts: &mut [Contact], way: Vec3) {
        let back = self.current.rotation[1];
        for c in alive(contacts) {
            let facing = mul(c.normal[0], back[0]) + mul(back[1], c.normal[1]) + mul(back[2], c.normal[2]);
            c.drop_if(if c.invites(surface::CLIMB) {
                facing < Wide::from(-0.707f32)
            } else {
                facing < Wide::from(-0.95f32) || dot(c.normal, way) > Wide::from(SMALL)
            });
        }
    }

    /// Drops what the body touches with the wrong side, for example through a thin wall.
    pub fn drop_behind(&self, contacts: &mut [Contact]) {
        for c in alive(contacts).filter(|c| !c.is_special()) {
            let way = if is_small(c.way) { [0.0; 3] } else { normalized(c.way) };
            let toward = |v: Vec3| mul(c.normal[1], v[1]) + mul(c.normal[0], v[0]) + mul(c.normal[2], v[2]);
            let inside = || {
                let reach = add(sub(c.point, c.center), c.way);
                c.radius == 0.0 || toward(reach) > 0.0
            };
            let wrong = toward(way) > Wide::from(0.707f32) || !self.is(state::PUSHES) && inside();
            c.drop_if(wrong);
        }
    }

    /// Drops floors under shapes that do not stand on anything.
    pub fn drop_bad_floors(&self, contacts: &mut [Contact]) {
        for c in alive(contacts) {
            c.drop_if(self.is_floor(c.normal) && c.own.has(surface::NO_GROUND));
        }
    }
}

impl Advanced {
    /// Drops walls that the body leaves, unless it only just touches them; and floors that lie much below `floor`.
    pub fn drop_left(&self, basic: &Basic, contacts: &mut [Contact], way: Vec3, floor: Option<&Contact>) {
        for c in alive(contacts) {
            if basic.is_wall(c.normal) {
                let toward = mul(way[0], c.normal[0]) + mul(way[1], c.normal[1]) + mul(way[2], c.normal[2]);
                if toward <= 0.0 {
                    let reach = scale(self.ground, c.radius);
                    let from = sub(sub(c.point, basic.previous.position), reach);
                    if dot(c.normal, from) <= 0.0 {
                        continue;
                    }
                }
                c.drop_if(true);
            } else if let (false, Some(floor)) = (basic.is_floor(c.normal), floor) {
                c.drop_if(dot(floor.normal, sub(c.point, floor.point)) < Wide::from(0.9f32));
            }
        }
    }
}

impl Body {
    /// While hanging from an edge: only walls above the lowest floor count, or above where the body hangs.
    /// `platform_height` is the place of the platform it is on.
    pub fn keep_above_floor(&self, contacts: &mut [Contact], platform_height: Option<f32>) {
        let mut lowest: Option<Contact> = None;
        for c in contacts.iter().filter(|c| !c.is_dropped() && self.basic.is_floor(c.normal)) {
            if c.point[2] < lowest.map_or(3.402_822e38, |l| l.point[2]) {
                lowest = Some(*c);
            }
        }
        let height = self.complex.as_ref().map_or(0.0, |c| c.hanging_height) + platform_height.unwrap_or(0.0);
        for c in alive(contacts) {
            let below = || match &lowest {
                None => c.point[2] <= height,
                Some(floor) => dot(floor.normal, sub(c.point, floor.point)) < Wide::from(0.005f32),
            };
            c.drop_if(self.basic.is_floor(c.normal) || c.time > 1.0 || c.is_edge() || below());
        }
    }
}
