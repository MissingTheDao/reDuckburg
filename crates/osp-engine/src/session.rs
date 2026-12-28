//! What outlives a level: where the player goes next, the settings, and the games that are kept.
//!
//! Scripts read and change it. Whoever runs the engine carries out the wishes in it, and keeps it between two levels.

use crate::math::mul;

#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    /// The level is left when this step is over.
    pub departure: Option<Departure>,
    /// The player wants to leave the program.
    pub ends_program: bool,
    /// Name of the level that is played, for what is kept of it. Whoever loads the level sets it.
    pub level: Vec<u8>,
    /// Two numbers that a level leaves for the next one, such as where the player comes from.
    pub notes: [u8; 2],
    pub screen: Screen,
    /// Number of the language that texts and speech are in.
    pub language: u8,
    /// A script has set it, maybe to the one that it was, since somebody last took this away.
    pub language_was_set: bool,
    /// From 0 to 1, 0.5 is as the pictures are.
    pub brightness: f32,
    /// The last one that was played comes first. Scripts count them from 1.
    pub games: Vec<Game>,
    /// What was reached in the game that is played, as the next level finds it.
    pub underway: Kept,
    /// The first one in `games` is new: what is said of a number is said of it.
    pub is_first_new: bool,
    /// Scripts began a game, and what they knew is forgotten when the level is left.
    pub begins_anew: bool,
    /// The game that is played was read from what was kept, since the program started.
    pub was_loaded: bool,
    /// Games can be kept: the disk takes them.
    pub can_write: bool,
    /// What the player's clock says, for the games that are kept.
    pub clock: Moment,
    /// Number of the game that is played, 0 for none.
    pub game: u32,
    /// The player's letters, for the next game that is kept.
    pub letters: Vec<u8>,
    /// What became of games, in this order, until somebody takes it from here.
    pub deeds: Vec<Deed>,
}

/// Something that the player did with a game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Deed {
    Began,
    /// Under a name.
    Kept(Kept),
    Loaded(Kept),
    Deleted(Kept),
}

impl Default for Session {
    fn default() -> Self {
        Self {
            departure: None,
            ends_program: false,
            level: vec![],
            notes: [0; 2],
            screen: Screen::default(),
            language: 0,
            language_was_set: false,
            brightness: 0.5,
            games: vec![],
            underway: Kept::default(),
            is_first_new: false,
            begins_anew: false,
            was_loaded: false,
            can_write: true,
            clock: Moment::default(),
            game: 0,
            letters: vec![],
            deeds: vec![],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Departure {
    pub to: Destination,
    /// What was reached goes along. Without, the next level begins with what a kept game brought.
    pub keeps_progress: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Destination {
    /// Its name; capitals and small letters are the same.
    Level(Vec<u8>),
    /// The game is over: a video, and then the map.
    TheEnd,
}

impl Destination {
    pub fn from_name(name: &[u8]) -> Self {
        // What scripts say instead of a level.
        if name.eq_ignore_ascii_case(b"gameover") {
            Self::TheEnd
        } else {
            Self::Level(name.to_vec())
        }
    }
}

/// The sizes that the picture can have.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Screen {
    /// All that the display can do: width and height.
    pub sizes: Vec<[u32; 2]>,
    /// The three that the menu offers, by their place in `sizes`.
    pub offered: [Option<usize>; 3],
    pub current: usize,
    /// One of `offered` that the player wants instead.
    pub wanted: Option<usize>,
    /// The three lines mean something of the host's own: none of them is ever the present size, and each can be taken again and again.
    pub ours: bool,
}

impl Screen {
    /// Which of the offered ones it is now; their number if it is another one.
    pub fn choice(&self) -> usize {
        if self.ours {
            return self.offered.len();
        }
        self.offered.iter().position(|o| *o == Some(self.current)).unwrap_or(self.offered.len())
    }

    /// Asks for one of the offered ones, unless it is that already or a wish is still open.
    pub fn choose(&mut self, n: usize) {
        if self.wanted.is_none() && (self.ours || self.offered.get(n) != Some(&Some(self.current))) {
            self.wanted = Some(n);
        }
    }
}

/// What a game has reached.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    /// See [`World::progress`](crate::world::World::progress).
    pub whole: Option<Vec<u8>>,
    /// See [`World::switched_off`](crate::world::World::switched_off), for every level that was left, by its name.
    pub levels: Vec<(Vec<u8>, Vec<u8>)>,
}

impl Kept {
    pub fn is_empty(&self) -> bool {
        self.whole.is_none() && self.levels.is_empty()
    }

    pub fn note_level(&mut self, name: &[u8], switched_off: Vec<u8>) {
        match self.levels.iter_mut().find(|(n, _)| n.eq_ignore_ascii_case(name)) {
            Some((_, old)) => *old = switched_off,
            None => self.levels.push((name.to_vec(), switched_off)),
        }
    }
}

/// A game that was kept.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Game {
    /// Three letters, a space, and how much is done, such as `007 02.0`, and a 0. Behind that lies what was there before.
    pub name: [u8; Self::NAME],
    /// Number of the folder that has it, from 1 on, without gaps.
    pub folder: u32,
    /// None for one that got only a name yet.
    pub kept: Option<Kept>,
    /// When it was kept last, or began.
    pub when: Moment,
}

/// Of the player's own clock and calendar. Later ones are greater.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Moment {
    pub year: u16,
    /// Months and days from 1 on.
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

/// As `2003-11-03T09:05:00`, which [`Moment::read`] understands.
impl std::fmt::Display for Moment {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let Self { year, month, day, hour, minute, second } = self;
        write!(f, "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}")
    }
}

