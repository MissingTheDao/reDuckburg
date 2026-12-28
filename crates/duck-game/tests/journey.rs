//! From level to level, as the scripts want it.
//! `DUCK_DATA=<the disc's Data folder> cargo test --release -p duck-game --test journey -- --ignored`

use duck_game::between::Sources;
use duck_game::journey::{first_passage, Journey, Start};
use duck_game::level_start::read_from;
use duck_seam::{Game, GamePad, StepCause, StepInput};
use osp_engine::ai::variables::Variable;
use osp_engine::draw::{DrawList, Item};
use osp_engine::voice::VoiceReport;

const ESCAPE: u8 = 1;
const RETURN: u8 = 28;
const JUMP: u8 = 45;
const HIT: u8 = 57;
const AHEAD: u8 = 200;

fn journey(level: &str) -> Journey {
    journey_with(level, Start::default())
}

fn journey_with(level: &str, start: Start) -> Journey {
    journey_without(None, level, start)
}

/// `missing`: a folder of the disc that is not there.
fn journey_without(missing: Option<&'static str>, level: &str, start: Start) -> Journey {
    let data = std::path::PathBuf::from(std::env::var("DUCK_DATA").expect("DUCK_DATA"));
    // On the disc the films lie beside the data.
    let films = data.parent().expect("a folder around it").join("Donald");
    let textures = read_from(&data, "Textures.cnt").unwrap();
    let sources = Sources {
        data: Box::new(move |path| match missing {
            Some(folder) if path.contains(folder) => Err(format!("{path} not found")),
            _ => read_from(&data, path),
        }),
        films: Box::new(move |path| read_from(&films, path)),
        textures,
        speech: "english".into(),
    };
    Journey::begin(level, first_passage(1007), start, sources).unwrap()
}

#[derive(Default)]
struct Seen {
    notes: Vec<String>,
    /// Steps between two levels, pictures of films, and how often all textures were changed.
    between: usize,
    film_pictures: usize,
    loaded: usize,
}

/// `keys` says what is held in a step.
fn play(journey: &mut Journey, steps: usize, keys: impl Fn(usize) -> Option<u8>) -> Seen {
    let mut seen = Seen::default();
    for step in 0..steps {
        let mut input = StepInput::default();
        keys(step).into_iter().for_each(|k| input.press_key(k));
        let stepped = journey.step(&StepCause { input, step_ms: 16, picture: 1.0 / 60.0, lost_ms: 0, voices: VoiceReport::default(), now: Default::default(), can_write: true, own: Default::default() });
        assert!(!stepped.end, "step {step}: {:?} {:?}", seen.notes, stepped.broken);
        seen.notes.extend(stepped.notes);
        seen.between += usize::from(journey.level().is_none());
        seen.film_pictures += stepped.pictures.len();
        seen.loaded += usize::from(stepped.assets.is_some());
        let mut list = DrawList::default();
        journey.draw(1.0, &mut list);
        assert!(!list.views.is_empty(), "nothing to see in step {step}");
    }
    seen
}

/// The player did not end it, so that must be told apart from a game that was left.
#[test]
#[ignore = "needs the disc"]
fn a_level_that_is_missing_on_the_way_is_told() {
    let mut journey = journey_without(Some("MapMonde"), "TRAIL", Start::default());
    for step in 0..1200 {
        let mut input = StepInput::default();
        match step {
            110..118 => input.press_key(HIT),
            180..188 => input.press_key(RETURN),
            _ => {}
        }
        let stepped = journey.step(&StepCause { input, step_ms: 16, picture: 1.0 / 60.0, lost_ms: 0, voices: VoiceReport::default(), now: Default::default(), can_write: true, own: Default::default() });
        if stepped.end {
            let why = stepped.broken.expect("why it ended");
            assert!(step > 180 && why.contains("MapMonde") && why.contains("not found"), "step {step}: {why}");
            return;
        }
    }
    panic!("nothing was missing");
}

