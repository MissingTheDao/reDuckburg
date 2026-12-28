//! The player's stick and keys, turned into a way in the world.

use super::mind::Steering;
use super::moves::about;
use super::*;
use crate::math::{acos, apply, cross, mul, normalized, product, scale};

const DEGREES: f32 = 57.295_78;
const UP: Vec3 = [0.0, 0.0, 1.0];

fn is_zero(v: &[f32]) -> bool {
    v.iter().all(|x| *x == 0.0)
}

/// `k` once for every picture of the display in this step, but at most four times.
fn for_pictures(k: Wide, pictures: i32) -> Wide {
    match pictures {
        1 => k,
        2 => k * k,
        3 => k * k * k,
        _ => (k * k) * (k * k),
    }
}

/// The reach of a stick of which nothing is known.
const MIDDLING: i8 = 50;

impl Steering {
    /// The player let go of the stick: it rests where it is now. What it can reach lies around that.
    fn rest_here(&mut self, [x, y]: [i8; 2]) {
        self.rest = [x, y];
        for (rest, [low, high]) in self.rest.into_iter().zip(&mut self.reach) {
            if *high <= rest {
                *high = rest.wrapping_add(1);
            }
            if rest <= *low {
                *low = rest.wrapping_sub(1);
            }
        }
    }

    /// Notes how far the stick goes.
    fn note_reach(&mut self, at: [i16; 2]) {
        for (at, [low, high]) in at.into_iter().zip(&mut self.reach) {
            if i16::from(*high) < at {
                *high = at as i8;
            } else if at < i16::from(*low) {
                *low = at as i8;
            }
        }
    }

    /// Both as numbers that a saved game keeps. A slip of the original: with the first place of rest below 0, the second
    /// becomes one less.
    fn packed(&self) -> [i32; 2] {
        let [x, y] = self.rest.map(i32::from);
        let rest = ((y & 0xffff) * 0x100 + (x & 0xffff)) & 0xffff;
        let reach = self.reach.as_flattened().iter().rev().fold(0i32, |all, x| all.wrapping_mul(0x100).wrapping_add((*x).into()));
        [rest, reach]
    }

    fn unpack(&mut self, rest: i32, reach: i32) {
        let [x, y, ..] = rest.to_le_bytes().map(|b| b as i8);
        let mut reach = reach.to_le_bytes().map(|b| b as i8);
        for (reach, usual) in reach.iter_mut().zip([-MIDDLING, MIDDLING].repeat(2)) {
            if *reach == 0 {
                *reach = usual;
            }
        }
        let [a, b, c, d] = reach;
        self.reach = [[a, b], [c, d]];
        self.rest = [x, y];
        for (rest, [low, high]) in self.rest.iter_mut().zip(self.reach) {
            if *rest <= low {
                *rest = low.wrapping_add(1);
            }
            if high <= *rest {
                *rest = high.wrapping_sub(1);
            }
        }
    }
}

