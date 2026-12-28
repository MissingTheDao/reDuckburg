//! Where the game's files come from: a disc image, or a folder that has them as the disc does. A CD in a drive is such a
//! folder, too.

use crate::disc::{Disc, DiscError, SECTOR};
use crate::iso;
use crate::known::key;
use crate::system::Quiet;
use std::collections::HashSet;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

/// The two folders of the disc that belong to the game. In a folder of the player's nothing else is looked at.
const TOPS: [&str; 2] = ["data", "donald"];
/// The disc needs 5 and 700. More is not a copy of it, or a folder that contains itself.
const DEEPEST: usize = 10;
const MOST: usize = 20_000;
/// So much is read at once. Even the slowest drive has it in half a second, and after each piece the player can stop.
const PIECE: usize = 32 * SECTOR;

#[derive(Debug)]
pub enum SourceError {
    Image(DiscError),
    /// A file or folder that cannot be opened.
    Open { path: PathBuf, error: io::Error },
    /// A `.cue` whose image is not beside it.
    CueWithoutImage { image: String },
    /// Far more folders or files than any disc of the game has.
    TooLarge,
}

impl fmt::Display for SourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Image(why) => why.fmt(f),
            Self::Open { path, error } => write!(f, "{} could not be opened: {error}", path.display()),
            Self::CueWithoutImage { image } if image.is_empty() => write!(f, "The .cue file names no disc image."),
            Self::CueWithoutImage { image } => write!(f, "The .cue file belongs to \"{image}\", which is not beside it."),
            Self::TooLarge => write!(f, "This folder has far more in it than the game's disc."),
        }
    }
}

impl std::error::Error for SourceError {}

impl From<DiscError> for SourceError {
    fn from(why: DiscError) -> Self {
        Self::Image(why)
    }
}

#[derive(Debug)]
enum Place {
    Sector(u32),
    File(PathBuf),
}

/// A file that is there.
#[derive(Debug)]
pub struct Entry {
    /// Path from the root of the disc, with `/` between the parts.
    pub path: String,
    pub size: u64,
    place: Place,
}

/// A source whose files are known by name.
pub struct Opened {
    image: Option<Disc<File>>,
    pub files: Vec<Entry>,
}

impl Opened {
    /// Takes an image, the `.cue` of one, or a folder. Reads the list of files, not the files.
    pub fn open(path: &Path) -> Result<Self, SourceError> {
        let _quiet = Quiet::new();
        let open = |error| SourceError::Open { path: path.into(), error };
        if fs::metadata(path).map_err(open)?.is_dir() {
            return Ok(Self { image: None, files: files_below(&root_of(path))? });
        }
        let is_cue = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("cue"));
        let path = if is_cue { image_of_cue(path)? } else { path.into() };
        let file = File::open(&path).map_err(|error| SourceError::Open { path, error })?;
        let mut disc = Disc::open(file)?;
        let listing = iso::list(&mut disc)?;
        let found = |f: iso::FileEntry| Entry { path: f.path, size: f.size.into(), place: Place::Sector(f.first_sector) };
        Ok(Self { image: Some(disc), files: listing.files.into_iter().map(found).collect() })
    }

    /// Hands a file of the list to `sink`, piece by piece. What `sink` returns ends the reading.
    pub fn read<E>(&mut self, file: usize, mut sink: impl FnMut(&[u8]) -> Result<(), E>) -> Result<(), ReadError<E>> {
        let Entry { size, place, .. } = &self.files[file];
        let mut left = *size;
        let mut buffer = vec![0; PIECE];
        let mut opened = match place {
            Place::File(path) => Some(File::open(path).map_err(ReadError::Source)?),
            Place::Sector(_) => None,
        };
        let mut sector = match place {
            Place::Sector(first) => *first,
            Place::File(_) => 0,
        };
        while left > 0 {
            let piece = &mut buffer[..left.min(PIECE as u64) as usize];
            match (&mut opened, &mut self.image) {
                (Some(file), _) => file.read_exact(piece).map_err(ReadError::Source)?,
                (None, Some(disc)) => disc.read(sector, piece).map_err(|why| ReadError::Source(plain(why)))?,
                (None, None) => unreachable!("sectors without an image"),
            }
            sector += (piece.len() / SECTOR) as u32;
            left -= piece.len() as u64;
            sink(piece).map_err(ReadError::Sink)?;
        }
        Ok(())
    }
}

/// What the system said, or what this program found.
pub fn plain(why: DiscError) -> io::Error {
    match why {
        DiscError::Io(why) => why,
        found => io::Error::new(io::ErrorKind::InvalidData, found),
    }
}

