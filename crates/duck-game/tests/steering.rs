//! The player steers Donald on a level from the disc: with the pad and with the keys. `DUCK_DATA` names the data folder.

use duck_game::level_start::{open, read_from};
use duck_game::sounds::load;
use duck_game::stage::{steady_random, Stage};
use duck_seam::{GamePad, StepInput};
use osp_engine::math::Vec3;
use osp_engine::voice::VoiceReport;
use std::path::PathBuf;

const UP: u8 = 200;
const STEP: u32 = 17;

fn hero(stage: &Stage) -> Vec3 {
    let world = stage.world();
    let node = &world.nodes[world.play.hero.unwrap().index()];
    world.transforms[node.to_world.unwrap().index()].position
}

/// Where Donald is after a while with the devices held as `input` says.
fn play(level: &str, input: &StepInput, steps: usize) -> (Vec3, Vec3) {
    let data = PathBuf::from(std::env::var("DUCK_DATA").expect("DUCK_DATA"));
    let start = open(level, steady_random(), |path| read_from(&data, path)).unwrap();
    let sounds = load(&start.events, "english", |path| read_from(&data, path)).unwrap();
    let mut stage = Stage::begin(start, sounds.bank, 1.0 / 60.0).unwrap();
    for _ in 0..120 {
        stage.step(STEP, &StepInput::default(), &VoiceReport::default());
    }
    let first = hero(&stage);
    for i in 0..steps {
        stage.step(STEP, input, &VoiceReport::default());
        if i % 60 == 0 {
            let world = stage.world();
            let stick = &world.minds.stick;
            println!("  {i}: {:?}, stick {:.1} {:?}, scene hidden {}", hero(&stage), stick.strength, stick.way, world.play.is_paused);
        }
    }
    for (why, n) in stage.stopped() {
        println!("  stopped {n} {why}");
    }
    (first, hero(&stage))
}

#[test]
#[ignore = "needs the disc's files"]
fn donald_goes_where_the_player_wants() {
    let level = std::env::var("LEVEL").unwrap_or("trail".into());
    let mut keys = StepInput::default();
    keys.press_key(UP);
    let mut pad = StepInput::default();
    pad.pad = Some(GamePad { axes: [0, -32767, 0], buttons: 0 });
    let far = |(a, b): (Vec3, Vec3)| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt();
    let still = far(play(&level, &StepInput::default(), 300));
    let by_keys = far(play(&level, &keys, 300));
    let by_pad = far(play(&level, &pad, 300));
    println!("moved {still} alone, {by_keys} by keys, {by_pad} by pad");
    assert!(still < 0.5 && by_keys > 3.0 && by_pad > 3.0);
}
