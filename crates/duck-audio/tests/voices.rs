//! Commands in, samples out, without a sound device.

use duck_audio::original::RATE;
use duck_audio::{Problem, Voices};
use duck_seam::Sound;
use duck_settings::{Limit, Preset, Settings, Volume};
use osp_engine::voice::*;
use duck_audio::retro_audio::Mixer;

const STEP: usize = 512;
/// What the decoder leaves of a stream in stereo on the left, see `law::decoded`: 127 * 127 * 63 / 128 / 16384.
const DECODED: f32 = 0.4845;

struct Bench {
    voices: Voices,
    mixer: Mixer,
    /// Steps until a command is heard: the original's loop works ahead.
    delay: usize,
}

fn bench(settings: Settings) -> Bench {
    let (voices, mixer) = Voices::new(&settings, 48000);
    Bench { voices, mixer, delay: if settings.coarse_mixing { 5 } else { 0 } }
}

impl Bench {
    /// A sound that holds one value.
    fn load(&mut self, id: u32, value: f32, frames: usize, part: bool) {
        let samples = vec![(value * 32768.0) as i16; frames];
        let sound = Sound { channels: 1, rate: RATE, samples, repeat: None, volume: 127, streamed: part, spoken: false };
        self.voices.load(SoundId(id), &sound).unwrap();
    }

    /// Steps until the commands are heard; gives back the last of them.
    fn hear(&mut self, commands: &[VoiceCommand]) -> Vec<[f32; 2]> {
        let first = self.step(commands);
        (0..self.delay).map(|_| self.step(&[])).last().unwrap_or(first)
    }

    /// One step; gives back what is heard in it.
    fn step(&mut self, commands: &[VoiceCommand]) -> Vec<[f32; 2]> {
        assert_eq!(self.voices.step(commands), []);
        let mut out = vec![0.0; STEP * 2];
        self.mixer.render(&mut out, 2);
        out.chunks_exact(2).map(|f| [f[0], f[1]]).collect()
    }
}

fn flat(volume: u8, pan: u8) -> VoiceParams {
    VoiceParams { pitch: Fixed::ONE, volume, place: Place::Flat { pan }, range: None }
}

fn world(x: i32) -> VoiceParams {
    let place = Place::World { pos: [Fixed(x << 16), Fixed(0), Fixed(0)] };
    VoiceParams { pitch: Fixed::ONE, volume: 127, place, range: None }
}

fn start(voice: u32, sound: u32, params: VoiceParams) -> VoiceCommand {
    VoiceCommand::Start { voice: VoiceId(voice), sound: SoundId(sound), params, priority: 0 }
}

#[track_caller]
fn close(heard: [f32; 2], want: [f32; 2]) {
    assert!((heard[0] - want[0]).abs() < 2e-4 && (heard[1] - want[1]).abs() < 2e-4, "{heard:?}, not {want:?}");
}

/// Middle of a step, away from the short ramps at its ends.
const MIDDLE: usize = STEP / 2;

#[test]
fn loudness_and_side_come_out_as_the_law_says() {
    for preset in [Preset::Original, Preset::Modern] {
        // The original turns the left side around on the far left.
        let sign = if preset == Preset::Original { -1.0 } else { 1.0 };
        let mut b = bench(Settings::new(preset));
        b.load(1, 0.5, 60000, false);
        // 127 * 127 >> 7 = 126.
        close(b.hear(&[start(1, 1, flat(127, 64))])[MIDDLE], [0.5 * 126.0 / 256.0; 2]);
        close(b.hear(&[VoiceCommand::Set { voice: VoiceId(1), params: flat(127, 0) }])[MIDDLE], [sign * 0.5 * 126.0 / 128.0, 0.0]);
        // 36 to the right: volume 63 * 127 >> 7 = 62, then 61 with the sound's own; pan 127.
        let heard = b.hear(&[VoiceCommand::Set { voice: VoiceId(1), params: world(36) }])[MIDDLE];
        close(heard, [0.5 * 61.0 / 16384.0, 0.5 * 61.0 * 127.0 / 16384.0]);
        close(b.hear(&[VoiceCommand::Set { voice: VoiceId(1), params: world(64) }])[MIDDLE], [0.0; 2]);
    }
}