impl Moment {
    pub fn read(text: &str) -> Option<Self> {
        let numbers: Vec<u16> = text.split(['-', 'T', ':']).map(|n| n.parse().ok()).collect::<Option<_>>()?;
        let [year, month, day, hour, minute, second] = numbers.try_into().ok()?;
        let small = |n: u16| u8::try_from(n).ok();
        let [month, day, hour, minute, second] = [small(month)?, small(day)?, small(hour)?, small(minute)?, small(second)?];
        Some(Self { year, month, day, hour, minute, second })
    }

    /// With the signs that the letters of the game have for a slash and a colon.
    pub fn text(&self) -> String {
        let Self { day, month, hour, minute, .. } = self;
        format!("{day:02};{month:02} {hour}={minute:02}")
    }
}

impl Game {
    pub const NAME: usize = 11;
    /// How many of the first letters are the player's.
    pub const LETTERS: usize = 3;
    pub const FIRST_LETTERS: &'static [u8] = b"007";
    /// How many steps the scripts count until everything is done, and percents in one of them.
    const ALL: i32 = 56;
    const PERCENT: f32 = 1.785_714_3;

    pub fn name(&self) -> &[u8] {
        self.name.split(|b| *b == 0).next().unwrap_or_default()
    }

    /// The player's letters, and how much is done.
    pub fn set_name(&mut self, letters: &[u8], done: i32) {
        let done = done.clamp(0, Self::ALL);
        let percent = mul(done as f32, Self::PERCENT);
        let mut name = vec![b' '; Self::LETTERS.saturating_sub(letters.len())];
        name.extend(letters);
        name.extend(
            match done {
                // Below ten percent.
                ..6 => format!(" 0{percent:.1}"),
                Self::ALL.. => " 100.0".into(),
                _ => format!(" {percent:.1}"),
            }
            .bytes(),
        );
        name.push(0);
        self.write_name(&name);
    }

    /// Up to the 0 and with it. What is behind stays.
    fn write_name(&mut self, name: &[u8]) {
        let length = name.iter().position(|b| *b == 0).map_or(name.len(), |n| n + 1);
        self.name[..length].copy_from_slice(&name[..length]);
    }

