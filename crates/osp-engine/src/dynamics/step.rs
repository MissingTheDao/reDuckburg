//! A body's whole step, and what it means for the scene: platforms take along what stands on them.

use super::contact::Contact;
use super::response::{touched, Around, Me, Mover};
use super::{does, scale_wide, state, sub, Axes, Body, Report, Touch, SMALL};
use crate::math::*;
use crate::scene::{End, SceneNode};
use crate::transform::Transform;
use crate::world::{custom, Actor, Content, World};
use osp_image::Id;

/// The search for contacts between shapes.
pub trait Search {
    /// Everything the shapes of the actor at `node` meet on the way between two places.
    fn contacts(&mut self, world: &World, node: Id<SceneNode>, from: &Transform, to: &Transform, most: usize)
        -> Vec<Contact>;
}

struct InWorld<'a, S> {
    world: &'a mut World,
    search: &'a mut S,
    node: Id<SceneNode>,
}

impl<S: Search> Around for InWorld<'_, S> {
    fn contacts(&mut self, from: &Transform, to: &Transform, most: usize) -> Vec<Contact> {
        self.search.contacts(self.world, self.node, from, to, most)
    }
    fn actor_flags(&self, node: Id<SceneNode>) -> u32 {
        self.world.custom_flags(node)
    }
    fn bumped(&mut self, into: &Contact) {
        self.world.note_bump(self.node, into);
    }
}

/// Whether no number differs. NaN counts as the same as anything.
fn same(a: &[f32], b: &[f32]) -> bool {
    !a.iter().zip(b).any(|(a, b)| a < b || a > b)
}

fn same_place(a: &Transform, b: &Transform) -> bool {
    same(&a.position, &b.position) && same(a.linear.as_flattened(), b.linear.as_flattened())
}

impl From<&Contact> for Touch {
    fn from(c: &Contact) -> Self {
        let Contact { time, normal, point, node, .. } = *c;
        Self { time, normal, point, own: c.own.material, other: c.other.material, node }
    }
}

impl World {
    /// The nearest actor at or above a node.
    pub fn actor_above(&self, mut node: Id<SceneNode>) -> Option<(Id<SceneNode>, Id<Actor>)> {
        loop {
            let n = &self.nodes[node.index()];
            if let Content::Actor(actor) = n.content {
                return Some((node, actor));
            }
            node = n.parent?;
        }
    }

    /// The custom flags of the nearest actor at or above a node.
    fn custom_flags(&self, node: Id<SceneNode>) -> u32 {
        self.actor_above(node).map_or(0, |(node, _)| self.standard(node).custom)
    }

    pub fn body(&self, node: Id<SceneNode>) -> Option<&Body> {
        let Content::Actor(actor) = self.nodes[node.index()].content else { return None };
        self.actors[actor.index()].mechanics.as_ref()?.body.as_deref()
    }

    pub fn body_mut(&mut self, node: Id<SceneNode>) -> Option<&mut Body> {
        let Content::Actor(actor) = self.nodes[node.index()].content else { return None };
        self.actors[actor.index()].mechanics.as_mut()?.body.as_deref_mut()
    }

    fn place(&mut self, node: Id<SceneNode>) -> &mut Transform {
        let id = self.nodes[node.index()].to_world.expect("a transform");
        &mut self.transforms[id.index()]
    }

    /// Tells the body that `node`'s ran into that it did.
    fn note_bump(&mut self, node: Id<SceneNode>, into: &Contact) {
        let Some((other, _)) = into.node.and_then(|n| self.actor_above(n)) else { return };
        let Some(report) = self.body_mut(other).and_then(|b| b.report.as_mut()) else { return };
        report.kinds |= touched::BUMPED;
        report.body = Touch {
            time: 0.0,
            normal: super::negated(into.normal),
            point: into.point,
            own: into.other.material,
            other: into.own.material,
            node: Some(node),
        };
    }

