//! The folder for what the player keeps: saved games and settings. Never in the game's own data.

use duck_seam::FileChange;
use osp_engine::session::Moment;
use sdl3_sys::everything::{SDL_DateTime, SDL_GetCurrentTime, SDL_TimeToDateTime};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::{SystemTime, UNIX_EPOCH};

/// Everything of the game's lies below it, as in the original.
const TOP: &str = "Data";
/// Behind the name of a file that is still being written.
const UNFINISHED: &str = ".new";
/// Nothing the game keeps comes near it.
const LARGEST: u64 = 1 << 20;

/// A date and time from nanoseconds since 1970, by the clock on the player's wall.
fn moment(nanoseconds: i64) -> Moment {
    let mut t = SDL_DateTime::default();
    if !unsafe { SDL_TimeToDateTime(nanoseconds.into(), &mut t, true) } {
        return Moment::default();
    }
    let small = |n: i32| u8::try_from(n).unwrap_or(0);
    Moment {
        year: u16::try_from(t.year).unwrap_or(0),
        month: small(t.month),
        day: small(t.day),
        hour: small(t.hour),
        minute: small(t.minute),
        // A second that is put in now and then counts as the one before it.
        second: small(t.second).min(59),
    }
}

pub fn now() -> Moment {
    let mut ticks = Default::default();
    if unsafe { SDL_GetCurrentTime(&mut ticks) } { moment(ticks.into()) } else { Moment::default() }
}

fn when(time: SystemTime) -> Moment {
    moment(time.duration_since(UNIX_EPOCH).map_or(0, |t| t.as_nanos() as i64))
}

/// A file or folder that was found. Paths begin at the folder and have `/` between names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    /// `None` for a folder.
    pub bytes: Option<Vec<u8>>,
    pub when: Moment,
}

pub struct Folder {
    root: PathBuf,
}

/// Where programs of this player keep things, if the system says so.
pub fn usual_place() -> Option<PathBuf> {
    let from = |name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let place = if cfg!(windows) { from("APPDATA") } else { from("XDG_DATA_HOME").filter(|p| p.is_absolute()).or_else(|| Some(from("HOME")?.join(".local/share"))) };
    place.map(|p| p.join("reduckburg"))
}

impl Folder {
    /// Nothing is made on the disk before the first file.
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The place of a path of the game's. One that could lead out of the folder is refused.
    fn place(&self, path: &str) -> io::Result<PathBuf> {
        let is_name = |n: &str| !n.is_empty() && n != "." && n != ".." && !n.contains(['\\', ':', '\0']);
        let mut names = path.split('/');
        if names.next() != Some(TOP) || !names.clone().all(is_name) || names.next().is_none() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{path} is no place for the game's files")));
        }
        Ok(path.split('/').fold(self.root.clone(), |at, name| at.join(name)))
    }

    /// Everything that is there, folders before what lies in them. What cannot be read is told and left out.
    pub fn found(&self) -> (Vec<Entry>, Vec<String>) {
        let (mut all, mut notes) = (vec![], vec![]);
        let mut open = vec![TOP.to_string()];
        while let Some(folder) = open.pop() {
            let place = self.root.join(&folder);
            let entries = match fs::read_dir(&place) {
                Ok(entries) => entries,
                Err(why) => {
                    if why.kind() != io::ErrorKind::NotFound {
                        notes.push(format!("{}: {why}", place.display()));
                    }
                    continue;
                }
            };
            for entry in entries.flatten() {
                let Some(name) = entry.file_name().to_str().map(String::from) else { continue };
                // Links are not followed: they could lead anywhere.
                let (Ok(kind), Ok(about)) = (entry.file_type(), entry.metadata()) else { continue };
                let path = format!("{folder}/{name}");
                let when = about.modified().map_or(Moment::default(), when);
                if kind.is_dir() {
                    all.push(Entry { path: path.clone(), bytes: None, when });
                    open.push(path);
                } else if kind.is_file() && !name.ends_with(UNFINISHED) {
                    match fs::read(entry.path()) {
                        _ if about.len() > LARGEST => notes.push(format!("{path} is too large to be the game's")),
                        Ok(bytes) => all.push(Entry { path, bytes: Some(bytes), when }),
                        Err(why) => notes.push(format!("{path}: {why}")),
                    }
                }
            }
        }
        all.sort_by(|a, b| a.path.cmp(&b.path));
        (all, notes)
    }

    pub fn carry_out(&self, change: &FileChange) -> io::Result<()> {
        match change {
            FileChange::Folder { path } => fs::create_dir_all(self.place(path)?),
            FileChange::Write { path, bytes } => write(&self.place(path)?, bytes),
            FileChange::Remove { path } => remove(&self.place(path)?),
        }
    }

    /// Whether a file can be written here now.
    pub fn takes_files(&self) -> io::Result<()> {
        let place = self.root.join(TOP).join(format!("try{UNFINISHED}"));
        write(&place, b"try")?;
        fs::remove_file(place)
    }

    /// The settings of the port itself lie beside. A sign that is none, from another editor, spoils only its own line.
    pub fn read_settings(&self) -> io::Result<String> {
        match fs::read(self.root.join("settings.txt")) {
            // Some editors of Windows put a mark in front that nobody sees.
            Ok(bytes) => Ok(String::from_utf8_lossy(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes)).into_owned()),
            Err(why) if why.kind() == io::ErrorKind::NotFound => Ok(String::new()),
            Err(why) => Err(why),
        }
    }

    /// Puts these settings in the place of older ones. Everything else that the player wrote there stays; what cannot be read is not replaced.
    pub fn write_settings(&self, new: &[(String, String)]) -> io::Result<()> {
        let is_old = |line: &str| line.split_once('=').is_some_and(|(name, _)| new.iter().any(|n| n.0 == name.trim()));
        let mut text: String = self.read_settings()?.lines().filter(|l| !is_old(l)).map(|l| format!("{l}\n")).collect();
        text.extend(new.iter().map(|(name, value)| format!("{name} = {value}\n")));
        write(&self.root.join("settings.txt"), text.as_bytes())
    }
}