#[test]
fn a_voice_ends_once_and_pausing_holds_it() {
    for preset in [Preset::Original, Preset::Modern] {
        let mut b = bench(Settings::new(preset));
        b.load(1, 0.5, STEP * 3, false);
        b.step(&[start(7, 1, flat(127, 64)), VoiceCommand::PauseAll]);
        for _ in 0..10 {
            assert!(b.step(&[]).iter().all(|f| *f == [0.0; 2]));
            assert_eq!(b.voices.report().ended, []);
        }
        let mut loud = usize::from(b.step(&[VoiceCommand::ResumeAll])[MIDDLE][0] > 0.1);
        loud += (0..12).filter(|_| b.step(&[])[MIDDLE][0] > 0.1).count();
        // Modern mixes at 48000, so the same sound is heard over more frames.
        assert!((2..=7).contains(&loud), "{loud}");
        assert_eq!(b.voices.report().ended, [VoiceId(7)]);
        assert_eq!(b.voices.report().ended, []);
    }
}

#[test]
fn a_stopped_voice_is_not_reported() {
    let mut b = bench(Settings::new(Preset::Original));
    b.load(1, 0.5, 60000, false);
    b.step(&[start(1, 1, flat(127, 64)), start(2, 1, flat(127, 64))]);
    b.step(&[VoiceCommand::Stop { voice: VoiceId(1) }]);
    b.step(&[VoiceCommand::StopAll]);
    assert!(b.step(&[]).iter().all(|f| *f == [0.0; 2]));
    assert_eq!(b.voices.report().ended, []);
}

#[test]
fn parts_of_music_follow_without_a_gap() {
    let mut b = bench(Settings::new(Preset::Original));
    b.load(1, 0.5, 6000, true);
    b.load(2, 0.25, 6000, true);
    let mut heard = b.step(&[start(1, 1, flat(127, 64)), VoiceCommand::Queue { voice: VoiceId(1), sound: SoundId(2) }]);
    for _ in 0..30 {
        heard.extend(b.step(&[]));
    }
    let level = |value: f32| value * 126.0 / 256.0;
    let count = |value: f32| heard.iter().filter(|f| (f[0] - level(value)).abs() < 1e-3).count();
    // Both in full length; between them no frame is quieter than the second.
    assert!((5900..=6000).contains(&count(0.5)), "{}", count(0.5));
    assert!((5900..=6000).contains(&count(0.25)), "{}", count(0.25));
    let from = heard.iter().position(|f| f[0] > level(0.4)).unwrap();
    assert!(heard[from..from + 11800].iter().all(|f| f[0] > level(0.24)));
    assert_eq!(b.voices.report().ended, [VoiceId(1)]);
}

/// The music of `forest_chase`: a first part at 22050 and all that follows at 44100. It fell silent after the first one.
#[test]
fn a_part_with_another_rate_follows_at_its_own_pitch() {
    for preset in [Preset::Original, Preset::Modern] {
        for order in [[1, 2], [2, 1]] {
            let mut b = bench(Settings::new(preset));
            let second = if preset == Preset::Original { RATE as usize } else { 48000 };
            // Positive and negative by turns, 100 times in a second at both rates. The second part is louder.
            for id in order {
                let (rate, value) = if id == 1 { (22050, 8000) } else { (44100, 16000) };
                let half = rate / 200;
                let samples = (0..rate * 2).flat_map(|i| [if i / half % 2 == 0 { value } else { -value }; 2]).collect();
                let sound = Sound { channels: 2, rate: rate as u32, samples, repeat: None, volume: 127, streamed: true, spoken: false };
                b.voices.load(SoundId(id), &sound).unwrap();
            }
            let mut heard = b.step(&[start(1, 1, flat(127, 64)), VoiceCommand::Queue { voice: VoiceId(1), sound: SoundId(2) }]);
            while heard.len() < second * 4 {
                heard.extend(b.step(&[]));
            }
            // From half a second into each part, for one second.
            for (from, value) in [(second / 2, 8000.0), (second * 5 / 2, 16000.0)] {
                let part = &heard[from..from + second];
                let turns = part.windows(2).filter(|w| (w[0][0] < 0.0) != (w[1][0] < 0.0)).count();
                assert!((199..=201).contains(&turns), "{preset:?} {order:?}: {turns} turns");
                let loudest = part.iter().map(|f| f[0]).fold(0.0, f32::max);
                let wanted = value / 32768.0 * DECODED * 126.0 / 128.0;
                assert!(loudest > 0.8 * wanted && loudest < 1.3 * wanted, "{preset:?} {order:?}: {loudest}, not {wanted}");
            }
        }
    }
}

