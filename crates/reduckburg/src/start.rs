//! The game from its menu, with the player's settings and kept games.

use crate::gaps::Gaps;
use duck_formats::video::LANGUAGES;
use duck_game::between::Sources;
use duck_game::disk::Found;
use duck_game::journey::{first_passage, Journey, Start, FIRST_LEVEL};
use duck_game::level_start::{files_of, find_in, read_from};
use duck_game::recorded_start;
use duck_host::ahead::{Ahead, Shelf};
use duck_host::keep::{self, Entry, Folder};
use duck_host::patient::Patient;
use duck_host::record::Recorder;
use duck_host::run::{run, Extras, Player, Sound, Summary, CANNOT_GO_ON};
use duck_host::tell;
use duck_importer::known::discs;
use duck_settings::{Preset, Resolution, Settings, Value};
use osp_engine::session::Screen;
use retro_wgpu::Backend;
use std::fs::File;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

/// The window before the player chose one.
const SIZE: (u32, u32) = (1280, 960);
/// Before the player chose one.
const ENGLISH: &str = "english";
/// What the game's own menu offers, as the original did.
const SIZES: [[u32; 2]; 3] = [[640, 480], [800, 600], [1024, 768]];
/// The line in the file of settings that says with which of the two the others began.
const PRESET: &str = "preset";

/// The settings of the player, and what they chose at the setup if they did.
#[derive(Debug, PartialEq)]
pub struct Kept {
    pub settings: Settings,
    pub preset: Option<Preset>,
    /// Lines that could not be understood.
    pub notes: Vec<String>,
}

pub fn name(preset: Preset) -> &'static str {
    match preset {
        Preset::Original => "original",
        Preset::Modern => "modern",
    }
}

/// `asked`: for this start only. It takes the place of what the player chose, and the single settings that they changed count for both.
pub fn read_settings(text: &str, asked: Option<Preset>) -> Kept {
    let is_preset = |line: &&str| line.split_once('=').is_some_and(|(name, _)| name.trim() == PRESET);
    let chosen = text.lines().filter(is_preset).filter_map(|line| line.split_once('=')).last().map(|(_, value)| value.trim());
    let preset = [Preset::Original, Preset::Modern].into_iter().find(|p| Some(name(*p)) == chosen);
    let mut settings = Settings::new(asked.or(preset).unwrap_or(Preset::Modern));
    let others: String = text.lines().filter(|line| !is_preset(line)).map(|line| format!("{line}\n")).collect();
    let mut notes: Vec<String> = settings.read(&others).iter().map(|p| format!("{p:?}")).collect();
    if let (Some(value), None) = (chosen, preset) {
        notes.push(format!("{PRESET} is {value:?}"));
    }
    Kept { settings, preset, notes }
}

/// In the order in which the game counts them.
pub fn language_of(settings: &Settings) -> Option<u8> {
    let name = settings.language?.write();
    LANGUAGES.iter().position(|l| l.eq_ignore_ascii_case(&name)).map(|n| n as u8)
}

/// Notes what was chosen at the setup.
pub fn keep_choice(folder: &Folder, preset: Preset, language: Option<u8>) -> std::io::Result<()> {
    let mut lines = vec![(PRESET.to_string(), name(preset).to_string())];
    lines.extend(language.and_then(|n| LANGUAGES.get(usize::from(n))).map(|l| ("language".to_string(), l.to_lowercase())));
    folder.write_settings(&lines)
}

fn journey(data: &Path, seed: u32, start: Start, shelf: Shelf) -> Result<Journey, String> {
    let textures = read_from(data, "Textures.cnt")?;
    let beside = data.parent().unwrap_or(Path::new(".")).to_path_buf();
    let folder = data.to_path_buf();
    let gaps = Rc::new(Gaps::new(discs()));
    let of_films = gaps.clone();
    let sources = Sources {
        data: Box::new(move |path| {
            let ready = find_in(&folder, path).ok().and_then(|path| shelf.take(&path));
            ready.map_or_else(|| gaps.read(&folder, path, &format!("Data/{path}")), Ok)
        }),
        // Found in any spelling, as everything below the data folder is.
        films: Box::new(move |path| {
            let path = format!("Donald/{path}");
            of_films.read(&beside, &path, &path)
        }),
        textures,
        speech: ENGLISH.into(),
    };
    Journey::begin(FIRST_LEVEL, first_passage(seed), start, sources).map_err(|e| e.to_string())
}

/// What the game is told at its start.
fn start(settings: &Settings, found: Vec<Entry>) -> Start {
    let mut sizes = SIZES.to_vec();
    let lines = match settings.resolution {
        Resolution::Original => Some(480),
        Resolution::Lines(n) => Some(n),
        // The menu shows HIGH as chosen where that means the same.
        Resolution::Window if settings.high_is_window => Some(Resolution::HIGH),
        Resolution::Window => None,
    };
    let current = sizes.iter().position(|s| Some(s[1]) == lines).unwrap_or_else(|| {
        sizes.push([SIZE.0, SIZE.1]);
        SIZES.len()
    });
    Start {
        found: found.into_iter().map(|Entry { path, bytes, when }| Found { path, bytes, when }).collect(),
        now: keep::now(),
        screen: Screen { sizes, offered: [Some(0), Some(1), Some(2)], current, wanted: None, ours: settings.own_screen_page },
        language: language_of(settings).unwrap_or(0),
        exact_brightness: settings.exact_brightness,
        more_keys_end_films: settings.more_keys_end_films,
        escape_ends: false,
        forgets_stick: false,
    }
}

