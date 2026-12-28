//! From an event of the level to commands for the mixer.
//!
//! Scripts, animations and doors ask for events by number. An event starts a sound or stops what another event has started. A
//! sound is a sample, or it decides which of several comes ([`playing`]), or it is music ([`music`]). In every step all that
//! sounds gets its new place and volume. What the world has to say about places is asked through [`Surroundings`].

mod around;
pub mod fixed;
mod music;
mod playing;

pub use fixed::Dice;
pub use music::Part;
pub use playing::{Chance, Random, Switch};

use crate::scene::SceneNode;
use crate::voice::{Fixed, Listener, Place, SoundId, VoiceCommand, VoiceId, VoiceParams, VoiceReport};
use music::Music;
use osp_image::Id;
use playing::{Order, Player, Playing};
use std::collections::HashMap;

/// Everything that plays takes one, a sound that chooses another takes one more, and so does the music. Without a free one a
/// sound does not start.
const SLOTS: usize = 64;
/// Series at once.
const MOST_SERIES: usize = 10;
const FULL: u8 = 127;
const MIDDLE: u8 = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EventId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Play(SoundId),
    /// Ends what this event has started for the same source.
    Stop(EventId),
    /// Ends everything of the source.
    StopAll,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    Sample,
    Random(Random),
    Switch(Switch),
    /// One after the other.
    Series(Vec<SoundId>),
    /// Parts without a gap, over and over.
    Music(Vec<Part>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stored {
    /// Of all but samples: theirs is a matter of the mixer.
    pub volume: u8,
    pub content: Content,
}

/// Events and sounds of the loaded banks. Every number in them leads to something that is there.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bank {
    pub events: HashMap<EventId, Event>,
    pub sounds: HashMap<SoundId, Stored>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Actor,
    Music,
    /// Stays when the sounds of all actors are stopped. Heard as loud as they are.
    Lasting,
}

/// Who makes a sound. Without a node it comes from nowhere: heard in full in the middle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Source {
    pub kind: Kind,
    pub node: Option<Id<SceneNode>>,
}

impl Source {
    pub const MUSIC: Self = Self { kind: Kind::Music, node: None };

    pub fn actor(node: Id<SceneNode>) -> Self {
        Self { kind: Kind::Actor, node: Some(node) }
    }
}

/// The two volumes the player can set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slider {
    Effects,
    Music,
}

impl Kind {
    fn slider(self) -> Slider {
        if self == Self::Music { Slider::Music } else { Slider::Effects }
    }
}

/// Where an actor is, for its sounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Emitter {
    pub pos: [Fixed; 3],
    /// Near and far distance, if the level gives the actor its own.
    pub range: Option<[Fixed; 2]>,
    /// Whether the listener's room lets it be heard.
    pub is_heard: bool,
}

/// What the sounds have to know of the world.
pub trait Surroundings {
    fn listener(&self) -> Listener;
    fn emitter(&self, node: Id<SceneNode>) -> Emitter;
    /// Answers the question of a [`Switch`].
    fn answer(&self, source: Source, question: u32) -> i32;
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sounds {
    bank: Bank,
    playing: Vec<Playing>,
    music: Option<Music>,
    /// Effects and music.
    sliders: [u8; 2],
    pub(crate) dice: Dice,
    /// Taken ones, of [`SLOTS`].
    slots: usize,
    series: usize,
    /// Number of the last voice.
    voices: u32,
    /// Ended by themselves, as the mixer said before this step.
    over: Vec<VoiceId>,
    commands: Vec<VoiceCommand>,
}

impl Default for Sounds {
    /// Without a bank it is silent.
    fn default() -> Self {
        Self::new(Bank::default(), Dice(1))
    }
}

impl Sounds {
    pub fn new(bank: Bank, dice: Dice) -> Self {
        Self {
            bank,
            playing: vec![],
            music: None,
            sliders: [FULL; 2],
            dice,
            slots: 0,
            series: 0,
            voices: 0,
            over: vec![],
            commands: vec![],
        }
    }

    /// What the mixer has to do since the last call.
    pub fn take_commands(&mut self) -> Vec<VoiceCommand> {
        std::mem::take(&mut self.commands)
    }

