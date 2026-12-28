//! Angles between directions, the way the original measures them.

use super::{dot, is_small, sub};
use crate::math::*;
use std::f32::consts::{FRAC_PI_2, PI};

/// A turn. Axis and angle are zero if there is nothing to turn.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Turn {
    pub angle: f32,
    pub axis: Vec3,
}

impl Turn {
    /// The turn from one unit vector to another. For opposite ones the axis is of no use.
    pub fn between(a: Vec3, b: Vec3) -> Self {
        const PARALLEL: f32 = 1e-5;
        let axis = cross(a, b);
        if axis.iter().all(|x| x.abs() < PARALLEL) {
            return if sub(a, b).iter().all(|x| x.abs() < PARALLEL) { Self::default() } else { Self { angle: PI, axis } };
        }
        let s = 1.0 / length_squared(axis).sqrt();
        let axis = axis.map(|x| (Wide::from(x) * s) as f32);
        let cosine = mul(a[1], b[1]) + mul(b[0], a[0]) + mul(a[2], b[2]);
        if cosine <= -1.0 {
            return Self { angle: PI, axis };
        }
        if cosine as f32 >= 1.0 {
            return Self::default();
        }
        Self { angle: acos(Wide::from(cosine as f32)) as f32, axis }
    }

    pub fn apply(&self, v: Vec3) -> Vec3 {
        let angle = Wide::from(self.angle);
        let (sin, cos) = (sin(angle), cos(angle) as f32);
        let across = cross(self.axis, v).map(|x| (sin * Wide::from(x)) as f32);
        let along = (mul(v[1], self.axis[1]) + mul(self.axis[0], v[0]) + mul(v[2], self.axis[2])) * (1.0 - Wide::from(cos));
        std::array::from_fn(|i| v[i] * cos + (along * Wide::from(self.axis[i])) as f32 + across[i])
    }
}

/// The angle between two directions of any length; 0 if one of them has none.
pub fn angle_between(a: Vec3, b: Vec3) -> Wide {
    if a == [0.0; 3] || b == [0.0; 3] {
        return 0.0;
    }
    let along = mul(b[1], a[1]) + mul(a[0], b[0]) + mul(b[2], a[2]);
    let cosine = (along / (length_squared(b) * length_squared(a)).sqrt()) as f32;
    acos(Wide::from(cosine.clamp(-1.0, 1.0)))
}

/// Takes the part along the unit vector `n` out of `v`.
pub fn without(v: Vec3, n: Vec3) -> Vec3 {
    shifted(v, n, n, 1.0)
}

/// Moves `v` along `way` into the plane with the normal `n`. If `way` lies in the plane, `v` stays.
pub fn into_plane(v: Vec3, n: Vec3, way: Vec3) -> Vec3 {
    let along = (mul(way[1], n[1]) + mul(n[0], way[0]) + mul(way[2], n[2])) as f32;
    if along == 0.0 { v } else { shifted(v, n, way, along) }
}

fn shifted(v: Vec3, n: Vec3, way: Vec3, along: f32) -> Vec3 {
    let height = (mul(n[1], v[1]) + mul(n[0], v[0]) + mul(n[2], v[2])) as f32;
    let s = -Wide::from(height) / Wide::from(along);
    std::array::from_fn(|i| v[i] + (Wide::from(way[i]) * s) as f32)
}

/// Angle from `a` to `b` seen along `n`, both laid into the plane of `n`. 0 if one of them is parallel to `n`.
pub fn angle_about(a: Vec3, b: Vec3, n: Vec3) -> f32 {
    let (a, b) = (without(a, n), without(b, n));
    if is_small(a) || is_small(b) {
        return 0.0;
    }
    let turn = Turn::between(normalized(a), normalized(b));
    let side = dot(turn.axis, n) as f32;
    if side >= 0.0 { turn.angle } else { -turn.angle }
}

/// How far `v` rises above the plane of `n`. `nothing` is where that begins.
fn height_angle(v: Vec3, n: Vec3, nothing: impl Fn(f32) -> bool) -> f32 {
    if nothing((mul(n[0], v[0]) + mul(n[1], v[1]) + mul(n[2], v[2])) as f32) {
        return 0.0;
    }
    let flat = without(v, n);
    if is_small(flat) {
        return 0.0;
    }
    let v = normalized(v);
    let angle = Turn::between(v, normalized(flat)).angle;
    if Turn::between(v, n).angle > FRAC_PI_2 { -angle } else { angle }
}

/// How much further `b` rises above the plane of `n` than `a`.
pub fn height_angle_between(a: Vec3, b: Vec3, n: Vec3) -> Wide {
    let a = height_angle(a, n, |rise| rise.abs() < super::SMALL);
    Wide::from(height_angle(b, n, |rise| rise == 0.0)) - Wide::from(a)
}

/// Lets `way` change its direction only by the `by`th part of the turn from `before`. The length stays.
pub fn turn_slowly(way: Vec3, before: Vec3, by: f32) -> Vec3 {
    const SHORT: f32 = 0.1;
    if by == 1.0 {
        return way;
    }
    let length = length_squared(way).sqrt() as f32;
    if length <= SHORT {
        return way;
    }
    let length_before = length_squared(before).sqrt() as f32;
    if length_before <= SHORT {
        return way;
    }
    let (way, before) = (scale(way, 1.0 / length), scale(before, 1.0 / length_before));
    let mut turn = Turn::between(before, way);
    turn.angle /= by;
    let way = turn.apply(before);
    let s = 1.0 / length_squared(way).sqrt();
    way.map(|x| (s * Wide::from(x) * Wide::from(length)) as f32)
}

/// Where something gets that is on its way and can only go so fast.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    /// The furthest it gets in this step.
    pub most: f32,
    /// How quickly it may become faster and slower.
    pub speed_up: f32,
    pub slow_down: f32,
    pub no_limit: bool,
    pub no_change: bool,
}

/// `way` is what is left to go and `before` how far it went in the last step. Gives how far it goes now; `None` for a
/// whole step.
impl Limits {
    pub fn way(&self, way: Vec3, before: f32) -> Option<Vec3> {
        let length = length_squared(way).sqrt() as f32;
        if self.no_limit || length <= super::SMALL {
            return None;
        }
        let mut now = length.min(self.most);
        let mut shorter = self.most < length;
        if !self.no_change {
            if self.slow_down != 0.0 && Wide::from(length) < mul(self.slow_down, self.most) {
                let slowed = Wide::from(length) / Wide::from(self.slow_down);
                if Wide::from(super::SMALL) < slowed && slowed < Wide::from(now) {
                    now = slowed as f32;
                    shorter = true;
                }
            }
            if self.speed_up != 0.0 {
                let faster = Wide::from(self.most) / Wide::from(self.speed_up) + Wide::from(before);
                if faster < Wide::from(now) {
                    now = faster as f32;
                    shorter = true;
                }
            }
        }
        shorter.then(|| {
            let share = Wide::from(now) / Wide::from(length);
            way.map(|x| (Wide::from(x) * share) as f32)
        })
    }

    /// The same for an angle.
    pub fn angle(&self, angle: f32, before: f32) -> f32 {
        if self.no_limit || angle < super::SMALL {
            return angle;
        }
        let mut now = angle.min(self.most);
        if !self.no_change {
            if Wide::from(angle) < mul(self.slow_down, self.most) {
                now = now.min(angle / self.slow_down);
            }
            now = now.min((Wide::from(self.most) / Wide::from(self.speed_up) + Wide::from(before)) as f32);
        }
        now
    }
}
