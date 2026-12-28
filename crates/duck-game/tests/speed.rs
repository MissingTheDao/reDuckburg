//! How fast the game is, by the length of its steps: Donald runs and jumps on trail. `DUCK_DATA` names the data folder.

use duck_game::level_start::{open, read_from};
use duck_game::sounds::load;
use duck_game::stage::{steady_random, Stage};
use duck_seam::StepInput;
use osp_engine::math::Vec3;
use osp_engine::voice::VoiceReport;
use std::path::PathBuf;

const UP: u8 = 200;
/// The key X.
const JUMP: u8 = 45;

fn hero(stage: &Stage) -> Vec3 {
    let world = stage.world();
    let node = &world.nodes[world.play.hero.unwrap().index()];
    world.transforms[node.to_world.unwrap().index()].position
}

/// What a while of real time is worth.
#[derive(Debug)]
struct Speed {
    /// Meters run in three seconds, once at full speed.
    run: f32,
    /// Seconds from the ground to the ground, and how high.
    jump: f64,
    height: f32,
    /// Seconds on the game's clock, for each real one.
    clock: f64,
}

/// `rate`: steps in a second. `told`: how long the engine is told that a picture of the display lasts.
fn measure(rate: f64, told: f32, ms: impl Fn(u64) -> u32) -> Speed {
    let data = PathBuf::from(std::env::var("DUCK_DATA").expect("DUCK_DATA"));
    let start = open("trail", steady_random(), |path| read_from(&data, path)).unwrap();
    let sounds = load(&start.events, "english", |path| read_from(&data, path)).unwrap();
    let mut stage = Stage::begin(start, sounds.bank, told).unwrap();
    let mut count = 0;
    let mut go = |stage: &mut Stage, seconds: f64, keys: &[u8]| -> Vec<Vec3> {
        let mut input = StepInput::default();
        keys.iter().for_each(|k| input.press_key(*k));
        (0..(seconds * rate) as u64)
            .map(|_| {
                stage.step(ms(count), &input, &VoiceReport::default());
                count += 1;
                hero(stage)
            })
            .collect()
    };
    go(&mut stage, 3.0, &[]);
    let begun = stage.world().clock.now;
    let ground = hero(&stage)[2];
    let mut way = go(&mut stage, 0.15, &[JUMP]);
    way.extend(go(&mut stage, 2.0, &[]));
    let in_air = way.iter().filter(|p| p[2] > ground + 0.05).count();
    let height = way.iter().map(|p| p[2] - ground).fold(0.0, f32::max);
    go(&mut stage, 1.0, &[UP]);
    let from = hero(&stage);
    go(&mut stage, 1.5, &[UP]);
    let to = hero(&stage);
    let run = ((to[0] - from[0]).powi(2) + (to[1] - from[1]).powi(2)).sqrt() * 2.0;
    let clock = f64::from(stage.world().clock.now - begun) / 1000.0 / 4.65;
    Speed { run, jump: in_air as f64 / rate, height, clock }
}

/// Whole milliseconds that add up to real time.
fn real(rate: f64) -> impl Fn(u64) -> u32 {
    move |i| ((i + 1) as f64 * 1000.0 / rate) as u32 - (i as f64 * 1000.0 / rate) as u32
}

#[test]
#[ignore = "needs the disc's files"]
fn donald_is_as_fast_on_every_screen() {
    let usual = measure(60.0, 1.0 / 60.0, real(60.0));
    println!("60 steps a second: {usual:?}");
    for rate in [75.0, 100.0, 144.0, 175.0] {
        let other = measure(rate, (1.0 / rate) as f32, real(rate));
        println!("the original's rule on a screen of {rate} Hz: {other:?}");
        assert!((other.run / usual.run - 1.0).abs() < 0.01 && (other.clock - 1.0).abs() < 0.01, "{rate}: {other:?}");
        assert!((other.height / usual.height - 1.0).abs() < 0.05 && (other.jump - usual.jump).abs() < 0.03, "{rate}: {other:?}");
    }
}
