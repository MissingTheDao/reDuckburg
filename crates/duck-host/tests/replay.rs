//! A play and its replay are the same in every step, across a change of level too; and a game that was begun is there again after
//! the program has started anew, from a real folder.
//! `DUCK_DATA=<the disc's Data folder> cargo test --release -p duck-host --test replay -- --ignored`

use duck_game::between::Sources;
use duck_game::disk::Found;
use duck_game::journey::{first_passage, Journey, Start, FIRST_LEVEL};
use duck_game::level_start::read_from;
use duck_game::recorded_start;
use duck_host::keep::{Entry, Folder};
use duck_host::record::{Play, Recorder};
use duck_seam::{Game, GamePad, StepCause, StepInput};
use duck_settings::{Preset, Settings};
use osp_engine::voice::{VoiceCommand, VoiceId, VoiceReport};

fn journey() -> Journey {
    begin("trail", 123_456, Start { escape_ends: true, ..Start::default() })
}

fn begin(level: &str, seed: u32, start: Start) -> Journey {
    let data = std::path::PathBuf::from(std::env::var("DUCK_DATA").expect("DUCK_DATA"));
    let films = data.parent().unwrap().join("Donald");
    let textures = read_from(&data, "Textures.cnt").unwrap();
    let sources = Sources {
        data: Box::new(move |path| read_from(&data, path)),
        films: Box::new(move |path| read_from(&films, path)),
        textures,
        speech: "english".into(),
    };
    Journey::begin(level, first_passage(seed), start, sources).unwrap()
}

/// Leaves trail by the well, then runs about at random on the map, now with keys, now with a pad.
fn input(step: usize, dice: &mut u64) -> StepInput {
    let mut input = StepInput::default();
    match step {
        110..118 => input.press_key(57),
        180..188 => input.press_key(28),
        0..600 => {}
        _ => {
            if step % 20 == 0 {
                *dice = dice.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            }
            if *dice >> 50 & 1 == 0 {
                input.press_key([200, 208, 203, 205][(*dice >> 40) as usize % 4]);
            } else {
                input.pad = Some(GamePad { axes: [(*dice >> 33) as i16, -30000, 0], buttons: (*dice >> 60 & 2) as u32 });
            }
        }
    }
    input
}

/// The head of a play has the settings and the start in one row of names. If two were the same, only the first would be found.
#[test]
fn no_line_of_the_head_has_the_name_of_another() {
    let start = Start { exact_brightness: true, more_keys_end_films: true, ..Start::default() };
    let settings = Settings::new(Preset::Modern).recorded();
    let of_start = recorded_start::lines(&start);
    let names: Vec<&str> = settings.iter().chain(&of_start).map(|l| l.0).collect();
    let once: std::collections::BTreeSet<&&str> = names.iter().collect();
    assert_eq!(once.len(), names.len(), "{names:?}");

    let head: Vec<(&str, String)> = settings.into_iter().chain(of_start).collect();
    let file = Recorder::begin(vec![], &head).unwrap().end().unwrap();
    let play = Play::parse(&String::from_utf8(file).unwrap()).unwrap();
    assert_eq!(recorded_start::read(&play.head), Some(start));
}

#[test]
#[ignore = "needs the disc"]
fn a_replay_is_the_play() {
    const STEPS: usize = 2000;
    let is_compared = |step: usize| step % 50 == 0 || step + 1 == STEPS;
    let mut first = journey();
    let mut recorder = Recorder::begin(vec![], &[("level", "trail".into())]).unwrap();
    let (mut dice, mut playing) = (1u64, Vec::<(usize, VoiceId)>::new());
    let (mut commands, mut worlds) = (vec![], vec![]);
    for step in 0..STEPS {
        // What the mixer would say: everything ends after two seconds.
        let mut voices = VoiceReport::default();
        playing.retain(|(since, voice)| {
            let goes_on = step - since < 120;
            voices.ended.extend((!goes_on).then_some(*voice));
            goes_on
        });
        let cause = StepCause { input: input(step, &mut dice), step_ms: 16, picture: 1.0 / 60.0, lost_ms: 0, voices, now: Default::default(), can_write: true, own: Default::default() };
        recorder.note(&cause, None).unwrap();
        let stepped = first.step(&cause);
        assert!(!stepped.end, "{:?}", stepped.notes);
        let begun = stepped.voices.iter().filter_map(|v| if let VoiceCommand::Start { voice, .. } = v { Some((step, *voice)) } else { None });
        playing.extend(begun);
        commands.push(stepped.voices);
        if is_compared(step) {
            worlds.push(first.level().map(|l| l.stage().world().clone()));
        }
    }
    assert_eq!(first.name(), "MapMonde", "the play went from level to level");

    let file = recorder.end().unwrap();
    println!("{STEPS} steps in {} bytes", file.len());
    let play = Play::parse(&String::from_utf8(file).unwrap()).unwrap();
    assert_eq!(play.steps.len(), STEPS);
    let (mut again, mut worlds) = (journey(), worlds.into_iter());
    for (step, cause) in play.steps.iter().enumerate() {
        assert!(again.step(cause).voices == commands[step], "other sounds in step {step}");
        if is_compared(step) {
            let world = again.level().map(|l| l.stage().world());
            assert!(world == worlds.next().unwrap().as_ref(), "another world after step {step}");
        }
    }
}

