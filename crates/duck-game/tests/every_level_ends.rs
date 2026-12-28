//! Every level leads back to the map, the last one to the credits, with the right mark for what was reached and without a script that stops. `DUCK_DATA` names the
//! disc's data folder.
//!
//! Twenty levels end with one and the same script: Donald is put onto the plate at the end and presses the action, as a player would.
//! The four bosses have scripts of their own: there the actor that ends the level gets the behaviour in which it does so.

use duck_formats::description::Description;
use duck_game::level_start::{level_names, open, read_from, LevelStart};
use duck_game::stage::{steady_random, Stage};
use duck_seam::StepInput;
use osp_engine::ai::mind::{Behaviour, Broken, Mind};
use osp_engine::ai::variables::Variable;
use osp_engine::figure::{Figure, State};
use osp_engine::math::Vec3;
use osp_engine::scene::SceneNode;
use osp_engine::session::{Departure, Destination};
use osp_engine::sound::Bank;
use osp_engine::voice::VoiceReport;
use osp_engine::world::{custom, Actor, Content, Standard, World};
use osp_image::Id;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Who keeps what was reached, in every level: a list of numbers, each with 32 marks.
const KEEPER: u32 = 2;
const MARKS: usize = 4;
/// The space bar.
const ACTION: u8 = 57;

/// Level, number of the actor that ends it, which of its behaviours leaves, and the mark that says it was finished (from 1 on).
const ENDS: [(&str, u32, u32, usize); 24] = [
    ("trail", 12, 1, 1),
    ("brush", 12, 1, 2),
    ("Forest_1_B", 11, 1, 3),
    ("TheHike", 12, 1, 4),
    ("forest_chase", 130, 1, 5),
    ("forest_Boss", 13, 1, 6),
    ("sidewalk", 12, 1, 7),
    ("edge", 12, 1, 8),
    ("city_2_b", 12, 1, 9),
    ("roof", 12, 1, 10),
    ("city_chase", 10, 1, 11),
    ("city_boss", 7, 1, 12),
    ("Haunted_3_1", 12, 1, 13),
    ("Haunted_3_3", 12, 1, 14),
    ("Haunted_3_B", 13, 1, 15),
    ("Haunted_3_2", 12, 1, 16),
    ("Haunted_3_4", 9, 1, 17),
    ("Haunted_boss", 38, 1, 18),
    ("Inca_4_1", 13, 1, 19),
    ("inca_4_3", 13, 1, 20),
    ("inca_4_b", 13, 1, 21),
    ("inca_4_2", 12, 1, 22),
    ("inca_4_4", 12, 1, 23),
    ("inca_boss", 13, 2, 24),
];

fn of_number(w: &World, number: u32) -> Id<Actor> {
    let is_it = |a: &Actor| a.standard.as_ref().is_some_and(|s| s.number == number);
    Id::new(w.actors.iter().position(is_it).expect("an actor of this number") as u32)
}

fn mind(w: &World, actor: Id<Actor>) -> &Mind {
    w.actors[actor.index()].brain.as_ref().unwrap().mind.as_ref().unwrap()
}

fn give(w: &mut World, actor: Id<Actor>, ending: Id<Behaviour>) {
    let runner = w.actors[actor.index()].brain.as_mut().unwrap().mind.as_mut().unwrap().intelligence.as_mut().unwrap();
    runner.change(ending, &w.minds.behaviours);
}

/// Steps, the key pressed in the first of them, until the player leaves the level.
fn until_it_is_left(stage: &mut Stage, steps: usize, key: Option<u8>) -> Option<Departure> {
    (0..steps).find_map(|i| {
        let mut input = StepInput::default();
        key.filter(|_| i < 3).into_iter().for_each(|k| input.press_key(k));
        stage.step(16, &input, &VoiceReport::default());
        stage.world().session.departure.clone()
    })
}

enum Try {
    Animation(Id<State>),
    Place(Vec3),
}

