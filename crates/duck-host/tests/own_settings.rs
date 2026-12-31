//! The page for the port's own settings in the menu of the game, steered as a player does it, by keys and by pad.
//! `DUCK_DATA=<the disc's Data folder> cargo test --release -p duck-host --test own_settings -- --ignored`

use duck_game::between::Sources;
use duck_game::journey::{first_passage, Journey, Start};
use duck_game::level_start::read_from;
use duck_host::controls::{apply_pad, key, Layout, PadMemory, Part, RealPad};
use duck_host::glyph::Family;
use duck_host::own_buttons::{keep, OwnButtons};
use duck_host::own_settings;
use duck_host::record::{Play, Recorder};
use duck_seam::{Game, MenuLine, MenuRow, MenuValue, MenuWish, OwnMenu, StepCause, StepInput};
use duck_settings::{Preset, Settings};
use osp_engine::effects::OwnLine;
use osp_engine::voice::VoiceReport;
use osp_engine::world::World;

fn journey(level: &str, language: u8) -> Journey {
    let data = std::path::PathBuf::from(std::env::var("DUCK_DATA").expect("DUCK_DATA"));
    let films = data.parent().unwrap().join("Donald");
    let textures = read_from(&data, "Textures.cnt").unwrap();
    let sources = Sources {
        data: Box::new(move |path| read_from(&data, path)),
        films: Box::new(move |path| read_from(&films, path)),
        textures,
        speech: "english".into(),
    };
    Journey::begin(level, first_passage(7), Start { language, ..Start::default() }, sources).unwrap()
}

/// What a player presses, on either device.
#[derive(Clone, Copy, Debug, PartialEq)]
enum To {
    Up,
    Down,
    Left,
    Right,
    Take,
    Back,
    Escape,
}

struct Hand {
    journey: Journey,
    settings: Settings,
    layout: Layout,
    own_buttons: OwnButtons,
    /// Pressed besides, by its place.
    other_part: Option<Part>,
    other_key: Option<u8>,
    recorder: Recorder<Vec<u8>>,
    by_pad: bool,
    continues: Option<MenuLine>,
    wishes: usize,
    right_stick: i16,
    worlds: Vec<Option<World>>,
    steps: usize,
    sounds: usize,
    /// Lines for the player's file.
    kept: usize,
    /// Of the last step, as the game got it.
    input: StepInput,
}

impl Hand {
    /// In the options.
    fn new(level: &str, language: u8, by_pad: bool) -> Self {
        let mut hand = Self::in_the_menu(level, language, by_pad, None);
        hand.press(To::Down);
        hand.press(To::Take);
        hand.wait(150);
        hand
    }

    /// From the options.
    fn to_the_controls(&mut self) {
        (0..2).for_each(|_| self.press(To::Down));
        self.press(To::Take);
        self.wait(150);
    }

    fn in_the_menu(level: &str, language: u8, by_pad: bool, continues: Option<MenuLine>) -> Self {
        let recorder = Recorder::begin(vec![], &[("level", level.into())]).unwrap();
        let settings = Settings::new(Preset::Modern);
        let mut hand = Self { journey: journey(level, language), layout: settings.pad_layout.into(), own_buttons: OwnButtons::default(), other_part: None, other_key: None, settings, recorder, by_pad, continues, wishes: 0, right_stick: 0, worlds: vec![], steps: 0, sounds: 0, kept: 0, input: StepInput::default() };
        while hand.journey.level().is_none() {
            hand.step(None);
        }
        hand.wait(if level == "Menu" { 400 } else { 900 });
        if level == "Menu" {
            // The language that is chosen is the first; the texts stay in the one from the start only in a level.
            hand.press(To::Take);
            hand.wait(200);
        } else {
            hand.press(To::Escape);
            hand.wait(150);
        }
        hand
    }