    /// Where a body starts anew: after it was put somewhere.
    pub fn place_body(&mut self, node: Id<SceneNode>, position: Vec3) {
        let mut body = *self.body(node).expect("a body");
        if !body.basic.is(state::NEW) {
            body.basic.current.set_position(position);
            body.basic.previous.set_position(position);
            *self.place(node) = body.basic.current;
            if let Some(complex) = &mut body.complex {
                complex.current_before.set_position(position);
                complex.previous_before.set_position(position);
            }
        } else {
            self.place(node).set_position(position);
        }
        self.keep_place(node);
        body.basic.speed = [0.0; 3];
        body.basic.shift = [0.0; 3];
        if let Some(advanced) = &mut body.advanced {
            advanced.carried = [0.0; 3];
        }
        *self.body_mut(node).expect("a body") = body;
    }

    /// Takes over where the scene has the actor.
    pub fn body_from_scene(&mut self, node: Id<SceneNode>) {
        let place = *self.place(node);
        let Some(body) = self.body_mut(node) else { return };
        body.basic.current = place;
        body.basic.previous = place;
        body.basic.speed = [0.0; 3];
        body.basic.state |= state::MOVED;
        if let Some(complex) = &mut body.complex {
            complex.current_before = place;
            complex.previous_before = place;
        }
    }

    /// Height a body hangs at, in the world. On a platform it is kept relative to it.
    pub fn set_hanging_height(&mut self, node: Id<SceneNode>, height: f32) {
        let platform = self.body(node).and_then(|b| b.complex?.platform);
        let base = platform.map(|p| self.place(p).position[2]);
        let complex = self.body_mut(node).and_then(|b| b.complex.as_mut()).expect("a complex body");
        complex.hanging_height = base.map_or(height, |base| height - base);
    }

    /// Moves a body by one step.
    ///
    /// # Panics
    /// If there is no actor with a body at `node`.
    pub fn step_body(&mut self, node: Id<SceneNode>, seconds: f32, search: &mut impl Search) {
        let mut body = *self.body(node).expect("a body");
        if let Some(report) = &mut body.report {
            // Being bumped since the last step counts as having touched a body.
            report.kinds = if report.kinds & touched::BUMPED != 0 { touched::BODY } else { 0 };
        }
        body.basic.state = body.basic.state & !state::MOVED | state::STEPPED;
        let me = self.me(node, &body);
        if me.always_looks || !body.is_idle() || body.basic.is(state::NEW | state::KEEP_SCALE) {
            self.step_moving_body(node, &mut body, &me, seconds, search);
        }
        *self.body_mut(node).expect("a body") = body;
    }

    fn me(&mut self, node: Id<SceneNode>, body: &Body) -> Me {
        const ALWAYS_LOOKS: u8 = 0x10;
        let platform = body.complex.as_ref().and_then(|c| c.platform);
        let platform_height = platform.map(|p| self.place(p).position[2]);
        let Content::Actor(actor) = self.nodes[node.index()].content else { panic!("no actor at {node:?}") };
        let actor = &self.actors[actor.index()];
        Me {
            place: self.transforms[self.nodes[node.index()].to_world.expect("a transform").index()],
            held_by_special: actor.brain.as_ref().is_some_and(|b| b.held_by_special != 0),
            look_every: actor.zones.as_ref().map_or(1, |z| z.look_every),
            always_looks: actor.zones.as_ref().is_some_and(|z| z.flags & ALWAYS_LOOKS != 0),
            can_be_squeezed: self.standard(node).custom & custom::CAREFUL != 0,
            platform_height,
        }
    }

