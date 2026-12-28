//! When a game is kept by itself, and which one CONTINUE goes on with. See [`crate::autosaves`] for the files.
//!
//! A level is over when the player is back on the map. Then a nephew may still bring clothes, and for a few seconds the marks of what was
//! reached come and go. So it waits until nothing has changed for a while, and keeps the game if more was reached than when it was kept or loaded
//! last. Kept there it is the same, byte by byte, as if the player had walked into the house first. The world is only read.

use crate::autosaves::{Autosave, Autosaves};
use duck_seam::FileChange;
use osp_engine::session::{Deed, Game, Kept, Moment, Session};
use osp_engine::world::World;

/// Milliseconds without a change. The longest gap in what the nephew does is 3.4 seconds.
const QUIET: u32 = 5000;
/// Marks of what was reached, counted from 1: a nephew is about to bring clothes, one for each of the four levels of a world. The original
/// never keeps a game with one of them.
const NEPHEW_WAITS: std::ops::RangeInclusive<usize> = 1005..=1008;
/// While he does it this one is gone. In the first world it is not there at all for a long time.
const NOBODY_ACTS: usize = 1001;
/// By then the disk has said whether it took the file.
const ANSWERED: u32 = 1000;

/// What the player reads in a corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    Saved,
    /// The newest one was damaged: this is one before it.
    Older,
}

impl Sign {
    fn milliseconds(self) -> u32 {
        match self {
            Self::Saved => 1000,
            Self::Older => 4000,
        }
    }
}

pub enum Continues {
    Own(Autosave),
    /// By its number in the list of the menu.
    Named(i32),
}

/// A game that was asked to be written.
struct Asked {
    left: u32,
    /// `known` before that.
    before: Kept,
}

pub struct OwnSaves {
    saves: Autosaves,
    /// What was reached when the game was kept or loaded last.
    known: Kept,
    /// The game has just begun. It has some marks from the start, and those are nothing that was reached.
    is_new: bool,
    /// What was reached a step ago, on the map, and for how long it has been that.
    last: Vec<u8>,
    quiet: u32,
    /// [`NOBODY_ACTS`] was there since the player came to the map.
    knows_rest: bool,
    asked: Option<Asked>,
    sign: Option<(Sign, u32)>,
}

/// What the original would write if the player saved now.
fn kept_now(world: &World, whole: Vec<u8>) -> Kept {
    let mut kept = world.session.underway.clone();
    kept.whole = Some(whole);
    kept.note_level(&world.session.level, world.switched_off());
    kept
}

fn has_mark(whole: &[u8], n: usize) -> bool {
    whole.get((n - 1) / 8).is_some_and(|byte| byte >> ((n - 1) % 8) & 1 != 0)
}

/// Something was reached since then: a mark that was not there, or more stars than there were. Whoever loses all tries loses stars, too, and
/// that is nothing to keep.
fn is_more(now: &[u8], then: &[u8]) -> bool {
    /// They are the last two bytes, the lower one first. What stands before them are marks.
    const STARS: usize = 2;
    let split = |bytes: &[u8]| {
        let (marks, stars) = bytes.split_at(bytes.len().saturating_sub(STARS));
        (marks.to_vec(), stars.iter().rev().fold(0, |all, b| all << 8 | u32::from(*b)))
    };
    let ((new, stars), (old, stars_then)) = (split(now), split(then));
    let has_new = new.iter().enumerate().any(|(i, marks)| marks & !old.get(i).copied().unwrap_or(0) != 0);
    has_new || stars > stars_then
}

/// Not the same twice, and the same again when a play is repeated.
fn chance(now: Moment) -> u64 {
    let Moment { year, month, day, hour, minute, second } = now;
    [month, day, hour, minute, second].iter().fold(u64::from(year), |all, n| all << 8 | u64::from(*n))
}

