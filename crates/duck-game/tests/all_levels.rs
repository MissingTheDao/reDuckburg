//! Opens every level of the player's disc. `DUCK_DATA` names the disc's data folder.

#[allow(dead_code)]
#[path = "../../duck-host/tests/edition/mod.rs"]
mod edition;

use duck_formats::{archive::Archive, description::Description, texture::Picture};
use duck_game::level_start::{level_names, loaded_banks, open, read_from};
use duck_game::sounds::load;
use duck_game::stage::{steady_random, Stage};
use osp_engine::cast::Cast;
use osp_engine::controls::{Axis, Devices};
use osp_engine::draw::DrawList;
use osp_engine::look::Reader;
use osp_engine::scenery::{camera, Scenery};
use osp_engine::sound::{Bank, Content, EventId};
use osp_engine::scene::SceneNode;
use osp_engine::world::{Content as Is, World};
use osp_engine::voice::{VoiceCommand, VoiceReport};
use osp_image::Id;
use std::collections::BTreeMap;
use std::path::PathBuf;

#[test]
#[ignore = "needs the disc's files"]
fn every_level_stands_and_draws() {
    let data = PathBuf::from(std::env::var("DUCK_DATA").expect("DUCK_DATA"));
    let names = level_names(&Description::parse(&read_from(&data, "Game.dsb").unwrap()).unwrap());
    assert_eq!(names.len(), 27);
    let archive = read_from(&data, "Textures.cnt").unwrap();
    let archive = Archive::parse(&archive).unwrap();
    let plain = |p: &str| p.rsplit_once('.').map_or(p, |(start, _)| start).to_ascii_lowercase().replace('\\', "/");
    let pictures: BTreeMap<String, _> = archive.entries().iter().map(|e| (plain(&e.path), e)).collect();
    let mut left_out: BTreeMap<&str, usize> = BTreeMap::new();
    let mut most_limbs = 0;
    let mut odd = std::collections::BTreeSet::new();
    for name in names {
        let mut start = open(&name, steady_random(), |path| read_from(&data, path)).unwrap_or_else(|e| panic!("{name}: {e}"));
        let mut reader = Reader::new(&start.image, &mut start.link);
        let mut scenery = Scenery::load(&start.world, &mut reader).unwrap_or_else(|e| panic!("{name}: {e}"));
        if start.backdrop != 0 {
            scenery.backdrop = Some(reader.surface(start.backdrop).unwrap());
        }
        let cast = Cast::load(&start.world, &mut reader).unwrap_or_else(|e| panic!("{name}: {e}"));
        let surfaces = reader.surfaces;
        let shot = start.first_shot().unwrap_or_else(|| panic!("{name}: no camera"));
        let mut stage = Stage::begin(start, Bank::default(), 1.0 / 60.0).unwrap_or_else(|| panic!("{name}: no hero"));
        stage.step(17, &duck_seam::StepInput::default(), &VoiceReport::default());
        let world = stage.world();
        let limbs = world.limb_pool.count;
        assert!((1..0x200).contains(&limbs), "{name}: {limbs} limbs");
        most_limbs = most_limbs.max(limbs);
        assert!(stage.shot().is_some(), "{name}: no camera that runs");
        let root = world.sector_root.unwrap();
        let sector = world.find_sector(root, shot.place.position).unwrap();
        let mut list = DrawList { screen: [640.0, 480.0], ..Default::default() };
        scenery.draw(world, &surfaces, sector, camera(&shot.place, shot.opening, list.screen), &mut list);
        let scene = list.indices.len();
        cast.draw(world, &surfaces, scenery.in_sight(sector), &mut list);
        println!("{name}: {} triangles of actors, {:?}", (list.indices.len() - scene) / 3, cast.left_out);
        println!("{name}: backdrop {:?}, {} textures, {} triangles in sight, left out {:?}", scenery.backdrop, surfaces.textures().len(), list.indices.len() / 3, scenery.left_out);
        assert!(!list.indices.is_empty(), "{name}: nothing to see");
        for texture in surfaces.textures() {
            let entry = pictures.get(&plain(&texture.path)).unwrap_or_else(|| panic!("{name}: no picture {}", texture.path));
            let picture = Picture::parse(&archive.read(entry).unwrap()).unwrap();
            // The original goes by the picture: alpha counts if any texel is less than nearly opaque.
            let is_smooth = picture.channels == 4 && picture.pixels.iter().skip(3).step_by(4).any(|a| *a < 0xf0);
            if is_smooth != texture.has_alpha {
                odd.insert((texture.path.clone(), texture.has_alpha));
            }
        }
        for (what, count) in scenery.left_out.into_iter().chain(cast.left_out) {
            *left_out.entry(what).or_default() += count;
        }
    }
    println!("at most {most_limbs} limbs at the start");
    // One shape of a model in Haunted_3_B has nonsense for the kind of its only part, in the level's file. The original would jump through
    // a table with it: it cannot ever have drawn that shape. In the US edition the file is whole.
    let nonsense = if edition::is_european() { BTreeMap::from([("parts of shapes", 1)]) } else { BTreeMap::new() };
    assert_eq!(left_out, nonsense);
    println!("alpha not as the level says: {odd:?}");
}

