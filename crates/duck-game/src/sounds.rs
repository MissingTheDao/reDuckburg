//! Brings the sounds of a level from the banks of the disc: what its events lead to, and nothing else.

use crate::level_start::StartError;
use duck_formats::sound::bank::{Action, Bank as File, Content as Stored, Reference, SampleData, Series, Sound as Record};
use duck_formats::sound::stream::{samples, wav, Apm, Pcm};
use duck_seam::Sound;
use osp_engine::sound::{self, Bank, Chance, Event, EventId, Part, Random, Switch};
use osp_engine::voice::{Fixed, SoundId};
use std::collections::btree_map::{BTreeMap, Entry};
use std::collections::BTreeSet;

/// All that sounds in a level.
#[derive(Default)]
pub struct LevelSounds {
    pub bank: Bank,
    /// The samples, decoded.
    pub samples: Vec<(SoundId, Sound)>,
    /// Files that the banks name and the disc does not have. Their sounds are silent.
    pub missing: Vec<String>,
    /// Those that are other ones in another language.
    pub spoken: Vec<SoundId>,
}

/// From here on it is no bank: the authors left the event empty, or it never got into one. The game is silent there.
const NO_BANK: u32 = 0xfffe;

pub(crate) fn bank_file(bank: u32) -> String {
    format!("World/Sound/Bnk_{bank}.bnm")
}

fn number(r: Reference) -> u32 {
    u32::from(r.bank) << 16 | u32::from(r.index)
}

fn sound_id(r: Reference) -> SoundId {
    SoundId(number(r))
}

/// The banks needed so far, with their files' content.
struct Banks<R> {
    read: R,
    open: BTreeMap<u16, (File, Vec<u8>)>,
}

impl<R: FnMut(&str) -> Result<Vec<u8>, String>> Banks<R> {
    fn get(&mut self, bank: u16) -> Result<&(File, Vec<u8>), StartError> {
        Ok(match self.open.entry(bank) {
            Entry::Occupied(known) => known.into_mut(),
            Entry::Vacant(place) => {
                let data = (self.read)(&bank_file(bank.into())).map_err(StartError::File)?;
                let file = File::parse(&data).map_err(|why| StartError::Content(bank_file(bank.into()), why))?;
                place.insert((file, data))
            }
        })
    }

    fn event(&mut self, r: Reference) -> Result<Action, StartError> {
        let event = self.get(r.bank)?.0.events.get(usize::from(r.index));
        event.map(|e| e.action).ok_or_else(|| StartError::File(format!("no sound event {r}")))
    }

    fn sound(&mut self, r: Reference) -> Result<(&Record, &[u8]), StartError> {
        let (file, data) = self.get(r.bank)?;
        let sound = file.sounds.get(usize::from(r.index)).ok_or_else(|| StartError::File(format!("no sound {r}")))?;
        Ok((sound, data))
    }

    /// A stream lies beside the banks, or with the speech of one language.
    fn stream(&mut self, name: &str, language: &str) -> Option<(String, Vec<u8>)> {
        let paths = [format!("World/Sound/{name}"), format!("{}{name}", speech_folder(language))];
        paths.into_iter().find_map(|path| (self.read)(&path).ok().map(|data| (path, data)))
    }
}

fn speech_folder(language: &str) -> String {
    format!("World/Sound/{language}/")
}

/// What a sound is for the engine, and the sounds it leads to. `None`: a kind that no bank of the game has.
fn content(stored: &Stored) -> Option<(sound::Content, Vec<Reference>)> {
    Some(match stored {
        Stored::Sample(_) => (sound::Content::Sample, vec![]),
        Stored::Random { silence, silence_repeats, choices } => {
            let chance = |c: &duck_formats::sound::bank::Choice| Chance {
                sound: sound_id(c.sound),
                chance: Fixed(c.chance as i32),
                repeats: c.repeats,
            };
            if choices.is_empty() {
                return None;
            }
            let random = Random::new(Fixed(*silence as i32), *silence_repeats, choices.iter().map(chance).collect());
            (sound::Content::Random(random), choices.iter().map(|c| c.sound).collect())
        }
        Stored::Switch { question, default, cases } => {
            let switch = Switch {
                question: *question,
                default: (*default != -1).then_some(*default),
                cases: cases.iter().map(|(value, sound)| (*value, sound_id(*sound))).collect(),
            };
            (sound::Content::Switch(switch), cases.iter().map(|c| c.1).collect())
        }
        Stored::Series(Series { sounds, repeat: (0, 0, 0), endless: false }) if !sounds.is_empty() => {
            (sound::Content::Series(sounds.iter().copied().map(sound_id).collect()), sounds.clone())
        }
        Stored::Sequence { rounds: 0, again_from: 0, steps } if !steps.is_empty() => {
            let part = |s: &duck_formats::sound::bank::SequenceStep| Part {
                sound: sound_id(s.sound),
                group_begins: s.group_begins,
                group_ends: s.group_ends,
                repeats: s.repeats,
            };
            (sound::Content::Music(steps.iter().map(part).collect()), steps.iter().map(|s| s.sound).collect())
        }
        Stored::Series(_) | Stored::Sequence { .. } => return None,
    })
}

