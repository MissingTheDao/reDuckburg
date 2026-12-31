//! What actors do to each other: hits, carrying, counting their energy, and holding a figure still.

use super::mind::What;
use super::*;
use crate::dynamics::Body;
use crate::math::Vec3;
use crate::scene::End;
use crate::zones::Zones;

impl Machine<'_> {
    pub(super) fn about_others(&mut self, id: u32, at: usize) -> Result<usize> {
        match id {
            // The energy an actor begins with.
            1 => {
                let (actor, at) = self.owner(at)?;
                let (energy, next) = self.bits_of(at)?;
                self.standard(actor)?.first_energy[0] = energy as u8;
                Ok(next)
            }
            // One bit of how an actor is drawn: off, on or the other way round.
            13 => {
                let (actor, at) = self.owner(at)?;
                let (bit, at) = self.integer(at)?;
                let (how, next) = self.integer(at)?;
                if !(0..32).contains(&bit) {
                    return Ok(next);
                }
                let bit = 1 << bit;
                let figure = self.figure_mut(actor)?;
                match how {
                    0 => figure.drawing &= !bit,
                    1 => figure.drawing |= bit,
                    2 => figure.drawing ^= bit,
                    _ => {}
                }
                let drawing = figure.drawing;
                let node = self.world.scene_node_of(actor).ok_or(ScriptError::MissingPart("scene node"))?;
                self.world.nodes[node.index()].drawing = drawing;
                Ok(next)
            }
            // The level begins again: where it always does, or once at the places of two others.
            79 => {
                self.world.play.beginning = None;
                self.world.end_after_step();
                Ok(at)
            }
            92 => {
                let (hero, at) = self.actor(at)?;
                let (camera, next) = self.actor(at)?;
                let place = |a: Option<Id<Actor>>| a.and_then(|a| self.world.scene_node_of(a));
                let (hero, camera) = (place(hero), place(camera));
                self.world.ask_to_begin_again(hero, camera);
                Ok(next)
            }
            // The body moves as the figure's state says.
            80 => {
                let World { actors, dynamics, figures, .. } = &mut *self.world;
                let actor = &mut actors[self.me.index()];
                let state = actor.figure.as_ref().and_then(|f| f.state);
                let kind = state.and_then(|s| figures.state(s).kind);
                if let (Some(body), Some(kind)) = (actor.mechanics.as_mut().and_then(|m| m.body.as_mut()), kind) {
                    body.set_kind(kind, &dynamics.kinds[kind.index()]);
                }
                Ok(at)
            }
            // A hit with a rank: a weaker one than the last is not noticed. 233 also gives one of two directions.
            232 | 233 => {
                let target = self.take_target();
                let (rank, at) = self.bits_of(at)?;
                let (what, at) = self.bits_of(at)?;
                let (way, next) = if id == 233 {
                    let (way, next) = self.vector(at)?;
                    (Some(way), next)
                } else {
                    (None, at)
                };
                if self.world.play.hero.is_some_and(|hero| self.world.actor_id(hero) == target) {
                    self.note(What::Hits);
                }
                if let Some(zones) = self.world.actors[target.index()].zones.as_mut() {
                    zones.take_hit(rank as u8, what, way);
                }
                Ok(next)
            }
            // Hangs the target at another actor, or puts it back to the end of its row; and takes it off again.
            301 => {
                let node = self.target_node()?;
                let (carrier, next) = self.actor(at)?;
                if let Some(carrier) = carrier {
                    let carrier = self.world.scene_node_of(carrier).ok_or(ScriptError::MissingPart("scene node"))?;
                    if let Some(mut body) = self.moving_body(node)? {
                        self.world.hold_on_platform(node, &mut body, carrier);
                        self.put_body(node, body);
                    } else {
                        self.world.attach(node, carrier, End::Last);
                    }
                } else {
                    let parent = self.world.nodes[node.index()].parent.ok_or(ScriptError::Nobody)?;
                    let end = if self.world.standard(node).carries == 1 { End::First } else { End::Last };
                    self.world.attach(node, parent, end);
                }
                Ok(next)
            }
            302 => {
                let node = self.target_node()?;
                if let Some(mut body) = self.moving_body(node)? {
                    self.world.release_from_platform(node, &mut body);
                    self.put_body(node, body);
                } else {
                    let loose = self.world.loose.ok_or(ScriptError::Nobody)?;
                    let end = if self.world.standard(node).carries == 0 { End::Last } else { End::First };
                    self.world.attach(node, loose, end);
                }
                Ok(at)
            }
            // The game stands still, or goes on.
            306 => {
                let (value, next) = self.bits_of(at)?;
                self.world.pause(value as u8 != 0);
                Ok(next)
            }
            // Shows one frame of the animation, and holds it.
            406 | 407 => {
                let node = self.target_node()?;
                let (frame, next) = if id == 406 { self.integer(at)? } else { (ANY_FRAME, at) };
                let state = self.figure_of(self.world.actor_id(node))?.state;
                state.and_then(|s| self.world.figures.clip(s)).ok_or(ScriptError::MissingPart("animation"))?;
                let frame = if id == 406 && frame == ANY_FRAME { -1 } else { frame };
                self.world.show_frame(node, Some(frame as i16).filter(|_| frame != ANY_FRAME));
                Ok(next)
            }
            408 => {
                let target = self.take_target();
                let now = self.world.clock.now;
                let figure = self.figure_mut(target)?;
                if figure.rate != 0 {
                    figure.set_rate(now, 0);
                }
                Ok(at)
            }
            _ => self.about_presence(id, at),
        }
    }

    /// The actor's body, if it moves as those of the usual class do.
    fn moving_body(&self, node: Id<SceneNode>) -> Result<Option<Body>> {
        let actor = &self.world.actors[self.world.actor_id(node).index()];
        let Some(body) = actor.mechanics.as_ref().and_then(|m| m.body.as_deref()) else { return Ok(None) };
        if body.basic.kind.is_none_or(|k| self.world.dynamics.kinds[k.index()].class != 1) {
            return Ok(None);
        }
        // Only these know what a platform is.
        body.complex.ok_or(ScriptError::MissingPart("complex body"))?;
        Ok(Some(*body))
    }

    fn put_body(&mut self, node: Id<SceneNode>, body: Body) {
        let actor = self.world.actor_id(node);
        let mechanics = self.world.actors[actor.index()].mechanics.as_mut().expect("the body just seen");
        mechanics.body = Some(Box::new(body));
    }

    /// 43: the energy an actor has now.
    pub(super) fn energy(&mut self, at: usize) -> Step {
        let (actor, next) = self.owner(at)?;
        Ok((Value::Integer(self.standard(actor)?.energy[0].into()), next))
    }

    /// 206: what the target was hit with last.
    pub(super) fn last_hit(&mut self, at: usize) -> Step {
        let target = self.take_target();
        let zones = self.world.actors[target.index()].zones.as_ref();
        Ok((Value::Integer(zones.map_or(0, |z| z.hit.into())), at))
    }
}

/// In place of the number of a frame: any.
const ANY_FRAME: i32 = -0x8000;

impl Zones {
    fn take_hit(&mut self, rank: u8, what: u32, way: Option<Vec3>) {
        if self.hit_rank > rank {
            return;
        }
        self.hit_rank = rank;
        match way {
            None => self.hit = what as u8,
            Some(way) => {
                if let Some(place) = self.hit_ways.get_mut(what as u16 as usize) {
                    *place = way;
                }
            }
        }
    }
}
