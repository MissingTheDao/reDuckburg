//! Buttons and keys that the player assigns.
//!
//! A [`Table`] says what each part of a device does. Several parts can do the same; the first of them is the one that prompts show. Whatever the
//! player chooses, everything can still be done afterwards: a part that is taken away from something gets the old part in exchange.
//!
//! A [`Listener`] waits for the press that the player answers with.

/// `P`: a button of a pad, or a key. `A`: what it does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table<P, A> {
    usual: Vec<(P, A)>,
    now: Vec<(P, A)>,
}

/// Why a written table does not count.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mistake {
    /// A word that is no `part:what it does`, or names something unknown.
    Word(String),
    /// Nothing does this, or a part does two things.
    Incomplete,
}

/// Written for a table that the player has not changed.
pub const USUAL: &str = "usual";

impl<P: Copy + Eq, A: Copy + Eq> Table<P, A> {
    pub fn new(usual: &[(P, A)]) -> Self {
        Self { usual: usual.to_vec(), now: usual.to_vec() }
    }

    pub fn rows(&self) -> &[(P, A)] {
        &self.now
    }

    pub fn does(&self, part: P) -> Option<A> {
        self.now.iter().find(|r| r.0 == part).map(|r| r.1)
    }

    /// The part to show for it.
    pub fn first(&self, what: A) -> Option<P> {
        self.now.iter().find(|r| r.1 == what).map(|r| r.0)
    }

    pub fn is_usual(&self) -> bool {
        self.now == self.usual
    }

    pub fn reset(&mut self) {
        self.now.clone_from(&self.usual);
    }

    /// From now on `part` does `what`, before all others that do.
    ///
    /// If it did something else before that nothing else does, that gets the part which was first here. Else that part stays beside the new one if it is
    /// a usual one for this, and is free if the player had chosen it.
    pub fn give(&mut self, part: P, what: A) {
        let (did, first) = (self.does(part), self.first(what));
        self.now.retain(|r| r.0 != part);
        let is_left_without = did.filter(|d| *d != what && self.first(*d).is_none());
        if let Some(first) = first.filter(|f| *f != part) {
            match is_left_without {
                Some(other) => self.now.iter_mut().filter(|r| r.0 == first).for_each(|r| r.1 = other),
                None if !self.usual.contains(&(first, what)) => self.now.retain(|r| r.0 != first),
                None => {}
            }
        }
        self.now.insert(0, (part, what));
    }

    /// One line for a file.
    pub fn write(&self, part: impl Fn(P) -> String, what: impl Fn(A) -> &'static str) -> String {
        if self.is_usual() {
            return USUAL.into();
        }
        self.now.iter().map(|r| format!("{}:{}", part(r.0), what(r.1))).collect::<Vec<_>>().join(" ")
    }

    /// Takes over what [`Self::write`] wrote. With a mistake in it nothing changes.
    pub fn read(&mut self, text: &str, part: impl Fn(&str) -> Option<P>, what: impl Fn(&str) -> Option<A>) -> Result<(), Mistake> {
        if text == USUAL {
            self.reset();
            return Ok(());
        }
        let mut rows: Vec<(P, A)> = vec![];
        for word in text.split_whitespace() {
            let row = word.split_once(':').and_then(|(p, a)| Some((part(p)?, what(a)?)));
            let row = row.ok_or_else(|| Mistake::Word(word.into()))?;
            if rows.iter().any(|r| r.0 == row.0) {
                return Err(Mistake::Incomplete);
            }
            rows.push(row);
        }
        if !self.usual.iter().all(|u| rows.iter().any(|r| r.1 == u.1)) {
            return Err(Mistake::Incomplete);
        }
        self.now = rows;
        Ok(())
    }
}

/// What came of a step in which somebody listens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard<P> {
    /// The player is still to press something, or to let go of it.
    Nothing,
    /// This one it is. The next steps still belong to the listener, until everything is let go of: the press shall do nothing else.
    Press(P),
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// What opened the question is still held.
    Before,
    Asks,
    After,
}

#[derive(Clone, Copy, Debug)]
pub struct Listener {
    phase: Phase,
    left: u32,
}

impl Listener {
    /// Gives up after so many steps without a press.
    pub fn new(steps: u32) -> Self {
        Self { phase: Phase::Before, left: steps }
    }

    /// Whether the question is still open.
    pub fn asks(&self) -> bool {
        self.phase != Phase::After
    }

