//! Pictures of buttons in all texts of all languages. `DUCK_DATA` names the disc's data folder.

use duck_formats::description::Description;
use duck_game::level_start::{level_names, open, read_from};
use duck_game::prompts;
use duck_game::sounds::LevelSounds;
use duck_game::stage::steady_random;
use duck_game::visit::Visit;
use duck_host::buttons::{draw, names, Font};
use osp_engine::draw::{ButtonPicture, Buttons, TextureId};
use osp_engine::effects::{Instead, Line, Quad};
use osp_engine::world::World;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

const ROWS: f32 = 3.0;

/// What is left and right in each row of a text. A picture that lies lower than the last begins one.
fn rows(quads: &[Quad]) -> Vec<[f32; 2]> {
    let mut rows: Vec<(f32, [f32; 2])> = vec![];
    for q in quads {
        let [left, top, right, bottom] = q.rect;
        let middle = (top + bottom) / 2.0;
        match rows.iter_mut().find(|r| (r.0 - middle).abs() < ROWS / 2.0) {
            Some((_, [l, r])) => (*l, *r) = (l.min(left), r.max(right)),
            None => rows.push((middle, [left, right])),
        }
    }
    rows.into_iter().map(|r| r.1).collect()
}

/// A text as the player reads it, with `#` for a picture and without tags.
fn read(text: &[u8], places: &[osp_engine::effects::Place]) -> String {
    let (mut out, mut at, mut places) = (String::new(), 0, places.iter().peekable());
    while at < text.len() || places.peek().is_some() {
        if let Some(place) = places.next_if(|p| p.from == at) {
            at += place.length;
            out.push_str(match place.shows {
                Instead::Button(_) => "#",
                Instead::Space => " ",
                Instead::Nothing => "",
            });
        } else if text[at] == b'/' {
            let length = text[at..].iter().position(|b| *b == b':').expect("a tag with its end") + 1;
            out.push_str(if text[at + 1].eq_ignore_ascii_case(&b'l') { "\n" } else { "" });
            at += length;
        } else {
            out.push(char::from(text[at]));
            at += 1;
        }
    }
    out
}

/// How many texts name keys. In the US edition two Swedish ones speak of the wrong key, and stay as they are.
fn expected(world: &World) -> usize {
    const SWEDISH: i32 = World::FIRST_COMMON_TEXT + 27;
    let name = world.text(SWEDISH).flatten().expect("the name of a language");
    if world.effects.texts[name.index()].0 == b"Swedish" { 234 } else { 236 }
}

#[test]
#[ignore = "needs the disc's files"]
fn every_text_that_names_a_key_shows_its_picture() {
    let data = PathBuf::from(std::env::var("DUCK_DATA").expect("DUCK_DATA"));
    let archive = read_from(&data, "Textures.cnt").unwrap();
    let start = || open("trail", steady_random(), |path| read_from(&data, path)).unwrap();
    let mut world = start().world;
    let places = prompts::of_the_texts(&world);
    assert_eq!(places.len(), expected(&world), "texts that are not as the list knows them");

    // The letters are those that the program gets.
    let assets = Visit::new(start(), &archive, LevelSounds::default(), 1.0 / 60.0).unwrap().take_assets().unwrap();
    let texture = |id: TextureId| assets.textures.iter().find(|t| t.0 == id).map(|t| &t.1);
    let font = Font::new(assets.letters.iter().map(|id| texture((*id)?))).expect("the game's letters");
    let mut wide = BTreeMap::new();
    for (family, all) in names() {
        for name in all {
            let picture = draw(&format!("{family}/{name}"), &font, 64).unwrap_or_else(|| panic!("{family}/{name}"));
            wide.insert(format!("{family}/{name}"), picture.width as f32 / 64.0);
        }
    }
    let buttons = |names: [&str; 4]| {
        Buttons(std::array::from_fn(|i| ButtonPicture { texture: TextureId(900 + i as u32), width: wide[names[i]] }))
    };
    let devices = [
        buttons(["keyboard/v", "keyboard/b", "keyboard/enter", "keyboard/arrows"]),
        buttons(["xbox/a", "xbox/x", "xbox/a", "xbox/left_stick"]),
        buttons(["playstation/cross", "playstation/square", "playstation/cross", "playstation/left_stick"]),
    ];

    let mut languages = BTreeSet::new();
    let mut shown = 0;
    for (language, texts) in world.languages.clone().into_iter().enumerate() {
        for (number, id) in texts.into_iter().enumerate().filter_map(|(n, id)| Some((n, id?))) {
            let Some(places) = prompts::of_the_texts(&world).remove(&id) else { continue };
            languages.insert(language);
            let what = format!("text {number} of language {language}");
            let text = world.effects.texts[id.index()].0.clone();
            let words = read(&text, &places);
            let pictures = places.iter().filter(|p| matches!(p.shows, Instead::Button(_))).count();
            // Each picture stands alone, like a word, and no key is left in words.
            // One Swedish text of the US edition has no space there, on the disc already.
            let words = if words.ends_with("och\ntryck#") { words.replace("tryck#", "tryck #") } else { words };
            for (i, _) in words.match_indices('#') {
                let near = [words[..i].chars().next_back(), words[i + 1..].chars().next()];
                assert!(!near.into_iter().flatten().any(|c| c.is_alphanumeric() || c == '#' || c == '-'), "{what}: {words:?}");
                assert!(!words[..i].ends_with("  ") && !words[i + 1..].starts_with("  "), "{what}: {words:?}");
            }
            let keys = ["B", "V", "ENTER"];
            let left: Vec<_> = words.split(|c: char| !c.is_alphanumeric()).filter(|w| keys.contains(&w.to_uppercase().as_str())).collect();
            // "To enter" a name is no key.
            assert!(left.iter().all(|w| *w == "enter") && left.len() <= 1, "{what}: {words:?}");

            world.effects.lines[0] = Line { text: Some(id), place: [100.0, 100.0], height: 15.0, opacity: 255, ..Line::default() };
            let before = rows(&world.effects.overlay(false, &[]));
            for buttons in &devices {
                let quads = world.effects.overlay_with(false, &[], Some((&prompts::of_the_texts(&world), buttons, 0.75)));
                assert_eq!(quads.iter().filter(|q| q.button.is_some()).count(), pictures, "{what}");
                let now = rows(&quads);
                assert_eq!(now.len(), before.len(), "{what}: another number of rows");
                for (now, before) in now.iter().zip(&before) {
                    let is_wider = now[0] < before[0].min(0.0) || now[1] > before[1].max(100.0);
                    assert!(!is_wider, "{what}: from {before:?} to {now:?}");
                }
                shown += pictures;
            }
        }
    }
    assert_eq!(languages.len(), 10);
    println!("{} texts, {shown} pictures shown", places.len());

    // Without the wish nothing is another than before.
    assert!(world.effects.overlay(false, &[]).iter().all(|q| q.button.is_none()));
}

/// The texts are the same in every level, so the list fits everywhere.
#[test]
#[ignore = "needs the disc's files"]
fn the_list_fits_in_every_level() {
    let data = PathBuf::from(std::env::var("DUCK_DATA").expect("DUCK_DATA"));
    for name in level_names(&Description::parse(&read_from(&data, "Game.dsb").unwrap()).unwrap()) {
        let world = open(&name, steady_random(), |path| read_from(&data, path)).unwrap().world;
        assert_eq!(prompts::of_the_texts(&world).len(), expected(&world), "{name}");
    }
}
