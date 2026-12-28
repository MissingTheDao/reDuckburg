//! The importer as the pages see it.

use crate::disc::{About, Discs, Fault, GoOn, Place, Read, Trouble};
use duck_importer::{CopyError, Files, Found, Progress, Refusal, Source};
use std::io::{self, ErrorKind};
use std::path::Path;

pub struct Importer;

fn source(place: &Place) -> Source {
    match place {
        Place::Image(path) => Source::Image(path.clone()),
        Place::Folder(path) => Source::Folder(path.clone()),
    }
}

/// The texts of the importer and of Rust itself are English and never go on a page. What the system says does.
fn is_of_the_system(why: &io::Error) -> bool {
    why.raw_os_error().is_some()
}

/// The disc or image as a whole.
fn unreadable(place: &Place, why: &io::Error) -> Trouble {
    let text = why.to_string();
    match place {
        _ if is_of_the_system(why) && why.kind() == ErrorKind::NotFound => Trouble::NotThere,
        Place::Folder(_) if is_of_the_system(why) => Trouble::NotReadable { why: text },
        Place::Image(_) if is_of_the_system(why) => Trouble::ImageNotReadable { why: text },
        // So the importer says it: the system would have a number for it.
        Place::Image(_) if why.kind() == ErrorKind::NotFound => Trouble::CueAlone,
        _ => Trouble::BadImage { why: text },
    }
}

fn refused(place: &Place, refusal: Refusal) -> Trouble {
    match refusal {
        Refusal::NotThere => Trouble::NotThere,
        Refusal::NotReadable(why) => unreadable(place, &why),
        Refusal::NotTheGame => Trouble::NotTheGame,
        Refusal::Incomplete { edition, wrong } => Trouble::Incomplete { edition: edition.into(), wrong },
        Refusal::UnknownEdition { report } => Trouble::Unknown { report },
    }
}

/// As the importer says it by the kind of the error.
fn fault(why: &io::Error) -> Fault {
    match why.kind() {
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => Fault::Protected,
        ErrorKind::ResourceBusy => Fault::Busy,
        ErrorKind::AlreadyExists => Fault::InTheWay,
        ErrorKind::InvalidData => Fault::Unfaithful,
        _ if is_of_the_system(why) => Fault::Other(why.to_string()),
        _ => Fault::Unsaid(why.to_string()),
    }
}

fn not_copied(place: &Place, error: CopyError) -> Trouble {
    match error {
        CopyError::Stopped => Trouble::Stopped,
        CopyError::DiskFull { needed, free } => Trouble::DiskFull { needed, free: Some(free).filter(|free| *free > 0) },
        // The disc was taken out before the first file.
        CopyError::Read { file, why } if file.is_empty() => unreadable(place, &why),
        CopyError::Read { file, why } => match place {
            Place::Image(_) if is_of_the_system(&why) => Trouble::ImageNotReadable { why: why.to_string() },
            Place::Image(_) => Trouble::BadImage { why: format!("{file}: {why}") },
            Place::Folder(_) if is_of_the_system(&why) => Trouble::Read { file, why: why.to_string() },
            // It ends too early, or is gone.
            Place::Folder(_) => Trouble::Damaged { file },
        },
        CopyError::Write { file, why } => Trouble::Write { file, fault: fault(&why) },
        CopyError::Damaged { file } => Trouble::Damaged { file },
    }
}

impl Discs for Importer {
    type Found = Found;

    fn drives(&self) -> Vec<Place> {
        let place = |source| match source {
            Source::Image(path) => Place::Image(path),
            Source::Folder(path) => Place::Folder(path),
        };
        duck_importer::drives().into_iter().map(place).collect()
    }

    fn look_at(&self, place: &Place) -> Result<(About, Found), Trouble> {
        let found = duck_importer::look_at(&source(place)).map_err(|why| refused(place, why))?;
        Ok((About { edition: found.edition.into(), files: found.files, bytes: found.bytes }, found))
    }

