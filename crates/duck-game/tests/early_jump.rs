//! Donald's scripts, which the early jump goes by, are the same in every level. `DUCK_DATA` names the disc's data folder.

use duck_formats::description::Description;
use duck_game::early_jump::EarlyJump;
use duck_game::level_start::{level_names, open, read_from};
use duck_game::stage::steady_random;
use std::path::PathBuf;

/// All 27 have the same Donald at the same place of the data that all levels share: then his behaviours and variables have the numbers
/// that were read from the scripts of some of them.
#[test]
#[ignore = "needs the disc's files"]
fn every_level_has_the_same_donald() {
    let data = PathBuf::from(std::env::var("DUCK_DATA").expect("DUCK_DATA"));
    let names = level_names(&Description::parse(&read_from(&data, "Game.dsb").unwrap()).unwrap());
    assert_eq!(names.len(), 27);
    let mut first = None;
    let mut others = vec![];
    for name in names {
        let mut start = open(&name, steady_random(), |path| read_from(&data, path)).unwrap_or_else(|e| panic!("{name}: {e}"));
        let actor = start.world.actor_id(start.hero.unwrap_or_else(|| panic!("{name}: no hero")));
        let mind = start.world.actors[actor.index()].brain.as_ref().and_then(|b| b.mind.as_ref()).unwrap_or_else(|| panic!("{name}: no mind"));
        let variables = mind.variables.len();
        let place = start.link.addr(Some(mind.model)).unwrap();
        // The first words of his model: where his behaviours and his variables are.
        let model: [u8; 0x10] = start.image.read(place).unwrap();
        let is_ready = EarlyJump::new(&mut start).is_ready();
        println!("{name}: {place:#x}, {variables} variables, {}", if is_ready { "ready" } else { "NOT READY" });
        let found = (place, model, variables, true);
        if (place, model, variables, is_ready) != *first.get_or_insert(found) {
            others.push(name);
        }
    }
    assert!(others.is_empty(), "another Donald in {others:?}");
}
