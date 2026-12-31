//! Lines and a page of the port's own in the game's menu.
//!
//! The game's cursor stops at the first and at the last line of a page. There a key does nothing, so there our lines begin. While the
//! player is on one of them, or on our page, the game hears no key: it stands in its menu and knows nothing of it. The host asks here
//! before it makes a step and before it records one, so plays have no trace of it either.

pub mod plates;
mod words;

use crate::own_saves::Sign;
use duck_seam::{MenuLine, MenuRow, MenuValue, MenuWish, OwnMenu, StepInput, OWN_VOICE};
use osp_engine::effects::{Color, Exchanged, Instead, Line, OwnLine, Place, Wish};
use osp_engine::voice::{Fixed, Place as Sounds, SoundId, VoiceCommand, VoiceParams};
use osp_engine::world::World;

/// A line that a page of the game has more than the game knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Extra {
    /// Above the first line of the main menu.
    Continue,
    /// Under the options: leads to our page.
    More,
}

/// Numbers of the texts of the main menu, from top to bottom. The menu of a level has other ones.
const MAIN: [i32; 5] = [96, 97, 108, 98, 101];

/// Numbers of the texts of the page with the options, from top to bottom.
const OPTIONS: [i32; 4] = [115, 116, 117, 114];
/// Where the first and the last line of the options stand, with ours. The game has four in the same room.
const OPTIONS_FROM_TO: [f32; 2] = [200.0, 800.0];

/// The game's own sound for its cursor. Every level has it, but not the map: see [`crate::sounds::LevelSounds::add`].
pub const CURSOR_SOUND: SoundId = SoundId(0x2d_0000);

pub const CURSOR: VoiceCommand = VoiceCommand::Start {
    voice: OWN_VOICE,
    sound: CURSOR_SOUND,
    params: VoiceParams { pitch: Fixed::ONE, volume: 127, place: Sounds::Flat { pan: 64 }, range: None },
    priority: 0,
};

/// How clear the game shows what cannot be taken.
const FAINT: u8 = 90;

/// So many lines of our page are shown at once.
const ROWS: usize = 7;

/// What the menus of the game listen to: Return or button 2, Backspace or button 1, Escape, and the arrows or a stick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Buttons {
    up: bool,
    down: bool,
    left: bool,
    right: bool,
    takes: bool,
    back: bool,
    escape: bool,
}

impl Buttons {
    fn of(input: &StepInput) -> Self {
        const HALF_WAY: i16 = 16384;
        let axis = |i: usize| input.pad.map_or(0, |pad| pad.axes[i]);
        let button = |n: u8| input.pad.is_some_and(|pad| pad.is_down(n));
        Self {
            up: input.key(200) || axis(1) < -HALF_WAY,
            down: input.key(208) || axis(1) > HALF_WAY,
            left: input.key(203) || axis(0) < -HALF_WAY,
            right: input.key(205) || axis(0) > HALF_WAY,
            takes: input.key(28) || button(2),
            back: input.key(14) || button(1),
            escape: input.key(1),
        }
    }

