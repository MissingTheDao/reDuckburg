use super::*;
use crate::ai::mind::{Hold, Loop};
use crate::collide::Part;
use crate::figure::SoundRequest;
use crate::sound::{Kind, Source};
use crate::world::{Content, Standard};
use crate::zones;
use std::sync::Arc;

const REPEAT: u32 = 76;
const END_REPEAT: u32 = 77;

impl Machine<'_> {
    /// Does what a procedure says. Gives the place of the next node.
    pub(super) fn procedure(&mut self, id: u32, at: usize) -> Result<usize> {
        match id {
            67 => self.change_behaviour(Script::Intelligence, at),
            68 => self.change_behaviour(Script::Reflexes, at),
            // The same for the actor itself: one part, the other, both.
            69 | 70 => {
                let (to, next) = self.behaviour(at)?;
                self.give(self.me, if id == 69 { Script::Intelligence } else { Script::Reflexes }, to)?;
                Ok(next)
            }
            71 => {
                let (intelligence, at) = self.behaviour(at)?;
                let (reflexes, next) = self.behaviour(at)?;
                for (part, to) in [(Script::Intelligence, intelligence), (Script::Reflexes, reflexes)] {
                    if self.give_unnoticed(self.me, part, to)? {
                        self.script_ends();
                    }
                }
                Ok(next)
            }
            72 | 73 | 75 => self.change_state(id, at),
            // Parts of the figure hidden and shown; -1 for all.
            102 | 103 => {
                let node = self.target_node()?;
                let (limb, next) = self.bits_of(at)?;
                let limb = Some(limb as u16).filter(|l| *l != u16::MAX);
                self.world.set_limb_shown(node, limb, id == 102);
                Ok(next)
            }
            // Custom flags: one by its number from 1 on, or several at once.
            174 | 175 => {
                let target = self.take_target();
                let old = self.standard(target)?.custom;
                let (which, at) = self.bits_of(at)?;
                let (value, next) = self.bits_of(at)?;
                let (which, value) = if id == 174 {
                    (1u32.wrapping_shl(which.wrapping_sub(1)), if value == 0 { 0 } else { u32::MAX })
                } else {
                    (which, value)
                };
                self.standard(target)?.custom = which & value | !which & old;
                Ok(next)
            }
            // One flag of the scene node.
            312 => {
                let node = self.target_node()?;
                let (n, at) = self.integer(at)?;
                let (value, next) = self.bits_of(at)?;
                let bit = 1u32.wrapping_shl(n as u32);
                let flags = &mut self.world.nodes[node.index()].flags;
                *flags = if value == 0 { *flags & !bit } else { *flags | bit };
                Ok(next)
            }
            341 => {
                let target = self.take_target();
                let (steps, next) = self.integer(at)?;
                self.figure_mut(target)?.set_script_every(steps as u8);
                Ok(next)
            }
            // How much of its speed the body keeps, along each axis. Only a thing that is thrown in the fight in the city uses it.
            270 => {
                let target = self.take_target();
                let (x, at) = self.real(at)?;
                let (y, at) = self.real(at)?;
                let (z, next) = self.real(at)?;
                if self.has_mechanics(target) {
                    // The original does not ask for this part, and would write over what lies behind the body.
                    let advanced = self.body_of(target)?.advanced.as_mut();
                    advanced.ok_or(ScriptError::MissingPart("advanced body"))?.inertia = [x, y, z];
                }
                Ok(next)
            }
            // The radius of a zone that hits, by its number from 1 on, if it is a ball. All actors made from the same one share it.
            421 => {
                let target = self.take_target();
                let (n, at) = self.integer(at)?;
                let zones = self.world.actors[target.index()].zones.as_ref();
                let shapes = zones.and_then(|z| z.shapes(zones::Kind::One)).map(|s| &self.world.solids.zone_shapes[s.index()]);
                let mesh = shapes.and_then(|s| s.get(usize::from((n as u16).wrapping_sub(1))).copied().flatten());
                let is_ball = mesh.is_some_and(|m| matches!(self.world.solids.meshes[m.index()].parts.first(), Some(Part::Spheres(_))));
                let Some(mesh) = mesh.filter(|_| is_ball) else { return Ok(at) };
                let (radius, next) = self.real(at)?;
                if let Some(Part::Spheres(balls)) = Arc::make_mut(&mut self.world.solids.meshes[mesh.index()]).parts.first_mut() {
                    balls[0].radius = radius;
                }
                Ok(next)
            }
            // One bit of a variable, or of an array of them, by its number from 1 on.
            352 => {
                let (owner, at) = self.owner_of_array(at)?;
                let Op::Variable(i) = self.node(at)?.op else { return Err(ScriptError::Unknown(self.node(at)?.op)) };
                let (n, at) = self.integer(at + 1)?;
                let (value, next) = self.bits_of(at)?;
                let n = (n as u32).wrapping_sub(1);
                let mut variable = self.world.variable(owner, i)?.clone();
                let part = match &mut variable {
                    // The original writes into whatever lies there.
                    Variable::Array(items) if usize::from((n >> 5) as u8) >= items.len() => {
                        self.world.minds.beyond += 1;
                        return Ok(next);
                    }
                    Variable::Array(_) => variable.item_mut((n >> 5) as u8)?,
                    _ => &mut variable,
                };
                let old = part.value(self.world)?.as_integer()?;
                let bit = 1 << (n & 31);
                part.set(Value::Integer(if value == 0 { old & !bit } else { old | bit }), self.world)?;
                self.world.mind_mut(owner)?.variables[usize::from(i)] = variable;
                Ok(next)
            }
            // A sound of the target, music, a sound from nowhere, and one that stays when all others stop.
            115 | 117 | 118 | 119 => {
                let node = if id == 115 { Some(self.target_node()?) } else { None };
                let (value, next) = self.eval(at)?;
                let Value::Sound(sound) = value else { return Err(ScriptError::WrongType(value)) };
                let kind = match id {
                    117 => Kind::Music,
                    119 => Kind::Lasting,
                    _ => Kind::Actor,
                };
                self.world.sounds.push(SoundRequest::Start { source: Source { kind, node }, sound });
                Ok(next)
            }
            REPEAT => self.repeat(at),
            END_REPEAT => {
                let Some(inner) = self.world.minds.loops.last_mut() else { return Ok(at) };
                inner.left = inner.left.wrapping_sub(1);
                if inner.left > 0 {
                    return Ok(inner.start);
                }
                self.world.minds.loops.pop();
                Ok(at)
            }
            // Nothing in this version.
            66 | 356 => Ok(at),
            // "Do the next thing, then ...".
            88 => {
                let (answer, next) = self.integer(at)?;
                self.world.minds.hold = Hold { skips_one: true, answer: answer as u8 };
                Ok(next)
            }
            157 | 160 | 161 | 163..=166 | 171 | 173 | 176 | 178 | 179 | 181 | 182 | 185 | 187 | 188 | 194 | 195 | 198 | 200 | 207 | 217
            | 223 | 229 | 263 | 288 | 346 | 410 | 412 | 414 | 434 => self.about_moves(id, at),
            347 | 350 | 351 | 436..=438 => self.about_steering(id, at),
            445 => self.think_as_camera(at),
            446 | 456..=458 | 460..=462 | 465 | 468 | 477 | 481 | 483..=488 | 490..=492 | 496 | 497 => self.about_camera(id, at),
            _ => self.about_things(id, at),
        }
    }

    /// Gives an actor another behaviour. If it is the running part's own, the script ends here.
    fn change_behaviour(&mut self, part: Script, at: usize) -> Result<usize> {
        let (owner, at) = self.owner(at)?;
        let (to, next) = self.behaviour(at)?;
        self.give(owner, part, to)?;
        Ok(next)
    }

    fn give(&mut self, owner: Id<Actor>, part: Script, to: Option<Id<Behaviour>>) -> Result<()> {
        let is_new = self.give_unnoticed(owner, part, to)?;
        if is_new && owner == self.me && self.world.mind(owner)?.running == part {
            self.script_ends();
        }
        Ok(())
    }

    /// Gives an actor another behaviour. False if it has that already.
    fn give_unnoticed(&mut self, owner: Id<Actor>, part: Script, to: Option<Id<Behaviour>>) -> Result<bool> {
        let to = to.ok_or(ScriptError::Nobody)?;
        let World { actors, minds, .. } = &mut *self.world;
        let mind = actors[owner.index()].brain.as_mut().and_then(|b| b.mind.as_mut());
        let mind = mind.ok_or(ScriptError::MissingPart("mind"))?;
        let runner = mind.part_mut(part).ok_or(ScriptError::MissingPart("part of the mind"))?;
        let is_new = runner.behaviour != to;
        if is_new {
            runner.change(to, &minds.behaviours);
        }
        Ok(is_new)
    }

    /// The behaviour of the running part is another one now.
    fn script_ends(&mut self) {
        self.changes += 1;
        self.world.minds.loops.clear();
        self.asks = run::answer::CHANGED;
    }

    pub(super) fn standard(&mut self, actor: Id<Actor>) -> Result<&mut Standard> {
        self.world.actors[actor.index()].standard.as_deref_mut().ok_or(ScriptError::MissingPart("standard"))
    }

    pub(super) fn target_node(&mut self) -> Result<Id<SceneNode>> {
        let target = self.take_target();
        self.world.scene_node_of(target).ok_or(ScriptError::MissingPart("scene node"))
    }

    /// Asks for a state of the figure, and lets the body move as that says. If the figure does not go there, the script
    /// pauses here.
    fn change_state(&mut self, id: u32, at: usize) -> Result<usize> {
        let node = self.target_node()?;
        let (state, at) = self.state(at)?;
        let state = state.ok_or(ScriptError::Nobody)?;
        let (keeps_events, next) = if id == 75 {
            let (value, next) = self.bits_of(at)?;
            (value as u8 != 0, next)
        } else {
            (false, at)
        };
        if !self.world.go_to_state(node, state, id == 73, keeps_events, false) {
            self.asks = run::answer::PAUSE;
            return Ok(next);
        }
        let World { actors, dynamics, figures, nodes, .. } = &mut *self.world;
        let Content::Actor(actor) = nodes[node.index()].content else { return Err(ScriptError::Nobody) };
        let body = actors[actor.index()].mechanics.as_mut().and_then(|m| m.body.as_mut());
        if let (Some(body), Some(kind)) = (body, figures.state(state).kind) {
            if body.basic.kind != Some(kind) {
                body.set_kind(kind, &dynamics.kinds[kind.index()]);
            }
        }
        Ok(next)
    }

    fn repeat(&mut self, at: usize) -> Result<usize> {
        let (left, start) = self.integer(at)?;
        if left != 0 {
            self.world.minds.loops.push(Loop { start, left });
            return Ok(start);
        }
        // Zero times: on behind the end of this loop.
        let mut depth = 1;
        let mut next = start;
        while depth > 0 {
            match self.node(next)?.op {
                Op::Procedure(REPEAT) => depth += 1,
                Op::Procedure(END_REPEAT) => depth -= 1,
                Op::End => return Ok(next),
                _ => {}
            }
            next += 1;
        }
        Ok(next)
    }
}