    /// Once in each step. `down`: everything that is held and can be chosen. `is_any_down`: also what cannot be. `gives_up`: the player does not want to.
    pub fn step<P: Copy>(&mut self, down: &[P], is_any_down: bool, gives_up: bool) -> Heard<P> {
        self.left = self.left.saturating_sub(1);
        match self.phase {
            Phase::After if !is_any_down => return Heard::Done,
            Phase::After => {}
            _ if gives_up || self.left == 0 => self.phase = Phase::After,
            Phase::Before if !is_any_down => self.phase = Phase::Asks,
            Phase::Asks if !down.is_empty() => {
                self.phase = Phase::After;
                return Heard::Press(down[0]);
            }
            _ => {}
        }
        Heard::Nothing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Letters are parts, numbers what they do.
    const PLAIN: [(char, u8); 5] = [('a', 1), ('b', 2), ('c', 2), ('d', 3), ('e', 4)];

    fn table() -> Table<char, u8> {
        Table::new(&PLAIN)
    }

    #[test]
    fn two_change_places_so_that_nothing_is_lost() {
        let mut t = table();
        t.give('d', 1);
        assert_eq!((t.first(1), t.first(3)), (Some('d'), Some('a')));
        t.give('a', 1);
        assert_eq!((t.first(1), t.first(3)), (Some('a'), Some('d')));
    }

    #[test]
    fn whatever_is_pressed_everything_can_still_be_done() {
        let mut t = table();
        let mut chance = 7u32;
        for _ in 0..2000 {
            chance = chance.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let part = char::from(b'a' + (chance >> 16) as u8 % 9);
            let what = 1 + (chance >> 24) as u8 % 4;
            t.give(part, what);
            assert_eq!(t.first(what), Some(part));
            assert!((1..=4).all(|w| t.first(w).is_some()), "{t:?}");
            assert!(t.rows().iter().enumerate().all(|(i, r)| t.rows()[..i].iter().all(|q| q.0 != r.0)), "{t:?}");
        }
        t.reset();
        assert!(t.is_usual());
    }

    #[test]
    fn a_free_part_joins_the_usual_ones_and_replaces_a_chosen_one() {
        let mut t = table();
        t.give('w', 1);
        assert_eq!((t.does('w'), t.does('a')), (Some(1), Some(1)), "the usual one still works");
        t.give('x', 1);
        assert_eq!((t.does('x'), t.does('w'), t.does('a')), (Some(1), None, Some(1)));
        t.give('b', 1);
        assert_eq!((t.first(2), t.does('a')), (Some('c'), Some(1)), "one of two can go without an exchange");
    }

    #[test]
    fn it_comes_back_from_a_file() {
        let (part, what) = (|c: char| c.to_string(), |n: u8| ["one", "two", "three", "four"][usize::from(n - 1)]);
        let (read_part, read_what) = (|s: &str| s.chars().next(), |s: &str| [("one", 1), ("two", 2), ("three", 3), ("four", 4)].iter().find(|w| w.0 == s).map(|w| w.1));
        let mut t = table();
        assert_eq!(t.write(part, what), USUAL);
        t.give('w', 3);
        let written = t.write(part, what);
        assert_eq!(written, "w:three a:one b:two c:two d:three e:four");
        let mut again = table();
        again.read(&written, read_part, read_what).unwrap();
        assert_eq!(again, t);
        assert_eq!(again.read("a:one b:five", read_part, read_what), Err(Mistake::Word("b:five".into())));
        assert_eq!(again.read("a:one b:two", read_part, read_what), Err(Mistake::Incomplete));
        assert_eq!(again.read("a:one a:two d:three e:four", read_part, read_what), Err(Mistake::Incomplete));
        assert_eq!(again, t, "a mistake changes nothing");
        again.read(USUAL, read_part, read_what).unwrap();
        assert!(again.is_usual());
    }

    #[test]
    fn a_listener_waits_for_a_new_press_and_until_it_is_let_go_of() {
        let mut l = Listener::new(100);
        assert_eq!(l.step(&['a'], true, false), Heard::Nothing, "this opened the question");
        assert_eq!(l.step::<char>(&[], false, false), Heard::Nothing);
        assert_eq!(l.step(&['b'], true, false), Heard::Press('b'));
        assert!(!l.asks());
        assert_eq!(l.step(&['b'], true, false), Heard::Nothing);
        assert_eq!(l.step::<char>(&[], false, false), Heard::Done);
    }

    #[test]
    fn a_listener_gives_up() {
        let mut l = Listener::new(100);
        assert_eq!(l.step::<char>(&[], true, true), Heard::Nothing);
        assert_eq!(l.step::<char>(&[], false, false), Heard::Done);
        let mut l = Listener::new(3);
        let heard: Vec<_> = (0..4).map(|_| l.step::<char>(&[], false, false)).collect();
        assert_eq!(heard, [Heard::Nothing, Heard::Nothing, Heard::Nothing, Heard::Done]);
    }
}
