//! A page of ours on the plates of a world.
//!
//! The game opens its menu only in the house. As soon as Donald takes one of its machines, a script takes Escape away until he is back; on the plates it does
//! nothing at all, and nothing halts. Here it opens a page: go on, our settings, or to the menu. While it is open the host makes no step, so the game
//! stands still and knows nothing of it. TO THE MENU leaves the map just as Escape does in the house: with everything that was reached.

use super::words;
use super::{centered, own_page, Buttons, Heard, Inner, Repeat, FAINT, ROWS};
use duck_seam::{MenuRow, MenuValue, MenuWish, OwnMenu, StepInput};
use osp_engine::effects::{Color, Line, OwnLine};
use osp_engine::scene::SceneNode;
use osp_engine::session::Destination;
use osp_engine::world::World;
use osp_image::Id;

/// Who opens the menu on the map: the number of an actor in that level, and the bit of [`osp_engine::world::Standard::custom`] by which scripts allow it.
const OPENS_MENU: (u32, u32) = (5, 1 << 30);
/// The house stands at 75, the plates of all four worlds lie at -1.
const BELOW_THE_HOUSE: f32 = 30.0;
/// What he notes for the menu before he goes there.
const NOTES: [u8; 2] = [10, 10];
const MENU: &str = "Menu";

/// The game's own menu opens. `world` is that of the map.
pub fn is_in_the_house(world: &World) -> bool {
    let opens = world.actors.iter().filter_map(|a| a.standard.as_deref()).find(|s| s.number == OPENS_MENU.0);
    opens.is_none_or(|s| s.custom & OPENS_MENU.1 != 0)
}

/// Donald stands on the plates of a world, and the player moves him: no film runs, no machine takes him anywhere, and nobody brings him clothes. `world` is
/// that of the map.
pub fn can_open(world: &World) -> bool {
    let Some(hero) = world.play.hero else { return false };
    let is_quiet = !world.play.is_paused && !world.play.is_away && !world.play.begins_again && !world.effects.hides_scene && world.session.departure.is_none();
    // Back in the house it takes a second until the game's own menu can be opened again.
    let place = world.nodes[hero.index()].to_world.map(|t| world.transforms[t.index()].position);
    is_quiet && !is_in_the_house(world) && place.is_some_and(|[_, _, z]| z < BELOW_THE_HOUSE) && is_players(world, hero)
}

/// Everybody who takes Donald away from the player sets his first variable to 0, and back to 1 at the end. In his first behaviour he has only just come.
pub fn is_players(world: &World, hero: Id<SceneNode>) -> bool {
    let mind = world.actors[world.actor_id(hero).index()].brain.as_ref().and_then(|b| b.mind.as_ref());
    mind.is_some_and(|mind| {
        let has_begun = mind.intelligence.as_ref().is_some_and(|r| r.behaviour != r.first);
        let says_so = mind.variables.first().and_then(|v| v.value(world).ok()?.as_integer().ok()) == Some(1);
        has_begun && says_so
    })
}

