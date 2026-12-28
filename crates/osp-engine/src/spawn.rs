//! Actors that are made while the level runs, and taken back. There is room for a fixed number of them.

use crate::ai::mind::{Mind, Minds, Runner};
use crate::figure::SoundRequest;
use crate::limbs::Limbs;
use crate::parts::Occasion;
use crate::routes::Route;
use crate::scene::{End, SceneNode};
use crate::steps::{Game, Script};
use crate::transform::Transform;
use crate::world::{Actor, Brain, Content, Mechanics, Standard, World};
use crate::zones::Zones;
use osp_image::Id;

/// `Standard::goes` of an actor that goes when its maker sleeps.
const WITH_MAKER: u32 = 7;
/// Bit of `Standard::custom`: goes when its animation is over.
const ONCE: u32 = 1 << 17;
/// Bit of [`SceneNode::flags`]: is in the list of the active ones.
const ACTIVE: u32 = 1 << 5;

impl Mind {
    /// A mind like this one at its beginning.
    fn anew(&self, minds: &Minds) -> Self {
        let runner = |r: &Runner| Runner {
            resume: None,
            behaviour: r.first,
            previous: r.first,
            first: r.first,
            actions: vec![None; r.actions.len()],
            used: 0,
            current: 0,
        };
        let first = self.initial.as_ref().unwrap_or(&minds.models[self.model.index()].initial);
        Self {
            model: self.model,
            intelligence: self.intelligence.as_deref().map(|r| Box::new(runner(r))),
            reflexes: self.reflexes.as_deref().map(|r| Box::new(runner(r))),
            initial: self.initial.clone(),
            variables: if self.variables.is_empty() { vec![] } else { first.clone() },
            running: Script::Intelligence,
        }
    }
}

impl World {
    /// Makes an actor like a model, at a place in the world. `None` if there is no room or no sector at that place.
    pub fn make_actor(
        &mut self,
        model: u32,
        parent: Id<SceneNode>,
        maker: Id<SceneNode>,
        place: Transform,
        game: &mut impl Game,
    ) -> Option<Id<SceneNode>> {
        let has_number = |a: &&Id<Actor>| self.actors[a.index()].standard.as_ref().is_some_and(|s| s.model == model);
        let model = *self.models.iter().find(has_number)?;
        // One that was taken back in this step still knows its neighbour; it can be used from the next step on.
        let slot = (0..self.pool.len())
            .find(|i| self.makers[*i].is_none() && self.nodes[self.pool[*i].index()].next.is_none())?;
        let node = self.pool[slot];
        self.makers[slot] = Some(maker);
        let own = &mut self.nodes[node.index()];
        (own.flags, own.drawing) = (0, u32::MAX);
        let (local, to_world) = (own.to_parent.expect("a transform"), own.to_world.expect("a transform"));
        let actor = self.actor_id(node);
        self.actors[actor.index()] = self.actor_like(&self.actors[model.index()], slot as u32, node);
        self.transforms[local.index()] = place;
        let above = self.nodes[parent.index()].to_world.expect("a transform");
        self.transforms[to_world.index()] = self.transforms[above.index()].then_after(&place);
        self.nodes[node.index()].updated = self.scene_update;

        let position = self.transforms[to_world.index()].position;
        let near = self.actor_mut(maker).whereabouts.as_ref().and_then(|w| w.sector).expect("the maker's sector");
        let sector = if self.sector(near).contains(position) {
            Some(near)
        } else {
            self.find_sector(self.sector_root.expect("a root for the sectors"), position)
        };
        // A model that is never anywhere would crash the original.
        let sector = sector.filter(|_| self.actor_mut(node).whereabouts.is_some());
        let Some(sector) = sector else {
            self.makers[slot] = None;
            return None;
        };
        self.actor_mut(node).whereabouts.as_mut().expect("whereabouts").sector = Some(sector);
        self.start_actor(node, Occasion::Spawned, game);

        self.hang_at_end(node, parent);
        let family = self.figure(node).family.expect("a family");
        self.nodes[node.index()].bounds = self.figures.families[family.index()].bounds;
        let now = self.clock.now;
        let actor = self.actor_mut(node);
        actor.standard.as_mut().expect("a standard part").flags |= Standard::ACTIVE | Standard::AWAKE;
        let figure = actor.figure.as_mut().expect("a figure");
        (figure.started, figure.last_step) = (now, now);
        if figure.limbs.used.is_empty() {
            figure.shown_clip = None;
        }
        Some(node)
    }

