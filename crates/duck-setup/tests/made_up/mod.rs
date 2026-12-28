//! A made-up importer, and every page as it looks with it. For the tests and for the example that makes pictures of the pages.
#![allow(dead_code, reason = "each of them uses a part of it")]

use duck_setup::disc::{About, Discs, Fault, GoOn, Place, Trouble};
use duck_setup::pages::{Act, Heard, Page, Press, Setup, View, Wish};
use duck_setup::words::LANGUAGES;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

pub const LONG: &str = "/media/somebody/A rather long name for a disc that was made at home/Donald Duck Quack Attack (Europe) (En,Fr,De,Es,It).bin";

/// The name of the file says what becomes of it.
#[derive(Default)]
pub struct MadeUp {
    pub drives: Vec<Place>,
    pub drives_take: Duration,
    pub drives_panic: bool,
    pub is_whole: bool,
    pub copies: AtomicUsize,
}

pub fn name(place: &Place) -> String {
    place.path().file_stem().unwrap().to_string_lossy().into_owned()
}

pub fn part(to: &Path) -> PathBuf {
    to.with_extension("part")
}

impl Discs for MadeUp {
    type Found = String;

    fn drives(&self) -> Vec<Place> {
        std::thread::sleep(self.drives_take);
        assert!(!self.drives_panic, "made up");
        self.drives.clone()
    }

    fn look_at(&self, place: &Place) -> Result<(About, String), Trouble> {
        let wrong = |n: usize| (0..n).map(|i| format!("Data/World/Levels/Haunted_3_{i}/Haunted_3_{i}.sna")).collect();
        let edition = "Europe (English, French, German, Spanish, Italian), 2003 re-release".to_string();
        match name(place).as_str() {
            "gone" => Err(Trouble::NotThere),
            "scratched" => Err(Trouble::NotReadable { why: "Input/output error (os error 5)".into() }),
            "unread" => Err(Trouble::ImageNotReadable { why: "Input/output error (os error 5)".into() }),
            "cut" => Err(Trouble::BadImage { why: "in English".into() }),
            "cue" => Err(Trouble::CueAlone),
            "other" => Err(Trouble::NotTheGame),
            "holes" => Err(Trouble::Incomplete { edition, wrong: wrong(2) }),
            "many_holes" => Err(Trouble::Incomplete { edition, wrong: wrong(214) }),
            "new" | "new_slow" => Err(Trouble::Unknown { report: "Data/Game.dsb 100, not 98\n".into() }),
            "panics" => {
                std::thread::sleep(Duration::from_millis(30));
                panic!("made up")
            }
            name => Ok((About { edition, files: 1834, bytes: 512_345_678 }, name.into())),
        }
    }