    /// It has a folder with nothing in it. The date of that is when something was taken out last.
    fn empty(&mut self, now: Moment) {
        let was_empty = self.kept.replace(Kept::default()).is_some_and(|k| k.is_empty());
        if !was_empty {
            self.when = now;
        }
    }

    /// Whether somebody named it.
    pub fn is_named(&self) -> bool {
        !matches!(self.name[0], 0 | b' ')
    }

    pub fn letters(&self) -> &[u8] {
        &self.name()[..self.name().len().min(Self::LETTERS)]
    }

    /// The percentage and what is before it.
    pub fn rest(&self) -> &[u8] {
        const LENGTH: usize = 5;
        let rest = self.name().get(Self::LETTERS..).unwrap_or_default();
        &rest[..rest.len().min(LENGTH)]
    }
}

impl Session {
    const FULL_BRIGHTNESS: i32 = 100;

    /// In percent; what is beyond the ends counts as the end.
    pub fn set_brightness(&mut self, percent: i32) {
        let percent = percent.clamp(0, Self::FULL_BRIGHTNESS);
        self.brightness = mul(percent as f32, 0.01) as f32;
    }

    /// What is added to all light and to what shines by itself. Pictures without light, such as letters, stay as they are.
    pub fn brighter(&self) -> f32 {
        self.brightness - 0.5
    }

    pub fn brightness_in_percent(&self) -> i32 {
        mul(self.brightness, Self::FULL_BRIGHTNESS as f32) as i32
    }

    /// The game with a number. 0 stands for the first one, which begins anew by that.
    pub fn game_or_first(&mut self, number: i32) -> Option<&Game> {
        if number == 0 {
            self.begin_first();
        }
        self.game(number.max(1))
    }

    /// From 1 on.
    pub fn game(&self, number: i32) -> Option<&Game> {
        self.games.get(place(number)?)
    }

    /// How many games there are that were kept and not only named. When one has only a name, they are put in order.
    pub fn count_kept(&mut self) -> usize {
        let count = self.games.iter().filter(|g| g.kept.is_some()).count();
        if count != self.games.len() {
            sort_games(&mut self.games);
        }
        count
    }

    fn begin_first(&mut self) {
        self.letters = Game::FIRST_LETTERS.to_vec();
        self.game = 1;
        if self.games.is_empty() {
            self.add_game();
        }
        let first = &mut self.games[0];
        first.set_name(Game::FIRST_LETTERS, 0);
        if first.kept.is_some() {
            first.empty(self.clock);
        }
    }

    fn add_game(&mut self) {
        // The original counts the games. If somebody took a folder away, that would lead to one that is in use.
        let folder = self.games.iter().map(|g| g.folder).max().unwrap_or(0) + 1;
        self.games.insert(0, Game { folder, ..Game::default() });
    }

    /// Names a game with the player's letters, or a new one, and says how much of it is done.
    pub fn name_game(&mut self, number: i32, done: i32) -> Option<()> {
        self.is_first_new = number > self.games.len() as i32;
        if self.is_first_new {
            self.add_game();
        }
        let at = if self.is_first_new { 0 } else { place(number)? };
        let letters = self.letters.clone();
        self.games.get_mut(at)?.set_name(&letters, done);
        Some(())
    }

    fn named_or_new(&self, number: i32) -> Option<usize> {
        if self.is_first_new { Some(0) } else { place(number) }.filter(|at| *at < self.games.len())
    }

    /// A game begins from nothing, and is kept as that.
    pub fn begin_game(&mut self, number: i32) -> Option<()> {
        let at = self.named_or_new(number)?;
        self.games[at].empty(self.clock);
        self.underway = Kept::default();
        self.game = if self.is_first_new { 1 } else { number as u32 };
        self.begins_anew = true;
        self.deeds.push(Deed::Began);
        Some(())
    }

    /// A game begins that cannot be kept: nothing is there of it but what is reached until the program ends.
    pub fn begin_unkept(&mut self, number: i32) {
        self.underway = Kept::default();
        self.game = if self.is_first_new { 1 } else { number as u32 };
        self.begins_anew = true;
        self.deeds.push(Deed::Began);
    }

