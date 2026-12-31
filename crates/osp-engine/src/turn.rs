//! One turn of the original's main loop: everything between two pictures, in its order.

use crate::controls::Devices;
use crate::look::Elapsed;
use crate::scene::{flag, SceneNode};
use crate::steps::{Game, Part};
use crate::transform::Transform;
use crate::view::View;
use crate::voice::VoiceReport;
use crate::world::{Content, Standard, World};
use osp_image::Id;

/// What a turn needs from outside.
pub struct Given<'a, D> {
    /// How long this turn takes: the next step finds its clock so much later.
    pub milliseconds: u32,
    /// What the player holds. The scripts of the next step answer to it.
    pub devices: &'a D,
    /// What the mixer said since the last turn.
    pub voices: &'a VoiceReport,
    /// Of the picture that scripts think of, in pixels.
    pub size: [u32; 2],
}

// By hand: these are references, whatever the devices are.
impl<D> Clone for Given<'_, D> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<D> Copy for Given<'_, D> {}

impl World {
    /// Makes the step at the present time, and only then lets the clock go on and does what belongs to the picture. `origin` is
    /// the place of the scene's root.
    ///
    /// If scripts want the level to begin again, that comes after the picture: see [`World::begin_again_if_asked`].
    pub fn turn(&mut self, origin: Id<Transform>, game: &mut impl Game, given: Given<impl Devices>) {
        self.minds.offers.clear();
        self.minds.deeds.clear();
        self.step_sound(given.voices);
        game.part_is_done(Part::Sounds);
        self.step_level(origin, game);
        game.ask_sounds(self);
        game.part_is_done(Part::Level);

        let pictures = Elapsed::new(self.clock.step, self.clock.period).pictures.round() as u8;
        self.clock.advance(given.milliseconds);
        self.play.steps = self.play.steps.wrapping_add(1);

        // The original does this for each thing it draws: scripts moved some after their limbs had been placed.
        if let Some(loose) = self.loose {
            self.update_drawn(loose, origin);
        }
        game.part_is_done(Part::Places);
        self.step_effects(Elapsed::new(self.clock.step, self.clock.period));
        game.part_is_done(Part::Effects);
        self.step_players_turn();
        self.view = self.shown_shot(1.0).map(|(place, opening)| View::new(&place, opening, given.size));
        self.note_seen(pictures);
        self.step_controls(given.devices);
        game.part_is_done(Part::View);
    }

    /// Brings the places of a tree up to date as the original does when it draws it: whoever is asleep or hidden keeps
    /// the place in the world that he had last, and scripts find him there. What such an actor carries is still drawn.
    fn update_drawn(&mut self, id: Id<SceneNode>, parent: Id<Transform>) {
        const HIDDEN: u32 = 0x02;
        let node = self.nodes[id.index()];
        let is_drawn = if node.flags & flag::ACTIVE != 0 {
            // The picture of the level leaves it out. The display draws it and asks nothing, unless a menu has put it aside.
            (0..self.active.count).any(|i| self.active.get(i) == Some(id))
        } else {
            let is_awake = || self.standard(id).flags & Standard::AWAKE != 0;
            !matches!(node.content, Content::Actor(_)) || node.flags & HIDDEN == 0 && is_awake()
        };
        if is_drawn {
            self.update_node(id, parent);
        }
        let own = node.to_world.expect("a transform");
        let mut child = node.first_child;
        while let Some(c) = child {
            let next = self.nodes[c.index()];
            if is_drawn || matches!(next.content, Content::Actor(_)) {
                self.update_drawn(c, own);
            }
            child = next.next;
        }
    }

    /// Lets the level begin again if the last turn asked for it, and says whether it did. It belongs between that turn's picture
    /// and the next turn: whoever draws from the world calls it before the next turn, or would show actors that have no limbs
    /// yet. The level's music begins anew, too; that is for the caller.
    pub fn begin_again_if_asked(&mut self, origin: Id<Transform>, game: &mut impl Game) -> bool {
        if !self.play.begins_again {
            return false;
        }
        self.end_run();
        self.begin_again(origin, game);
        game.ask_sounds(self);
        true
    }

    /// The camera that feeds the main view.
    pub fn showing_camera(&self) -> Option<Id<SceneNode>> {
        const MAIN_VIEW: u32 = 1;
        self.cameras.iter().copied().find(|node| {
            let camera = self.actors[self.actor_id(*node).index()].camera.as_ref();
            camera.is_some_and(|c| c.wanted.view == MAIN_VIEW) && self.nodes[node.index()].to_world.is_some()
        })
    }