fn parts_of(w: &World, actor: Id<Actor>) -> &Figure {
    w.actors[actor.index()].figure.as_ref().unwrap()
}

/// Puts an actor somewhere, whether it has a body or not.
fn put(w: &mut World, node: Id<SceneNode>, place: Vec3) {
    let id = w.actor_id(node);
    if w.actors[id.index()].mechanics.is_some() {
        return w.place_body(node, place);
    }
    for t in [w.nodes[node.index()].to_parent, w.nodes[node.index()].to_world] {
        w.transforms[t.unwrap().index()].set_position(place);
    }
}

fn has_mark(w: &World, n: usize) -> bool {
    let Variable::Array(all) = &mind(w, of_number(w, KEEPER)).variables[MARKS] else { panic!("no list of marks") };
    let Variable::Integer(word) = all[(n - 1) / 32] else { panic!("other marks") };
    word as u32 >> ((n - 1) % 32) & 1 != 0
}

/// The actor's behaviour with this number: they lie in a row in the level's files.
fn behaviour(start: &mut LevelStart, actor: Id<Actor>, n: u32) -> Id<Behaviour> {
    const SIZE: u32 = 0xc;
    let word = |start: &LevelStart, at: u32| u32::from_le_bytes(start.image.read(at).unwrap());
    let model = start.link.addr(Some(mind(&start.world, actor).model)).unwrap();
    let list = word(start, model);
    let (first, count) = (word(start, list), word(start, list + 4));
    assert!(n < count, "only {count} behaviours");
    let id = start.link.id::<Behaviour>(first + SIZE * n).unwrap();
    assert!(id.index() < start.world.minds.behaviours.len(), "a behaviour that nobody has read");
    id
}