/// Out of trail and from the map into it again, with the stick pushed until the button is pressed: from then on nobody reads the stick, and
/// what is left of the push goes along. (By the well nothing does, there Donald's scripts let go of the stick.) A play that was recorded with
/// that is the same again in every step. One that does not say in its head that the stick goes along is from before it did, and begins trail
/// without.
#[test]
#[ignore = "needs the disc"]
fn the_stick_goes_along_only_in_plays_that_say_so() {
    const STEPS: usize = 1500;
    const HIT: u32 = 1;
    const LINE: &str = "stick_goes_along";
    let start = Start { escape_ends: true, ..Start::default() };
    let mut recorder = Recorder::begin(vec![], &recorded_start::lines(&start)).unwrap();
    let causes: Vec<StepCause> = (0..STEPS)
        .map(|step| {
            let mut input = StepInput::default();
            match step {
                110..118 => input.press_key(57),
                180..188 => input.press_key(28),
                594..600 => input.pad = Some(GamePad { axes: [0, -20_000, 0], buttons: 0 }),
                600..606 => input.pad = Some(GamePad { axes: [0; 3], buttons: HIT }),
                _ => {}
            }
            let voices = VoiceReport::default();
            StepCause { input, step_ms: 16, picture: 1.0 / 60.0, lost_ms: 0, voices, now: Default::default(), can_write: true, own: Default::default() }
        })
        .collect();
    causes.iter().for_each(|cause| recorder.note(cause, None).unwrap());
    let play = Play::parse(&String::from_utf8(recorder.end().unwrap()).unwrap()).unwrap();
    assert_eq!(play.steps.len(), STEPS);
    assert!(play.head.iter().any(|(name, _)| name == LINE));
    let from_before: Vec<_> = play.head.iter().filter(|(name, _)| name != LINE).cloned().collect();

    let mut first = begin("trail", 123_456, start);
    let mut again = begin("trail", 123_456, recorded_start::read(&play.head).unwrap());
    let mut old = begin("trail", 123_456, recorded_start::read(&from_before).unwrap());
    let (mut visits, mut steps, mut others) = (vec![], 0, vec![]);
    for (step, (cause, replayed)) in causes.iter().zip(&play.steps).enumerate() {
        assert!(!first.step(cause).end && !again.step(replayed).end && !old.step(replayed).end, "step {step}");
        let world = |journey: &Journey| journey.level().map(|l| l.stage().world().clone());
        let now = world(&first);
        assert!(world(&again) == now, "another world after step {step}");
        if now.is_none() {
            steps = 0;
            continue;
        }
        if steps == 0 {
            visits.push(first.name().to_ascii_lowercase());
        }
        steps += 1;
        if world(&old) != now {
            others.push((visits.len(), steps));
        }
    }
    println!("{visits:?}, {steps} steps in the last; other without the line: {} steps, first {:?}, last {:?}", others.len(), others.first(), others.last());
    assert_eq!(visits, ["trail", "mapmonde", "trail"]);
    assert_eq!(others.first(), Some(&(3, 1)), "the stick made no difference where it goes along");
}

/// Makes one new game through the menu, and carries out on the disk what comes of it.
#[test]
#[ignore = "needs the disc"]
fn a_new_game_is_there_after_a_new_start() {
    let root = std::env::temp_dir().join(format!("reduckburg-games-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let folder = Folder::new(root.clone());
    let begin = || {
        let (found, notes) = folder.found();
        assert_eq!(notes, Vec::<String>::new());
        let found = found.into_iter().map(|Entry { path, bytes, when }| Found { path, bytes, when }).collect();
        begin(FIRST_LEVEL, 7, Start { found, ..Start::default() })
    };
    let mut journey = begin();
    // Return now and then: it ends the logo, and takes ENGLISH, NEW GAME, the name that is there, and the answer.
    for step in 0..6000 {
        let mut input = StepInput::default();
        if step % 180 < 6 {
            input.press_key(28);
        }
        let voices = VoiceReport::default();
        let stepped = journey.step(&StepCause { input, step_ms: 16, picture: 1.0 / 60.0, lost_ms: 0, voices, now: Default::default(), can_write: true, own: Default::default() });
        stepped.files.iter().for_each(|change| folder.carry_out(change).unwrap());
        if journey.name() == "MapMonde" && journey.level().is_some() {
            break;
        }
    }
    assert_eq!(journey.name(), "MapMonde", "the game has begun");
    let games = |journey: &Journey| journey.level().unwrap().stage().world().session.games.iter().map(|g| g.letters().to_vec()).collect::<Vec<_>>();
    let begun = games(&journey);
    assert_eq!(begun, [b"AAA"]);
    drop(journey);

    let mut again = begin();
    while again.level().is_none() {
        let voices = VoiceReport::default();
        let input = StepInput::default();
        again.step(&StepCause { input, step_ms: 16, picture: 1.0 / 60.0, lost_ms: 0, voices, now: Default::default(), can_write: true, own: Default::default() });
    }
    let games = games(&again);
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(games, begun);
}
