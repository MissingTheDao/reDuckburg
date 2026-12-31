use super::mind::{Deed, What};
use super::*;
use crate::dynamics::response::touched;
use crate::math::{length_squared, mul};

const NEARLY_NOTHING: f32 = 1e-5;

impl Machine<'_> {
    /// Scripts ask for the key only when everything else is as they want it, how near Donald is above all. His own ask for it all the time.
    fn note_offer(&mut self, at: usize) {
        let Ok(Node { op: Op::Literal(Value::Control(Some(control))), .. }) = self.node(at) else { return };
        if !self.is_hero() && self.world.bindings.is_for_hitting(control) && !self.world.minds.offers.contains(&self.me) {
            self.world.minds.offers.push(self.me);
        }
    }

    fn is_hero(&self) -> bool {
        self.world.play.hero.is_some_and(|hero| self.world.actor_id(hero) == self.me)
    }

    pub(super) fn note(&mut self, what: What) {
        if !self.is_hero() {
            self.world.minds.deeds.push(Deed { by: self.me, what });
        }
    }

    /// The number of a variable of the player's figure, if one is asked for here.
    fn of_hero(&self, at: usize) -> Option<u8> {
        let ops = self.nodes().get(at..at + 3)?;
        match [ops[0].op, ops[1].op, ops[2].op] {
            [Op::Operator(operators::DOT), Op::Keyword(run::keyword::HERO), Op::Variable(i)] => Some(i),
            _ => None,
        }
    }

    pub(super) fn condition(&mut self, id: u32, at: usize) -> Result<(bool, usize)> {
        match id {
            0 | 1 => {
                let found = self.found.len();
                let (first, at) = self.eval(at)?;
                // The second side is evaluated only if it decides.
                let (holds, next) = if first.is_true() != (id == 0) {
                    (first.is_true(), self.skip_rest(at)?)
                } else {
                    let (second, next) = self.eval(at)?;
                    (second.is_true(), next)
                };
                if !holds {
                    self.found.truncate(found);
                }
                Ok((holds, next))
            }
            2 => {
                let found = self.found.len();
                let (v, next) = self.eval(at)?;
                self.found.truncate(found);
                if let Some(variable) = self.of_hero(at).filter(|_| !v.is_true()) {
                    self.found.push((variable, 0));
                }
                Ok((!v.is_true(), next))
            }
            // Meant as "one or the other, not both", but the original compares the first with itself: never true.
            3 => {
                let (_, at) = self.eval(at)?;
                let (_, next) = self.eval(at)?;
                Ok((false, next))
            }
            4..=9 => {
                let variable = self.of_hero(at);
                let (a, at) = self.eval(at)?;
                let (b, next) = self.eval(at)?;
                let holds = compare(id, a, b)?;
                if let (4, true, Some(variable), Value::Integer(is)) = (id, holds, variable, b) {
                    self.found.push((variable, is));
                }
                Ok((holds, next))
            }
            44..=47 => {
                if id == 45 {
                    self.note_offer(at);
                }
                let (Control { held, .. }, next) = self.control(at)?;
                let holds = match id {
                    44 => held > 0,
                    45 => held == 1,
                    46 => held < 0,
                    _ => held == -1,
                };
                Ok((holds, next))
            }
            // What the body touched in the last step.
            27..=32 => {
                let target = self.take_target();
                let kinds = self.report(target).map(|r| r.kinds);
                let holds = kinds.is_some_and(|k| match id {
                    27 => k & touched::FLOOR != 0,
                    28 => k & touched::WALL != 0,
                    29 => k == 0,
                    30 => k & touched::CEILING != 0,
                    31 => k & touched::BODY != 0,
                    _ => k & touched::SPECIAL != 0,
                });
                Ok((holds, at))
            }
            65 => {
                let (a, at) = self.bits_of(at)?;
                let (b, next) = self.bits_of(at)?;
                Ok(((a & b) as u16 != 0, next))
            }
            68 | 69 => {
                let (owner, at) = self.owner(at)?;
                let (behaviour, next) = self.behaviour(at)?;
                let part = if id == 68 { Script::Intelligence } else { Script::Reflexes };
                let runner = self.world.mind(owner)?.part(part);
                Ok((runner.is_some_and(|r| Some(r.behaviour) == behaviour), next))
            }
            70 => {
                let (state, next) = self.state(at)?;
                Ok((self.figure_of(self.me)?.wanted == state, next))
            }
            74 => {
                let (owner, at) = self.owner(at)?;
                let (point, next) = self.point(at)?;
                let Some(point) = point else { return Ok((false, next)) };
                let radius = self.world.points[point.index()].radius;
                let (there, here) = (self.world.position_of(point), self.world.transform_of(owner)?.position);
                let gap = std::array::from_fn(|i| there[i] - here[i]);
                Ok(((length_squared(gap) - mul(radius, radius)) as f32 <= 0.0, next))
            }
            75 => {
                let target = self.take_target();
                let (n, next) = self.integer(at)?;
                let standard = self.world.actors[target.index()].standard.as_ref();
                let custom = standard.ok_or(ScriptError::MissingPart("standard"))?.custom;
                Ok((1u32.wrapping_shl(n.wrapping_sub(1) as u32) & custom != 0, next))
            }
            77 | 106 => {
                let target = self.take_target();
                let figure = self.figure_of(target)?;
                Ok((if id == 77 { figure.is_over && figure.state == figure.next } else { figure.at_end }, at))
            }
            78 => {
                let target = self.take_target();
                let (sorts, next) = self.bits_of(at)?;
                let state = self.figure_of(target)?.state;
                Ok((state.is_some_and(|s| u32::from(self.world.figures.state(s).sorts) & sorts != 0), next))
            }
            103 => {
                let (v, next) = self.vector(at)?;
                // What is no number counts as nothing too.
                Ok((v.iter().all(|x| x.abs() < NEARLY_NOTHING || x.is_nan()), next))
            }
            48 => {
                let (since, at) = self.integer(at)?;
                let (span, next) = self.integer(at)?;
                Ok((self.world.clock.now.abs_diff(since as u32) >= span as u32, next))
            }
            // A character that exists and is not switched off.
            49 => {
                let (actor, next) = self.actor(at)?;
                let standard = actor.and_then(|a| self.world.actors[a.index()].standard.as_ref());
                Ok((standard.is_some_and(|s| s.flags & 1 == 0), next))
            }
            50..=52 => {
                let (v, next) = self.eval(at)?;
                Ok((v.is_true(), next))
            }
            53 => {
                let (v, next) = self.integer(at)?;
                Ok((v != -1, next))
            }
            127 => Ok((true, at)),
            _ => self.question(id, at),
        }
    }
}

