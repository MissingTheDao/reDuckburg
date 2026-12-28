//! The movement of a step against the world: bouncing, standing, hanging, climbing, and the cameras' own way.
//!
//! All of them look from a little above the surface the body is on to a little below it. If something is in the way, they
//! follow it and start again with the rest of the way, up to [`DEEPEST`] times.

use super::contact::{drop_finished, surface, Contact};
use super::response::{touched, way_out, Around, Mover, MOST_CONTACTS};
use super::{does, dot, is_small, scale_wide, state, sub, SMALL};
use crate::math::*;
use crate::transform::Transform;
use crate::world::custom;
use std::f64::consts::PI;

const DEEPEST: u32 = 5;
/// The least distance to look for a surface.
const LEAST_REACH: f32 = 0.45;
const UP: Vec3 = [0.0, 0.0, 1.0];

/// The part of `v` along `n`.
fn part_along(v: Vec3, n: Vec3) -> Vec3 {
    scale_wide(n, dot(n, v))
}

fn length(v: Vec3) -> Wide {
    length_squared(v).sqrt()
}

fn first_live(contacts: &[Contact], of: impl Fn(&Contact) -> bool) -> Option<usize> {
    contacts.iter().position(|c| !c.is_dropped() && of(c))
}

impl<A: Around> Mover<'_, A> {
    /// Takes a step with everything that pushes back, in several parts if it is long or if scripts ask for it.
    pub fn collide_in_parts(&mut self, seconds: f32, parts_per_meter: f32, period: f32) {
        self.in_parts(seconds, parts_per_meter, period, Self::collide);
    }

    /// The same on the ground. Every part may start again as often as a whole step.
    pub fn stand_in_parts(&mut self, seconds: f32, parts_per_meter: f32, period: f32) {
        let is_first = std::cell::Cell::new(true);
        self.in_parts(seconds, parts_per_meter, period, |mover, seconds| {
            if !is_first.replace(false) {
                mover.memory.depth = 0;
            }
            mover.stand(seconds);
        });
    }

    fn in_parts(&mut self, seconds: f32, parts_per_meter: f32, period: f32, step: impl Fn(&mut Self, f32)) {
        if self.body.basic.is(state::WHOLE) || parts_per_meter == 0.0 {
            step(self, seconds);
            return;
        }
        let parts = self.parts(seconds, parts_per_meter, period);
        self.body.basic.first_part(parts);
        step(self, seconds);
        for _ in 1..parts {
            self.body.basic.next_part();
            step(self, seconds);
        }
        self.body.basic.whole_from_part(parts);
    }

    /// Into how many parts a step is split.
    pub fn parts(&self, seconds: f32, parts_per_meter: f32, period: f32) -> i32 {
        let way = length(self.body.basic.way());
        if self.me.can_be_squeezed {
            (way * Wide::from(1.111_111_2f32) * Wide::from(parts_per_meter) + 1.0) as i32
        } else if (Wide::from(seconds) / Wide::from(period) + 0.5) as i32 > 4 && way > 0.5 {
            2
        } else {
            1
        }
    }

    /// Where the body looked for contacts the last time.
    fn start(&self) -> Transform {
        let mut start = self.body.basic.previous;
        if let (2.., Some(advanced)) = (self.me.look_every, &self.body.advanced) {
            start.set_position(advanced.looked_at);
        }
        start
    }

    /// Looks for contacts and lets them push the body.
    pub fn collide(&mut self, seconds: f32) {
        let pushes = self.body.basic.is(state::PUSHES);
        let (contacts, any) = self.look(&self.start(), &self.body.basic.current.clone(), pushes);
        if !any {
            self.body.basic.state &= !state::STOPPED;
            return;
        }
        self.find_slipping(&contacts, None);
        self.bounce(contacts, seconds);
    }

    /// Looks where the body is now, without what it touches from the wrong side.
    fn look_inside(&mut self, from: &Transform, to: &Transform) -> Option<Vec<Contact>> {
        let (mut contacts, any) = self.look(from, to, true);
        any.then(|| {
            self.body.basic.drop_behind(&mut contacts);
            drop_finished(&mut contacts);
            contacts
        })
    }

    fn pushes(&self, c: &Contact) -> bool {
        c.flags & 2 != 0 && c.node.is_some_and(|n| self.around.actor_flags(n) & custom::PUSHES != 0)
    }

    /// Slides along the surfaces and jumps back from them, as rough and bouncy as they are.
    fn bounce(&mut self, mut contacts: Vec<Contact>, seconds: f32) {
        self.memory.depth += 1;
        if self.memory.depth == 1 && contacts.iter().any(|c| !c.is_dropped() && self.pushes(c)) {
            if self.be_pushed() {
                self.collide(seconds);
            }
            return;
        }

        let slips = self.body.basic.is(state::SLIPPING);
        let mut floor = None;
        if slips {
            for c in contacts.iter_mut().filter(|c| self.body.basic.is_floor(c.normal)) {
                c.drop_now();
            }
        } else {
            floor = first_live(&contacts, |c| !c.is_special() && self.body.basic.is_floor(c.normal));
            if floor.is_some() && self.body.basic.is(state::SWIM) && self.touched.kinds & touched::SPECIAL == 0 {
                self.stand(seconds);
                self.touched.kinds &= !touched::SPECIAL;
                return;
            }
        }
        let live = || contacts.iter().enumerate().filter(|(_, c)| !c.is_dropped());
        let Some((first_at, &first)) = live().next() else { return };
        // The original takes number 0 for "none yet", so a special contact at the start of the list does not count.
        let special = live().find(|(i, c)| *i > 0 && c.is_special()).map_or(0, |(i, _)| i);
        let only_edges = live().all(|(_, c)| c.is_edge());
        let last = first_at.max(floor.unwrap_or(0)).max(special) as i32;
        self.note(&contacts, last);

        let normal =
            if only_edges && !slips { self.normal_of_edges(&contacts, first, floor) } else { first.normal };
        let basic = &self.body.basic;
        let friction = Wide::from(basic.friction_at(Some(&first)));
        let bounce = basic.bounce_at(Some(&first));
        let is_steep = -basic.floor_normal <= normal[2] && normal[2] <= basic.floor_normal;

        // The way along the surface goes on, the way into it comes back.
        let way = basic.way();
        let way_length = length(way) as f32;
        let back = scale(normal, -(dot(normal, way) as f32));
        let slid = add(way, back);
        let mut speed =
            add(slid.map(|x| (friction * Wide::from(x)) as f32), scale(add(slid, back), bounce));
        // Without a way the original goes on with whatever its memory holds here; only swimming bodies would notice.
        let direction = if is_small(way) { [0.0; 3] } else { scale_wide(way, 1.0 / Wide::from(way_length)) };
        if basic.does(does::KEEP_FALLING) && is_steep && speed[2] != 0.0 {
            let longer = Wide::from(way[2]) / Wide::from(speed[2]);
            if longer > -1.0 {
                speed = keep_falling(speed, longer as f32, way[2], normal);
            }
        }

        let (mut out, _) = way_out(&contacts, last);
        if basic.is(state::PUSHES) {
            out[2] = 0.0;
        }
        let begin = basic.previous.position;
        let swims = basic.is(state::SWIM);
        let hits_edge = swims && first.is_edge() && first.time < 0.0 && dot(normal, direction) < Wide::from(-0.42f32);
        let mut place = if hits_edge { begin } else { add(basic.current.position, out) };
        const UNDER_WATER: f32 = 1.2;
        let at_surface =
            swims && Wide::from(self.memory.special_height) - Wide::from(UNDER_WATER) < Wide::from(place[2]);
        if at_surface {
            place[2] = begin[2];
        }

        // What is left of the step.
        let left = if first.time < 0.0 { 0.0 } else { 1.0 - Wide::from(first.time) };
        let mut rest = scale_wide(speed, left);
        let rest_length = length(rest);
        if Wide::from(first.radius) < rest_length {
            let s = 1.0 / rest_length;
            rest = rest.map(|x| (s * Wide::from(x) * Wide::from(first.radius)) as f32);
        }
        if at_surface {
            let flat = mul(rest[0], rest[0]) + mul(rest[1], rest[1]);
            let whole = Wide::from((mul(rest[2], rest[2]) + flat).sqrt() as f32);
            rest[2] = 0.0;
            if !is_small(rest) {
                let s = 1.0 / flat.sqrt();
                rest = rest.map(|x| (s * Wide::from(x) * whole) as f32);
            }
        }
        let end = add(place, rest);
        let leaves = dot(normal, sub(end, begin)) > Wide::from(SMALL) && normal[2] >= basic.floor_normal && bounce > 0.0;
        let on_other_floor = floor.is_some() && !basic.is_floor(first.normal);
        let basic = &mut self.body.basic;
        basic.current.position = if slips || !leaves && !on_other_floor { end } else { place };
        basic.previous.position = sub(basic.current.position, speed);
        let before = basic.previous.position;
        if let Some(complex) = &mut self.body.complex {
            complex.current_before.set_position(before);
        }
        self.body.basic.update_speed(seconds);
    }

    /// Something that moves stands in the body: out of its way first. False if there is nothing any more.
    fn be_pushed(&mut self) -> bool {
        let start = self.body.basic.previous;
        let Some(contacts) = self.look_inside(&start, &start) else { return false };
        let Some(by) = first_live(&contacts, |c| c.flags & 2 != 0) else { return true };
        let way = self.body.basic.way();
        self.body.basic.current.position = add(start.position, contacts[by].rest);
        let current = self.body.basic.current;
        let inside = self.look_inside(&start, &current);
        let basic = &mut self.body.basic;
        if let Some(contacts) = inside {
            let (out, _) = way_out(&contacts, contacts.len() as i32);
            basic.previous.position = add(basic.current.position, out);
            basic.current.position = add(basic.previous.position, way);
        } else {
            basic.previous.position = sub(basic.current.position, way);
        }
        true
    }

    /// The normal of a corner: the mean of its edges' normals, or on a floor the one that looks most toward the body.
    fn normal_of_edges(&self, contacts: &[Contact], first: Contact, floor: Option<usize>) -> Vec3 {
        let live = || contacts.iter().filter(|c| !c.is_dropped());
        let sum = live().fold([0.0; 3], |sum, c| add(sum, c.normal));
        let mut normal = if sum == [0.0; 3] { first.normal } else { normalized(sum) };
        if self.body.basic.is_floor(normal) && floor.is_none_or(|i| contacts[i].is_edge()) {
            let mut best = -1.0f32;
            for c in live() {
                let toward = add(sub(c.point, c.center), c.way);
                let toward = if is_small(toward) { toward } else { normalized(toward) };
                let facing = dot(c.normal, toward);
                if Wide::from(best) < facing {
                    best = facing as f32;
                    normal = c.normal;
                }
            }
        }
        normal
    }

    /// Puts the body back to where it was.
    fn give_up(&mut self) {
        let basic = &mut self.body.basic;
        basic.current = basic.previous;
        basic.speed = [0.0; 3];
        self.touch_nothing();
    }

    fn touch_nothing(&mut self) {
        if let Some(report) = &mut self.body.report {
            report.kinds = report.kinds_before;
        }
    }

    /// Hangs from a ceiling and moves along it.
    pub fn hang(&mut self, seconds: f32) {
        let mut way = self.body.basic.way();
        self.memory.depth += 1;
        if self.memory.depth > DEEPEST {
            self.body.basic.step_back();
            return;
        }
        let reach = length(way) * Wide::from(self.body.basic.slope);
        let reach = if reach < Wide::from(LEAST_REACH) { LEAST_REACH } else { reach as f32 };
        let last_ceiling = self.body.report.as_ref().expect("a report: scripts hang only bodies that have one").ceiling;
        let (mut normal, mut point) = (last_ceiling.normal, last_ceiling.point);
        let slid = sub(way, part_along(way, normal));
        let lift = scale(normal, reach);
        let begin = self.body.basic.previous.position;
        let middle = add(begin, slid);
        let at = |position| Transform { position, ..self.body.basic.current };
        let (from, to) = (at(add(middle, lift)), at(sub(middle, lift)));
        let (mut contacts, any) = self.look(&from, &to, true);
        let is_new = self.body.basic.is(state::NEW_KIND);
        if !any {
            self.give_up();
            self.body.basic.state |= if is_new { 0 } else { state::STOPPED };
            return;
        }
        self.body.basic.keep_for_hanging(&mut contacts, way);

        // The ceiling: the first one, but the search goes on until there is one that is no edge.
        let mut ceiling: Option<Contact> = None;
        let mut has_surface = false;
        let mut seen = contacts.len();
        for (i, c) in contacts.iter().enumerate() {
            if ceiling.is_some() && has_surface {
                seen = i;
                break;
            }
            if !c.is_dropped() && c.invites(surface::HANG) && self.body.basic.is_ceiling(c.normal) {
                ceiling = ceiling.or(Some(*c));
                has_surface |= !c.is_edge();
            }
        }
        if let Some(c) = &ceiling {
            (normal, point) = (c.normal, c.point);
        }
        let wall = first_live(&contacts, |c| {
            !c.invites(surface::HANG)
                && dot(normal, c.normal) < Wide::from(0.707f32)
                && dot(normal, sub(c.point, point)) > Wide::from(-0.01f32)
        });
        let seen = seen.max(wall.map_or(0, |i| i + 1)) as i32;
        let wall = wall.map(|i| contacts[i]);
        self.note(&contacts, seen - 1);

        if let (Some(c), None, false) = (&ceiling, &wall, has_surface) {
            // The last edge of the ceiling: no further.
            let near = contacts.iter().filter(|o| !o.is_dropped() && is_small(sub(point, o.point))).count();
            if near == 1 && c.flags & Contact::INNER_EDGE == 0 {
                self.body.basic.step_back();
                self.body.basic.state |= if is_new { 0 } else { state::STOPPED };
                self.touch_nothing();
                return;
            }
        }
        let Some(wall) = wall else {
            match ceiling {
                Some(c) => {
                    self.body.basic.current.set_position(add(to.position, c.rest));
                    self.body.basic.update_speed(seconds);
                }
                None => {
                    self.give_up();
                    self.body.basic.state |= if is_new { 0 } else { state::STOPPED };
                }
            }
            return;
        };
        if wall.time >= 0.0 || ceiling.is_some() && self.memory.depth < 3 {
            self.body.basic.current.position = begin;
        } else {
            let (out, _) = way_out(&contacts, seen);
            let place;
            (place, way) = went_to(add(to.position, out), way, begin);
            self.body.basic.current.position = place;
            self.body.basic.previous.position = place;
        }
        let step = self.follow_edge(way, normal, wall.normal, false);
        if is_small(step) {
            self.body.basic.current.position = self.body.basic.previous.position;
        } else {
            self.hang(seconds);
        }
        self.body.basic.update_speed(seconds);
    }

    /// Climbs along a wall, with the body's back to it.
    pub fn climb(&mut self, seconds: f32) {
        let is_new = self.body.basic.is(state::NEW_KIND);
        let last_wall = self.body.advanced.as_ref().expect("an advanced body").wall;
        if is_new && last_wall != [0.0; 3] {
            self.body.face_wall(last_wall);
        }
        let mut way = self.body.basic.way();
        self.memory.depth += 1;
        if self.memory.depth > DEEPEST {
            self.body.basic.step_back();
            return;
        }
        let slid = sub(way, part_along(way, last_wall));
        if self.memory.depth == 1 {
            self.memory.climbing_way = slid;
        }
        let direction = if is_small(slid) { [0.0; 3] } else { normalized(slid) };
        const FIRST_REACH: f32 = 0.75;
        let reach = length(slid) * Wide::from(tan(PI / 3.0) as f32);
        let reach = if is_new { FIRST_REACH } else { reach as f32 };
        let reach = if reach < LEAST_REACH { LEAST_REACH } else { reach };
        let lift = scale(last_wall, reach);
        let begin = self.body.basic.previous.position;
        let middle = add(begin, slid);
        let at = |position| Transform { position, ..self.body.basic.current };
        let (from, to) = (at(add(middle, lift)), at(sub(middle, lift)));
        let (mut contacts, any) = self.look(&from, &to, true);
        if !any {
            self.give_up();
            self.body.basic.state |= state::STOPPED;
            return;
        }
        self.body.basic.keep_for_climbing(&mut contacts, direction);

        let wall = first_live(&contacts, |c| c.invites(surface::CLIMB) && self.body.basic.is_wall(c.normal));
        let wall = wall.map(|i| contacts[i]);
        let floor = first_live(&contacts, |c| self.body.basic.is_floor(c.normal));
        if let Some(i) = floor {
            self.note(&[contacts[i]], 0);
        }
        let mut seen = floor.map_or(contacts.len(), |i| i + 1);
        // What is in the way most, unless there is another wall to climb on.
        let mut obstacle: Option<Contact> = None;
        let mut looked = 0;
        if let Some(wall) = &wall {
            let mut least = 0.0f32;
            looked = contacts.len();
            for (i, c) in contacts.iter().enumerate().filter(|(_, c)| !c.is_dropped()) {
                let beside = dot(wall.normal, c.normal) < Wide::from(0.707f32);
                if !beside || dot(wall.normal, sub(c.point, wall.point)) <= Wide::from(0.1f32) {
                    continue;
                }
                if c.invites(surface::CLIMB) {
                    obstacle = None;
                    looked = i + 1;
                    break;
                }
                let against = dot(c.normal, direction);
                if against < Wide::from(least) {
                    least = against as f32;
                    obstacle = Some(*c);
                }
            }
        }
        let was_on_floor = self.body.report.as_ref().is_none_or(|r| r.kinds_before & touched::FLOOR != 0);
        if !was_on_floor && !is_new && slid[2] < 0.0 {
            // Climbs down onto a floor.
            let lands = |c: &Contact| !c.other.has(surface::NOT_NOW) && self.body.basic.is_floor(c.normal);
            if first_live(&contacts, lands).is_some() {
                self.body.basic.step_back();
                self.body.basic.state |= state::STOPPED;
                self.note(&contacts, looked as i32 - 1);
                return;
            }
        }
        if obstacle.is_some() {
            seen = seen.max(looked);
        }
        let seen = seen as i32;
        self.note(&contacts, seen - 1);

        match (&wall, &obstacle) {
            (None, None) => {
                self.give_up();
                self.body.basic.state |= state::STOPPED;
                return;
            }
            (None, Some(obstacle)) => {
                let (out, _) = way_out(&contacts, seen);
                let place;
                (place, way) = went_to(add(to.position, out), way, begin);
                self.body.basic.current.position = place;
                let back = self.body.basic.current.rotation[1];
                let step = self.follow_edge(way, back, obstacle.normal, true);
                if self.turns_back(step) {
                    self.body.basic.step_back();
                    return;
                }
                if !is_small(step) {
                    self.climb(seconds);
                    self.body.basic.update_speed(seconds);
                    return;
                }
                self.body.basic.current.position = place;
            }
            (Some(wall), None) => {
                self.set_wall(wall.normal);
                let surface = |c: &Contact| !c.is_edge() && self.body.basic.is_wall(c.normal);
                let better = if wall.is_edge() { first_live(&contacts, surface) } else { None };
                let rest = better.map_or(wall.rest, |i| contacts[i].rest);
                self.body.basic.current.set_position(add(to.position, rest));
            }
            (Some(wall), Some(obstacle)) => {
                self.set_wall(wall.normal);
                let mut place = begin;
                if obstacle.time < 0.0 && (self.memory.depth >= 3 || is_new) {
                    let (out, _) = way_out(&contacts, seen - 1);
                    let out = sub(out, scale_wide(wall.normal, dot(wall.normal, out)));
                    (place, way) = went_to(add(to.position, add(out, wall.rest)), way, begin);
                }
                self.body.basic.current.position = place;
                let step = self.follow_edge(way, wall.normal, obstacle.normal, true);
                if !is_small(step) && !self.turns_back(step) {
                    self.climb(seconds);
                    self.body.basic.update_speed(seconds);
                    return;
                }
                self.body.basic.current.position = place;
            }
        }
        if let Some(wall) = wall.filter(|w| !w.is_edge()) {
            if !is_small(sub(wall.normal, self.body.basic.current.rotation[1])) {
                self.body.face_wall(wall.normal);
            }
        }
        self.body.basic.update_speed(seconds);
    }

    fn set_wall(&mut self, normal: Vec3) {
        self.body.advanced.as_mut().expect("an advanced body").wall = normal;
    }

    /// Whether a step goes against the way that the climbing began with.
    fn turns_back(&self, step: Vec3) -> bool {
        (dot(step, self.memory.climbing_way) as f32) < 0.0
    }

    /// Moves where the body started, for good if it starts from where it was a step ago.
    fn set_start(&mut self, start: &mut Transform, position: Vec3) {
        start.position = position;
        if self.me.look_every < 2 {
            self.body.basic.previous.position = position;
        }
    }

    fn step_out_of_walls(&mut self, start: &mut Transform) {
        if let Some(contacts) = self.look_inside(&start.clone(), &start.clone()) {
            let (out, _) = way_out(&contacts, contacts.len() as i32);
            self.set_start(start, add(start.position, out));
        }
    }

    /// Walks on the ground: down slopes, up steps, along walls.
    pub fn stand(&mut self, seconds: f32) {
        let mut start = self.start();
        let mut way = sub(self.body.basic.current.position, start.position);
        let is_new = self.body.basic.is(state::NEW_KIND);
        if is_new && self.memory.depth == 0 {
            self.step_out_of_walls(&mut start);
        }
        self.memory.depth += 1;
        if self.memory.depth > DEEPEST {
            self.body.basic.state |= state::TIRED;
            self.step_out_of_walls(&mut start);
            self.body.basic.current.position = start.position;
            self.body.basic.speed = [0.0; 3];
            return;
        }

        // The ground as it was, or level.
        let last_floor = self.body.report.as_ref().map(|r| r.floor.normal).filter(|n| !is_new && *n != [0.0; 3]);
        let ground = last_floor.unwrap_or(UP);
        let upward = part_along(way, ground);
        let slid = sub(way, upward);
        let distance = length(slid) as f32;
        const FAR: f32 = 0.9;
        if self.memory.depth == 1 {
            self.memory.looks_ahead = distance > FAR || self.body.basic.is(state::TIRED) || is_new;
            self.body.basic.state &= !state::TIRED;
        } else {
            self.memory.looks_ahead |= self.body.basic.is(state::TIRED);
        }
        // On a platform the way counts from where the platform took the body.
        let platform_start = self.body.complex.as_ref().filter(|c| c.platform.is_some()).map(|c| c.current_before.position);
        let on_platform = platform_start.is_some();
        let toward = platform_start.map_or(slid, |from| {
            let way = sub(self.body.basic.current.position, from);
            sub(way, part_along(way, ground))
        });

        const NOTHING: f32 = 1e-10;
        if distance < NOTHING && length(upward) > Wide::from(NOTHING) && !on_platform && !is_new {
            self.collide(seconds);
            let on_floor = self.touched.kinds & touched::FLOOR != 0;
            if on_floor && self.body.basic.friction_at(Some(&self.touched.floor)) == 0.0 {
                self.body.basic.state |= state::FLOATS;
            }
            return;
        }

        let falls = mul(self.body.basic.speed[2], seconds);
        let mut down = -(distance * self.body.basic.slope);
        if down > -LEAST_REACH {
            down = -LEAST_REACH;
        }
        if is_new && falls < Wide::from(down) {
            down = falls as f32;
        }
        let middle = add(start.position, slid);
        let at = |position| Transform { position, ..self.body.basic.current };
        let to = at(add(middle, scale(ground, down)));
        let mut ahead = vec![];
        if self.memory.looks_ahead {
            let straight = Transform { position: middle, ..self.body.basic.previous };
            (ahead, _) = self.look(&start, &straight, true);
            for c in ahead.iter_mut().filter(|c| !self.body.basic.is_wall(c.normal)) {
                c.drop_now();
            }
        }
        let up = distance * self.body.basic.slope;
        let up = if up < LEAST_REACH { LEAST_REACH } else { up };
        let from = Transform { position: add(middle, scale(ground, up)), ..self.body.basic.previous };
        self.memory.room = MOST_CONTACTS - ahead.len();
        let (below, _) = self.look(&from, &to, true);
        self.memory.room = MOST_CONTACTS;
        let ahead_count = ahead.len();
        let mut contacts = ahead;
        contacts.extend(below);
        if contacts.is_empty() {
            self.body.basic.state |= state::TIRED;
            self.leave_ground(&start, &to, middle, upward);
            self.body.basic.update_speed(seconds);
            return;
        }

        let basic = &self.body.basic;
        let (floor, is_first) = basic.choose_floor(&contacts[ahead_count..], slid);
        let is_step = floor.is_some_and(|i| basic.is_step(&contacts[ahead_count..], i, toward));
        if !is_step && self.memory.depth == 1 {
            self.find_slipping(&contacts[ahead_count..], floor);
        }
        let floor_at = floor.map(|i| i + ahead_count);
        let floor = floor_at.map(|i| contacts[i]);
        let basic = &self.body.basic;
        if is_first {
            basic.drop_wall_corners(&mut contacts);
        }
        if let Some(floor) = &floor {
            basic.drop_walls_below(&mut contacts, floor);
        }
        self.body.advanced.as_ref().expect("an advanced body").drop_left(basic, &mut contacts, toward, floor.as_ref());
        if self.me.can_be_squeezed && self.memory.depth == 1 {
            self.find_squeezing(&contacts);
        }
        let basic = &self.body.basic;
        let mut stuck =
            contacts[..ahead_count].iter().any(|c| !c.is_dropped() && c.time < 0.0 && !basic.is_floor(c.normal));

        // The nearest wall, or a ceiling if there is no wall.
        let mut wall: Option<Contact> = None;
        let mut pusher: Option<Contact> = None;
        let mut nearest = 3.402_822e38f32;
        let mut last = 0;
        for i in 0..contacts.len() {
            let c = contacts[i];
            if c.is_dropped() {
                continue;
            }
            if self.body.basic.is_floor(c.normal) {
                last = if floor_at == Some(i) { i } else { last };
                continue;
            }
            if pusher.is_none() && self.pushes(&c) {
                pusher = Some(c);
                if self.body.basic.is_ceiling(c.normal) && self.memory.depth == 1 {
                    contacts[i].drop_now();
                }
            }
            if self.body.basic.is_wall(c.normal) {
                let away = sub(c.point, start.position);
                let distance = mul(away[0], away[0]) + mul(away[1], away[1]);
                if distance < Wide::from(nearest) {
                    nearest = distance as f32;
                    (last, wall) = (i, Some(c));
                }
            } else if wall.is_none() {
                (last, wall) = (i, Some(c));
            }
        }
        self.note(&contacts, last as i32);

        if self.body.basic.is(state::SLIPPING) && self.body.basic.is(state::AT_EDGE) && wall.is_none() {
            self.body.basic.current.position = middle;
            self.body.basic.update_speed(seconds);
            return;
        }
        let ways_out = || {
            let (below, agree) = way_out(&contacts[ahead_count..], (contacts.len() - ahead_count) as i32);
            let (ahead, ahead_agrees) = way_out(&contacts[..ahead_count], ahead_count as i32);
            (join(below, ahead, ahead_count > 0), agree || ahead_count > 0 && ahead_agrees)
        };
        let Some(floor) = floor else {
            self.body.basic.state |= state::TIRED;
            let Some(wall) = wall else {
                self.leave_ground(&start, &to, middle, upward);
                self.body.basic.update_speed(seconds);
                return;
            };
            let place;
            (place, way) = went_to(add(to.position, ways_out().0), way, start.position);
            self.walk_on(place, way, ground, &wall, seconds);
            return;
        };

        let friction = self.body.basic.friction_at(Some(&floor));
        if friction == 0.0 {
            self.body.basic.state |= state::FLOATS;
        }
        let was_on_wall = self.body.report.as_ref().is_none_or(|r| r.kinds_before & touched::WALL != 0);
        let Some(wall) = wall else {
            self.body.basic.current.set_position(add(to.position, floor.rest));
            if self.memory.depth == 1 && !was_on_wall {
                self.body.basic.state |= state::LEFT_GROUND;
            }
            self.body.basic.update_speed(seconds);
            return;
        };
        if pusher.is_some() && self.memory.depth == 1 {
            self.body.basic.state |= state::TIRED;
            self.be_pushed_on_ground(&mut start, floor.normal, way);
            if !is_small(way) {
                self.stand(seconds);
            }
            self.body.basic.update_speed(seconds);
            return;
        }
        if self.body.basic.is(state::LEFT_GROUND) && !was_on_wall {
            stuck = true;
            self.body.basic.state &= !state::LEFT_GROUND;
        }
        self.body.basic.state |= state::TIRED;
        let mut place = start.position;
        let mut agree = true;
        if (is_new || on_platform || stuck) && wall.time < 0.0 && friction == 0.0 {
            let mut out;
            (out, agree) = ways_out();
            if !self.body.basic.is(state::SWIM) && !is_new {
                out = out_beside_floor(out, &floor, &wall);
            }
            (place, way) = went_to(add(to.position, out), way, start.position);
        }
        if agree && !on_platform {
            self.walk_on(place, way, floor.normal, &wall, seconds);
            return;
        }
        // No way out of here: leave it at the smallest evil.
        self.body.basic.current.position = place;
        self.follow_edge(way, floor.normal, wall.normal, false);
        let here = self.body.basic.current;
        if let Some(mut contacts) = self.look_inside(&here, &here) {
            for i in 0..contacts.len() {
                let c = contacts[i];
                if pusher.is_none() && !c.is_dropped() && self.pushes(&c) && self.body.basic.is_ceiling(c.normal) {
                    contacts[i].drop_now();
                }
            }
            let (out, _) = way_out(&contacts, contacts.len() as i32);
            self.body.basic.shift_by(out);
        }
        self.body.basic.update_speed(seconds);
    }

    /// Follows a wall on the ground from `place`, and starts again there.
    fn walk_on(&mut self, place: Vec3, way: Vec3, ground: Vec3, wall: &Contact, seconds: f32) {
        self.body.basic.current.position = place;
        let step = self.follow_edge(way, ground, wall.normal, false);
        if is_small(step) {
            self.body.basic.current.position = place;
        } else {
            self.stand(seconds);
        }
        self.body.basic.update_speed(seconds);
    }

    /// There is no ground any more.
    fn leave_ground(&mut self, start: &Transform, to: &Transform, middle: Vec3, upward: Vec3) {
        let basic = &mut self.body.basic;
        if length(upward) > Wide::from(0.9f32) && upward[2] < 0.0 {
            basic.current = *to;
        }
        if basic.is(state::AT_EDGE) {
            basic.current.position = middle;
        }
        if self.memory.depth > 1 {
            basic.current = *start;
        }
        basic.state &= !state::STOPPED;
    }

    /// Like [`Self::be_pushed`], but the body stays on its ground.
    fn be_pushed_on_ground(&mut self, start: &mut Transform, ground: Vec3, way: Vec3) {
        let Some(contacts) = self.look_inside(&start.clone(), &start.clone()) else { return };
        let Some(by) = first_live(&contacts, |c| c.flags & 2 != 0) else { return };
        let push = contacts[by].rest;
        let push = sub(push, scale_wide(ground, dot(push, ground) - Wide::from(SMALL)));
        self.body.basic.current.position = add(start.position, push);
        let current = self.body.basic.current;
        if let Some(contacts) = self.look_inside(&start.clone(), &current) {
            let (out, _) = way_out(&contacts, contacts.len() as i32);
            self.set_start(start, add(self.body.basic.current.position, out));
            self.body.basic.current.position = add(start.position, way);
        }
    }

    /// A camera glides over surfaces and stands upright on them.
    pub fn glide(&mut self, seconds: f32) {
        const LEAST: f32 = 0.5;
        let basic = &self.body.basic;
        let way = basic.way();
        let reach = tan(PI / 3.0) * length(way);
        let reach = if reach < Wide::from(LEAST) { LEAST } else { reach as f32 };
        let lift = scale(basic.current.rotation[2], reach);
        let at = |position| Transform { position, ..basic.current };
        let (from, to) = (at(add(basic.current.position, lift)), at(sub(basic.current.position, lift)));
        let (contacts, any) = self.look(&from, &to, true);
        if any {
            let (out, _) = way_out(&contacts, contacts.len() as i32);
            self.body.basic.current.position = add(to.position, out);
            let [_, y, z] = self.body.basic.current.rotation;
            let side = cross(y, z);
            let up = contacts[first_live(&contacts, |_| true).expect("a contact")].normal;
            let y = cross(up, side);
            self.body.basic.current.rotation = [cross(y, up), y, up];
            self.body.rescale();
            self.note(&contacts, contacts.len() as i32 - 1);
        }
        self.body.basic.update_speed(seconds);
    }
}

