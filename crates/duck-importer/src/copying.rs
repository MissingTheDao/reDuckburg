//! Copies the game's files from a source to the player's disk.
//!
//! They go into a folder beside the target, `<target>.unfinished`, and only when each of them is there and right does that
//! folder get the target's name. So a target that is there is whole, whenever the program was cut off. What was already
//! copied and is right is not copied again by the next try.
//!
//! A folder that this program made has a note in it, [`NOTE`]. No other folder is ever replaced, emptied or given another
//! name, and also in our own only files that are on the list of a known disc are removed.

use crate::compare::{faults, Fault};
use crate::known::{discs, key, KnownDisc, KnownFile};
use crate::sha1::{Digest, Sha1};
use crate::source::{Opened, ReadError};
use crate::system::{free_room, Quiet};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt;
use std::fs::{self, File, TryLockError};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

const NOTE: &str = "reduckburg.txt";
const NOTE_TEXT: &str = "reDuckburg made this folder from your disc, and may replace or remove it.\r\n";

/// Files fill whole blocks on a disk, and the player's system needs some room, too.
const SPARE: u64 = 64 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress<'a> {
    /// Bytes done, of all.
    pub done: u64,
    pub all: u64,
    /// The file that is worked on, by its path on the disc.
    pub file: &'a str,
}

/// Hears of every piece that is done, and says whether to go on.
pub type GoOn<'a> = dyn FnMut(Progress) -> bool + 'a;

#[derive(Debug)]
pub enum CopyError {
    /// As `go_on` wanted it. What was copied is gone again.
    Stopped,
    /// The disk is too full, before or while writing. What was copied is gone again.
    DiskFull { needed: u64, free: u64 },
    /// A file of the disc cannot be read. What was copied before it waits for the next try, as with `Damaged`.
    Read { file: String, why: io::Error },
    /// Something on the player's disk; `file` is a place there. By the kind of `why`: `PermissionDenied` and
    /// `ReadOnlyFilesystem`; `ResourceBusy` if another window of this program is copying there; `AlreadyExists` if
    /// something that this program did not make is in the way; `InvalidData` if the disk gives back something else than was written.
    Write { file: String, why: io::Error },
    /// A file of the disc has another content than it should.
    Damaged { file: String },
}

impl fmt::Display for CopyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mb = |bytes: &u64| bytes.div_ceil(1_000_000);
        match self {
            Self::Stopped => write!(f, "Copying was stopped."),
            Self::DiskFull { needed, free } => {
                write!(f, "The disk is too full: {} MB are needed, {} MB are free.", mb(needed), mb(free))
            }
            Self::Read { file, why } => write!(f, "{file} on the disc could not be read: {why}"),
            Self::Write { file, why } => write!(f, "{file} could not be written: {why}"),
            Self::Damaged { file } => write!(f, "{file} on the disc is damaged, or the disc is another edition."),
        }
    }
}

impl std::error::Error for CopyError {}

/// What went wrong with the player's disk. Of a full one it is not yet known how much is missing.
fn failed(path: &Path) -> impl Fn(io::Error) -> CopyError + '_ {
    move |why| match why.kind() {
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => CopyError::DiskFull { needed: 0, free: 0 },
        _ => CopyError::Write { file: path.display().to_string(), why },
    }
}

fn refused(path: &Path, kind: ErrorKind, why: &str) -> CopyError {
    failed(path)(io::Error::new(kind, why))
}

/// The target with something behind its name.
fn beside(target: &Path, ending: &str) -> PathBuf {
    let mut name = target.as_os_str().to_owned();
    name.push(ending);
    name.into()
}

fn place(folder: &Path, path: &str) -> PathBuf {
    path.split('/').fold(folder.into(), |at, name| at.join(name))
}

/// Whether all files of the disc are there, by their sizes.
pub fn is_complete(target: &Path, disc: &KnownDisc) -> bool {
    let is_there = |f: &KnownFile| fs::metadata(place(target, &f.path)).is_ok_and(|m| m.is_file() && m.len() == f.size);
    !disc.files.is_empty() && disc.files.iter().all(is_there)
}

