//! How often a wide picture shows that the game's own camera is not as wide: actors at the sides that wait to be seen.
//! `DUCK_DATA=<the disc's Data folder> cargo test --release -p duck-game --test sides -- --ignored --nocapture`

use duck_game::level_start::{open, read_from};
use duck_game::sounds::load;
use duck_game::stage::{steady_random, Stage};
use duck_seam::StepInput;
use osp_engine::voice::VoiceReport;
use std::collections::BTreeMap;

const AHEAD: u8 = 200;
const BACK: u8 = 208;
const LEFT: u8 = 203;
const RIGHT: u8 = 205;
const JUMP: u8 = 45;

/// Steps in one go: how long somebody stood there, by whether something of it is drawn.
#[derive(Default)]
struct Times {
    frozen: Vec<usize>,
    missing: Vec<usize>,
}

fn told(times: &mut [usize]) -> String {
    times.sort_unstable();
    let seconds = |steps: usize| steps as f32 / 60.0;
    match times {
        [] => "never".into(),
        [.., longest] => {
            let longest = seconds(*longest);
            format!("{} times, half of them longer than {:.1} s, at most {longest:.1} s", times.len(), seconds(times[times.len() / 2]))
        }
    }
}

#[test]
#[ignore = "needs the disc; prints numbers"]
fn who_waits_at_the_sides_of_a_wide_picture() {
    let data = std::path::PathBuf::from(std::env::var("DUCK_DATA").expect("DUCK_DATA"));
    let read = |path: &str| read_from(&data, path);
    // 16:9 and 21:9 against 4:3.
    for (name, width) in [("16:9", 4.0 / 3.0), ("21:9", 3440.0 / 1440.0 * 0.75)] {
        for level in ["trail", "roof", "inca_4_1"] {
            let start = open(level, steady_random(), read).unwrap();
            let bank = load(&start.events, "english", read).unwrap().bank;
            let mut stage = Stage::begin(start, bank, 1.0 / 60.0).unwrap();
            let (mut times, mut since) = (Times::default(), BTreeMap::new());
            let (mut who, mut steps_with) = (std::collections::BTreeSet::new(), 0);
            const STEPS: usize = 10_800;
            for step in 0..STEPS {
                let mut input = StepInput::default();
                for key in [&[AHEAD][..], &[AHEAD, LEFT], &[AHEAD], &[AHEAD, RIGHT], &[], &[BACK], &[RIGHT], &[LEFT]][step / 120 % 8] {
                    input.press_key(*key);
                }
                if step % 120 > 100 {
                    input.press_key(JUMP);
                }
                stage.step(16, &input, &VoiceReport::default());
                let now: BTreeMap<_, _> = stage.world().waiting_at_the_sides(width).into_iter().map(|(n, f)| (n.index(), f)).collect();
                steps_with += usize::from(!now.is_empty());
                who.extend(now.keys().copied());
                since.retain(|node, (begin, is_frozen)| {
                    let goes_on = now.get(node) == Some(is_frozen);
                    if !goes_on {
                        if *is_frozen { &mut times.frozen } else { &mut times.missing }.push(step - *begin);
                    }
                    goes_on
                });
                for (node, is_frozen) in now {
                    since.entry(node).or_insert((step, is_frozen));
                }
            }
            for (begin, is_frozen) in since.into_values() {
                if is_frozen { &mut times.frozen } else { &mut times.missing }.push(STEPS - begin);
            }
            println!("{level} {name}: {} actors, in {:.1} % of the steps", who.len(), steps_with as f32 * 100.0 / STEPS as f32);
            println!("    frozen: {}", told(&mut times.frozen));
            println!("    not drawn: {}", told(&mut times.missing));
        }
    }
}
