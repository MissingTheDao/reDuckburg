//! The page on which the game asks for the language: passed over for whoever has chosen one, and there for everybody else.
//! `DUCK_DATA=<the disc's Data folder> cargo test --release -p duck-game --test language_page -- --ignored --nocapture`

use duck_game::between::Sources;
use duck_game::journey::{first_passage, Journey, Start, FIRST_LEVEL};
use duck_game::language_page::{is_shown, selected};
use duck_game::level_start::read_from;
use duck_seam::{Game, StepCause, StepInput};
use osp_engine::draw::DrawList;
use osp_engine::voice::VoiceReport;
use osp_engine::world::World;
use std::path::PathBuf;

const ESCAPE: u8 = 1;
const RETURN: u8 = 28;
const UP: u8 = 200;
const DOWN: u8 = 208;
/// Numbers of the game's texts for NEW GAME, OPTIONS and LANGUAGE.
const NEW_GAME: i32 = 96;
const OPTIONS: i32 = 98;
const LANGUAGE: i32 = 114;
/// So many languages are on the page of this disc.
const ON_THE_PAGE: u8 = 5;

struct Hand {
    journey: Journey,
    /// As in Modern, for a player who has chosen a language before.
    passes: bool,
    steps: Vec<StepCause>,
    chosen: Vec<u8>,
    /// Steps in a level in which the page could be seen in the picture, and in which the picture was black.
    seen: usize,
    black: usize,
}

fn journey(level: &str, language: u8) -> Journey {
    let data = PathBuf::from(std::env::var("DUCK_DATA").expect("DUCK_DATA"));
    let films = data.parent().expect("a folder around it").join("Donald");
    let textures = read_from(&data, "Textures.cnt").unwrap();
    let sources = Sources {
        data: Box::new(move |path| read_from(&data, path)),
        films: Box::new(move |path| read_from(&films, path)),
        textures,
        speech: "english".into(),
    };
    Journey::begin(level, first_passage(1007), Start { language, ..Start::default() }, sources).unwrap()
}

impl Hand {
    fn new(level: &str, language: u8, passes: bool) -> Self {
        Self { journey: journey(level, language), passes, steps: vec![], chosen: vec![], seen: 0, black: 0 }
    }

    fn step(&mut self, key: Option<u8>) {
        let mut input = StepInput::default();
        key.into_iter().for_each(|key| input.press_key(key));
        if self.passes {
            self.journey.hear_language_page(&mut input);
        }
        let cause = StepCause { input, step_ms: 16, picture: 1.0 / 60.0, lost_ms: 0, voices: VoiceReport::default(), now: Default::default(), can_write: true, own: Default::default() };
        let stepped = self.journey.step(&cause);
        assert!(!stepped.end, "{:?}", stepped.broken);
        self.chosen.extend(stepped.chosen_language);
        self.steps.push(cause);
        let mut list = DrawList::default();
        self.journey.draw(1.0, &mut list);
        if let Some(level) = self.journey.level() {
            let is_black = list.views.len() == 1 && list.views[0].items.is_empty();
            self.black += usize::from(is_black);
            self.seen += usize::from(!is_black && is_shown(level.stage().world()));
        }
    }

    fn wait(&mut self, steps: usize) {
        (0..steps).for_each(|_| self.step(None));
    }

    fn press(&mut self, key: u8) {
        (0..6).for_each(|_| self.step(Some(key)));
        self.wait(60);
    }

    /// Past the film, up to the first step of the level with the page.
    fn begin(level: &str, language: u8, passes: bool) -> Self {
        let mut hand = Self::new(level, language, passes);
        while hand.journey.level().is_none() {
            assert!(hand.steps.len() < 20_000);
            // Escape ends a film. It is let go of long before the level begins.
            let is_pressed = hand.steps.len() % 40 < 4 && hand.steps.len() > 100;
            hand.step(Some(ESCAPE).filter(|_| is_pressed));
        }
        hand
    }

    fn world(&self) -> &World {
        self.journey.level().expect("in a level").stage().world()
    }

    /// Whether a text of the language that is set stands on the screen, and whether the cursor is on it.
    fn has(&self, number: i32) -> (bool, bool) {
        let world = self.world();
        let text = world.text(number).unwrap();
        let line = world.effects.lines.iter().find(|l| l.opacity > 0 && l.text == text);
        (line.is_some(), line.is_some_and(|l| l.sways))
    }

    /// Goes to a line of the menu and takes it.
    fn take(&mut self, number: i32) {
        for _ in 0..8 {
            if self.has(number).1 {
                return self.press(RETURN);
            }
            self.press(DOWN);
        }
        panic!("cannot get to the text {number}");
    }
}

