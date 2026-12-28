//! What the level's camera shows of trail while the level begins, from the files of the player's disc.
//! `DUCK_DATA=<the disc's Data folder> cargo test -p duck-game --test sight -- --ignored`

use duck_game::level_start::{open, read_from};
use duck_game::sounds::load;
use duck_game::stage::steady_random;
use duck_game::visit::Visit;
use duck_seam::{Game, StepCause, StepInput};
use osp_engine::draw::DrawList;
use osp_engine::voice::VoiceReport;

#[test]
#[ignore = "needs the disc"]
fn who_waits_to_be_seen_appears_and_the_hidden_hero_has_a_shadow() {
    let data = std::path::PathBuf::from(std::env::var("DUCK_DATA").expect("DUCK_DATA"));
    let read = |path: &str| read_from(&data, path);
    let start = open("trail", steady_random(), read).unwrap();
    let sounds = load(&start.events, "english", read).unwrap();
    let mut visit = Visit::new(start, &read("Textures.cnt").unwrap(), sounds, 1.0 / 60.0).unwrap();
    visit.follow_only();
    for _ in 0..64 {
        visit.step(&StepCause { input: StepInput::default(), step_ms: 16, picture: 1.0 / 60.0, lost_ms: 0, voices: VoiceReport::default(), now: Default::default(), can_write: true, own: Default::default() });
    }
    let mut list = DrawList::default();
    visit.draw(1.0, &mut list);
    let names: Vec<_> = visit.textures().map(|t| t.path.to_ascii_lowercase()).collect();
    let shown = list.views[0].items.iter().filter_map(|i| i.material.texture).map(|t| &names[t.0 as usize]);
    let count = |part: &str| shown.clone().filter(|n| n.contains(part)).count();
    // The butterfly and the small plate do nothing until the camera sees them. In the well another figure plays Donald.
    assert_eq!((count("butterfly"), count("mur_iron"), count("shadow1")), (1, 5, 1));
}
