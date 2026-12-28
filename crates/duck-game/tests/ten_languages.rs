//! Our lines on the page of the graphics stand in the place of the game's in each of its ten languages. `DUCK_DATA` names the disc's data
//! folder.

use duck_game::level_start::{open, read_from};
use duck_game::screen_page::{exchanged, LINES};
use duck_game::stage::steady_random;
use osp_engine::draw::ScreenState;
use osp_engine::effects::Line;
use std::collections::BTreeSet;
use std::path::PathBuf;

#[test]
#[ignore = "needs the disc's files"]
fn the_page_is_found_in_every_language_of_the_disc() {
    let data = PathBuf::from(std::env::var("DUCK_DATA").expect("DUCK_DATA"));
    let mut world = open("Menu", steady_random(), |path| read_from(&data, path)).unwrap_or_else(|e| panic!("{e}")).world;
    assert_eq!(world.languages.len(), 10);
    let state = ScreenState { size: [2560, 1440], is_automatic: false, is_fullscreen: true, is_wide: true };
    let mut words = BTreeSet::new();
    for language in 0..10 {
        world.session.language = language;
        let word = |number: i32| {
            let text = world.text(number).unwrap().unwrap();
            world.effects.texts[text.index()].0.to_ascii_lowercase()
        };
        let own = LINES.map(word);
        // No other text says the same, so the page cannot be taken for another one.
        let count = world.languages[usize::from(language)].len() as i32;
        let same = |line: &Vec<u8>| (0..count).filter(|n| world.text(*n).unwrap().is_some() && word(*n) == *line).count();
        assert_eq!(own.each_ref().map(same), [1; 3], "language {language}");
        words.insert(own);
        for (i, number) in LINES.into_iter().enumerate() {
            let text = world.text(number).unwrap();
            world.effects.lines[i] = Line { text, opacity: 255, sways: i == 0, place: [600.0, 300.0 + 80.0 * i as f32], height: 20.0, ..Line::default() };
        }
        let lines: Vec<String> = exchanged(&world, &state).iter().map(|(_, e)| e.text.iter().map(|b| char::from(*b)).collect()).collect();
        println!("{language}: {lines:?}");
        assert_eq!(lines.len(), 3, "language {language}");
        assert!(lines[0].contains("2560x1440"));
    }
    // Low, medium and high of ten languages; only Danish and Norwegian are alike, and not in all three.
    assert_eq!(words.len(), 10);
}
