//! Games that are kept by themselves when a level is completed, beside the five that the player names. The game's own menu never sees them.
//!
//! Each is one file, so that it is there as a whole or not at all: a few lines of text, then the files of a kept game as the original
//! writes them, then a checksum of everything before. Nothing here touches a disk.

use crate::saves;
use duck_seam::FileChange;
use osp_engine::session::{Game, Kept, Moment};
use std::collections::{BTreeMap, BTreeSet};

pub const FOLDER: &str = "Data/Autosave";
const FIRST_LINE: &str = "reDuckburg autosave 1";
/// So many of the game that is played, and one of every other.
const OF_THIS_GAME: usize = 3;
/// Contents under which the player kept a game, the newest last. Older ones are no longer on any disk.
const MOST_TIES: usize = 16;
/// In which order games were kept, ours and those that the player named: their checksums, one in a line, the newest last. The dates of files
/// do not say it for long: a copy to another PC can give all of them new ones.
const ORDER: &str = "Data/Autosave/order.txt";

/// Says which game it is that somebody plays. Letters do not: two games can have the same, and a new one has none.
pub type GameId = u64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Autosave {
    pub game: GameId,
    /// Greater than that of every one before. Dates can jump back.
    pub counter: u64,
    pub when: Moment,
    /// As in [`Game::name`].
    pub name: [u8; Game::NAME],
    /// Checksums of what the player kept of this game under a name.
    pub ties: Vec<u64>,
    pub kept: Kept,
}

fn sum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |sum, b| (sum ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3))
}

/// Of what was reached, whatever the order of the levels.
pub fn checksum(kept: &Kept) -> u64 {
    let mut files = saves::write(kept);
    files.iter_mut().for_each(|(name, _)| name.make_ascii_lowercase());
    files.sort();
    sum(&files.into_iter().flat_map(|(name, bytes)| [name.into_bytes(), vec![0], bytes].concat()).collect::<Vec<_>>())
}

impl Autosave {
    pub fn write(&self) -> Vec<u8> {
        let hex = |numbers: &[u64]| numbers.iter().map(|n| format!("{n:016x}")).collect::<Vec<_>>().join(" ");
        let name: String = self.name.iter().map(|b| format!("{b:02x}")).collect();
        let mut out = format!(
            "{FIRST_LINE}\ngame {:016x}\ncounter {}\nwhen {}\nname {name}\nties {}\n",
            self.game,
            self.counter,
            self.when,
            hex(&self.ties)
        )
        .into_bytes();
        for (name, bytes) in saves::write(&self.kept) {
            out.extend(format!("file {} {name}\n", bytes.len()).bytes());
            out.extend(bytes);
            out.push(b'\n');
        }
        let end = format!("end {:016x}\n", sum(&out));
        out.extend(end.bytes());
        out
    }