    fn step_moving_body(
        &mut self,
        node: Id<SceneNode>,
        body: &mut Body,
        me: &Me,
        seconds: f32,
        search: &mut impl Search,
    ) {
        // The original remembers the parent's place from before the step, even if the body changes its platform.
        let parent = self.nodes[node.index()].parent.expect("a parent");
        let parent = self.nodes[parent.index()].to_world.expect("a transform");
        let period = self.clock.period;
        let count = (Wide::from(seconds) / Wide::from(period) + 0.5) as i32;
        let seconds = period * count as f32;
        self.dynamics.touched.kinds = 0;
        self.dynamics.memory.depth = 0;
        self.dynamics.memory.looks_ahead = false;
        if body.basic.is(state::NEW) {
            body.start_at(self.place(node));
        }
        if body.basic.is(state::NEW_KIND) {
            body.untilt();
        }
        let mut axes = Axes::new(body.basic.previous);
        let rotates = body.basic.does(does::ROTATE);
        if rotates {
            axes.own.rotation = body.basic.rotation;
        }
        if let Some(advanced) = body.advanced.as_mut().filter(|a| a.steps_to_look < 1) {
            advanced.steps_to_look = me.look_every as i8;
        }

        if body.basic.is(state::ONLY_COLLIDE) {
            body.basic.shift_by(scale(body.basic.speed, seconds));
            let before = body.basic.previous;
            if body.basic.does(7 * does::SET_X) {
                body.basic.give_set_speed(seconds, &mut axes);
                body.basic.does &= !(7 * does::SET_X);
            }
            if rotates {
                body.basic.give_rotation();
                body.basic.does &= !does::ROTATE;
            }
            if body.basic.does(does::COLLIDE) && body.time_to_look() {
                self.respond(node, body, me, search, |m, parts| m.collide_in_parts(seconds, parts[0], period));
                body.note_look(me);
            }
            body.basic.update_speed(seconds);
            body.straighten_current();
            if !same_place(self.place(node), &body.basic.current) {
                *self.place(node) = body.basic.current;
                self.keep_place(node);
            }
            self.take_children_along(node, parent, body, &before, &mut axes, rotates);
            axes.note_in(&mut body.basic);
            body.end_step();
            body.write_report(&self.dynamics.touched);
            return;
        }

        let before = body.basic.previous;
        let before_that = body.complex.as_ref().map(|c| c.previous_before);
        body.basic.state &= !(state::SLIPPING | state::UNKNOWN_5);
        let is_scaled = body.basic.scale.iter().any(|s| (s - 1.0).abs() >= SMALL);
        if body.basic.does(does::SCALED_SPEED) && is_scaled {
            body.scale_speeds(&mut axes);
        }
        let animation = scale(body.basic.animation_speed, period);
        body.basic.animation_speed = body.basic.current.turn(animation);
        body.basic.shift = scale_wide(body.basic.shift, 1.0 / Wide::from(count));
        let origin = body.basic.to_near_origin();
        for _ in 0..count {
            body.apply_forces(period, &mut axes);
            body.basic.update_speed(period);
            if body.advanced.is_some() {
                body.note_carried(period);
            }
            if let Some(complex) = &mut body.complex {
                complex.previous_before = body.basic.previous;
            }
            body.basic.previous = body.basic.current;
            if body.basic.speed == [0.0; 3] {
                break;
            }
        }
        if let (Some(complex), Some(t)) = (&mut body.complex, before_that) {
            complex.previous_before = t;
        }
        body.basic.previous = before;
        body.basic.shift_by(origin);
        body.basic.follow_speed(seconds);
        if body.basic.does(does::TILT) {
            body.tilt();
        }

        let on_platform = body.complex.as_ref().is_some_and(|c| c.platform.is_some());
        let concerned = body.basic.has_moved() || on_platform || me.always_looks;
        body.basic.state &= !state::FLOATS;
        if body.time_to_look() {
            if concerned {
                self.respond(node, body, me, search, |m, parts| m.respond(seconds, period, parts));
            }
            body.note_look(me);
        } else {
            if body.basic.does(does::STAND) {
                body.stay_on_ground(seconds);
            }
            if let Some(report) = &mut body.report {
                report.kinds = report.kinds_before;
            }
        }
        body.stop_at_barrier(before.position);
        let changed_platform = self.change_platform(node, body);
        body.straighten_current();
        body.report_turn(seconds);
        if !same_place(self.place(node), &body.basic.current) || changed_platform {
            *self.place(node) = body.basic.current;
            self.keep_place(node);
            body.basic.state |= state::MOVED;
        }
        self.take_children_along(node, parent, body, &before, &mut axes, body.basic.does(does::ROTATE));
        axes.note_in(&mut body.basic);
        body.end_step();
        body.finish(&self.dynamics.touched, count as u8);
        self.dynamics.parts_per_meter = [0.0; 2];
    }

