//! Pictures between two steps: everything lies on its way, and what is put elsewhere is there at once.
//! `DUCK_DATA=<the disc's Data folder> cargo test --release -p duck-game --test moments -- --ignored`

use duck_game::level_start::{open, read_from};
use duck_game::sounds::load;
use duck_game::stage::{steady_random, Stage};
use duck_seam::StepInput;
use osp_engine::math::Vec3;
use osp_engine::voice::VoiceReport;

/// Of all nodes; what has no place in the world counts as standing still.
fn places(stage: &Stage) -> Vec<Vec3> {
    let world = stage.world();
    world.nodes.iter().map(|n| n.to_world.map_or([0.0; 3], |t| world.transforms[t.index()].position)).collect()
}

fn apart(a: Vec3, b: Vec3) -> f32 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt()
}

#[test]
#[ignore = "needs the disc"]
fn nothing_jumps_between_two_steps() {
    /// Up: Donald runs into the beam in Inca and into the hole in Haunted, and both levels begin again.
    const AHEAD: u8 = 200;
    let data = std::path::PathBuf::from(std::env::var("DUCK_DATA").expect("DUCK_DATA"));
    let read = |path: &str| read_from(&data, path);
    let (mut blended, mut cuts, mut beginnings) = (0, 0, 0);
    for level in ["trail", "inca_4_1", "Haunted_3_2"] {
        let start = open(level, steady_random(), read).unwrap();
        let bank = load(&start.events, "english", read).unwrap().bank;
        let mut stage = Stage::begin(start, bank, 1.0 / 60.0).unwrap();
        let mut input = StepInput::default();
        input.press_key(AHEAD);
        let mut before = places(&stage);
        for step in 0..1000 {
            stage.step(16, &input, &VoiceReport::default());
            let after = places(&stage);
            // The level began again before this step: nothing may lie between the end of the old run and the new beginning.
            let begins = stage.world().play.steps == 2 && step > 0;
            beginnings += usize::from(begins);
            for t in [0.0, 0.34, 0.68] {
                stage.show_moment(t);
                for (i, now) in places(&stage).into_iter().enumerate() {
                    let way = apart(before[i], after[i]);
                    let is_there = now == after[i];
                    let done = apart(before[i], now);
                    if begins {
                        assert!(is_there || apart(now, after[i]) <= 2.01, "{level} {step} {i}: {now:?} on the way from the old run");
                        continue;
                    }
                    assert!(is_there || way <= 2.01 && (done - way * t).abs() < 0.001 + way * 0.01, "{level} {step} {i}: {done} of {way} at {t}");
                    blended += usize::from(!is_there);
                    cuts += usize::from(is_there && way > 2.0);
                }
            }
            stage.show_moment(1.0);
            assert!(places(&stage) == after, "{level} {step}: the last moment is the step itself");
            before = after;
        }
    }
    println!("{blended} places between two steps, {cuts} cuts, {beginnings} new beginnings");
    assert!(blended > 10_000 && cuts > 10 && beginnings >= 2);
}