    fn step(&mut self, to: Option<To>) {
        let mut input = StepInput::default();
        let mut keys: Vec<u8> = self.other_key.into_iter().collect();
        let mut pad = RealPad::default();
        self.other_part.iter().for_each(|part| pad.press(*part));
        if self.by_pad {
            pad.right = [self.right_stick, 0];
            match to {
                None => {}
                Some(To::Up) => pad.left = [0, -32000],
                Some(To::Down) => pad.press(Part::Down),
                Some(To::Left) => pad.press(Part::Left),
                Some(To::Right) => pad.left = [32000, 0],
                Some(To::Take) => pad.press(Part::South),
                Some(To::Back) => pad.press(Part::East),
                Some(To::Escape) => pad.press(Part::Start),
            }
        } else if let Some(to) = to {
            keys.push(match to {
                To::Up => 200,
                To::Down => 208,
                To::Left => 203,
                To::Right => 205,
                To::Take => 28,
                To::Back => 14,
                To::Escape => 1,
            });
        }
        let has_pad = self.by_pad || self.other_part.is_some();
        if let Some(has_changed) = self.own_buttons.listen(&keys, has_pad.then_some(&pad), &mut self.layout) {
            self.kept += if has_changed { keep(&self.layout, &mut self.settings).len() } else { 0 };
            (keys, pad) = (vec![], RealPad::default());
        }
        keys.iter().for_each(|k| input.press_key(self.layout.key(*k)));
        if has_pad {
            let s = &self.settings;
            apply_pad(&mut input, &pad, &mut PadMemory::default(), &self.layout, s.stick_rest, s.stick_camera);
        }
        let inner = self.own_buttons.page();
        let rows = if inner.is_some() { self.own_buttons.rows(&self.layout, Family::Xbox, |k| format!("K{k}")) } else { own_settings::rows(&self.settings) };
        let (wish, sounds) = self.journey.hear_menu(&mut input, &OwnMenu { rows: Some(&rows), inner, continues: self.continues, ..OwnMenu::default() });
        self.sounds += sounds.len();
        match wish {
            Some(MenuWish::Outer) => self.own_buttons.close(),
            Some(MenuWish::Change { row, .. }) if self.own_buttons.take(row, &mut self.layout) => {}
            Some(MenuWish::Change { row, more }) => own_settings::change(&mut self.settings, row, more),
            Some(MenuWish::LeaveMap) => unreachable!("not in this menu"),
            Some(MenuWish::Continue) => self.wishes += 1,
            None => {}
        }
        self.input = input;
        let cause = StepCause { input, step_ms: 16, picture: 1.0 / 60.0, lost_ms: 0, voices: VoiceReport::default(), now: Default::default(), can_write: true, own: Default::default() };
        self.recorder.note(&cause, None).unwrap();
        let stepped = self.journey.step(&cause);
        assert!(!stepped.end, "{:?}", stepped.broken);
        if self.steps % 25 == 0 {
            self.worlds.push(self.journey.level().map(|l| l.stage().world().clone()));
        }
        self.steps += 1;
    }

    fn wait(&mut self, steps: usize) {
        (0..steps).for_each(|_| self.step(None));
    }

    fn press(&mut self, to: To) {
        (0..6).for_each(|_| self.step(Some(to)));
        self.wait(40);
    }

    /// Our lines, and the one that sways.
    fn ours(&self) -> (Vec<String>, Option<String>) {
        let text = |l: &OwnLine| l.text.iter().map(|b| char::from(*b)).collect::<String>().trim_start_matches("/c:").trim_end().to_string();
        let own = self.journey.level().map(|l| l.own_lines()).unwrap_or_default();
        let sways: Vec<_> = own.iter().filter(|l| l.line.sways).map(text).collect();
        (own.iter().map(text).collect(), (!sways.is_empty()).then(|| sways.join(" ")))
    }

