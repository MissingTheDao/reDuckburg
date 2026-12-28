//! More conditions: what scripts ask about zones, bodies and who belongs to whom.

use super::*;
use crate::collide::Mesh;
use crate::contacts::chosen;
use crate::dynamics::{state, Body};
use crate::scene::SceneNode;
use crate::transform::Transform;
use crate::world::Standard;
use crate::zones;

impl Machine<'_> {
    pub(super) fn question(&mut self, id: u32, at: usize) -> Result<(bool, usize)> {
        match id {
            // Whether a character is in one zone of another; in any zone of it.
            10 => {
                let (owner, at) = self.actor(at)?;
                let (zone, at) = self.integer(at)?;
                let (other, next) = self.actor(at)?;
                let Some(owner) = owner else { return Ok((false, next)) };
                // Zones count from 1.
                let zone = (zone as u8).wrapping_sub(1);
                Ok((self.world.is_in_zone(owner, zone, other)?, next))
            }
            12 => {
                let (owner, at) = self.actor(at)?;
                let (other, next) = self.actor(at)?;
                let (Some(owner), Some(other)) = (owner, other) else { return Ok((false, next)) };
                Ok((self.world.is_in_any_zone(owner, other)?, next))
            }
            // Whether the target made this character.
            57 => {
                let target = self.take_target();
                let (made, next) = self.actor(at)?;
                Ok((made.is_some_and(|made| self.world.is_made_by(made, target)), next))
            }
            // Asking takes the note away.
            66 => {
                let zones = self.world.actors[self.me.index()].zones.as_mut();
                let note = zones.map(|z| std::mem::take(&mut z.hit_rank));
                Ok((note.is_some_and(|n| n != 0), at))
            }
            72 => Ok((self.world.play.is_away, at)),
            // Whether a character is awake and moves on its own.
            76 => {
                let (actor, next) = self.actor(at)?;
                Ok((actor.is_some_and(|a| self.world.is_awake_and_loose(a)), next))
            }
            // Whether it slips. If so, a variable gets the way.
            101 => {
                let target = self.take_target();
                // Without a body the original goes on with the variable itself.
                let Some(body) = self.world.body_of(target) else { return Ok((false, at)) };
                if body.basic.state & state::SLIPPING == 0 {
                    return Ok((false, self.skip_one(at)?));
                }
                let way = body.complex.as_ref().ok_or(ScriptError::MissingPart("complex body"))?.slipping_way;
                let (owner, at) = self.owner_of_array(at)?;
                let Op::Variable(i) = self.node(at)?.op else { return Err(ScriptError::Unknown(self.node(at)?.op)) };
                let mut variable = self.world.variable(owner, i)?.clone();
                variable.set(Value::Vector(way), self.world)?;
                self.world.mind_mut(owner)?.variables[usize::from(i)] = variable;
                Ok((true, at + 1))
            }
            // Whether the target stands on a character or hangs below it in the scene.
            104 => {
                let target = self.take_target();
                let (carrier, next) = self.actor(at)?;
                let node = |actor: Id<Actor>| self.world.scene_node_of(actor).ok_or(ScriptError::MissingPart("scene node"));
                let carrier = node(carrier.ok_or(ScriptError::MissingPart("carrier"))?)?;
                if let Some(complex) = self.world.body_of(target).and_then(|b| b.complex.as_ref()) {
                    return Ok((complex.platform == Some(carrier), next));
                }
                let target = node(target)?;
                Ok((self.world.children(carrier).any(|child| child == target), next))
            }
            // Whether any key was pressed in this step; whether music plays.
            122 => Ok((self.world.bindings.has_new_key, at)),
            126 => Ok((self.world.sound.plays_music(), at)),
            _ => Err(ScriptError::Unknown(Op::Condition(id))),
        }
    }
}

impl World {
    fn body_of(&self, actor: Id<Actor>) -> Option<&Body> {
        self.actors[actor.index()].mechanics.as_ref()?.body.as_deref()
    }

    /// Where a node stands in the world.
    fn transform_at(&self, node: Id<SceneNode>) -> Result<&Transform> {
        let place = self.nodes[node.index()].to_world.ok_or(ScriptError::MissingPart("transform"))?;
        Ok(&self.transforms[place.index()])
    }

    fn is_awake(&self, actor: Id<Actor>) -> bool {
        self.actors[actor.index()].standard.as_ref().is_some_and(|s| s.flags & Standard::AWAKE != 0)
    }

    fn is_awake_and_loose(&self, actor: Id<Actor>) -> bool {
        let above = |node: Id<SceneNode>| self.nodes[node.index()].parent;
        let parent = self.scene_node_of(actor).and_then(above);
        let is_loose = self.loose.is_some() && (parent == self.loose || parent.and_then(above) == self.loose);
        is_loose && self.is_awake(actor)
    }

    /// Whether `maker` made another actor while the level ran.
    fn is_made_by(&self, made: Id<Actor>, maker: Id<Actor>) -> bool {
        let number = self.actors[made.index()].standard.as_ref().map(|s| s.number);
        let place = number.and_then(|n| n.checked_sub(Standard::FIRST_SPAWNED)).map(|n| n as usize);
        let maker = self.scene_node_of(maker);
        maker.is_some() && place.and_then(|p| self.makers.get(p).copied().flatten()) == maker
    }

    /// Whether an actor stands in a shape that belongs to another node. Actors that sleep are nowhere.
    fn stands_in(&self, shape: &Mesh, of: Id<SceneNode>, actor: Id<Actor>) -> Result<bool> {
        if !self.is_awake(actor) {
            return Ok(false);
        }
        let into = self.transform_at(of)?.inverse();
        Ok(shape.contains(into.point(self.transform_of(actor)?.position)))
    }

    /// Zones of the first kind that are on, by number.
    fn asked_zones(&self, owner: Id<Actor>) -> Vec<(u16, Id<Mesh>)> {
        const KIND: zones::Kind = zones::Kind::Zero;
        let Some(zones) = &self.actors[owner.index()].zones else { return vec![] };
        let Some(shapes) = zones.shapes(KIND) else { return vec![] };
        let current = zones.current(KIND).map_or(&[][..], |c| &self.zone_selections[c.index()]);
        chosen(zones, KIND, &self.solids.zone_shapes[shapes.index()], current)
    }

    fn is_in_zone(&self, owner: Id<Actor>, zone: u8, other: Option<Id<Actor>>) -> Result<bool> {
        let Some((_, mesh)) = self.asked_zones(owner).into_iter().find(|z| z.0 == u16::from(zone)) else {
            return Ok(false);
        };
        let of = self.scene_node_of(owner).ok_or(ScriptError::MissingPart("scene node"))?;
        self.stands_in(&self.solids.meshes[mesh.index()], of, other.ok_or(ScriptError::MissingPart("character"))?)
    }

    /// The original also tries the limbs, but with a mesh that no level has: a limb's solid mesh does not count.
    fn is_in_any_zone(&self, owner: Id<Actor>, other: Id<Actor>) -> Result<bool> {
        let of = self.scene_node_of(owner).ok_or(ScriptError::MissingPart("scene node"))?;
        for (_, mesh) in self.asked_zones(owner) {
            if self.stands_in(&self.solids.meshes[mesh.index()], of, other)? {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
