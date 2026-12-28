//! What a wide picture shows of a pickup before the game's own camera has seen it is what the game itself shows as soon as it does.
//! `DUCK_DATA=<the disc's Data folder> cargo test --release -p duck-game --test pickups -- --ignored --nocapture`

use duck_formats::description::Description;
use duck_game::level_start::{level_names, open, read_from};
use duck_game::pickups;
use duck_game::sounds::load;
use duck_game::stage::{steady_random, Stage};
use duck_seam::StepInput;
use osp_engine::cast::Cast;
use osp_engine::limbs::LimbLook;
use osp_engine::look::Reader;
use osp_engine::scene::SceneNode;
use osp_engine::voice::VoiceReport;
use osp_engine::world::{custom, Content, World};
use osp_image::Id;
use std::collections::BTreeMap;

/// The shapes that hang at an actor, as they are drawn.
fn limbs(world: &World, actor: Id<SceneNode>) -> Vec<LimbLook> {
    const SHAPE: u32 = 8;
    let mixtures = world.mixtures(actor);
    let mut all = vec![];
    let mut open: Vec<_> = world.children(actor).map(|n| (n, u32::MAX)).collect();
    while let Some((id, above)) = open.pop() {
        let node = &world.nodes[id.index()];
        if matches!(node.content, Content::Actor(_)) {
            continue;
        }
        let drawing = above & node.drawing;
        if let Content::Other { kind: SHAPE, at: shape } = node.content {
            let mixture = mixtures.iter().find(|m| m.node == id).map(|m| (m.shape, m.percent));
            all.push(LimbLook { shape, mixture, place: world.transforms[node.to_world.unwrap().index()], opacity: node.opacity, drawing });
        }
        open.extend(world.children(id).map(|n| (n, drawing)));
    }
    all
}

fn is_same(a: &LimbLook, b: &LimbLook) -> bool {
    let near = |a: &[f32], b: &[f32]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3);
    (a.shape, a.mixture, a.opacity, a.drawing) == (b.shape, b.mixture, b.opacity, b.drawing)
        && near(&a.place.position, &b.place.position)
        && near(a.place.linear.as_flattened(), b.place.linear.as_flattened())
}

#[test]
#[ignore = "needs the disc"]
fn the_first_pose_is_the_one_that_the_game_begins_with() {
    let data = std::path::PathBuf::from(std::env::var("DUCK_DATA").expect("DUCK_DATA"));
    let read = |path: &str| read_from(&data, path);
    let (mut compared, mut wrong) = (0, 0);
    let names = level_names(&Description::parse(&read_from(&data, "Game.dsb").unwrap()).unwrap());
    for level in names {
        let mut start = open(&level, steady_random(), read).unwrap();
        let mut reader = Reader::new(&start.image, &mut start.link);
        let mut cast = Cast::load(&start.world, &mut reader).unwrap();
        let surfaces = reader.surfaces;
        let bank = load(&start.events, "english", read).unwrap().bank;
        let Some(mut stage) = Stage::begin(start, bank, 1.0 / 60.0) else { continue };
        let early = cast.show_early(stage.world(), &surfaces, pickups::is_of_one);
        let (mut own, mut others) = ([0; 2], [0; 2]);
        let mut worst: BTreeMap<u32, usize> = BTreeMap::new();
        for step in 0..600 {
            let mut input = StepInput::default();
            // Ahead and round about.
            [&[200u8][..], &[200, 203], &[200, 45], &[205]][step / 60 % 4].iter().for_each(|key| input.press_key(*key));
            stage.step(16, &input, &VoiceReport::default());
            if step % 100 != 5 {
                continue;
            }
            let world = stage.world();
            for node in (0..world.nodes.len() as u32).map(Id::<SceneNode>::new) {
                let Content::Actor(actor) = world.nodes[node.index()].content else { continue };
                let actor = &world.actors[actor.index()];
                let (Some(standard), Some(_)) = (actor.standard.as_deref(), &actor.figure) else { continue };
                // Sleepers, too: they have none either, and begin the same way.
                let waits = standard.custom & (custom::NO_LIMBS_UNSEEN | custom::STILL_UNSEEN) != 0;
                if !waits || world.nodes[node.index()].child_count > 0 {
                    continue;
                }
                let model = standard.model;
                let Some(state) = actor.figure.as_ref().and_then(|f| f.state) else { continue };
                let mut early_ones = world.first_limbs(node, state);
                // The game's own next step for it.
                let mut then = world.clone();
                then.begin_figure_step(node);
                then.step_figure(node, false, false);
                then.begin_scene_update();
                let parent = then.nodes[then.nodes[node.index()].parent.unwrap().index()].to_world.unwrap();
                then.update_tree(node, parent);
                let real = limbs(&then, node);
                let is_right = real.len() == early_ones.len()
                    && real.iter().all(|r| early_ones.iter().position(|e| is_same(e, r)).map(|i| early_ones.swap_remove(i)).is_some());
                let count = if early.contains(&model) { &mut own } else { &mut others };
                count[usize::from(is_right)] += 1;
                if !is_right {
                    *worst.entry(model).or_default() += 1;
                }
            }
        }
        println!("{level}: models {early:?}; pickups {} right, {} wrong; others {} right, {} wrong {worst:?}", own[1], own[0], others[1], others[0]);
        (compared, wrong) = (compared + own[1], wrong + own[0]);
    }
    assert!(compared > 1000 && wrong == 0, "{compared} right, {wrong} wrong");
}
