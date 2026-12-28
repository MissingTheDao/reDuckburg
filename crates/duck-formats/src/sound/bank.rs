//! `Bnk_<number>.bnm`: sound events, sounds, and the samples of the short ones.
//!
//! The header has 11 numbers: 0, place and count of the events, place and count of the sounds, and
//! the borders of the data that follows: lists, MPEG data, a second kind, plain samples, ADPCM
//! data, end. Only lists and plain samples occur, and ADPCM data in some banks of the US edition. Events have 32 bytes,
//! sounds 92.

use crate::bytes::{Error, Reader, Result};
use std::fmt;
use std::ops::Range;

const HEADER: usize = 11 * 4;
const EVENT: usize = 32;
const SOUND: usize = 92;

/// How events and sounds are referred to: by bank and by place in the bank.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Reference {
    pub bank: u16,
    pub index: u16,
}

impl From<u32> for Reference {
    fn from(n: u32) -> Self {
        Self { bank: (n >> 16) as u16, index: n as u16 }
    }
}

impl fmt::Display for Reference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.bank, self.index)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Play(Reference),
    /// Ends what the other event has started on the same object.
    Stop(Reference),
    /// Ends everything on the object.
    StopAll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Event {
    /// The number in the sound designers' tool, not used for reference.
    pub id: u32,
    pub action: Action,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sound {
    /// The number in the sound designers' tool, not used for reference.
    pub id: u32,
    /// Full volume is 127.
    pub volume: u8,
    pub content: Content,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    Sample(Sample),
    /// One sound after the other, some of them repeated.
    Series(Series),
    /// The sound is chosen by a value that the game is asked for.
    Switch {
        /// Which value the game is asked for.
        question: u32,
        /// Used when the value is not in the list; -1 for none. It need not be in the list either:
        /// then there is no sound.
        default: i32,
        cases: Vec<(i32, Reference)>,
    },
    /// A random one of the sounds. All chances are out of 65536.
    Random {
        silence: u32,
        /// Whether silence may be chosen twice in a row.
        silence_repeats: bool,
        choices: Vec<Choice>,
    },
    /// Music: one sound after the other without a gap, until another sequence takes over.
    Sequence {
        /// How often the steps are played; 0 for endlessly.
        rounds: u32,
        /// Where every round but the first begins.
        again_from: u32,
        steps: Vec<SequenceStep>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Series {
    pub sounds: Vec<Reference>,
    /// First and last of the sounds that are repeated, and how often they are played again before
    /// the rest follows.
    pub repeat: (u32, u32, u32),
    /// Begins again after the last one.
    pub endless: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sample {
    /// Name of the original file; for a stream, the name of the file on the disc.
    pub name: String,
    pub rate: u32,
    pub channels: u16,
    /// The frames that are repeated. The original's borders are always even numbers.
    pub repeat: Option<Range<u32>>,
    /// Five settings that the game keeps with the sound; not understood yet.
    pub unknown: [u32; 5],
    pub data: SampleData,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SampleData {
    /// 16-bit samples, at this place of the bank's file.
    Bank(Range<usize>),
    /// A whole `.apm` file, at this place of the bank's file.
    BankApm(Range<usize>),
    WavFile,
    ApmFile,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Choice {
    pub sound: Reference,
    pub chance: u32,
    /// Whether the sound may be chosen twice in a row.
    pub repeats: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SequenceStep {
    pub sound: Reference,
    /// A group of steps that is repeated begins here; `repeats` counts for it.
    pub group_begins: bool,
    pub group_ends: bool,
    /// How often the group is played again after the first time.
    pub repeats: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bank {
    pub events: Vec<Event>,
    pub sounds: Vec<Sound>,
}

/// The parts of the file behind the records.
struct Data<'a> {
    file: &'a [u8],
    lists: Range<usize>,
    samples: Range<usize>,
    adpcm: Range<usize>,
}

impl Bank {
    pub fn parse(file: &[u8]) -> Result<Self> {
        let mut r = Reader::new(file);
        let mut h = [0; 11];
        for n in &mut h {
            *n = r.u32()? as usize;
        }
        let [zero, events_at, events, sounds_at, sounds, lists_end, mpeg_end, samples_at, ..] = h;
        let (samples_end, adpcm_end, end) = (h[8], h[9], h[10]);
        let lists_at = sounds
            .checked_mul(SOUND)
            .and_then(|size| size.checked_add(sounds_at))
            .filter(|&at| at <= lists_end)
            .ok_or_else(|| Error::new(12, "impossible number of sounds"))?;
        if (zero, events_at) != (0, HEADER) || events.checked_mul(EVENT) != Some(sounds_at - HEADER)
        {
            return Err(Error::new(0, "this is not a sound bank"));
        }
        if (lists_end, mpeg_end) != (mpeg_end, samples_at)
            || samples_at > samples_end
            || samples_end > adpcm_end
            || adpcm_end != end
        {
            return Err(Error::new(20, "the bank has a kind of data that is not supported"));
        }
        if end != file.len() {
            return Err(Error::new(40, "the file does not have the size it states"));
        }
        let data = Data { file, lists: lists_at..lists_end, samples: samples_at..samples_end, adpcm: samples_end..adpcm_end };
        let events = (0..events).map(|_| event(&mut r)).collect::<Result<_>>()?;
        let sounds = (0..sounds).map(|_| sound(&mut r, &data)).collect::<Result<_>>()?;
        Ok(Self { events, sounds })
    }
}

fn event(r: &mut Reader) -> Result<Event> {
    let at = r.pos();
    let (id, kind, target) = (r.u32()?, r.u32()?, r.u32()?);
    let rest = [r.u32()?, r.u32()?, r.u32()?, r.u32()?, r.u32()?];
    let action = match kind {
        1 => Action::Play(target.into()),
        2 => Action::Stop(target.into()),
        3 if target == 0 => Action::StopAll,
        _ => return Err(Error::new(at, format!("unknown kind of event: {kind}"))),
    };
    if rest != [0, 0, 0, 1, 1] {
        return Err(Error::new(at, "unknown settings of an event"));
    }
    Ok(Event { id, action })
}

fn sound(r: &mut Reader, data: &Data) -> Result<Sound> {
    let at = r.pos();
    let mut record = Reader::new(r.take(SOUND)?);
    let mut n = [0; 18];
    for n in &mut n {
        *n = record.u32()?;
    }
    let error = |what: String| Error::new(at, what);
    let [id, kind, stored, size, offset, volume, ..] = n;
    let volume = u8::try_from(volume)
        .ok()
        .filter(|v| *v <= 127)
        .ok_or_else(|| error(format!("impossible volume {volume}")))?;
    let part = |of: &Range<usize>| {
        let start = of.start.checked_add(offset as usize)?;
        let end = start.checked_add(size as usize)?;
        (end <= of.end).then_some(start..end)
    };
    let outside = || error("the data of a sound is outside its part of the bank".into());

    if kind == 1 {
        let name = record.take(20)?;
        let name = name.split(|&c| c == 0).next().unwrap_or(name);
        let (streamed, looped, loop_start, loop_size) = (n[11], n[12], n[13], n[14]);
        let (rate, bits, channels) = (n[15], n[16] as u16, (n[16] >> 16) as u16);
        if bits != 16 || !matches!(channels, 1 | 2) || !name.is_ascii() || looped > 1 {
            return Err(error("unknown kind of sample".into()));
        }
        let place = match (stored, streamed, n[17]) {
            (1, 0, 1) => {
                let place = part(&data.samples).ok_or_else(outside)?;
                if !place.len().is_multiple_of(2 * usize::from(channels)) {
                    return Err(error("the size of a sample is impossible".into()));
                }
                SampleData::Bank(place)
            }
            (1, 0, 4) if looped == 0 => SampleData::BankApm(part(&data.adpcm).ok_or_else(outside)?),
            (0, 1, 1) => SampleData::WavFile,
            (0, 1, 4) => SampleData::ApmFile,
            _ => return Err(error("a sample is stored in an unknown way".into())),
        };
        let name = name.iter().map(|&c| char::from(c)).collect();
        let repeat = (looped == 1).then(|| {
            let frame = |bytes: u32| (bytes / (2 * u32::from(channels))) & !1;
            frame(loop_start)..frame(loop_start.saturating_add(loop_size).min(size))
        });
        if repeat.as_ref().is_some_and(Range::is_empty) {
            return Err(error("the repeated part of a sample is empty".into()));
        }
        let unknown = [n[6], n[7], n[8], n[9], n[10]];
        let sample = Sample { name, rate, channels, repeat, unknown, data: place };
        return Ok(Sound { id, volume, content: Content::Sample(sample) });
    }

    let list = &data.file[part(&data.lists).ok_or_else(outside)?];
    let mut r = Reader::new(list);
    let mut row = |count: u32, width: usize| -> Result<Vec<Vec<u32>>> {
        if count as usize != list.len() / (4 * width) {
            return Err(error("a list has the wrong length".into()));
        }
        let rows = (0..count).map(|_| (0..width).map(|_| r.u32()).collect()).collect();
        r.finish().and(rows)
    };
    let content = match kind {
        4 => {
            let rows = row(n[10], 4)?;
            if rows.iter().any(|v| v[..3] != [0; 3]) {
                return Err(error("unknown settings in a series".into()));
            }
            Content::Series(Series {
                sounds: rows.iter().map(|v| v[3].into()).collect(),
                repeat: (n[7], n[8], n[9]),
                endless: n[6] != 0,
            })
        }
        8 => Content::Switch {
            question: n[9],
            default: n[10] as i32,
            cases: row(n[8], 2)?.iter().map(|v| (v[1] as i32, v[0].into())).collect(),
        },
        10 => Content::Random {
            silence: n[7],
            silence_repeats: n[8] != 0,
            choices: row(n[6], 3)?
                .iter()
                .map(|v| Choice { sound: v[0].into(), chance: v[1], repeats: v[2] != 0 })
                .collect(),
        },
        // Without the sound that could lead over to the next sequence.
        11 if (n[10], n[11]) == (u32::MAX, 0) => {
            let rows = row(n[9], 6)?;
            // How the next sequence takes over; all files say: with a fade.
            if rows.iter().any(|v| v[4..] != [0; 2]) {
                return Err(error("unknown settings in a sequence".into()));
            }
            let step = |v: &Vec<u32>| SequenceStep {
                sound: v[0].into(),
                group_begins: v[1] != 0,
                group_ends: v[2] != 0,
                repeats: v[3],
            };
            Content::Sequence {
                rounds: n[8],
                again_from: n[6],
                steps: rows.iter().map(step).collect(),
            }
        }
        _ => return Err(error(format!("unknown kind of sound: {kind}"))),
    };
    Ok(Sound { id, volume, content })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(v: &[u32]) -> Vec<u8> {
        v.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    /// One event that plays a random choice of one sample.
    fn bank() -> Vec<u8> {
        let (sounds_at, lists_at) = (44 + 32, 44 + 32 + 2 * 92);
        let (samples_at, end) = (lists_at + 12, lists_at + 20);
        let mut b = words(&[0, 44, 1, sounds_at, 2]);
        b.extend(words(&[samples_at, samples_at, samples_at, end, end, end]));
        b.extend(words(&[500, 1, 0x0007_0001, 0, 0, 0, 1, 1]));
        let mut sample = [0; 18];
        sample[..6].copy_from_slice(&[600, 1, 1, 8, 0, 100]);
        sample[12] = 1;
        sample[14..].copy_from_slice(&[6, 11_025, 0x0001_0010, 1]);
        b.extend(words(&sample));
        b.extend(b"step.wav\0\0\0\0\0\0\0\0\0\0\0\0");
        let mut random = [0; 23];
        random[..8].copy_from_slice(&[601, 10, 1, 12, 0, 127, 1, 0x8000]);
        b.extend(words(&random));
        b.extend(words(&[0x0007_0000, 0x8000, 0]));
        b.extend([1, 0, 2, 0, 3, 0, 4, 0]);
        b
    }

    #[test]
    fn reads_events_samples_and_lists() {
        let file = bank();
        let bank = Bank::parse(&file).unwrap();
        let random = Reference { bank: 7, index: 1 };
        assert_eq!(bank.events, [Event { id: 500, action: Action::Play(random) }]);
        let Content::Sample(sample) = &bank.sounds[0].content else { panic!() };
        assert_eq!((&sample.name[..], sample.rate), ("step.wav", 11_025));
        assert_eq!(sample.repeat, Some(0..2));
        let SampleData::Bank(place) = &sample.data else { panic!() };
        assert_eq!(file[place.clone()], [1, 0, 2, 0, 3, 0, 4, 0]);
        let Content::Random { silence, silence_repeats, choices } = &bank.sounds[1].content else {
            panic!()
        };
        assert_eq!((*silence, *silence_repeats), (0x8000, false));
        assert_eq!(choices[0].sound, Reference { bank: 7, index: 0 });
    }

    /// Like the sounds of two films in the US edition: one sample, packed, at the end of the bank.
    #[test]
    fn a_packed_sample_is_found() {
        let (lists_at, size) = (44 + 92, 7);
        let mut b = words(&[0, 44, 0, 44, 1, lists_at, lists_at, lists_at, lists_at, lists_at + 8, lists_at + 8]);
        let mut sample = [0; 18];
        sample[..6].copy_from_slice(&[600, 1, 1, size, 0, 127]);
        sample[14..].copy_from_slice(&[0, 22_050, 0x0001_0010, 4]);
        b.extend(words(&sample));
        b.extend(b"film.apm\0\0\0\0\0\0\0\0\0\0\0\0");
        b.extend([1, 2, 3, 4, 5, 6, 7, 0]);
        let bank = Bank::parse(&b).unwrap();
        let Content::Sample(sample) = &bank.sounds[0].content else { panic!() };
        assert_eq!((&sample.name[..], sample.rate, sample.channels), ("film.apm", 22_050, 1));
        let SampleData::BankApm(place) = &sample.data else { panic!() };
        assert_eq!(b[place.clone()], [1, 2, 3, 4, 5, 6, 7]);
        // Longer than its part of the bank, and with a part that is repeated.
        for (at, value) in [(44 + 12, 9), (44 + 48, 1)] {
            let mut altered = b.clone();
            altered[at] = value;
            assert!(Bank::parse(&altered).is_err(), "byte {at}");
        }
    }

    /// A bank with one sound of the given kind, settings from the seventh number on, and list.
    fn content(kind: u32, settings: &[u32], list: &[u32]) -> Content {
        let end = 44 + 92 + 4 * list.len() as u32;
        let mut b = words(&[0, 44, 0, 44, 1, end, end, end, end, end, end]);
        let mut record = [0; 23];
        record[..6].copy_from_slice(&[7, kind, 1, 4 * list.len() as u32, 0, 127]);
        record[6..][..settings.len()].copy_from_slice(settings);
        b.extend(words(&record));
        b.extend(words(list));
        Bank::parse(&b).unwrap().sounds.remove(0).content
    }

    #[test]
    fn reads_series_switches_and_sequences() {
        let (one, two) = (Reference { bank: 1, index: 0 }, Reference { bank: 2, index: 3 });
        assert_eq!(
            content(4, &[1, 0, 1, 5, 2], &[0, 0, 0, 0x1_0000, 0, 0, 0, 0x2_0003]),
            Content::Series(Series { sounds: vec![one, two], repeat: (0, 1, 5), endless: true })
        );
        assert_eq!(
            content(8, &[0, 0, 1, 6, u32::MAX], &[0x2_0003, 9]),
            Content::Switch { question: 6, default: -1, cases: vec![(9, two)] }
        );
        let step = SequenceStep { sound: one, group_begins: true, group_ends: false, repeats: 4 };
        assert_eq!(
            content(11, &[0, 0, 3, 1, u32::MAX], &[0x1_0000, 1, 0, 4, 0, 0]),
            Content::Sequence { rounds: 3, again_from: 0, steps: vec![step] }
        );
    }

    #[test]
    fn cut_or_altered_banks_are_refused() {
        let file = bank();
        for length in 0..file.len() {
            assert!(Bank::parse(&file[..length]).is_err(), "cut to {length}");
        }
        let sample = 44 + 32;
        let random = sample + 92;
        // Header, event, sample and list: every number that decides how the rest is read.
        let header = (0..11).map(|n| n * 4);
        let others = [48, 56, sample + 4, sample + 8, sample + 12, sample + 16, sample + 64];
        for at in header.chain(others).chain([random + 4, random + 12, random + 16, random + 24]) {
            let mut altered = file.clone();
            altered[at + 1] ^= 0x40;
            assert!(Bank::parse(&altered).is_err(), "byte {at}");
        }
    }
}