    /// # Errors
    /// Why it cannot be used, for the log.
    pub fn read(bytes: &[u8]) -> Result<Self, String> {
        const END: usize = "end 0123456789abcdef\n".len();
        let (all, end) = bytes.len().checked_sub(END).map(|at| bytes.split_at(at)).ok_or("it is too short")?;
        if end != format!("end {:016x}\n", sum(all)).as_bytes() {
            return Err("its checksum is wrong".into());
        }
        let mut rest = all;
        let mut line = |start: &str| -> Result<String, String> {
            let at = rest.iter().position(|b| *b == b'\n').ok_or("a line has no end")?;
            let text = String::from_utf8_lossy(&rest[..at]).into_owned();
            rest = &rest[at + 1..];
            text.strip_prefix(start).map(|t| t.trim_start().to_string()).ok_or_else(|| format!("no line {start:?}"))
        };
        let number = |text: &str| u64::from_str_radix(text, 16).map_err(|why| why.to_string());
        line(FIRST_LINE)?;
        let game = number(&line("game")?)?;
        let counter = line("counter")?.parse().map_err(|_| "no counter")?;
        let when = Moment::read(&line("when")?).ok_or("no date")?;
        let letters = line("name")?;
        let mut name = [0; Game::NAME];
        for (i, b) in name.iter_mut().enumerate() {
            *b = letters.get(2 * i..2 * i + 2).and_then(|t| u8::from_str_radix(t, 16).ok()).ok_or("no name")?;
        }
        let ties = line("ties")?.split_whitespace().map(number).collect::<Result<_, _>>()?;
        let mut files = vec![];
        while !rest.is_empty() {
            let at = rest.iter().position(|b| *b == b'\n').ok_or("a line has no end")?;
            let head = String::from_utf8_lossy(&rest[..at]).into_owned();
            let (size, name) = head.strip_prefix("file ").and_then(|t| t.split_once(' ')).ok_or("no line of a file")?;
            let size: usize = size.parse().map_err(|_| "no size of a file")?;
            let body = &rest[at + 1..];
            files.push((name.to_string(), body.get(..size).ok_or("a file is cut off")?));
            rest = body.get(size + 1..).ok_or("a file is cut off")?;
        }
        let kept = saves::read(files.iter().map(|(n, b)| (n.as_str(), *b))).map_err(|why| why.to_string())?;
        Ok(Self { game, counter, when, name, ties, kept })
    }
}

/// Those on the disk, by the numbers of their files, and which game is played.
#[derive(Clone, Debug, Default)]
pub struct Autosaves {
    all: BTreeMap<u32, Autosave>,
    /// Files that cannot be used. Their numbers are free.
    damaged: BTreeSet<u32>,
    game: GameId,
    ties: Vec<u64>,
    /// See [`ORDER`].
    order: Vec<u64>,
}

fn path(number: u32) -> String {
    format!("{FOLDER}/{number}.sav")
}

fn number_of(path: &str) -> Option<u32> {
    let name = path.get(..FOLDER.len()).filter(|f| f.eq_ignore_ascii_case(FOLDER)).and(path.get(FOLDER.len() + 1..))?;
    name.strip_suffix(".sav")?.parse().ok()
}

