use super::*;
use crate::math::{apply, coarse_sqrt, cross, length_squared, normalized, mul, sin_cos, transposed, Wide};

const RADIANS: f32 = 0.017_453_292;
const DEGREES: f32 = 57.295_78;
/// What scripts use as an endless distance; a little less than the largest number.
const ENDLESS: f32 = 3.402_822e38;
/// What is shorter in every axis has no direction.
const NO_LENGTH: f32 = 1e-9;
/// Channel of the random table that scripts draw from.
const SCRIPT_RANDOM: usize = 0;

impl Machine<'_> {
    pub(super) fn function(&mut self, id: u32, at: usize) -> Step {
        match id {
            // Position of the target; of the actor itself.
            0 | 1 => {
                let actor = if id == 0 { self.take_target() } else { self.me };
                Ok((Value::Vector(self.world.transform_of(actor)?.position), at))
            }
            3 => self.distance_to(at),
            19 => {
                let (n, next) = self.integer(at)?;
                Ok((Value::Integer(n), next))
            }
            20 => {
                let (low, at) = self.integer(at)?;
                let (high, next) = self.integer(at)?;
                Ok((Value::Integer(self.world.random.integer(SCRIPT_RANDOM, low, high)), next))
            }
            21..=30 | 32..=35 => {
                let (x, next) = self.number_function(id, at)?;
                Ok((Value::Real(x), next))
            }
            31 => {
                let (x, next) = self.real(at)?;
                Ok((Value::Real(x.abs()), next))
            }
            36..=41 => self.choose(id, at),
            42 => self.approach(at),
            // Into the target's axes and out of them.
            51..=54 => {
                let target = self.take_target();
                let (v, next) = self.vector(at)?;
                let axes = self.world.transform_of(target)?.rotation;
                let out = matches!(id, 51 | 53);
                Ok((Value::Vector(apply(&if out { axes } else { transposed(&axes) }, v)), next))
            }
            60 => Ok((Value::Time(self.world.clock.now), at)),
            61 => {
                let (since, next) = self.integer(at)?;
                Ok((Value::Time(self.world.clock.now.abs_diff(since as u32)), next))
            }
            63 => Ok((Value::Real(self.world.clock.period), at)),
            146 => {
                let (n, next) = self.integer(at)?;
                Ok((Value::Other { tag: 0x2b, word: 1u32.wrapping_shl(n as u32) }, next))
            }
            150 => {
                let (a, at) = self.vector(at)?;
                let (b, next) = self.vector(at)?;
                let dot = mul(a[1], b[1]) + mul(a[0], b[0]) + mul(a[2], b[2]);
                Ok((Value::Real(dot as f32), next))
            }
            252 => Ok((Value::Integer(0), at)),
            62 => Ok((Value::Real(self.world.clock.step as f32), at)),
            64 => {
                let (control, next) = self.control(at)?;
                Ok((Value::Integer(truncated(control.value)), next))
            }
            151 => {
                let (a, at) = self.vector(at)?;
                let (b, next) = self.vector(at)?;
                Ok((Value::Vector(cross(a, b)), next))
            }
            152 => {
                let (v, next) = self.vector(at)?;
                Ok((Value::Vector(if v.iter().all(|x| x.abs() < NO_LENGTH) { v } else { normalized(v) }), next))
            }
            249 | 250 => self.bits(id, at),
            253 => Ok((Value::Integer(self.world.session.language.into()), at)),
            _ => self.about_places(id, at),
        }
    }

    fn number_function(&mut self, id: u32, at: usize) -> Result<(f32, usize)> {
        let (x, at) = self.real(at)?;
        let wide = Wide::from(x);
        let one = match id {
            21 => x,
            22 => sin_cos(mul(x, RADIANS)).0,
            23 => sin_cos(mul(x, RADIANS)).1,
            24 => x * x,
            25 => coarse_sqrt(x),
            29 => x * RADIANS,
            30 => x * DEGREES,
            33 if x == 0.0 => 0.0,
            33 => x.signum(),
            34 => (wide * wide * wide) as f32,
            _ => {
                let (b, at) = self.real(at)?;
                return match id {
                    26 => Ok((self.world.random.real(SCRIPT_RANDOM, x, b) as f32, at)),
                    27 => Ok((if b <= x { b } else { x }, at)),
                    28 => Ok((if x <= b { b } else { x }, at)),
                    // Kept between two limits; the upper one is not evaluated if the lower one decides.
                    32 if x < b => Ok((b, self.skip_one(at)?)),
                    32 => {
                        let (high, next) = self.real(at)?;
                        Ok((if high < x { high } else { x }, next))
                    }
                    _ => {
                        let (high, next) = self.real(at)?;
                        Ok((wrapped(x, b, high), next))
                    }
                };
            }
        };
        Ok((one, at))
    }

    /// The number at a place of a list. The original does not look whether the list is that long: it takes what lies behind it in
    /// memory. Here that is 0. What matters is that the script goes on, as its authors saw it do: in the level edge somebody asks for
    /// bit 0 of what was reached, because nobody gave him a number, does nothing with the answer, and then ends the level.
    pub(super) fn number_at(&mut self, owner: Id<Actor>, variable: u8, index: u8) -> Result<Value> {
        match self.world.variable(owner, variable)? {
            Variable::Array(items) if usize::from(index) >= items.len() => {
                let is_real = matches!(items.first(), Some(Variable::Real(_)));
                let is_number = items.first().is_none_or(|item| item.value(self.world).is_ok_and(|v| v.as_real().is_ok()));
                if !is_number || self.world.minds.broken.ends_of_lists {
                    return Err(ScriptError::OutOfRange);
                }
                self.world.minds.beyond += 1;
                Ok(if is_real { Value::Real(0.0) } else { Value::Integer(0) })
            }
            list => list.item(index)?.value(self.world),
        }
    }

    /// Bits of a variable, or of an array of them, counted from 1: whether one is set, or how many of a range.
    fn bits(&mut self, id: u32, at: usize) -> Step {
        let (owner, at) = self.owner_of_array(at)?;
        let Op::Variable(i) = self.node(at)?.op else { return Err(ScriptError::Unknown(self.node(at)?.op)) };
        let (first, next) = self.integer(at + 1)?;
        let (last, next) = if id == 249 { (first, next) } else { self.integer(next)? };
        let (first, last) = ((first as u32).wrapping_sub(1), (last as u32).wrapping_sub(1));
        let mut count = 0;
        for word in first >> 5..=last >> 5 {
            let bits = if let Variable::Array(_) = self.world.variable(owner, i)? {
                self.number_at(owner, i, word as u8)?
            } else {
                self.world.variable(owner, i)?.value(self.world)?
            };
            let bits = bits.as_integer()? as u32;
            let low = if word == first >> 5 { first & 31 } else { 0 };
            let high = if word == last >> 5 { last & 31 } else { 31 };
            count += (low..=high).filter(|b| bits >> b & 1 != 0).count();
        }
        Ok((Value::Integer(count as i32), next))
    }

    /// "If a compares to b then c, else d", and with a plain condition.
    fn choose(&mut self, id: u32, at: usize) -> Step {
        let (holds, at) = if id == 41 {
            let (n, next) = self.integer(at)?;
            // The original looks at the lowest byte only: 256 is false.
            (n as u8 != 0, next)
        } else {
            let (a, at) = self.real(at)?;
            let (b, next) = self.real(at)?;
            let holds = match id {
                36 => a < b,
                37 => b < a,
                38 => a == b,
                39 => a <= b,
                _ => b <= a,
            };
            (holds, next)
        };
        if holds {
            let (v, other) = self.real(at)?;
            Ok((Value::Real(v), self.skip_one(other)?))
        } else {
            let (v, next) = self.real(self.skip_one(at)?)?;
            Ok((Value::Real(v), next))
        }
    }

    /// Moves a value towards a goal, keeping the share `keep` of the gap per picture of the original's rate.
    fn approach(&mut self, at: usize) -> Step {
        let (from, at) = self.real(at)?;
        let (keep, at) = self.real(at)?;
        let (goal, next) = self.real(at)?;
        let clock = &self.world.clock;
        let periods = ((clock.step as Wide) / (Wide::from(clock.period) * 1000.0) + 0.5) as i32;
        let k = Wide::from(keep);
        let share = match periods {
            1 => k,
            2 => k * k,
            3 => k * k * k,
            4 => (k * k) * (k * k),
            5 => (k * k) * (k * k) * k,
            _ => (k * k * k) * (k * k * k),
        };
        let goal = Wide::from(goal);
        Ok((Value::Real(((Wide::from(from) - goal) * share + goal) as f32), next))
    }

    /// Distance to an actor; endless to nobody.
    fn distance_to(&mut self, at: usize) -> Step {
        let me = self.take_target();
        let (other, next) = self.actor(at)?;
        let Some(other) = other else { return Ok((Value::Real(ENDLESS), next)) };
        let (a, b) = (self.world.transform_of(other)?.position, self.world.transform_of(me)?.position);
        let squared = length_squared(std::array::from_fn(|i| a[i] - b[i])) as f32;
        Ok((Value::Real(coarse_sqrt(squared)), next))
    }
}

/// Brought between two limits by whole steps of their distance.
fn wrapped(x: f32, low: f32, high: f32) -> f32 {
    let width = Wide::from(high - low);
    let (mut x, low, high) = (Wide::from(x), Wide::from(low), Wide::from(high));
    while high <= x {
        x -= width;
    }
    while x < low {
        x += width;
    }
    x as f32
}
