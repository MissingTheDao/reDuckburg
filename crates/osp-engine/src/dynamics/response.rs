//! What contacts do to a body.

use super::contact::{surface, Contact, Hit};
use super::{does, dot, is_small, state, sub, Basic, Body, SMALL};
use crate::math::*;
use crate::scene::SceneNode;
use crate::transform::Transform;
use crate::world::custom;
use osp_image::{orig_struct, Id};

orig_struct! {
    /// What the body touched in this step, one contact of each sort. `kinds` says which of them are from this step.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Touched: 0x274 {
        0x000 kinds: u32,
        0x004 first: Contact,
        0x06c floor: Contact,
        0x0d4 wall: Contact,
        /// Another body, or something that moves.
        0x13c body: Contact,
        0x1a4 special: Contact,
        0x20c ceiling: Contact,
    }
}

impl Touched {
    pub const NOTHING: Self = Self {
        kinds: 0,
        first: Contact::NONE,
        floor: Contact::NONE,
        wall: Contact::NONE,
        body: Contact::NONE,
        special: Contact::NONE,
        ceiling: Contact::NONE,
    };
}

pub mod touched {
    pub const FLOOR: u32 = 0x01;
    pub const WALL: u32 = 0x04;
    pub const CEILING: u32 = 0x10;
    pub const SPECIAL: u32 = 0x40;
    /// Another body ran into this one.
    pub const BUMPED: u32 = 0x80;
    pub const BODY: u32 = 0x1_0000;
}

/// The world around a moving body.
pub trait Around {
    /// Everything the body's shapes meet on the way between two places, at most `most`.
    fn contacts(&mut self, from: &Transform, to: &Transform, most: usize) -> Vec<Contact>;
    /// The custom flags of the actor that a node belongs to.
    fn actor_flags(&self, node: Id<SceneNode>) -> u32;
    /// The moving body met another one.
    fn bumped(&mut self, into: &Contact);
}

pub const MOST_CONTACTS: usize = 75;

/// What the original keeps in variables between the steps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Memory {
    /// Height of the last special surface that was met.
    pub special_height: f32,
    /// How often the movement of this step was split already.
    pub depth: u32,
    pub looks_ahead: bool,
    /// The way at the beginning of a climbing step.
    pub climbing_way: Vec3,
    /// How many contacts still have room.
    pub room: usize,
}

impl Default for Memory {
    fn default() -> Self {
        Self { special_height: 0.0, depth: 0, looks_ahead: false, climbing_way: [0.0; 3], room: MOST_CONTACTS }
    }
}

/// The moving actor, apart from its body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Me {
    /// Its scene node's place in the world.
    pub place: Transform,
    /// Its brain wants to be held by special surfaces.
    pub held_by_special: bool,
    /// How many steps there are between two looks for contacts.
    pub look_every: u8,
    /// Looks for contacts even when it does not move.
    pub always_looks: bool,
    /// Can be squeezed between floor and ceiling.
    pub can_be_squeezed: bool,
    /// Height of the platform it is on.
    pub platform_height: Option<f32>,
}

/// One body on its way through a step.
pub struct Mover<'a, A> {
    pub body: &'a mut Body,
    pub me: &'a Me,
    pub around: &'a mut A,
    pub memory: &'a mut Memory,
    pub touched: &'a mut Touched,
}

/// A slot of [`Touched`]. The first contact of a sort stays, unless it was an edge and a surface follows.
fn keep(slot: &mut Contact, holds_edge: &mut Option<bool>, new: &Contact) {
    if *holds_edge != Some(false) && (holds_edge.is_none() || !new.is_edge()) {
        *slot = *new;
        *holds_edge = Some(new.is_edge());
    }
}