    fn copy(&self, _: &Place, found: &String, to: &Path, go_on: GoOn) -> Result<(), Trouble> {
        let time = self.copies.fetch_add(1, Ordering::SeqCst);
        let part = part(to);
        std::fs::create_dir_all(&part).unwrap();
        let end = |result| {
            std::fs::remove_dir_all(&part).unwrap();
            result
        };
        let steps = if found == "slow" { 100_000 } else { 20 };
        for i in 0..steps {
            if !go_on(i, steps, &format!("Data/World/{i}.sna")) {
                return end(Err(Trouble::Stopped));
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let file = "Data/World/Levels/Haunted_3_1/Haunted_3_1.sna".to_string();
        match found.as_str() {
            "full" => end(Err(Trouble::DiskFull { needed: 512_345_678, free: Some(511_999_999) })),
            "unsaid" => end(Err(Trouble::DiskFull { needed: 512_345_678, free: None })),
            "worn" if time == 0 => end(Err(Trouble::Read { file, why: "Input/output error (os error 5)".into() })),
            "locked" => end(Err(Trouble::Write { file: LONG.into(), fault: Fault::Protected })),
            "busy" => end(Err(Trouble::Write { file: LONG.into(), fault: Fault::Busy })),
            "in_the_way" => end(Err(Trouble::Write { file: LONG.into(), fault: Fault::InTheWay })),
            "unfaithful" => end(Err(Trouble::Write { file: LONG.into(), fault: Fault::Unfaithful })),
            "odd" => end(Err(Trouble::Write { file: LONG.into(), fault: Fault::Other("Text file busy (os error 26)".into()) })),
            "wordless" => end(Err(Trouble::Write { file: LONG.into(), fault: Fault::Unsaid("in English".into()) })),
            "damaged" => end(Err(Trouble::Damaged { file })),
            _ => {
                std::fs::rename(&part, to).unwrap();
                Ok(())
            }
        }
    }

    fn list(&self, place: &Place, go_on: GoOn) -> Result<Option<String>, Trouble> {
        let steps = if name(place) == "new_slow" { 100_000 } else { 20 };
        for i in 0..steps {
            if !go_on(i, steps, "Data/Game.dsb") {
                return Ok(None);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(Some("Data/Game.dsb 100, not 98, 72199b61\n".into()))
    }

    fn is_whole(&self, _: &Path) -> bool {
        self.is_whole
    }
}

/// A folder of its own for each test, gone afterwards.
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new() -> Self {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!("duck-setup-{}-{number}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    pub fn game(&self) -> PathBuf {
        self.0.join("game")
    }

    pub fn saves(&self) -> PathBuf {
        self.0.join("saves")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn wait(setup: &mut Setup<MadeUp>, what: &str, until: impl Fn(&Setup<MadeUp>) -> bool) {
    let begin = Instant::now();
    loop {
        setup.look_after();
        if until(setup) {
            return;
        }
        assert!(begin.elapsed() < Duration::from_secs(10), "waits for {what} on {:?}", setup.page());
        std::thread::sleep(Duration::from_millis(1));
    }
}

pub fn wait_for(setup: &mut Setup<MadeUp>, page: Page) {
    wait(setup, &format!("{page:?}"), |s| *s.page() == page);
}

pub fn press(setup: &mut Setup<MadeUp>, press: Press) -> Option<Wish> {
    setup.hear(Heard::Press(press))
}

/// As the mouse does.
pub fn click(setup: &mut Setup<MadeUp>, act: Act) -> Option<Wish> {
    let button = setup.buttons().into_iter().find(|b| b.act == act).unwrap_or_else(|| panic!("no {act:?} on {:?}", setup.page()));
    let [left, top, width, height] = button.rect;
    setup.hear(Heard::Click([left + width / 2.0, top + height / 2.0]))
}

pub fn acts(setup: &Setup<MadeUp>) -> Vec<Act> {
    setup.buttons().iter().map(|b| b.act).collect()
}

pub fn selected(setup: &Setup<MadeUp>) -> Act {
    let view = setup.view();
    view.buttons[view.selected].act
}

/// Looks at a disc and waits for what comes of it.
pub fn look_at(setup: &mut Setup<MadeUp>, path: &str) {
    setup.hear(Heard::Path(path.into()));
    wait(setup, "an answer", |s| *s.page() != Page::Looking);
}

pub fn copy(setup: &mut Setup<MadeUp>, path: &str) {
    look_at(setup, path);
    assert_eq!(*setup.page(), Page::Found);
    click(setup, Act::Copy);
    assert_eq!(*setup.page(), Page::Copying);
}

/// Every page as it looks at its worst, in one language.
pub fn all_pages(language: u8) -> Vec<(String, View)> {
    let folder = Folder::new();
    // As long as the names of a real system.
    let game = folder.0.join("home/somebody/.local/share/reduckburg/game");
    let saves = game.with_file_name("saves");
    std::fs::create_dir_all(game.parent().unwrap()).unwrap();
    let drives = vec![Place::Folder(LONG.into()), Place::Image(LONG.into())];
    let mut all = vec![];
    let mut keep = |setup: &Setup<MadeUp>, what: &str| all.push((format!("{} {what}", LANGUAGES[usize::from(language)].name), setup.view()));

    let slow = MadeUp { drives_take: Duration::from_millis(50), ..MadeUp::default() };
    let mut setup = Setup::new(slow, game.clone(), saves.clone(), language);
    keep(&setup, "welcome");
    press(&mut setup, Press::Confirm);
    keep(&setup, "disc, still searching");
    wait(&mut setup, "no drives", |s| !s.is_searching());
    keep(&setup, "disc, nothing found");
    setup.hear(Heard::NoDialog);
    keep(&setup, "no dialog");

    let mut setup = Setup::new(MadeUp { drives, ..MadeUp::default() }, game.clone(), saves.clone(), language);
    press(&mut setup, Press::Confirm);
    wait(&mut setup, "the drives", |s| acts(s).contains(&Act::Drive(1)));
    keep(&setup, "disc");
    for path in ["gone", "scratched", "unread", "cut", "cue", "panics", "other", "many_holes", "new"] {
        look_at(&mut setup, &LONG.replace("Donald Duck Quack Attack (Europe) (En,Fr,De,Es,It)", path));
        keep(&setup, path);
    }
    click(&mut setup, Act::MakeList);
    keep(&setup, "reading");
    wait_for(&mut setup, Page::List);
    keep(&setup, "list");
    setup.hear(Heard::Path(LONG.into()));
    keep(&setup, "looking");
    wait_for(&mut setup, Page::Found);
    keep(&setup, "found");
    for path in ["full", "unsaid", "worn", "locked", "busy", "in_the_way", "unfaithful", "odd", "wordless", "damaged"] {
        // Which one fails at its first time only.
        let mut setup = Setup::new(MadeUp::default(), game.clone(), saves.clone(), language);
        copy(&mut setup, &format!("{path}.iso"));
        wait(&mut setup, "the trouble", |s| matches!(s.page(), Page::Trouble(_)));
        keep(&setup, path);
    }
    copy(&mut setup, "slow.iso");
    keep(&setup, "copying");
    press(&mut setup, Press::Back);
    keep(&setup, "stopping");
    setup.end();
    let mut setup = Setup::new(MadeUp { is_whole: true, ..MadeUp::default() }, game, saves, language);
    keep(&setup, "welcome, all is there");
    for page in ["look", "done"] {
        press(&mut setup, Press::Confirm);
        keep(&setup, page);
    }
    all
}