/// The map has music of both rates, one piece for each world.
#[test]
fn music_with_another_rate_takes_over_at_its_own_pitch() {
    for preset in [Preset::Original, Preset::Modern] {
        for rates in [[22050, 44100], [44100, 22050]] {
            let mut b = bench(Settings::new(preset));
            let second = if preset == Preset::Original { RATE as usize } else { 48000 };
            // 100 turns in a second and then 200, from two banks.
            let ids = [SoundId(1 << 16), SoundId(2 << 16)];
            for ((id, rate), turns) in ids.into_iter().zip(rates).zip([100, 200]) {
                let samples = (0..rate * 3).flat_map(|i| [if i / (rate / turns) % 2 == 0 { 16000 } else { -16000 }; 2]).collect();
                let sound = Sound { channels: 2, rate: rate as u32, samples, repeat: None, volume: 127, streamed: true, spoken: false };
                b.voices.load(id, &sound).unwrap();
            }
            let queue = VoiceCommand::Queue { voice: VoiceId(1), sound: ids[1] };
            let mut heard = b.step(&[start(1, ids[0].0, flat(127, 64)), VoiceCommand::Change { voice: VoiceId(1), sound: ids[1] }]);
            while b.voices.report().moved_on.is_empty() {
                heard.extend(b.step(&[]));
                assert!(heard.len() < second * 2, "{preset:?} {rates:?}: it never took over");
            }
            heard.extend(b.step(&[queue]));
            while heard.len() < second * 6 {
                heard.extend(b.step(&[]));
            }
            // While the first fades out, then in the second, then over the seam to the part after it (a click there is no turn).
            for (from, turns) in [(second / 4, 50), (second * 3 / 2, 100), (second * 15 / 4, 100)] {
                let found = heard[from..from + second / 2].windows(2).filter(|w| (w[0][0] < 0.0) != (w[1][0] < 0.0)).count();
                assert!(found.abs_diff(turns) <= 1, "{preset:?} {rates:?} from {from}: {found} turns, not {turns}");
            }
        }
    }
}

/// One tone that goes on over all parts: a gap or a click at a seam would be a step that the tone itself never makes.
#[test]
fn no_seam_is_heard_between_parts_of_two_rates() {
    const TONE: f64 = 300.0;
    for preset in [Preset::Original, Preset::Modern] {
        let mut b = bench(Settings::new(preset));
        let second = if preset == Preset::Original { RATE as usize } else { 48000 };
        // Half a second at 22050 and a whole one at 44100: the tone ends as it begins.
        for (id, rate, frames) in [(1, 22050u32, 11025), (2, 44100, 44100)] {
            let at = |i: usize| (f64::sin(std::f64::consts::TAU * TONE * i as f64 / f64::from(rate)) * 16000.0).round() as i16;
            let samples = (0..frames).flat_map(|i| [at(i); 2]).collect();
            b.voices.load(SoundId(id), &Sound { channels: 2, rate, samples, repeat: None, volume: 127, streamed: true, spoken: false }).unwrap();
        }
        // First part, main part, and as in the game all over again.
        let queue = |sound| VoiceCommand::Queue { voice: VoiceId(1), sound: SoundId(sound) };
        let mut heard = b.step(&[start(1, 1, flat(127, 64)), queue(2), queue(1), queue(2)]);
        while heard.len() < second * 29 / 10 {
            heard.extend(b.step(&[]));
        }
        let begins = second / 10;
        let heard: Vec<f32> = heard[begins..].iter().map(|f| f[0]).collect();
        let loud = heard.iter().fold(0.0, |most: f32, x| most.max(x.abs()));
        assert!((loud - 16000.0 / 32768.0 * DECODED * 126.0 / 128.0).abs() < 0.005, "{preset:?}: {loud}");
        // The nearest lower sample can stand still or go on by two of the old rate.
        let steepest = (std::f64::consts::TAU * TONE / second as f64) as f32 * loud * if preset == Preset::Original { 1.2 } else { 1.05 };
        let worst = heard.windows(2).map(|w| (w[1] - w[0]).abs()).enumerate().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
        assert!(worst.1 < steepest, "{preset:?}: a step of {} at {} s, the tone makes {steepest}", worst.1, (begins + worst.0) as f32 / second as f32);
        // And no two turns are farther apart than in the tone.
        let turns: Vec<usize> = heard.windows(2).enumerate().filter(|(_, w)| (w[0] < 0.0) != (w[1] < 0.0)).map(|(i, _)| i).collect();
        let half = second as f64 / TONE / 2.0;
        let longest = turns.windows(2).map(|t| t[1] - t[0]).max().unwrap();
        assert!((longest as f64) < half + 2.0, "{preset:?}: {longest} frames without a turn, {half} in the tone");
    }
}

