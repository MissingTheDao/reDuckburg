//! Our own meaning for the game's page of the graphics. It offers three sizes, LOW, MEDIUM and HIGH, of which the greatest is 1024x768. With
//! [`Screen::ours`](osp_engine::session::Screen::ours) its three lines are the size in numbers, full screen and widescreen instead. The page itself, its cursor, keys and
//! sounds stay the game's. Other words are only put in while a picture is drawn, so no step of the game knows of them.

use duck_seam::{ScreenWish, StepInput};
use osp_engine::draw::ScreenState;
use osp_engine::effects::Exchanged;
use osp_engine::world::World;

/// Numbers of the game's texts in its three lines, from top to bottom. They are the same in every language, and on no other page.
pub const LINES: [i32; 3] = [128, 129, 130];

/// What the three lines say here. The font has no large letters with accents of their own: small ones look like large ones.
struct Words {
    automatic: &'static str,
    fullscreen: &'static str,
    widescreen: &'static str,
    on_off: [&'static str; 2],
}

/// In the order in which the game counts them.
const LANGUAGES: [Words; 10] = [
    Words { automatic: "Automatic", fullscreen: "Full screen", widescreen: "Widescreen", on_off: ["On", "Off"] },
    Words { automatic: "Automatique", fullscreen: "Plein écran", widescreen: "écran large", on_off: ["Oui", "Non"] },
    Words { automatic: "Automática", fullscreen: "Pant. completa", widescreen: "Panorámica", on_off: ["Sí", "No"] },
    Words { automatic: "Automatica", fullscreen: "Schermo intero", widescreen: "Panoramica", on_off: ["Sì", "No"] },
    Words { automatic: "Automatisch", fullscreen: "Vollbild", widescreen: "Breitbild", on_off: ["Ein", "Aus"] },
    Words { automatic: "Automatisk", fullscreen: "Fullskärm", widescreen: "Bredbild", on_off: ["På", "Av"] },
    Words { automatic: "Automatisk", fullscreen: "Fuld skærm", widescreen: "Bredformat", on_off: ["Til", "Fra"] },
    Words { automatic: "Automatisk", fullscreen: "Fullskjerm", widescreen: "Bredformat", on_off: ["På", "Av"] },
    Words { automatic: "Automaattinen", fullscreen: "Koko näyttö", widescreen: "Laajakuva", on_off: ["Päällä", "Pois"] },
    Words { automatic: "Automatisch", fullscreen: "Volledig scherm", widescreen: "Breedbeeld", on_off: ["Aan", "Uit"] },
];

/// The game's texts have one byte for each letter.
fn bytes(text: &str) -> Vec<u8> {
    text.chars().map(|c| u8::try_from(u32::from(c)).expect("a letter of the game")).collect()
}

/// The tags before the word, and the word.
fn parts(text: &[u8]) -> (&[u8], &[u8]) {
    text.split_at(text.iter().rposition(|b| *b == b':').map_or(0, |at| at + 1))
}

/// Which lines on the screen are the three of the page, if it is there. The game shows the texts of the language that is set.
fn page(world: &World) -> Option<[usize; 3]> {
    let shown = |number| {
        let text = world.text(number)??;
        world.effects.lines.iter().position(|line| line.opacity > 0 && line.text == Some(text))
    };
    let [a, b, c] = LINES.map(shown);
    Some([a?, b?, c?])
}

fn words(world: &World) -> &'static Words {
    LANGUAGES.get(usize::from(world.session.language)).unwrap_or(&LANGUAGES[0])
}

/// Notes what left and right do on the first line. Up, down and taking are the game's.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sideways {
    /// -1 left, 1 right.
    held: i8,
}