impl Machine<'_> {
    /// By what the player steers, and how the stick is adjusted.
    pub(super) fn about_steering(&mut self, id: u32, at: usize) -> Result<usize> {
        match id {
            347 => {
                let (x, at) = self.which_control(at)?;
                let (y, next) = self.which_control(at)?;
                self.world.minds.steering.axes = [x, y];
                Ok(next)
            }
            350 => {
                let [rest, reach] = self.world.minds.steering.packed();
                let (target, _, at) = self.place_to_assign(at)?;
                self.set(target, Value::Integer(rest))?;
                let (target, _, next) = self.place_to_assign(at)?;
                self.set(target, Value::Integer(reach))?;
                Ok(next)
            }
            351 => {
                let (rest, at) = self.bits_of(at)?;
                let (reach, next) = self.bits_of(at)?;
                self.world.minds.steering.unpack(rest as i32, reach as i32);
                Ok(next)
            }
            436 => {
                let (ahead, at) = self.which_control(at)?;
                let (back, at) = self.which_control(at)?;
                let (left, at) = self.which_control(at)?;
                let (right, at) = self.which_control(at)?;
                let (slow, next) = self.which_control(at)?;
                let steering = &mut self.world.minds.steering;
                (steering.keys, steering.slow) = ([ahead, back, right, left], slow);
                Ok(next)
            }
            437 | 438 => {
                let world = &mut *self.world;
                let value = |c: Option<Id<Control>>| c.map_or(0, |c| truncated(world.controls[c.index()].value));
                let place = world.minds.steering.axes.map(value);
                if id == 437 {
                    world.minds.steering.rest_here(place.map(|x| x as i8));
                } else {
                    world.minds.steering.note_reach(place.map(|x| x as i16));
                }
                Ok(at)
            }
            _ => Err(ScriptError::Unknown(Op::Procedure(id))),
        }
    }

    /// A control itself, not how it is held.
    fn which_control(&mut self, at: usize) -> Result<(Option<Id<Control>>, usize)> {
        match self.eval(at)? {
            (Value::Control(c), next) => Ok((c, next)),
            (other, _) => Err(ScriptError::WrongType(other)),
        }
    }

    /// Works out for all scripts where the player's stick or keys point, seen from the camera `view`, and turns the actor
    /// towards it if the script wants that.
    pub(super) fn steer(&mut self, view: Id<Actor>, at: usize) -> Result<usize> {
        let (rest, at) = self.real(at)?;
        let (least_turn, at) = self.radians(at)?;
        let (turn_speed, at) = self.real(at)?;
        let (keeps, at) = self.real(at)?;
        let (mode, at) = self.integer(at)?;
        let (turns, at) = self.bits_of(at)?;
        let (sector, next) = self.bits_of(at)?;
        // Mode 2 swims, and sectors divide the circle in four: no level asks for them.
        if !matches!(mode, 0 | 1) || sector != 0 {
            return Err(ScriptError::Unknown(Op::Procedure(346)));
        }
        if mode == 0 {
            self.world.minds.stick = Stick::default();
            return Ok(next);
        }
        let clock = &self.world.clock;
        let step = clock.step as i32 as f32;
        let pictures = (Wide::from(step) / (Wide::from(clock.period) * 1000.0) + 0.5) as i32;
        let [x, y] = self.world.read_stick(pictures)?;

        let mut held = [-x as f32, y as f32, 0.0];
        let mut raw = length_squared(held).sqrt() as f32;
        let mut turns = turns;
        if raw <= rest {
            (raw, turns, held) = (0.0, 0, [0.0; 3]);
        }
        let mut strength = raw;
        if keeps > 0.0 {
            let share = for_pictures(keeps.into(), pictures);
            let before = Wide::from(self.world.minds.stick.strength);
            strength = ((before - Wide::from(raw)) * share + Wide::from(raw)) as f32;
            if Wide::from(strength) - Wide::from(raw) > rest.into() {
                (turns, held) = (0, [0.0; 3]);
            }
        }
        let mut stick = Stick { strength, raw_strength: raw, ..Stick::default() };
        if strength >= rest {
            (stick.x, stick.y, stick.way) = (x as i16, y as i16, held);
            self.point_stick(&mut stick, view, y < 0)?;
            if turns != 0 && turn_speed != 0.0 {
                let turn = Wide::from(step) * Wide::from(1e-4f32) * Wide::from(turn_speed) * Wide::from(stick.turn);
                let turn = (turn * Wide::from(strength)) as f32;
                let turn = if stick.turn.abs() < turn.abs() { stick.turn } else { turn };
                if least_turn < turn.abs() && turns == 1 {
                    self.turn_upright(turn)?;
                }
            }
            stick.turn *= DEGREES;
        }
        self.world.minds.stick = stick;
        Ok(next)
    }

    /// Turns the actor itself about the world's upright axis.
    fn turn_upright(&mut self, angle: f32) -> Result<()> {
        let node = self.world.scene_node_of(self.me).ok_or(ScriptError::MissingPart("scene node"))?;
        let place = self.place_of(node)?;
        place.set_rotation(product(&about(2, angle), &place.rotation));
        let place = *place;
        self.world.keep_place(node);
        if self.has_mechanics(self.me) {
            self.body_of(self.me)?.ask_transform(&place);
        }
        Ok(())
    }

    /// Turns the way that is held from the screen into the world, and finds the angle to it in radians. If there is no
    /// direction to go by, the rest stays as it is.
    fn point_stick(&self, stick: &mut Stick, view: Id<Actor>, goes_ahead: bool) -> Result<()> {
        const STEEP: f32 = 0.8;
        let camera = *self.world.transform_of(view)?;
        let camera = self.world.scene_node_of(view).map_or(camera, |node| self.world.as_shown(node, camera, 1.0));
        let me = *self.world.transform_of(self.me)?;
        let mut ahead: Vec3 = std::array::from_fn(|i| camera.position[i] - me.position[i]);
        let is_there = is_zero(&ahead);
        if !is_there {
            ahead = normalized(ahead);
        }
        let [_, y, z] = camera.rotation;
        // From the actor to the camera; the camera's own axis when that is no help.
        let axis = is_there || goes_ahead || ahead[2].abs() > STEEP;
        let mut flat = if axis { y } else { ahead };
        if is_zero(&flat[..2]) {
            flat = z;
            if !axis && is_zero(&flat[..2]) {
                return Ok(());
            }
        }
        let back = normalized([flat[0], flat[1], 0.0]);
        let way = apply(&[cross(back, UP), back, UP], stick.way);
        stick.way = way;
        if is_zero(&way) {
            return Ok(());
        }
        stick.way = normalized(way);
        let front = [-me.rotation[1][0], -me.rotation[1][1], 0.0];
        if is_zero(&front) {
            return Ok(());
        }
        let front = normalized(front);
        let way = stick.way;
        let along = mul(front[0], way[0]) + mul(front[1], way[1]);
        let along = if along > 1.0 { 1.0 } else { (along as f32).max(-1.0) };
        let angle = acos(Wide::from(along)) as f32;
        let is_right = ((mul(front[0], way[1]) - mul(front[1], way[0])) as f32) < 0.0;
        stick.turn = if is_right { -angle } else { angle };
        stick.way = scale(way, stick.strength);
        Ok(())
    }
}

