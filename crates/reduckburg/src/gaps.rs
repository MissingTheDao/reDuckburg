//! Files that every whole copy of the disc has and the player's lacks, for whoever is sent the log. The game goes on without some of them, and
//! nobody would know why something is silent.

use duck_game::level_start::read_from;
use duck_host::tell;
use duck_importer::known::{key, KnownDisc};
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::Path;

pub struct Gaps {
    /// What the known discs have and was not told yet. The game also asks for files that no disc has: a speech is looked for in two
    /// folders, and the authors left out some sounds. That is no fault of this copy.
    known: RefCell<HashSet<String>>,
}

impl Gaps {
    pub fn new(discs: &[KnownDisc]) -> Self {
        Self { known: RefCell::new(discs.iter().flat_map(|d| &d.files).map(|f| key(&f.path)).collect()) }
    }

    /// Whether to tell of it: once for each file.
    fn is_new(&self, path: &str) -> bool {
        self.known.borrow_mut().remove(&key(path))
    }

    /// A file below a folder. `on_the_disc`: its path from the root of the disc.
    pub fn read(&self, folder: &Path, path: &str, on_the_disc: &str) -> Result<Vec<u8>, String> {
        let data = read_from(folder, path);
        if let Err(why) = &data {
            if self.is_new(on_the_disc) {
                tell!("the disc has {on_the_disc}, but it could not be read: {why}");
            }
        }
        data
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_the_disc_has_is_told_and_only_once() {
        let sum = "a9993e364706816aba3e25717850c26c9cd0d89d";
        let disc = KnownDisc::parse(&format!("disc A\n{sum} 3 Data/World/Sound/music.apm\n{sum} 3 Donald/Film.avi\n")).unwrap();
        let gaps = Gaps::new(&[disc]);
        assert!(!gaps.is_new("Data/World/Sound/english/music.apm"), "only tried there");
        assert!(gaps.is_new("Data/World/Sound/Music.apm"));
        assert!(!gaps.is_new("Data/World/Sound/music.apm"), "in the next level");
        assert!(gaps.is_new("Donald/film.avi"));
    }

    #[test]
    fn what_is_there_is_given_and_not_told() {
        let root = std::env::temp_dir().join(format!("reduckburg-gaps-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("Music.apm"), "abc").unwrap();
        let sum = "a9993e364706816aba3e25717850c26c9cd0d89d";
        let gaps = Gaps::new(&[KnownDisc::parse(&format!("disc A\n{sum} 3 Data/Music.apm\n{sum} 3 Data/gone.apm\n")).unwrap()]);
        let [there, gone] = ["music.apm", "gone.apm"].map(|path| gaps.read(&root, path, &format!("Data/{path}")));
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!((there, gone.is_err()), (Ok(b"abc".to_vec()), true));
        assert_eq!([gaps.is_new("Data/Music.apm"), gaps.is_new("Data/gone.apm")], [true, false]);
    }
}