    /// Lets `move_it` move the body with the world around it.
    fn respond<S: Search>(
        &mut self,
        node: Id<SceneNode>,
        body: &mut Body,
        me: &Me,
        search: &mut S,
        move_it: impl FnOnce(&mut Mover<InWorld<S>>, [f32; 2]),
    ) {
        let (mut memory, mut touched) = (self.dynamics.memory, self.dynamics.touched);
        let parts = self.dynamics.parts_per_meter;
        let around = &mut InWorld { world: self, search, node };
        move_it(&mut Mover { body, me, around, memory: &mut memory, touched: &mut touched }, parts);
        (self.dynamics.memory, self.dynamics.touched) = (memory, touched);
    }

    /// A platform moved from `before` to where the body is now: so does what stands on it.
    fn take_children_along(
        &mut self,
        node: Id<SceneNode>,
        parent: Id<Transform>,
        body: &Body,
        before: &Transform,
        axes: &mut Axes,
        rotates: bool,
    ) {
        let standard = *self.standard(node);
        let carries = standard.carries == 1;
        if !carries && standard.custom & custom::LEADS_CHILDREN == 0
            || same_place(&body.basic.previous, &body.basic.current)
        {
            return;
        }
        self.update_tree(node, parent);
        if carries {
            let back = if rotates { before.inverse() } else { axes.inverse() };
            self.carry(node, before, &back, &body.basic.current);
        }
    }

    /// Moves the bodies on a platform from its place `before` to the one `now`. `back` is the inverse of `before`.
    fn carry(&mut self, platform: Id<SceneNode>, before: &Transform, back: &Transform, now: &Transform) {
        let mut child = self.nodes[platform.index()].first_child;
        while let Some(id) = child {
            child = self.nodes[id.index()].next;
            let has_kind = self.body(id).and_then(|b| b.basic.kind);
            if has_kind.is_some_and(|k| self.dynamics.kinds[k.index()].class == 1) {
                let mut body = *self.body(id).expect("a body");
                body.be_carried(before, back, now);
                *self.place(id) = body.basic.current;
                *self.body_mut(id).expect("a body") = body;
                self.keep_place(id);
            }
        }
    }

    /// Steps onto what the body stands on if it carries, or off it. Whether anything changed.
    fn change_platform(&mut self, node: Id<SceneNode>, body: &mut Body) -> bool {
        let Some(complex) = &body.complex else { return false };
        if !body.basic.kind.is_some_and(|k| self.dynamics.kinds[k.index()].class == 1) {
            return false;
        }
        if self.dynamics.touched.kinds & touched::BODY != 0 {
            let touch = &self.dynamics.touched.body;
            let holds = if body.basic.does(does::HANG) {
                body.basic.is_ceiling(touch.normal)
            } else if body.basic.does(does::CLIMB) {
                body.basic.is_wall(touch.normal)
            } else {
                body.basic.is_floor(touch.normal)
            };
            if !holds {
                return false;
            }
            let on = touch.node.and_then(|n| self.actor_above(n)).map(|(n, _)| n);
            if let Some(platform) = on.filter(|n| self.standard(*n).carries == 1) {
                if self.standard(node).carries == 1 || complex.platform == Some(platform) {
                    return false;
                }
                if complex.platform.is_some() {
                    self.leave_platform(node, body);
                }
                self.enter_platform(node, body, platform);
                return true;
            }
        }
        if complex.platform.is_none() {
            return false;
        }
        self.leave_platform(node, body);
        true
    }

    /// Unless something holds the body where it is.
    pub fn enter_platform(&mut self, node: Id<SceneNode>, body: &mut Body, platform: Id<SceneNode>) {
        if !body.basic.does(does::HELD) {
            body.complex.as_mut().expect("a complex body").platform = Some(platform);
            self.hang_under(node, platform, End::Last);
        }
    }

