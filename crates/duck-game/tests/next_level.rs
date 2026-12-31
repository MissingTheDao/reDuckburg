//! From level to level: what was reached and what the player set go along.

use duck_formats::archive::Archive;
use duck_formats::description::Description;
use duck_game::level_start::{level_names, open, read_from};
use duck_game::loading::{LoadingPicture, CREDITS, MAP};
use osp_engine::ai::mind::{Adjustment, Stick};
use osp_engine::dynamics::contact::Contact;
use osp_engine::dynamics::step::Search;
use osp_engine::parts::Occasion;
use osp_engine::progress::Passage;
use osp_engine::random::Random;
use osp_engine::scene::SceneNode;
use osp_engine::session::{Departure, Destination, Session};
use osp_engine::sound::Dice;
use osp_engine::steps::{Game, Script};
use osp_engine::transform::Transform;
use osp_engine::world::World;
use osp_image::Id;
use std::path::PathBuf;

/// Nobody moves here, only minds begin.
struct Still;

impl Search for Still {
    fn contacts(&mut self, _: &World, _: Id<SceneNode>, _: &Transform, _: &Transform, _: usize) -> Vec<Contact> {
        vec![]
    }
}

impl Game for Still {
    fn run_script(&mut self, _: &mut World, _: Id<SceneNode>, _: Script) -> bool {
        false
    }
    fn start_brain(&mut self, world: &mut World, node: Id<SceneNode>, occasion: Occasion) {
        world.start_mind(node, occasion);
    }
}

/// Bytes that nothing in a level has by itself.
/// Of a stick that somebody adjusted.
const STICK: Adjustment = Adjustment { rest: [3, -4], reach: [[-90, 80], [-70, 100]] };

fn reached(length: usize, seed: usize) -> Vec<u8> {
    (0..length).map(|i| (i * 7 + seed * 31 + 1) as u8).collect()
}

/// As the original has it before its first step.
fn first_step(world: &World, name: &str) {
    assert_eq!((world.play.steps, world.clock.now, world.clock.step, world.clock.cycles), (1, 0, 16, [0; 14]), "{name}");
    // All sectors are shown, and the hero is the last in his row, without anybody's doing.
    let sectors = world.sector_root.unwrap();
    let all = std::iter::once(sectors).chain(world.children(sectors));
    assert!(all.into_iter().all(|n| world.nodes[n.index()].drawing | 0x1000_0000 == u32::MAX), "{name}: hidden sectors");
    assert_eq!(world.children(world.loose.unwrap()).last(), world.play.hero, "{name}");
}

fn wish(world: &mut World, to: &str, keeps_progress: bool) {
    world.session.departure = Some(Departure { to: Destination::from_name(to.as_bytes()), keeps_progress });
}

#[test]
#[ignore = "needs the disc's files"]
fn what_was_reached_goes_from_level_to_level() {
    let data = PathBuf::from(std::env::var("DUCK_DATA").expect("DUCK_DATA"));
    let names = level_names(&Description::parse(&read_from(&data, "Game.dsb").unwrap()).unwrap());
    let begin = |name: &str, random: Random| {
        let start = open(name, random, |path| read_from(&data, path)).unwrap();
        let (_, origin) = start.scene.unwrap();
        let mut world = start.world;
        world.play.hero = start.hero;
        world.hero_sector = None;
        world.clock.period = 1.0 / 60.0;
        world.start_tree(world.loose.unwrap(), origin, Occasion::LevelStart, &mut Still);
        (world, origin)
    };
    let numbers = Random::new((0..997).map(|i| i * 7919 % 30011).collect());
    let first = Passage {
        to: None,
        session: Session { notes: [3, 9], ..Session::default() },
        random: numbers.clone(),
        dice: Dice(5),
        volumes: [70, 30],
        stick: STICK,
        held: Stick::default(),
        smoothed: [0.0; 2],
    };
    let (mut world, origin) = begin(&names[0], numbers);
    let before = world.progress();
    world.arrive(first, names[0].as_bytes(), origin, &mut Still);
    // Nothing was reached yet: the level stays as it is.
    assert_eq!((world.progress(), before.len()), (before, 134));

    for (i, name) in names.iter().enumerate().skip(1) {
        let bytes = reached(134, i);
        assert!(world.restore_progress(&bytes) && world.progress() == bytes);
        // Not every percentage comes back from the number that is kept, as in the original.
        world.session.set_brightness(i as i32);
        let brightness = world.session.brightness;
        wish(&mut world, name, true);
        let drawn = *world.random.places();
        world.minds.stick = Stick { x: i as i16, strength: 82.0, ..Stick::default() };
        let passage = world.leave();
        assert_eq!(passage.to, Some(Destination::Level(name.clone().into_bytes())));
        assert_eq!((*passage.random.places(), passage.volumes), (drawn, [70, 30]));
        assert_eq!(passage.stick, STICK);
        let (mut next, origin) = begin(name, passage.random.clone());
        assert_ne!(next.progress(), bytes, "{name} has it by itself");
        next.arrive(passage, name.as_bytes(), origin, &mut Still);
        assert_eq!(next.progress(), bytes, "{name}");
        assert_eq!((next.minds.stick.x, next.minds.stick.strength), (i as i16, 82.0), "how the stick was held");
        first_step(&next, name);
        let s = &next.session;
        assert_eq!((s.level.as_slice(), s.departure.is_none(), s.notes), (name.as_bytes(), true, [3, 9]));
        assert_eq!(s.brightness, brightness);
        assert_eq!(s.underway.levels.len(), i, "a file for every level that was left");
        world = next;
    }

    // After a game was loaded, what this level has is not kept.
    let kept = reached(134, 77);
    world.session.underway.whole = Some(kept.clone());
    let files = world.session.underway.levels.clone();
    wish(&mut world, &names[1], false);
    let passage = world.leave();
    let (mut next, origin) = begin(&names[1], passage.random.clone());
    next.arrive(passage, names[1].as_bytes(), origin, &mut Still);
    assert_eq!((next.progress(), &next.session.underway.levels), (kept, &files));
}

/// Every level has a picture that is in the archive, and the two levels that films belong to are where they are looked for.
#[test]
#[ignore = "needs the disc's files"]
fn every_level_has_its_picture() {
    let data = PathBuf::from(std::env::var("DUCK_DATA").expect("DUCK_DATA"));
    let settings = |path: &str| Description::parse(&read_from(&data, path).unwrap()).unwrap();
    let archive = read_from(&data, "Vignette.cnt").unwrap();
    let archive = Archive::parse(&archive).unwrap();
    let game = settings("Game.dsb");
    let mut pictures = vec![];
    for name in level_names(&game) {
        let picture = LoadingPicture::read(&settings(&format!("World/Levels/{name}/{name}.dsb"))).unwrap();
        assert!(archive.find(&picture.name).is_some(), "{name}: no {}", picture.name);
        assert_eq!(picture.bar.unwrap().rect, [20, 450, 620, 470], "{name}");
        pictures.push(picture.name);
    }
    let first = LoadingPicture::read(&game).unwrap();
    assert!(archive.find(&first.name).is_some() && first.bar.is_none());
    // The original knows them by their pictures, which no other level has.
    for level in [CREDITS, MAP] {
        assert_eq!(pictures.iter().filter(|p| **p == pictures[level]).count(), 1);
    }
}