    /// What the player sees at a moment between the last two steps: from the main camera, turned as they want it.
    pub fn shown_shot(&self, moment: f32) -> Option<(Transform, f32)> {
        let (place, opening) = self.main_shot()?;
        Some((self.as_shown(self.showing_camera()?, place, moment), opening))
    }

    /// Where the camera of the main view is, and the angle between the left and the right edge of what it sees.
    pub fn main_shot(&self) -> Option<(Transform, f32)> {
        let node = self.showing_camera()?;
        let camera = self.actors[self.actor_id(node).index()].camera.as_ref()?;
        let place = self.transforms[self.nodes[node.index()].to_world?.index()];
        // What was set for this step only counts before what is wanted all the time.
        let now = camera.now.focal_length;
        Some((place, if now == 0.0 { camera.wanted.focal_length } else { now }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::random::Random;
    use crate::scene::ActiveNodes;
    use crate::world::{Actor, Clock};
    use osp_image::{Image, Link, OrigLayout, Region, RegionKind};

    const ROOT: Id<SceneNode> = Id::new(0);
    const RIDER: Id<SceneNode> = Id::new(2);
    const PASSENGER: Id<SceneNode> = Id::new(3);

    /// A root, an actor at it, a second one that he carries, and a third one carried by that one: each stands one unit higher.
    fn world() -> World {
        const BASE: u32 = 0x1000;
        let mut image = Image::new();
        image.add_region(Region { base: BASE, kind: RegionKind::Other, name: String::new(), bytes: vec![0; 0x100] }).unwrap();
        let mut world = World::empty(Clock::default(), Random::new(vec![0]));
        let id = |i: u32| (i < 4).then(|| Id::new(i));
        for i in 0..4 {
            let mut place = Transform::default();
            place.set_position([0.0, 0.0, 1.0]);
            world.transforms.extend([place, place]);
            let mut standard = Standard::from_image(&image, BASE, &mut Link::new()).unwrap();
            standard.flags = Standard::AWAKE;
            let mut actor = Actor::from_image(&image, BASE, &mut Link::new()).unwrap();
            actor.standard = Some(Box::new(standard));
            world.actors.push(actor);
            let mut node = SceneNode::from_image(&image, BASE, &mut Link::new()).unwrap();
            node.content = if i == 0 { Content::NOTHING } else { Content::Actor(Id::new(i)) };
            (node.first_child, node.last_child, node.parent) = (id(i + 1), id(i + 1), i.checked_sub(1).and_then(id));
            (node.to_parent, node.to_world) = (Some(Id::new(2 * i)), Some(Id::new(2 * i + 1)));
            world.nodes.push(node);
        }
        world.active = ActiveNodes::default();
        // Where the scene's root is.
        world.transforms.push(Transform::default());
        world
    }

    /// Moves everything `x` to the right, by its lowest actor, and brings the places up to date.
    fn moved(world: &mut World, x: f32) -> [f32; 2] {
        world.transforms[2].set_position([x, 0.0, 1.0]);
        world.begin_scene_update();
        world.update_drawn(ROOT, Id::new(8));
        [RIDER, PASSENGER].map(|n| world.transforms[world.nodes[n.index()].to_world.unwrap().index()].position[0])
    }

    fn sleeps(world: &mut World, node: Id<SceneNode>, does: bool) {
        world.actor_mut(node).standard.as_mut().unwrap().flags = if does { 0 } else { Standard::AWAKE };
    }

    #[test]
    fn who_sleeps_on_something_that_moves_stays_behind_until_he_wakes() {
        let mut world = world();
        assert_eq!(moved(&mut world, 5.0), [5.0, 5.0]);
        sleeps(&mut world, RIDER, true);
        assert_eq!(moved(&mut world, 9.0), [5.0, 5.0], "whom he carries is where he is");
        sleeps(&mut world, RIDER, false);
        assert_eq!(moved(&mut world, 11.0), [11.0, 11.0]);
    }

    #[test]
    fn who_is_hidden_stays_behind_too() {
        let mut world = world();
        world.nodes[PASSENGER.index()].flags = 0x02;
        assert_eq!(moved(&mut world, 5.0), [5.0, 0.0]);
        world.nodes[PASSENGER.index()].flags = 0;
        assert_eq!(moved(&mut world, 5.0), [5.0, 5.0]);
    }

    #[test]
    fn what_hangs_on_the_display_always_comes_along() {
        let mut world = world();
        sleeps(&mut world, RIDER, true);
        world.activate(RIDER);
        assert_eq!(moved(&mut world, 5.0), [5.0, 5.0]);
        world.put_active_aside();
        assert_eq!(moved(&mut world, 9.0), [5.0, 5.0], "a menu has put it aside");
    }
}
