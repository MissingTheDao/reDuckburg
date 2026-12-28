//! Procedures by which actors come and go.

use super::*;
use crate::dynamics::contact::Contact;
use crate::dynamics::step::Search;
use crate::figure::SoundRequest;
use crate::parts::Occasion;
use crate::steps::Game;
use crate::transform::Transform;
use crate::world::Standard;

/// Setting an actor up asks only for its mind.
pub(super) struct OnlyMinds;

impl Search for OnlyMinds {
    fn contacts(&mut self, _: &World, _: Id<SceneNode>, _: &Transform, _: &Transform, _: usize) -> Vec<Contact> {
        unreachable!("nobody moves while a script runs")
    }
}

impl Game for OnlyMinds {
    fn run_script(&mut self, _: &mut World, _: Id<SceneNode>, _: Script) -> bool {
        unreachable!("a script runs already")
    }
    fn start_brain(&mut self, world: &mut World, node: Id<SceneNode>, occasion: Occasion) {
        world.start_mind(node, occasion);
    }
}

impl Machine<'_> {
    pub(super) fn about_presence(&mut self, id: u32, at: usize) -> Result<usize> {
        match id {
            84 => {
                let (actor, next) = self.owner(at)?;
                self.call_in(actor)?;
                Ok(next)
            }
            85 => {
                let (actor, next) = self.owner(at)?;
                self.send_away(actor)?;
                Ok(next)
            }
            139 => {
                let (actor, next) = self.owner(at)?;
                let node = self.node_of(actor)?;
                self.standard(actor)?;
                self.world.remove_actor(node, &mut OnlyMinds);
                if actor == self.me {
                    self.asks = run::answer::STOP | run::answer::PAUSE;
                }
                Ok(next)
            }
            _ => self.about_menu(id, at),
        }
    }

    fn node_of(&self, actor: Id<Actor>) -> Result<Id<SceneNode>> {
        self.world.scene_node_of(actor).ok_or(ScriptError::MissingPart("scene node"))
    }

    /// Lets an actor take part, even if its sector sleeps.
    fn call_in(&mut self, actor: Id<Actor>) -> Result<()> {
        let node = self.node_of(actor)?;
        let world = &mut *self.world;
        if world.nodes[node.index()].parent == world.asleep {
            let loose = world.loose.expect("a root for loose things");
            world.hang_at_end(node, loose);
        }
        let place = |id: Option<Id<Transform>>| id.ok_or(ScriptError::MissingPart("transform"));
        let parent = world.nodes[node.index()].parent.ok_or(ScriptError::Nobody)?;
        let parent = world.transforms[place(world.nodes[parent.index()].to_world)?.index()];
        let own = world.transforms[place(world.nodes[node.index()].to_parent)?.index()].position;
        world.place_in_sector(node, parent.point(own));
        self.standard(actor)?.flags |= Standard::ACTIVE | Standard::AWAKE;
        let now = self.world.clock.now;
        let figure = self.figure_mut(actor)?;
        figure.started = now;
        figure.last_step = now;
        if figure.limbs.used.is_empty() {
            figure.shown_clip = None;
        }
        Ok(())
    }

    /// The actor waits until its sector wakes again.
    fn send_away(&mut self, actor: Id<Actor>) -> Result<()> {
        let node = self.node_of(actor)?;
        self.world.drop_limbs(node);
        self.world.sounds.push(SoundRequest::StopAll { node });
        let standard = self.standard(actor)?;
        if standard.flags & (Standard::SWITCHED_OFF | Standard::ACTIVE) == Standard::ACTIVE {
            standard.flags &= !(Standard::ACTIVE | Standard::AWAKE);
        }
        Ok(())
    }
}