    /// Keeps what was reached. The game comes first by that.
    pub fn keep_game(&mut self, number: i32) -> Option<()> {
        let at = self.named_or_new(number)?;
        let game = &mut self.games[at];
        (game.kept, game.when) = (Some(self.underway.clone()), self.clock);
        sort_games(&mut self.games);
        let letters = &self.letters;
        // Fewer letters end the name.
        let first = &mut self.games[0].name;
        (0..Game::LETTERS).for_each(|i| first[i] = letters.get(i).copied().unwrap_or(0));
        self.game = 1;
        self.deeds.push(Deed::Kept(self.underway.clone()));
        Some(())
    }

    /// Goes on with a game that was kept. What was reached in it is in `underway` then.
    pub fn load_game(&mut self, number: i32) -> bool {
        self.game = number as u32;
        let game = self.game(number).and_then(|g| Some((g.letters().to_vec(), g.kept.clone()?)));
        let Some((letters, kept)) = game else { return false };
        // Letters that are missing leave what was there.
        (self.letters, self.underway) = (letters, kept);
        self.deeds.push(Deed::Loaded(self.underway.clone()));
        true
    }

    /// The last folder takes the place of the one that is free now.
    pub fn delete_game(&mut self, number: i32) -> Option<()> {
        let at = place(number).filter(|at| *at < self.games.len())?;
        let gone = self.games.remove(at);
        self.deeds.push(Deed::Deleted(gone.kept.clone().unwrap_or_default()));
        if let Some(mut mixed) = gone.kept {
            let last = self.games.len() as u32 + 1;
            if let Some(moved) = self.games.iter_mut().find(|g| g.folder == last) {
                moved.folder = gone.folder;
                // The original copies the files into the folder without emptying it: a game that has only begun gets
                // what was reached in the deleted one.
                let own = moved.kept.take().unwrap_or_default();
                if own.is_empty() {
                    moved.when = gone.when;
                }
                own.levels.into_iter().for_each(|(name, bits)| mixed.note_level(&name, bits));
                mixed.whole = own.whole.or(mixed.whole);
                moved.kept = Some(mixed);
            }
        }
        if self.game == number as u32 {
            self.game = 0;
        }
        Some(())
    }

    /// Takes a player's letters, and says which other game has the same: the last of them, 0 for none.
    pub fn take_letters(&mut self, letters: &[u8], except: i32) -> usize {
        self.letters = letters[..letters.len().min(Game::LETTERS)].to_vec();
        let same = |(i, game): &(usize, &Game)| *i as i32 != except.wrapping_sub(1) && game.letters() == self.letters;
        self.games.iter().enumerate().rfind(same).map_or(0, |(i, _)| i + 1)
    }
}

/// The last one that was kept comes first.
pub fn sort_games(games: &mut [Game]) {
    for end in (1..games.len()).rev() {
        for i in 0..end {
            let [here, next] = [&games[i], &games[i + 1]];
            // One without a folder has no date, and changes places with everybody.
            if here.kept.is_none() || next.kept.is_none() || next.when > here.when {
                let names = [here.name, next.name];
                games.swap(i, i + 1);
                // A name is copied up to its end only.
                games[i].name = names[0];
                games[i].write_name(&names[1]);
                games[i + 1].name = names[1];
                games[i + 1].write_name(&names[0]);
            }
        }
    }
}