#[test]
fn who_queues_the_next_part_hears_of_each() {
    for preset in [Preset::Original, Preset::Modern] {
        let mut b = bench(Settings::new(preset));
        b.load(1, 0.5, 3000, true);
        let queue = VoiceCommand::Queue { voice: VoiceId(1), sound: SoundId(1) };
        b.step(&[start(1, 1, flat(127, 64)), queue.clone()]);
        let mut moved = 0;
        for step in 0..60 {
            let said = b.voices.report();
            assert_eq!(said.ended, [], "{preset:?}");
            let now = said.moved_on.len();
            assert!(now < 2);
            moved += now;
            let heard = b.step(&vec![queue.clone(); now]);
            assert!(step < b.delay || step < 4 || heard.iter().all(|f| f[0] > 0.2), "{preset:?}: a gap in step {step}");
        }
        // 60 steps are 30720 frames; the shared mixer mixes at more than twice the sound's rate.
        let parts = if preset == Preset::Original { 9..=12 } else { 4..=6 };
        assert!(parts.contains(&moved), "{preset:?}: {moved}");
    }
}

#[test]
fn other_music_begins_after_a_second_of_fading() {
    for (preset, rate) in [(Preset::Original, RATE), (Preset::Modern, 48000)] {
        let mut b = bench(Settings::new(preset));
        for (id, rate, value, frames) in [(1, RATE, 0.5, 20_000), (2, 2 * RATE, 0.25, 100_000)] {
            let samples = vec![(value * 32768.0) as i16; frames * 2];
            let sound = Sound { channels: 2, rate, samples, repeat: None, volume: 127, streamed: true, spoken: false };
            b.voices.load(SoundId(id), &sound).unwrap();
        }
        let queue = VoiceCommand::Queue { voice: VoiceId(1), sound: SoundId(1) };
        b.step(&[start(1, 1, flat(127, 64)), queue]);
        (0..b.delay + 4).for_each(|_| drop(b.step(&[])));
        b.voices.report();
        let mut heard = b.step(&[VoiceCommand::Change { voice: VoiceId(1), sound: SoundId(2) }]);
        let mut moved = 0;
        for _ in 0..rate as usize * 3 / 2 / STEP {
            heard.extend(b.step(&[]));
            let said = b.voices.report();
            assert_eq!(said.ended, []);
            moved += said.moved_on.len();
        }
        // The part that was queued began within the fade, and that is nobody's business.
        assert_eq!(moved, 1, "{preset:?}");
        let [old, new] = [0.5, 0.25].map(|value| value * DECODED * 126.0 / 128.0);
        let at = |second: f32| heard[(second * rate as f32) as usize][0];
        assert!((at(0.6) / old - 0.5).abs() < 0.15 && at(0.3) > at(0.6) && at(0.6) > at(0.9), "{preset:?}: {} {} {}", at(0.3), at(0.6), at(0.9));
        assert!((at(1.4) - new).abs() < 0.002, "{preset:?}: {} is not {new}", at(1.4));
    }
}

#[test]
fn the_original_mixes_ten_voices() {
    let sum = |limit| {
        let mut b = bench(Settings { voices: limit, ..Settings::new(Preset::Original) });
        b.load(1, 0.1, 60000, false);
        let commands: Vec<_> = (0..14).map(|i| start(i, 1, flat(127, 64))).collect();
        b.hear(&commands)[MIDDLE][0]
    };
    let one = 0.1 * 126.0 / 256.0;
    assert!((sum(Limit::At(10)) - 10.0 * one).abs() < 1e-3);
    assert!((sum(Limit::None) - 14.0 * one).abs() < 1e-3);
}

