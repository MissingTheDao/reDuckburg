//! What the program is asked for when it is started.

use duck_settings::Preset;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

pub const HELP: &str = "\
reduckburg [--original | --modern] [--setup] [--data <folder>] [--saves <folder>] [--record <file>] [--help] [--version]

  --original, --modern   plays with these settings this once
  --setup                opens the setup again: the disc, the language, Original or Modern
  --data <folder>        takes the game's files from this folder instead of the program's own copy
  --saves <folder>       keeps games, settings and logs in this folder
  --record <file>        writes down what is played, step by step, for looking for faults";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Order {
    pub setup: bool,
    pub preset: Option<Preset>,
    pub data: Option<PathBuf>,
    pub saves: Option<PathBuf>,
    pub record: Option<PathBuf>,
    pub help: bool,
    pub version: bool,
}

/// On Windows a second copy of the program stands beside the first one, with the name Setup.exe: whoever does not know how to start a program
/// with a word behind it opens that. `program`: where it is.
pub fn is_for_setup(program: &Path) -> bool {
    program.file_stem().is_some_and(|name| name.to_string_lossy().to_lowercase().starts_with("setup"))
}

impl Order {
    /// `args`: without the program's own name.
    pub fn read(args: impl IntoIterator<Item = OsString>) -> Result<Self, String> {
        let mut order = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            let mut path = || args.next().map(PathBuf::from).ok_or_else(|| format!("{} needs a name after it", arg.to_string_lossy()));
            match arg.to_str() {
                Some("--setup") => order.setup = true,
                Some("--original") => order.preset = Some(Preset::Original),
                Some("--modern") => order.preset = Some(Preset::Modern),
                Some("--data") => order.data = Some(path()?),
                Some("--saves") => order.saves = Some(path()?),
                Some("--record") => order.record = Some(path()?),
                Some("--help" | "-h") => order.help = true,
                Some("--version") => order.version = true,
                _ => return Err(format!("{} is not known", arg.to_string_lossy())),
            }
        }
        Ok(order)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(args: &[&str]) -> Result<Order, String> {
        Order::read(args.iter().map(OsString::from))
    }

    #[test]
    fn its_name_can_ask_for_the_setup() {
        for (name, is_it) in [("Setup.exe", true), ("setup.EXE", true), ("Setup (1).exe", true), ("reduckburg.exe", false), ("Setup/reduckburg.exe", false)] {
            assert_eq!(is_for_setup(Path::new(name)), is_it, "{name}");
        }
    }

    #[test]
    fn everything_can_be_asked_for() {
        assert_eq!(read(&[]), Ok(Order::default()));
        let order = read(&["--original", "--data", "a b/Data", "--saves", "s", "--record", "r", "--setup"]).unwrap();
        let expected = Order {
            setup: true,
            preset: Some(Preset::Original),
            data: Some("a b/Data".into()),
            saves: Some("s".into()),
            record: Some("r".into()),
            ..Order::default()
        };
        assert_eq!(order, expected);
        assert_eq!(read(&["--original", "--modern"]).unwrap().preset, Some(Preset::Modern), "the last one counts");
    }

    #[test]
    fn what_is_not_known_is_said() {
        assert_eq!(read(&["--data"]), Err("--data needs a name after it".into()));
        assert_eq!(read(&["game"]), Err("game is not known".into()));
    }

    #[test]
    fn the_help_names_every_word() {
        for word in ["--setup", "--original", "--modern", "--data", "--saves", "--record", "--help", "--version"] {
            assert!(HELP.contains(word), "{word}");
        }
    }
}
