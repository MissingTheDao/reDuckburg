//! What the player keeps, between the session and the disk: which files change when a game is kept or a setting is.
//!
//! Nothing here touches a disk. The host gives what it found when the program started, and carries out the changes.

use crate::saves::{self, FIRST_OPTIONS, GAMES, OPTIONS};
use duck_formats::options::Options;
use duck_formats::packed::{pack, unpack};
use duck_seam::FileChange;
use osp_engine::ai::mind::Adjustment;
use osp_engine::session::{Game, Moment, Session};
use std::collections::{BTreeMap, BTreeSet};

/// A file or folder that was there when the program started. Paths begin at the game's folder and have `/` between names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub path: String,
    /// `None` for a folder.
    pub bytes: Option<Vec<u8>>,
    /// When it was changed last.
    pub when: Moment,
}

/// Settings that are not in the session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayerSettings {
    /// Of the effects and of the music.
    pub volumes: [u8; 2],
    pub stick: Adjustment,
}

/// The folders and files of the kept games, by their names in small letters, as the disk has them.
type Known = BTreeMap<String, (String, Option<Vec<u8>>)>;

pub struct Disk {
    known: Known,
    options: Options,
    /// The keys and buttons in the settings, which nothing here changes.
    controls: Vec<u8>,
    /// Folders with a damaged game. They stay as they are until another game is kept there.
    damaged: BTreeSet<u32>,
    games: Vec<Game>,
    /// The brightness is rounded, not cut off as in the original.
    exact_brightness: bool,
}

fn folder_path(game: u32) -> String {
    format!("{GAMES}/{}", saves::folder_of(game))
}

/// Number of the game whose folder it is, or that a file belongs to, and the name of that file.
fn split(path: &str) -> Option<(u32, Option<&str>)> {
    let below = path.get(GAMES.len()..).filter(|_| path[..GAMES.len()].eq_ignore_ascii_case(GAMES))?;
    let mut names = below.strip_prefix('/')?.splitn(2, '/');
    Some((saves::game_of(names.next()?)?, names.next()))
}

impl Disk {
    /// Fills the session of a player who has just started the program. Gives the other settings, and
    /// what the player should be told.
    pub fn read(found: Vec<Found>, exact_brightness: bool, session: &mut Session) -> (Self, PlayerSettings, Vec<String>) {
        let mut notes = vec![];
        let file = |wanted: &str| found.iter().find(|f| f.path.eq_ignore_ascii_case(wanted)).and_then(|f| f.bytes.as_deref());
        let mut options = None;
        for path in [OPTIONS, FIRST_OPTIONS] {
            let Some(bytes) = file(path).filter(|_| options.is_none()) else { continue };
            let read = unpack(bytes).map_err(|why| why.to_string());
            match read.and_then(|b| Options::read_without_controls(&b).map_err(|why| why.to_string())) {
                Ok(read) => options = Some(read),
                Err(why) => notes.push(format!("The settings in {path} are damaged and begin anew: {why}")),
            }
        }
        let (options, controls) = options.unwrap_or_else(|| (Options::default(), Options::NO_CONTROLS.to_vec()));

        let numbers: BTreeSet<u32> = found.iter().filter_map(|f| Some(split(&f.path)?.0)).collect();
        let (mut games, mut damaged, mut known) = (vec![], BTreeSet::new(), Known::new());
        for number in numbers {
            let of_game = || found.iter().filter_map(|f| split(&f.path).filter(|s| s.0 == number).map(|s| (f, s.1)));
            let files = of_game().filter_map(|(f, name)| Some((name?, f.bytes.as_deref()?)));
            let whole = of_game().find(|(_, name)| name.is_some_and(|n| n.eq_ignore_ascii_case(saves::WHOLE)));
            let when = whole.or_else(|| of_game().find(|(_, name)| name.is_none())).or_else(|| of_game().next());
            let kept = saves::read(files).map_err(|why| {
                notes.push(format!("The saved game in {} is damaged and cannot be loaded: {why}", folder_path(number)));
                damaged.insert(number);
            });
            games.push((number, kept.ok(), when.expect("something of it").0.when));
            known.insert(folder_path(number).to_ascii_lowercase(), (folder_path(number), None));
            known.extend(of_game().map(|(f, _)| (f.path.to_ascii_lowercase(), (f.path.clone(), f.bytes.clone()))));
        }
        session.games = saves::find_games(games, &options.games);
        session.set_brightness(options.brightness);
        let [a, b, c, d, x, y] = options.axes;
        let settings = PlayerSettings {
            volumes: [options.effects, options.music].map(|v| u8::try_from(v).unwrap_or(u8::MAX)),
            stick: Adjustment { rest: [x, y], reach: [[a, b], [c, d]] },
        };
        (Self { known, options, controls, damaged, games: session.games.clone(), exact_brightness }, settings, notes)
    }