impl Sideways {
    pub fn note(&mut self, world: &World, input: &StepInput) -> Option<ScreenWish> {
        const LEFT: u8 = 203;
        const RIGHT: u8 = 205;
        const HALF_WAY: i16 = 16384;
        let x = input.pad.map_or(0, |pad| pad.axes[0]);
        let held = i8::from(input.key(RIGHT) || x > HALF_WAY) - i8::from(input.key(LEFT) || x < -HALF_WAY);
        let before = std::mem::replace(&mut self.held, held);
        let is_new = held != 0 && held != before;
        let lines = page(world).filter(|_| is_new)?;
        // The line that the player stands on moves.
        world.effects.lines[lines[0]].sways.then_some(if held > 0 { ScreenWish::Larger } else { ScreenWish::Smaller })
    }
}

/// What taking one of the three lines asks for.
pub fn taken(line: usize) -> Option<ScreenWish> {
    [ScreenWish::Larger, ScreenWish::Fullscreen, ScreenWish::Widescreen].get(line).copied()
}

fn texts(words: &Words, state: &ScreenState) -> [String; 3] {
    let [w, h] = state.size;
    let size = format!("{w}x{h}");
    let which = |on: bool| words.on_off[usize::from(!on)];
    [
        if state.is_automatic { words.automatic.into() } else { size },
        format!("{} {}", words.fullscreen, which(state.is_fullscreen)),
        format!("{} {}", words.widescreen, which(state.is_wide)),
    ]
}

/// How much smaller the letters are than the game's, so that the longest line of a language ends within the original's screen. `left` is
/// where the lines begin, in thousandths of its width, `letter` how wide a letter is.
fn shrunk(words: &Words, left: f32, letter: f32) -> f32 {
    /// Room for the bracket behind it.
    const BRACKET: usize = 2;
    const RIGHT: f32 = 985.0;
    // Only the first line has brackets.
    let long = |text: &String, i: usize| text.chars().count() + if i == 0 { BRACKET } else { 0 };
    // Neither word of "on" and "off" is the longer one in every language.
    let states = [(false, false), (false, true), (true, false), (true, true)];
    let states = states.map(|(is_automatic, on)| ScreenState { size: [3840, 2160], is_automatic, is_fullscreen: on, is_wide: on });
    let longest = states.iter().flat_map(|state| texts(words, state)).enumerate().map(|(i, t)| long(&t, i % 3)).max().unwrap_or(1);
    ((RIGHT - left) / (longest as f32 * letter)).min(1.0)
}

