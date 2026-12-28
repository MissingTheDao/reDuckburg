//! Somebody plays at random for a long time. Nothing may crash, whatever the scripts ask for. `DUCK_DATA` names the disc's data
//! folder, `LEVEL` another level than trail, `MINUTES` how long each player plays.

use duck_game::level_start::{open, read_from};
use duck_game::sounds::load;
use duck_game::stage::{steady_random, Stage};
use duck_seam::StepInput;
use osp_engine::voice::{VoiceCommand, VoiceReport};
use std::collections::BTreeMap;
use std::path::PathBuf;

const STEP: u32 = 17;
/// Up, down, left, right; jump more often than hit, the third button, slow.
const WAYS: [u8; 4] = [200, 208, 203, 205];
const OTHERS: [u8; 6] = [45, 45, 45, 57, 29, 42];

/// The slowest steps of all, to see whether one place always costs much.
fn keep_slowest(all: &mut Vec<(f32, String)>) {
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    all.truncate(12);
}

#[test]
#[ignore = "needs the disc's files"]
fn players_at_random_do_not_crash_the_level() {
    let data = PathBuf::from(std::env::var("DUCK_DATA").expect("DUCK_DATA"));
    let number = |name: &str, usual: u32| std::env::var(name).map_or(usual, |n| n.parse().unwrap());
    let level = std::env::var("LEVEL").unwrap_or("trail".into());
    let mut slowest: Vec<(f32, String)> = vec![];
    let mut stopped = BTreeMap::<String, usize>::new();
    for player in 1..=number("PLAYERS", 8) {
        let start = open(&level, steady_random(), |path| read_from(&data, path)).unwrap();
        let sounds = load(&start.events, "english", |path| read_from(&data, path)).unwrap();
        let mut stage = Stage::begin(start, sounds.bank, 1.0 / 60.0).unwrap();
        let mut dice = u64::from(player).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let mut roll = |n: u64| {
            dice ^= dice << 13;
            dice ^= dice >> 7;
            dice ^= dice << 17;
            (dice >> 20) % n
        };
        let (mut keys, mut far, mut playing) = (vec![], 0.0f32, vec![]);
        let place = |stage: &Stage| {
            let world = stage.world();
            world.transforms[world.nodes[world.play.hero.unwrap().index()].to_world.unwrap().index()].position
        };
        let first = place(&stage);
        for step in 0..number("MINUTES", 5) * 60_000 / STEP {
            if step % 15 == 0 && roll(3) == 0 {
                keys = vec![WAYS[if roll(3) == 0 { 0 } else { roll(4) as usize }]];
                keys.extend((roll(4) == 0).then(|| WAYS[roll(4) as usize]));
                keys.extend((roll(3) != 0).then(|| OTHERS[roll(6) as usize]));
            }
            let mut input = StepInput::default();
            keys.iter().for_each(|k| input.press_key(*k));
            // Every voice ends after two seconds.
            let mut report = VoiceReport::default();
            playing.retain(|(since, voice)| {
                let goes_on = step - since < 120;
                report.ended.extend((!goes_on).then_some(*voice));
                goes_on
            });
            for command in stage.step(STEP, &input, &report) {
                match command {
                    VoiceCommand::Start { voice, .. } => playing.push((step, voice)),
                    VoiceCommand::Stop { voice } => playing.retain(|p| p.1 != voice),
                    _ => {}
                }
            }
            let at = place(&stage);
            let times = stage.times();
            slowest.push((times.parts.iter().sum::<f32>(), format!("player {player}, step {step}, at {:.0} {:.0}: {times}", at[0], at[1])));
            if slowest.len() > 5000 {
                keep_slowest(&mut slowest);
            }
            assert!(at.iter().all(|x| x.is_finite()), "player {player}, step {step}: Donald is nowhere");
            stage.take_notes().iter().for_each(|note| println!("player {player}, step {step}, at {at:?}: {note}"));
            far = far.max((at[0] - first[0]).hypot(at[1] - first[1]));
        }
        println!("player {player}: up to {far:.0} away, now at {:?}, {} times behind the end of a list", place(&stage), stage.world().minds.beyond);
        for (why, n) in stage.stopped() {
            *stopped.entry(why.clone()).or_default() += n;
        }
    }
    keep_slowest(&mut slowest);
    slowest.iter().for_each(|(ms, what)| println!("slow: {ms:.1} ms, {what}"));
    for (why, n) in &stopped {
        println!("stopped {n} {why}");
    }
    assert!(stopped.is_empty(), "scripts stopped, and what they should have done after that does not happen: {stopped:?}");
}