    fn params(&self, source: Source, around: &dyn Surroundings) -> VoiceParams {
        let volume = self.sliders[source.kind.slider() as usize];
        let flat = VoiceParams { pitch: Fixed::ONE, volume, place: Place::Flat { pan: MIDDLE }, range: None };
        let Some(node) = source.node else { return flat };
        let Emitter { pos, range, is_heard } = around.emitter(node);
        if !is_heard {
            return VoiceParams { volume: 0, ..flat };
        }
        VoiceParams { place: Place::World { pos }, range, ..flat }
    }

    /// `false` if the event does not exist, or should sound but does not.
    pub fn ask(&mut self, source: Source, event: EventId, around: &dyn Surroundings) -> bool {
        let Some(action) = self.bank.events.get(&event).copied() else { return false };
        match action {
            Event::Play(sound) => return self.play(source, event, sound, around),
            Event::Stop(event) => self.stop_where(|p| (p.source, p.event) == (source, event)),
            Event::StopAll => self.stop_source(source),
        }
        true
    }

    fn play(&mut self, source: Source, event: EventId, sound: SoundId, around: &dyn Surroundings) -> bool {
        const PRIORITY: i32 = 0;
        let order = Order { around, source, params: self.params(source, around), priority: PRIORITY };
        let Some(player) = self.start(sound, order) else { return false };
        if player == Player::Music {
            // The music belongs to who asked last.
            let before = self.playing.len();
            self.playing.retain(|p| p.player != Player::Music);
            self.slots -= before - self.playing.len();
        }
        let first = self.playing.iter().position(|p| p.source == source);
        let place = first.map_or(self.playing.len(), |first| first + 1);
        self.playing.insert(place, Playing { source, event, priority: PRIORITY, player });
        true
    }

    fn stop_where(&mut self, which: impl Fn(&Playing) -> bool) {
        let (stopped, playing) = std::mem::take(&mut self.playing).into_iter().partition(which);
        self.playing = playing;
        let stopped: Vec<Playing> = stopped;
        stopped.into_iter().for_each(|p| self.stop(p.player));
    }

    pub fn plays_music(&self) -> bool {
        self.music.is_some()
    }

    /// Ends all sounds of one source.
    pub fn stop_source(&mut self, source: Source) {
        self.stop_where(|p| p.source == source);
    }

    /// Ends the sounds of all sources of a kind.
    pub fn stop_kind(&mut self, kind: Kind) {
        self.stop_where(|p| p.source.kind == kind);
    }

    pub fn stop_everything(&mut self) {
        self.stop_where(|_| true);
    }

    /// Once per step: `report` is the mixer's since the last one.
    pub fn step(&mut self, report: &VoiceReport, around: &dyn Surroundings) {
        self.over = report.ended.clone();
        for voice in &report.moved_on {
            if self.voice_of(&Player::Music) == Some(*voice) {
                self.move_music_on();
            }
        }
        self.commands.push(VoiceCommand::Listener(around.listener()));
        self.refresh_where(around, |_| true);
        self.over.clear();
    }

    fn refresh_where(&mut self, around: &dyn Surroundings, which: impl Fn(&Playing) -> bool) {
        let mut playing = std::mem::take(&mut self.playing);
        playing.retain_mut(|p| {
            if !which(p) {
                return true;
            }
            let order = Order { around, source: p.source, params: self.params(p.source, around), priority: p.priority };
            self.refresh(&mut p.player, order)
        });
        self.playing = playing;
    }

    /// 0 to 127.
    pub fn set_slider(&mut self, slider: Slider, volume: u8, around: &dyn Surroundings) {
        self.sliders[slider as usize] = volume.min(FULL);
        self.refresh_where(around, |p| p.source.kind.slider() == slider);
    }

    pub fn slider(&self, slider: Slider) -> u8 {
        self.sliders[slider as usize]
    }

    /// The voices that sound now.
    fn voices(&self) -> impl Iterator<Item = VoiceId> + '_ {
        self.playing.iter().filter_map(|p| self.voice_of(&p.player))
    }

    /// Holds all that sounds now. What starts later is heard.
    pub fn pause(&mut self) {
        let held: Vec<_> = self.voices().map(|voice| VoiceCommand::Pause { voice }).collect();
        self.commands.extend(held);
    }

    /// Lets everything go, however often it was held.
    pub fn resume(&mut self) {
        let held: Vec<_> = self.voices().map(|voice| VoiceCommand::Resume { voice }).collect();
        self.commands.extend(held);
    }
}