/// 4 to 9: equal, not equal, less, greater, not greater, not less.
fn compare(id: u32, a: Value, b: Value) -> Result<bool> {
    fn decide<T: PartialOrd>(id: u32, a: T, b: T) -> bool {
        match id {
            4 => a == b,
            5 => a != b,
            6 => a < b,
            7 => a > b,
            8 => a <= b,
            _ => a >= b,
        }
    }
    match (a, b) {
        // Vectors have no order: every such question is answered with no.
        (Value::Vector(a), Value::Vector(b)) => Ok(id <= 5 && decide(id, a, b)),
        (Value::Other { tag: s, word: a }, Value::Other { tag: t, word: b }) if s == t => {
            Ok(decide(id, a as i32, b as i32))
        }
        (Value::Integer(a), Value::Integer(b)) | (Value::TextNumber(a), Value::TextNumber(b)) => Ok(decide(id, a, b)),
        (Value::Time(a), Value::Time(b)) => Ok(decide(id, a as i32, b as i32)),
        // Things have no order that a script could mean, but may be the same one, or none.
        (a, b) if id <= 5 && a.is_thing() && (std::mem::discriminant(&a) == std::mem::discriminant(&b)) => {
            Ok((a == b) == (id == 4))
        }
        (thing, Value::Integer(0)) | (Value::Integer(0), thing) if id <= 5 && thing.is_thing() => {
            Ok(thing.is_true() == (id == 5))
        }
        // Two sorts of numbers meet as real ones.
        _ => Ok(decide(id, a.as_real()?, b.as_real()?)),
    }
}