impl<A: Around> Mover<'_, A> {
    /// Notes what the body touches: contacts up to number `last` and those at the same moment.
    pub fn note(&mut self, contacts: &[Contact], last: i32) {
        const OTHER_EFFECT: u16 = 0x1f88;
        let basic = &self.body.basic;
        let mut held = [None; 6];
        let mut time = 2.0;
        for (i, c) in contacts.iter().enumerate().filter(|(_, c)| !c.is_dropped()) {
            if last < i as i32 && time != c.time {
                break;
            }
            time = c.time;
            keep(&mut self.touched.first, &mut held[0], c);
            if c.flags & 2 != 0 || c.flags & 9 == 9 {
                keep(&mut self.touched.body, &mut held[1], c);
            }
            if c.is_special() || c.other.has(surface::NOT_NOW) && c.other.has(OTHER_EFFECT) {
                keep(&mut self.touched.special, &mut held[2], c);
            } else if c.normal[2] > basic.floor_normal {
                keep(&mut self.touched.floor, &mut held[3], c);
            } else if c.normal[2] <= -basic.floor_normal {
                keep(&mut self.touched.ceiling, &mut held[4], c);
            } else {
                keep(&mut self.touched.wall, &mut held[5], c);
            }
        }
        use touched::*;
        for (held, kind) in held[1..].iter().zip([BODY, SPECIAL, FLOOR, CEILING, WALL]) {
            if held.is_some() {
                self.touched.kinds |= kind;
            }
        }
        if held[1].is_some() {
            self.around.bumped(&self.touched.body);
        }
        if let Some(advanced) = &mut self.body.advanced {
            if held[3].is_some() {
                advanced.ground = self.touched.floor.normal;
            }
            if held[5].is_some() {
                advanced.wall = self.touched.wall.normal;
            }
        }
    }

    /// The contacts on the way between two places, without those that do not concern the body now. `None` if there is
    /// nothing left. The way is looked at from its end: `rest` leads back out of the obstacles.
    pub fn look(&mut self, from: &Transform, to: &Transform, keep_behind: bool) -> (Vec<Contact>, bool) {
        /// On the body's own shape: it only looks for ledges. And on ledges.
        const LEDGE_FINDER: u16 = 0x08;
        const LEDGE: u16 = 0x04;
        const OTHER_EFFECT: u16 = 0x1f88;
        let mut contacts = self.around.contacts(from, to, self.memory.room);
        if !keep_behind {
            self.body.basic.drop_behind(&mut contacts);
        }
        self.body.basic.drop_bad_floors(&mut contacts);
        if contacts.is_empty() {
            return (contacts, false);
        }
        if self.body.basic.is(state::PUSHES) {
            self.body.keep_above_floor(&mut contacts, self.me.platform_height);
        }
        super::contact::complete(&mut contacts, sub(from.position, to.position));

        let side = self.me.place.rotation[1];
        let mut ledge: Option<(f32, Contact)> = None;
        let mut was_held = false;
        let mut any = false;
        for i in 0..contacts.len() {
            let c = contacts[i];
            if c.is_dropped() {
                continue;
            }
            let stays = if c.own.has(LEDGE_FINDER) {
                if c.other.has(LEDGE) && self.body.basic.is_floor(c.normal) {
                    let way = sub(c.point, self.me.place.position);
                    let way = if is_small(way) { way } else { normalized(way) };
                    let aside = (mul(side[1], way[1]) + mul(side[0], way[0]) + mul(side[2], way[2])) as f32;
                    if ledge.map_or(-1.0, |(best, _)| best) < aside.abs() {
                        ledge = Some((aside.abs(), c));
                    }
                }
                false
            } else if c.other.has(surface::SPECIAL) {
                self.memory.special_height = c.point[2];
                let holds = c.own.has(surface::SPECIAL) && !was_held && {
                    if Wide::from(c.way[2].abs()) <= 0.03 {
                        dot(c.normal, add(sub(c.point, c.center), c.way)) <= 0.0
                    } else {
                        mul(c.normal[0], c.way[0]) + mul(c.way[1], c.normal[1]) + mul(c.normal[2], c.way[2]) < 0.0
                    }
                };
                if holds {
                    self.note(&[c], 0);
                    was_held = true;
                }
                holds && self.me.held_by_special && c.normal[2] <= 0.0
            } else if c.other.has(surface::NOT_NOW) {
                if c.other.has(surface::CLIMB) {
                    self.body.basic.does(does::CLIMB)
                } else if c.other.has(surface::HANG) {
                    self.body.basic.does(does::HANG)
                } else {
                    if c.other.has(OTHER_EFFECT) {
                        self.note(&[c], 0);
                    }
                    false
                }
            } else {
                true
            };
            if stays {
                any = true;
            } else {
                contacts[i].hit = Hit::Dropped;
            }
        }
        if let Some((_, c)) = ledge {
            self.note(&[c], 0);
        }
        (contacts, any)
    }

    /// Whether the body stands so far out on an edge that it slips off. If so, `state` says it, and a complex body knows
    /// the way.
    pub fn find_slipping(&mut self, contacts: &[Contact], floor: Option<usize>) {
        self.body.basic.state &= !state::SLIPPING;
        if let Some(way) = self.slipping_way(contacts, floor) {
            self.body.basic.state |= state::SLIPPING;
            if let Some(complex) = &mut self.body.complex {
                let flat = [way[0], way[1], 0.0];
                complex.slipping_way = if is_small(flat) { [0.0; 3] } else { normalized(flat) };
            }
        }
    }

    fn slipping_way(&self, contacts: &[Contact], floor: Option<usize>) -> Option<Vec3> {
        /// How steep the edge must be: cosine of 10 degrees.
        const STEEP: f32 = 0.9848;
        let basic = &self.body.basic;
        let is_live_floor = |c: &&Contact| !c.is_dropped() && basic.is_floor(c.normal);
        let floor = floor.map_or_else(|| contacts.iter().find(is_live_floor), |i| contacts.get(i))?;
        if !floor.is_edge() || floor.flags & Contact::INNER_EDGE != 0 {
            return None;
        }
        // From the edge to the middle of the shape.
        let way = normalized(sub(add(floor.center, floor.rest), floor.point));
        let mut at_point = 0;
        let mut below: Option<&Contact> = None;
        for c in contacts.iter().filter(|c| !c.is_dropped()) {
            let from = sub(floor.point, c.point);
            if basic.is_floor(c.normal) {
                if !c.is_edge() {
                    return None;
                }
                at_point += u32::from(is_small(from));
            } else if c.hit == Hit::Corner {
                if !is_small(from) {
                    continue;
                }
                let rough = self.body.advanced.is_some_and(|a| a.friction > 0.5);
                let along = mul(floor.normal[1], c.normal[1]) + mul(floor.normal[0], c.normal[0]);
                if rough && along + mul(floor.normal[2], c.normal[2]) > Wide::from(0.707f32) {
                    return None;
                }
                let away = mul(c.normal[1], way[1]) + mul(c.normal[0], way[0]) + mul(c.normal[2], way[2]);
                if below.is_none() && away as f32 > 0.0 {
                    below = Some(c);
                }
            } else if basic.is_wall(c.normal) && c.hit != Hit::Edge {
                let height = |n: Vec3| mul(n[1], from[1]) + mul(n[0], from[0]) + mul(n[2], from[2]);
                if (height(floor.normal) as f32) < 0.0 && height(c.normal) < Wide::from(-SMALL) {
                    return None;
                }
            }
        }
        if at_point >= 2 {
            return None;
        }
        if let Some(below) = below {
            let out = add(floor.normal, below.normal);
            if !is_small(out) && (dot(way, normalized(out)) as f32) < 0.0 {
                return None;
            }
        }
        if way[2] >= STEEP { None } else { Some(way) }
    }

    /// Between a floor and a ceiling of which one can crush the body.
    pub fn find_squeezing(&mut self, contacts: &[Contact]) {
        let basic = &mut self.body.basic;
        basic.state &= !state::SQUEEZED;
        let mut live = contacts.iter().filter(|c| !c.is_dropped());
        let floor = live.clone().find(|c| basic.is_floor(c.normal));
        let ceiling = live.find(|c| basic.is_ceiling(c.normal));
        let (Some(floor), Some(ceiling)) = (floor, ceiling) else { return };
        let crushes = |c: &Contact| {
            c.flags & 2 != 0 && c.node.is_some_and(|n| self.around.actor_flags(n) & custom::SOFT == 0)
        };
        if crushes(floor) || crushes(ceiling) {
            basic.state |= state::SQUEEZED;
        }
    }

    /// Goes on along the edge between two planes with the normals `a` and `b`, as far as the rest of the way allows.
    /// `sharp` slows the body down where it would have to turn around.
    pub fn follow_edge(&mut self, way: Vec3, a: Vec3, b: Vec3, sharp: bool) -> Vec3 {
        const TURNS_BACK: f32 = 0.927_18;
        const SLOWER: f32 = 13.732_491;
        let edge = cross(a, b);
        if is_small(way) || is_small(edge) {
            return [0.0; 3];
        }
        let edge = normalized(edge);
        let along = mul(way[1], edge[1]) + mul(edge[0], way[0]) + mul(way[2], edge[2]);
        let mut length = along;
        if sharp && self.memory.depth == 1 {
            let whole = length_squared(way).sqrt();
            let s = 1.0 / whole;
            let part = |i: usize| Wide::from(b[i]) * (Wide::from(way[i]) * Wide::from(s as f32));
            let against = -((part(1) + s * Wide::from(way[0]) * Wide::from(b[0]) + part(2)) as f32);
            let along = along as f32;
            length = if along == 0.0 { 0.0 } else { whole * Wide::from(along.signum()) };
            if against > TURNS_BACK {
                length *= (1.0 - Wide::from(against)) * Wide::from(SLOWER);
            }
        }
        let [x, y] = [edge[0], edge[1]].map(|e| (length * Wide::from(e)) as f32);
        let z = length * Wide::from(edge[2]);
        // A hundredth off the second plane, so that it is not met again.
        let off = (mul(x, x) + mul(y, y) + z * z).sqrt() * Wide::from(0.01f32);
        let step = add([x, y, z as f32], super::scale_wide(b, off));
        self.body.basic.shift_by(step);
        step
    }
}