/// Of a number that scripts count from 1 on.
fn place(number: i32) -> Option<usize> {
    usize::try_from(number).ok()?.checked_sub(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(name: &str) -> Game {
        let mut g =
            Game { when: Moment { year: 2003, month: 11, day: 3, hour: 9, minute: 5, second: 1 }, ..Game::default() };
        g.name[..name.len()].copy_from_slice(name.as_bytes());
        g
    }

    #[test]
    fn a_lost_game_has_no_next_level() {
        assert_eq!(Destination::from_name(b"GameOver"), Destination::TheEnd);
        assert_eq!(Destination::from_name(b"Beach"), Destination::Level(b"Beach".to_vec()));
    }

    #[test]
    fn games_are_shown_in_parts() {
        let g = game("abc 12.5");
        assert_eq!((g.letters(), g.rest(), g.when.text().as_str()), (&b"abc"[..], &b" 12.5"[..], "03;11 9=05"));
        assert!(g.is_named() && !game(" bc").is_named() && !game("").is_named());
        assert_eq!((game("a").letters(), game("a").rest()), (&b"a"[..], &b""[..]));
    }

    #[test]
    fn the_last_game_with_the_same_letters_counts() {
        let mut s = Session { games: ["abc 1", "xyz 2", "abc 3"].map(game).to_vec(), ..Session::default() };
        assert_eq!([200, 3, 1].map(|except| s.take_letters(b"abcd", except)), [3, 1, 3]);
        assert_eq!((s.take_letters(b"ab", 200), s.letters.as_slice()), (0, &b"ab"[..]));
    }

    #[test]
    fn number_0_begins_the_first_game_anew() {
        let mut s = Session::default();
        assert_eq!(s.game_or_first(0).unwrap().name(), b"007 00.0");
        s.games[0] = game("abc 1");
        assert_eq!(s.game_or_first(1).unwrap().letters(), b"abc");
        assert_eq!(s.game, 1);
        assert_eq!(s.game_or_first(0).unwrap().letters(), b"007");
        assert_eq!(s.game_or_first(2), None);
        assert_eq!(s.games.len(), 1);
    }

    #[test]
    fn one_wish_for_a_size_at_a_time() {
        let mut s =
            Screen { sizes: vec![[640, 480], [800, 600]], offered: [Some(0), Some(1), None], ..Screen::default() };
        assert_eq!(s.choice(), 0);
        s.choose(0);
        assert_eq!(s.wanted, None);
        s.choose(1);
        s.choose(2);
        assert_eq!(s.wanted, Some(1));
        s.current = 7;
        assert_eq!(s.choice(), 3);
    }

    fn numbers(s: &Session) -> Vec<(u32, &[u8])> {
        s.games.iter().map(|g| (g.folder, g.letters())).collect()
    }

    #[test]
    fn games_are_kept_and_deleted_without_gaps() {
        let mut s = Session::default();
        for (i, letters) in [b"abc", b"def", b"ghi"].into_iter().enumerate() {
            s.take_letters(letters, 200);
            s.name_game(9, 0).unwrap();
            s.begin_game(9).unwrap();
            s.underway.whole = Some(vec![i as u8]);
            s.clock.minute = i as u8;
            s.keep_game(1).unwrap();
        }
        assert_eq!(numbers(&s), [(3, &b"ghi"[..]), (2, b"def"), (1, b"abc")]);
        assert!(s.load_game(3));
        assert_eq!((s.underway.whole.as_deref(), s.letters.as_slice()), (Some(&[0][..]), &b"abc"[..]));
        s.delete_game(3).unwrap();
        assert_eq!(numbers(&s), [(1, &b"ghi"[..]), (2, b"def")]);
        assert_eq!((s.game, s.load_game(3)), (0, false));
        s.is_first_new = false;
        s.clock.minute = 9;
        s.letters = b"def".to_vec();
        s.keep_game(2).unwrap();
        assert_eq!(numbers(&s), [(2, &b"def"[..]), (1, b"ghi")]);
    }

    #[test]
    fn a_name_says_how_much_is_done() {
        let mut s = Session { letters: b"ab".to_vec(), ..Session::default() };
        let mut name = |done| {
            s.name_game(1, done).unwrap();
            s.games[0].name
        };
        assert_eq!(&name(60)[..], b" ab 100.0\0\0");
        assert_eq!(&name(6)[..], b" ab 10.7\0\0\0");
        assert_eq!(&name(5)[..], b" ab 08.9\0\0\0");
    }
}