fn is_there(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

fn is_folder(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}

/// Whether this program made the folder.
fn is_ours(folder: &Path) -> bool {
    is_folder(folder) && fs::symlink_metadata(folder.join(NOTE)).is_ok_and(|m| m.is_file())
}

/// Refuses a folder with something in it that this program did not make.
fn only_ours(folder: &Path) -> Result<(), CopyError> {
    let is_empty = || is_folder(folder) && fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_none());
    if !is_there(folder) || is_ours(folder) || is_empty() {
        return Ok(());
    }
    Err(refused(folder, ErrorKind::AlreadyExists, "something that this program did not put there is in the way"))
}

/// Copies all files of `disc` to the folder `target`. A target that this program made before is replaced at the end; any other
/// with something in it is refused. The file `<target>.lock` stays behind; it is empty.
pub fn copy(source: Opened, disc: &KnownDisc, target: &Path, go_on: &mut GoOn) -> Result<(), CopyError> {
    let _quiet = Quiet::new();
    let target = std::path::absolute(target).map_err(failed(target))?;
    let (Some(parent), Some(name)) = (target.parent(), target.file_name()) else {
        return Err(refused(&target, ErrorKind::InvalidInput, "it has no place for the folder"));
    };
    match copy_to(source, disc, parent, &parent.join(name), go_on) {
        Err(CopyError::DiskFull { .. }) => {
            Err(CopyError::DiskFull { needed: disc.size() + SPARE, free: free_room(parent).unwrap_or(0) })
        }
        done => done,
    }
}

fn copy_to(
    mut source: Opened,
    disc: &KnownDisc,
    parent: &Path,
    target: &Path,
    go_on: &mut GoOn,
) -> Result<(), CopyError> {
    // Nothing is touched for a source that cannot do it.
    if let Some(first) = faults(&source, disc).into_iter().next() {
        return Err(match first.fault {
            Fault::Missing => CopyError::Read { file: first.path, why: ErrorKind::NotFound.into() },
            Fault::Size(_) => CopyError::Damaged { file: first.path },
        });
    }
    fs::create_dir_all(parent).map_err(failed(parent))?;
    let _lock = lock(&beside(target, ".lock"))?;
    let (work, old) = (beside(target, ".unfinished"), beside(target, ".old"));
    if !is_there(target) && is_ours(&old) {
        // Cut off between the two names: whatever comes now, the player has the game again.
        rename(&old, target).map_err(failed(target))?;
    }
    only_ours(&work)?;
    only_ours(target)?;
    if is_there(target) {
        only_ours(&old)?;
    }
    let result = fill(&mut source, disc, &work, go_on);
    // On Windows an open image could hold the folder that it lies in.
    drop(source);
    let result = result.and_then(|()| finish(&work, target, &old, disc));
    if let Err(CopyError::Stopped | CopyError::DiskFull { .. }) = result {
        // A full disk is trouble for everything else on it. The next try begins from nothing.
        clear(&work, disc);
    }
    result
}

/// Held until the file is closed, also by a program that crashes.
fn lock(path: &Path) -> Result<File, CopyError> {
    let file = File::options().create(true).truncate(false).write(true).open(path).map_err(failed(path))?;
    match file.try_lock() {
        Err(TryLockError::WouldBlock) => {
            Err(refused(path, ErrorKind::ResourceBusy, "another window of this program is copying there"))
        }
        // Some network disks have no locks.
        Ok(()) | Err(TryLockError::Error(_)) => Ok(file),
    }
}

/// Counts what is done and passes it on.
struct Count<'a, 'b> {
    go_on: &'a mut GoOn<'b>,
    done: u64,
    all: u64,
}

impl Count<'_, '_> {
    fn add(&mut self, file: &str, bytes: u64) -> Result<(), CopyError> {
        self.done += bytes;
        self.show(file)
    }

    fn show(&mut self, file: &str) -> Result<(), CopyError> {
        let goes_on = (self.go_on)(Progress { done: self.done, all: self.all, file });
        if goes_on { Ok(()) } else { Err(CopyError::Stopped) }
    }
}