impl Autosaves {
    /// `files`: paths and contents of all that lies there; others are left out. Also gives what the log should say.
    pub fn read<'a>(files: impl IntoIterator<Item = (&'a str, &'a [u8])>) -> (Self, Vec<String>) {
        let (mut own, mut notes) = (Self::default(), vec![]);
        for (path, bytes) in files {
            if path.eq_ignore_ascii_case(ORDER) {
                // A line that is damaged is a game whose place is not known.
                own.order = String::from_utf8_lossy(bytes).lines().filter_map(|l| u64::from_str_radix(l.trim(), 16).ok()).collect();
            }
            let Some(number) = number_of(path) else { continue };
            match Autosave::read(bytes) {
                Ok(save) => drop(own.all.insert(number, save)),
                Err(why) => {
                    own.damaged.insert(number);
                    notes.push(format!("The game that was kept by itself in {path} is damaged and left out: {why}"));
                }
            }
        }
        (own, notes)
    }

    /// A game was kept just now. `named`: the player's games, and the dates of their files. Those whose place is not known yet were there
    /// before, and so were ours. What is on the disk no more leaves the order.
    pub fn note<'a>(&mut self, kept: &Kept, named: impl IntoIterator<Item = (&'a Kept, Moment)>) -> Vec<FileChange> {
        let content = checksum(kept);
        let ours = self.all.values().map(|s| (s.when, s.counter, checksum(&s.kept)));
        let mut there: Vec<(Moment, u64, u64)> = named.into_iter().map(|(kept, when)| (when, 0, checksum(kept))).chain(ours).collect();
        there.sort_unstable();
        let is_there = |c: &u64| *c != content && there.iter().any(|t| t.2 == *c);
        let known = self.order.iter().copied().filter(is_there);
        let unknown = there.iter().map(|t| t.2).filter(|c| *c != content && !self.order.contains(c));
        let mut order: Vec<u64> = vec![];
        for c in unknown.chain(known).chain([content]) {
            if !order.contains(&c) {
                order.push(c);
            }
        }
        if order == self.order {
            return vec![];
        }
        self.order = order;
        let text: String = self.order.iter().map(|c| format!("{c:016x}\n")).collect();
        vec![FileChange::Write { path: ORDER.into(), bytes: text.into_bytes() }]
    }

    /// The greater the later it was kept. `None` if that is not known.
    pub fn place_of(&self, kept: &Kept) -> Option<usize> {
        let content = checksum(kept);
        self.order.iter().rposition(|c| *c == content)
    }

    pub fn newest(&self) -> Option<&Autosave> {
        self.all.values().max_by_key(|s| s.counter)
    }

    pub fn has_damaged(&self) -> bool {
        !self.damaged.is_empty()
    }

    /// A new game begins. `chance` may be anything that is not the same twice.
    pub fn begin(&mut self, chance: u64) {
        let is_taken = |id: GameId| id == 0 || id == self.game || self.all.values().any(|s| s.game == id);
        self.game = (0..).map(|n: u64| sum(&[chance.to_le_bytes(), n.to_le_bytes()].concat())).find(|id| !is_taken(*id)).expect("there are many numbers");
        self.ties.clear();
    }

    /// The player loads a game that they named. Whether it is one of those here only its content says.
    pub fn loaded(&mut self, kept: &Kept, chance: u64) {
        let content = checksum(kept);
        let same = self.all.values().filter(|s| s.ties.contains(&content)).max_by_key(|s| s.counter);
        if let Some(same) = same {
            (self.game, self.ties) = (same.game, same.ties.clone());
        } else {
            self.begin(chance);
            self.ties = vec![content];
        }
    }

    /// The player goes on with one of these.
    pub fn goes_on(&mut self, save: &Autosave) {
        (self.game, self.ties) = (save.game, save.ties.clone());
    }

    /// The player kept the game that is played under a name. The newest one here learns that, so that loading it later is no other game.
    pub fn named(&mut self, kept: &Kept) -> Vec<FileChange> {
        let content = checksum(kept);
        if self.ties.contains(&content) {
            return vec![];
        }
        self.ties.push(content);
        let much = self.ties.len().saturating_sub(MOST_TIES);
        self.ties.drain(..much);
        let game = self.game;
        let Some((number, newest)) = self.all.iter_mut().filter(|(_, s)| s.game == game).max_by_key(|(_, s)| s.counter) else { return vec![] };
        newest.ties.clone_from(&self.ties);
        vec![FileChange::Write { path: path(*number), bytes: newest.write() }]
    }

    /// Whether anybody said which game is played.
    pub fn has_game(&self) -> bool {
        self.game != 0
    }

    /// Contents under which the player kept the game that is played.
    pub fn is_known_as(save: &Autosave, kept: &Kept) -> bool {
        save.ties.contains(&checksum(kept))
    }

    /// Keeps the game that is played. When its file is safely there, [`Self::tidy`] takes away those that are too many; if it could not be
    /// written, [`Self::take_back`]. So a full disk never costs an older one.
    pub fn keep(&mut self, kept: Kept, name: [u8; Game::NAME], when: Moment) -> FileChange {
        let counter = self.newest().map_or(0, |s| s.counter) + 1;
        let save = Autosave { game: self.game, counter, when, name, ties: self.ties.clone(), kept };
        let number = (1..).find(|n| !self.all.contains_key(n)).expect("there are many numbers");
        let change = FileChange::Write { path: path(number), bytes: save.write() };
        self.damaged.remove(&number);
        self.all.insert(number, save);
        change
    }

    /// The last one was not written.
    pub fn take_back(&mut self) {
        let newest = self.all.iter().max_by_key(|(_, s)| s.counter).map(|(n, _)| *n);
        newest.map(|n| self.all.remove(&n));
    }

    /// Takes away those that are too many: older ones of the game that is played, and all but the newest of every other.
    pub fn tidy(&mut self) -> Vec<FileChange> {
        let mut changes = vec![];
        let mut newest_first: Vec<(u32, GameId, u64)> = self.all.iter().map(|(n, s)| (*n, s.game, s.counter)).collect();
        newest_first.sort_by_key(|(.., counter)| std::cmp::Reverse(*counter));
        let mut seen: BTreeMap<GameId, usize> = BTreeMap::new();
        for (number, game, _) in newest_first {
            let count = seen.entry(game).or_default();
            *count += 1;
            if *count > if game == self.game { OF_THIS_GAME } else { 1 } {
                self.all.remove(&number);
                changes.push(FileChange::Remove { path: path(number) });
            }
        }
        changes
    }

    /// The player deleted a named game. Its own go with it, unless they kept the same game under another name, too: `left` are the
    /// contents of those that are still there. The game that is played stays.
    pub fn deleted<'a>(&mut self, gone: &Kept, left: impl IntoIterator<Item = &'a Kept>) -> Vec<FileChange> {
        let gone = checksum(gone);
        let left: BTreeSet<u64> = left.into_iter().map(checksum).collect();
        let games: BTreeSet<GameId> = self.all.values().filter(|s| s.ties.contains(&gone)).map(|s| s.game).collect();
        let is_kept = |game: GameId| self.all.values().any(|s| s.game == game && s.ties.iter().any(|t| left.contains(t)));
        let numbers: Vec<u32> = self.all.iter().filter(|(_, s)| games.contains(&s.game) && !is_kept(s.game)).map(|(n, _)| *n).collect();
        numbers.iter().for_each(|n| drop(self.all.remove(n)));
        numbers.into_iter().map(|n| FileChange::Remove { path: path(n) }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAME: [u8; Game::NAME] = *b"AAA 02.0\0xy";

    fn kept(n: u8) -> Kept {
        Kept { whole: Some(vec![n; 134]), levels: vec![(b"trail".to_vec(), vec![n]), (b"MapMonde".to_vec(), vec![])] }
    }

    fn at(minute: u8) -> Moment {
        Moment { year: 2026, month: 12, day: 26, hour: 21, minute, second: 5 }
    }

    /// A disk that does what it is told.
    #[derive(Default)]
    struct Files(BTreeMap<String, Vec<u8>>);

    impl Files {
        fn keep(&mut self, own: &mut Autosaves, n: u8) {
            self.carry_out(vec![own.keep(kept(n), NAME, at(n))]);
            self.carry_out(own.tidy());
        }

        fn carry_out(&mut self, changes: Vec<FileChange>) {
            for change in changes {
                match change {
                    FileChange::Write { path, bytes } => drop(self.0.insert(path, bytes)),
                    FileChange::Remove { path } => assert!(self.0.remove(&path).is_some(), "there is no {path}"),
                    FileChange::Folder { path } => panic!("{path}"),
                }
            }
        }

        fn read(&self) -> (Autosaves, Vec<String>) {
            Autosaves::read(self.0.iter().map(|(p, b)| (p.as_str(), b.as_slice())))
        }

        fn contents(&self) -> Vec<u8> {
            let mut all: Vec<_> = self.read().0.all.into_values().map(|s| (s.counter, s.kept.whole.unwrap()[0])).collect();
            all.sort_unstable();
            all.into_iter().map(|(_, n)| n).collect()
        }
    }

    #[test]
    fn it_comes_back_and_no_damage_goes_unseen() {
        let save = Autosave { game: 7, counter: 12, when: at(3), name: NAME, ties: vec![1, u64::MAX], kept: kept(9) };
        let bytes = save.write();
        assert_eq!(Autosave::read(&bytes), Ok(save.clone()));
        let nothing = Autosave { ties: vec![], kept: Kept::default(), ..save };
        assert_eq!(Autosave::read(&nothing.write()), Ok(nothing));
        for at in 0..bytes.len() {
            assert!(Autosave::read(&bytes[..at]).is_err(), "cut off at {at}");
            let mut other = bytes.clone();
            other[at] ^= 1;
            assert!(Autosave::read(&other).is_err(), "changed at {at}");
        }
    }

    #[test]
    fn three_of_this_game_and_one_of_every_other() {
        let mut files = Files::default();
        let (mut own, _) = files.read();
        own.begin(1);
        (1..=5).for_each(|n| files.keep(&mut own, n));
        assert_eq!(files.contents(), [3, 4, 5]);
        own.begin(1);
        files.keep(&mut own, 6);
        assert_eq!(files.contents(), [5, 6], "the same letters are not the same game");
        (7..=9).for_each(|n| files.keep(&mut own, n));
        assert_eq!(files.contents(), [5, 7, 8, 9]);
        assert_eq!(files.read().0.newest().unwrap().kept, kept(9));
    }

    #[test]
    fn one_that_cannot_be_written_costs_no_older_one() {
        let mut files = Files::default();
        let (mut own, _) = files.read();
        own.begin(1);
        (1..=3).for_each(|n| files.keep(&mut own, n));
        for n in 4..=9 {
            let _lost = own.keep(kept(n), NAME, at(n));
            own.take_back();
        }
        assert_eq!((files.contents(), own.newest().unwrap().kept.clone()), (vec![1, 2, 3], kept(3)));
        files.keep(&mut own, 10);
        assert_eq!(files.contents(), [2, 3, 10]);
    }

    #[test]
    fn the_newest_goes_by_its_counter_when_the_clock_jumps_back() {
        let mut files = Files::default();
        let (mut own, _) = files.read();
        own.begin(1);
        files.carry_out(vec![own.keep(kept(1), NAME, at(50))]);
        files.carry_out(vec![own.keep(kept(2), NAME, at(10))]);
        assert_eq!(files.read().0.newest().unwrap().kept, kept(2));
    }

    #[test]
    fn a_damaged_one_is_told_and_the_one_before_counts() {
        let mut files = Files::default();
        let (mut own, _) = files.read();
        own.begin(1);
        (1..=3).for_each(|n| files.keep(&mut own, n));
        files.0.get_mut("Data/Autosave/3.sav").unwrap()[40] ^= 1;
        let (mut own, notes) = files.read();
        assert!(notes.len() == 1 && notes[0].contains("3.sav") && own.has_damaged(), "{notes:?}");
        let newest = own.newest().unwrap().clone();
        assert_eq!(newest.kept, kept(2));
        own.goes_on(&newest);
        files.keep(&mut own, 4);
        assert_eq!((files.contents(), files.read().1.len()), (vec![1, 2, 4], 0), "it takes the damaged one's place");
        files.0.values_mut().for_each(|b| b.truncate(30));
        let (own, notes) = files.read();
        assert_eq!((own.newest(), notes.len()), (None, 3));
    }

    #[test]
    fn a_named_game_is_known_by_its_content() {
        let mut files = Files::default();
        let (mut own, _) = files.read();
        own.begin(1);
        files.keep(&mut own, 1);
        files.carry_out(own.named(&kept(1)));
        let first = own.game;
        assert_eq!(own.named(&kept(1)), [], "that is known");
        let (mut own, _) = files.read();
        own.loaded(&kept(1), 2);
        assert_eq!(own.game, first);
        own.loaded(&kept(8), 2);
        assert_ne!(own.game, first, "it was never kept here");
        files.keep(&mut own, 9);
        assert_eq!(files.contents(), [1, 9]);
    }

    #[test]
    fn a_deleted_game_takes_its_own_along_and_no_others() {
        let mut files = Files::default();
        let (mut own, _) = files.read();
        for n in [1, 2] {
            own.begin(n);
            files.keep(&mut own, n as u8);
            files.carry_out(own.named(&kept(n as u8)));
        }
        files.carry_out(own.named(&kept(3)));
        assert_eq!(own.deleted(&kept(9), []), [], "nobody knows that one");
        assert_eq!(own.deleted(&kept(2), [&kept(3)]), [], "the same game has another name, too");
        files.carry_out(own.deleted(&kept(2), [&kept(1)]));
        assert_eq!(files.contents(), [1]);
    }
}
