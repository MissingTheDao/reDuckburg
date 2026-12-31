use super::mind::What;
use super::*;
use crate::math::{mul, scale};

/// Divisors up to this size count as zero.
const TINY: f32 = 1.175_495e-38;

pub(super) const DOT: u32 = 12;
const ITEM: u32 = 26;
const ASSIGN: u32 = 11;
const PLUS_ONE: u32 = 9;
const MINUS_ONE: u32 = 10;

/// What can stand on the left of an assignment.
#[derive(Clone, Copy)]
pub(super) enum Target {
    Variable(Id<Actor>, u8),
    Field(Id<Actor>, u32),
    Item(Id<Actor>, u8, u8),
}

impl Machine<'_> {
    pub(super) fn operator(&mut self, id: u32, at: usize) -> Step {
        match id {
            0..=3 => self.arithmetic(id, at),
            4 => {
                let (v, next) = self.eval(at)?;
                Ok((calculate(1, Value::Integer(0), v)?, next))
            }
            13..=15 => {
                let (v, next) = self.vector(at)?;
                Ok((Value::Real(v[id as usize - 13]), next))
            }
            16..=20 => self.vector_arithmetic(id, at),
            5..=11 | 21..=23 => self.assign(id, at),
            DOT => {
                let (owner, at) = self.owner(at)?;
                match self.node(at)?.op {
                    Op::Variable(i) => Ok((self.world.variable(owner, i)?.value(self.world)?, at + 1)),
                    Op::Field(id) => Ok((self.world.field(owner, id)?, at + 1)),
                    Op::Operator(25) => self.eval(at),
                    op => Err(ScriptError::Unknown(op)),
                }
            }
            // "actor . function" or procedure.
            24 => {
                let (owner, at) = self.owner(at)?;
                self.world.minds.target = self.world.scene_node_of(owner);
                self.eval(at)
            }
            // The second of two actors.
            25 => {
                let (_, at) = self.eval(at)?;
                let (owner, next) = self.owner(at)?;
                Ok((Value::Actor(Some(owner)), next))
            }
            ITEM => {
                let (owner, at) = self.owner_of_array(at)?;
                let Op::Variable(i) = self.node(at)?.op else { return Err(ScriptError::Unknown(self.node(at)?.op)) };
                let (index, next) = self.eval(at + 1)?;
                // Of a real number the original takes the lowest byte as it is.
                let index = if let Value::Real(x) = index { x.to_bits() as u8 } else { index.as_integer()? as u8 };
                Ok((self.number_at(owner, i, index)?, next))
            }
            _ => Err(ScriptError::Unknown(Op::Operator(id))),
        }
    }

    pub(super) fn owner_of_array(&mut self, at: usize) -> Result<(Id<Actor>, usize)> {
        if self.node(at)?.op == Op::Operator(DOT) { self.owner(at + 1) } else { Ok((self.me, at)) }
    }

    /// What stands on the left of an assignment, and the axis if it is one number of a vector.
    pub(super) fn place_to_assign(&mut self, mut at: usize) -> Result<(Target, Option<usize>, usize)> {
        let mut axis = None;
        if let Op::Operator(id @ 13..=15) = self.node(at)?.op {
            axis = Some(id as usize - 13);
            at += 1;
        }
        let mut owner = self.me;
        if self.node(at)?.op == Op::Operator(DOT) {
            (owner, at) = self.owner(at + 1)?;
        }
        let (target, next) = match self.node(at)?.op {
            Op::Variable(i) => (Target::Variable(owner, i), at + 1),
            Op::Field(id) => (Target::Field(owner, id), at + 1),
            Op::Operator(ITEM) => {
                let (owner, at) = self.owner_of_array(at + 1)?;
                let Op::Variable(i) = self.node(at)?.op else { return Err(ScriptError::Unknown(self.node(at)?.op)) };
                let (index, next) = self.integer(at + 1)?;
                (Target::Item(owner, i, index as u8), next)
            }
            op => return Err(ScriptError::Unknown(op)),
        };
        Ok((target, axis, next))
    }

    fn assigned(&self, target: Target) -> Result<Value> {
        match target {
            Target::Variable(owner, i) => self.world.variable(owner, i)?.value(self.world),
            Target::Field(owner, id) => self.world.field(owner, id),
            Target::Item(owner, i, index) => self.world.variable(owner, i)?.item(index)?.value(self.world),
        }
    }

    pub(super) fn set(&mut self, target: Target, value: Value) -> Result<()> {
        let (owner, i) = match target {
            Target::Variable(owner, i) | Target::Item(owner, i, _) => (owner, i),
            // No level writes what the engine knows.
            Target::Field(_, id) => return Err(ScriptError::Unknown(Op::Field(id))),
        };
        let mut variable = self.world.variable(owner, i)?.clone();
        let place = if let Target::Item(.., index) = target { variable.item_mut(index)? } else { &mut variable };
        place.set(value, self.world)?;
        self.world.mind_mut(owner)?.variables[usize::from(i)] = variable;
        Ok(())
    }

    /// =, +=, -=, *=, /=, ++, -- and "set one axis".
    fn assign(&mut self, id: u32, at: usize) -> Step {
        const DONE: Value = Value::Answer(0);
        let (target, axis, at) = self.place_to_assign(at)?;
        if id == ASSIGN && axis.is_none() {
            let (value, next) = self.eval(at)?;
            if let Target::Variable(owner, variable) = target {
                if self.world.play.hero.is_some_and(|hero| self.world.actor_id(hero) == owner) {
                    self.note(What::Sets { variable, to: value.as_integer().unwrap_or_default() });
                }
            }
            self.set(target, value)?;
            return Ok((DONE, next));
        }
        let old = self.assigned(target)?;
        let (by, next) = match (id, axis) {
            (PLUS_ONE | MINUS_ONE, None) => (Value::Integer(1), at),
            (PLUS_ONE | MINUS_ONE, _) => (Value::Real(1.0), at),
            _ => self.eval(at)?,
        };
        let new = match (old, axis) {
            (Value::Vector(old), axis) => Value::Vector(changed(id, old, axis, by)?),
            (_, Some(_)) => return Err(ScriptError::WrongType(old)),
            _ => {
                let by = if let Value::Vector(_) = by { Value::Real(0.0) } else { by };
                match id {
                    5 | PLUS_ONE => calculate(0, old, by)?,
                    6 | MINUS_ONE => calculate(1, old, by)?,
                    7 | 8 => calculate(id - 5, old, by)?,
                    _ => Value::Integer(0),
                }
            }
        };
        self.set(target, new)?;
        Ok((DONE, next))
    }

    fn arithmetic(&mut self, id: u32, at: usize) -> Step {
        let (a, at) = self.eval(at)?;
        // Zero times or divided by anything: the other side is not evaluated and has no effect.
        if id >= 2 && a.as_real()? == 0.0 {
            return Ok((a, self.skip_one(at)?));
        }
        let (b, next) = self.eval(at)?;
        Ok((calculate(id, a, b)?, next))
    }

    fn vector_arithmetic(&mut self, id: u32, at: usize) -> Step {
        let (a, at) = self.vector(at)?;
        let (result, next) = match id {
            16 | 17 => {
                let (b, next) = self.vector(at)?;
                (std::array::from_fn(|i| if id == 16 { a[i] + b[i] } else { a[i] - b[i] }), next)
            }
            18 => {
                let (s, next) = self.real(at)?;
                (scale(a, s), next)
            }
            19 => {
                let (s, next) = self.real(at)?;
                let wide = 1.0 / Wide::from(s);
                let divided = a.map(|x| (Wide::from(x) * wide) as f32);
                (if s.abs() > TINY { divided } else { [0.0; 3] }, next)
            }
            _ => (a.map(|x| -x), at),
        };
        Ok((Value::Vector(result), next))
    }
}