/// Brings all files into the folder.
fn fill(source: &mut Opened, disc: &KnownDisc, work: &Path, go_on: &mut GoOn) -> Result<(), CopyError> {
    let mut count = Count { go_on, done: 0, all: disc.size() };
    let known: HashSet<&str> = disc.files.iter().map(|f| f.path.as_str()).collect();
    fs::create_dir_all(work).map_err(failed(work))?;
    let note = work.join(NOTE);
    fs::write(&note, NOTE_TEXT).map_err(failed(&note))?;
    // What another edition left there.
    remove_files(work, discs().iter().flat_map(|d| &d.files).filter(|f| !known.contains(f.path.as_str())));
    let mut open = vec![];
    for file in &disc.files {
        let place = place(work, &file.path);
        let is_as_long = fs::metadata(&place).is_ok_and(|m| m.len() == file.size);
        // What can no longer be read is copied again, like what is wrong.
        if is_as_long && sum_of(&place, |_| count.show(&file.path))?.is_some_and(|sum| sum == file.sum) {
            // The program may have been cut off before it was safe on the disk.
            File::options().write(true).open(&place).and_then(|f| f.sync_all()).map_err(failed(&place))?;
            count.add(&file.path, file.size)?;
            continue;
        }
        match fs::remove_file(&place) {
            Err(why) if !matches!(why.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => return Err(failed(&place)(why)),
            _ => open.push(file),
        }
    }
    let needed: u64 = open.iter().map(|f| f.size).sum();
    if !open.is_empty() && free_room(work).is_some_and(|free| free < needed + SPARE) {
        return Err(CopyError::DiskFull { needed: 0, free: 0 });
    }

    let numbers: HashMap<String, usize> = source.files.iter().enumerate().map(|(i, f)| (key(&f.path), i)).collect();
    for file in open {
        let to = place(work, &file.path);
        let Some(&number) = numbers.get(&key(&file.path)) else {
            return Err(CopyError::Read { file: file.path.clone(), why: ErrorKind::NotFound.into() });
        };
        if let Err(why) = copy_file(source, number, file, &to, &mut count) {
            // Half of a file helps nobody.
            let _ = fs::remove_file(&to);
            return Err(why);
        }
        count.show(&file.path)?;
    }
    sync_folders(work, disc)
}

/// Copies one file and reads it again from the disk.
fn copy_file(
    source: &mut Opened,
    number: usize,
    file: &KnownFile,
    to: &Path,
    count: &mut Count,
) -> Result<(), CopyError> {
    let folder = to.parent().unwrap_or(to);
    fs::create_dir_all(folder).map_err(failed(folder))?;
    let mut out = File::create(to).map_err(failed(to))?;
    let mut sum = Sha1::default();
    let read = source.read(number, |piece| {
        sum.update(piece);
        out.write_all(piece).map_err(failed(to))?;
        count.add(&file.path, piece.len() as u64)
    });
    match read {
        Err(ReadError::Sink(why)) => return Err(why),
        Err(ReadError::Source(why)) => return Err(CopyError::Read { file: file.path.clone(), why }),
        Ok(()) => {}
    }
    let sum = sum.finish();
    if sum != file.sum {
        return Err(CopyError::Damaged { file: file.path.clone() });
    }
    out.sync_all().map_err(failed(to))?;
    drop(out);
    match sum_of(to, |_| count.show(&file.path))? {
        Some(kept) if kept == sum => Ok(()),
        _ => Err(refused(to, ErrorKind::InvalidData, "the disk did not keep what was written")),
    }
}

/// The sum of a file on the player's disk; none if it cannot be read.
fn sum_of(path: &Path, mut step: impl FnMut(usize) -> Result<(), CopyError>) -> Result<Option<Digest>, CopyError> {
    let Ok(mut file) = File::open(path) else { return Ok(None) };
    let mut sum = Sha1::default();
    let mut buffer = vec![0; 1 << 18];
    loop {
        match file.read(&mut buffer) {
            Ok(0) => return Ok(Some(sum.finish())),
            Ok(n) => {
                sum.update(&buffer[..n]);
                step(n)?;
            }
            Err(why) if why.kind() == ErrorKind::Interrupted => {}
            Err(_) => return Ok(None),
        }
    }
}

/// The names of the files have to be on the disk, too. Windows does that by itself.
fn sync_folders(work: &Path, disc: &KnownDisc) -> Result<(), CopyError> {
    let mut folders = BTreeSet::new();
    for file in &disc.files {
        let place = place(work, &file.path);
        folders.extend(place.ancestors().skip(1).take_while(|f| f.starts_with(work)).map(PathBuf::from));
    }
    folders.iter().try_for_each(|folder| sync_folder(folder).map_err(failed(folder)))
}

fn sync_folder(folder: &Path) -> io::Result<()> {
    if cfg!(unix) { File::open(folder)?.sync_all() } else { Ok(()) }
}

/// Gives the folder its name. If the program is cut off in between, the next try begins with putting the old one back.
fn finish(work: &Path, target: &Path, old: &Path, disc: &KnownDisc) -> Result<(), CopyError> {
    // Only goes if it is empty.
    let _ = fs::remove_dir(target);
    let is_replaced = is_there(target);
    if is_replaced {
        clear(old, disc);
        let _ = fs::remove_dir(old);
        if is_there(old) {
            return Err(refused(old, ErrorKind::AlreadyExists, "something that this program did not put there is in the way"));
        }
        rename(target, old).map_err(failed(target))?;
    }
    if let Err(why) = rename(work, target) {
        if is_replaced {
            let _ = rename(old, target);
        }
        return Err(failed(target)(why));
    }
    if let Some(parent) = target.parent() {
        // The files are there; only a power cut at this moment could still take the name back.
        let _ = sync_folder(parent);
    }
    if is_replaced {
        // What is not the game's stays there.
        clear(old, disc);
    }
    Ok(())
}

/// On Windows a virus scanner often still reads what was just written, and nothing around it can be renamed.
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    /// "The process cannot access the file because it is being used by another process."
    const SHARING_VIOLATION: i32 = 32;
    let is_in_use = |why: &io::Error| why.kind() == ErrorKind::PermissionDenied || why.raw_os_error() == Some(SHARING_VIOLATION);
    let mut tries = if cfg!(windows) { 20 } else { 0 };
    loop {
        match fs::rename(from, to) {
            Err(why) if tries > 0 && is_in_use(&why) => {
                tries -= 1;
                std::thread::sleep(Duration::from_millis(250));
            }
            done => return done,
        }
    }
}