fn has_figure(world: &World, node: Id<SceneNode>) -> bool {
    matches!(world.nodes[node.index()].content, Is::Actor(a) if world.actors[a.index()].figure.is_some())
}

/// Some animations mix two shapes. Three levels have one; only in one of them such a figure is near the start.
#[test]
#[ignore = "needs the disc's files"]
fn figures_mix_their_shapes() {
    let data = PathBuf::from(std::env::var("DUCK_DATA").expect("DUCK_DATA"));
    let names = level_names(&Description::parse(&read_from(&data, "Game.dsb").unwrap()).unwrap());
    let (mut with_blends, mut mixing) = (vec![], vec![]);
    for name in names {
        let start = open(&name, steady_random(), |path| read_from(&data, path)).unwrap();
        let mut stage = Stage::begin(start, Bank::default(), 1.0 / 60.0).unwrap();
        let blends = &stage.world().figures.bank.blends;
        if !blends.is_empty() {
            assert_eq!(blends.len(), 33, "{name}");
            with_blends.push(name.to_ascii_lowercase());
        }
        let mut percents = std::collections::BTreeSet::new();
        for _ in 0..120 {
            stage.step(17, &duck_seam::StepInput::default(), &VoiceReport::default());
            let world = stage.world();
            let actors = (0..world.nodes.len() as u32).map(Id::new).filter(|n| has_figure(world, *n));
            percents.extend(actors.flat_map(|n| world.mixtures(n)).map(|m| m.percent));
        }
        if !percents.is_empty() {
            println!("{name}: {percents:?} percent");
            mixing.push(name.to_ascii_lowercase());
        }
    }
    assert_eq!(with_blends, ["inca_4_1", "inca_4_3", "inca_4_b"]);
    assert_eq!(mixing, ["inca_4_3"]);
}

/// Seven levels let something tremble as if under water or in heat.
#[test]
#[ignore = "needs the disc's files"]
fn things_tremble_where_a_script_wants_it() {
    let data = PathBuf::from(std::env::var("DUCK_DATA").expect("DUCK_DATA"));
    let names = level_names(&Description::parse(&read_from(&data, "Game.dsb").unwrap()).unwrap());
    let mut trembling = vec![];
    for name in names {
        let start = open(&name, steady_random(), |path| read_from(&data, path)).unwrap();
        let mut stage = Stage::begin(start, Bank::default(), 1.0 / 60.0).unwrap();
        (0..60).for_each(|_| drop(stage.step(17, &duck_seam::StepInput::default(), &VoiceReport::default())));
        let world = stage.world();
        let things = world.nodes.iter().filter(|n| world.effects.wave_for(n.drawing).is_some()).count();
        if things > 0 {
            trembling.push(name);
        }
    }
    let wanted = ["Haunted_3_1", "Haunted_3_2", "Inca_4_1", "inca_4_2", "inca_4_3", "inca_4_b", "inca_boss"];
    assert_eq!(trembling, wanted);
}

