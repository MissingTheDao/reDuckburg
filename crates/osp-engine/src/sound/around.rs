//! What the sounds ask the world.

use super::{Emitter, EventId, Sounds, Source, Surroundings};
use crate::dynamics::does;
use crate::dynamics::response::touched;
use crate::math::{Vec3, Wide};
use crate::scene::SceneNode;
use crate::transform::Transform;
use crate::figure::SoundRequest;
use crate::voice::{Fixed, Listener, VoiceReport};
use crate::world::{Actor, World};
use osp_image::Id;

/// The only question a switch asks: the ground, wall or ceiling that the actor walks, climbs or hangs on.
const SURFACE: u32 = 1;

fn fixed(v: Vec3) -> [Fixed; 3] {
    v.map(Fixed::from_f32)
}

/// The axis that points to the right of the ears.
fn side(ears: &Transform, place: &Transform) -> [Fixed; 3] {
    let [x, y, z] = ears.rotation[1].map(Wide::from);
    std::array::from_fn(|i| {
        let [along_x, along_y, along_z] = place.rotation.map(|axis| Wide::from(axis[i]));
        Fixed(((z * along_z + (y * along_y + x * along_x)) * 65536.0) as i32)
    })
}

impl World {
    /// The sounds, with the world they ask about.
    pub(crate) fn with_sound(&mut self, act: impl FnOnce(&mut Sounds, &Self)) {
        let mut sound = std::mem::take(&mut self.sound);
        act(&mut sound, self);
        self.sound = sound;
    }

    /// The first thing of a step: all that sounds follows its actor. `report` is the mixer's since the last step.
    pub fn step_sound(&mut self, report: &VoiceReport) {
        self.with_sound(|sound, world| sound.step(report, world));
    }

    /// Carries out what was asked for since the last time.
    pub fn ask_sounds(&mut self) {
        let requests = std::mem::take(&mut self.sounds);
        self.with_sound(|sound, world| {
            for request in requests {
                match request {
                    SoundRequest::Start { source, sound: event } => {
                        sound.ask(source, EventId(event), world);
                    }
                    SoundRequest::StopAll { node } => sound.stop_source(Source::actor(node)),
                    SoundRequest::StopKind(kind) => sound.stop_kind(kind),
                }
            }
        });
    }

    fn actor(&self, node: Id<SceneNode>) -> &Actor {
        &self.actors[self.actor_id(node).index()]
    }

    fn sound_place(&self, node: Id<SceneNode>) -> &Transform {
        let place = self.nodes[node.index()].to_world.expect("an actor's place");
        &self.transforms[place.index()]
    }

    fn sector_of(&self, node: Id<SceneNode>) -> Option<Id<SceneNode>> {
        self.actor(node).whereabouts.as_ref()?.sector
    }

    /// The camera that hears, if the level has one.
    fn listening(&self) -> Option<Id<SceneNode>> {
        self.cameras.iter().copied().find(|camera| self.actor(*camera).ears.is_some())
    }

    fn is_heard(&self, node: Id<SceneNode>) -> bool {
        if self.play.hero == Some(node) {
            return true;
        }
        let Some(here) = self.listening().and_then(|camera| self.sector_of(camera)) else { return true };
        let there = self.sector_of(node);
        let hears = &self.sector(here).hears;
        there == Some(here) || hears.iter().find(|(sector, _)| Some(*sector) == there).is_none_or(|(_, heard)| *heard)
    }
}

impl Surroundings for World {
    fn listener(&self) -> Listener {
        let ears = self.listening().and_then(|camera| {
            let turn = self.actor(camera).ears.as_ref()?.turn?;
            Some((self.as_shown(camera, *self.sound_place(camera), 1.0), &self.transforms[turn.index()]))
        });
        let Some((place, turn)) = ears else {
            return Listener { pos: [Fixed(0); 3], side: [Fixed::ONE, Fixed(0), Fixed(0)] };
        };
        Listener { pos: fixed(place.position), side: side(turn, &place) }
    }

    fn emitter(&self, node: Id<SceneNode>) -> Emitter {
        let range = self.actor(node).sound_range.as_ref().map(|range| range.map(Fixed));
        Emitter { pos: fixed(self.sound_place(node).position), range, is_heard: self.is_heard(node) }
    }

    fn answer(&self, source: Source, question: u32) -> i32 {
        let surface = || {
            let node = source.node.filter(|_| question == SURFACE)?;
            let body = self.actor(node).mechanics.as_ref()?.body.as_ref()?;
            let (does, report) = (body.basic.does, body.report.as_ref()?);
            let touch = if does & does::HANG != 0 && report.kinds & touched::CEILING != 0 {
                &report.ceiling
            } else if does & does::CLIMB != 0 && report.kinds & touched::WALL != 0 {
                &report.wall
            } else if report.kinds & touched::FLOOR != 0 {
                &report.floor
            } else {
                return None;
            };
            Some(self.materials[touch.other?.index()].sound as i32)
        };
        surface().unwrap_or(0)
    }
}
