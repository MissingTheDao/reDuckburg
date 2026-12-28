//! Functions that compute with directions and angles.

use super::*;
use crate::math::{acos, apply, coarse_inverse_sqrt, cos, cross, from_quaternion, mul, sin};

const RADIANS: f32 = 0.017_453_292;
const DEGREES: f32 = 57.295_78;
/// What is shorter in every axis has no direction.
const NO_LENGTH: f32 = 1e-5;

impl Machine<'_> {
    pub(super) fn about_directions(&mut self, id: u32, at: usize) -> Step {
        match id {
            // The part of a vector that goes along another.
            181 => {
                let (v, at) = self.vector(at)?;
                let (along, next) = self.vector(at)?;
                if along == [0.0; 3] {
                    return Ok((Value::Vector(v), next));
                }
                let share = 1.0 / length_squared(along).sqrt();
                let [x, y] = [0, 1].map(|i| (Wide::from(along[i]) * share) as f32).map(Wide::from);
                let axis = [x, y, Wide::from(along[2]) * share];
                let length: Wide = (0..3).map(|i| Wide::from(v[i]) * axis[i]).sum();
                Ok((Value::Vector(axis.map(|a| (length * a) as f32)), next))
            }
            185 => {
                let (v, next) = self.vector(at)?;
                Ok((Value::Real(length_squared(v).sqrt() as f32), next))
            }
            // Turned by some degrees about an axis of length 1.
            186 => {
                let (v, at) = self.vector(at)?;
                let (angle, at) = self.real(at)?;
                if angle == 0.0 {
                    return Ok((Value::Vector(v), self.skip_one(at)?));
                }
                let (axis, next) = self.vector(at)?;
                let half = mul(angle, RADIANS) * -0.5;
                let sine = sin(half);
                let turn = from_quaternion(axis.map(|a| (sine * Wide::from(a)) as f32), cos(half) as f32);
                Ok((Value::Vector(apply(&turn, v)), next))
            }
            187 => self.angle_between(at),
            239 => self.speed_to_jump(at),
            _ => self.about_surroundings(id, at),
        }
    }

    /// The speed for a jump from one place to another that rises some height above the higher of the two. Nothing if the
    /// target's body does not fall.
    fn speed_to_jump(&mut self, at: usize) -> Step {
        const NO_SPEED: Value = Value::Vector([0.0; 3]);
        let target = self.take_target();
        let (from, at) = self.vector(at)?;
        let (to, at) = self.vector(at)?;
        let (height, next) = self.real(at)?;
        if height < 0.0 {
            return Ok((NO_SPEED, next));
        }
        let top = height + to[2];
        let top = if top < from[2] { height + from[2] } else { top };
        let body = self.world.actors[target.index()].mechanics.as_ref().and_then(|m| m.body.as_ref());
        let gravity = body.map_or(0.0, |b| b.basic.gravity);
        if gravity == 0.0 {
            return Ok((NO_SPEED, next));
        }
        let rise = Wide::from(top) - Wide::from(from[2]);
        let up = ((rise + rise) * Wide::from(gravity)).sqrt() as f32;
        let half = mul(gravity, -0.5) as f32;
        let under_root = mul(up, up) - (Wide::from(from[2]) - Wide::from(to[2])) * Wide::from(half) * 4.0;
        if under_root < 0.0 {
            return Ok((NO_SPEED, next));
        }
        let half = Wide::from(half);
        let time = (-Wide::from(up) - under_root.sqrt()) / (half + half);
        let [x, y] = [0, 1].map(|i| ((Wide::from(to[i]) - Wide::from(from[i])) / time) as f32);
        Ok((Value::Vector([x, y, up]), next))
    }

    /// The angle from one direction to another in degrees, with the sign it has seen along z, x or y.
    fn angle_between(&mut self, at: usize) -> Step {
        let (from, at) = self.vector(at)?;
        let (to, at) = self.vector(at)?;
        let direction = |v: Vec3| {
            let has_length = v.iter().any(|x| x.abs() >= NO_LENGTH);
            has_length.then(|| {
                let share = coarse_inverse_sqrt(length_squared(v) as f32);
                v.map(|x| share * x)
            })
        };
        let (Some(from), Some(to)) = (direction(from), direction(to)) else {
            return Ok((Value::Real(0.0), self.skip_one(at)?));
        };
        let (axis, next) = self.bits_of(at)?;
        let dot = (mul(from[0], to[0]) + mul(from[1], to[1]) + mul(from[2], to[2])) as f32;
        // What is no number counts as the opposite direction.
        let dot = if dot.is_nan() { -1.0 } else { dot.clamp(-1.0, 1.0) };
        let angle = acos(Wide::from(dot));
        let [x, y, z] = cross(from, to);
        let seen = match axis as u8 {
            0 => z,
            1 => x,
            2 => y,
            // Then it is not rounded in between either.
            _ => return Ok((Value::Real((angle * Wide::from(DEGREES)) as f32), next)),
        };
        // What is no number has a sign too, the negative one.
        let angle = if seen < 0.0 || seen.is_nan() { -(angle as f32) } else { angle as f32 };
        Ok((Value::Real(mul(angle, DEGREES) as f32), next))
    }
}