#[test]
#[ignore = "needs the disc"]
fn whoever_has_chosen_is_in_the_menu_at_once() {
    for language in 0..ON_THE_PAGE {
        let mut hand = Hand::begin(FIRST_LEVEL, language, true);
        let begins = hand.steps.len();
        while !hand.has(NEW_GAME).0 {
            assert!(hand.steps.len() < begins + 120, "{language}: no menu");
            hand.step(None);
        }
        println!("{language}: the menu after {} steps, {} of them black", hand.steps.len() - begins, hand.black);
        // From the first picture of the level to the last one before the menu; so nothing of the page flashed up.
        assert_eq!(hand.black, hand.steps.len() - begins, "{language}: something was seen before the menu");
        hand.wait(300);
        assert!(hand.has(NEW_GAME).0 && !is_shown(hand.world()));
        assert_eq!((hand.seen, hand.world().session.language), (0, language), "the page was not seen, and the language is the same");
        assert!(hand.black > 0 && hand.black < 120);
        let presses = hand.steps[begins..].iter().filter(|cause| cause.input.key(RETURN)).count();
        assert_eq!((presses, hand.chosen.clone()), (1, vec![language]));

        // The way back: the options, the page, another language.
        hand.take(OPTIONS);
        hand.take(LANGUAGE);
        assert_eq!((selected(hand.world()), hand.chosen.len()), (Some(language), 1));
        assert!(hand.seen > 0);
        let next = if language + 1 < ON_THE_PAGE { DOWN } else { UP };
        hand.press(next);
        hand.press(RETURN);
        let other = if next == DOWN { language + 1 } else { language - 1 };
        assert_eq!((hand.chosen.last(), hand.world().session.language), (Some(&other), other));
        assert!(hand.has(LANGUAGE).0, "back in the options, in the other language");

        // The recorded steps lead to the same, without a word about the page.
        let mut again = journey(FIRST_LEVEL, language);
        hand.steps.iter().for_each(|cause| drop(again.step(cause)));
        assert!(again.level().unwrap().stage().world() == hand.world());
    }
}

#[test]
#[ignore = "needs the disc"]
fn without_the_wish_the_page_waits_as_ever() {
    for language in 0..ON_THE_PAGE {
        let mut hand = Hand::begin(FIRST_LEVEL, language, false);
        hand.wait(400);
        assert_eq!((selected(hand.world()), hand.black), (Some(language), 0));
        // Whoever closes the window now has not chosen.
        assert_eq!(hand.chosen, []);
        hand.press(RETURN);
        assert!(hand.has(NEW_GAME).0);
        assert_eq!(hand.chosen, [language], "also if it is the one that was set");
    }
}

/// This disc's page does not have the five other languages. The game sets English as it opens; that is nobody's choice.
#[test]
#[ignore = "needs the disc"]
fn a_language_that_is_not_on_the_page_is_not_taken_for_the_player() {
    for language in ON_THE_PAGE..10 {
        let mut hand = Hand::begin(FIRST_LEVEL, language, true);
        hand.wait(400);
        assert!(is_shown(hand.world()) && hand.seen > 300 && hand.black < 10, "{language}: {} seen, {} black", hand.seen, hand.black);
        assert_eq!((hand.chosen.len(), hand.world().session.language), (0, 0));
    }
}

#[test]
#[ignore = "needs the disc"]
fn a_player_who_presses_something_is_not_disturbed() {
    // Ends the film with Return and does not let go of it.
    let mut hand = Hand::new(FIRST_LEVEL, 2, true);
    while hand.journey.level().is_none() {
        let step = hand.steps.len();
        assert!(step < 1000, "the film does not end");
        hand.step(Some(RETURN).filter(|_| step >= 120));
    }
    (0..30).for_each(|_| hand.step(Some(RETURN)));
    assert!(is_shown(hand.world()) && hand.seen == 0, "nothing was taken with it");
    hand.wait(150);
    assert!(hand.has(NEW_GAME).0);
    assert_eq!((hand.seen, hand.chosen.clone()), (0, vec![2]));

    // Goes down as soon as the level is there: then the page is for them.
    let mut hand = Hand::begin(FIRST_LEVEL, 2, true);
    hand.press(DOWN);
    hand.wait(200);
    assert_eq!((selected(hand.world()), hand.chosen.len()), (Some(3), 0));
    assert!(hand.seen > 0);
}

#[test]
#[ignore = "needs the disc"]
fn the_page_does_not_come_again_from_the_map() {
    let mut hand = Hand::begin("MapMonde", 4, true);
    for _ in 0..200 {
        if hand.journey.name() == FIRST_LEVEL && hand.journey.level().is_some() {
            break;
        }
        hand.press(ESCAPE);
    }
    assert_eq!(hand.journey.name(), FIRST_LEVEL);
    let begins = hand.steps.len();
    (hand.seen, hand.black) = (0, 0);
    hand.wait(300);
    assert_eq!((hand.seen, hand.black, hand.world().session.language), (0, 0, 4));
    assert!(hand.steps[begins..].iter().all(|cause| !cause.input.key(RETURN)));
    assert!(hand.has(OPTIONS).0);
}
