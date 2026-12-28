//! Every file of the disc that the game can ask for, asked for in two folders: a sound that is missing is silent in the game and nobody
//! is told, so what one folder has and the other has not is looked for here.
//!
//! `DUCK_DATA=<Data of the folder to try> DUCK_WHOLE=<Data of the whole disc> cargo test --release -p duck-game --test what_it_asks_for -- --ignored --nocapture`
//!
//! The films lie in the folder `Donald` beside each, as on the disc.

use duck_formats::description::Description;
use duck_formats::video::LANGUAGES;
use duck_game::between::Sources;
use duck_game::level_start::{level_names, open, read_from};
use duck_game::loading::{Film, LoadingPicture};
use duck_game::sounds::load;
use duck_game::stage::steady_random;
use duck_game::visit::Visit;
use osp_engine::sound::EventId;
use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// Length and hash of a file's content; `None` if it could not be read.
type Content = Option<(usize, u64)>;

/// A folder like the disc's, that notes what is asked for.
struct Files {
    root: PathBuf,
    /// A file that is there, but is not given.
    hidden: Option<String>,
    asked: RefCell<BTreeMap<String, Content>>,
    /// Sounds that are silent.
    told: RefCell<BTreeSet<String>>,
    /// What went wrong. Whatever comes after it was not asked for.
    failed: RefCell<BTreeSet<String>>,
}

impl Files {
    fn new(root: &Path, hidden: Option<&str>) -> Rc<Self> {
        let (asked, told, failed) = Default::default();
        Rc::new(Self { root: root.into(), hidden: hidden.map(str::to_lowercase), asked, told, failed })
    }

    /// `path` begins with the folder: `Data` or `Donald`.
    fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        let key = path.to_lowercase();
        let hidden = self.hidden.as_ref() == Some(&key);
        let data = if hidden { Err(format!("{path} is hidden")) } else { read_from(&self.root, path) };
        self.asked.borrow_mut().entry(key).or_insert_with(|| {
            let data = data.as_ref().ok()?;
            let mut hasher = DefaultHasher::new();
            data.hash(&mut hasher);
            Some((data.len(), hasher.finish()))
        });
        data
    }

    fn tell(&self, what: String) {
        self.told.borrow_mut().insert(what);
    }

    fn fail(&self, what: String) {
        self.failed.borrow_mut().insert(what);
    }

    fn found(&self) -> BTreeSet<String> {
        self.asked.borrow().iter().filter(|(_, content)| content.is_some()).map(|(path, _)| path.clone()).collect()
    }
}

fn sources(files: &Rc<Files>) -> Sources {
    let (data, films) = (files.clone(), files.clone());
    Sources {
        data: Box::new(move |path| data.read(&format!("Data/{path}"))),
        films: Box::new(move |path| films.read(&format!("Donald/{path}"))),
        textures: files.read("Data/Textures.cnt").expect("the textures"),
        // As in the program.
        speech: "english".into(),
    }
}

fn settings(sources: &Sources, path: &str) -> Description {
    Description::parse(&(sources.data)(path).unwrap()).unwrap()
}

/// The sounds that these events lead to, in all languages.
fn ask_for_sounds(files: &Files, sources: &Sources, events: &[EventId], languages: &[u8], whose: &str) {
    let folders: BTreeSet<&str> = languages.iter().map(|l| sources.speech_in(*l)).collect();
    for folder in folders {
        match load(events, folder, &sources.data) {
            Ok(sounds) => sounds.missing.iter().for_each(|name| files.tell(format!("{whose}, {folder}: silent, without {name}"))),
            Err(why) => files.fail(format!("{whose}, {folder}: {why}")),
        }
    }
}

/// What a level needs until its first step, with its picture and its textures.
fn ask_for_level(files: &Files, sources: &Sources, name: &str) {
    match LoadingPicture::read(&settings(sources, &format!("World/Levels/{name}/{name}.dsb"))) {
        Some(picture) => drop(sources.whole_picture(&picture.name).map_err(|why| files.fail(format!("{name}: no picture: {why}")))),
        None => files.fail(format!("{name}: its settings name no picture")),
    }
    let start = match open(name, steady_random(), &sources.data) {
        Ok(start) => start,
        Err(why) => return files.fail(format!("{name}: {why}")),
    };
    let every: Vec<u8> = (0..LANGUAGES.len() as u8).collect();
    ask_for_sounds(files, sources, &start.events, &every, name);
    // It looks for each of its textures and fails if there is one that it does not find.
    let begun = load(&start.events, sources.speech_in(0), &sources.data).and_then(|sounds| Visit::new(start, &sources.textures, sounds, 1.0 / 60.0));
    if let Err(why) = begun {
        files.fail(format!("{name}: {why}"));
    }
}

