//! Levels from the player's disc make steps, and the hero stands on the ground: without scripts, and with them as far as
//! they are ported. `DUCK_DATA` names the disc's data folder.

use duck_formats::description::Description;
use duck_formats::sound::bank::{Bank, Reference};
use duck_game::level_start::{level_names, open, read_from};
use osp_engine::dynamics::contact::Contact;
use osp_engine::dynamics::step::Search;
use osp_engine::figure::SoundRequest;
use osp_engine::parts::Occasion;
use osp_engine::random::Random;
use osp_engine::scene::SceneNode;
use osp_engine::steps::{Game, Script};
use osp_engine::transform::Transform;
use osp_engine::world::World;
use osp_image::Id;
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Default)]
struct Unscripted {
    /// Whether the scripts run.
    thinks: bool,
    asked: usize,
    /// Why scripts stopped, and how often.
    stopped: BTreeMap<String, usize>,
}

impl Search for Unscripted {
    fn contacts(&mut self, world: &World, node: Id<SceneNode>, from: &Transform, to: &Transform, _: usize) -> Vec<Contact> {
        world.find_contacts(node, from, to)
    }
}

impl Game for Unscripted {
    fn run_script(&mut self, world: &mut World, node: Id<SceneNode>, part: Script) -> bool {
        self.asked += 1;
        if !self.thinks {
            return false;
        }
        world.think(world.actor_id(node), part).unwrap_or_else(|e| {
            *self.stopped.entry(format!("{e:?}")).or_default() += 1;
            false
        })
    }
    fn start_brain(&mut self, world: &mut World, node: Id<SceneNode>, occasion: Occasion) {
        if self.thinks {
            world.start_mind(node, occasion);
        }
    }
}

#[test]
#[ignore = "needs the disc's files"]
fn every_level_makes_steps() {
    make_steps(false);
}

#[test]
#[ignore = "needs the disc's files"]
fn every_level_thinks() {
    make_steps(true);
}

/// The hero loses, or a script sends him back: he stands where he began, and the level goes on.
#[test]
#[ignore = "needs the disc's files"]
fn every_level_begins_again() {
    let data = PathBuf::from(std::env::var("DUCK_DATA").expect("DUCK_DATA"));
    let names = level_names(&Description::parse(&read_from(&data, "Game.dsb").unwrap()).unwrap());
    for name in names {
        let start = open(&name, Random::new((0..997).map(|i| i * 7919 % 30011).collect()), |path| read_from(&data, path)).unwrap();
        let mut world = start.world;
        let (_, origin) = start.scene.unwrap();
        world.play.hero = start.hero;
        world.clock.period = 1.0 / 60.0;
        world.hero_sector = None;
        let mut game = Unscripted { thinks: true, ..Unscripted::default() };
        world.start_tree(world.loose.unwrap(), origin, Occasion::LevelStart, &mut game);
        let hero = world.play.hero.unwrap();
        let place = |world: &World| world.transforms[world.nodes[hero.index()].to_world.unwrap().index()].position;
        let actors = |world: &World| {
            let there = |a: &&osp_engine::world::Actor| a.standard.as_ref().is_some_and(|s| s.flags & 2 != 0);
            world.actors.iter().filter(there).count()
        };
        let mut steps = |world: &mut World, count: usize| {
            for _ in 0..count {
                world.play.steps += 1;
                world.clock.advance(17);
                world.step_level(origin, &mut game);
                if world.play.begins_again {
                    world.end_run();
                    world.begin_again(origin, &mut Unscripted { thinks: true, ..Unscripted::default() });
                }
            }
        };
        let first = place(&world);
        steps(&mut world, 60);
        let there = actors(&world);
        for energy in [0, 3] {
            steps(&mut world, 150);
            world.actor_mut(hero).standard.as_mut().unwrap().energy[0] = energy;
            world.end_after_step();
            steps(&mut world, 60);
            let at = place(&world);
            let away = (0..3).map(|i| (at[i] - first[i]).abs()).fold(0.0, f32::max);
            println!("{name}: with energy {energy} {away} from the beginning, {there} actors before, {} now", actors(&world));
            assert!(name == "Menu" || away < 3.0, "{name}: the hero begins somewhere else");
        }
    }
}

fn make_steps(thinks: bool) {
    let data = PathBuf::from(std::env::var("DUCK_DATA").expect("DUCK_DATA"));
    let names = level_names(&Description::parse(&read_from(&data, "Game.dsb").unwrap()).unwrap());
    let mut banks: BTreeMap<u16, Option<Bank>> = BTreeMap::new();
    let mut heard = 0;
    let (mut asked, mut stopped) = (0, BTreeMap::new());
    for name in names {
        let start = open(&name, Random::new((0..997).map(|i| i * 7919 % 30011).collect()), |path| read_from(&data, path)).unwrap();
        let mut world = start.world;
        let (_, origin) = start.scene.unwrap();
        world.play.hero = start.hero;
        world.clock.period = 1.0 / 60.0;
        world.hero_sector = None;
        let mut game = Unscripted { thinks, ..Unscripted::default() };
        world.start_tree(world.loose.unwrap(), origin, Occasion::LevelStart, &mut game);
        let hero = start.hero.unwrap();
        let place = |world: &World| world.transforms[world.nodes[hero.index()].to_world.unwrap().index()].position;
        let first = place(&world);
        let mut most = 0;
        for _ in 0..200 {
            world.play.steps += 1;
            world.clock.advance(17);
            world.step_level(origin, &mut game);
            most = most.max(world.limb_pool.count);
        }
        let at = place(&world);
        let fallen = first[2] - at[2];
        println!("{name}: {} scripts asked, up to {most} limbs, {} sounds, hero from {first:?} to {at:?}, fell {fallen}", game.asked, world.sounds.len());
        for request in &world.sounds {
            let SoundRequest::Start { sound, .. } = request else { continue };
            let sound = Reference::from(*sound);
            let bank = banks.entry(sound.bank).or_insert_with(|| {
                let file = read_from(&data, &format!("World/Sound/Bnk_{}.bnm", sound.bank)).ok()?;
                Some(Bank::parse(&file).unwrap())
            });
            let has_event = bank.as_ref().is_some_and(|b| usize::from(sound.index) < b.events.len());
            assert!(has_event, "{name}: there is no sound {sound}");
            heard += 1;
        }
        assert!(game.asked > 0 && at.iter().all(|x| x.is_finite()), "{name}");
        // In the menu he begins in the air.
        for (why, count) in &game.stopped {
            *stopped.entry(why.clone()).or_insert(0) += count;
        }
        asked += game.asked;
        assert!(thinks || name == "Menu" || fallen.abs() < 0.5, "{name}: the hero does not stand");
        assert!((1..0x200).contains(&most), "{name}");
    }
    let mut stopped: Vec<_> = stopped.into_iter().collect();
    stopped.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    println!("{asked} scripts, {} stopped", stopped.iter().map(|(_, n)| n).sum::<usize>());
    for (why, n) in &stopped {
        println!("  STOPPED {n} {why}");
    }
    assert!(heard > 0, "no level makes a sound");
    println!("{heard} sounds asked for, from {} banks", banks.len());
}