impl World {
    /// Both axes of the stick from -100 to 100, to the right and back. Keys count before the stick.
    fn read_stick(&mut self, pictures: i32) -> Result<[i32; 2]> {
        const FULL: f32 = 100.0;
        const HALF_ROOT: f32 = 0.707_106_77;
        /// What is left of the way to the keys' goal after one picture; more when one goes slowly.
        const KEPT: f32 = 0.6;
        const KEPT_SLOW: f32 = 0.95;
        let Steering { axes, keys, slow, starts_fresh, smoothed: before, rest, .. } = self.minds.steering;
        let is_held = |c: Option<Id<Control>>| c.is_some_and(|c| self.controls[c.index()].held > 0);
        let [ahead, back, right, left] = keys.map(is_held);
        if !(back || ahead || right || left) {
            let value = |c: Option<Id<Control>>| c.map_or(0, |c| truncated(self.controls[c.index()].value));
            let raw = axes.map(value);
            let steering = &mut self.minds.steering;
            steering.smoothed = [0.0; 2];
            let mut held = [0; 2];
            for (axis, held) in held.iter_mut().enumerate() {
                let reach = &mut steering.reach[axis];
                let now = raw[axis] as i16;
                if now > reach[1].into() {
                    reach[1] = now as i8;
                } else if now < reach[0].into() {
                    reach[0] = now as i8;
                }
                let way = raw[axis].wrapping_sub(rest[axis].into());
                let most = i32::from(reach[usize::from(way > 0)]) - i32::from(rest[axis]);
                *held = match way.signum() {
                    0 => 0,
                    sign => way.wrapping_mul(100 * sign).checked_div(most).ok_or(ScriptError::OutOfRange)?,
                };
            }
            return Ok(within_circle(held));
        }
        let axis = |plus: bool, minus: bool| f32::from(i8::from(plus) - i8::from(minus)) * FULL;
        let mut goal = [axis(right, left), axis(back, ahead)];
        let is_slow = is_held(slow);
        if is_slow {
            goal = goal.map(|x| x * 0.5);
        }
        if goal.iter().all(|x| *x != 0.0) {
            goal = goal.map(|x| x * HALF_ROOT);
        }
        let steering = &mut self.minds.steering;
        steering.starts_fresh = false;
        steering.smoothed = if starts_fresh {
            goal
        } else {
            let share = for_pictures(Wide::from(if is_slow { KEPT_SLOW } else { KEPT }), pictures);
            std::array::from_fn(|i| {
                let goal = Wide::from(goal[i]);
                ((Wide::from(before[i]) - goal) * share + goal) as f32
            })
        };
        Ok(steering.smoothed.map(truncated))
    }
}

/// A stick in a square frame reaches further in the corners: beyond 90 all directions count as 100.
fn within_circle(held: [i32; 2]) -> [i32; 2] {
    const NEARLY_ALL: Wide = 8100.0;
    let squared = Wide::from(held[0].wrapping_mul(held[0]).wrapping_add(held[1].wrapping_mul(held[1])));
    if squared <= NEARLY_ALL {
        return held;
    }
    held.map(|x| (Wide::from(x.wrapping_mul(100)) / squared.sqrt()) as i32)
}
