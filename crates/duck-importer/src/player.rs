//! What the setup of the game asks: where the player's disc is, what it is, and to copy it.

use crate::compare::{look, Looked};
use crate::copying::{self, CopyError, GoOn};
use crate::disc::DiscError;
use crate::known::{discs, key, KnownDisc};
use crate::report;
use crate::sha1::Sha1;
use crate::source::{plain, Opened, ReadError, SourceError};
use crate::system::{self, Quiet};
use std::fmt;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

/// Where a player's disc is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// An image, or the `.cue` of one.
    Image(PathBuf),
    /// A drive, a mounted disc, or a copy.
    Folder(PathBuf),
}

impl Source {
    pub fn path(&self) -> &Path {
        match self {
            Self::Image(path) | Self::Folder(path) => path,
        }
    }

    fn open(&self) -> Result<Opened, SourceError> {
        Opened::open(self.path())
    }
}

/// A disc that can be copied.
#[derive(Clone)]
pub struct Found {
    pub edition: &'static str,
    /// How many files the game needs, and their bytes.
    pub files: usize,
    pub bytes: u64,
    disc: &'static KnownDisc,
}

impl fmt::Debug for Found {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {} files, {} bytes", self.edition, self.files, self.bytes)
    }
}

#[derive(Debug)]
pub enum Refusal {
    NotThere,
    /// Also an image that is cut off or damaged; `why` says so.
    NotReadable(io::Error),
    NotTheGame,
    /// Known, but these files are missing or cut off.
    Incomplete { edition: &'static str, wrong: Vec<String> },
    /// The game, but no edition we know. `report` says what differs, for a file that the player can send.
    UnknownEdition { report: String },
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotThere => write!(f, "There is no such file or folder."),
            Self::NotReadable(why) => write!(f, "It could not be read: {why}"),
            Self::NotTheGame => write!(f, "This is not the disc of the game."),
            Self::Incomplete { edition, wrong } => {
                write!(f, "{edition}: {} files are missing or cut off:", wrong.len())?;
                wrong.iter().try_for_each(|file| write!(f, "\n  {file}"))
            }
            Self::UnknownEdition { .. } => write!(f, "This edition of the game is not known yet."),
        }
    }
}

impl std::error::Error for Refusal {}

impl From<SourceError> for Refusal {
    fn from(why: SourceError) -> Self {
        let text = why.to_string();
        match why {
            SourceError::Open { error, .. } if error.kind() == ErrorKind::NotFound => Self::NotThere,
            SourceError::Open { error, .. } => Self::NotReadable(error),
            SourceError::Image(DiscError::NotAnImage(_)) | SourceError::TooLarge => Self::NotTheGame,
            SourceError::Image(why) => Self::NotReadable(plain(why)),
            SourceError::CueWithoutImage { .. } => Self::NotReadable(io::Error::new(ErrorKind::NotFound, text)),
        }
    }
}

/// CD drives and mounted discs that look like the game's, the best first. It never waits long: a disc that has just been put
/// in may only be found by a later call. While another thread looks, nothing is found.
pub fn drives() -> Vec<Source> {
    const LONGEST: Duration = Duration::from_secs(2);
    /// A drive that hangs holds one thread, not one for each call.
    static IS_LOOKING: AtomicBool = AtomicBool::new(false);
    struct Looking;
    impl Drop for Looking {
        fn drop(&mut self) {
            IS_LOOKING.store(false, Ordering::Release);
        }
    }

    if IS_LOOKING.swap(true, Ordering::Acquire) {
        return vec![];
    }
    let looking = Looking;
    let (sender, found) = channel();
    let thread = std::thread::Builder::new().name("drives".into()).spawn(move || {
        let _looking = looking;
        for path in system::drives() {
            let Ok(opened) = Opened::open(&path) else { continue };
            let rank = match look(&opened, discs()) {
                Looked::Known(_) => 0,
                Looked::Faulty(..) => 1,
                Looked::Unknown { .. } => 2,
                Looked::OtherDisc => continue,
            };
            if sender.send((rank, path)).is_err() {
                break;
            }
        }
    });
    if thread.is_err() {
        return vec![];
    }
    let end = Instant::now() + LONGEST;
    let mut all: Vec<(u8, PathBuf)> = vec![];
    while let Ok(one) = found.recv_timeout(end.saturating_duration_since(Instant::now())) {
        all.push(one);
    }
    all.sort();
    all.into_iter().map(|(_, path)| Source::Folder(path)).collect()
}