    /// Whether games were kept, named or deleted since [`Self::changes`].
    pub fn is_behind(&self, session: &Session) -> bool {
        self.games != session.games
    }

    /// What has to be done so that the disk has what the session has. `settings` as in [`Self::read`].
    pub fn changes(&mut self, session: &Session, settings: PlayerSettings) -> Vec<FileChange> {
        self.games.clone_from(&session.games);
        let mut wanted = Known::new();
        for game in &session.games {
            let Some(kept) = &game.kept else { continue };
            self.damaged.remove(&game.folder);
            let folder = folder_path(game.folder);
            for (name, bytes) in saves::write(kept) {
                let path = format!("{folder}/{name}");
                wanted.insert(path.to_ascii_lowercase(), (path, Some(bytes)));
            }
            wanted.insert(folder.to_ascii_lowercase(), (folder, None));
        }
        let is_damaged = |path: &str| split(path).is_some_and(|(n, _)| self.damaged.contains(&n));
        let mut changes = vec![];
        for (key, (path, bytes)) in &wanted {
            let old = self.known.get(key);
            match bytes {
                None if old.is_none() => changes.push(FileChange::Folder { path: path.clone() }),
                Some(new) if old.and_then(|(_, b)| b.as_ref()) != Some(new) => {
                    // Under the name that it has already.
                    let path = old.map_or(path, |(path, _)| path).clone();
                    changes.push(FileChange::Write { path, bytes: new.clone() });
                }
                _ => {}
            }
        }
        // What lies in a folder comes behind it in the order of names, so it goes first.
        for (key, (path, _)) in self.known.iter().rev() {
            if !wanted.contains_key(key) && !is_damaged(path) {
                changes.push(FileChange::Remove { path: path.clone() });
            }
        }
        for (key, (path, _)) in &mut wanted {
            if let Some((old, _)) = self.known.get(key) {
                path.clone_from(old);
            }
        }
        wanted.extend(std::mem::take(&mut self.known).into_iter().filter(|(_, (path, _))| is_damaged(path)));
        self.known = wanted;

        let before = self.options.clone();
        saves::note_options(&mut self.options, session, settings.volumes);
        let Adjustment { rest: [x, y], reach: [[a, b], [c, d]] } = settings.stick;
        self.options.axes = [a, b, c, d, x, y];
        if self.exact_brightness {
            self.options.brightness = (session.brightness * 100.0).round() as i32;
        }
        if self.options != before || !changes.is_empty() {
            let bytes = pack(&self.options.write_with(&self.controls));
            changes.push(FileChange::Write { path: OPTIONS.into(), bytes });
        }
        changes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use osp_engine::session::Kept;

    /// A disk that does what it is told.
    #[derive(Default)]
    struct Files(BTreeMap<String, (Option<Vec<u8>>, Moment)>);

    impl Files {
        fn carry_out(&mut self, changes: Vec<FileChange>, now: Moment) {
            for change in changes {
                match change {
                    FileChange::Folder { path } => assert!(self.0.insert(path, (None, now)).is_none()),
                    FileChange::Write { path, bytes } => {
                        self.0.insert(path, (Some(bytes), now));
                    }
                    FileChange::Remove { path } => {
                        assert!(!self.0.keys().any(|k| k.starts_with(&format!("{path}/"))), "{path} is not empty");
                        assert!(self.0.remove(&path).is_some(), "there is no {path}");
                    }
                }
            }
        }

        fn found(&self) -> Vec<Found> {
            self.0.iter().map(|(path, (bytes, when))| Found { path: path.clone(), bytes: bytes.clone(), when: *when }).collect()
        }

        fn read(&self) -> (Disk, Session, Vec<String>) {
            let mut session = Session::default();
            let (disk, _, notes) = Disk::read(self.found(), false, &mut session);
            (disk, session, notes)
        }
    }

    fn with(volumes: [u8; 2]) -> PlayerSettings {
        PlayerSettings { volumes, stick: Adjustment { rest: [3, -4], reach: [[-90, 80], [-70, 100]] } }
    }

    fn at(minute: u8) -> Moment {
        Moment { year: 2003, month: 11, day: 3, hour: 9, minute, second: 0 }
    }

    /// As the menu does it.
    fn keep(session: &mut Session, letters: &[u8], reached: u8, now: Moment) {
        (session.letters, session.clock) = (letters.to_vec(), now);
        session.underway = Kept { whole: Some(vec![reached; 134]), levels: vec![(b"Beach".to_vec(), vec![reached])] };
        let new = session.games.len() as i32 + 1;
        session.name_game(new, reached.into()).unwrap();
        session.keep_game(new).unwrap();
    }

    fn three_games() -> (Files, Session) {
        let mut files = Files::default();
        let (mut disk, mut session, _) = files.read();
        for (letters, n) in [(b"AAA", 1), (b"BBB", 2), (b"CCC", 3)] {
            keep(&mut session, letters, n, at(n));
            assert!(disk.is_behind(&session));
            files.carry_out(disk.changes(&session, with([100, 90])), at(n));
            assert!(!disk.is_behind(&session));
        }
        (files, session)
    }

    #[test]
    fn games_and_settings_come_back() {
        let (mut files, mut session) = three_games();
        // Most others lose a percent on the way, as in the original.
        session.set_brightness(25);
        let (mut disk, ..) = files.read();
        files.carry_out(disk.changes(&session, with([100, 60])), at(9));
        assert_eq!(disk.changes(&session, with([100, 60])), [], "all is there already");
        let mut again = Session::default();
        let (_, settings, notes) = Disk::read(files.found(), false, &mut again);
        assert_eq!((settings, again.brightness_in_percent(), notes.len()), (with([100, 60]), 25, 0));
        assert_eq!(again.games, session.games);
    }

    #[test]
    fn brightness_loses_a_percent_unless_it_is_rounded() {
        for (exact, left) in [(false, 68), (true, 70)] {
            let mut files = Files::default();
            for chosen in [Some(70), None] {
                let mut session = Session::default();
                let (mut disk, settings, _) = Disk::read(files.found(), exact, &mut session);
                chosen.into_iter().for_each(|percent| session.set_brightness(percent));
                files.carry_out(disk.changes(&session, settings), at(1));
            }
            let options = unpack(files.0[OPTIONS].0.as_ref().unwrap()).unwrap();
            assert_eq!(Options::read_without_controls(&options).unwrap().0.brightness, left);
        }
    }

    #[test]
    fn the_last_folder_fills_the_gap() {
        let (mut files, _) = three_games();
        let (mut disk, mut session, _) = files.read();
        // The oldest is the last in the list, and in the first folder.
        assert_eq!(session.game(3).unwrap().letters(), b"AAA");
        session.delete_game(3).unwrap();
        files.carry_out(disk.changes(&session, with([127; 2])), at(9));
        let folders: Vec<_> = files.0.iter().filter(|(_, (bytes, _))| bytes.is_none()).map(|(p, _)| p.as_str()).collect();
        assert_eq!(folders, ["Data/SaveGame/Slot1", "Data/SaveGame/Slot2"]);
        let (_, again, _) = files.read();
        let letters: Vec<_> = again.games.iter().map(|g| (g.letters().to_vec(), g.kept.clone())).collect();
        assert_eq!(letters, session.games.iter().map(|g| (g.letters().to_vec(), g.kept.clone())).collect::<Vec<_>>());
    }

    #[test]
    fn a_damaged_game_is_named_and_left_alone() {
        let (mut files, _) = three_games();
        let path = "Data/SaveGame/Slot2/General.sav";
        files.0.get_mut(path).unwrap().0.as_mut().unwrap().truncate(9);
        let damaged = files.0[path].clone();
        let (mut disk, mut session, notes) = files.read();
        assert!(notes.len() == 1 && notes[0].contains("Slot2"), "{notes:?}");
        assert_eq!(session.games.iter().filter(|g| g.kept.is_some()).count(), 2);
        // Another game does not take its folder.
        keep(&mut session, b"DDD", 4, at(4));
        files.carry_out(disk.changes(&session, with([127; 2])), at(4));
        assert_eq!(files.0[path], damaged);
        assert!(files.0.contains_key("Data/SaveGame/Slot4/General.sav"));
    }

    #[test]
    fn damaged_settings_begin_anew() {
        let (mut files, _) = three_games();
        files.0.get_mut(OPTIONS).unwrap().0 = Some(vec![1, 2, 3]);
        let (_, session, notes) = files.read();
        assert_eq!((session.games.len(), notes.len()), (3, 1), "the games are there without their names");
    }
}