    /// The line of the game that sways.
    fn theirs(&self) -> Option<String> {
        let effects = &self.journey.level()?.stage().world().effects;
        let line = effects.lines.iter().find(|l| l.sways && l.opacity > 0)?;
        Some(String::from_utf8_lossy(&effects.texts[line.text?.index()].0).trim_start_matches("/c:").into())
    }

    fn is_at(&self, ours: &str, theirs: &str) {
        assert_eq!((self.ours().1.as_deref(), self.theirs().as_deref()), (Some(ours), Some(theirs)), "{:?}", self.ours().0);
    }

    /// The steps of the play again, without a word about our page.
    fn again(self, level: &str, language: u8) {
        let file = String::from_utf8(self.recorder.end().unwrap()).unwrap();
        let (mut again, mut worlds) = (journey(level, language), self.worlds.into_iter());
        let steps = Play::parse(&file).unwrap().steps;
        assert_eq!(steps.len(), self.steps);
        for (i, cause) in steps.iter().enumerate() {
            again.step(cause);
            if i % 25 == 0 {
                assert!(again.level().map(|l| l.stage().world()) == worlds.next().unwrap().as_ref(), "another world after step {i}");
            }
        }
    }
}

#[test]
#[ignore = "needs the disc"]
fn the_page_is_steered_like_the_games_own() {
    for (level, by_pad) in [("Menu", false), ("Menu", true), ("trail", false), ("trail", true)] {
        let mut hand = Hand::new(level, 0, by_pad);
        assert_eq!(hand.ours().0, ["/c:VIDEO", "/c:SOUND", "/c:CONTROL", "/c:LANGUAGE", "MORE"].map(|t| t.trim_start_matches("/c:")));
        hand.is_at("VIDEO", "VIDEO");
        (0..3).for_each(|_| hand.press(To::Down));
        hand.is_at("LANGUAGE", "LANGUAGE");
        assert_eq!(hand.sounds, 0, "the game has made its own");
        hand.press(To::Down);
        hand.is_at("MORE", "LANGUAGE");
        assert_eq!(hand.sounds, 1);
        hand.press(To::Down);
        hand.is_at("MORE", "LANGUAGE");
        hand.press(To::Up);
        hand.is_at("LANGUAGE", "LANGUAGE");
        hand.press(To::Up);
        hand.is_at("CONTROL", "CONTROL");
        (0..2).for_each(|_| hand.press(To::Down));
        hand.press(To::Take);
        hand.is_at("SPEECH ( 100% )", "LANGUAGE");
        hand.press(To::Left);
        hand.is_at("SPEECH ( 90% )", "LANGUAGE");
        (0..150).for_each(|_| hand.step(Some(To::Left)));
        hand.is_at("SPEECH ( 0% )", "LANGUAGE");
        hand.press(To::Up);
        for _ in 0..9 {
            hand.press(To::Down);
        }
        hand.is_at("MENU ON THE PLATES ( ON )", "LANGUAGE");
        hand.press(To::Take);
        hand.is_at("MENU ON THE PLATES ( OFF )", "LANGUAGE");
        assert!(!hand.settings.pause_on_plates);
        hand.press(To::Up);
        hand.is_at("SHADOWS ( ON )", "LANGUAGE");
        hand.press(To::Take);
        hand.is_at("SHADOWS ( OFF )", "LANGUAGE");
        assert!(!hand.settings.figure_shadows);
        hand.press(To::Up);
        hand.is_at("LOADING PICTURES ( OFF )", "LANGUAGE");
        hand.press(To::Take);
        hand.is_at("LOADING PICTURES ( 1 S )", "LANGUAGE");
        (0..5).for_each(|_| hand.press(To::Right));
        hand.is_at("LOADING PICTURES ( 6 S )", "LANGUAGE");
        assert_eq!((hand.settings.speech_volume.of_100(), hand.settings.loading_picture_seconds.0), (0, 6));

        // Whoever holds the key for longer does not leave the options, too.
        (0..120).for_each(|_| hand.step(Some(To::Escape)));
        hand.is_at("MORE", "LANGUAGE");
        hand.press(To::Take);
        (0..120).for_each(|_| hand.step(Some(To::Back)));
        hand.is_at("MORE", "LANGUAGE");
        (0..120).for_each(|_| hand.step(Some(To::Up)));
        hand.is_at("LANGUAGE", "LANGUAGE");
        hand.press(To::Down);
        // From the line the game goes back as from its own.
        hand.press(To::Back);
        hand.wait(150);
        assert_eq!((hand.ours().0.len(), hand.theirs().as_deref()), (0, Some("OPTIONS")));
        hand.again(level, 0);
    }
}

