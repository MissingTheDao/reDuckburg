//! Functions that look for something around an actor, or along a line.

use super::*;
use crate::intersect::distance_squared;
use crate::math::{mul, normalized};
use crate::sight::Along;
use crate::world::Standard;

impl Machine<'_> {
    pub(super) fn about_surroundings(&mut self, id: u32, at: usize) -> Step {
        match id {
            // The nearest one that has all these custom flags; 110: only in front of the target.
            108 | 110 => {
                let target = self.take_target();
                let (custom, next) = self.integer(at)?;
                Ok((Value::Actor(self.nearest(target, custom as u32, id == 110)?), next))
            }
            // Where a line first meets something. Nowhere is the middle of the world.
            199 => {
                let (start, at) = self.vector(at)?;
                let (dir, at) = self.vector(at)?;
                let (what, next) = self.integer(at)?;
                let what = match what {
                    0 => Along::Scenery,
                    1 => Along::Actors,
                    _ => Along::Both,
                };
                let me = self.world.scene_node_of(self.me).ok_or(ScriptError::MissingPart("scene node"))?;
                let met = self.world.first_on_line(me, start, dir, what).ok_or(ScriptError::Nobody)?;
                Ok((Value::Vector(met.unwrap_or_default()), next))
            }
            // The target camera's focal length: as it was set up, now, or as it was saved.
            306 => {
                let target = self.take_target();
                let (which, next) = self.integer(at)?;
                let camera = self.world.actors[target.index()].camera.as_ref().ok_or(ScriptError::MissingPart("camera"))?;
                let settings = match which {
                    -1 => &camera.initial,
                    1 if camera.flags & 1 != 0 => &camera.now,
                    1 => &camera.wanted,
                    _ if camera.save_flags & 2 != 0 => &camera.saved,
                    _ => &camera.wanted,
                };
                Ok((Value::Real(settings.focal_length), next))
            }
            _ => self.about_player(id, at),
        }
    }

    /// Among those in the target's sector and in what one sees from there.
    fn nearest(&self, target: Id<Actor>, custom: u32, in_front: bool) -> Result<Option<Id<Actor>>> {
        const FARTHEST: f32 = f32::from_bits(0x7f7f_fff8);
        /// Of the cosine: 60 degrees to both sides.
        const WIDTH: f32 = 0.5;
        let world = &*self.world;
        let whereabouts = world.actors[target.index()].whereabouts.as_ref();
        let own = whereabouts.ok_or(ScriptError::MissingPart("whereabouts"))?.sector.ok_or(ScriptError::Nobody)?;
        let transform = world.transform_of(target)?;
        let (here, back) = (transform.position, transform.rotation[1]);
        let mut best = (FARTHEST, None);
        let sectors = std::iter::once(own).chain(world.sector(own).in_sight.iter().map(|s| s.0));
        for node in sectors.flat_map(|s| &world.sector(s).actors) {
            let actor = world.actor_id(*node);
            let Some(standard) = world.actors[actor.index()].standard.as_ref().filter(|_| actor != target) else { continue };
            if standard.flags & Standard::SWITCHED_OFF != 0 || standard.custom & custom != custom {
                continue;
            }
            let mut there = world.transform_of(actor)?.position;
            if in_front {
                let way = normalized(std::array::from_fn(|i| here[i] - there[i]));
                let along = mul(back[1], way[1]) + mul(way[0], back[0]) + mul(back[2], way[2]);
                // A nan is not in front either.
                if along.partial_cmp(&Wide::from(WIDTH)) != Some(std::cmp::Ordering::Greater) {
                    continue;
                }
                // The original measures from here to the end of the direction, not to the actor.
                there = way;
            }
            let far = distance_squared(there, here).sqrt();
            if far < Wide::from(best.0) {
                best = (far as f32, Some(actor));
            }
        }
        Ok(best.1)
    }
}
