//! What a kept game holds of the world, as the bytes that the original writes, in its order.
//!
//! The original keeps a list of values to be saved, and writes it from the last one noted to the first: the energy of the
//! actor that takes it along from level to level, then the marked variables of the actors that all levels share.

use crate::ai::mind::{Adjustment, Stick};
use crate::ai::variables::Variable;
use crate::parts::Occasion;
use crate::random::Random;
use crate::scene::SceneNode;
use crate::session::{Departure, Destination, Session};
use crate::sound::{Dice, Slider};
use crate::steps::Game;
use crate::transform::Transform;
use crate::world::{custom, Actor, Content, World};
use osp_image::Id;

/// Bit of [`crate::ai::variables::Slot::saved`]: belongs to the game, not to the level.
const OF_THE_GAME: u16 = 0x80;

/// What goes along when the player changes the level; see [`World::leave`].
///
/// Everything else stays behind, as in the original: places, figures, effects and what trembles, sounds that play, the
/// clock, which controls are held, and all variables of scripts that are not marked for kept games. The caller itself
/// keeps what it made for the world: the keys chosen for the controls, the language, and the length of a picture.
#[derive(Clone, Debug)]
pub struct Passage {
    pub to: Option<Destination>,
    /// With `underway`: what was reached. The settings, the kept games and the two notes are in here too.
    pub session: Session,
    /// The numbers are drawn once, when the program starts, and every channel goes on where it was.
    pub random: Random,
    /// The same for what sounds and effects draw from.
    pub dice: Dice,
    /// Effects and music.
    pub volumes: [u8; 2],
    pub stick: Adjustment,
    /// How the player held the stick when a script last looked. A level that begins finds it like that until one looks again: Donald
    /// starts to run a little differently after a level that was left with the stick pushed.
    pub held: Stick,
    /// The same for what keys made of it, see [`crate::ai::Steering::smoothed`]: whoever still holds them goes on as before, not from rest.
    pub smoothed: [f32; 2],
}

/// One value: the actor and which of its values.
#[derive(Clone, Copy)]
struct Place {
    actor: Id<Actor>,
    what: What,
}

#[derive(Clone, Copy)]
enum What {
    Energy(usize),
    Variable { index: usize, item: Option<usize> },
}

impl World {
    /// What was reached in the whole game.
    pub fn progress(&self) -> Vec<u8> {
        self.places_of_progress().into_iter().flat_map(|p| self.bytes_of(p)).collect()
    }

    /// Puts everything back that [`Self::progress`] gave. Bytes of another length are not of this game: nothing changes.
    pub fn restore_progress(&mut self, bytes: &[u8]) -> bool {
        let places = self.places_of_progress();
        let sizes: Vec<_> = places.iter().map(|p| self.bytes_of(*p).len()).collect();
        if sizes.iter().sum::<usize>() != bytes.len() {
            return false;
        }
        let mut rest = bytes;
        for (place, size) in places.into_iter().zip(sizes) {
            let (now, after) = rest.split_at(size);
            self.put_back(place, now);
            rest = after;
        }
        true
    }

    /// Who of the level is gone for good, one bit each. The original writes this when a level is left, but reads it
    /// with the list for the whole game, so nobody stays away by it.
    pub fn switched_off(&self) -> Vec<u8> {
        let is_off = |actor: &Id<Actor>| {
            let standard = self.actors[actor.index()].standard.as_ref();
            standard.is_some_and(|s| s.flags & crate::world::Standard::SWITCHED_OFF != 0)
        };
        let byte = |eight: &[Id<Actor>]| eight.iter().zip(0..).fold(0, |all, (a, i)| all | u8::from(is_off(a)) << i);
        self.kept.alternating.chunks(8).map(byte).collect()
    }

    /// What was reached goes with the player: to the next level, or into a kept game.
    pub fn note_progress(&mut self) {
        let (whole, switched_off) = (self.progress(), self.switched_off());
        self.session.underway.whole = Some(whole);
        let level = self.session.level.clone();
        self.session.underway.note_level(&level, switched_off);
    }

    /// A level that begins finds what was reached. Without anything, all stays as the level says,
    /// and the answer is no.
    pub fn go_on(&mut self) -> bool {
        self.session.underway.whole.clone().is_some_and(|whole| self.restore_progress(&whole))
    }

    /// The level is to be left after this step, for another one: with what was reached, or with what a kept game brought.
    pub fn wish_to_leave(&mut self, to: Destination, keeps_progress: bool) {
        if std::mem::take(&mut self.session.begins_anew) {
            self.forget_everything();
        }
        self.session.departure = Some(Departure { to, keeps_progress });
        // The last wish counts, see `World::end_after_step`.
        self.play.begins_again = false;
    }