/// The pad is pulled out while its stick is held: Donald must not run on by himself. And in again.
#[test]
#[ignore = "needs the disc"]
fn without_the_pad_he_stops_and_with_it_he_runs_again() {
    let mut journey = journey("trail");
    let mut go = |steps: usize, pad: Option<GamePad>| {
        for _ in 0..steps {
            let mut input = StepInput::default();
            input.pad = pad;
            let stepped = journey.step(&StepCause { input, step_ms: 16, picture: 1.0 / 60.0, lost_ms: 0, voices: VoiceReport::default(), now: Default::default(), can_write: true, own: Default::default() });
            assert!(!stepped.end);
        }
        let w = journey.level().unwrap().stage().world();
        w.transforms[w.nodes[w.play.hero.unwrap().index()].to_world.unwrap().index()].position
    };
    let far = |a: [f32; 3], b: [f32; 3]| (a[0] - b[0]).hypot(a[1] - b[1]);
    let held = Some(GamePad { axes: [0, 32767, 0], buttons: 0 });
    let begin = go(900, Some(GamePad::default()));
    let there = go(60, held);
    assert!(far(begin, there) > 2.0, "he runs: {begin:?} {there:?}");
    let stopped = go(60, None);
    let later = go(120, None);
    assert!(far(stopped, later) < 0.05, "he runs on: {stopped:?} {later:?}");
    // Back the way he came: ahead something stands in his way by now.
    let again = go(60, Some(GamePad { axes: [0, -32767, 0], buttons: 0 }));
    assert!(far(later, again) > 2.0, "he stands: {later:?} {again:?}");
}

/// The host presses Escape when the pad is gone, and goes by what the game says of itself: three steps from `first` on, counted from the
/// beginning of the place, and again after a second. How many steps had the key, and in which one the menu was open.
fn without_a_pad(level: &str, first: usize) -> (usize, Option<usize>) {
    let mut journey = journey_with(level, Start { escape_ends: false, ..Start::default() });
    let mut step_with = |key: Option<u8>| {
        let mut input = StepInput::default();
        key.into_iter().for_each(|k| input.press_key(k));
        let stepped = journey.step(&StepCause { input, step_ms: 16, picture: 1.0 / 60.0, lost_ms: 0, voices: VoiceReport::default(), now: Default::default(), can_write: true, own: Default::default() });
        assert!(!stepped.end, "{level}: {:?}", stepped.broken);
        let is_there = journey.level().is_some() && journey.name().eq_ignore_ascii_case(level);
        (is_there, journey.is_played(), journey.level().is_some_and(|l| l.stage().world().play.is_paused))
    };
    // A film may come first, and the key ends it; that is the player's.
    let mut films = 0;
    while !step_with((films > 60 && films % 40 < 4).then_some(RETURN)).0 {
        films += 1;
        assert!(films < 20_000, "{level} never begins");
    }
    let (mut presses, mut opened, mut is_played) = (0, None, false);
    for step in 0..3000 {
        let is_pressed = step >= first && is_played && (step - first) % 60 < 3;
        presses += usize::from(is_pressed);
        let (is_there, played, is_paused) = step_with(is_pressed.then_some(1));
        assert!(is_there, "{level} was left in step {step}");
        is_played = played;
        opened = opened.or(is_paused.then_some(step));
        assert!(opened.is_none() || is_paused, "{level}: opened in step {opened:?} and closed in {step}");
    }
    (presses, opened)
}

#[test]
#[ignore = "needs the disc"]
fn the_menu_opens_by_the_key_only_where_somebody_plays() {
    for level in ["trail", "city_2_b", "Haunted_3_1", "inca_boss"] {
        let (presses, opened) = without_a_pad(level, 60);
        println!("{level}: {presses} steps with the key, open in step {opened:?}");
        assert!(presses > 0 && opened.is_some(), "{level}");
    }
    for level in ["MapMonde", "credits"] {
        assert_eq!(without_a_pad(level, 60), (0, None), "{level}");
    }
}

/// In a scene the key does nothing, however often it comes: the scene is as long as without it.
#[test]
#[ignore = "needs the disc"]
fn a_scene_does_not_hear_the_key() {
    let [often, late] = [60, 1500].map(|first| without_a_pad("inca_boss", first).1.expect("the menu opens"));
    assert!(often > 1500 && often.abs_diff(late) <= 60, "{often} {late}");
}

#[test]
#[ignore = "needs the disc"]
fn yes_in_the_well_leads_to_the_map() {
    let mut journey = journey("TRAIL");
    let first = play(&mut journey, 10, |_| Some(JUMP));
    assert_eq!((journey.name(), first.between, first.loaded), ("trail", 3, 2), "{:?}", first.notes);

    let answer = |step| match step {
        100..108 => Some(HIT),
        170..178 => Some(RETURN),
        _ => None,
    };
    let seen = play(&mut journey, 1200, answer);
    assert_eq!(journey.name(), "MapMonde", "{:?}", seen.notes);
    assert_eq!((seen.loaded, seen.film_pictures), (2, 0), "the picture and the map: the introduction is only for who comes from no level");
    let map = journey.level().expect("on the map").stage();
    assert_eq!(map.world().session.level, b"MapMonde");
    // Nobody's script stops there.
    assert!(map.stopped().is_empty(), "{:?}", map.stopped());
}

