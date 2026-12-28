//! The discs this program knows, as lists of the files that the game needs: path, size and SHA-1.

use crate::sha1::Digest;
use std::sync::LazyLock;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownFile {
    /// Path from the root of the disc, with `/` between the parts.
    pub path: String,
    pub size: u64,
    pub sum: Digest,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownDisc {
    pub name: String,
    pub files: Vec<KnownFile>,
}

const LISTS: [&str; 2] = [include_str!("../discs/europe-2003.txt"), include_str!("../discs/usa.txt")];

pub fn discs() -> &'static [KnownDisc] {
    static DISCS: LazyLock<Vec<KnownDisc>> =
        LazyLock::new(|| LISTS.iter().map(|text| KnownDisc::parse(text).expect("tested below")).collect());
    &DISCS
}

/// What two paths have in common that differ only in upper and lower case.
pub fn key(path: &str) -> String {
    path.to_lowercase()
}

/// Whether the game reads such a file. Beside these the disc has the original program, its setup and help, and files that
/// were left over from development.
pub fn is_game_file(path: &str) -> bool {
    let path = key(path);
    let extension = path.rsplit_once('.').map_or("", |p| p.1);
    match path.split_once('/') {
        Some(("data", _)) => matches!(
            extension,
            "apm" | "bnm" | "cnt" | "dat" | "dsb" | "gpt" | "rtb" | "rtp" | "rts" | "sna" | "snd" | "wav"
        ),
        Some(("donald", name)) => extension == "avi" && !name.contains('/'),
        _ => false,
    }
}

impl KnownDisc {
    /// Lines of sum, size and path below one line `disc <name>`. A line that begins with `#` is a note.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut disc = Self { name: String::new(), files: vec![] };
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            if let Some(name) = line.strip_prefix("disc ") {
                disc.name = name.into();
                continue;
            }
            let bad = || format!("not a line of a disc's list: {line}");
            let mut parts = line.splitn(3, ' ');
            let (Some(sum), Some(size), Some(path)) = (parts.next(), parts.next(), parts.next()) else { return Err(bad()) };
            // The path becomes one on the player's disk.
            let is_name = |n: &str| !matches!(n, "" | "." | "..") && !n.contains(['\\', ':', '\0']);
            if !path.split('/').all(is_name) || disc.files.iter().any(|f| key(&f.path) == key(path)) {
                return Err(bad());
            }
            let file = KnownFile {
                path: path.into(),
                size: size.parse().map_err(|_| bad())?,
                sum: digest(sum).ok_or_else(bad)?,
            };
            disc.files.push(file);
        }
        if disc.name.is_empty() { Err("a disc's list without a name".into()) } else { Ok(disc) }
    }

    /// Bytes of all files.
    pub fn size(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
}

fn digest(text: &str) -> Option<Digest> {
    let digits: Vec<u8> = text.chars().map(|c| c.to_digit(16).map(|d| d as u8)).collect::<Option<_>>()?;
    let bytes: Vec<u8> = digits.chunks(2).map(|c| c[0] << 4 | c.get(1).copied().unwrap_or(0)).collect();
    if digits.len() == 40 { bytes.try_into().ok() } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sha1::hex;

    #[test]
    fn the_known_discs_are_whole() {
        for disc in discs() {
            assert!(disc.files.iter().all(|f| is_game_file(&f.path)), "{}", disc.name);
            // Four films, 27 levels and what they share; far more than these with the sounds.
            assert!(disc.files.len() > 300, "{}: {} files", disc.name, disc.files.len());
        }
    }

    #[test]
    fn a_list_is_read() {
        let sum = "a9993e364706816aba3e25717850c26c9cd0d89d";
        let disc = KnownDisc::parse(&format!("# note\ndisc A name\n\n{sum} 3 Data/With space.cnt\n")).unwrap();
        assert_eq!((disc.name.as_str(), disc.size()), ("A name", 3));
        assert_eq!((disc.files[0].path.as_str(), hex(&disc.files[0].sum)), ("Data/With space.cnt", sum.into()));
        let twice = format!("{sum} 3 Data/a\n{sum} 3 data/A");
        let lines = [
            format!("{sum} 3"),
            format!("{sum} x Data/a"),
            format!("{} 3 Data/a", &sum[1..]),
            format!("{sum} 3 ../a"),
            format!("{sum} 3 /a"),
            format!("{sum} 3 Data/c:a"),
            format!("{sum} 3 Data\\a"),
            twice,
        ];
        for bad in lines {
            assert!(KnownDisc::parse(&format!("disc A\n{bad}")).is_err(), "{bad}");
        }
        assert!(KnownDisc::parse("").is_err());
    }

    #[test]
    fn what_the_game_reads() {
        for path in ["Data/Game.dsb", "DATA/WORLD/LEVELS/LEVELS0.DAT", "Donald/IntroGame.avi"] {
            assert!(is_game_file(path), "{path}");
        }
        for path in ["Setup.exe", "Donald/Donald.exe", "Donald/UK/a.avi", "setup/a.wav", "Data/World/x.csb", "Data", "a.avi"] {
            assert!(!is_game_file(path), "{path}");
        }
    }
}