    pub fn leave_platform(&mut self, node: Id<SceneNode>, body: &mut Body) {
        if !body.basic.does(does::HELD) {
            body.complex.as_mut().expect("a complex body").platform = None;
            let end = if self.standard(node).carries != 0 { End::First } else { End::Last };
            self.attach(node, self.loose.expect("a root for loose things"), end);
        }
    }

    /// Puts a body onto a platform for good, until [`Self::release_from_platform`].
    pub fn hold_on_platform(&mut self, node: Id<SceneNode>, body: &mut Body, platform: Id<SceneNode>) {
        self.enter_platform(node, body, platform);
        body.basic.does |= does::HELD;
    }

    pub fn release_from_platform(&mut self, node: Id<SceneNode>, body: &mut Body) {
        body.basic.does &= !does::HELD;
        self.leave_platform(node, body);
    }
}

impl<A: Around> Mover<'_, A> {
    /// Moves against the world the way the body's kind does it.
    fn respond(&mut self, seconds: f32, period: f32, parts: [f32; 2]) {
        /// Slower than this it does not climb at all.
        const SLOWEST_CLIMB: f32 = 0.7;
        let basic = &self.body.basic;
        if basic.does(does::HANG) {
            self.hang(seconds);
        } else if basic.does(does::CLIMB) {
            self.climb(seconds);
            let [x, y, z] = self.body.basic.speed;
            let speed = (mul(x, x) + mul(y, y) + mul(z, z)).sqrt();
            if speed.is_nan() || speed < Wide::from(SLOWEST_CLIMB) {
                self.body.basic.step_back();
            }
        } else if basic.does(does::STAND) {
            self.stand_in_parts(seconds, parts[1], period);
        } else if basic.is(state::CAMERA) {
            self.glide(seconds);
        } else if basic.does(does::COLLIDE) {
            self.collide_in_parts(seconds, parts[0], period);
        }
    }
}

impl Body {
    /// The first step: the body is where the scene has it.
    fn start_at(&mut self, place: &Transform) {
        self.basic.current = *place;
        self.basic.previous = *place;
        if let Some(complex) = &mut self.complex {
            complex.previous_before = *place;
            complex.current_before = *place;
        }
        if let Some(advanced) = &mut self.advanced {
            advanced.looked_at = place.position;
        }
        if !self.basic.is(state::KEEP_SCALE) {
            let scale = place.scale_matrix();
            self.basic.scale = std::array::from_fn(|i| scale[i][i]);
        }
        self.basic.speed = [0.0; 3];
        self.basic.state &= !state::NEW;
    }

    /// All forces of one picture's length.
    fn apply_forces(&mut self, period: f32, axes: &mut Axes) {
        let basic = &mut self.basic;
        if basic.does(does::ANIMATION) {
            basic.shift_by(basic.animation_speed);
        }
        if basic.does(7 * does::ADD_X) {
            basic.give_add_speed(period, axes);
        }
        let stream = self.advanced.as_ref().filter(|_| self.basic.does(does::STREAM)).map(|a| a.stream_order);
        if stream == Some(0.0) {
            self.give_stream(period, true);
        }
        self.give_inertia(period, period, axes);
        if self.basic.does(does::FALL) {
            self.basic.fall(period);
        }
        if self.basic.does(7 * does::SET_X) {
            self.basic.give_set_speed(period, axes);
        }
        if self.basic.does(7 * does::PUSH_X) {
            self.give_push(period, axes);
        }
        if self.basic.does(does::ROTATE) {
            self.basic.give_rotation();
        }
        if self.basic.does(does::ROTATE | does::SHIFT) {
            self.basic.give_shift();
        }
        if stream == Some(1.0) {
            self.give_stream(period, false);
        }
        if self.basic.does(does::LIMIT_SPEED) {
            self.limit_speed(period, axes);
        }
    }

