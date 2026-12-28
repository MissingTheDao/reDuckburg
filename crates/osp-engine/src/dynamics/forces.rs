//! Everything that changes a step before the body looks for walls.

use super::{does, negated, scale_wide, state, sub, Advanced, Axes, Basic, Body};
use crate::math::*;
use crate::transform::Transform;

/// The inertia of a material as the share of the speed that stays in a step: 1 keeps it all. `each_step` makes it the
/// same for pictures of another length than the usual 1/60 s.
fn share(inertia: f32, period: f32, each_step: bool) -> Wide {
    const USUAL: f32 = 1.0 / 60.0;
    let share = if inertia >= 1.0 {
        Wide::from(inertia)
    } else if inertia > 0.0 {
        let left = 1.0 - Wide::from(inertia);
        let squared = left * left;
        1.0 - squared * squared
    } else {
        0.0
    };
    if each_step && (period - USUAL).abs() > super::SMALL {
        return power(Wide::from(share as f32), Wide::from(period) * 60.0);
    }
    share
}

/// Cuts a number down to a whole multiple of `grid`. The count has 32 bits and wraps.
fn to_grid(x: f32, grid: f32) -> f32 {
    let count = (Wide::from(x) / Wide::from(grid)) as i64 as i32;
    (Wide::from(count) * Wide::from(grid)) as f32
}

/// The sign of a number, 0 for 0.
fn sign(x: f32) -> f32 {
    if x == 0.0 { 0.0 } else { x.signum() }
}

/// One of the three speeds a script can give: which axes it gives, in whose axes, and how it counts.
struct Given {
    speed: Vec3,
    first_axis: u32,
    in_world: u32,
    on_top: bool,
}

impl Basic {
    fn give(&mut self, given: &Given, seconds: f32, axes: &mut Axes) {
        let own_axes = !self.does(given.in_world);
        let mut way = self.way();
        if own_axes && way != [0.0; 3] {
            way = axes.into(way);
        }
        for i in 0..3 {
            if self.does(given.first_axis << i) {
                let speed = seconds * given.speed[i];
                way[i] = if given.on_top { speed + way[i] } else { speed };
            }
        }
        if own_axes && way != [0.0; 3] {
            way = axes.out_of(way);
        }
        self.set_way(way);
    }

    /// Replaces the speed.
    pub fn give_set_speed(&mut self, seconds: f32, axes: &mut Axes) {
        let given =
            Given { speed: self.set_speed, first_axis: does::SET_X, in_world: does::SET_IN_WORLD, on_top: false };
        self.give(&given, seconds, axes);
    }

    /// Replaces the speed too, despite its name in the scripts; it comes before all other forces.
    pub fn give_add_speed(&mut self, seconds: f32, axes: &mut Axes) {
        let given =
            Given { speed: self.add_speed, first_axis: does::ADD_X, in_world: does::ADD_IN_WORLD, on_top: false };
        self.give(&given, seconds, axes);
    }

    pub fn fall(&mut self, seconds: f32) {
        if self.is(state::FLOATS) {
            return;
        }
        let dt = Wide::from(seconds);
        let speed = -Wide::from(self.gravity) * dt + Wide::from(self.speed[2]);
        self.current.position[2] = (speed * dt + Wide::from(self.previous.position[2])) as f32;
    }

    pub fn give_shift(&mut self) {
        self.shift_by(self.shift);
    }

    pub fn give_rotation(&mut self) {
        self.current.set_rotation(self.rotation);
    }

    /// Goes on with a share of the last speed, `keep` for each axis of `axes`. `carried` was not its own.
    fn slide_on(&mut self, seconds: f32, keep: Vec3, carried: Vec3, axes: &mut Axes) {
        let way = self.way();
        let mut before = scale(self.speed, seconds);
        if !self.is(state::NEW_KIND) {
            before = sub(before, carried);
        }
        let (way, before) = (axes.into(way), axes.into(before));
        let mixed = std::array::from_fn(|i| {
            let way = Wide::from(way[i]);
            ((Wide::from(before[i]) - way) * Wide::from(keep[i]) + way) as f32
        });
        // Below a certain step things stand still; the step is smaller the more pictures a second there are.
        let rate = Wide::from((1.0 / Wide::from(seconds)) as f32);
        let part = Wide::from(0.007_142_857f32);
        let grid =
            (rate - 60.0) * Wide::from(1e-6f32) * part + (200.0 - rate) * Wide::from(1e-4f32) * part;
        let mixed = axes.out_of(mixed).map(|x| to_grid(x, grid as f32));
        self.set_way(mixed);
    }
}

impl Body {
    fn parts(&mut self) -> (&mut Basic, &mut Advanced) {
        (&mut self.basic, self.advanced.as_mut().expect("an advanced body"))
    }

    /// Adds to the speed.
    pub fn give_push(&mut self, seconds: f32, axes: &mut Axes) {
        let (basic, advanced) = self.parts();
        let given =
            Given { speed: advanced.push_speed, first_axis: does::PUSH_X, in_world: does::PUSH_IN_WORLD, on_top: true };
        basic.give(&given, seconds, axes);
    }

