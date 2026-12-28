//! What a script makes while a level runs is also drawn. Players at random take stars and beat enemies; for each kind of thing that
//! comes of it, the picture has to have less in it when that thing is hidden. A star that was taken flies to its counter over the
//! picture, and there it is as bright deep in the picture as at the front.
//! `DUCK_DATA=<the disc's Data folder> cargo test --release -p duck-game --test drawn -- --ignored --nocapture`

use duck_game::level_start::{open, read_from};
use duck_game::sounds::load;
use duck_game::stage::steady_random;
use duck_game::visit::Visit;
use duck_seam::{Game, StepCause, StepInput};
use osp_engine::draw::{DrawList, Rgba8};
use osp_engine::scene::SceneNode;
use osp_engine::voice::VoiceReport;
use osp_engine::world::{Standard, World};
use osp_image::Id;
use std::collections::BTreeMap;
use std::path::PathBuf;

const STEPS: usize = 4000;
/// Of a node: it is not drawn, and nothing that hangs at it.
const LEFT_OUT: u32 = 0x20;
const JUMP: u8 = 45;
const HIT: u8 = 57;

fn triangles(visit: &mut Visit) -> usize {
    let mut list = DrawList::default();
    visit.draw(1.0, &mut list);
    list.indices.len() / 3
}

/// Kind and node of everything that was made and is on the screen, by what the game itself notes about it.
fn made(world: &World) -> Vec<(String, Id<SceneNode>)> {
    let standards = world.actors.iter().filter_map(|a| a.standard.as_deref());
    let shown = |s: &&Standard| s.number >= Standard::FIRST_SPAWNED && s.flags & Standard::AWAKE != 0 && s.flags & Standard::SEEN != 0;
    standards.filter(shown).filter_map(|s| Some((format!("{:?}", s.model), s.node?))).collect()
}

/// Colours of the stars that are on the display, over the scene.
fn stars_on_the_display(visit: &mut Visit) -> Vec<Rgba8> {
    let mut list = DrawList::default();
    visit.draw(1.0, &mut list);
    let names: Vec<String> = visit.textures().map(|t| t.path.to_ascii_lowercase()).collect();
    let display = list.views.iter().skip(1).filter(|v| v.clear.is_none()).flat_map(|v| &v.items);
    let stars = display.filter(|i| i.material.texture.is_some_and(|t| names[t.0 as usize].contains("it_small_star")));
    stars.map(|i| list.vertices[list.indices[i.indices.start as usize] as usize].color).collect()
}

#[test]
#[ignore = "needs the disc"]
fn what_is_made_during_play_is_drawn() {
    let data = PathBuf::from(std::env::var("DUCK_DATA").expect("DUCK_DATA"));
    let textures = read_from(&data, "Textures.cnt").unwrap();
    for level in ["trail", "brush", "TheHike", "Forest_1_B"] {
        // Of each kind: how often it should have been there, and how often it was in the picture.
        let mut kinds = BTreeMap::<String, [usize; 2]>::new();
        let mut most_stars = 0;
        for player in 1..=12u64 {
            let start = open(level, steady_random(), |path| read_from(&data, path)).unwrap();
            let sounds = load(&start.events, "english", |path| read_from(&data, path)).unwrap();
            let mut visit = Visit::new(start, &textures, sounds, 1.0 / 60.0).unwrap();
            visit.own_camera = true;
            let mut dice = player.wrapping_mul(0x9e37_79b9_7f4a_7c15);
            let mut roll = |n: u64| {
                dice ^= dice << 13;
                dice ^= dice >> 7;
                dice ^= dice << 17;
                (dice >> 20) % n
            };
            let mut keys = vec![];
            for step in 0..STEPS {
                if step % 20 == 0 {
                    keys = vec![[200, 200, 200, 203, 205, 208][roll(6) as usize]];
                    keys.extend([None, Some(JUMP), Some(HIT)][roll(3) as usize]);
                }
                let mut input = StepInput::default();
                // Only a new press counts, so they are let go of now and then.
                keys.iter().filter(|k| !matches!(**k, JUMP | HIT) || step % 20 < 10).for_each(|k| input.press_key(*k));
                let voices = VoiceReport::default();
                visit.step(&StepCause { input, step_ms: 16, picture: 1.0 / 60.0, lost_ms: 0, voices, now: Default::default(), can_write: true, own: Default::default() });
                if step % 3 != 0 {
                    continue;
                }
                let stars = stars_on_the_display(&mut visit);
                assert!(stars.iter().all(|c| *c == Rgba8::WHITE), "{level}, player {player}, step {step}: stars in {stars:?}");
                most_stars = most_stars.max(stars.len());
                for (kind, node) in made(visit.stage().world()) {
                    let all = triangles(&mut visit);
                    let limbs = visit.stage().world().children(node).into_iter().collect::<Vec<_>>();
                    let before: Vec<u32> = limbs.iter().map(|l| visit.stage().world().nodes[l.index()].flags).collect();
                    let world = visit.world_mut();
                    limbs.iter().for_each(|l| world.nodes[l.index()].flags |= LEFT_OUT);
                    let without = triangles(&mut visit);
                    let world = visit.world_mut();
                    limbs.iter().zip(before).for_each(|(l, flags)| world.nodes[l.index()].flags = flags);
                    let [there, drawn] = kinds.entry(kind).or_default();
                    *there += 1;
                    *drawn += usize::from(without < all);
                }
            }
        }
        println!("{level}: {kinds:?} (there, drawn), at most {most_stars} stars on the display");
        // The counter has one of its own. Nobody finds a star in the last level this way.
        assert!(most_stars > 1 || level == "Forest_1_B", "{level}: no star flew to the counter");
        assert!(!kinds.is_empty(), "{level}: nobody made anything, so nothing is shown by this");
        for (kind, [there, drawn]) in kinds {
            // Some are there for the game before they are large enough to have a picture, or stand behind the edge.
            assert!(drawn * 2 > there, "{level}: kind {kind} was in only {drawn} of {there} pictures");
        }
    }
}