    /// Whether this step looks for contacts. Simple bodies always do.
    fn time_to_look(&mut self) -> bool {
        let Some(advanced) = &mut self.advanced else { return true };
        advanced.steps_to_look = advanced.steps_to_look.wrapping_sub(1);
        advanced.steps_to_look == 0
    }

    fn note_look(&mut self, me: &Me) {
        if let Some(advanced) = self.advanced.as_mut().filter(|_| me.look_every > 1) {
            advanced.looked_at = self.basic.current.position;
        }
    }

    fn straighten_current(&mut self) {
        let mut t = self.basic.current;
        self.basic.straighten(&mut t);
        self.basic.current = t;
    }

    /// The platform under the body went from `before`, whose inverse is `back`, to `now`.
    fn be_carried(&mut self, before: &Transform, back: &Transform, now: &Transform) {
        let way = now.then_after(back);
        self.basic.previous = way.then_after(&self.basic.previous);
        self.basic.current = way.then_after(&self.basic.current);
        if self.basic.does(does::LEAN_WITH_CARRIER) || same(before.rotation.as_flattened(), now.rotation.as_flattened()) {
            return;
        }
        let upright = |basic: &super::Basic, mut t: Transform| {
            let y = normalized([t.rotation[1][0], t.rotation[1][1], 0.0]);
            let z = [0.0, 0.0, 1.0];
            t.rotation = [normalized(cross(y, z)), y, z];
            basic.scale_transform(&mut t);
            t
        };
        self.basic.previous = upright(&self.basic, self.basic.previous);
        self.basic.current = upright(&self.basic, self.basic.current);
    }

    /// Tells cameras how fast a complex body went.
    fn report_turn(&mut self, seconds: f32) {
        let (Some(complex), Some(report)) = (&self.complex, &mut self.report) else { return };
        let way = sub(self.basic.current.position, complex.current_before.position);
        report.speed = scale_wide(way, 1.0 / Wide::from(seconds));
        report.turn_angle = 1.0;
        report.turn_axis = complex.current_before.rotation[1];
    }

    fn write_report(&mut self, touched: &super::response::Touched) {
        use touched::*;
        let Some(report) = self.report.as_mut().filter(|_| touched.kinds != 0) else { return };
        report.first = (&touched.first).into();
        let Report { floor, wall, body, special, ceiling, .. } = report;
        for (kind, slot, contact) in [
            (BODY, body, &touched.body),
            (SPECIAL, special, &touched.special),
            (FLOOR, floor, &touched.floor),
            (WALL, wall, &touched.wall),
            (CEILING, ceiling, &touched.ceiling),
        ] {
            if touched.kinds & kind != 0 {
                *slot = contact.into();
                report.kinds |= kind;
            }
        }
    }

    /// What scripts asked for holds for one step.
    fn finish(&mut self, touched: &super::response::Touched, count: u8) {
        if let (Some(_), Some(report)) = (&self.complex, &mut self.report) {
            report.place = self.basic.current.position;
            report.unknown_158 = [0.0; 4];
        }
        self.write_report(touched);
        if let Some(report) = &mut self.report {
            report.kinds_before = report.kinds;
        }
        let basic = &mut self.basic;
        basic.steps = count;
        basic.set_speed = [0.0; 3];
        basic.add_speed = [0.0; 3];
        basic.animation_speed = [0.0; 3];
        basic.shift = [0.0; 3];
        let slippery = touched.kinds & touched::FLOOR != 0 && basic.friction_at(Some(&touched.floor)) != 0.0;
        basic.does &= 0x3fff | (7 * does::BARRIER_X) | does::HELD;
        basic.state &= !(state::KEEP_SCALE | state::NEW_KIND | state::ON_SLIPPERY_GROUND);
        if slippery {
            basic.state |= state::ON_SLIPPERY_GROUND;
        }
        if let Some(advanced) = &mut self.advanced {
            let first = (touched.kinds != 0).then_some(&touched.first);
            advanced.friction = self.basic.friction_at(first);
            advanced.stream = [0.0; 3];
            advanced.push_speed = [0.0; 3];
        }
    }
}
