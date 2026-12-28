//! Music: parts that follow each other without a gap, forever, until other music takes over.
//!
//! There is only one music. The mixer always has the part that comes next, so whoever moves on is one part ahead.

use super::{Content, Sounds, SLOTS};
use crate::sound::playing::scaled;
use crate::voice::{SoundId, VoiceCommand, VoiceId, VoiceParams};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    pub sound: SoundId,
    /// A group of parts that is repeated begins here; `repeats` counts for it.
    pub group_begins: bool,
    pub group_ends: bool,
    /// How often the group is played again after the first time.
    pub repeats: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Group {
    begin: usize,
    repeats_left: u32,
}

/// Where in the parts it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Score {
    next: usize,
    group: Option<Group>,
}

fn group_at(parts: &[Part], place: usize) -> Option<Group> {
    parts[place].group_begins.then_some(Group { begin: place, repeats_left: parts[place].repeats })
}

impl Score {
    fn start(parts: &[Part]) -> Self {
        Self { next: 0, group: group_at(parts, 0) }
    }

    /// `next` has begun: finds the one after it.
    fn advance(&mut self, parts: &[Part]) {
        let again = self.group.filter(|g| parts[self.next].group_ends && g.repeats_left != 0);
        if let Some(group) = again {
            self.group = Some(Group { repeats_left: group.repeats_left - 1, ..group });
            self.next = group.begin;
            return;
        }
        self.group = self.group.filter(|g| g.repeats_left != 0);
        self.next = (self.next + 1) % parts.len();
        self.group = self.group.or_else(|| group_at(parts, self.next));
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Music {
    voice: VoiceId,
    piece: SoundId,
    score: Score,
    /// Takes over as soon as the old one is silent.
    pending: Option<SoundId>,
}

impl Sounds {
    fn parts(&self, piece: SoundId) -> &[Part] {
        let Content::Music(parts) = &self.bank.sounds[&piece].content else { unreachable!("only music has parts") };
        parts
    }

    /// `false`: no room.
    pub(super) fn start_music(&mut self, piece: SoundId, params: VoiceParams) -> bool {
        let Some(mut music) = self.music.take() else {
            if self.slots == SLOTS {
                return false;
            }
            self.slots += 1;
            let parts = self.parts(piece);
            let mut score = Score::start(parts);
            score.advance(parts);
            let (first, next) = (parts[0].sound, parts[score.next].sound);
            let voice = self.new_voice();
            self.commands.push(VoiceCommand::Start { voice, sound: first, params, priority: 0 });
            self.commands.push(VoiceCommand::Queue { voice, sound: next });
            self.music = Some(Music { voice, piece, score, pending: None });
            return true;
        };
        // While one change is on its way, no other is accepted.
        if music.piece != piece && music.pending.is_none() {
            let sound = self.parts(piece)[0].sound;
            music.score = Score::start(self.parts(piece));
            music.pending = Some(piece);
            self.commands.push(VoiceCommand::Change { voice: music.voice, sound });
        }
        self.music = Some(music);
        true
    }

    /// The part that was queued sounds: finds the one after it.
    pub(super) fn move_music_on(&mut self) {
        let Some(mut music) = self.music.take() else { return };
        music.piece = music.pending.take().unwrap_or(music.piece);
        let parts = self.parts(music.piece);
        music.score.advance(parts);
        let sound = parts[music.score.next].sound;
        self.commands.push(VoiceCommand::Queue { voice: music.voice, sound });
        self.music = Some(music);
    }

    pub(super) fn set_music(&mut self, params: VoiceParams) {
        let Some(music) = &self.music else { return };
        let params = VoiceParams { volume: scaled(self.bank.sounds[&music.piece].volume, params.volume), ..params };
        self.commands.push(VoiceCommand::Set { voice: music.voice, params });
    }

    pub(super) fn stop_music(&mut self) {
        if let Some(music) = self.music.take() {
            self.commands.push(VoiceCommand::Stop { voice: music.voice });
            self.slots -= 1;
        }
    }

    pub(super) fn music_voice(&self) -> Option<VoiceId> {
        self.music.as_ref().map(|m| m.voice)
    }
}