/// Adds up the ways out of all obstacles up to number `last`, and of those the body is stuck in. False if they
/// contradict each other.
pub fn way_out(contacts: &[Contact], last: i32) -> (Vec3, bool) {
    let mut out = [0.0f32; 3];
    let (mut has_one, mut agree) = (false, true);
    let special = contacts.iter().find(|c| !c.is_dropped() && c.is_special());
    // Flag 1 is the fixed world, flag 2 other bodies.
    for round in [1, 2] {
        for (i, c) in contacts.iter().enumerate().filter(|(_, c)| c.flags & round != 0) {
            if i as i32 > last && c.time >= 0.0 {
                break;
            }
            if c.is_dropped() || c.is_special() {
                continue;
            }
            if !has_one {
                has_one = true;
                out = c.rest;
                continue;
            }
            let unit = if is_small(out) { out } else { normalized(out) };
            let along = dot(unit, c.rest);
            let more = sub(c.rest, scale(unit, along as f32));
            if along <= 0.0 {
                agree = false;
                if round == 1 {
                    out = add(out, more);
                }
            } else if length_squared(out).sqrt() <= Wide::from(along as f32) {
                out = c.rest;
            } else {
                out = add(out, more);
            }
        }
    }
    if let Some(c) = special {
        let s = 1.0 / length_squared(c.normal).sqrt();
        let [x, y] = [c.normal[0], c.normal[1]].map(|n| Wide::from((Wide::from(n) * s) as f32));
        let unit = [x, y, s * Wide::from(c.normal[2])];
        let [ox, oy, oz] = out.map(Wide::from);
        let along = oy * y + ox * x + oz * unit[2] - Wide::from(0.01f32);
        out = add(sub(out, unit.map(|n| (along * n) as f32)), c.rest);
    }
    (out, agree)
}

impl Body {
    /// Turns the body's back to a wall and keeps the point that touches it in place.
    pub fn face_wall(&mut self, normal: Vec3) {
        const REACH: f32 = 0.9;
        let old_up = scale(self.basic.current.rotation[2], REACH);
        let x = cross(normal, [0.0, 0.0, 1.0]);
        let up = cross(x, normal);
        self.basic.current.rotation = [x, normal, up];
        self.basic.shift_by(sub(old_up, scale(up, REACH)));
        self.rescale();
    }
}

impl Basic {
    /// Steps back to where the step began, and stands still.
    pub(super) fn step_back(&mut self) {
        self.current.position = self.previous.position;
        self.speed = [0.0; 3];
    }
}
