//! Where the program keeps its files.

use crate::order::Order;
use duck_host::keep;
use std::fs::{self, File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Beside this folder lies the one of the films, as on the disc.
const DATA: &str = "Data";
/// Without this one there is no game.
const ALWAYS_THERE: &str = "Textures.cnt";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Places {
    /// The copy of the disc.
    pub game: PathBuf,
    /// The folder with the levels in it.
    pub data: PathBuf,
    /// Kept games and settings.
    pub saves: PathBuf,
    pub logs: PathBuf,
    /// The player brought the game's files along, so there is nothing to copy.
    pub is_given: bool,
}

/// The folder in which the player started the program. Inside of an AppImage it is that of the image, not of what is in it.
fn beside_the_program() -> Option<PathBuf> {
    let program = std::env::var_os("APPIMAGE").map(PathBuf::from).or_else(|| std::env::current_exe().ok())?;
    program.parent().map(Path::to_path_buf)
}

impl Places {
    /// A folder `game` beside the program counts before the usual place: then everything is kept there, and the program can be carried about.
    pub fn new(order: &Order) -> Result<Self, String> {
        Self::from(order, beside_the_program(), keep::usual_place())
    }

    fn from(order: &Order, beside: Option<PathBuf>, usual: Option<PathBuf>) -> Result<Self, String> {
        let root = beside.filter(|b| b.join("game").is_dir()).or(usual);
        let needs_root = order.data.is_none() || order.saves.is_none();
        let root = match root {
            Some(root) => root,
            None if needs_root => return Err("The system does not say where your files belong. Name folders with --data and --saves.".into()),
            None => PathBuf::new(),
        };
        let saves = order.saves.clone().unwrap_or_else(|| root.join("saves"));
        // Whoever names a folder for the games gets everything there.
        let logs = order.saves.as_ref().map_or_else(|| root.join("logs"), |saves| saves.join("logs"));
        let data = order.data.as_ref().map_or_else(|| root.join("game").join(DATA), |named| given_data(named));
        let game = data.parent().unwrap_or(&data).to_path_buf();
        Ok(Self { game, data, saves, logs, is_given: order.data.is_some() })
    }
}

/// The player may name the folder of the disc or the one with the data in it, and it may be spelled in another case.
fn given_data(named: &Path) -> PathBuf {
    let named = std::path::absolute(named).unwrap_or_else(|_| named.to_path_buf());
    let inside = |folder: &Path, name: &str| {
        let mut entries = fs::read_dir(folder).ok()?.flatten().map(|e| e.path());
        entries.find(|p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(name)))
    };
    if inside(&named, ALWAYS_THERE).is_some() {
        return named;
    }
    inside(&named, DATA).unwrap_or_else(|| named.join(DATA))
}

/// Held for as long as the program runs: two of them on the same kept games would each write over what the other one keeps.
pub fn only_one(saves: &Path) -> Result<Option<File>, String> {
    // Where nothing can be written nothing can be written over, and some network disks have no locks.
    let Ok(()) = fs::create_dir_all(saves) else { return Ok(None) };
    let Ok(file) = File::options().create(true).truncate(false).write(true).open(saves.join("running.lock")) else { return Ok(None) };
    match file.try_lock() {
        Err(TryLockError::WouldBlock) => Err("reDuckburg is running already.".into()),
        Ok(()) | Err(TryLockError::Error(_)) => Ok(Some(file)),
    }
}

/// So many logs are kept, the newest ones.
const LOGS: usize = 10;

/// A new log, and old ones taken away. `None` if there is no room or no right for it: a game without a log is still a game.
pub fn new_log(folder: &Path) -> Option<File> {
    fs::create_dir_all(folder).ok()?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_secs());
    let mut old: Vec<PathBuf> = fs::read_dir(folder).ok()?.flatten().map(|e| e.path()).filter(|p| is_log(p)).collect();
    old.sort();
    let too_many = (old.len() + 1).saturating_sub(LOGS);
    old.iter().take(too_many).for_each(|p| drop(fs::remove_file(p)));
    // Two starts within one second have two logs.
    (0..10).find_map(|n| match File::create_new(folder.join(format!("{now:012}-{n}.txt"))) {
        Err(why) if why.kind() == io::ErrorKind::AlreadyExists => None,
        made => Some(made.ok()),
    })?
}

/// Only files that this program named are ever taken away.
fn is_log(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".txt")) else { return false };
    name.len() == 14 && name.chars().enumerate().all(|(i, c)| if i == 12 { c == '-' } else { c.is_ascii_digit() })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("reduckburg-{}-{name}", std::process::id()));
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_folder_beside_the_program_comes_first() {
        let (beside, usual) = (Folder::new("beside"), Folder::new("usual"));
        let places = || Places::from(&Order::default(), Some(beside.0.clone()), Some(usual.0.clone())).unwrap();
        assert_eq!((places().game, places().saves), (usual.0.join("game"), usual.0.join("saves")));
        fs::create_dir(beside.0.join("game")).unwrap();
        assert_eq!((places().data, places().logs), (beside.0.join("game/Data"), beside.0.join("logs")));
    }

    #[test]
    fn named_folders_count_before_all_others() {
        let disc = Folder::new("disc");
        fs::create_dir(disc.0.join("Data")).unwrap();
        fs::write(disc.0.join("Data/Textures.cnt"), "").unwrap();
        for named in [disc.0.clone(), disc.0.join("Data"), disc.0.join("Data/")] {
            let order = Order { data: Some(named), saves: Some("s".into()), ..Order::default() };
            // No other place is needed then.
            let places = Places::from(&order, None, None).unwrap();
            assert_eq!((places.data, places.logs, places.is_given), (disc.0.join("Data"), PathBuf::from("s/logs"), true));
        }
        assert!(Places::from(&Order::default(), None, None).is_err());
    }

    #[test]
    fn the_folders_of_a_disc_can_be_spelled_in_another_way() {
        let disc = Folder::new("spelled");
        fs::create_dir(disc.0.join("DATA")).unwrap();
        fs::write(disc.0.join("DATA/TEXTURES.CNT"), "").unwrap();
        let order = Order { data: Some(disc.0.clone()), saves: Some("s".into()), ..Order::default() };
        let places = Places::from(&order, None, None).unwrap();
        assert_eq!((places.data, places.game), (disc.0.join("DATA"), disc.0.clone()));
    }

    #[test]
    fn nobody_else_writes_into_the_same_games() {
        let saves = Folder::new("one");
        let held = only_one(&saves.0).unwrap();
        assert!(held.is_some() && only_one(&saves.0).is_err());
        drop(held);
        assert!(only_one(&saves.0).is_ok());
    }

    #[test]
    fn only_the_newest_logs_stay_and_nothing_else_is_touched() {
        let folder = Folder::new("logs");
        for n in 0..14 {
            fs::write(folder.0.join(format!("{n:012}-0.txt")), "").unwrap();
        }
        fs::write(folder.0.join("my notes.txt"), "").unwrap();
        assert!(new_log(&folder.0).is_some() && new_log(&folder.0).is_some());
        let mut left: Vec<_> = fs::read_dir(&folder.0).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        left.sort();
        assert_eq!(left.len(), LOGS + 1);
        assert_eq!(left[0], "000000000006-0.txt");
        assert!(left.contains(&"my notes.txt".to_string()));
    }
}
