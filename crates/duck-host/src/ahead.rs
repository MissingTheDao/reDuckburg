//! Reads the files of the next level in a thread of its own, as soon as nothing else has to be read before them.
//!
//! The game takes them from a [`Shelf`] in the place of the disk. What is not there it reads itself, and says itself what it cannot read. Until
//! the thread is done no step is made that needs the files, as in [`crate::hold`]: so the window answers and the bar grows, and a recorded play
//! has no trace of it.

use duck_seam::NextLevel;
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{Builder, JoinHandle};

/// The files that the game will read for a level, by its name, and whether the picture before it is wanted, too.
pub type FilesOf = Arc<dyn Fn(&str, bool) -> Vec<PathBuf> + Send + Sync>;
type Open = Arc<dyn Fn(&Path) -> io::Result<Box<dyn Read>> + Send + Sync>;

/// Files that were read whole and wait for the game.
#[derive(Clone, Default)]
pub struct Shelf(Arc<Mutex<HashMap<PathBuf, Vec<u8>>>>);

impl Shelf {
    fn files(&self) -> MutexGuard<'_, HashMap<PathBuf, Vec<u8>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Once for each: then it is gone from here.
    pub fn take(&self, path: &Path) -> Option<Vec<u8>> {
        self.files().remove(path)
    }
}

struct Reading {
    level: String,
    thread: Option<JoinHandle<()>>,
    /// The first file is done: the picture, if it was wanted.
    has_first: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
}

impl Drop for Reading {
    /// The thread ends by itself after the part that it is at. Nobody waits for it: a disk that does not answer would hold up the program.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

pub struct Ahead {
    files_of: FilesOf,
    open: Open,
    shelf: Shelf,
    reading: Option<Reading>,
}

impl Ahead {
    pub fn new(files_of: FilesOf, shelf: Shelf) -> Self {
        Self::by(files_of, shelf, Arc::new(|path| Ok(Box::new(File::open(path)?))))
    }

    fn by(files_of: FilesOf, shelf: Shelf, open: Open) -> Self {
        Self { files_of, open, shelf, reading: None }
    }

    /// Before each step: whether the game would have to wait for the disk in it.
    pub fn waits(&mut self, next: Option<NextLevel>) -> bool {
        if self.reading.as_ref().map(|r| r.level.as_str()) != next.map(|n| n.name) {
            // First it is told to stop, then the shelf is cleared: so nothing of it comes there afterwards.
            self.reading = None;
            *self.shelf.files() = HashMap::new();
            self.reading = next.map(|next| self.begin(next));
        }
        next.is_some_and(|n| n.is_due && self.is_busy() && !(n.with_picture && self.has_first()))
    }

    fn begin(&self, next: NextLevel) -> Reading {
        let (stop, has_first) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let (files_of, open, shelf) = (self.files_of.clone(), self.open.clone(), self.shelf.clone());
        let (is_stopped, first) = (stop.clone(), has_first.clone());
        let (level, with_picture) = (next.name.to_string(), next.with_picture);
        let work = move || {
            for path in files_of(&level, with_picture) {
                let content = open(&path).ok().and_then(|file| read(file, &is_stopped));
                let mut files = shelf.files();
                if is_stopped.load(Ordering::Relaxed) {
                    return;
                }
                files.extend(content.map(|content| (path, content)));
                first.store(true, Ordering::Release);
            }
        };
        // Without a thread the game reads as if this were not there.
        Reading { level: next.name.into(), thread: Builder::new().name("ahead".into()).spawn(work).ok(), has_first, stop }
    }

    fn has_first(&self) -> bool {
        self.reading.as_ref().is_some_and(|r| r.has_first.load(Ordering::Acquire))
    }

    fn is_busy(&self) -> bool {
        self.reading.as_ref().and_then(|r| r.thread.as_ref()).is_some_and(|thread| !thread.is_finished())
    }
}

/// The whole file, or nothing if it cannot be read or nobody wants it any more.
fn read(mut file: Box<dyn Read>, is_stopped: &AtomicBool) -> Option<Vec<u8>> {
    const PART: usize = 1 << 20;
    let (mut content, mut part) = (vec![], vec![0; PART]);
    // Asked after each answer of the disk, however little it gave.
    while !is_stopped.load(Ordering::Relaxed) {
        match file.read(&mut part) {
            Ok(0) => return Some(content),
            Ok(n) => content.extend_from_slice(&part[..n]),
            Err(why) if why.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// Every file has two bytes, its own number twice; the second one comes when `gate` lets it.
    struct Slow {
        number: u8,
        given: usize,
        gate: Arc<Mutex<()>>,
    }

    impl Read for Slow {
        fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
            if self.given == 2 || to.is_empty() {
                return Ok(0);
            }
            if self.given == 1 {
                drop(self.gate.lock());
            }
            self.given += 1;
            to[0] = self.number;
            Ok(1)
        }
    }

    /// Never ends, and gives a byte in each millisecond.
    struct Endless;

    impl Read for Endless {
        fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
            std::thread::sleep(Duration::from_millis(1));
            to[0] = 1;
            Ok(1)
        }
    }

    fn next(name: &str, is_due: bool) -> Option<NextLevel<'_>> {
        Some(NextLevel { name, with_picture: false, is_due })
    }