/// What the writer is asked for.
enum Task {
    Change(FileChange),
    Settings(Vec<(String, String)>),
    /// Whether a file can be written now.
    Try,
}

/// What became of a task.
#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    Kept,
    /// Which file, and why not.
    Lost { what: String, why: String },
    CanWrite(bool),
}

/// Writes beside the game, one after the other in the order in which it was asked: until a file is safely on a disk it can take most of
/// a second, and the picture must not wait for that.
pub struct Writer {
    tasks: Option<Sender<Task>>,
    answers: Receiver<Answer>,
    thread: Option<JoinHandle<()>>,
}

impl Writer {
    pub fn new(folder: Folder) -> Self {
        let (tasks, to_do) = channel();
        let (say, answers) = channel();
        let work = move || {
            for task in to_do {
                let lost = |what: &str, why: io::Error| Answer::Lost { what: what.into(), why: why.to_string() };
                let answer = match task {
                    Task::Change(change) => {
                        let (FileChange::Write { path, .. } | FileChange::Folder { path } | FileChange::Remove { path }) = &change;
                        folder.carry_out(&change).map_or_else(|why| lost(path, why), |()| Answer::Kept)
                    }
                    Task::Settings(new) => folder.write_settings(&new).map_or_else(|why| lost("settings.txt", why), |()| Answer::Kept),
                    Task::Try => Answer::CanWrite(folder.takes_files().is_ok()),
                };
                // Nobody listens any more: the rest is written all the same.
                let _ = say.send(answer);
            }
        };
        Self { tasks: Some(tasks), answers, thread: Some(std::thread::spawn(work)) }
    }

    fn ask(&self, task: Task) {
        self.tasks.as_ref().expect("a writer that was not ended").send(task).expect("the writer lives as long as this");
    }

    pub fn change(&self, change: FileChange) {
        self.ask(Task::Change(change));
    }

    pub fn settings(&self, new: Vec<(String, String)>) {
        self.ask(Task::Settings(new));
    }

    pub fn try_again(&self) {
        self.ask(Task::Try);
    }

    /// What was done since the last call. Never waits.
    pub fn answers(&self) -> Vec<Answer> {
        self.answers.try_iter().collect()
    }

    /// Waits until all is written, and gives what was not told yet.
    pub fn end(&mut self) -> Vec<Answer> {
        self.wait();
        self.answers()
    }

    fn wait(&mut self) {
        self.tasks = None;
        if self.thread.take().is_some_and(|t| t.join().is_err()) {
            crate::tell!("the writer broke down");
        }
    }
}

/// However the program ends, nothing that was asked for is lost.
impl Drop for Writer {
    fn drop(&mut self) {
        self.wait();
    }
}