/// BUTTONS, KEYS and VIBRATION stand below the game's only line there, and that one still does what it did.
#[test]
#[ignore = "needs the disc"]
fn what_is_about_the_controls_stands_under_them() {
    for (level, by_pad) in [("Menu", false), ("Menu", true), ("trail", false), ("trail", true)] {
        let mut hand = Hand::new(level, 0, by_pad);
        hand.to_the_controls();
        assert_eq!(hand.ours().0, ["CONTROL", "CALIBRATION PAD", "BUTTONS", "KEYS", "VIBRATION", "100%"]);
        let places: Vec<f32> = hand.journey.level().unwrap().own_lines().iter().map(|l| l.line.place[1]).collect();
        assert_eq!(places, [150.0, 350.0, 500.0, 650.0, 800.0, 800.0]);
        hand.is_at("CALIBRATION PAD", "CALIBRATION PAD");
        hand.press(To::Up);
        hand.is_at("CALIBRATION PAD", "CALIBRATION PAD");
        assert_eq!(hand.sounds, 0);
        for (to, at, sounds) in [(To::Down, "BUTTONS", 1), (To::Down, "KEYS", 2), (To::Down, "VIBRATION ( 100% )", 3), (To::Down, "VIBRATION ( 100% )", 3), (To::Left, "VIBRATION ( 90% )", 3), (To::Take, "VIBRATION ( 100% )", 3), (To::Left, "VIBRATION ( 90% )", 3), (To::Up, "KEYS", 4), (To::Up, "BUTTONS", 5), (To::Left, "BUTTONS", 5)] {
            hand.press(to);
            hand.is_at(at, "CALIBRATION PAD");
            assert_eq!(hand.sounds, sounds);
        }
        assert_eq!(hand.settings.vibration.of_100(), 90);
        // Whoever holds the key for longer opens nothing on that page, and leaves only that page.
        (0..120).for_each(|_| hand.step(Some(To::Take)));
        hand.wait(40);
        assert_eq!(hand.ours().0[0], "BUTTONS");
        assert!(!hand.ours().0.iter().any(|l| l.contains("CONTROL") || l.contains('?')), "{:?}", hand.ours());
        (0..120).for_each(|_| hand.step(Some(To::Back)));
        hand.is_at("BUTTONS", "CALIBRATION PAD");
        (0..2).for_each(|_| hand.press(To::Up));
        hand.is_at("CALIBRATION PAD", "CALIBRATION PAD");
        hand.press(To::Take);
        hand.wait(100);
        assert!(hand.ours().0.is_empty());
        let world = hand.journey.level().unwrap().stage().world();
        let turn = world.text(119).flatten();
        assert!(world.effects.lines.iter().any(|l| l.opacity > 0 && l.text == turn), "the game asks to turn the pad");
        hand.again(level, 0);

        // From our line the game goes back as from its own.
        let mut hand = Hand::new(level, 0, by_pad);
        hand.to_the_controls();
        hand.press(To::Down);
        hand.press(To::Back);
        hand.wait(150);
        hand.is_at("CONTROL", "CONTROL");
        // The original's layout of a pad has nothing to choose.
        hand.settings.pad_layout = duck_settings::PadLayout::Original;
        hand.press(To::Take);
        hand.wait(150);
        assert_eq!(hand.ours().0, ["CONTROL", "CALIBRATION PAD", "KEYS", "VIBRATION", "100%"]);
        hand.again(level, 0);
    }
}