/// Everything there is: 27 levels and four films, in ten languages.
fn ask_for_all(files: &Rc<Files>) {
    let sources = sources(files);
    let game = settings(&sources, "Game.dsb");
    let first = LoadingPicture::read(&game).expect("the publisher's picture");
    sources.whole_picture(&first.name).unwrap();
    let names = level_names(&game);
    assert_eq!(names.len(), 27);
    for name in &names {
        ask_for_level(files, &sources, name);
    }
    for film in [Film::Logo, Film::Intro, Film::Lost, Film::Ending] {
        if let Err(why) = (sources.films)(film.file()) {
            files.fail(format!("no film: {why}"));
        }
        for language in 0..LANGUAGES.len() as u8 {
            // The first event of its bank is its sound. Without the sound the film would end at once.
            let event = EventId(u32::from(film.bank(language)) << 16);
            ask_for_sounds(files, &sources, &[event], &[language], &format!("{film:?} in {}", LANGUAGES[usize::from(language)]));
        }
    }
}

/// What one has and the other has not, or has otherwise.
fn apart(tried: &Files, whole: &Files) -> Vec<String> {
    let (tried, whole) = (tried.asked.borrow(), whole.asked.borrow());
    let paths: BTreeSet<&String> = tried.keys().chain(whole.keys()).collect();
    let content = |asked: &BTreeMap<String, Content>, path: &str| asked.get(path).copied().flatten();
    paths.into_iter().filter(|p| content(&tried, p) != content(&whole, p)).cloned().collect()
}

fn root(variable: &str) -> PathBuf {
    let data = PathBuf::from(std::env::var(variable).expect(variable));
    data.parent().expect("a folder around it").into()
}

fn files_below(folder: &Path, before: &str, all: &mut BTreeSet<String>) {
    for entry in std::fs::read_dir(folder).unwrap().map(|e| e.unwrap()) {
        let name = format!("{before}{}", entry.file_name().to_str().unwrap().to_lowercase());
        if entry.path().is_dir() {
            files_below(&entry.path(), &format!("{name}/"), all);
        } else {
            all.insert(name);
        }
    }
}

#[test]
#[ignore = "needs the disc's files, in two folders"]
fn a_folder_has_all_that_the_whole_disc_has() {
    let [tried, whole] = ["DUCK_DATA", "DUCK_WHOLE"].map(root);
    assert_ne!(tried.canonicalize().unwrap(), whole.canonicalize().unwrap(), "that would compare nothing");
    let [tried, whole] = [tried, whole].map(|root| Files::new(&root, None));
    ask_for_all(&whole);
    ask_for_all(&tried);
    let found = whole.found();
    let not_found: Vec<String> = whole.asked.borrow().keys().filter(|p| !found.contains(*p)).cloned().collect();
    println!("{} files are asked for and there; {} paths are asked for that the whole disc has not either:", found.len(), not_found.len());
    not_found.iter().for_each(|path| println!("  {path}"));
    println!("what is silent with the whole disc:");
    whole.told.borrow().iter().for_each(|what| println!("  {what}"));
    let mut there = BTreeSet::new();
    files_below(&tried.root, "", &mut there);
    println!("in the folder, but nobody asks for it:");
    there.difference(&found).for_each(|path| println!("  {path}"));

    // Else two that stop at the same place would be the same.
    assert!(whole.failed.borrow().is_empty(), "with the whole disc: {:#?}", whole.failed.borrow());
    let missing = apart(&tried, &whole);
    let failed = tried.failed.borrow();
    let more_told: Vec<String> = tried.told.borrow().difference(&whole.told.borrow()).cloned().collect();
    assert!(missing.is_empty() && more_told.is_empty() && failed.is_empty(), "other than with the whole disc: {missing:#?} {more_told:#?} {failed:#?}");
    // Four films, the banks, and four files for each level at least.
    assert!(found.len() > 250, "{} files are too few for the whole game", found.len());
}

/// The test above must see it when a single sound is missing.
#[test]
#[ignore = "needs the disc's files"]
fn a_missing_sound_is_noticed() {
    let root = root("DUCK_DATA");
    let ask = |hidden: Option<&str>| {
        let files = Files::new(&root, hidden);
        ask_for_level(&files, &sources(&files), "trail");
        files
    };
    let all = ask(None);
    assert!(all.failed.borrow().is_empty(), "{:?}", all.failed.borrow());
    let sound = all.found().into_iter().find(|path| path.ends_with(".apm")).expect("trail has music");
    let without = ask(Some(&sound));
    assert_eq!(apart(&without, &all), [sound.clone()]);
    let name = sound.rsplit('/').next().unwrap();
    let told = without.told.borrow().difference(&all.told.borrow()).any(|what| what.to_lowercase().contains(name));
    assert!(told, "{sound}: {:?}", without.told.borrow());
}