/// 0 to 3: plus, minus, times, divided by. Whole numbers wrap; dividing by zero gives zero.
fn calculate(id: u32, a: Value, b: Value) -> Result<Value> {
    if matches!(a, Value::Real(_)) || matches!(b, Value::Real(_)) {
        let (a, b) = (a.as_real()?, b.as_real()?);
        return Ok(match id {
            0 => Value::Real(a + b),
            1 => Value::Real(a - b),
            2 => Value::Real(mul(a, b) as f32),
            _ if b.abs() > TINY => Value::Real(a / b),
            _ => Value::Integer(0),
        });
    }
    let (a, b) = (a.as_integer()?, b.as_integer()?);
    Ok(Value::Integer(match id {
        0 => a.wrapping_add(b),
        1 => a.wrapping_sub(b),
        2 => a.wrapping_mul(b),
        _ => a.checked_div(b).unwrap_or(0),
    }))
}

/// A vector after an assignment that changes it, or only one axis of it.
fn changed(id: u32, old: Vec3, axis: Option<usize>, by: Value) -> Result<Vec3> {
    let mut new = old;
    if let Some(i) = axis {
        let by = by.as_real()?;
        new[i] = match id {
            ASSIGN => by,
            5 | PLUS_ONE => old[i] + by,
            6 | MINUS_ONE => old[i] - by,
            7 => (Wide::from(by) * Wide::from(old[i])) as f32,
            8 => old[i] / by,
            _ => return Err(ScriptError::Unknown(Op::Operator(id))),
        };
        return Ok(new);
    }
    match (id, by) {
        (5 | 6, Value::Vector(by)) => Ok(std::array::from_fn(|i| if id == 5 { old[i] + by[i] } else { old[i] - by[i] })),
        // Only a vector can be added; anything else counts as nothing.
        (5 | 6, _) => Ok(old),
        // The original does not multiply two vectors.
        (7, Value::Vector(_)) => Ok([0.0; 3]),
        (7, by) => Ok(scale(old, by.as_real()?)),
        (8, by) => {
            let share = 1.0 / Wide::from(by.as_real()?);
            Ok(old.map(|x| (Wide::from(x) * share) as f32))
        }
        (21..=23, by) => {
            new[id as usize - 21] = by.as_real()?;
            Ok(new)
        }
        _ => Err(ScriptError::Unknown(Op::Operator(id))),
    }
}
