//! Kept games in the original's files: a folder for each, one for the game that is played, and the settings.
//!
//! Nothing here touches a disk. The host reads and writes the files, at the names given here.

use duck_formats::options::{NamedGame, Options};
use duck_formats::packed::{pack, unpack, PackedError};
use osp_engine::session::{sort_games, Game, Kept, Moment, Session};

/// The folder of the game that is played, and the one of a kept game by its number, in [`GAMES`].
pub const UNDERWAY: &str = "HiddenSlot";
/// Where the folders are, and the settings, from the folder of the game on.
pub const GAMES: &str = "Data/SaveGame";
pub const OPTIONS: &str = "Data/Options/Current.cfg";
/// Read when there are no settings yet.
pub const FIRST_OPTIONS: &str = "Data/Options/Default.cfg";

pub const WHOLE: &str = "General.sav";
/// Behind a level's name: the number of the place in it where the player began. Levels have only one.
const LEVEL: &str = "_0.sav";
/// Of a game whose name is lost.
const NAMELESS: &[u8] = b"007 100\0";

pub fn folder_of(game: u32) -> String {
    format!("Slot{game}")
}

/// Number of the game that a folder belongs to.
pub fn game_of(folder: &str) -> Option<u32> {
    let (name, number) = folder.split_at_checked(4)?;
    number.parse().ok().filter(|n| name.eq_ignore_ascii_case("Slot") && *n > 0)
}

/// The files of a folder: names and contents.
pub fn write(kept: &Kept) -> Vec<(String, Vec<u8>)> {
    let level = |(name, bits): &(Vec<u8>, Vec<u8>)| (format!("{}{LEVEL}", String::from_utf8_lossy(name)), pack(bits));
    let mut all: Vec<_> = kept.levels.iter().map(level).collect();
    all.extend(kept.whole.iter().map(|w| (WHOLE.to_string(), pack(w))));
    all
}

/// Reads the files of a folder. Others than the original's are left out.
///
/// # Errors
/// If a file is damaged.
pub fn read<'a>(files: impl IntoIterator<Item = (&'a str, &'a [u8])>) -> Result<Kept, PackedError> {
    let mut kept = Kept::default();
    for (name, bytes) in files {
        let level = name.len().checked_sub(LEVEL.len()).and_then(|n| name.split_at_checked(n));
        if name.eq_ignore_ascii_case(WHOLE) {
            kept.whole = Some(unpack(bytes)?);
        } else if let Some((level, _)) = level.filter(|(_, end)| end.eq_ignore_ascii_case(LEVEL)) {
            kept.note_level(level.as_bytes(), unpack(bytes)?);
        }
    }
    Ok(kept)
}

/// The games as the program finds them when it starts: from the folders, each with its number and the date of its
/// `General.sav` or else of the folder. Their names are in the settings. A damaged game has only a name.
pub fn find_games(folders: Vec<(u32, Option<Kept>, Moment)>, names: &[NamedGame]) -> Vec<Game> {
    let game = |(folder, kept, when)| Game { folder, kept, when, ..Game::default() };
    let mut games: Vec<Game> = folders.into_iter().map(game).collect();
    games.sort_by_key(|g| std::cmp::Reverse(g.folder));
    sort_games(&mut games);
    let mut is_other_order = false;
    for i in 0..games.len() {
        let Some(named) = names.get(i) else {
            games[i].name[..NAMELESS.len()].copy_from_slice(NAMELESS);
            continue;
        };
        games[i].name = named.name;
        // The name goes to its folder: that one and the one here change places, but not their names.
        if let Some(at) = games.iter().position(|g| g.folder == named.folder).filter(|at| *at != i) {
            is_other_order = true;
            let name = [games[i].name, games[at].name];
            games.swap(i, at);
            [games[i].name, games[at].name] = name;
        }
    }
    if is_other_order {
        sort_games(&mut games);
    }
    games
}

/// What the original writes into the settings of this session. `volumes` are of the effects and the music. The rest stays as it is in `options`.
pub fn note_options(options: &mut Options, session: &Session, volumes: [u8; 2]) {
    let name = |g: &Game| NamedGame { name: g.name, folder: g.folder };
    options.games = session.games.iter().map(name).collect();
    options.brightness = session.brightness_in_percent();
    let [effects, music] = volumes;
    (options.effects, options.music) = (effects.into(), music.into());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn when(minute: u8) -> Moment {
        Moment { minute, ..Moment::default() }
    }

    #[test]
    fn a_folder_comes_back() {
        let mut kept = Kept { whole: Some(vec![7; 134]), levels: vec![] };
        kept.note_level(b"Beach", vec![5]);
        kept.note_level(b"cave_b", vec![]);
        let files = write(&kept);
        assert_eq!(files[0].0, "Beach_0.sav");
        let named = files.iter().map(|(n, b)| (n.as_str(), b.as_slice()));
        assert_eq!(read(named.chain([("note.txt", &b"x"[..])])), Ok(kept));
        assert!(read([("general.SAV", &files[2].1[..9])]).is_err());
    }

    #[test]
    fn names_find_their_folders() {
        let folders = [1, 2, 3].map(|n| (n, Some(Kept::default()), when(n as u8))).to_vec();
        let name = |letter: u8, folder| NamedGame { name: [letter; 11], folder };
        let games = find_games(folders, &[name(b'c', 3), name(b'a', 1)]);
        let found: Vec<_> = games.iter().map(|g| (g.folder, g.name[0])).collect();
        assert_eq!(found, [(3, b'c'), (2, b'0'), (1, b'a')]);
    }

    #[test]
    fn folders_are_numbered() {
        assert_eq!(
            ["Slot12", "slot1", "Slot0", "Slot", "HiddenSlot"].map(game_of),
            [Some(12), Some(1), None, None, None]
        );
        assert_eq!(folder_of(12), "Slot12");
    }
}