/// Everything that the events lead to. `read` gives a file by its path below the game's data folder, without regard to upper and
/// lower case; `language` is the folder with the speech.
pub fn load(
    events: &[EventId],
    language: &str,
    read: impl FnMut(&str) -> Result<Vec<u8>, String>,
) -> Result<LevelSounds, StartError> {
    let mut banks = Banks { read, open: BTreeMap::new() };
    let mut all = LevelSounds::default();
    let mut sounds: Vec<Reference> = vec![];
    for event in events.iter().map(|e| e.0).filter(|e| e >> 16 < NO_BANK).collect::<BTreeSet<_>>() {
        let action = match banks.event(event.into())? {
            Action::Play(sound) => {
                sounds.push(sound);
                Event::Play(sound_id(sound))
            }
            Action::Stop(other) => Event::Stop(EventId(number(other))),
            Action::StopAll => Event::StopAll,
        };
        all.bank.events.insert(EventId(event), action);
    }

    while let Some(r) = sounds.pop() {
        if all.bank.sounds.contains_key(&sound_id(r)) {
            continue;
        }
        let (record, _) = banks.sound(r)?;
        let volume = record.volume;
        let (content, more) = content(&record.content).ok_or_else(|| StartError::File(format!("sound {r} is of an unknown kind")))?;
        sounds.extend(more);
        all.bank.sounds.insert(sound_id(r), sound::Stored { volume, content });
    }

    let mut ids: Vec<SoundId> = all.bank.sounds.keys().copied().collect();
    ids.sort_by_key(|id| id.0);
    for id in ids {
        let r = Reference::from(id.0);
        let (record, data) = banks.sound(r)?;
        let Stored::Sample(sample) = &record.content else { continue };
        let volume = record.volume;
        let repeat = sample.repeat.as_ref().map(|r| r.start as usize..r.end as usize);
        let name = sample.name.clone();
        let stored = Pcm { rate: sample.rate, channels: sample.channels, samples: vec![0; sample.channels.into()] };
        let streamed = !matches!(sample.data, SampleData::Bank(_) | SampleData::BankApm(_));
        let failed = |path: String| move |why| StartError::Content(path, why);
        let pcm = match &sample.data {
            SampleData::Bank(place) => Pcm { samples: samples(&data[place.clone()]), ..stored },
            SampleData::BankApm(place) => Apm::parse(&data[place.clone()]).map_err(failed(bank_file(r.bank.into())))?.decode(),
            kind => {
                let is_wav = *kind == SampleData::WavFile;
                let stream = banks.stream(&name, language);
                if stream.as_ref().is_none_or(|(path, _)| path.starts_with(&speech_folder(language))) {
                    all.spoken.push(id);
                }
                match stream {
                    Some((path, data)) if is_wav => wav(&data).map_err(failed(path))?,
                    Some((path, data)) => Apm::parse(&data).map_err(failed(path))?.decode(),
                    None => {
                        all.missing.push(name);
                        stored
                    }
                }
            }
        };
        let sound = Sound {
            channels: pcm.channels as u8,
            rate: pcm.rate,
            samples: pcm.samples,
            repeat,
            volume,
            streamed,
            spoken: all.spoken.contains(&id),
        };
        all.samples.push((id, sound));
    }
    Ok(all)
}

impl LevelSounds {
    /// Adds a sound of ours to those that the level's events lead to: one that lies in a bank as it is. The game does not know that it is there. Without it
    /// nothing is missing but a sound.
    pub fn add(&mut self, id: SoundId, read: impl FnMut(&str) -> Result<Vec<u8>, String>) {
        if self.samples.iter().any(|(known, _)| *known == id) {
            return;
        }
        let mut banks = Banks { read, open: BTreeMap::new() };
        let Ok((Record { volume, content: Stored::Sample(sample), .. }, data)) = banks.sound(Reference::from(id.0)) else { return };
        let SampleData::Bank(place) = &sample.data else { return };
        let repeat = sample.repeat.as_ref().map(|r| r.start as usize..r.end as usize);
        let sound = Sound { channels: sample.channels as u8, rate: sample.rate, samples: samples(&data[place.clone()]), repeat, volume: *volume, streamed: false, spoken: false };
        self.samples.push((id, sound));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_no_bank_has_is_refused() {
        let one = Reference { bank: 1, index: 0 };
        let series = |repeat, endless| Stored::Series(Series { sounds: vec![one], repeat, endless });
        assert!(content(&series((0, 0, 0), false)).is_some());
        assert!(content(&series((0, 1, 2), false)).is_none());
        assert!(content(&series((0, 0, 0), true)).is_none());
        let music = |rounds| Stored::Sequence { rounds, again_from: 0, steps: vec![] };
        assert!(content(&music(0)).is_none(), "without a part");
        assert!(content(&music(2)).is_none());
    }
}
