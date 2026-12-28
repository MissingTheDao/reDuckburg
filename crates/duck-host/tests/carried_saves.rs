//! CONTINUE with a folder of kept games that came from somewhere else, as it lies on the disk: from Windows to Linux, for example.
//! `DUCK_DATA=<the disc's Data folder> DUCK_SAVES=<the folder> cargo test --release -p duck-host --test carried_saves -- --ignored --nocapture`
//!
//! The folder is only read.

use duck_game::autosaves::{Autosave, FOLDER};
use duck_game::between::Sources;
use duck_game::disk::Found;
use duck_game::journey::{first_passage, Journey, Start, FIRST_LEVEL};
use duck_game::level_start::read_from;
use duck_game::saves;
use duck_host::keep::{Entry, Folder};
use duck_seam::{Game, MenuLine, MenuWish, OwnMenu, StepCause, StepInput};
use osp_engine::session::Kept;
use osp_engine::voice::VoiceReport;
use std::path::PathBuf;

const RETURN: u8 = 28;
const MAP: &str = "MapMonde";

fn sorted(kept: &Kept) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<_> = saves::write(kept).into_iter().map(|(name, bytes)| (name.to_lowercase(), bytes)).collect();
    files.sort();
    files
}

#[test]
#[ignore = "needs the disc and a folder of kept games"]
fn continue_goes_on_with_the_newest_of_its_own() {
    let data = PathBuf::from(std::env::var("DUCK_DATA").expect("DUCK_DATA"));
    let folder = Folder::new(PathBuf::from(std::env::var("DUCK_SAVES").expect("DUCK_SAVES")));
    let (found, notes) = folder.found();
    assert_eq!(notes, [""; 0]);
    let own = found.iter().filter(|e| e.path.starts_with(FOLDER) && e.path.ends_with(".sav"));
    let own: Vec<Autosave> = own.map(|e| Autosave::read(e.bytes.as_ref().unwrap()).unwrap_or_else(|why| panic!("{}: {why}", e.path))).collect();
    let newest = own.into_iter().max_by_key(|save| save.counter).expect("a game that was kept by itself");
    let name = String::from_utf8_lossy(&newest.name).into_owned();
    println!("{} files and folders; the newest of its own is number {}, {name:?}, of {}", found.len(), newest.counter, newest.when);

    let films = data.parent().unwrap().join("Donald");
    let textures = read_from(&data, "Textures.cnt").unwrap();
    let sources = Sources {
        data: Box::new(move |path| read_from(&data, path)),
        films: Box::new(move |path| read_from(&films, path)),
        textures,
        speech: "english".into(),
    };
    let found = found.into_iter().map(|Entry { path, bytes, when }| Found { path, bytes, when }).collect();
    let start = Start { found, language: 4, ..Start::default() };
    let mut game = Journey::begin(FIRST_LEVEL, first_passage(5), start, sources).unwrap();
    let (mut asked, mut said) = (0, vec![]);
    for step in 0..12_000 {
        if game.name() == MAP && game.level().is_some() {
            break;
        }
        // One press after the other: through the logo, the page of the language, and CONTINUE, which stands first in the menu.
        let mut input = StepInput::default();
        if step > 100 && step % 120 < 6 {
            input.press_key(RETURN);
        }
        let line = if game.can_continue() { MenuLine::Ready { begins: true } } else { MenuLine::Faint };
        let (wish, _) = game.hear_menu(&mut input, &OwnMenu { rows: None, continues: Some(line), ..OwnMenu::default() });
        let mut cause = StepCause { input, step_ms: 16, picture: 1.0 / 60.0, lost_ms: 0, voices: VoiceReport::default(), now: Default::default(), can_write: true, own: Default::default() };
        cause.own.continues = wish == Some(MenuWish::Continue);
        asked += usize::from(cause.own.continues);
        let stepped = game.step(&cause);
        assert_eq!(stepped.broken, None);
        said.extend(stepped.notes);
    }
    println!("{said:#?}");
    assert_eq!((game.name(), asked), (MAP, 1), "not NEW GAME and not LOAD");
    let world = game.world_mut().expect("on the map");
    world.note_progress();
    assert_eq!(world.session.letters, newest.name[..3]);
    assert_eq!(sorted(&world.session.underway), sorted(&newest.kept), "all that was reached");
    // Somebody stands there for a while.
    for _ in 0..600 {
        let cause = StepCause { input: StepInput::default(), step_ms: 16, picture: 1.0 / 60.0, lost_ms: 0, voices: VoiceReport::default(), now: Default::default(), can_write: true, own: Default::default() };
        assert_eq!(game.step(&cause).broken, None);
    }
    let stopped = game.level().unwrap().stage().stopped();
    assert!(stopped.is_empty(), "{stopped:?}");
}