/// The mixer's part is played by a list of ends: a sound without repeat lasts as long as its samples.
#[test]
#[ignore = "needs the disc's files"]
fn every_level_sounds() {
    const STEP: u32 = 17;
    let data = PathBuf::from(std::env::var("DUCK_DATA").expect("DUCK_DATA"));
    let names = level_names(&Description::parse(&read_from(&data, "Game.dsb").unwrap()).unwrap());
    let (mut heard, mut with_music) = (0, 0);
    for name in names {
        let start = open(&name, steady_random(), |path| read_from(&data, path)).unwrap();
        // What the original plays there. The US edition has the same bank under another number.
        assert!(name != "trail" || matches!(start.music, Some(EventId(0x46_0000 | 0x47_0000))), "{:?}", start.music);
        let begins_with_music = start.music.is_some_and(|e| e.0 >> 16 < 0xfffe);
        let sounds = load(&start.events, "english", |path| read_from(&data, path)).unwrap_or_else(|e| panic!("{name}: {e}"));
        // A sound in a bank that is not loaded would be silent in the original. None leads there.
        let settings = |path: &str| loaded_banks(&Description::parse(&read_from(&data, path).unwrap()).unwrap());
        let loaded = &settings("Game.dsb") | &settings(&format!("World/Levels/{name}/{name}.dsb"));
        let lead_out: Vec<u32> = sounds.bank.sounds.keys().map(|s| s.0).filter(|s| !loaded.contains(&(s >> 16))).collect();
        assert!(!loaded.is_empty() && lead_out.is_empty(), "{name}: {lead_out:x?}");
        let lengths: BTreeMap<u32, Option<u32>> = sounds.samples.iter().map(|(id, s)| {
            let frames = s.samples.len() / usize::from(s.channels);
            (id.0, s.repeat.is_none().then(|| frames as u32 * 1000 / s.rate))
        }).collect();
        let samples = sounds.bank.sounds.values().filter(|s| s.content == Content::Sample).count();
        assert_eq!(samples, lengths.len(), "{name}");
        println!("{name}: {} spoken", sounds.spoken.len());
        let missing = sounds.missing.clone();
        let mut stage = Stage::begin(start, sounds.bank, 1.0 / 60.0).unwrap();
        let mut report = VoiceReport::default();
        let mut ends: Vec<(u32, osp_engine::voice::VoiceId)> = vec![];
        let (mut starts, mut most, mut music) = (0, 0, None);
        for step in 0..600 {
            let now = step * STEP;
            let commands = stage.step(STEP, &duck_seam::StepInput::default(), &report);
            assert!(matches!(commands[0], VoiceCommand::Start { .. } | VoiceCommand::Listener(_)), "{name}: {commands:?}");
            for command in commands {
                match command {
                    VoiceCommand::Start { voice, sound, .. } => {
                        starts += 1;
                        ends.push((lengths[&sound.0].map_or(u32::MAX, |l| now + l), voice));
                    }
                    VoiceCommand::Queue { voice, .. } => music = Some(voice),
                    VoiceCommand::Stop { voice } => ends.retain(|e| e.1 != voice),
                    _ => {}
                }
            }
            most = most.max(ends.len());
            let over = |e: &(u32, _)| e.0 <= now + STEP && Some(e.1) != music;
            report.ended = ends.iter().filter(|e| over(e)).map(|e| e.1).collect();
            ends.retain(|e| !over(e));
        }
        println!("{name}: {} samples, {starts} voices begun, up to {most} at once, music {}, not on the disc {missing:?}", lengths.len(), music.is_some());
        // Scripts can stop it, or begin another one.
        with_music += usize::from(music.is_some() && begins_with_music);
        // A script that stops right after it asked for a sound asks again in every step; there are 64 places.
        assert!(most <= 64, "{name}: {most}");
        heard += starts;
    }
    assert!(heard > 150 && with_music > 15, "{heard} voices in all, music in {with_music} levels");
}

struct OneKey(u8);

impl Devices for OneKey {
    fn key(&self, code: u8) -> bool {
        code == self.0
    }
    fn button(&self, _: u8) -> bool {
        false
    }
    fn axis(&self, _: Axis) -> Option<i16> {
        None
    }
}

#[test]
#[ignore = "needs the disc's files"]
fn every_level_can_be_played_and_has_letters() {
    let folder = PathBuf::from(std::env::var("DUCK_DATA").expect("DUCK_DATA"));
    let names = level_names(&Description::parse(&read_from(&folder, "Game.dsb").unwrap()).unwrap());
    for name in &names {
        let mut world = open(name, steady_random(), |path| read_from(&folder, path)).unwrap().world;
        // The way to jump leads over another control.
        const JUMP: u8 = 30;
        let all = world.controls.len();
        world.step_controls(&OneKey(JUMP));
        let held = world.controls.iter().filter(|c| c.held == 1).count();
        let effects = &world.effects;
        let letters = effects.alphabets.iter().flatten().count();
        let length = |n| world.text(n).flatten().map(|t| effects.texts[t.index()].0.len());
        let text = length(3);
        // The first and the last that scripts name.
        let common = [World::FIRST_COMMON_TEXT, 20_056].map(length);
        println!("{name}: {all} controls, {held} by the key; {} pictures, {letters} letters, text {text:?}, common {common:?}", effects.pictures.len());
        assert!(all >= 10 && (1..=2).contains(&held) && world.bindings.has_new_key, "{name}");
        assert!(letters > 100 && text.is_some_and(|n| n > 10) && common == [Some(7), Some(400)], "{name}");
    }
    assert_eq!(names.len(), 27);
}
