//! What waits beside the original's screen until a script wants it is not shown in a wide picture either: in all levels, at the beginning
//! and while somebody runs about. `DUCK_DATA` names the disc's data folder.

use duck_formats::description::Description;
use duck_game::level_start::{level_names, open, read_from};
use duck_game::sounds::load;
use duck_game::stage::steady_random;
use duck_game::visit::Visit;
use duck_seam::{Game, StepCause, StepInput};
use osp_engine::draw::{DrawList, Space, View};
use osp_engine::voice::VoiceReport;
use std::path::PathBuf;

/// How many things of the display lie wholly beside the original's screen, and how many there are.
fn beside(list: &DrawList, view: &View) -> [usize; 2] {
    let camera = &view.camera;
    let turned = |m: &[[f32; 4]; 3], p: [f32; 3]| [0, 1, 2].map(|i| m[i][0] * p[0] + m[i][1] * p[1] + m[i][2] * p[2] + m[i][3]);
    let mut count = [0, 0];
    for item in &view.items {
        let corners = list.indices[item.indices.start as usize..item.indices.end as usize].iter().map(|i| list.vertices[*i as usize].pos);
        let places: Vec<[f32; 2]> = corners
            .filter_map(|p| {
                let v = match &item.space {
                    Space::World { object_to_world } => turned(&camera.world_to_view, turned(object_to_world, p)),
                    Space::Billboard { center } => {
                        let c = turned(&camera.world_to_view, *center);
                        [c[0] + p[0], c[1] + p[1], c[2]]
                    }
                    Space::Screen { .. } => return None,
                };
                (v[2] > camera.near).then(|| [0, 1].map(|i| v[i] / v[2] * camera.scale[i] + camera.center[i]))
            })
            .collect();
        if places.is_empty() {
            continue;
        }
        count[1] += 1;
        let is_beside = (0..2).any(|i| places.iter().all(|p| p[i] <= 0.0) || places.iter().all(|p| p[i] >= list.screen[i]));
        count[0] += usize::from(is_beside);
    }
    count
}

#[test]
#[ignore = "needs the disc's files"]
fn nothing_shows_where_it_waits() {
    let data = PathBuf::from(std::env::var("DUCK_DATA").expect("DUCK_DATA"));
    let textures = read_from(&data, "Textures.cnt").unwrap();
    let names = level_names(&Description::parse(&read_from(&data, "Game.dsb").unwrap()).unwrap());
    let (mut wrong, mut seen) = (vec![], 0);
    for level in &names {
        let start = open(level, steady_random(), |path| read_from(&data, path)).unwrap();
        let sounds = load(&start.events, "english", |path| read_from(&data, path)).unwrap();
        let mut visit = Visit::new(start, &textures, sounds, 1.0 / 60.0).unwrap();
        let (mut most, mut all) = (0, 0);
        for step in 0..900 {
            let mut input = StepInput::default();
            input.press_key([200, 203, 205, 208][step / 90 % 4]);
            let voices = VoiceReport::default();
            visit.step(&StepCause { input, step_ms: 16, picture: 1.0 / 60.0, lost_ms: 0, voices, now: Default::default(), can_write: true, own: Default::default() });
            if step % 30 == 0 {
                let mut list = DrawList { whole_figures: true, ..DrawList::default() };
                visit.draw(1.0, &mut list);
                for view in list.views.iter().skip(1).filter(|v| v.clear.is_none()) {
                    let [out, of] = beside(&list, view);
                    (most, all) = (most.max(out), all + of);
                }
            }
        }
        println!("{level}: at most {most} beside the screen, {all} things looked at");
        seen += all;
        // A thing that is partly on the screen stays whole, and a limb of it may lie outside.
        if most > 0 {
            wrong.push((level.clone(), most));
        }
    }
    assert!(seen > 1000, "only {seen} things on the display were looked at");
    assert!(wrong.is_empty(), "shown where they wait: {wrong:?}");
}
