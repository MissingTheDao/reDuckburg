//! Procedures about how things look and move: the figure, its parts, the scene node, the body, effects and texts.

use super::*;
use crate::dynamics::response::touched;
use crate::dynamics::{does, state, Body};
use crate::effects::{LineChange, Slide};
use crate::view::Window;
use crate::world::Content;

/// Bit of [`SceneNode::drawing`]: as opaque as the actor's opacity says.
const SOLID: u32 = 1 << 3;
/// Bits of [`SceneNode::flags`].
const HIDDEN: u32 = 1;
const OWN_OPACITY: u32 = 1 << 16;
/// Bit of [`crate::zones::Zones::flags`].
const NO_HERO: u8 = 1 << 3;

impl Machine<'_> {
    /// A node of the scene itself.
    fn scene_node(&mut self, at: usize) -> Result<(Option<Id<SceneNode>>, usize)> {
        match self.eval(at)? {
            (Value::Node(node), next) => Ok((node, next)),
            (other, _) => Err(ScriptError::WrongType(other)),
        }
    }

    /// A percentage in thousandths.
    fn tenth(&mut self, at: usize) -> Result<(i32, usize)> {
        let (percent, next) = self.bits_of(at)?;
        Ok(((percent as i32).wrapping_mul(10), next))
    }

    pub(super) fn about_things(&mut self, id: u32, at: usize) -> Result<usize> {
        match id {
            // Whether the actor lets light through at all; its opacity.
            11 => {
                let node = self.target_node()?;
                let (is_clear, next) = self.is_set(at)?;
                let drawing = self.drawing_for(node, is_clear);
                let Content::Actor(actor) = self.world.nodes[node.index()].content else { return Err(ScriptError::Nobody) };
                self.figure_mut(actor)?.drawing = drawing;
                self.world.nodes[node.index()].drawing = drawing;
                Ok(next)
            }
            12 => {
                let node = self.target_node()?;
                let (opacity, next) = self.real(at)?;
                self.world.nodes[node.index()].opacity = opacity.clamp(0.0, 255.0);
                self.world.pass_on_opacity(node);
                Ok(next)
            }
            // The same for one limb.
            14 | 16 => {
                let node = self.target_node()?;
                let (limb, at) = self.bits_of(at)?;
                let (value, next) = self.eval(at)?;
                let Some(limb) = self.limb_at(node, limb as u16)? else { return Ok(next) };
                if id == 16 {
                    let limb = &mut self.world.nodes[limb.index()];
                    limb.flags |= OWN_OPACITY;
                    limb.opacity = value.as_real()?.clamp(0.0, 255.0);
                    return Ok(next);
                }
                // What else is drawn how comes from the actor.
                let drawing = self.drawing_for(node, value.is_true());
                let limb = &mut self.world.nodes[limb.index()];
                if !value.is_true() {
                    limb.flags &= !OWN_OPACITY;
                }
                limb.drawing = drawing;
                Ok(next)
            }
            // How fast the figure moves, in percent.
            89 => {
                let target = self.take_target();
                let (percent, next) = self.integer(at)?;
                let World { actors, figures, clock, .. } = &mut *self.world;
                let figure = actors[target.index()].figure.as_mut().ok_or(ScriptError::MissingPart("figure"))?;
                figure.set_rate_in_percent(figures, clock.now, percent);
                Ok(next)
            }
            // Other objects for all parts of the figure.
            94 => {
                let (value, next) = self.eval(at)?;
                let Value::Objects(objects) = value else { return Err(ScriptError::WrongType(value)) };
                self.figure_mut(self.me)?.objects = objects;
                Ok(next)
            }
            // One bit of how a node is drawn: 0 off, 1 on, 2 the other way round. A script can ask for nothing.
            62 => {
                let (node, at) = self.scene_node(at)?;
                let (bit, at) = self.bits_of(at)?;
                let (how, next) = self.bits_of(at)?;
                let (Some(node), 0..32) = (node, bit) else { return Ok(next) };
                let drawing = &mut self.world.nodes[node.index()].drawing;
                match how {
                    0 => *drawing &= !(1 << bit),
                    1 => *drawing |= 1 << bit,
                    2 => *drawing ^= 1 << bit,
                    _ => {}
                }
                Ok(next)
            }
            // A sector shines white for some pictures: lightning.
            515 => {
                let (node, at) = self.scene_node(at)?;
                let (pictures, next) = self.eval(at)?;
                let node = node.ok_or(ScriptError::Nobody)?;
                let Content::Sector(sector) = self.world.nodes[node.index()].content else {
                    return Err(ScriptError::MissingPart("sector"));
                };
                self.world.sectors[sector.index()].flash = match pictures {
                    Value::Other { word, .. } => word as u8,
                    other => other.as_integer()? as u8,
                };
                Ok(next)
            }
            // The texture of a surface moves over it from now on. It starts one picture later than 0.
            147 => {
                let (surface, first) = self.eval(at)?;
                let Value::Picture(surface) = surface else { return Err(ScriptError::WrongType(surface)) };
                let Some(surface) = surface else { return self.skip_rest(at) };
                let (x, at) = self.real(first)?;
                let (y, next) = self.real(at)?;
                let slide = Slide { shift: [x, y], speed: [x, y], moves: u32::from([x, y] != [0.0; 2]) };
                self.world.effects.pictures[surface.index()].slide = slide;
                self.world.slid.push(surface);
                Ok(next)
            }
            // The part of the screen that the main picture fills; what is outside is black. No level changes the display's.
            314 => {
                let (view, at) = self.bits_of(at)?;
                let (top, at) = self.tenth(at)?;
                let (left, at) = self.tenth(at)?;
                let (bottom, at) = self.tenth(at)?;
                let (right, next) = self.tenth(at)?;
                if view != 1 {
                    return Err(ScriptError::Unknown(Op::Procedure(id)));
                }
                self.world.window = Window { top, bottom, left, right };
                Ok(next)
            }
            // Whether special surfaces hold the actor.
            237 => {
                let target = self.take_target();
                let (value, next) = self.bits_of(at)?;
                let brain = self.world.actors[target.index()].brain.as_mut();
                brain.ok_or(ScriptError::MissingPart("mind"))?.held_by_special = value as u8;
                Ok(next)
            }
            245 | 246 | 250 | 259 | 260 | 262 => {
                let target = self.take_target();
                let (is_on, next) = self.is_set(at)?;
                if let Some(body) = self.body_mut(target) {
                    let bit = match id {
                        245 => does::COLLIDE,
                        246 => does::FALL,
                        250 => does::STAND,
                        259 => 1 << 10,
                        260 => 1 << 11,
                        _ => 1 << 13,
                    };
                    let does = &mut body.basic.does;
                    *does = if is_on { *does | bit } else { *does & !bit };
                    if id == 245 && is_on {
                        // The next look for collisions begins here.
                        let here = body.basic.current.position;
                        body.advanced.as_mut().ok_or(ScriptError::MissingPart("body that walks"))?.looked_at = here;
                    }
                }
                Ok(next)
            }
            // What the body met last is forgotten.
            235 => {
                let target = self.take_target();
                if let Some(report) = self.body_mut(target).and_then(|b| b.report.as_mut()) {
                    report.body.node = None;
                    report.kinds &= !touched::BODY;
                }
                Ok(at)
            }
            // A size of the body's own.
            291 => {
                let target = self.take_target();
                if self.body_mut(target).is_none() {
                    // The arguments stay where they are and count as what comes next.
                    return Ok(at);
                }
                let mut scale = [0.0; 3];
                let mut next = at;
                for x in &mut scale {
                    let (value, after) = self.eval(next)?;
                    // The original takes the bits of a whole number as they are.
                    *x = if let Value::Integer(n) = value { f32::from_bits(n as u32) } else { value.as_real()? };
                    next = after;
                }
                let body = self.body_mut(target).expect("the body just seen");
                body.basic.scale = scale;
                body.basic.state |= state::KEEP_SCALE;
                Ok(next)
            }
            318 => {
                let target = self.take_target();
                let (is_on, next) = self.is_set(at)?;
                let custom = &mut self.standard(target)?.custom;
                *custom = if is_on { *custom | 1 << 8 } else { *custom & !(1 << 8) };
                Ok(next)
            }
            // The body's shapes do not meet the hero.
            337 => {
                let target = self.take_target();
                let (value, next) = self.bits_of(at)?;
                let zones = self.world.actors[target.index()].zones.as_mut();
                let flags = &mut zones.ok_or(ScriptError::MissingPart("zones"))?.flags;
                *flags = if value as u8 == 0 { *flags & !NO_HERO } else { *flags | NO_HERO };
                Ok(next)
            }
            333 => {
                let node = self.target_node()?;
                let (is_shown, next) = self.is_set(at)?;
                let flags = &mut self.world.nodes[node.index()].flags;
                *flags = if is_shown { *flags & !HIDDEN } else { *flags | HIDDEN };
                Ok(next)
            }
            // The level's controls: off and on. Then one that looks for the pad again, which nobody here has to.
            64 | 65 => {
                let (value, next) = self.eval(at)?;
                let Value::Control(control) = value else { return Err(ScriptError::WrongType(value)) };
                self.world.switch_control(control.ok_or(ScriptError::Nobody)?, id == 65);
                Ok(next)
            }
            419 => Ok(at),
            504 => {
                let (number, at) = self.integer(at)?;
                let (position, at) = self.vector(at)?;
                let (way, at) = self.vector(at)?;
                let (value, at) = self.eval(at)?;
                let Value::Picture(picture) = value else { return Err(ScriptError::WrongType(value)) };
                let (size, next) = self.real(at)?;
                self.world.start_effect(number as u32, position, way, picture, size);
                Ok(next)
            }
            505 => {
                let (is_on, next) = self.is_set(at)?;
                self.world.effects.hides_scene = is_on;
                Ok(next)
            }
            506 => {
                let (number, at) = self.integer(at)?;
                let (place, at) = self.vector(at)?;
                let (text, at) = self.text(at)?;
                let (opacity, next) = self.real(at)?;
                self.world.start_line(number, place, text, opacity);
                Ok(next)
            }
            507 => {
                let (number, at) = self.integer(at)?;
                let (what, at) = self.integer(at)?;
                let (value, next) = self.real(at)?;
                if let Some(change) = LineChange::new(what as u32, value) {
                    self.world.change_line(number, change);
                }
                Ok(next)
            }
            508 => {
                let (number, at) = self.integer(at)?;
                let (place, at) = self.integer(at)?;
                let (letter, next) = self.bits_of(at)?;
                self.world.change_letter(number, place, letter as u8);
                Ok(next)
            }
            // Only looks at its arguments.
            516 => (0..5).try_fold(at, |at, _| Ok(self.eval(at)?.1)),
            // Where the sun stands, for its flare on the lens. The original keeps the place in a thing that nothing ever makes,
            // so there is no flare. With anything but 1 the place stays behind and runs as a statement of its own.
            523 => {
                let (is_there, next) = self.integer(at)?;
                Ok(if is_there == 1 { self.vector(next)?.1 } else { next })
            }
            _ => self.about_others(id, at),
        }
    }

    /// Whether a value is anything but zero, whatever it is.
    fn is_set(&mut self, at: usize) -> Result<(bool, usize)> {
        let (value, next) = self.eval(at)?;
        Ok((value.is_true(), next))
    }

    fn drawing_for(&self, node: Id<SceneNode>, is_clear: bool) -> u32 {
        let drawing = self.world.nodes[node.index()].drawing;
        if is_clear { drawing & !SOLID } else { drawing | SOLID }
    }

    fn limb_at(&self, node: Id<SceneNode>, limb: u16) -> Result<Option<Id<SceneNode>>> {
        let limbs = &self.figure_of(self.world.actor_id(node))?.limbs.all;
        if limbs.is_empty() {
            return Ok(None);
        }
        Ok(limbs.get(usize::from(limb)).ok_or(ScriptError::OutOfRange)?.node)
    }

    fn body_mut(&mut self, actor: Id<Actor>) -> Option<&mut Body> {
        self.world.actors[actor.index()].mechanics.as_mut()?.body.as_mut().map(|b| &mut **b)
    }
}