/// Windows refuses to rename or remove a file that another program has open, and one that looks for viruses opens every new file for a
/// moment. So this tries for up to half a second. It runs beside the game, see [`Writer`].
fn patiently<T>(mut act: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    const TRIES: u32 = 10;
    let mut done = act();
    for _ in 1..TRIES {
        // Elsewhere this means that the player has no right to it, and waiting changes nothing.
        let is_held = cfg!(windows) && matches!(&done, Err(why) if is_held(why));
        if !is_held {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
        done = act();
    }
    done
}

/// Access denied, used by another process, and a folder whose last file is not quite gone yet.
fn is_held(why: &io::Error) -> bool {
    matches!(why.raw_os_error(), Some(5 | 32 | 145))
}

/// The whole file or none of it: it gets its name only when it is on the disk.
fn write(place: &Path, bytes: &[u8]) -> io::Result<()> {
    let folder = place.parent().expect("a file in a folder");
    fs::create_dir_all(folder)?;
    let mut name = place.as_os_str().to_owned();
    name.push(UNFINISHED);
    let unfinished = PathBuf::from(name);
    let mut file = File::create(&unfinished)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    if let Err(why) = written.and_then(|()| patiently(|| fs::rename(&unfinished, place))) {
        let _ = fs::remove_file(&unfinished);
        return Err(why);
    }
    // The new name has to be on the disk, too. Windows does that by itself.
    if cfg!(unix) { File::open(folder)?.sync_all() } else { Ok(()) }
}

/// Never takes a folder with something in it. What is not there is gone already.
fn remove(place: &Path) -> io::Result<()> {
    let about = match fs::symlink_metadata(place) {
        Err(why) if why.kind() == io::ErrorKind::NotFound => return Ok(()),
        about => about?,
    };
    if !about.is_dir() {
        return patiently(|| fs::remove_file(place));
    }
    // Left by a program that was cut off.
    for entry in fs::read_dir(place)?.flatten() {
        if entry.file_name().to_str().is_some_and(|n| n.ends_with(UNFINISHED)) && entry.file_type()?.is_file() {
            patiently(|| fs::remove_file(entry.path()))?;
        }
    }
    patiently(|| fs::remove_dir(place))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own for each test, gone afterwards.
    struct Scratch(Folder);

    impl Scratch {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir().join(format!("reduckburg-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            Self(Folder::new(root))
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0.root);
        }
    }

    fn file(path: &str, bytes: &[u8]) -> FileChange {
        FileChange::Write { path: path.into(), bytes: bytes.into() }
    }

    fn paths(folder: &Folder) -> Vec<String> {
        folder.found().0.into_iter().map(|e| e.path).collect()
    }

    #[test]
    fn what_was_written_is_found_again() {
        let scratch = Scratch::new("found");
        let folder = &scratch.0;
        assert_eq!(folder.found(), (vec![], vec![]), "nothing is there at first, and that is no mistake");
        folder.takes_files().unwrap();
        folder.carry_out(&FileChange::Folder { path: "Data/SaveGame/Slot2".into() }).unwrap();
        folder.carry_out(&file("Data/SaveGame/Slot1/General.sav", b"old")).unwrap();
        folder.carry_out(&file("Data/SaveGame/Slot1/General.sav", b"new")).unwrap();
        let slots = ["Data/SaveGame", "Data/SaveGame/Slot1", "Data/SaveGame/Slot1/General.sav", "Data/SaveGame/Slot2"];
        assert_eq!(paths(folder), slots);
        let found = &folder.found().0[2];
        assert_eq!(found.bytes.as_deref(), Some(&b"new"[..]));
        // Just now, as far as a test can say.
        assert!(found.when.year >= 2024 && found.when <= now(), "{:?}", found.when);

        // Something that was cut off is neither found nor in the way.
        fs::write(folder.root.join("Data/SaveGame/Slot2/General.sav.new"), "ha").unwrap();
        assert_eq!(paths(folder), slots);
        folder.carry_out(&FileChange::Remove { path: "Data/SaveGame/Slot2".into() }).unwrap();
        assert_eq!(paths(folder), slots[..3]);
    }

    #[test]
    fn only_what_is_empty_is_removed_with_its_folder() {
        let scratch = Scratch::new("remove");
        let folder = &scratch.0;
        let slot = FileChange::Remove { path: "Data/SaveGame/Slot1".into() };
        folder.carry_out(&slot).unwrap();
        folder.carry_out(&file("Data/SaveGame/Slot1/trail.lev", b"x")).unwrap();
        assert!(folder.carry_out(&slot).is_err());
        assert_eq!(paths(folder).len(), 3, "nothing is lost");
        folder.carry_out(&FileChange::Remove { path: "Data/SaveGame/Slot1/trail.lev".into() }).unwrap();
        folder.carry_out(&slot).unwrap();
        assert_eq!(paths(folder), ["Data/SaveGame"]);
    }

    #[test]
    fn no_path_leads_out_of_the_folder() {
        let folder = Folder::new("/nowhere".into());
        for bad in ["", "Data", "Data/", "/etc/x", "../x", "Data/../../x", "Data//x", "Data/./x", "Other/x", "Data/c:x", "Data/a\\..\\x"] {
            assert_eq!(folder.place(bad).unwrap_err().kind(), io::ErrorKind::InvalidInput, "{bad:?}");
        }
        assert_eq!(folder.place("Data/Options/Current.cfg").unwrap(), Path::new("/nowhere/Data/Options/Current.cfg"));
    }

    #[test]
    fn a_folder_that_cannot_be_written_to_says_so() {
        let scratch = Scratch::new("denied");
        // A file where the folder should be.
        fs::create_dir_all(&scratch.0.root).unwrap();
        fs::write(scratch.0.root.join(TOP), "in the way").unwrap();
        assert!(scratch.0.takes_files().is_err());
        assert!(scratch.0.carry_out(&file("Data/Options/Current.cfg", b"x")).is_err());
    }

    #[test]
    fn the_writer_keeps_the_order_and_ends_with_everything_done() {
        let scratch = Scratch::new("writer");
        let mut writer = Writer::new(Folder::new(scratch.0.root.clone()));
        let path = "Data/SaveGame/Slot1/General.sav";
        for i in 0..20u8 {
            writer.change(file(path, &[i]));
        }
        writer.settings(vec![("language".into(), "german".into())]);
        writer.change(FileChange::Remove { path: "Data/SaveGame".into() });
        writer.try_again();
        let mut answers = writer.answers();
        // Nobody waits for it in between.
        let begin = std::time::Instant::now();
        while answers.len() < 23 && begin.elapsed().as_secs() < 20 {
            answers.extend(writer.answers());
        }
        assert_eq!(answers.iter().filter(|a| **a == Answer::Kept).count(), 21);
        assert!(matches!(&answers[21], Answer::Lost { what, .. } if what == "Data/SaveGame"), "a full folder stays");
        assert_eq!(answers[22], Answer::CanWrite(true));
        writer.change(file(path, b"last"));
        assert_eq!(writer.end(), [Answer::Kept]);
        assert_eq!(scratch.0.found().0.last().unwrap().bytes.as_deref(), Some(&b"last"[..]));
        assert_eq!(scratch.0.read_settings().unwrap(), "language = german\n");
    }

    #[test]
    fn a_broken_line_costs_no_other_setting() {
        let scratch = Scratch::new("broken");
        let folder = &scratch.0;
        fs::create_dir_all(folder.root()).unwrap();
        fs::write(folder.root().join("settings.txt"), b"fullscreen = on\nm\xfcll\nlanguage = french\n").unwrap();
        folder.write_settings(&[("language".into(), "german".into())]).unwrap();
        let now = folder.read_settings().unwrap();
        assert!(now.starts_with("fullscreen = on\n") && now.ends_with("language = german\n"), "{now}");
        // Something is there that cannot be read: it stays.
        fs::remove_file(folder.root().join("settings.txt")).unwrap();
        fs::create_dir(folder.root().join("settings.txt")).unwrap();
        assert!(folder.read_settings().is_err() && folder.write_settings(&[("language".into(), "german".into())]).is_err());
    }

    #[test]
    fn a_file_from_an_editor_of_windows_is_read_and_kept() {
        let scratch = Scratch::new("editor");
        let folder = &scratch.0;
        fs::create_dir_all(folder.root()).unwrap();
        fs::write(folder.root().join("settings.txt"), b"\xef\xbb\xbffullscreen = on\r\nlanguage = french\r\n").unwrap();
        let mut settings = duck_settings::Settings::new(duck_settings::Preset::Modern);
        assert!(settings.read(&folder.read_settings().unwrap()).is_empty());
        assert!(settings.fullscreen);
        folder.write_settings(&[("fullscreen".into(), "off".into())]).unwrap();
        assert_eq!(folder.read_settings().unwrap(), "language = french\nfullscreen = off\n");
    }

    /// What a program that looks for viruses does: it has the file open while the game wants to replace it.
    #[test]
    fn a_file_that_is_being_read_is_replaced_and_removed() {
        let scratch = Scratch::new("read");
        let folder = &scratch.0;
        let path = "Data/SaveGame/Slot1/General.sav";
        folder.carry_out(&file(path, b"old")).unwrap();
        let open = File::open(folder.root().join(path)).unwrap();
        let reader = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(200));
            drop(open);
        });
        folder.carry_out(&file(path, b"new")).unwrap();
        assert_eq!(folder.found().0.last().unwrap().bytes.as_deref(), Some(&b"new"[..]));
        folder.carry_out(&FileChange::Remove { path: path.into() }).unwrap();
        folder.carry_out(&FileChange::Remove { path: "Data/SaveGame/Slot1".into() }).unwrap();
        reader.join().unwrap();
        assert_eq!(paths(folder), ["Data/SaveGame"]);
    }

    #[test]
    fn other_settings_of_the_player_stay() {
        let scratch = Scratch::new("settings");
        let folder = &scratch.0;
        folder.write_settings(&[("fullscreen".into(), "on".into()), ("language".into(), "french".into())]).unwrap();
        folder.write_settings(&[("language".into(), "english".into()), ("resolution".into(), "600".into())]).unwrap();
        assert_eq!(folder.read_settings().unwrap(), "fullscreen = on\nlanguage = english\nresolution = 600\n");
    }
}