/// The body is at `place` now: gives that and what is left of its way from `start`.
fn went_to(place: Vec3, way: Vec3, start: Vec3) -> (Vec3, Vec3) {
    (place, sub(way, sub(place, start)))
}

/// Makes a speed fall as fast as before, whatever the wall did to it. `longer` is by how much it has to grow.
fn keep_falling(speed: Vec3, longer: f32, falling: f32, normal: Vec3) -> Vec3 {
    if longer <= 1.0 {
        return scale(speed, longer);
    }
    // Only the part up or down the wall changes.
    let level = cross(UP, normal);
    let down = cross(normal, level);
    let part = |axis: Vec3| scale_wide(axis, dot(axis, speed));
    let through = scale(normal, dot(normal, speed) as f32);
    add(add(part(level), scale(down, falling / down[2])), through)
}

/// Joins two ways out: the second one, and what the first one goes further.
fn join(first: Vec3, second: Vec3, has_second: bool) -> Vec3 {
    if !has_second || is_small(first) || is_small(second) {
        return add(first, second);
    }
    let whole = length(second);
    let unit = scale_wide(second, 1.0 / whole);
    let common = dot(first, unit);
    if common < whole { add(sub(first, scale(unit, common as f32)), second) } else { first }
}

/// Keeps a way out on the floor, and away from a wall that leans over.
fn out_beside_floor(out: Vec3, floor: &Contact, wall: &Contact) -> Vec3 {
    let out = add(sub(out, part_along(out, floor.normal)), floor.rest);
    if wall.normal[2] <= 0.5 {
        return out;
    }
    let cosine = dot(floor.normal, wall.normal) as f32;
    let height = dot(floor.normal, sub(wall.point, floor.point));
    let back = (height / tan(acos(Wide::from(cosine)))) as f32;
    let away = sub(wall.normal, scale(floor.normal, cosine));
    if is_small(away) {
        return add(out, scale([0.0; 3], back));
    }
    let s = 1.0 / length(away);
    let rounded = s as f32;
    let step = [
        (Wide::from(back) * (s * Wide::from(away[0]))) as f32,
        back * (rounded * away[1]),
        back * (rounded * away[2]),
    ];
    add(out, step)
}