/// The right stick turns the camera only by what is in the recorded input, so it can be switched in the middle of a level.
#[test]
#[ignore = "needs the disc"]
fn a_play_in_which_the_right_stick_was_switched_is_the_same_again() {
    let mut hand = Hand::new("trail", 0, true);
    let leave = |hand: &mut Hand| {
        (0..4).for_each(|_| hand.press(To::Down));
        hand.press(To::Take);
        (0..2).for_each(|_| hand.press(To::Down));
        hand.press(To::Take);
        hand.press(To::Back);
        hand.press(To::Escape);
        hand.wait(150);
        assert!(!hand.journey.level().unwrap().stage().world().play.is_paused);
        hand.right_stick = 32000;
        let before = hand.journey.level().unwrap().stage().world().clone();
        hand.wait(100);
        let turned = hand.input.camera[0];
        hand.right_stick = 0;
        assert!(*hand.journey.level().unwrap().stage().world() != before);
        turned
    };
    assert_eq!(leave(&mut hand), 0, "switched off");
    assert!(!hand.settings.stick_camera);
    hand.press(To::Escape);
    hand.wait(150);
    hand.press(To::Down);
    hand.press(To::Take);
    hand.wait(150);
    assert!(leave(&mut hand) > 30000, "and on again");
    hand.again("trail", 0);
}

/// Every line in every language is on the screen, and all its letters are in the font.
#[test]
#[ignore = "needs the disc"]
fn the_page_fits_in_every_language() {
    for language in 0..10 {
        let mut hand = Hand::new("trail", language, false);
        if language == 0 { let e = &hand.journey.level().unwrap().stage().world().effects; println!("0: FONT {}", (0x21u8..=0xff).filter(|b| e.alphabets.get(usize::from(b - 0x20)).copied().flatten().is_some()).map(char::from).collect::<String>()); }
        (0..4).for_each(|_| hand.press(To::Down));
        let more = hand.ours().1.expect("our line");
        hand.press(To::Take);
        let fits = |hand: &Hand| {
            let level = hand.journey.level().unwrap();
            let effects = &level.stage().world().effects;
            for OwnLine { line, text, .. } in level.own_lines() {
                let is_centered = text.starts_with(b"/c:");
                let letters = text.iter().filter(|b| **b != b' ').count() as f32 + 0.6 * text.iter().filter(|b| **b == b' ').count() as f32;
                let end = line.place[0] + letters * line.letter_width();
                assert!(is_centered || line.place[0] >= 30.0 && end <= 975.0, "{language}: {} ends at {end}", String::from_utf8_lossy(&text));
                for byte in text.iter().skip(if is_centered { 3 } else { 0 }).filter(|b| **b != b' ') {
                    let shape = if *byte > 0xa0 { byte - 0x20 } else { byte.to_ascii_uppercase() };
                    assert!(effects.alphabets[usize::from(shape - 0x20)].is_some(), "{language}: no letter {}", char::from(*byte));
                }
            }
        };
        // Three stand under the controls.
        for _ in 3..own_settings::rows(&hand.settings).len() {
            fits(&hand);
            hand.press(To::Down);
        }
        println!("{language}: {more} {:?}", hand.ours().0);
        hand.press(To::Back);
        (0..2).for_each(|_| hand.press(To::Up));
        hand.press(To::Take);
        hand.wait(150);
        println!("{language}: {:?}", hand.ours().0);
        for page in [MenuRow::PadButtons, MenuRow::Keys] {
            hand.press(To::Down);
            fits(&hand);
            hand.press(To::Take);
            assert_eq!(hand.own_buttons.page(), Some(page), "{language}: {:?}", hand.ours());
            for _ in 0..hand.own_buttons.rows(&hand.layout, Family::PlayStation, |_| "L SHIFT".into()).len() {
                fits(&hand);
                hand.press(To::Down);
            }
            hand.press(To::Back);
        }
        hand.press(To::Down);
        fits(&hand);
        assert!(hand.ours().1.is_some_and(|l| l.ends_with("( 100% )")), "{language}");
    }
}

