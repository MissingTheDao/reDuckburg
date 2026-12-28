//! What the pages have to know about discs. The importer is behind [`Discs`], so that tests can put another one there.

use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Image(PathBuf),
    Folder(PathBuf),
}

impl Place {
    /// For something the player chose or dropped.
    pub fn of(path: PathBuf) -> Self {
        if path.is_dir() { Self::Folder(path) } else { Self::Image(path) }
    }

    pub fn path(&self) -> &Path {
        match self {
            Self::Image(path) | Self::Folder(path) => path,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct About {
    pub edition: String,
    pub files: usize,
    pub bytes: u64,
}

/// Each has a page that says what to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    NotThere,
    /// A disc in a drive. `why` is what the system says, here and below; what the importer says itself is English and only for the log.
    NotReadable { why: String },
    ImageNotReadable { why: String },
    /// An image that is cut off or has faults. `why` is for the log.
    BadImage { why: String },
    /// A `.cue` without the image that it names.
    CueAlone,
    NotTheGame,
    /// A known edition, but these files are missing or have another size.
    Incomplete { edition: String, wrong: Vec<String> },
    /// The game, in an edition that nobody knows yet. `report` says what differs.
    Unknown { report: String },
    /// The player wanted it.
    Stopped,
    /// `free` is `None` if the system does not say.
    DiskFull { needed: u64, free: Option<u64> },
    Read { file: String, why: String },
    /// `file` is a place on the player's own disk.
    Write { file: String, fault: Fault },
    Damaged { file: String },
    /// The system has no window for choosing a file.
    NoDialog,
    /// One of the setup's own. `why` is for the log.
    Mistake { why: String },
}

/// What is wrong with a place on the player's own disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    Protected,
    /// Another window of the program copies there.
    Busy,
    /// Something lies there that is not the game's.
    InTheWay,
    /// The disk gives back something else than was written.
    Unfaithful,
    /// What the system says.
    Other(String),
    /// The system has no word for it. The text is for the log.
    Unsaid(String),
}

/// Bytes done, bytes in all, and the file that is copied now. Says whether to go on.
pub type GoOn<'a> = &'a mut dyn FnMut(u64, u64, &str) -> bool;

/// Gives a file of the game by its path below the folder `Data`, without regard to upper and lower case.
pub type Read = Box<dyn FnMut(&str) -> Result<Vec<u8>, String>>;

/// Everything here may take long and is only called from threads of its own, except `is_whole`.
pub trait Discs: Send + Sync + 'static {
    /// What the importer found out about a disc and needs for copying it.
    type Found: Send + Sync + 'static;

    /// Drives and mounted discs that look like the game's, the best first.
    fn drives(&self) -> Vec<Place>;
    fn look_at(&self, place: &Place) -> Result<(About, Self::Found), Trouble>;
    /// Leaves nothing behind if the player stops it. After trouble with the disc the next copy may go on from there.
    fn copy(&self, place: &Place, found: &Self::Found, to: &Path, go_on: GoOn) -> Result<(), Trouble>;
    /// A list of what is on a disc, for us: with the sums of all files, for which it reads the whole disc. `None` if it was stopped.
    fn list(&self, place: &Place, go_on: GoOn) -> Result<Option<String>, Trouble>;
    /// For the game's own menu behind the pages. `None`: there is nothing to show.
    fn files(&self, _place: &Place) -> Option<Read> {
        None
    }
    /// Whether the game's files are all there.
    fn is_whole(&self, to: &Path) -> bool;
}