    fn copy(&self, place: &Place, found: &Found, to: &Path, go_on: GoOn) -> Result<(), Trouble> {
        let mut hear = |now: Progress| go_on(now.done, now.all, now.file);
        duck_importer::copy(&source(place), found, to, &mut hear).map_err(|why| not_copied(place, why))
    }

    fn list(&self, place: &Place, go_on: GoOn) -> Result<Option<String>, Trouble> {
        let mut hear = |now: Progress| go_on(now.done, now.all, now.file);
        duck_importer::full_report(&source(place), &mut hear).map_err(|why| refused(place, why))
    }

    fn files(&self, place: &Place) -> Option<Read> {
        let mut files = Files::open(&source(place)).ok()?;
        Some(Box::new(move |path: &str| files.read(&format!("Data/{path}")).map_err(|why| format!("{path}: {why}"))))
    }

    fn is_whole(&self, to: &Path) -> bool {
        duck_importer::is_whole(to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "Input/output error" on Linux; any number that is none of the kinds above will do.
    const WORN: i32 = if cfg!(windows) { 23 } else { 5 };

    #[test]
    fn a_disc_and_an_image_are_told_apart() {
        let (disc, image) = (Place::Folder("/x".into()), Place::Image("/x.iso".into()));
        let worn = || io::Error::from_raw_os_error(WORN);
        let cut = || io::Error::new(ErrorKind::InvalidData, "in English");
        assert!(matches!(unreadable(&disc, &worn()), Trouble::NotReadable { .. }));
        assert!(matches!(unreadable(&image, &worn()), Trouble::ImageNotReadable { .. }));
        assert_eq!(unreadable(&image, &cut()), Trouble::BadImage { why: "in English".into() });
        assert_eq!(unreadable(&image, &io::Error::from_raw_os_error(2)), Trouble::NotThere);
        assert_eq!(unreadable(&image, &io::Error::new(ErrorKind::NotFound, "in English")), Trouble::CueAlone);
        let read = |place, why| not_copied(place, CopyError::Read { file: "Data/a".into(), why });
        assert!(matches!(read(&disc, worn()), Trouble::Read { .. }));
        assert_eq!(read(&disc, ErrorKind::UnexpectedEof.into()), Trouble::Damaged { file: "Data/a".into() });
        assert!(matches!(read(&image, worn()), Trouble::ImageNotReadable { .. }));
        assert_eq!(read(&image, cut()), Trouble::BadImage { why: "Data/a: in English".into() });
    }

    #[test]
    fn only_the_system_has_a_word_on_the_page() {
        assert!(matches!(fault(&io::Error::from_raw_os_error(WORN)), Fault::Other(_)));
        assert!(matches!(fault(&io::Error::new(ErrorKind::InvalidInput, "in English")), Fault::Unsaid(_)));
    }

    #[test]
    fn a_real_cue_without_its_image_and_a_real_image_that_is_cut_short() {
        let folder = std::env::temp_dir().join(format!("duck-setup-importer-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let look = |name: &str| Importer.look_at(&Place::Image(folder.join(name))).err();
        std::fs::write(folder.join("a.cue"), "FILE \"gone.bin\" BINARY\n").unwrap();
        assert_eq!(look("a.cue"), Some(Trouble::CueAlone));
        // The file system begins and says that there are 100 sectors.
        let mut image = vec![0u8; 18 * 2048];
        image[17 * 2048..][..7].copy_from_slice(b"\xffCD001\x01");
        let first = &mut image[16 * 2048..17 * 2048];
        first[..7].copy_from_slice(b"\x01CD001\x01");
        first[80..84].copy_from_slice(&100u32.to_le_bytes());
        first[84..88].copy_from_slice(&100u32.to_be_bytes());
        std::fs::write(folder.join("cut.iso"), image).unwrap();
        let cut = look("cut.iso");
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(matches!(cut, Some(Trouble::BadImage { .. })), "{cut:?}");
    }
}