/// The player chooses a button and a key by pressing them, and goes on with them.
#[test]
#[ignore = "needs the disc"]
fn buttons_and_keys_are_chosen_by_pressing_them() {
    let mut hand = Hand::new("trail", 0, true);
    hand.to_the_controls();
    hand.press(To::Down);
    hand.press(To::Take);
    hand.is_at("JUMP ( A )", "CALIBRATION PAD");
    // Taken with A, and answered with Y.
    hand.press(To::Take);
    hand.is_at("JUMP ( ? )", "CALIBRATION PAD");
    hand.other_part = Some(Part::North);
    hand.wait(6);
    hand.is_at("JUMP ( Y )", "CALIBRATION PAD");
    hand.other_part = None;
    hand.wait(40);
    assert_eq!((hand.kept, hand.layout.pad.first(duck_host::controls::Control::Button(2))), (1, Some(Part::North)));
    // The usual one still takes a line. A trigger and the button for hitting change places.
    hand.press(To::Down);
    hand.press(To::Take);
    hand.other_part = Some(Part::Back);
    hand.wait(6);
    hand.other_part = None;
    hand.wait(40);
    hand.is_at("HIT, TALK ( VIEW )", "CALIBRATION PAD");
    hand.press(To::Back);
    hand.is_at("BUTTONS", "CALIBRATION PAD");
    assert_eq!(hand.own_buttons.page(), None);

    // The keys, on the keyboard.
    hand.by_pad = false;
    hand.press(To::Down);
    hand.press(To::Take);
    hand.is_at("UP ( K200 )", "CALIBRATION PAD");
    hand.press(To::Take);
    hand.other_key = Some(17);
    hand.wait(6);
    hand.other_key = None;
    hand.wait(40);
    hand.is_at("UP ( K17 )", "CALIBRATION PAD");
    hand.press(To::Down);
    // The new key moves the cursor as the old one does.
    hand.other_key = Some(17);
    hand.wait(6);
    assert!(hand.input == StepInput::default(), "the game hears nothing of our page");
    hand.other_key = None;
    hand.wait(40);
    hand.is_at("UP ( K17 )", "CALIBRATION PAD");
    // As at first.
    (0..8).for_each(|_| hand.press(To::Down));
    hand.is_at("AS AT FIRST ( ... )", "CALIBRATION PAD");
    hand.press(To::Take);
    assert!(hand.layout.keys.is_usual() && !hand.layout.pad.is_usual());
    // Escape leaves this page, then the other one, then the game's.
    hand.press(To::Escape);
    hand.is_at("KEYS", "CALIBRATION PAD");
    assert!(own_settings::rows(&hand.settings).contains(&(MenuRow::Keys, MenuValue::Leads)) && hand.layout.key(key::JUMP) == key::JUMP);
    hand.again("trail", 0);
}

