//! Everything that a level can let sound is taken by the mixer, with all that follows on the same voice, in both presets. A sound that cannot be
//! played was only a line in a log once: the music of `forest_chase` stopped after its first part.
//! `DUCK_DATA=<the disc's Data folder> cargo test --release -p duck-host --test every_sound -- --ignored --nocapture`

use duck_audio::Voices;
use duck_formats::sound::bank::Bank as File;
use duck_formats::video::LANGUAGES;
use duck_game::level_start::{level_names, open, read_from};
use duck_game::sounds::{load, LevelSounds};
use duck_game::stage::steady_random;
use duck_formats::description::Description;
use duck_settings::{Preset, Settings};
use osp_engine::sound::{Content, EventId};
use osp_engine::voice::*;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::Instant;

fn data() -> PathBuf {
    PathBuf::from(std::env::var("DUCK_DATA").expect("DUCK_DATA"))
}

/// Samples that can sound for a sound, in the order in which they follow each other.
fn samples(all: &LevelSounds, sound: SoundId) -> Vec<Vec<SoundId>> {
    match &all.bank.sounds[&sound].content {
        Content::Sample => vec![vec![sound]],
        // One of them. The mixer gets each on a voice of its own.
        Content::Random(random) => random.sounds().flat_map(|s| samples(all, s)).collect(),
        Content::Switch(switch) => switch.cases.iter().flat_map(|c| samples(all, c.1)).collect(),
        Content::Series(sounds) => vec![sounds.iter().flat_map(|s| samples(all, *s).concat()).collect()],
        Content::Music(parts) => {
            let mut row: Vec<SoundId> = parts.iter().flat_map(|p| samples(all, p.sound).concat()).collect();
            // From the last part to the first one again.
            row.push(row[0]);
            vec![row]
        }
    }
}

/// How many rows there were, and the milliseconds for giving the mixer all sounds.
fn try_all(what: &str, all: &LevelSounds, preset: Preset) -> (usize, f32) {
    let (mut voices, mut mixer) = Voices::new(&Settings::new(preset), 48000);
    let begin = Instant::now();
    all.samples.iter().for_each(|(id, sound)| voices.load(*id, sound).unwrap_or_else(|why| panic!("{what}: {why}")));
    let took = begin.elapsed().as_secs_f32() * 1000.0;
    let params = VoiceParams { pitch: Fixed::ONE, volume: 127, place: Place::Flat { pan: 64 }, range: None };
    let rows: BTreeSet<Vec<u32>> = all.bank.sounds.keys().flat_map(|s| samples(all, *s)).map(|row| row.iter().map(|s| s.0).collect()).collect();
    let mut heard = vec![0.0; 2 * 512];
    for row in &rows {
        let start = VoiceCommand::Start { voice: VoiceId(1), sound: SoundId(row[0]), params, priority: 0 };
        let more = row[1..].iter().map(|s| VoiceCommand::Queue { voice: VoiceId(1), sound: SoundId(*s) });
        let commands: Vec<_> = std::iter::once(start).chain(more).collect();
        assert_eq!(voices.step(&commands), [], "{what}, {preset:?}: {row:?}");
        assert_eq!(voices.step(&[VoiceCommand::StopAll]), []);
        // A voice is free again when the mixer has let it go.
        mixer.render(&mut heard, 2);
    }
    // Any music can take over from any other of the level.
    let pieces: Vec<SoundId> = all.bank.sounds.iter().filter(|(_, s)| matches!(s.content, Content::Music(_))).map(|(id, _)| samples(all, *id)[0][0]).collect();
    for (one, other) in pieces.iter().flat_map(|a| pieces.iter().map(move |b| (*a, *b))) {
        let start = VoiceCommand::Start { voice: VoiceId(1), sound: one, params, priority: 0 };
        let change = VoiceCommand::Change { voice: VoiceId(1), sound: other };
        assert_eq!(voices.step(&[start, change]), [], "{what}, {preset:?}: from {one:?} to {other:?}");
        assert_eq!(voices.step(&[VoiceCommand::StopAll]), []);
        mixer.render(&mut heard, 2);
    }
    (rows.len(), took)
}

#[test]
#[ignore = "needs the disc"]
fn every_sound_of_every_level_can_be_played() {
    let data = data();
    let read = |path: &str| read_from(&data, path);
    let names = level_names(&Description::parse(&read("Game.dsb").unwrap()).unwrap());
    assert!(names.len() >= 27);
    for name in names {
        let Ok(start) = open(&name, steady_random(), read) else { panic!("{name} cannot be opened") };
        for language in &LANGUAGES[..5] {
            let all = load(&start.events, &language.to_lowercase(), read).unwrap();
            let of = |id: &SoundId| all.samples.iter().find(|s| s.0 == *id).map(|(_, s)| (s.rate, s.channels, s.samples.len() / usize::from(s.channels)));
            let music = all.bank.sounds.iter().filter(|(_, s)| matches!(s.content, Content::Music(_)));
            let rates: Vec<_> = music.map(|(id, _)| (id.0 >> 16, id.0 & 0xffff, samples(&all, *id)[0].iter().map(of).collect::<BTreeSet<_>>())).collect();
            if *language == LANGUAGES[0] { println!("MUSIC {name}: {rates:?}"); }
            let done = [Preset::Original, Preset::Modern].map(|preset| try_all(&format!("{name}, {language}"), &all, preset));
            println!("{name}, {language}: {} rows, given to the mixer in {:.1} ms (Original), {:.1} ms (Modern)", done[0].0, done[0].1, done[1].1);
        }
    }
}

/// Also what no level's list has: each bank with all of its events.
#[test]
#[ignore = "needs the disc"]
fn every_sound_of_every_bank_can_be_played() {
    let data = data();
    let read = |path: &str| read_from(&data, path);
    let folder = std::fs::read_dir(data.join("World/Sound")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap());
    let numbers: BTreeSet<u32> = folder.filter_map(|name| name.to_lowercase().strip_prefix("bnk_")?.strip_suffix(".bnm")?.parse().ok()).collect();
    assert_eq!(numbers.len(), 116);
    let mut rows = 0;
    for number in numbers {
        let file = File::parse(&read(&format!("World/Sound/Bnk_{number}.bnm")).unwrap()).unwrap();
        let events: Vec<EventId> = (0..file.events.len() as u32).map(|n| EventId(number << 16 | n)).collect();
        let all = load(&events, "english", read).unwrap();
        for preset in [Preset::Original, Preset::Modern] {
            rows += try_all(&format!("bank {number}"), &all, preset).0;
        }
    }
    println!("{rows} rows in both presets");
    assert!(rows > 0);
}