/// Leaves the map for the menu, as the script in the house does.
pub fn leave(world: &mut World) {
    world.session.notes = NOTES;
    world.wish_to_leave(Destination::Level(MENU.into()), true);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    Resume,
    Options,
    ToTheMenu,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum At {
    #[default]
    Closed,
    /// On which of the three lines.
    List(usize),
    Settings { row: usize, top: usize },
}

#[derive(Clone, Debug, Default)]
pub struct PlatesPage {
    at: At,
    before: Buttons,
    /// Held as the page was closed, until it is let go of: Return shall not make Donald hit.
    hidden: StepInput,
    repeat: Repeat,
    settings: Vec<(MenuRow, MenuValue)>,
    can_leave: bool,
    inner: Inner,
}

impl PlatesPage {
    pub fn is_open(&self) -> bool {
        self.at != At::Closed
    }

    fn rows(&self) -> impl Iterator<Item = Row> {
        let has_settings = !self.settings.is_empty();
        [Row::Resume, Row::Options, Row::ToTheMenu].into_iter().filter(move |r| *r != Row::Options || has_settings)
    }

    /// Before a step, with what the player does in it. `can_open`: see the function of this name. `can_leave`: nothing that was reached is still on its way.
    pub fn hear(&mut self, can_open: bool, can_leave: bool, input: &mut StepInput, menu: &OwnMenu) -> Heard {
        let (all, now) = (*input, Buttons::of(input));
        let new = now.since(std::mem::replace(&mut self.before, now));
        self.settings = menu.rows.map(<[_]>::to_vec).unwrap_or_default();
        self.can_leave = can_leave;
        let was_open = self.is_open();
        if let At::Settings { row, top } = self.at {
            let (row, top) = self.inner.follow(menu.inner, (row, top), self.settings.len());
            self.at = At::Settings { row, top };
        }
        let mut heard = Heard::default();
        // The one who opened it may have switched it off on it: it stays until it is closed.
        match self.at {
            At::Closed if new.escape && can_open && menu.on_plates => self.at = At::List(0),
            At::Closed => {}
            At::List(_) if new.escape || new.back => self.at = At::Closed,
            At::List(line) => {
                let rows: Vec<Row> = self.rows().collect();
                let last = rows.len() - 1 - usize::from(!can_leave);
                let to = (line + usize::from(new.down)).min(last).saturating_sub(usize::from(new.up));
                self.at = At::List(to);
                heard.moved = to != line;
                match rows[to] {
                    _ if !new.takes || heard.moved => {}
                    Row::Resume => self.at = At::Closed,
                    Row::Options => self.at = At::Settings { row: 0, top: 0 },
                    Row::ToTheMenu => (self.at, heard.wish) = (At::Closed, Some(MenuWish::LeaveMap)),
                }
            }
            At::Settings { .. } if (new.escape || new.back) && menu.inner.is_some() => heard.wish = Some(MenuWish::Outer),
            At::Settings { .. } if new.escape || new.back => self.at = At::List(1),
            At::Settings { row, top } => {
                let count = self.settings.len();
                let to = (row + usize::from(new.down)).min(count - 1).saturating_sub(usize::from(new.up));
                self.at = At::Settings { row: to, top: top.clamp((to + 1).saturating_sub(ROWS), to) };
                heard.moved = to != row;
                heard.wish = self.repeat.change(now, new, to != row).map(|more| MenuWish::Change { row: self.settings[to].0, more });
            }
        }
        if was_open || self.is_open() {
            self.hidden = all;
            *input = StepInput::default();
            input.pad = all.pad.map(|_| Default::default());
        } else {
            self.hidden = self.hidden.also_in(&all);
            input.leave_out(&self.hidden);
        }
        heard
    }

    /// For a picture, in the size of the letters that the game's own menu has.
    pub fn shown(&self, language: u8) -> Vec<OwnLine> {
        const HEIGHT: f32 = 20.0;
        const MIDDLE: f32 = 500.0;
        const FIRST: f32 = 340.0;
        const APART: f32 = 130.0;
        let words = words::of(language);
        let like = Line { place: [MIDDLE, FIRST], height: HEIGHT, opacity: 255, color: Color::Blue, ..Line::default() };
        let line_of = |i: usize, row: Row, line: usize| {
            let word = match row {
                Row::Resume => words.resume,
                Row::Options => words.options,
                Row::ToTheMenu => words.to_the_menu,
            };
            let (sways, color) = if i == line { (true, Color::Yellow) } else { (false, Color::Blue) };
            let opacity = if row == Row::ToTheMenu && !self.can_leave { FAINT } else { 255 };
            OwnLine { line: Line { place: [MIDDLE, FIRST + APART * i as f32], sways, color, opacity, ..like }, text: centered(word), places: vec![] }
        };
        match self.at {
            At::Closed => vec![],
            At::List(line) => self.rows().enumerate().map(|(i, row)| line_of(i, row, line)).collect(),
            At::Settings { row, top } => own_page(words, self.inner.page.map_or(words.options, |page| words.row(page)), &self.settings, row, top, &like),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use duck_seam::GamePad;

    const ESCAPE: u8 = 1;
    const RETURN: u8 = 28;
    const UP: u8 = 200;
    const DOWN: u8 = 208;
    const RIGHT: u8 = 205;
    const ROWS_NOW: [(MenuRow, MenuValue); 2] = [(MenuRow::StickCamera, MenuValue::Is(true)), (MenuRow::PauseOnPlates, MenuValue::Is(true))];

    struct Hand {
        page: PlatesPage,
        can: [bool; 2],
        on_plates: bool,
    }

    impl Hand {
        fn new() -> Self {
            Self { page: PlatesPage::default(), can: [true; 2], on_plates: true }
        }

        /// Holds the keys for a step. Gives what the page says, and which of them the game hears.
        fn holds(&mut self, keys: &[u8]) -> (Heard, Vec<u8>) {
            let mut input = StepInput::default();
            keys.iter().for_each(|k| input.press_key(*k));
            let menu = OwnMenu { rows: Some(&ROWS_NOW), on_plates: self.on_plates, ..OwnMenu::default() };
            let heard = self.page.hear(self.can[0], self.can[1], &mut input, &menu);
            (heard, keys.iter().copied().filter(|k| input.key(*k)).collect())
        }

        fn presses(&mut self, key: u8) -> Option<MenuWish> {
            let (heard, to_game) = self.holds(&[key]);
            assert_eq!(to_game, [], "the game hears nothing of it");
            assert_eq!(self.holds(&[]).0, Heard::default());
            heard.wish
        }
    }

    #[test]
    fn escape_halts_and_goes_on() {
        let mut hand = Hand::new();
        assert_eq!(hand.holds(&[UP, RIGHT]).1, [UP, RIGHT], "closed, everything is the game's");
        assert_eq!(hand.presses(ESCAPE), None);
        assert!(hand.page.is_open());
        assert_eq!(hand.presses(RETURN), None);
        assert!(!hand.page.is_open(), "RESUME is the first line");
        hand.presses(ESCAPE);
        // Whoever still holds what closed the page does nothing with it in the game.
        assert_eq!(hand.holds(&[ESCAPE, UP]).1, []);
        assert!(!hand.page.is_open());
        assert_eq!(hand.holds(&[ESCAPE, UP]).1, []);
        assert_eq!(hand.holds(&[UP]).1, []);
        hand.holds(&[]);
        assert_eq!(hand.holds(&[UP]).1, [UP]);
    }

    #[test]
    fn it_stays_away_where_it_does_not_belong() {
        let mut hand = Hand::new();
        hand.can[0] = false;
        assert_eq!(hand.holds(&[ESCAPE]).1, [ESCAPE], "in the house it is the game's own");
        hand.holds(&[]);
        (hand.can[0], hand.on_plates) = (true, false);
        assert_eq!(hand.holds(&[ESCAPE]).1, [ESCAPE], "nor in Original");
        assert!(!hand.page.is_open());
        // A key that was held already as he came to the plates is no press.
        hand.on_plates = true;
        hand.holds(&[ESCAPE]);
        assert!(!hand.page.is_open());
    }

    #[test]
    fn the_way_to_the_menu_is_asked_for_once() {
        let mut hand = Hand::new();
        hand.presses(ESCAPE);
        assert_eq!([hand.presses(DOWN), hand.presses(DOWN), hand.presses(DOWN)], [None; 3], "it stops at the last line");
        assert_eq!(hand.presses(RETURN), Some(MenuWish::LeaveMap));
        assert!(!hand.page.is_open());
        assert_eq!(hand.holds(&[RETURN]), (Heard::default(), vec![RETURN]), "closed, it is the game's again");
    }

    #[test]
    fn nobody_leaves_while_something_is_on_its_way() {
        let mut hand = Hand::new();
        hand.can[1] = false;
        hand.presses(ESCAPE);
        (0..3).for_each(|_| assert_eq!(hand.presses(DOWN), None));
        assert_eq!(hand.page.at, At::List(1), "the cursor does not go there");
        assert_eq!(hand.page.shown(0).iter().map(|l| l.line.opacity).collect::<Vec<_>>(), [255, 255, FAINT]);
        // Nor by the pad: its stick held down, then its button to take.
        let pad = |hand: &mut Hand, axes: [i16; 3], buttons: u32| {
            let mut input = StepInput::default();
            input.pad = Some(GamePad { axes, buttons });
            hand.page.hear(true, hand.can[1], &mut input, &OwnMenu { rows: Some(&ROWS_NOW), on_plates: true, ..OwnMenu::default() }).wish
        };
        for (axes, buttons) in [([0, 32767, 0], 0), ([0; 3], 0), ([0, 32767, 0], 0), ([0; 3], 0)] {
            assert_eq!(pad(&mut hand, axes, buttons), None);
        }
        assert_eq!(hand.page.at, At::List(1));
        // It was on that line as it began.
        hand.can[1] = true;
        hand.presses(DOWN);
        hand.can[1] = false;
        assert_eq!(hand.holds(&[RETURN]).0.wish, None);
    }

    #[test]
    fn the_settings_are_there_and_lead_back() {
        let mut hand = Hand::new();
        hand.presses(ESCAPE);
        hand.presses(DOWN);
        assert_eq!(hand.presses(RETURN), None);
        assert_eq!(hand.presses(DOWN), None);
        assert_eq!(hand.presses(RIGHT), Some(MenuWish::Change { row: MenuRow::PauseOnPlates, more: true }));
        // Who switches the page off here can still close it.
        hand.on_plates = false;
        hand.presses(ESCAPE);
        assert_eq!(hand.page.at, At::List(1));
        hand.presses(ESCAPE);
        assert!(!hand.page.is_open());
    }

    #[test]
    fn every_language_has_room_for_the_lines() {
        let mut hand = Hand::new();
        hand.presses(ESCAPE);
        for language in 0..10 {
            for line in hand.page.shown(language) {
                let letters = line.text.len() - 3;
                assert!(letters as f32 * line.line.letter_width() < 1000.0, "{language}: {:?}", String::from_utf8_lossy(&line.text));
            }
        }
    }
}