#[test]
fn mistakes_are_named() {
    let mut b = bench(Settings::new(Preset::Original));
    assert_eq!(b.voices.step(&[start(1, 9, flat(1, 1))]), [Problem::UnknownSound(SoundId(9))]);
    b.load(1, 0.1, 60000, false);
    let many: Vec<_> = (0..65).map(|i| start(i, 1, flat(127, 64))).collect();
    assert_eq!(b.voices.step(&many), [Problem::NoFreeVoice(VoiceId(64))]);
}

#[test]
fn halting_holds_every_voice_and_keeps_what_the_game_paused() {
    for preset in [Preset::Original, Preset::Modern] {
        let mut b = bench(Settings::new(preset));
        b.load(1, 0.5, STEP * 40, false);
        assert!(b.hear(&[start(7, 1, flat(127, 64))])[MIDDLE][0] > 0.1);
        // The original's loop works ahead by some steps.
        let hear = |b: &mut Bench| b.hear(&[])[MIDDLE][0];
        b.voices.halt(true);
        assert_eq!(hear(&mut b), 0.0);
        b.voices.halt(false);
        assert!(hear(&mut b) > 0.1, "it goes on");
        // Nobody but the game takes back its own pause.
        b.step(&[VoiceCommand::PauseAll]);
        b.voices.halt(true);
        b.voices.halt(false);
        assert_eq!(hear(&mut b), 0.0);
        assert_eq!(b.voices.report().ended, []);
    }
}

/// As in the pause of the game: what sounds stands still, and what begins then is heard.
#[test]
fn a_page_of_ours_holds_all_but_its_own_sound() {
    for preset in [Preset::Original, Preset::Modern] {
        let mut b = bench(Settings::new(preset));
        b.load(1, 0.5, STEP * 40, false);
        b.hear(&[start(7, 1, flat(127, 64))]);
        let hear = |b: &mut Bench| b.hear(&[])[MIDDLE][0];
        b.voices.hold(Some(VoiceId(9)));
        assert_eq!(hear(&mut b), 0.0);
        assert!(b.hear(&[start(9, 1, flat(127, 64))])[MIDDLE][0] > 0.1, "the cursor");
        b.step(&[VoiceCommand::Stop { voice: VoiceId(9) }]);
        assert_eq!(hear(&mut b), 0.0);
        b.voices.hold(None);
        assert!(hear(&mut b) > 0.1, "it goes on");
    }
}

/// Speech is recorded in one channel, music comes in stereo from the disc. Recorded equally loud, they are equally loud in the
/// original's mix too, but for a little: its memory and its sound (trail, 222 seconds) show 0.48 of the music on the left and 0.49 on the
/// right. Ours once had all of it, and nobody could hear the speech.
#[test]
fn music_does_not_drown_speech() {
    for preset in [Preset::Original, Preset::Modern] {
        let heard = |channels: u8, streamed: bool| {
            let mut b = bench(Settings::new(preset));
            let samples = vec![8192; 60_000 * usize::from(channels)];
            b.voices.load(SoundId(1), &Sound { channels, rate: RATE, samples, repeat: None, volume: 127, streamed, spoken: false }).unwrap();
            // The stream has to be read first.
            b.step(&[start(1, 1, flat(127, 64))]);
            (0..12).map(|_| b.step(&[])).last().unwrap()[MIDDLE]
        };
        let (speech, music) = (heard(1, false), heard(2, true));
        let [left, right] = [music[0] / speech[0], music[1] / speech[1]];
        assert!((left - 0.969).abs() < 0.005 && (right - 0.984).abs() < 0.005, "{preset:?}: {left} and {right}");
    }
}