/// What to write in place of a line while the page is on the screen.
pub fn exchanged(world: &World, state: &ScreenState) -> Vec<(usize, Exchanged)> {
    let Some(lines) = page(world) else { return vec![] };
    let (effects, words) = (&world.effects, words(world));
    let new = texts(words, state);
    lines
        .into_iter()
        .zip(new)
        .enumerate()
        .map(|(i, (at, text))| {
            let line = &effects.lines[at];
            let tags = parts(&effects.texts[line.text.expect("the page has one").index()].0).0.to_vec();
            // The font has no arrows; brackets say that there is more to the left and right.
            let has_brackets = i == 0 && line.sways;
            let text = if has_brackets { format!("( {text} )") } else { text };
            let part = shrunk(words, line.place[0], line.letter_width());
            (at, Exchanged { text: [tags, bytes(&text)].concat(), part, letters_before: if has_brackets { 2 } else { 0 } })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use osp_engine::effects::{Line, Text};
    use osp_engine::world::Clock;
    use osp_image::Id;

    const LOW: i32 = LINES[0];
    const MEDIUM: i32 = LINES[1];
    const HIGH: i32 = LINES[2];

    /// A menu with these lines, by the numbers of their texts. In our disc every language has its own words for them; here a text says only
    /// its language and number.
    fn with(language: u8, lines: &[(i32, u8, bool)]) -> World {
        let mut world = World::empty(Clock::default(), crate::stage::steady_random());
        world.session.language = language;
        for language in 0..10 {
            let texts = (0..140).map(|number| {
                let id = Id::new(world.effects.texts.len() as u32);
                world.effects.texts.push(Text(format!("/o200:text {number} of {language}").into_bytes()));
                Some(id)
            });
            let texts = texts.collect();
            world.languages.push(texts);
        }
        for (i, (number, opacity, sways)) in lines.iter().enumerate() {
            world.effects.lines[i] = Line {
                text: world.text(*number).unwrap(),
                opacity: *opacity,
                sways: *sways,
                place: [600.0, 300.0 + 80.0 * i as f32],
                height: 20.0,
                ..Line::default()
            };
        }
        world
    }

    fn the_page(language: u8) -> World {
        with(language, &[(LOW, 255, true), (MEDIUM, 255, false), (HIGH, 255, false)])
    }

    const STATE: ScreenState = ScreenState { size: [2560, 1072], is_automatic: false, is_fullscreen: true, is_wide: false };

    #[test]
    fn every_language_has_its_page() {
        for (language, words) in (0..).zip(&LANGUAGES) {
            // Another line of the menu stands before them.
            let world = with(language, &[(118, 255, false), (LOW, 255, true), (MEDIUM, 255, false), (HIGH, 255, false)]);
            let new = exchanged(&world, &STATE);
            let texts: Vec<_> = new.iter().map(|(at, e)| (*at, e.text.clone())).collect();
            let line = |word: &str, which: usize| bytes(&format!("/o200:{word} {}", words.on_off[which]));
            assert_eq!(texts[0], (1, b"/o200:( 2560x1072 )".to_vec()), "in the colour of the line");
            assert_eq!(texts[1], (2, line(words.fullscreen, 0)));
            assert_eq!(texts[2], (3, line(words.widescreen, 1)));
        }
    }

    #[test]
    fn other_pages_stay_as_they_are() {
        assert_eq!(exchanged(&with(0, &[(LOW, 255, true), (MEDIUM, 0, false), (HIGH, 255, false)]), &STATE), []);
        assert_eq!(exchanged(&with(0, &[(96, 255, true), (97, 255, false), (108, 255, false)]), &STATE), []);
    }

    #[test]
    fn the_lines_of_a_language_have_letters_of_one_size_and_end_on_the_screen() {
        for (language, which) in (0..10).flat_map(|l| (0..8).map(move |which| (l, which))) {
            let world = the_page(language);
            let [is_automatic, is_fullscreen, is_wide] = [1, 2, 4].map(|bit| which & bit != 0);
            let new = exchanged(&world, &ScreenState { size: [3840, 2160], is_automatic, is_fullscreen, is_wide });
            assert!(new.windows(2).all(|w| w[0].1.part == w[1].1.part));
            assert!(new[0].1.part <= 1.0);
            for (at, e) in new {
                let line = &world.effects.lines[at];
                let end = line.place[0] + (parts(&e.text).1.len() - e.letters_before) as f32 * line.letter_width() * e.part;
                assert!(end <= 1000.0, "{end}: {}", String::from_utf8_lossy(&e.text));
            }
        }
    }

    #[test]
    fn german_is_larger_than_spanish() {
        let part = |w: &Words| shrunk(w, 600.0, 42.0);
        assert!(part(&LANGUAGES[4]) > 1.2 * part(&LANGUAGES[2]), "{} {}", part(&LANGUAGES[4]), part(&LANGUAGES[2]));
    }

    #[test]
    fn left_and_right_count_once_and_only_on_the_first_line() {
        let press = |key: u8| {
            let mut input = StepInput::default();
            input.press_key(key);
            input
        };
        let mut sideways = Sideways::default();
        // In a language for which this page had no words before.
        let first = the_page(8);
        let second = with(8, &[(LOW, 255, false), (MEDIUM, 255, true), (HIGH, 255, false)]);
        assert_eq!(sideways.note(&first, &press(205)), Some(ScreenWish::Larger));
        assert_eq!(sideways.note(&first, &press(205)), None, "held");
        assert_eq!(sideways.note(&first, &press(203)), Some(ScreenWish::Smaller));
        assert_eq!(sideways.note(&first, &StepInput::default()), None);
        assert_eq!(sideways.note(&second, &press(205)), None);
    }
}