#[test]
#[ignore = "needs the disc"]
fn a_new_player_sees_the_introduction_before_the_map() {
    let mut journey = journey("MapMonde");
    // It is not watched to its end. The key stays down into the level, where a new press would end the program.
    let seen = play(&mut journey, 400, |step| (step >= 200).then_some(ESCAPE));
    assert!(seen.film_pictures > 10, "{} pictures of it", seen.film_pictures);
    assert_eq!((journey.name(), seen.loaded), ("MapMonde", 3), "the film, the picture, the map");
}

/// The publisher's picture and film before the menu: 1.5 s and 708 pictures, 30 in a second. A machine that loses three steps of four sees
/// a quarter of the pictures, but is as far as the sound.
#[test]
#[ignore = "needs the disc"]
fn a_film_catches_up_the_time_that_was_lost() {
    for (lost_ms, step) in [(0, 1.0 / 60.0), (50, 0.05 + 1.0 / 60.0)] {
        let mut journey = journey("Menu");
        let (mut steps, mut pictures) = (0, 0);
        while journey.level().is_none() {
            let cause = StepCause {
                input: StepInput::default(),
                step_ms: 16,
                picture: 1.0 / 60.0,
                lost_ms,
                voices: VoiceReport::default(),
                now: Default::default(),
                can_write: true,
                own: Default::default(),
            };
            pictures += journey.step(&cause).pictures.len();
            steps += 1;
            assert!(steps < 2000);
        }
        let seconds = f64::from(steps) * step;
        assert!((seconds - 25.1).abs() < 0.4, "{seconds} s with {lost_ms} ms lost");
        assert!(if lost_ms == 0 { pictures > 700 } else { (330..370).contains(&pictures) }, "{pictures} pictures with {lost_ms} ms lost");
    }
}

#[test]
#[ignore = "needs the disc"]
fn escape_ends_the_program_only_where_a_level_is_tried_out() {
    for escape_ends in [true, false] {
        let mut journey = journey_with("trail", Start { escape_ends, ..Start::default() });
        play(&mut journey, 30, |_| None);
        let mut input = StepInput::default();
        input.press_key(ESCAPE);
        let cause = StepCause { input, step_ms: 16, picture: 1.0 / 60.0, lost_ms: 0, voices: VoiceReport::default(), now: Default::default(), can_write: true, own: Default::default() };
        assert_eq!(journey.step(&cause).end, escape_ends);
    }
}

#[test]
#[ignore = "needs the disc"]
fn what_is_held_while_a_level_is_read_is_no_new_press() {
    let mut journey = journey("trail");
    while journey.level().is_none() {
        play(&mut journey, 1, |_| Some(JUMP));
    }
    let controls = &journey.level().unwrap().stage().world().controls;
    assert!(controls.iter().any(|c| c.held == 2) && controls.iter().all(|c| c.held != 1), "looked at twice");
}

#[test]
#[ignore = "needs the disc"]
fn the_last_life_leads_to_the_map() {
    let mut journey = journey("Haunted_3_2");
    let seen = play(&mut journey, 3000, |step| Some(if step % 600 < 590 { AHEAD } else { ESCAPE }).filter(|k| *k != ESCAPE));
    println!("{:?}, {} pictures of films", seen.notes, seen.film_pictures);
    assert!(seen.film_pictures > 10, "the film of the lost game");
}