    fn since(self, before: Self) -> Self {
        Self {
            up: self.up && !before.up,
            down: self.down && !before.down,
            left: self.left && !before.left,
            right: self.right && !before.right,
            takes: self.takes && !before.takes,
            back: self.back && !before.back,
            escape: self.escape && !before.escape,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum At {
    /// On a line of the game, or in no menu.
    #[default]
    Game,
    Line(Extra),
    /// On our page: which line, and which one is the first that is shown.
    Page { row: usize, top: usize },
}

/// What came of a step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Heard {
    pub wish: Option<MenuWish>,
    /// The cursor went on: the game has a sound for it.
    pub moved: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ExtraLines {
    at: At,
    before: Buttons,
    /// Held as the player went back to the game, until it is let go of.
    hidden: StepInput,
    repeat: Repeat,
    /// As the host said it last.
    menu: Known,
    inner: Inner,
    /// The page of the game that was there at the last step.
    open: Option<Extra>,
    /// The page has just opened, and nobody knows yet where its cursor stands.
    is_new: bool,
}

/// Steps for which left or right is held.
#[derive(Clone, Debug, Default)]
struct Repeat(u32);

impl Repeat {
    /// To the right or to the left, again and again while it is held. Taking a line goes to the right.
    fn change(&mut self, now: Buttons, new: Buttons, moved: bool) -> Option<bool> {
        const PATIENCE: u32 = 24;
        const APART: u32 = 6;
        let is_held = now.left != now.right && !moved;
        self.0 = if is_held { self.0 + 1 } else { 0 };
        let again = is_held && self.0 > PATIENCE && (self.0 - PATIENCE) % APART == 0;
        match () {
            _ if new.right || new.takes || again && now.right => Some(true),
            _ if new.left || again => Some(false),
            _ => None,
        }
    }
}

/// Where the cursor stood on the page before the player went to one behind a row of it.
#[derive(Clone, Copy, Debug, Default)]
struct Inner {
    page: Option<MenuRow>,
    outer: (usize, usize),
}

impl Inner {
    /// The host may show other rows now. Gives the row of the cursor and the first one that is shown.
    fn follow(&mut self, page: Option<MenuRow>, (row, top): (usize, usize), count: usize) -> (usize, usize) {
        let was = std::mem::replace(&mut self.page, page);
        match (was, page) {
            (None, Some(_)) => {
                self.outer = (row, top);
                (0, 0)
            }
            (Some(_), None) => self.outer,
            _ => (row.min(count - 1), top),
        }
    }
}

/// [`OwnMenu`], kept for the picture.
#[derive(Clone, Debug, Default)]
struct Known {
    /// Empty: there is no page.
    rows: Vec<(MenuRow, MenuValue)>,
    continues: Option<MenuLine>,
}

/// A page of the game that has a line of ours.
struct Page {
    extra: Extra,
    /// Numbers of the lines of the game, from top to bottom.
    lines: Vec<usize>,
}

impl Page {
    fn find(world: &World, menu: &Known) -> Option<Self> {
        let shown = |number: &i32| {
            let text = world.text(*number)??;
            world.effects.lines.iter().position(|l| l.opacity > 0 && l.text == Some(text))
        };
        let page = |extra: Extra, texts: &[i32]| Some(Self { extra, lines: texts.iter().map(shown).collect::<Option<_>>()? });
        let main = menu.continues.and_then(|_| page(Extra::Continue, &MAIN));
        main.or_else(|| if menu.rows.is_empty() { None } else { page(Extra::More, &OPTIONS) })
    }

    /// The line of the game beside ours.
    fn beside(&self) -> usize {
        match self.extra {
            Extra::Continue => self.lines[0],
            Extra::More => self.lines[self.lines.len() - 1],
        }
    }

    /// The game's cursor stands beside our line, and ours can be reached.
    fn is_near(&self, world: &World, menu: &Known) -> bool {
        let is_faint = self.extra == Extra::Continue && menu.continues == Some(MenuLine::Faint);
        world.effects.lines[self.beside()].sways && !is_faint
    }
}

impl ExtraLines {
    /// Whether the cursor stands on our line from the beginning. The game's own is on its first line then.
    fn begins(&self, page: &Page, world: &World) -> bool {
        let is_new = self.is_new || self.open != Some(page.extra);
        let wants = page.extra == Extra::Continue && self.menu.continues == Some(MenuLine::Ready { begins: true });
        is_new && wants && self.at == At::Game && page.is_near(world, &self.menu)
    }

    /// Before a step, with what the player does in it. What is for us is taken out.
    pub fn hear(&mut self, world: &World, input: &mut StepInput, menu: &OwnMenu) -> Heard {
        self.menu = Known { rows: menu.rows.map(<[_]>::to_vec).unwrap_or_default(), continues: menu.continues };
        let (all, now) = (*input, Buttons::of(input));
        let new = now.since(std::mem::replace(&mut self.before, now));
        let page = Page::find(world, &self.menu);
        let was = self.at;
        if let Some(page) = &page {
            if self.begins(page, world) {
                self.at = At::Line(page.extra);
            }
            // The game may take a moment until its cursor is there.
            let has_cursor = page.lines.iter().any(|l| world.effects.lines[*l].sways);
            self.is_new = (self.is_new || self.open != Some(page.extra)) && !has_cursor;
        }
        self.open = page.as_ref().map(|p| p.extra);
        let count = self.menu.rows.len();
        if let At::Page { row, top } = self.at {
            let (row, top) = self.inner.follow(menu.inner, (row, top), count);
            self.at = At::Page { row, top };
        }
        let mut heard = Heard::default();
        match (self.at, page) {
            (At::Game, Some(page)) if page.is_near(world, &self.menu) => {
                let leads_there = match page.extra {
                    Extra::Continue => new.up,
                    Extra::More => new.down,
                };
                if leads_there {
                    (self.at, heard.moved) = (At::Line(page.extra), true);
                }
            }
            (At::Game, _) => {}
            // Something else has closed the menu.
            (_, None) => self.at = At::Game,
            (At::Line(extra), Some(_)) => match extra {
                Extra::Continue if new.down => (self.at, heard.moved) = (At::Game, true),
                Extra::More if new.up => (self.at, heard.moved) = (At::Game, true),
                Extra::Continue if new.takes => heard.wish = Some(MenuWish::Continue),
                Extra::More if new.takes => self.at = At::Page { row: 0, top: 0 },
                _ if new.back || new.escape => {
                    // The game goes back from its own page.
                    self.at = At::Game;
                    return heard;
                }
                _ => {}
            },
            (At::Page { .. }, Some(_)) if (new.back || new.escape) && menu.inner.is_some() => heard.wish = Some(MenuWish::Outer),
            (At::Page { .. }, Some(_)) if new.back || new.escape => self.at = At::Line(Extra::More),
            (At::Page { row, top }, Some(_)) => {
                let to = (row + usize::from(new.down)).min(count - 1).saturating_sub(usize::from(new.up));
                self.at = At::Page { row: to, top: top.clamp((to + 1).saturating_sub(ROWS), to) };
                heard.moved = to != row;
                heard.wish = self.repeat.change(now, new, to != row).map(|more| MenuWish::Change { row: self.menu.rows[to].0, more });
            }
        }
        // Whatever closed the menu closed that page, too.
        if menu.inner.is_some() && !matches!(self.at, At::Page { .. }) {
            self.inner.page = None;
            heard.wish = Some(MenuWish::Outer);
        }
        if was == At::Game && self.at == At::Game {
            self.hidden = self.hidden.also_in(&all);
            input.leave_out(&self.hidden);
        } else {
            self.hidden = all;
            *input = StepInput::default();
            input.pad = all.pad.map(|_| Default::default());
        }
        heard
    }

    /// For a picture: what stands in the place of the game's lines, and our own.
    pub fn shown(&self, world: &World) -> Option<(Vec<(usize, Exchanged)>, Vec<OwnLine>)> {
        let page = Page::find(world, &self.menu)?;
        let words = words::of(world.session.language);
        let gone = page.lines.iter().map(|i| (*i, Exchanged { text: vec![], part: 1.0, letters_before: 0 })).collect();
        let of_the_game: Vec<&Line> = page.lines.iter().map(|i| &world.effects.lines[*i]).collect();
        if let (At::Page { row, top }, Extra::More) = (self.at, page.extra) {
            return Some((gone, own_page(words, self.inner.page.map_or(words.more, |page| words.row(page)), &self.menu.rows, row, top, of_the_game[0])));
        }
        // The page may have opened in the last step.
        let is_ours = self.at == At::Line(page.extra) || self.begins(&page, world);
        let mut all: Vec<OwnLine> = of_the_game
            .iter()
            .map(|line| {
                let text = world.effects.texts[line.text.expect("the page has one").index()].0.clone();
                let line = if is_ours { Line { sways: false, color: Color::Blue, ..**line } } else { **line };
                OwnLine { line, text, places: vec![] }
            })
            .collect();
        let (sways, color) = if is_ours { (true, Color::Yellow) } else { (false, Color::Blue) };
        let ours = |word: &str| OwnLine { line: Line { sways, color, ..*of_the_game[0] }, text: centered(word), places: vec![] };
        match page.extra {
            Extra::Continue => {
                let [_, y] = of_the_game[0].place;
                let mut line = ours(words.go_on);
                // As far above the first as that is above the second.
                line.line.place[1] = y - (of_the_game[1].place[1] - y);
                if self.menu.continues == Some(MenuLine::Faint) {
                    line.line.opacity = FAINT;
                }
                all.insert(0, line);
            }
            Extra::More => {
                all.push(ours(words.more));
                let [from, to] = OPTIONS_FROM_TO;
                let step = (to - from) / (all.len() - 1) as f32;
                all.iter_mut().enumerate().for_each(|(i, l)| l.line.place[1] = from + step * i as f32);
            }
        }
        Some((gone, all))
    }
}

/// What stands for a moment at the lower right, small enough to disturb nobody.
pub fn sign(sign: Sign, language: u8) -> OwnLine {
    const RIGHT: f32 = 965.0;
    const Y: f32 = 930.0;
    let words = words::of(language);
    let text = match sign {
        Sign::Saved => words.saved,
        Sign::Older => words.older,
    };
    let line = Line { place: [0.0, Y], height: 11.0, opacity: 220, color: Color::Yellow, ..Line::default() };
    let left = RIGHT - width(text) * line.letter_width();
    OwnLine { line: Line { place: [left, Y], ..line }, text: bytes(text), places: vec![] }
}

/// The game's texts have one byte for each letter.
fn bytes(text: &str) -> Vec<u8> {
    text.chars().map(|c| u8::try_from(u32::from(c)).expect("a letter of the game")).collect()
}

fn centered(text: &str) -> Vec<u8> {
    [b"/c:", &bytes(text)[..]].concat()
}

fn value(words: &words::Words, row: MenuRow, value: MenuValue) -> String {
    match value {
        MenuValue::Percent(n) => format!("{n}%"),
        MenuValue::Seconds(0) => words.off.into(),
        MenuValue::Leads => "...".into(),
        MenuValue::Named(name) => name.text(),
        MenuValue::Asks => "?".into(),
        MenuValue::Seconds(n) => format!("{n} S"),
        MenuValue::Is(on) if row == MenuRow::SofterMusic => if on { words.softer } else { words.as_loud }.into(),
        MenuValue::Is(on) => if on { words.on } else { words.off }.into(),
    }
}

/// How wide a text is, in letters. A space is narrower.
fn width(text: &str) -> f32 {
    text.chars().map(|c| if c == ' ' { 0.6 } else { 1.0 }).sum()
}

/// `like`: a line of the game, for how clear it is and how large its letters are.
fn own_page(words: &words::Words, title: &str, rows: &[(MenuRow, MenuValue)], row: usize, top: usize, like: &Line) -> Vec<OwnLine> {
    const LEFT: f32 = 45.0;
    const RIGHT: f32 = 965.0;
    const TITLE: f32 = 130.0;
    const FIRST: f32 = 290.0;
    const APART: f32 = 85.0;
    let at = |x: f32, y: f32, part: f32| {
        let height = (like.letter_width() * part - 2.0) * 0.5;
        Line { text: None, place: [x, y], height, sways: false, color: Color::Blue, ..*like }
    };
    // All have letters of one size, whatever the values are just now.
    let most = |all: &mut dyn Iterator<Item = f32>| all.fold(0.0, f32::max);
    let longest = most(&mut rows.iter().map(|r| width(words.row(r.0))));
    // Two pictures of buttons need about as much room as three letters.
    let with_pictures = width(&format!("( {} ) ", words.on)) + 3.0;
    let names = rows.iter().filter(|r| matches!(r.1, MenuValue::Named(_))).map(|r| value(words, r.0, r.1));
    let widest = most(&mut words.values().map(String::from).into_iter().chain(names).map(|v| width(&format!("( {v} )"))).chain([with_pictures]));
    let part = ((RIGHT - LEFT) / ((longest + 1.0 + widest) * like.letter_width())).min(0.8);
    let letter = like.letter_width() * part;
    let mut all = vec![OwnLine { line: at(like.place[0], TITLE, 1.0), text: centered(title), places: vec![] }];
    for (i, (what, now)) in rows.iter().enumerate().skip(top).take(ROWS) {
        let y = FIRST + APART * (i - top) as f32;
        let (sways, color) = if i == row { (true, Color::Yellow) } else { (false, Color::Blue) };
        let mut push = |x: f32, text: String, places| all.push(OwnLine { line: Line { sways, color, ..at(x, y, part) }, text: bytes(&text), places });
        push(LEFT, words.row(*what).into(), vec![]);
        let is_on = *now == MenuValue::Is(true);
        let now = value(words, *what, *now);
        // They show themselves behind the word.
        let shows_them = *what == MenuRow::ButtonPictures && is_on;
        // The brackets of the line that can be changed stand around the word, not in its place.
        let (now, before) = if i == row { (format!("( {now} )"), 0.0) } else { (now, 1.6) };
        let end = now.chars().count() + 1;
        let (now, places) = if shows_them {
            (format!("{now}  "), [Wish::Confirm, Wish::Hit].map(|w| Place { from: end, length: 0, shows: Instead::Button(w) }).to_vec())
        } else {
            (now, vec![])
        };
        push(RIGHT - (widest - before) * letter, now, places);
    }
    let more = |y: f32| OwnLine { line: at(like.place[0], y, part), text: centered("..."), places: vec![] };
    all.extend(Some(more(FIRST - APART * 0.75)).filter(|_| top > 0));
    all.extend(Some(more(FIRST + APART * (ROWS as f32 - 0.25))).filter(|_| top + ROWS < rows.len()));
    all
}
