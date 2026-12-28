//! Gets the game's files from the player's own disc: from an image of it, from a drive, or from a copy in a folder.
//!
//! The way of a player's disc: [`drives`] finds it, [`look_at`] says which edition it is by the names and sizes of its files,
//! and [`copy`] copies those that the game needs and compares the sum of each. A CD is so read only once. All of them wait for
//! the drive, which can take minutes with a scratched disc: a program with a window calls them in a thread of its own.
//!
//! The rest is for our own work with the disc: an image as a whole, recognised by its SHA-1, with all its files.

// For the tests and our own tool only.
#[doc(hidden)]
pub mod census;
mod compare;
mod copying;
#[doc(hidden)]
pub mod disc;
#[doc(hidden)]
pub mod iso;
#[doc(hidden)]
pub mod known;
mod player;
#[doc(hidden)]
pub mod report;
#[doc(hidden)]
pub mod sha1;
#[doc(hidden)]
pub mod source;
mod system;

pub use copying::{CopyError, GoOn, Progress};
pub use player::{copy, drives, full_report, is_whole, look_at, Files, Found, Refusal, Source};
#[doc(hidden)]
pub use player::{full_report_among, is_whole_among, look_among};

use disc::{Disc, DiscError, SECTOR};
use iso::Listing;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Seek, Write};
use std::path::Path;

/// A disc this program knows as a whole image. Two of them may have the same files of the game: then they have the same name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Edition {
    pub name: &'static str,
    /// SHA-1 of the raw dump (2352 bytes per sector).
    pub raw_sha1: &'static str,
    /// SHA-1 of the plain image (2048 bytes per sector).
    pub plain_sha1: &'static str,
    pub volume: &'static str,
    pub sectors: u32,
}

pub const EDITIONS: &[Edition] = &[Edition {
    name: "Europe (English, French, German, Spanish, Italian), 2003 re-release",
    raw_sha1: "72199b612a4c20950d927e7d1d2c27f974f8bb80",
    plain_sha1: "7a8815c02405179fb0b490466da368bea50c2fe1",
    volume: "DONALD",
    sectors: 258_926,
}, Edition {
    // Of 2000, in sectors of mode 2.
    name: "USA (English, French, German, Spanish, Italian)",
    raw_sha1: "c6e5abf6ea5f70fcec388b0db4454aac7f677248",
    plain_sha1: "4305d6224ee3df7b69c387a1cca11c659edfdc7f",
    volume: "DONALD",
    sectors: 241_450,
}, Edition {
    // The re-release: another setup, the same game.
    name: "USA (English, French, German, Spanish, Italian)",
    raw_sha1: "fe337b5094cd347fe18e01a371881b818d243b6b",
    plain_sha1: "a5c0a19fe5a9d377070e761a0eb039eac7a3522f",
    volume: "DONALD",
    sectors: 248_366,
}];

#[derive(Debug)]
pub enum ImportError {
    Disc(DiscError),
    /// A disc image, but not of a known disc.
    WrongDisc {
        volume: String,
    },
    /// It looks like a known disc, yet its content differs.
    Altered {
        edition: &'static str,
    },
    Write {
        path: String,
        error: io::Error,
    },
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Disc(e) => e.fmt(f),
            Self::WrongDisc { volume } => {
                write!(
                    f,
                    "This is a different disc (its label is \"{volume}\"). The game's PC disc is needed:"
                )?;
                EDITIONS.iter().try_for_each(|e| write!(f, "\n  {}", e.name))
            }
            Self::Altered { edition } => write!(
                f,
                "This looks like the right disc ({edition}), but its content was changed or damaged. \
                 Please dump the disc again."
            ),
            Self::Write { path, error } => write!(f, "{path} could not be written: {error}"),
        }
    }
}

impl std::error::Error for ImportError {}

impl From<DiscError> for ImportError {
    fn from(e: DiscError) -> Self {
        Self::Disc(e)
    }
}

/// Finds out which disc the image is, reading all of it.
pub fn identify<F: Read + Seek>(
    disc: &mut Disc<F>,
    editions: &'static [Edition],
) -> Result<&'static Edition, ImportError> {
    let mut hash = sha1::Sha1::default();
    disc.for_each_block(|block| hash.update(block))?;
    let hash = sha1::hex(&hash.finish());
    if let Some(edition) = editions.iter().find(|e| e.raw_sha1 == hash || e.plain_sha1 == hash) {
        return Ok(edition);
    }
    // Not a known disc: say why, as precisely as the image allows.
    if let Some(sector) = disc.first_bad_sector()? {
        return Err(DiscError::BadSector(sector).into());
    }
    let listing = iso::list(disc)?;
    match editions.iter().find(|e| e.volume == listing.volume && e.sectors == disc.sectors()) {
        Some(edition) => Err(ImportError::Altered { edition: edition.name }),
        None => Err(ImportError::WrongDisc { volume: listing.volume }),
    }
}

/// Reads one file into memory.
pub fn read_file<F: Read + Seek>(
    disc: &mut Disc<F>,
    entry: &iso::FileEntry,
) -> Result<Vec<u8>, DiscError> {
    let mut data = vec![0; entry.size as usize];
    disc.read(entry.first_sector, &mut data)?;
    Ok(data)
}

/// Copies every file of the listing below `target`.
pub fn extract<F: Read + Seek>(
    disc: &mut Disc<F>,
    listing: &Listing,
    target: &Path,
) -> Result<(), ImportError> {
    let mut buffer = vec![0; 256 * SECTOR];
    for entry in &listing.files {
        let path = target.join(&entry.path);
        let failed = |error| ImportError::Write { path: path.display().to_string(), error };
        fs::create_dir_all(path.parent().unwrap_or(target)).map_err(failed)?;
        let mut out = BufWriter::new(File::create(&path).map_err(failed)?);
        let mut sector = entry.first_sector;
        let mut left = entry.size as usize;
        while left > 0 {
            let piece = &mut buffer[..left.min(256 * SECTOR)];
            disc.read(sector, piece)?;
            out.write_all(piece).map_err(failed)?;
            sector += piece.len().div_ceil(SECTOR) as u32;
            left -= piece.len();
        }
        out.flush().map_err(failed)?;
    }
    Ok(())
}