/// How loud the music is while somebody speaks, a sound of one second between seconds 1 and 2, then a short gap and another speech.
#[test]
fn music_steps_back_for_speech_without_pumping() {
    let loudness = |duck_music: bool| {
        let mut b = bench(Settings { duck_music, clear_speech: false, ..Settings::new(Preset::Modern) });
        let music = Sound { channels: 2, rate: RATE, samples: vec![8192; 600_000], repeat: None, volume: 127, streamed: true, spoken: false };
        // Silent itself, so that only the music is heard.
        let speech = Sound { channels: 1, rate: RATE, samples: vec![0; 22050], repeat: None, volume: 127, streamed: true, spoken: true };
        b.voices.load(SoundId(1), &music).unwrap();
        b.voices.load(SoundId(2), &speech).unwrap();
        let mut heard = vec![];
        for step in 0..360 {
            let commands = match step {
                0 => vec![start(1, 1, flat(127, 64))],
                60 => vec![start(2, 2, flat(127, 64))],
                140 => vec![start(3, 2, flat(127, 64))],
                _ => vec![],
            };
            assert_eq!(b.voices.step(&commands), []);
            // One step of 60 in a second at 48000.
            let mut out = vec![0.0; 1600];
            b.mixer.render(&mut out, 2);
            b.voices.report();
            heard.push(out[1500]);
        }
        heard
    };
    let (with, without) = (loudness(true), loudness(false));
    let down = |step: usize| -20.0 * (with[step] / without[step]).log10();
    assert!(down(55).abs() < 0.01, "nobody speaks yet");
    assert!((2.0..6.0).contains(&down(67)), "it takes a quarter of a second: {}", down(67));
    for step in [80, 115, 130, 139, 150, 195, 220] {
        assert!((down(step) - 8.0).abs() < 0.1, "step {step}: {}", down(step));
    }
    assert!((2.0..6.0).contains(&down(262)), "and a second to come back: {}", down(262));
    assert!(down(320).abs() < 0.01, "{}", down(320));
}

/// Beside speech, effects and music go down by 10 dB; speech goes up if it was recorded quietly. Afterwards all is as before.
#[test]
fn speech_is_clear() {
    // The loudness of one sound, before, while and after somebody speaks.
    let heard = |clear_speech: bool, preset: Preset, streamed: bool| {
        let mut b = bench(Settings { clear_speech, ..Settings::new(preset) });
        let sound = Sound { channels: 1, rate: RATE, samples: vec![8192; 300_000], repeat: None, volume: 127, streamed, spoken: false };
        let speech = Sound { samples: vec![0; 22_050], streamed: true, spoken: true, ..sound.clone() };
        b.voices.load(SoundId(1), &sound).unwrap();
        b.voices.load(SoundId(2), &speech).unwrap();
        let mut heard = vec![];
        for step in 0..260 {
            let commands = match step {
                0 => vec![start(1, 1, flat(127, 64))],
                60 => vec![start(2, 2, flat(127, 64))],
                _ => vec![],
            };
            assert_eq!(b.voices.step(&commands), []);
            let rate = if preset == Preset::Original { RATE as usize } else { 48_000 };
            let mut out = vec![0.0; rate / 60 * 2];
            b.mixer.render(&mut out, 2);
            b.voices.report();
            heard.push(out[out.len() - 2]);
        }
        [50, 110, 255].map(|step| 20.0 * (heard[step] / heard[50]).log10())
    };
    for streamed in [false, true] {
        let [_, during, after] = heard(true, Preset::Modern, streamed);
        assert!((during + 10.0).abs() < 0.1 && after.abs() < 0.01, "streamed {streamed}: {during}, then {after}");
        assert_eq!(heard(Settings::new(Preset::Original).clear_speech, Preset::Original, streamed), [0.0; 3], "not in the original");
    }

    let speech = |clear_speech: bool| {
        let mut b = bench(Settings { clear_speech, ..Settings::new(Preset::Modern) });
        // 18 dB below the loudest: 7 dB are missing.
        let sound = Sound { channels: 1, rate: RATE, samples: vec![4125; 60_000], repeat: None, volume: 127, streamed: false, spoken: true };
        b.voices.load(SoundId(1), &sound).unwrap();
        b.hear(&[start(1, 1, flat(127, 64))])[MIDDLE][0]
    };
    let up = 20.0 * (speech(true) / speech(false)).log10();
    assert!((up - 7.0).abs() < 0.1, "{up}");
}

#[test]
fn speech_has_a_volume_of_its_own() {
    for preset in [Preset::Original, Preset::Modern] {
        let heard = |percent: u8, spoken: bool| {
            let mut b = bench(Settings { speech_volume: Volume::percent(percent).unwrap(), ..Settings::new(preset) });
            let sound = Sound { channels: 1, rate: RATE, samples: vec![8192; 60_000], repeat: None, volume: 127, streamed: false, spoken };
            b.voices.load(SoundId(1), &sound).unwrap();
            b.hear(&[start(1, 1, flat(127, 64))])[MIDDLE][0]
        };
        assert!((heard(50, true) / heard(100, true) - 0.5).abs() < 0.01, "{preset:?}");
        assert_eq!(heard(50, false), heard(100, false), "{preset:?}: only speech");
    }
}