    fn soon(what: &str, mut is_so: impl FnMut() -> bool) {
        let begin = Instant::now();
        while !is_so() {
            assert!(begin.elapsed() < Duration::from_secs(20), "{what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn files(names: &[&str]) -> FilesOf {
        let names: Vec<PathBuf> = names.iter().map(PathBuf::from).collect();
        Arc::new(move |_, _| names.clone())
    }

    #[test]
    fn the_game_waits_only_when_it_needs_the_files_and_then_finds_them_whole() {
        let (gate, shelf) = (Arc::new(Mutex::new(())), Shelf::default());
        let of_files = gate.clone();
        let open: Open = Arc::new(move |path| match path.to_str() {
            Some("1") => Ok(Box::new(Slow { number: 1, given: 0, gate: of_files.clone() })),
            _ => Err(io::ErrorKind::NotFound.into()),
        });
        let mut ahead = Ahead::by(files(&["gone", "1"]), shelf.clone(), open);
        assert!(!ahead.waits(None));
        let closed = gate.lock().unwrap();
        assert!(!ahead.waits(next("trail", false)), "a film goes on meanwhile");
        assert!(ahead.waits(next("trail", true)));
        assert_eq!(shelf.take(Path::new("1")), None, "half a file is none");
        drop(closed);
        soon("it never ends", || !ahead.waits(next("trail", true)));
        assert_eq!(shelf.take(Path::new("1")), Some(vec![1, 1]));
        assert_eq!(shelf.take(Path::new("1")), None, "once");
        assert_eq!(shelf.take(Path::new("gone")), None, "the game tries it itself and tells of it");
        assert!(!ahead.waits(next("trail", true)), "it is read once for a level");
    }

    #[test]
    fn for_the_picture_nobody_waits_longer_than_for_the_picture() {
        let (of_picture, of_level) = (Arc::new(Mutex::new(())), Arc::new(Mutex::new(())));
        let (shelf, gates) = (Shelf::default(), [of_picture.clone(), of_level.clone()]);
        let open: Open = Arc::new(move |path| {
            let n = usize::from(path != Path::new("picture"));
            Ok(Box::new(Slow { number: n as u8 + 1, given: 0, gate: gates[n].clone() }))
        });
        let mut ahead = Ahead::by(files(&["picture", "level"]), shelf.clone(), open);
        let picture = |is_due| Some(NextLevel { name: "trail", with_picture: true, is_due });
        let (no_picture, no_level) = (of_picture.lock().unwrap(), of_level.lock().unwrap());
        assert!(!ahead.waits(picture(false)), "a film goes on meanwhile");
        assert!(ahead.waits(picture(true)), "both would read the same file");
        drop(no_picture);
        soon("it never ends", || !ahead.waits(picture(true)));
        assert_eq!(shelf.take(Path::new("picture")), Some(vec![1, 1]));
        assert!(ahead.waits(next("trail", true)), "the level is not there yet");
        drop(no_level);
        soon("it never ends", || !ahead.waits(next("trail", true)));
        assert_eq!(shelf.take(Path::new("level")), Some(vec![2, 2]));
    }

    #[test]
    fn what_nobody_took_is_gone_when_the_level_begins() {
        let (gate, shelf) = (Arc::new(Mutex::new(())), Shelf::default());
        let open: Open = Arc::new(move |_| Ok(Box::new(Slow { number: 7, given: 0, gate: gate.clone() })));
        let mut ahead = Ahead::by(files(&["7"]), shelf.clone(), open);
        ahead.waits(next("trail", true));
        soon("it never ends", || !ahead.waits(next("trail", true)));
        assert!(!ahead.waits(None));
        assert_eq!(shelf.take(Path::new("7")), None);
    }

    #[test]
    fn who_leaves_or_goes_elsewhere_while_it_reads_leaves_no_thread_behind() {
        let (files_of, shelf) = (files(&["a", "b"]), Shelf::default());
        // One of them is held here and one by `ahead`, the others by the threads.
        let threads = |are: usize| soon("the number of threads", || Arc::strong_count(&files_of) == 2 + are);
        let mut ahead = Ahead::by(files_of.clone(), shelf.clone(), Arc::new(|_| Ok(Box::new(Endless))));
        assert!(ahead.waits(next("Menu", true)));
        threads(1);
        assert!(ahead.waits(next("trail", true)));
        threads(1);
        assert!(!ahead.waits(None));
        threads(0);
        assert!(ahead.waits(next("Menu", true)));
        let left = Instant::now();
        drop(ahead);
        assert!(left.elapsed() < Duration::from_millis(500), "leaving waits for nobody");
        soon("a thread is left", || Arc::strong_count(&files_of) == 1);
        assert!(shelf.files().is_empty());
    }

    #[test]
    fn a_mistake_in_the_thread_holds_nobody_up() {
        let mut ahead = Ahead::new(Arc::new(|_, _| panic!("made up")), Shelf::default());
        ahead.waits(next("Menu", true));
        soon("it never ends", || !ahead.waits(next("Menu", true)));
    }

    #[test]
    fn a_file_on_the_disk_is_read_as_the_game_reads_it() {
        let path = std::env::temp_dir().join(format!("reduckburg-ahead-{}", std::process::id()));
        // More than one part, and not a whole number of them.
        let content: Vec<u8> = (0..2_500_001u32).map(|i| (i.wrapping_mul(7919) >> 5) as u8).collect();
        std::fs::write(&path, &content).unwrap();
        let (shelf, of_thread) = (Shelf::default(), path.clone());
        let mut ahead = Ahead::new(Arc::new(move |_, _| vec![of_thread.clone()]), shelf.clone());
        ahead.waits(next("Menu", true));
        soon("it never ends", || !ahead.waits(next("Menu", true)));
        std::fs::remove_file(&path).unwrap();
        assert!(shelf.take(&path) == Some(content));
    }
}