    /// Inertia. `period` is the length of a picture.
    pub fn give_inertia(&mut self, seconds: f32, period: f32, axes: &mut Axes) {
        let Some(advanced) = self.advanced else { return };
        let basic = &mut self.basic;
        if basic.does(does::SLIDE_ON) {
            let keep = advanced.inertia.map(|x| share(x, period, true) as f32);
            basic.slide_on(seconds, keep, advanced.carried, axes);
        }
        if basic.does(does::STAND) && basic.is(state::ON_SLIPPERY_GROUND) {
            let ground = Wide::from(share(advanced.friction, period, true) as f32);
            let keep = advanced.slide.map(|x| (share(x, period, false) * ground) as f32);
            basic.slide_on(seconds, keep, advanced.carried, axes);
        }
    }

    fn stream(&mut self, seconds: f32, on_ground: bool) -> Vec3 {
        let advanced = self.parts().1;
        let way = scale_wide(advanced.stream, mul(advanced.stream_factor, seconds));
        if on_ground { scale(way, advanced.friction) } else { way }
    }

    /// The current of water or wind.
    pub fn give_stream(&mut self, seconds: f32, on_ground: bool) {
        let way = self.stream(seconds, on_ground);
        self.basic.shift_by(way);
    }

    /// Notes how much of the step is not the body's own.
    pub fn note_carried(&mut self, seconds: f32) {
        let on_ground = self.parts().1.stream_order != 1.0;
        let way = self.stream(seconds, on_ground);
        let (basic, advanced) = self.parts();
        advanced.carried = add(way, basic.shift);
    }

    pub fn limit_speed(&mut self, seconds: f32, axes: &mut Axes) {
        let (basic, advanced) = self.parts();
        let way = axes.into(basic.way());
        let limited = std::array::from_fn(|i| {
            // The limit for x is compared and used without rounding.
            let most = mul(advanced.max_speed[i], seconds);
            let most = if i == 0 { most } else { Wide::from(most as f32) };
            if most < Wide::from(way[i].abs()) { (Wide::from(sign(way[i])) * most) as f32 } else { way[i] }
        });
        basic.set_way(axes.out_of(limited));
    }

    /// Stops at a barrier that the step crosses. `start` is where the step began.
    pub fn stop_at_barrier(&mut self, start: Vec3) {
        if !self.basic.does(7 * does::BARRIER_X) {
            return;
        }
        let (basic, advanced) = self.parts();
        for i in (0..3).filter(|i| basic.does & does::BARRIER_X << i != 0) {
            let (from, to) = (basic.previous.position[i], basic.current.position[i]);
            let barrier = advanced.barrier[i];
            if from.min(to) <= barrier && barrier < from.max(to) {
                basic.current.position[i] = start[i];
            }
        }
    }

    /// A body that is larger goes faster: applies its scale to the step and to the speeds that were given.
    ///
    /// The original turns the last two speeds back out of the axes only if the first one was given in world axes; the
    /// flags of the other two are ignored there.
    pub fn scale_speeds(&mut self, axes: &mut Axes) {
        let (basic, advanced) = self.parts();
        let way = axes.into(basic.way());
        basic.set_way(axes.out_of(basic.scaled(way)));
        let back = basic.does(does::SET_IN_WORLD);
        let mut scaled = |basic: &Basic, speed: Vec3, in_world: u32| {
            let speed = if basic.does(in_world) { axes.into(speed) } else { speed };
            let speed = basic.scaled(speed);
            if back { axes.out_of(speed) } else { speed }
        };
        basic.set_speed = scaled(basic, basic.set_speed, does::SET_IN_WORLD);
        basic.add_speed = scaled(basic, basic.add_speed, does::ADD_IN_WORLD);
        advanced.push_speed = scaled(basic, advanced.push_speed, does::PUSH_IN_WORLD);
    }

    /// Leans the body into its movement.
    pub fn tilt(&mut self) {
        let complex = self.complex.as_mut().expect("a complex body");
        let basic = &mut self.basic;
        let (side, speed) = (basic.current.rotation[1], basic.speed);
        let turned = {
            let before = basic.previous.rotation[0];
            mul(before[1], side[1]) + mul(side[0], before[0]) + mul(side[2], before[2])
        };
        let last = Wide::from(complex.tilt_angle);
        let inertia = Wide::from(complex.tilt.inertia);
        let lean = length_squared(speed).sqrt() * (turned * Wide::from(complex.tilt.strength)) * Wide::from(0.1f32);
        let angle = lean * (1.0 - inertia) + inertia * last;
        let change = angle - last;
        if change == 0.0 {
            return;
        }
        complex.tilt_angle = angle as f32;
        let arm = scale(basic.current.rotation[2], complex.tilt.origin);
        let place = basic.current.position;
        let mut t = Transform { position: arm, ..basic.current };
        t.rotate_own_and_position([0.0, 1.0, 0.0], change as f32);
        basic.current = Transform { position: add(place, add(t.position, negated(arm))), ..t };
    }

    /// Slides along the ground: takes the part of the step out that goes against it.
    pub fn stay_on_ground(&mut self, seconds: f32) {
        let (basic, advanced) = self.parts();
        let n = advanced.ground;
        if n == [0.0; 3] {
            return;
        }
        let way = basic.way();
        let s = 1.0 / length_squared(n).sqrt();
        let height = mul(n[1], way[1]) + mul(n[0], way[0]) + mul(n[2], way[2]);
        // The original normalizes once, not twice, so this is too short or too long for a normal of another length.
        let [x, y] = [n[0], n[1]].map(|v| (height * Wide::from((Wide::from(v) * s) as f32)) as f32);
        let z = (height * (s * Wide::from(n[2]))) as f32;
        basic.set_way(sub(way, [x, y, z]));
        basic.update_speed(seconds);
    }
}