fn name_of(session: &Session) -> [u8; Game::NAME] {
    let played = (session.game as usize).checked_sub(1).and_then(|i| session.games.get(i));
    played.map_or_else(
        || {
            let mut name = [0; Game::NAME];
            name.iter_mut().zip(session.letters.iter().take(Game::LETTERS)).for_each(|(n, l)| *n = *l);
            name
        },
        |game| game.name,
    )
}

/// Those with something in them, and the dates of their files.
fn named_games(session: &Session) -> impl Iterator<Item = (&Kept, Moment)> {
    session.games.iter().filter_map(|g| Some((g.kept.as_ref().filter(|k| !k.is_empty())?, g.when)))
}

impl OwnSaves {
    /// `files` as in [`Autosaves::read`]. Also gives what the log should say.
    pub fn read<'a>(files: impl IntoIterator<Item = (&'a str, &'a [u8])>) -> (Self, Vec<String>) {
        let (saves, notes) = Autosaves::read(files);
        (Self { saves, known: Kept::default(), is_new: false, last: vec![], quiet: 0, knows_rest: false, asked: None, sign: None }, notes)
    }

    /// Before each step, wherever the player is.
    pub fn time_passes(&mut self, milliseconds: u32, can_write: bool) -> Vec<FileChange> {
        self.sign = self.sign.and_then(|(sign, left)| Some((sign, left.checked_sub(milliseconds)?)));
        let Some(asked) = &mut self.asked else { return vec![] };
        if !can_write {
            // The host has told the player. When the disk takes files again it is tried again.
            self.known = std::mem::take(&mut asked.before);
            self.asked = None;
            self.saves.take_back();
            return vec![];
        }
        asked.left = asked.left.saturating_sub(milliseconds);
        if asked.left > 0 {
            return vec![];
        }
        self.asked = None;
        self.show(Sign::Saved);
        self.saves.tidy()
    }

    fn show(&mut self, sign: Sign) {
        self.sign = Some((sign, sign.milliseconds()));
    }

    pub fn sign(&self) -> Option<Sign> {
        self.sign.map(|(sign, _)| sign)
    }

    /// After a step in the menu: which game is played now.
    pub fn hear(&mut self, deeds: Vec<Deed>, session: &Session) -> Vec<FileChange> {
        let mut changes = vec![];
        for deed in deeds {
            match deed {
                Deed::Began => {
                    self.saves.begin(chance(session.clock));
                    (self.known, self.is_new) = (Kept::default(), true);
                }
                Deed::Kept(kept) => {
                    changes.extend(self.saves.note(&kept, named_games(session)));
                    if self.saves.has_game() {
                        changes.extend(self.saves.named(&kept));
                    } else {
                        self.saves.loaded(&kept, chance(session.clock));
                    }
                    (self.known, self.is_new) = (kept, false);
                }
                Deed::Loaded(kept) => {
                    self.saves.loaded(&kept, chance(session.clock));
                    (self.known, self.is_new) = (kept, false);
                }
                Deed::Deleted(kept) => changes.extend(self.saves.deleted(&kept, session.games.iter().filter_map(|g| g.kept.as_ref()))),
            }
        }
        changes
    }

    /// A level has just begun, or the map.
    pub fn arrives(&mut self, is_map: bool) {
        self.is_new &= is_map;
        (self.quiet, self.knows_rest) = (0, false);
        self.last.clear();
    }

    /// After a step on the map. `leaves`: it was the last one there. While a nephew acts then, the next quiet moment on the map does it.
    pub fn watch(&mut self, world: &World, milliseconds: u32, leaves: bool) -> Vec<FileChange> {
        let now = world.progress();
        self.knows_rest |= has_mark(&now, NOBODY_ACTS);
        let nephew_acts = self.nephew_acts(&now);
        self.quiet = if now == self.last { self.quiet.saturating_add(milliseconds) } else { 0 };
        let is_time = self.quiet >= QUIET || leaves && !nephew_acts;
        self.last.clone_from(&now);
        if self.is_new && (is_time || leaves) {
            (self.known.whole, self.is_new) = (Some(now), false);
            return vec![];
        }
        if !is_time || !world.session.can_write || self.asked.is_some() {
            return vec![];
        }
        if !is_more(&now, self.known.whole.as_deref().unwrap_or_default()) {
            return vec![];
        }
        let kept = kept_now(world, now);
        self.keep(kept, &world.session)
    }

    /// He brings clothes just now, or is about to: `now` is what was reached.
    fn nephew_acts(&self, now: &[u8]) -> bool {
        self.knows_rest && !has_mark(now, NOBODY_ACTS) || NEPHEW_WAITS.into_iter().any(|n| has_mark(now, n))
    }

    /// The map can be left without losing anything: nothing is half done there.
    pub fn is_settled(&self, world: &World) -> bool {
        !self.nephew_acts(&world.progress())
    }

    /// Something on the map is not kept yet.
    pub fn is_behind(&self, world: &World) -> bool {
        self.asked.is_none() && is_more(&world.progress(), self.known.whole.as_deref().unwrap_or_default())
    }

    /// What the player brings from the level before is not kept yet.
    pub fn is_behind_of(&self, session: &Session) -> bool {
        session.underway.whole.as_ref().is_some_and(|now| self.asked.is_none() && is_more(now, self.known.whole.as_deref().unwrap_or_default()))
    }

    /// In the credits: after the last boss the player has all that the map would find, and may well not wait for that.
    pub fn keep_brought(&mut self, session: &Session) -> Vec<FileChange> {
        if !session.can_write || !self.is_behind_of(session) {
            return vec![];
        }
        self.keep(session.underway.clone(), session)
    }

    fn keep(&mut self, kept: Kept, session: &Session) -> Vec<FileChange> {
        if !self.saves.has_game() {
            self.saves.begin(chance(session.clock));
        }
        let before = std::mem::replace(&mut self.known, kept.clone());
        self.asked = Some(Asked { left: ANSWERED, before });
        let order = self.saves.note(&kept, named_games(session));
        std::iter::once(self.saves.keep(kept, name_of(session), session.clock)).chain(order).collect()
    }

    /// The newest of all games, ours and those that the player named. Those whose place is known go by that, the others by their dates. A game that
    /// has only begun is none.
    pub fn newest(&self, session: &Session) -> Option<Continues> {
        // Ours first: of two at the same time a named one is the later one only if its place says it.
        let own = self.saves.newest().map(|own| (&own.kept, own.when, 0));
        let games = session.games.iter().zip(1..).filter_map(|(g, number)| Some((g.kept.as_ref().filter(|k| !k.is_empty())?, g.when, number)));
        let all: Vec<(&Kept, Moment, i32)> = own.into_iter().chain(games).collect();
        let known = all.iter().filter_map(|g| Some((self.saves.place_of(g.0)?, g))).max_by_key(|(place, g)| (*place, g.2)).map(|(_, g)| g);
        // Of equal dates the first one.
        let others = all.iter().filter(|g| self.saves.place_of(g.0).is_none()).rev().max_by_key(|g| g.1);
        let newest = match (known, others) {
            (Some(known), Some(other)) if other.1 > known.1 => other,
            (Some(known), _) => known,
            (None, other) => other?,
        };
        match newest.2 {
            0 => self.saves.newest().cloned().map(Continues::Own),
            number => Some(Continues::Named(number)),
        }
    }

    /// Which one CONTINUE takes and why, for the log.
    pub fn why(&self, session: &Session) -> Option<String> {
        let (which, kept) = match self.newest(session)? {
            Continues::Own(save) => (format!("the one kept by itself with counter {}", save.counter), save.kept),
            Continues::Named(number) => {
                let game = session.games.get(number as usize - 1)?;
                let letters = String::from_utf8_lossy(&game.name[..Game::LETTERS]);
                (format!("the named one {} in Slot{}", letters.trim_end_matches('\0'), game.folder), game.kept.clone()?)
            }
        };
        let why = self.saves.place_of(&kept).map_or("by the dates of the files".into(), |place| format!("by the order, place {}", place + 1));
        Some(format!("CONTINUE: {which}, {why}"))
    }

    /// Goes on with one of ours: puts into the session what [`Session::load_game`] does for a named one.
    pub fn go_on_with(&mut self, save: Autosave, session: &mut Session) {
        self.saves.goes_on(&save);
        let played = session.games.iter().position(|g| g.kept.as_ref().is_some_and(|k| Autosaves::is_known_as(&save, k)));
        session.game = played.map_or(0, |i| i as u32 + 1);
        session.letters = save.name[..Game::LETTERS].iter().copied().take_while(|l| *l != 0).collect();
        self.known.clone_from(&save.kept);
        self.is_new = false;
        session.underway = save.kept;
        if self.saves.has_damaged() {
            self.show(Sign::Older);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(whole: u8, levels: &[(&str, u8)]) -> Kept {
        Kept { whole: Some(vec![0, whole]), levels: levels.iter().map(|(n, b)| (n.as_bytes().to_vec(), vec![*b])).collect() }
    }

    #[test]
    fn only_what_was_reached_counts() {
        assert!(!is_more(&[0, 0, 0, 0], &[]) && is_more(&[1, 0, 0, 0], &[]));
        let then = [0b101, 0b10, 5, 1];
        assert!(!is_more(&then, &then));
        assert!(is_more(&[0b111, 0b10, 5, 1], &then), "a new mark");
        assert!(!is_more(&[0b100, 0b10, 5, 1], &then), "one that is gone");
        assert!(is_more(&[0b101, 0b10, 0, 2], &then), "more stars");
        assert!(!is_more(&[0b101, 0b10, 255, 0], &then), "fewer stars");
        assert!(is_more(&[0b1101, 0b10, 0, 0], &then), "a level that was won and cost stars");
    }

    #[test]
    fn a_play_that_is_repeated_makes_the_same_numbers() {
        let at = |second| Moment { year: 2026, month: 12, day: 27, hour: 3, minute: 1, second };
        assert_eq!(chance(at(5)), chance(at(5)));
        assert_ne!(chance(at(5)), chance(at(6)));
    }

    #[test]
    fn the_newest_is_ours_or_a_named_one() {
        let at = |minute| Moment { year: 2026, month: 12, day: 27, hour: 3, minute, second: 0 };
        let named = |minute, kept| osp_engine::session::Game { when: at(minute), kept, ..Default::default() };
        let mut own = OwnSaves::read([]).0;
        let mut session = Session::default();
        assert!(own.newest(&session).is_none());
        session.games = vec![named(9, Some(Kept::default())), named(3, Some(kept(1, &[]))), named(5, Some(kept(2, &[]))), named(8, None)];
        assert!(matches!(own.newest(&session), Some(Continues::Named(3))), "a game without anything in it is not gone on with");
        own.saves.begin(1);
        own.saves.keep(kept(4, &[]), [0; Game::NAME], at(4));
        assert!(matches!(own.newest(&session), Some(Continues::Named(3))));
        own.saves.keep(kept(5, &[]), [0; Game::NAME], at(5));
        assert!(matches!(own.newest(&session), Some(Continues::Own(_))), "at the same time ours is the later one");
    }

    /// Games are kept in this order: 1 and 2 by name before there was an order, 5 by itself, 6 by name, all within a second.
    #[test]
    fn copies_with_other_dates_change_nothing() {
        let at = |minute| Moment { year: 2026, month: 12, day: 27, hour: 3, minute, second: 0 };
        let named = |minute, whole| osp_engine::session::Game { when: at(minute), kept: Some(kept(whole, &[])), ..Default::default() };
        let mut files = std::collections::BTreeMap::new();
        let mut carry_out = |changes: Vec<FileChange>| {
            for change in changes {
                let FileChange::Write { path, bytes } = change else { panic!("{change:?}") };
                files.insert(path, bytes);
            }
            files.clone()
        };
        let again = |files: &std::collections::BTreeMap<String, Vec<u8>>| OwnSaves::read(files.iter().map(|(p, b)| (p.as_str(), b.as_slice()))).0;
        let mut session = Session { games: vec![named(1, 1), named(2, 2)], clock: at(5), ..Session::default() };
        let mut own = OwnSaves::read([]).0;
        assert!(matches!(own.newest(&session), Some(Continues::Named(2))), "only the dates are known");
        assert_eq!(own.why(&session).as_deref(), Some("CONTINUE: the named one  in Slot0, by the dates of the files"));
        own.saves.begin(1);
        let first = carry_out(own.keep(kept(5, &[]), &session));
        // The same dates, later ones, and turned round.
        for dates in [[5, 5, 5], [50, 50, 50], [50, 40, 30], [1, 2, 3], [3, 2, 1]] {
            let copied = |session: &Session| {
                let mut session = session.clone();
                session.games.iter_mut().zip(dates).for_each(|(g, minute)| g.when = at(minute));
                session
            };
            assert!(matches!(again(&first).newest(&copied(&session)), Some(Continues::Own(_))), "{dates:?}");
            let mut then = session.clone();
            then.games.push(named(5, 6));
            let mut own = again(&first);
            let second = carry_out(own.hear(vec![Deed::Kept(kept(6, &[]))], &then));
            assert!(matches!(again(&second).newest(&copied(&then)), Some(Continues::Named(3))), "{dates:?}");
            // An old one that is kept once more is the newest.
            let third = carry_out(own.hear(vec![Deed::Kept(kept(1, &[]))], &then));
            assert!(matches!(again(&third).newest(&copied(&then)), Some(Continues::Named(1))), "{dates:?}");
            carry_out(first.iter().map(|(path, bytes)| FileChange::Write { path: path.clone(), bytes: bytes.clone() }).collect());
        }
        // One that comes from elsewhere has only its date.
        session.games = vec![named(4, 9)];
        assert!(matches!(own.newest(&session), Some(Continues::Own(_))));
        session.games = vec![named(7, 9)];
        assert!(matches!(own.newest(&session), Some(Continues::Named(1))));
    }

    /// A game that was named once and never touched again stays the oldest, however many come after it, and one of ours from before there was an
    /// order is older than what is named now.
    #[test]
    fn nothing_is_forgotten_that_is_still_there() {
        let at = |minute| Moment { year: 2026, month: 12, day: 27, hour: 3, minute, second: 0 };
        let named = |minute, whole| osp_engine::session::Game { when: at(minute), kept: Some(kept(whole, &[])), ..Default::default() };
        let mut own = OwnSaves::read([]).0;
        own.saves.begin(1);
        own.saves.keep(kept(200, &[]), [0; Game::NAME], at(3));
        let mut session = Session { games: vec![named(1, 1), named(4, 2)], clock: at(5), ..Session::default() };
        own.hear(vec![Deed::Kept(kept(2, &[]))], &session);
        session.games.iter_mut().for_each(|g| g.when = at(0));
        assert!(matches!(own.newest(&session), Some(Continues::Named(2))), "ours is of minute 3, and known to be older");
        for n in 10..110 {
            own.keep(kept(n, &[]), &session);
            own.saves.tidy();
        }
        session.games[0].when = at(59);
        assert!(matches!(own.newest(&session), Some(Continues::Own(_))));
        let order = own.saves.note(&kept(150, &[]), named_games(&session));
        let [FileChange::Write { bytes, .. }] = &order[..] else { panic!("{order:?}") };
        assert_eq!(bytes.iter().filter(|b| **b == b'\n').count(), 2 + 3 + 1, "both named ones, three of ours, and the new one");
    }

    #[test]
    fn a_damaged_order_is_only_no_help() {
        let files = [("Data/Autosave/order.txt", &b"\xff\xfe nonsense\n00000000000000zz\n"[..])];
        let (own, notes) = OwnSaves::read(files);
        assert!(notes.is_empty() && own.newest(&Session::default()).is_none());
    }
}