/// A play that is not recorded is still a play.
fn recorder(file: &Path, settings: &Settings, seed: u32, start: &Start) -> Option<Recorder<Patient>> {
    let mut head = vec![
        ("commit", format!("reduckburg {}", crate::VERSION)),
        ("level", FIRST_LEVEL.into()),
        ("preset", settings.preset().map_or("own", name).into()),
        ("seed", seed.to_string()),
        ("language", settings.language.map_or(ENGLISH.into(), |l| l.write())),
    ];
    head.extend(settings.recorded());
    head.extend(recorded_start::lines(start));
    let begun = File::create_new(file).and_then(|file| Recorder::begin(Patient::new(file), &head));
    begun.map_err(|why| tell!("the play is not recorded: {why}")).ok()
}

/// What counts for this start before all that is kept.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Asked {
    pub preset: Option<Preset>,
    pub language: Option<u8>,
}

/// Why the game ended by itself.
#[derive(Debug)]
pub struct Fault {
    pub why: String,
    /// It has to do with the files of the game, so another copy of the disc can help.
    pub is_of_files: bool,
}

/// Until the player ends it. `data`: the folder of the game's files.
pub fn play(data: &Path, folder: Folder, asked: Asked, record: Option<&Path>) -> Result<(), Fault> {
    let text = folder.read_settings().unwrap_or_else(|why| {
        tell!("settings.txt: {why}");
        String::new()
    });
    let Kept { mut settings, notes, .. } = read_settings(&text, asked.preset);
    if let Some(language) = asked.language.and_then(|n| LANGUAGES.get(usize::from(n))) {
        settings.set("language", &language.to_lowercase()).unwrap_or_else(|why| tell!("the language {language}: {why:?}"));
    }
    notes.iter().for_each(|note| tell!("settings.txt: {note}"));
    let (found, notes) = folder.found();
    notes.iter().for_each(|note| tell!("not read: {note}"));
    // The original takes the milliseconds of its clock, too.
    let seed = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_millis() as u32);
    tell!("seed {seed}, {} files and folders of the player", found.len());
    let start = start(&settings, found);
    let player = Player { folder, languages: LANGUAGES.iter().map(|l| l.to_lowercase()).collect(), sizes: start.screen.sizes.clone(), is_there: true };
    let record = record.and_then(|file| recorder(file, &settings, seed, &start));
    let shelf = Shelf::default();
    let mut game = journey(data, seed, start, shelf.clone()).map_err(|why| Fault { why, is_of_files: true })?;
    let files = data.to_path_buf();
    let ahead = Ahead::new(Arc::new(move |level, with_picture| files_of(&files, level, with_picture)), shelf);
    let done = run(&mut game, &mut settings, SIZE, Backend::Vulkan, Sound::Device, Extras { player: Some(player), record, ahead: Some(ahead), ..Extras::default() });
    // Only the game itself, in the middle of which a file can be missing, says that it cannot go on.
    let done = done.map_err(|why| Fault { is_of_files: why.starts_with(CANNOT_GO_ON), why })?;
    say(&done);
    Ok(())
}

/// How it ran, for whoever is sent the log.
fn say(done: &Summary) {
    tell!("ended after {} steps and {} pictures in {:.1} s", done.steps, done.pictures, done.seconds);
    let [half, most, worst] = [50.0, 99.0, 100.0].map(|p| done.apart.percentile(p));
    tell!("from picture to picture: median {half:.1} ms, 99 % below {most:.1} ms, longest {worst:.1} ms");
    for l in done.late.iter().take(20) {
        tell!("  late at {:.2} s: {:.1} ms (game {:.1}, drawing {:.1}, waiting {:.1}, card and screen {:.1})", l.at, l.apart, l.stepping, l.drawing, l.waiting, l.showing);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_chosen_counts_until_something_else_is_asked_for() {
        let text = "preset = original\nlanguage = german\n";
        let kept = read_settings(text, None);
        assert_eq!((kept.preset, kept.settings.preset()), (Some(Preset::Original), Some(Preset::Original)));
        assert_eq!(kept.settings.language.map(|l| l.write()), Some("german".into()));
        assert_eq!(read_settings(text, Some(Preset::Modern)).settings.preset(), Some(Preset::Modern));
        assert_eq!(kept.notes, Vec::<String>::new());
    }

    #[test]
    fn without_a_choice_it_is_modern_and_the_setup_knows_that_nobody_chose() {
        let kept = read_settings("", None);
        assert_eq!((kept.preset, kept.settings.preset()), (None, Some(Preset::Modern)));
        let odd = read_settings("preset = blue\nnonsense\n", None);
        assert_eq!((odd.preset, odd.notes.len()), (None, 2));
    }

    #[test]
    fn every_language_of_the_game_is_kept() {
        for (n, language) in LANGUAGES.iter().enumerate() {
            let kept = read_settings(&format!("language = {}\n", language.to_lowercase()), None);
            assert_eq!((language_of(&kept.settings), kept.notes.len()), (Some(n as u8), 0), "{language}");
        }
    }

    #[test]
    fn a_choice_leaves_the_other_settings_alone() {
        let root = std::env::temp_dir().join(format!("reduckburg-choice-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("settings.txt"), "# mine\npreset = modern\nspeech_volume = 70\n").unwrap();
        keep_choice(&Folder::new(root.clone()), Preset::Original, Some(4)).unwrap();
        let text = std::fs::read_to_string(root.join("settings.txt")).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        assert!(text.contains("# mine\n") && text.contains("speech_volume = 70\n") && text.contains("preset = original\n"));
        assert_eq!(text.matches("preset").count(), 1);
        assert_eq!(read_settings(&text, None).settings.language.map(|l| l.write()), Some(LANGUAGES[4].to_lowercase()));
    }
}