/// The page has room for seven; with more the list goes along with the cursor.
#[test]
#[ignore = "needs the disc"]
fn a_longer_list_moves_with_the_cursor() {
    let mut hand = Hand::new("trail", 0, false);
    (0..4).for_each(|_| hand.press(To::Down));
    hand.press(To::Take);
    let mut rows = own_settings::rows(&hand.settings);
    // Those are on another page.
    rows.retain(|r| r.1 != MenuValue::Leads && r.0 != MenuRow::Vibration);
    rows = rows.repeat(2);
    rows.truncate(12);
    let mut input = StepInput::default();
    // One title, and two lines for each row: its name and what it is. Dots say that there is more above or below.
    let mut seen = vec![];
    for step in 0..2 * rows.len() {
        for held in [true, false] {
            input = StepInput::default();
            if held {
                input.press_key(if step < rows.len() { 208 } else { 200 });
            }
            hand.journey.hear_menu(&mut input, &OwnMenu { rows: Some(&rows), continues: None, ..OwnMenu::default() });
        }
        let level = hand.journey.level().unwrap();
        let own = level.own_lines();
        let dots: Vec<bool> = own.iter().filter(|l| l.text == b"/c:...").map(|l| l.line.place[1] < 500.0).collect();
        assert_eq!(own.len(), 1 + 2 * 7 + dots.len());
        assert_eq!(own.iter().filter(|l| l.line.sways).count(), 2, "the cursor is always there");
        assert!(own.iter().all(|l| (100.0..960.0).contains(&l.line.place[1])));
        seen.push(dots);
    }
    assert_eq!(input, StepInput::default());
    let both = vec![true, false];
    assert_eq!((&seen[0], &seen[6], &seen[rows.len() - 2], &seen[2 * rows.len() - 1]), (&vec![false], &both, &vec![true], &vec![false]));
}

#[test]
#[ignore = "needs the disc"]
fn continue_stands_above_new_game() {
    for by_pad in [false, true] {
        let mut hand = Hand::in_the_menu("Menu", 0, by_pad, Some(MenuLine::Ready { begins: true }));
        assert_eq!(hand.ours().0, ["CONTINUE", "NEW GAME", "LOAD", "DELETE", "OPTIONS", "EXIT"]);
        hand.is_at("CONTINUE", "NEW GAME");
        assert_eq!(hand.sounds, 0, "it stands there from the beginning");
        hand.press(To::Up);
        hand.is_at("CONTINUE", "NEW GAME");
        hand.press(To::Down);
        hand.is_at("NEW GAME", "NEW GAME");
        hand.press(To::Up);
        hand.is_at("CONTINUE", "NEW GAME");
        // Whoever holds the key asks once, and the game does not begin a new game.
        (0..200).for_each(|_| hand.step(Some(To::Take)));
        hand.wait(100);
        hand.is_at("CONTINUE", "NEW GAME");
        assert_eq!(hand.wishes, 1);
        // Back from the options the game's cursor stands on them, and ours stays away.
        (0..2).for_each(|_| hand.press(To::Down));
        hand.is_at("OPTIONS", "OPTIONS");
        hand.press(To::Take);
        hand.wait(150);
        hand.press(To::Back);
        hand.wait(150);
        hand.is_at("OPTIONS", "OPTIONS");
        hand.again("Menu", 0);
    }
}

#[test]
#[ignore = "needs the disc"]
fn continue_can_be_faint_or_missing_and_is_in_no_level() {
    let mut hand = Hand::in_the_menu("Menu", 0, false, Some(MenuLine::Faint));
    hand.is_at("NEW GAME", "NEW GAME");
    hand.press(To::Up);
    hand.is_at("NEW GAME", "NEW GAME");
    let faint = hand.journey.level().unwrap().own_lines()[0].line.opacity;
    assert!(faint < 255);
    let hand = Hand::in_the_menu("Menu", 0, false, Some(MenuLine::Ready { begins: false }));
    hand.is_at("NEW GAME", "NEW GAME");
    let hand = Hand::in_the_menu("Menu", 0, false, None);
    assert_eq!((hand.ours().0.len(), hand.theirs().as_deref()), (0, Some("NEW GAME")));
    let hand = Hand::in_the_menu("trail", 0, false, Some(MenuLine::Ready { begins: true }));
    assert_eq!((hand.ours().0.len(), hand.theirs().as_deref()), (0, Some("RESUME GAME")));
}