#[derive(Debug)]
pub enum ReadError<E> {
    Source(io::Error),
    /// What the receiver said.
    Sink(E),
}

/// Some choose the folder `Data` on the disc instead of the disc. Another folder of that name may lie anywhere, and what is
/// beside it is nobody's business.
fn root_of(chosen: &Path) -> PathBuf {
    let chosen = std::path::absolute(chosen).unwrap_or_else(|_| chosen.into());
    let within = |folder: &Path, name: &str| {
        let mut entries = fs::read_dir(folder).ok()?.flatten();
        entries.find(|e| e.file_name().to_str().is_some_and(|n| key(n) == name)).map(|e| e.path())
    };
    let is_top = chosen.file_name().and_then(|n| n.to_str()).is_some_and(|n| TOPS.contains(&key(n).as_str()));
    let is_disc = |folder: &Path| within(folder, TOPS[0]).is_some_and(|data| within(&data, "game.dsb").is_some());
    match chosen.parent() {
        Some(parent) if is_top && !is_disc(&chosen) && is_disc(parent) => parent.into(),
        _ => chosen,
    }
}

fn files_below(root: &Path) -> Result<Vec<Entry>, SourceError> {
    let mut files = vec![];
    let mut seen = HashSet::new();
    let mut open = vec![(String::new(), root.to_path_buf(), 0)];
    while let Some((prefix, folder, depth)) = open.pop() {
        let failed = |error| SourceError::Open { path: folder.clone(), error };
        for entry in fs::read_dir(&folder).map_err(failed)? {
            let entry = entry.map_err(failed)?;
            let name = entry.file_name();
            // Without its long names, a disc is shown with the number of the version behind each name.
            let Some(name) = name.to_str().map(|n| n.strip_suffix(";1").unwrap_or(n)) else { continue };
            // Names go into a list with one line for each.
            if name.chars().any(char::is_control) || depth == 0 && !TOPS.contains(&key(name).as_str()) {
                continue;
            }
            // Of a link, what it leads to.
            let Ok(about) = fs::metadata(entry.path()) else { continue };
            let path = format!("{prefix}{name}");
            if about.is_dir() {
                if depth == DEEPEST {
                    return Err(SourceError::TooLarge);
                }
                open.push((path + "/", entry.path(), depth + 1));
            } else if about.is_file() && depth > 0 && seen.insert(key(&path)) {
                files.push(Entry { path, size: about.len(), place: Place::File(entry.path()) });
            }
            if files.len() + open.len() > MOST {
                return Err(SourceError::TooLarge);
            }
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

/// The first image that a `.cue` names; the game's disc has only one track.
fn image_of_cue(cue: &Path) -> Result<PathBuf, SourceError> {
    let open = |error| SourceError::Open { path: cue.into(), error };
    let mut text = vec![];
    File::open(cue).and_then(|f| f.take(1 << 16).read_to_end(&mut text)).map_err(open)?;
    let text = String::from_utf8_lossy(&text);
    let named = text.lines().find_map(image_name).unwrap_or_default();
    // It lies beside the .cue, whatever folder the other computer had it in.
    let folder = cue.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut beside = fs::read_dir(folder).map_err(open)?.flatten();
    beside
        .find(|e| !named.is_empty() && e.file_name().to_str().is_some_and(|n| key(n) == key(&named)))
        .map(|e| e.path())
        .ok_or(SourceError::CueWithoutImage { image: named })
}

/// The name in a line `FILE "name" BINARY`, without its folders.
fn image_name(line: &str) -> Option<String> {
    let line = line.trim_start_matches('\u{feff}').trim();
    let (word, rest) = line.split_once(char::is_whitespace)?;
    if !word.eq_ignore_ascii_case("file") {
        return None;
    }
    let rest = rest.trim();
    let name = match rest.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"')?.0,
        None => rest.rsplit_once(char::is_whitespace)?.0.trim(),
    };
    name.rsplit(['/', '\\']).next().map(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_in_a_cue() {
        for (line, name) in [
            ("FILE \"My disc.bin\" BINARY", Some("My disc.bin")),
            ("  file disc one.bin BINARY", Some("disc one.bin")),
            ("\u{feff}FILE \"C:\\dumps\\a.bin\" BINARY", Some("a.bin")),
            ("TRACK 01 MODE1/2352", None),
            ("FILE \"open", None),
            ("", None),
        ] {
            assert_eq!(image_name(line).as_deref(), name, "{line}");
        }
    }
}