/// Which edition it is, by the names and sizes of the files. Their sums are compared while copying.
pub fn look_at(source: &Source) -> Result<Found, Refusal> {
    look_among(source, discs())
}

/// The same among other discs than those that are known.
pub fn look_among(source: &Source, discs: &'static [KnownDisc]) -> Result<Found, Refusal> {
    let opened = source.open()?;
    match look(&opened, discs) {
        Looked::Known(disc) => Ok(Found { edition: &disc.name, files: disc.files.len(), bytes: disc.size(), disc }),
        Looked::Faulty(disc, wrong) => {
            Err(Refusal::Incomplete { edition: &disc.name, wrong: wrong.into_iter().map(|f| f.path).collect() })
        }
        Looked::Unknown { .. } => Err(Refusal::UnknownEdition { report: report::describe(&opened, discs, None) }),
        Looked::OtherDisc => Err(Refusal::NotTheGame),
    }
}

/// The report of an unknown edition with the sums of its files, which it needs to become a known one. It reads the whole
/// disc. `None` if `go_on` ended it. From a folder it has the names of all files that look like the game's, also of one that
/// the player has put there: they should see the text before they send it.
pub fn full_report(source: &Source, go_on: &mut GoOn) -> Result<Option<String>, Refusal> {
    full_report_among(source, discs(), go_on)
}

pub fn full_report_among(source: &Source, discs: &[KnownDisc], go_on: &mut GoOn) -> Result<Option<String>, Refusal> {
    let mut opened = source.open()?;
    // A list of somebody's own files is none of ours.
    if look(&opened, discs) == Looked::OtherDisc {
        return Err(Refusal::NotTheGame);
    }
    let sums = report::sums(&mut opened, go_on);
    Ok(sums.map(|sums| report::describe(&opened, discs, Some(&sums))))
}

/// Copies into a folder beside `to`, compares every sum, and puts it in place at the end. `go_on` hears of the progress and
/// says whether to go on.
pub fn copy(source: &Source, found: &Found, to: &Path, go_on: &mut GoOn) -> Result<(), CopyError> {
    let _quiet = Quiet::new();
    let opened = source.open().map_err(|why| CopyError::Read {
        file: String::new(),
        why: match why {
            SourceError::Open { error, .. } => error,
            SourceError::Image(why) => plain(why),
            other => io::Error::new(ErrorKind::InvalidData, other),
        },
    })?;
    copying::copy(opened, found.disc, to, go_on)
}

/// Single files of a known disc or of a copy of it, for whoever wants to show something of it before it is copied. What it gives is exactly what the
/// list has: neither a damaged file nor one of another size gets through, so whoever reads it needs no fear of it.
pub struct Files {
    opened: Opened,
    disc: &'static KnownDisc,
}

impl Files {
    pub fn open(source: &Source) -> Result<Self, Refusal> {
        Self::open_among(source, discs())
    }

    pub fn open_among(source: &Source, discs: &'static [KnownDisc]) -> Result<Self, Refusal> {
        let Found { disc, .. } = look_among(source, discs)?;
        Ok(Self { opened: source.open()?, disc })
    }

    /// `path` begins at the root of the disc and has `/` between names. Upper and lower case do not count.
    pub fn read(&mut self, path: &str) -> io::Result<Vec<u8>> {
        let known = self.disc.files.iter().find(|f| key(&f.path) == key(path)).ok_or(ErrorKind::NotFound)?;
        let is_it = |f: &crate::source::Entry| key(&f.path) == key(path) && f.size == known.size;
        let number = self.opened.files.iter().position(is_it).ok_or(ErrorKind::NotFound)?;
        let mut all = Vec::with_capacity(known.size as usize);
        let read = self.opened.read(number, |piece| {
            all.extend_from_slice(piece);
            Ok::<_, std::convert::Infallible>(())
        });
        match read {
            Ok(()) => {
                let mut sum = Sha1::default();
                sum.update(&all);
                if sum.finish() == known.sum { Ok(all) } else { Err(io::Error::new(ErrorKind::InvalidData, "it is damaged")) }
            }
            Err(ReadError::Source(why)) => Err(why),
            Err(ReadError::Sink(never)) => match never {},
        }
    }
}

/// Whether the folder holds a whole copy of a known disc. Quick: names and sizes.
pub fn is_whole(to: &Path) -> bool {
    is_whole_among(to, discs())
}

pub fn is_whole_among(to: &Path, discs: &[KnownDisc]) -> bool {
    discs.iter().any(|disc| copying::is_complete(to, disc))
}