    fn actor_like(&self, model: &Actor, slot: u32, node: Id<SceneNode>) -> Actor {
        let place = self.nodes[node.index()].to_world;
        let mut new = model.clone();
        if let Some(figure) = &mut new.figure {
            figure.limbs = Limbs::default();
            figure.place = place;
        }
        if let Some(standard) = &mut new.standard {
            standard.number = Standard::FIRST_SPAWNED + slot;
            standard.node = Some(node);
        }
        if let Some(mechanics) = &model.mechanics {
            let mut own = Mechanics::new(true);
            own.copy_from(mechanics, true);
            new.mechanics = Some(Box::new(own));
        }
        if let Some(brain) = &model.brain {
            let mind = brain.mind.as_deref().map(|m| Box::new(m.anew(&self.minds)));
            new.brain = Some(Box::new(Brain { mind, held_by_special: 0 }));
        }
        if let Some(zones) = &model.zones {
            let mut own = Zones::default();
            own.copy_from(zones);
            new.zones = Some(Box::new(own));
        }
        if let Some(route) = &mut new.route {
            **route = Route::default();
        }
        new
    }

    /// Takes a made actor back. Its node keeps its neighbour, so that whoever walks over the scene finds on.
    pub fn take_back(&mut self, number: u32) {
        let slot = (number - Standard::FIRST_SPAWNED) as usize;
        let node = self.pool[slot];
        self.sounds.push(SoundRequest::StopAll { node });
        self.makers[slot] = None;
        self.leave_sector(node);
        self.drop_limbs(node);
        self.detach_in_walk(node);
        if self.standard(node).carries != 0 {
            let loose = self.loose.expect("a root for loose things");
            let mut child = self.nodes[node.index()].first_child;
            while let Some(id) = child {
                child = self.nodes[id.index()].next;
                if matches!(self.nodes[id.index()].content, Content::Actor(_)) {
                    let end = if self.standard(id).carries == 0 { End::Last } else { End::First };
                    self.attach(id, loose, end);
                }
            }
        }
        if self.nodes[node.index()].flags & ACTIVE != 0 {
            self.deactivate(node);
        }
        *self.actor_mut(node) = Actor {
            figure: None,
            standard: None,
            mechanics: None,
            brain: None,
            camera: None,
            zones: None,
            route: None,
            whereabouts: None,
            ears: None,
            sound_range: None,
        };
    }

    /// Takes back what has done its work, and what was made by somebody who sleeps now.
    pub fn clear_made_actors(&mut self, game: &mut impl Game) {
        for slot in 0..self.pool.len() {
            let node = self.pool[slot];
            let actor = &self.actors[self.actor_id(node).index()];
            if let Some(standard) = &actor.standard {
                let sleeps = |maker: Id<SceneNode>| self.standard(maker).flags & Standard::AWAKE == 0;
                let is_over = || actor.figure.as_ref().is_some_and(|f| f.is_over && f.state == f.next);
                if standard.goes == WITH_MAKER && self.makers[slot].is_some_and(sleeps)
                    || standard.custom & ONCE != 0 && is_over()
                {
                    self.remove_actor(node, game);
                }
            }
            if self.makers[slot].is_none() {
                self.nodes[node.index()].next = None;
            }
        }
    }

    /// Takes an actor out of the game: back into the room for made ones, or switched off until it comes back.
    pub fn remove_actor(&mut self, node: Id<SceneNode>, game: &mut impl Game) {
        let number = self.standard(node).number;
        if number >= Standard::FIRST_SPAWNED {
            self.take_back(number);
        } else {
            self.switch_off(node, game);
        }
    }

    /// When it comes back is its own matter.
    fn switch_off(&mut self, node: Id<SceneNode>, game: &mut impl Game) {
        /// `Standard::comes_back` of an actor that is set up again at once, and of one that never comes back.
        const AT_ONCE: u32 = 1;
        const NEVER: u32 = 5;
        self.drop_limbs(node);
        let standard = self.actor_mut(node).standard.as_mut().expect("a standard part");
        if standard.flags & Standard::SWITCHED_OFF == 0 {
            standard.flags |= Standard::SWITCHED_OFF;
            if standard.comes_back == NEVER {
                standard.flags &= !Standard::ACTIVE;
            } else {
                standard.flags |= Standard::ACTIVE;
            }
            if standard.comes_back == AT_ONCE {
                self.start_actor(node, Occasion::Wake, game);
            } else {
                standard.flags &= !Standard::AWAKE;
            }
        }
        self.sounds.push(SoundRequest::StopAll { node });
    }
}