/// Removes these files, and the folders they were in if nothing else is there. Nothing is removed through a link.
fn remove_files<'a>(folder: &Path, files: impl Iterator<Item = &'a KnownFile>) {
    let mut folders = BTreeSet::new();
    for file in files {
        let place = place(folder, &file.path);
        let inside: Vec<&Path> = place.ancestors().skip(1).take_while(|f| *f != folder).collect();
        if inside.iter().all(|f| is_folder(f)) {
            let _ = fs::remove_file(&place);
            folders.extend(inside.into_iter().map(PathBuf::from));
        }
    }
    // What lies in a folder comes behind it.
    for folder in folders.iter().rev() {
        let _ = fs::remove_dir(folder);
    }
}

/// Empties a folder that this program made. If something of the player's is in it, that stays, and the folder is no longer
/// ours.
fn clear(folder: &Path, disc: &KnownDisc) {
    if is_ours(folder) {
        remove_files(folder, discs().iter().chain([disc]).flat_map(|d| &d.files));
        // Last, so that the next try can go on if this one is cut off.
        let _ = fs::remove_file(folder.join(NOTE));
        let _ = fs::remove_dir(folder);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_wrong_with_the_disk() {
        let error = |kind: ErrorKind| failed(Path::new("a"))(kind.into());
        for kind in [ErrorKind::StorageFull, ErrorKind::QuotaExceeded] {
            assert!(matches!(error(kind), CopyError::DiskFull { .. }));
        }
        let CopyError::Write { file, why } = error(ErrorKind::PermissionDenied) else { panic!() };
        assert_eq!((file.as_str(), why.kind()), ("a", ErrorKind::PermissionDenied));
        let full = CopyError::DiskFull { needed: 1_500_000, free: 1 };
        assert_eq!(full.to_string(), "The disk is too full: 2 MB are needed, 1 MB are free.");
    }
}