/// Whether the level ends as it should, and what its scripts could not do. `broken`: what does not work in it.
fn end(data: &Path, (name, number, n, mark): (&str, u32, u32, usize), broken: Broken) -> (bool, BTreeMap<String, usize>) {
    let mut start = open(name, steady_random(), |path| read_from(data, path)).unwrap();
    let actor = of_number(&start.world, number);
    let is_boss = name.to_ascii_lowercase().ends_with("boss");
    let ending = behaviour(&mut start, actor, n);
    let node = start.world.actors[actor.index()].standard.as_ref().unwrap().node.unwrap();
    start.world.minds.broken = broken;
    let mut stage = Stage::begin(start, Bank::default(), 1.0 / 60.0).unwrap();
    assert!(!has_mark(stage.world(), mark), "{name}: finished from the start");
    let mut tries = 0;
    let departure = if is_boss {
        until_it_is_left(&mut stage, 20, None);
        let w = stage.world_mut();
        // Before the end of the fight it is switched off or does nothing as long as nobody sees it.
        w.activate(node);
        let parts = &mut w.actors[actor.index()];
        let standard = parts.standard.as_mut().unwrap();
        standard.custom &= !(custom::NO_LIMBS_UNSEEN | custom::STILL_UNSEEN | custom::NO_SCRIPT);
        standard.flags &= !Standard::SWITCHED_OFF;
        if name == "forest_Boss" {
            // The scene of the beginning is the same one. This says that the fight is over.
            parts.brain.as_mut().unwrap().mind.as_mut().unwrap().variables[2] = Variable::Byte(1);
        }
        give(w, actor, ending);
        let before = w.clone();
        // It leaves when one animation of it is over; the last boss's when it has flown to one place. Which one the script knows:
        // each of them gets its turn.
        let family = parts_of(w, actor).family.unwrap();
        let next = |s: &Id<State>| before.figures.states[s.index()].next;
        let states = std::iter::successors(before.figures.families[family.index()].first_state, next).map(Try::Animation);
        let places = before.points.iter().map(|p| Try::Place(p.position));
        let all: Vec<_> = if name == "inca_boss" { places.collect() } else { states.collect() };
        all.into_iter().find_map(|one| {
            let w = stage.world_mut();
            w.clone_from(&before);
            match one {
                Try::Animation(s) => {
                    w.figures.states[s.index()].clip?;
                    w.set_state(node, s);
                }
                Try::Place(p) => put(w, node, p),
            }
            tries += 1;
            until_it_is_left(&mut stage, 1200, None)
        })
    } else {
        // At first a scene holds him where he begins, and has to let him go.
        until_it_is_left(&mut stage, 900, None);
        (0..40).find_map(|_| {
            tries += 1;
            let w = stage.world_mut();
            let hero = w.play.hero.unwrap();
            let plate = w.transforms[w.nodes[node.index()].to_world.unwrap().index()].position;
            // Whoever walks comes from the sector beside it, and with that the plate wakes up.
            let there = w.actors[actor.index()].whereabouts.as_ref().unwrap().sector.unwrap();
            if w.hero_sector != Some(there) {
                let beside = w.nodes.iter().enumerate().find_map(|(i, n)| match n.content {
                    Content::Sector(s) if w.sectors[s.index()].awake.contains(&there) && i != there.index() => Some(Id::new(i as u32)),
                    _ => None,
                });
                let from = beside.unwrap_or(there);
                w.enter_sector(hero, from);
                let id = w.actor_id(hero);
                w.actors[id.index()].whereabouts.as_mut().unwrap().sector = Some(from);
            }
            w.place_body(hero, [plate[0], plate[1], plate[2] + 0.5]);
            until_it_is_left(&mut stage, 60, None).or_else(|| until_it_is_left(&mut stage, 90, Some(ACTION)))
        })
    };
    let w = stage.world();
    // The last boss, beaten for the first time, ends the game.
    let wanted = if name == "inca_boss" { &b"credits"[..] } else { b"MapMonde" };
    let (there, keeps) = match &departure {
        Some(Departure { to: Destination::Level(l), keeps_progress }) => (String::from_utf8_lossy(l).into_owned(), *keeps_progress),
        other => (format!("{other:?}"), false),
    };
    let is_right = keeps && there.as_bytes().eq_ignore_ascii_case(wanted);
    println!("{name}: leaves for {there} after {tries} tries, mark {mark}: {}, asked behind a list {} times, stopped {:?}", has_mark(w, mark), w.minds.beyond, stage.stopped());
    (is_right && has_mark(w, mark), stage.stopped())
}

#[test]
#[ignore = "needs the disc's files"]
fn every_level_ends() {
    let data = PathBuf::from(std::env::var("DUCK_DATA").expect("DUCK_DATA"));
    let names = level_names(&Description::parse(&read_from(&data, "Game.dsb").unwrap()).unwrap());
    // All but the menu, the credits and the map itself.
    assert_eq!(names.len(), ENDS.len() + 3);
    let mut failed = vec![];
    for of_level in ENDS {
        assert!(names.iter().any(|l| l.eq_ignore_ascii_case(of_level.0)), "{} is no level", of_level.0);
        let (is_right, stopped) = end(&data, of_level, Broken::default());
        if !is_right || !stopped.is_empty() {
            failed.push(of_level.0);
        }
    }
    assert!(failed.is_empty(), "do not end as they should: {failed:?}");
}

/// A fault that cost a player this level, put back: the script that ends it asks for a place behind the end of a list. The other one, the
/// bomb of the boss in the city, is in duck-host's `tests/passed_over.rs`: that needs the whole fight.
#[test]
#[ignore = "needs the disc's files"]
fn a_level_ends_although_its_scripts_cannot_do_everything() {
    let data = PathBuf::from(std::env::var("DUCK_DATA").expect("DUCK_DATA"));
    let level = ENDS.into_iter().find(|l| l.0 == "edge").unwrap();
    let (ends, stopped) = end(&data, level, Broken { ends_of_lists: true, ops: vec![] });
    assert!(ends && stopped.len() == 1 && stopped.keys().all(|why| why.contains("OutOfRange")), "{stopped:?}");
}