    /// The player leaves this level. The world is of no use after that and can be dropped before the next one is read.
    ///
    /// The whole change of levels, for whoever runs the engine:
    /// 1. When a step is over and `session.departure` is there, no further step: call this.
    /// 2. Where to is in [`Passage::to`]. `None`: the caller itself changed the level, and says where to.
    /// 3. Read the next level with [`Passage::random`], and give its sounds [`Passage::dice`].
    /// 4. Set it up on [`Occasion::LevelStart`].
    /// 5. Call [`World::arrive`] on it, before the devices are looked at, its music begins and it makes a step.
    /// 6. The first step runs with the clock as it is then. The number of the step and the clock go on after each step, and
    ///    before its picture.
    pub fn leave(&mut self) -> Passage {
        let departure = self.session.departure.take();
        // A game that was just loaded is already in `underway`, and this level has nothing to add to it.
        if departure.as_ref().is_none_or(|d| d.keeps_progress) {
            self.note_progress();
        }
        Passage {
            to: departure.map(|d| d.to),
            session: std::mem::take(&mut self.session),
            random: self.random.clone(),
            dice: self.sound.dice,
            volumes: [Slider::Effects, Slider::Music].map(|slider| self.sound.slider(slider)),
            stick: self.minds.steering.adjustment(),
            held: self.minds.stick,
            smoothed: self.minds.steering.smoothed,
        }
    }

    /// The player comes into this level, which was set up on [`Occasion::LevelStart`]: see [`World::leave`] for the order.
    /// `level` is its name as the data has it, `origin` the place of the scene's root. The first level of all is begun with
    /// a [`Passage`] too, one that the caller makes. The length of a picture has to be known: the clock begins here.
    ///
    /// With what was reached every actor starts once more, as in the original: that draws random numbers.
    pub fn arrive(&mut self, passage: Passage, level: &[u8], origin: Id<Transform>, game: &mut impl Game) {
        self.begin_first_step();
        self.session = passage.session;
        self.session.level = level.to_vec();
        self.minds.steering.adjust(passage.stick);
        self.minds.stick = passage.held;
        self.minds.steering.smoothed = passage.smoothed;
        for (slider, volume) in [Slider::Effects, Slider::Music].into_iter().zip(passage.volumes) {
            self.with_sound(|sound, world| sound.set_slider(slider, volume, world));
        }
        if self.session.underway.is_empty() {
            return;
        }
        self.go_on();
        for root in [self.loose, self.asleep] {
            self.start_tree(root.expect("a root"), origin, Occasion::Moved, game);
        }
        for model in self.models.clone() {
            self.start_model(model, Occasion::Moved);
        }
    }

    /// Everybody thinks as at the very beginning, for a new game.
    pub fn forget_everything(&mut self) {
        let mut nodes: Vec<Id<SceneNode>> = [self.loose, self.asleep].into_iter().flatten().collect();
        while let Some(node) = nodes.pop() {
            // Who hangs below an actor is left out.
            if let Content::Actor(actor) = self.nodes[node.index()].content {
                self.begin_mind(actor, 0);
            } else {
                nodes.extend(self.children(node));
            }
        }
    }

    fn places_of_progress(&self) -> Vec<Place> {
        let actors = || (0..self.actors.len() as u32).map(Id::<Actor>::new);
        let takes_energy =
            |a: &Id<Actor>| self.actors[a.index()].standard.as_ref().is_some_and(|s| s.custom & custom::CAREFUL != 0);
        let energy = actors().filter(takes_energy);
        let mut all: Vec<Place> =
            energy.flat_map(|actor| [2, 1, 0].map(|i| Place { actor, what: What::Energy(i) })).collect();
        for actor in actors() {
            let Some(mind) = self.actors[actor.index()].brain.as_ref().and_then(|b| b.mind.as_deref()) else {
                continue;
            };
            let slots = &self.minds.models[mind.model.index()].slots;
            for (index, _) in slots.iter().enumerate().rev().filter(|(_, s)| s.saved & OF_THE_GAME != 0) {
                match mind.variables.get(index) {
                    Some(Variable::Array(items)) => all.extend(
                        (0..items.len()).rev().map(|i| Place { actor, what: What::Variable { index, item: Some(i) } }),
                    ),
                    Some(_) => all.push(Place { actor, what: What::Variable { index, item: None } }),
                    None => {}
                }
            }
        }
        all
    }

    fn bytes_of(&self, place: Place) -> Vec<u8> {
        let actor = &self.actors[place.actor.index()];
        match place.what {
            What::Energy(i) => {
                let standard = actor.standard.as_ref().expect("a standard part");
                vec![[standard.energy[0], standard.energy[1], standard.energy_too][i]]
            }
            What::Variable { index, item } => {
                let mind = actor.brain.as_ref().and_then(|b| b.mind.as_deref()).expect("a mind");
                match (&mind.variables[index], item) {
                    (Variable::Array(items), Some(i)) => items[i].bytes(),
                    (variable, _) => variable.bytes(),
                }
            }
        }
    }

    fn put_back(&mut self, place: Place, bytes: &[u8]) {
        let actor = &mut self.actors[place.actor.index()];
        match place.what {
            What::Energy(i) => {
                let standard = actor.standard.as_mut().expect("a standard part");
                match i {
                    2 => standard.energy_too = bytes[0],
                    _ => standard.energy[i] = bytes[0],
                }
            }
            What::Variable { index, item } => {
                let mind = actor.brain.as_mut().and_then(|b| b.mind.as_deref_mut()).expect("a mind");
                match (&mut mind.variables[index], item) {
                    (Variable::Array(items), Some(i)) => items[i].set_bytes(bytes),
                    (variable, _) => variable.set_bytes(bytes),
                }
            }
        }
    }
}
