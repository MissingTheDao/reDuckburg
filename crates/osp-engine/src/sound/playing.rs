//! What one event has started: a single sound, or one that decides which sound comes next.

use super::fixed::Dice;
use super::{Content, EventId, Sounds, Surroundings, MOST_SERIES, SLOTS};
use crate::voice::{Fixed, SoundId, VoiceCommand, VoiceId, VoiceParams};

/// Volumes multiply like this throughout the module, so full times full is a little less than full.
pub(super) fn scaled(a: u8, b: u8) -> u8 {
    ((u32::from(a) * u32::from(b)) >> 7) as u8
}

const NOTHING_YET: Last = Last { choice: Choice::NotYet, sound: None };

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Choice {
    NotYet,
    Silence,
    Sound(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Last {
    choice: Choice,
    /// The last one that was a sound, also if silence came after it.
    sound: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chance {
    pub sound: SoundId,
    pub chance: Fixed,
    /// May be chosen twice in a row.
    pub repeats: bool,
}

/// A random one of several sounds, or silence. All chances together make [`Fixed::ONE`].
#[derive(Clone, Debug, PartialEq)]
pub struct Random {
    silence: Fixed,
    silence_repeats: bool,
    chances: Vec<Chance>,
    /// Counts for the sound, whoever makes it.
    last: Last,
}

impl Random {
    /// All that can be chosen.
    pub fn sounds(&self) -> impl Iterator<Item = SoundId> + '_ {
        self.chances.iter().map(|c| c.sound)
    }

    /// # Panics
    /// Without a sound to choose.
    pub fn new(silence: Fixed, silence_repeats: bool, chances: Vec<Chance>) -> Self {
        assert!(!chances.is_empty(), "a random sound needs a choice");
        Self { silence, silence_repeats, chances, last: NOTHING_YET }
    }

    fn choose(&mut self, dice: &mut Dice) -> Option<SoundId> {
        let once_only = |i: &usize| !self.chances[*i].repeats;
        let not_again = self.last.sound.filter(once_only);
        let no_silence = self.last.choice == Choice::Silence && !self.silence_repeats;
        let mut number = dice.up_to(Fixed::ONE);
        let choice = if number < self.silence && !no_silence {
            Choice::Silence
        } else {
            number.0 -= self.silence.0;
            let mut chosen = None;
            for (i, c) in self.chances.iter().enumerate() {
                if number <= c.chance && not_again != Some(i) {
                    chosen = Some(i);
                    break;
                }
                number.0 -= c.chance.0;
            }
            // Past the end, because the number fell to the sound that may not come again: the first one, or nothing if that
            // is the one.
            let first_again = matches!(self.last.choice, Choice::Sound(0)) && !self.chances[0].repeats;
            match chosen {
                Some(i) => Choice::Sound(i),
                None if first_again => Choice::Silence,
                None => Choice::Sound(0),
            }
        };
        self.last.choice = choice;
        let Choice::Sound(i) = choice else { return None };
        self.last.sound = Some(i);
        Some(self.chances[i].sound)
    }
}

/// The sound is chosen by what the game answers, once when it starts.
#[derive(Clone, Debug, PartialEq)]
pub struct Switch {
    pub question: u32,
    /// Used when no case has the answer. It need not be a case either: then there is no sound.
    pub default: Option<i32>,
    pub cases: Vec<(i32, SoundId)>,
}

impl Switch {
    fn choose(&self, answer: i32) -> Option<SoundId> {
        let case = |value: i32| self.cases.iter().find(|c| c.0 == value).map(|c| c.1);
        case(answer).or_else(|| case(self.default?))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Player {
    Voice(VoiceId),
    /// A random sound or a switch: it stays with its choice, and has a volume of its own.
    Chosen { volume: u8, player: Box<Player> },
    /// One after the other. `tries` counts those that were to start: when one stays silent, the next try is the same one again,
    /// and as many as the silent ones are missing at the end.
    Series { sound: SoundId, place: usize, tries: usize, player: Box<Player> },
    /// See [`Sounds::music`].
    Music,
}

/// Who plays, for the questions of a switch, and how.
#[derive(Clone, Copy)]
pub(super) struct Order<'a> {
    pub around: &'a dyn Surroundings,
    pub source: super::Source,
    pub params: VoiceParams,
    pub priority: i32,
}

impl Order<'_> {
    fn quieter(self, volume: u8) -> Self {
        let params = VoiceParams { volume: scaled(volume, self.params.volume), ..self.params };
        Self { params, ..self }
    }
}

impl Sounds {
    /// `None`: nothing sounds, by choice of the sound or because there is no room.
    pub(super) fn start(&mut self, sound: SoundId, order: Order) -> Option<Player> {
        if self.slots == SLOTS {
            return None;
        }
        self.slots += 1;
        let player = self.start_in_slot(sound, order);
        self.slots -= usize::from(player.is_none());
        player
    }

    fn start_in_slot(&mut self, sound: SoundId, order: Order) -> Option<Player> {
        let stored = self.bank.sounds.get_mut(&sound).expect("a sound of the loaded banks");
        let volume = stored.volume;
        let chosen = match &mut stored.content {
            Content::Sample => {
                let id = self.new_voice();
                let Order { params, priority, .. } = order;
                self.commands.push(VoiceCommand::Start { voice: id, sound, params, priority });
                return Some(Player::Voice(id));
            }
            Content::Series(_) => {
                if self.series == MOST_SERIES {
                    return None;
                }
                self.series += 1;
                let player = self.start_series(sound, 0, 1, order);
                self.series -= usize::from(player.is_none());
                return player;
            }
            Content::Music(_) => {
                return self.start_music(sound, order.quieter(volume).params).then_some(Player::Music);
            }
            Content::Random(random) => random.choose(&mut self.dice),
            Content::Switch(switch) => switch.choose(order.around.answer(order.source, switch.question)),
        };
        let player = Box::new(self.start(chosen?, order.quieter(volume))?);
        Some(Player::Chosen { volume, player })
    }

    fn start_series(&mut self, sound: SoundId, place: usize, tries: usize, order: Order) -> Option<Player> {
        let player = Box::new(self.start(self.series_of(sound)[place], order)?);
        Some(Player::Series { sound, place, tries, player })
    }

    fn series_of(&self, sound: SoundId) -> &[SoundId] {
        let Content::Series(all) = &self.bank.sounds[&sound].content else { unreachable!("only series play one") };
        all
    }

    /// `false` when it is over.
    pub(super) fn refresh(&mut self, player: &mut Player, order: Order) -> bool {
        let goes_on = self.refresh_in_slot(player, order);
        self.slots -= usize::from(!goes_on);
        goes_on
    }

    fn refresh_in_slot(&mut self, player: &mut Player, order: Order) -> bool {
        match player {
            Player::Voice(id) => {
                if self.over.contains(id) {
                    return false;
                }
                self.commands.push(VoiceCommand::Set { voice: *id, params: order.params });
                true
            }
            Player::Chosen { volume, player } => self.refresh(player, order.quieter(*volume)),
            Player::Series { sound, place, tries, player: current } => {
                if self.refresh(current, order) {
                    return true;
                }
                let mut tries = *tries + 1..=self.series_of(*sound).len();
                let next = tries.find_map(|tries| self.start_series(*sound, *place + 1, tries, order));
                self.series -= usize::from(next.is_none());
                next.map(|next| *player = next).is_some()
            }
            Player::Music => {
                self.set_music(order.params);
                true
            }
        }
    }

    pub(super) fn stop(&mut self, player: Player) {
        self.slots -= 1;
        match player {
            Player::Voice(id) => self.commands.push(VoiceCommand::Stop { voice: id }),
            Player::Chosen { player, .. } => self.stop(*player),
            Player::Series { player, .. } => {
                self.series -= 1;
                self.stop(*player);
            }
            Player::Music => self.stop_music(),
        }
    }

    /// The voice that sounds now.
    pub(super) fn voice_of(&self, player: &Player) -> Option<VoiceId> {
        match player {
            Player::Voice(id) => Some(*id),
            Player::Chosen { player, .. } | Player::Series { player, .. } => self.voice_of(player),
            Player::Music => self.music_voice(),
        }
    }

    pub(super) fn new_voice(&mut self) -> VoiceId {
        self.voices += 1;
        VoiceId(self.voices)
    }
}

/// One event that sounds.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Playing {
    pub source: super::Source,
    pub event: EventId,
    pub priority: i32,
    pub player: Player,
}