/// Set by hand before the first step: that the last boss is beaten, which his script remembers in its third variable. All that
/// follows does the game itself.
#[test]
#[ignore = "needs the disc"]
fn the_last_boss_leads_over_the_ending_and_the_credits_to_the_map() {
    const BOSS: i32 = 13;
    const IS_BEATEN: usize = 2;
    let mut journey = journey("inca_boss");
    while journey.level().is_none() {
        play(&mut journey, 1, |_| None);
    }
    let world = journey.world_mut().unwrap();
    let boss = world.actor_ids().find(|a| world.actors[a.index()].standard.as_ref().is_some_and(|s| s.number as i32 == BOSS));
    let mind = world.actors[boss.unwrap().index()].brain.as_mut().unwrap().mind.as_deref_mut().unwrap();
    assert_eq!(mind.variables[IS_BEATEN], Variable::Byte(0));
    mind.variables[IS_BEATEN] = Variable::Byte(1);

    let until = |journey: &mut Journey, level: &str| {
        let (mut films, mut steps) = (0, 0);
        while journey.name() != level || journey.level().is_none() {
            films += play(journey, 60, |_| None).film_pictures;
            steps += 60;
            assert!(steps < 40_000, "still in {}", journey.name());
        }
        let stopped = journey.level().unwrap().stage().stopped();
        assert!(stopped.is_empty(), "{level}: {stopped:?}");
        println!("{level} after {steps} steps, {films} pictures of films");
        films
    };
    let widest = |journey: &mut Journey| {
        let mut list = DrawList::default();
        journey.draw(1.0, &mut list);
        list.widest
    };
    assert!(until(&mut journey, "credits") > 1000, "the ending is shown");
    assert_eq!(widest(&mut journey), Some(1.6), "their wall ends there");
    assert_eq!(until(&mut journey, "MapMonde"), 0, "the introduction is not shown again");
    assert_eq!(widest(&mut journey), None);
}

#[test]
#[ignore = "needs the disc"]
fn the_program_begins_with_the_publisher_and_the_logo() {
    let mut journey = journey("Menu");
    let picture = play(&mut journey, 90, |_| None);
    assert_eq!((picture.loaded, picture.film_pictures, picture.notes.len()), (1, 0, 0));
    let film = play(&mut journey, 60, |_| None);
    assert!(film.film_pictures > 5, "{} pictures of the logo", film.film_pictures);
    // One key for each of the two.
    let mut journey = journey_with("Menu", Start::default());
    let seen = play(&mut journey, 60, |step| (step % 10 > 5).then_some(RETURN));
    assert_eq!((journey.name(), seen.loaded), ("Menu", 4), "the picture, the film, the picture of the menu, the menu");
}

#[test]
#[ignore = "needs the disc"]
fn without_a_kept_game_load_is_faint() {
    let mut journey = journey("trail");
    play(&mut journey, 800, |step| (600..606).contains(&step).then_some(ESCAPE));
    let mut list = DrawList::default();
    journey.draw(1.0, &mut list);
    let strength = |item: &Item| list.vertices[list.indices[item.indices.start as usize] as usize].color.0[3];
    let mut strengths: Vec<u8> = list.views.last().unwrap().items.iter().map(strength).collect();
    strengths.dedup();
    assert_eq!(strengths, [0xff, 90, 0xff]);
}

/// The host keeps this picture for a while, see `duck_host::hold`. At the start of the program nobody waits.
#[test]
#[ignore = "needs the disc"]
fn the_picture_before_a_level_can_be_kept() {
    use duck_seam::Loading;
    let mut journey = journey("TRAIL");
    let (mut seen, mut begun) = (vec![], false);
    for step in 0..1200 {
        let loading = journey.loading();
        assert!(begun || loading == Loading::No, "the program has just started");
        if loading != Loading::No {
            seen.push(loading);
            let ends = |journey: &mut Journey, share| {
                let mut list = DrawList { loading: share, ..DrawList::default() };
                journey.draw(1.0, &mut list);
                list.vertices.iter().map(|v| v.pos[0]).collect::<Vec<_>>()
            };
            assert_ne!(ends(&mut journey, Some(0.25)), ends(&mut journey, Some(0.5)), "the bar shows the time");
            assert!(journey.is_loading());
            let mut last = |loading_darkness| {
                let mut list = DrawList { loading_darkness, ..DrawList::default() };
                journey.draw(1.0, &mut list);
                (list.vertices.len(), list.vertices.last().unwrap().color.0)
            };
            let ((as_it_is, _), (dark, color)) = (last(0.0), last(1.0));
            assert_eq!((dark - as_it_is, color), (4, [0, 0, 0, 255]), "black over all of it");
        }
        play(&mut journey, 1, |_| match step {
            110..118 => Some(HIT),
            180..188 => Some(RETURN),
            _ => None,
        });
        let is_there = journey.level().is_some();
        assert!(loading != Loading::Ready || is_there, "ready was too early");
        begun |= is_there;
        if is_there && !seen.is_empty() {
            assert_eq!(journey.name(), "MapMonde");
            assert_eq!(seen, [Loading::Reads, Loading::Reads, Loading::Ready]);
            return;
        }
    }
    panic!("nobody left the level");
}
