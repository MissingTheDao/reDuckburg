//! The page on which the player chooses a language. The game shows it whenever the program starts. Whoever has chosen already can have it
//! passed over: then the language that they chose is taken for them.
//!
//! Like [`early_jump`](crate::early_jump) this works on what goes into a step, before that is recorded: the game sees a player who presses
//! Return as soon as the page is there. So a recorded play needs nothing of this when it is played again. Until the menu is there the
//! picture stays black; no step of the game knows of that.

use duck_seam::StepInput;
use osp_engine::world::World;

const RETURN: u8 = 28;

/// Numbers of the texts in its lines, from top to bottom: the names of the languages, in the order in which the game counts them. They are
/// the same whatever language is set, and on no other page. The menu has two such pages and shows one of them.
const PAGES: [[i32; 5]; 2] = [names(22), names(27)];

const fn names(first: i32) -> [i32; 5] {
    let first = World::FIRST_COMMON_TEXT + first;
    [first, first + 1, first + 2, first + 3, first + 4]
}

/// So many steps, two seconds, may pass from the beginning of the level until the menu is there. Then the page is shown after all.
const PATIENCE: u32 = 120;

/// The lines of the page, by their places among the lines on the screen, and the language of the first one.
fn page(world: &World) -> Option<([usize; 5], u8)> {
    let lines = &world.effects.lines;
    let shown = |number| {
        let text = world.text(number)??;
        lines.iter().position(|line| line.opacity > 0 && line.text == Some(text))
    };
    (0..).zip(PAGES).find_map(|(n, names)| {
        let [a, b, c, d, e] = names.map(shown);
        Some(([a?, b?, c?, d?, e?], 5 * n))
    })
}

pub fn is_shown(world: &World) -> bool {
    page(world).is_some()
}

/// The language on whose line the player stands.
pub fn selected(world: &World) -> Option<u8> {
    let (lines, first) = page(world)?;
    (first..).zip(lines).find(|(_, at)| world.effects.lines[*at].sways).map(|(language, _)| language)
}

/// Whether the menu shows something else.
fn is_past(world: &World) -> bool {
    !is_shown(world) && world.effects.lines.iter().any(|line| line.opacity > 0 && line.text.is_some())
}

/// Nothing is held that a menu listens to.
fn is_idle(input: &StepInput) -> bool {
    /// From here on a stick moves the cursor.
    const HALF_WAY: u16 = 16384;
    let pad = input.pad.unwrap_or_default();
    (0..=u8::MAX).all(|key| !input.key(key)) && pad.buttons == 0 && pad.axes.iter().all(|axis| axis.unsigned_abs() < HALF_WAY)
}

/// The player takes the line on which they stand.
fn takes(input: &StepInput) -> bool {
    const OK: u8 = 2;
    input.key(RETURN) || input.pad.is_some_and(|pad| pad.is_down(OK))
}

/// How far the page is passed over, once for each start of the program.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Passing {
    /// Nobody has asked for it.
    #[default]
    NotAsked,
    /// `steps`: since the level began. `is_idle`: the player held nothing in the last one.
    Waits { steps: u32, is_idle: bool },
    /// The game has seen Return, from here or from the player. It takes a moment until the page goes.
    Pressed { steps: u32 },
    /// The menu is there, or the page stays for the player.
    Over,
}

impl Passing {
    /// Before each step, with what the player does in it. `world`: of the level with the page, as soon as that is there. `chosen`: the
    /// language that the player had chosen before.
    pub fn hear(&mut self, world: Option<&World>, chosen: u8, input: &mut StepInput) {
        let is_idle = is_idle(input);
        let Some(world) = world else {
            if matches!(self, Self::NotAsked | Self::Waits { .. }) {
                *self = Self::Waits { steps: 0, is_idle };
            }
            return;
        };
        if *self == Self::NotAsked {
            *self = Self::Waits { steps: 0, is_idle: false };
        }
        let is_other = selected(world).is_some_and(|language| language != chosen);
        *self = match *self {
            // Whoever goes to another line wants to choose.
            Self::Waits { .. } | Self::Pressed { .. } if is_other || is_past(world) => Self::Over,
            Self::Waits { steps, .. } | Self::Pressed { steps } if steps >= PATIENCE => Self::Over,
            // The player was faster. A second press could take the first line of the menu.
            Self::Waits { steps, is_idle: true } if takes(input) => Self::Pressed { steps: steps + 1 },
            // Only a new press counts for the game, and none that the player has begun gets lost.
            Self::Waits { steps, is_idle: true } if is_idle && selected(world) == Some(chosen) => {
                input.press_key(RETURN);
                Self::Pressed { steps: steps + 1 }
            }
            Self::Waits { steps, .. } => Self::Waits { steps: steps + 1, is_idle },
            Self::Pressed { steps } => Self::Pressed { steps: steps + 1 },
            other => other,
        };
    }

    /// Whether the picture stays black.
    pub fn hides(&self, world: &World) -> bool {
        matches!(self, Self::Waits { .. } | Self::Pressed { .. }) && !is_past(world)
    }

    /// It is too late for it: another level has begun.
    pub fn end(&mut self) {
        *self = Self::Over;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use osp_engine::effects::{Line, Text};
    use osp_engine::world::Clock;
    use osp_image::Id;

    /// The game's page with the languages from `first` on, or its menu.
    fn world() -> World {
        let mut world = World::empty(Clock::default(), crate::stage::steady_random());
        let mut texts = |count: u32| -> Vec<Option<Id<Text>>> {
            let one = |n| {
                world.effects.texts.push(Text(format!("text {n}").into_bytes()));
                Some(Id::new(world.effects.texts.len() as u32 - 1))
            };
            (0..count).map(one).collect()
        };
        let (own, common) = (texts(100), texts(35));
        world.languages = vec![own; 10];
        world.common_texts = common;
        world
    }

    fn show(world: &mut World, numbers: &[i32], cursor: usize) {
        world.effects.lines.iter_mut().for_each(|line| *line = Line::default());
        for (i, number) in numbers.iter().enumerate() {
            world.effects.lines[i] = Line { text: world.text(*number).unwrap(), opacity: 255, sways: i == cursor, ..Line::default() };
        }
    }

    const MENU: [i32; 3] = [96, 97, 98];

    fn held(keys: &[u8]) -> StepInput {
        let mut input = StepInput::default();
        keys.iter().for_each(|key| input.press_key(*key));
        input
    }

    /// Whether Return is pressed for a player who does nothing.
    fn presses(passing: &mut Passing, world: &World, chosen: u8) -> bool {
        let mut input = StepInput::default();
        passing.hear(Some(world), chosen, &mut input);
        assert!(input == StepInput::default() || input == held(&[RETURN]), "{input:?}");
        input.key(RETURN)
    }

    #[test]
    fn return_is_pressed_once_on_the_language_that_was_chosen() {
        for (chosen, page) in (0..5).map(|l| (l, 0)).chain((5..10).map(|l| (l, 1))) {
            let mut world = world();
            let mut passing = Passing::default();
            assert!(!passing.hides(&world), "nobody has asked");
            passing.hear(None, chosen, &mut StepInput::default());
            // The level is there, and in the next step its page.
            assert!(passing.hides(&world) && !presses(&mut passing, &world, chosen));
            show(&mut world, &PAGES[page], usize::from(chosen) % 5);
            assert_eq!(selected(&world), Some(chosen));
            assert!(presses(&mut passing, &world, chosen));
            assert!(!presses(&mut passing, &world, chosen) && passing.hides(&world));
            show(&mut world, &MENU, 0);
            assert!(!passing.hides(&world), "at once");
            assert!(!presses(&mut passing, &world, chosen));
            assert_eq!(passing, Passing::Over);
            // Under the options it is a page like any other.
            show(&mut world, &PAGES[page], usize::from(chosen) % 5);
            assert!(!presses(&mut passing, &world, chosen) && !passing.hides(&world));
        }
    }

    #[test]
    fn another_line_or_no_line_is_left_alone() {
        let mut world = world();
        show(&mut world, &PAGES[0], 0);
        let mut passing = Passing::Waits { steps: 0, is_idle: true };
        assert!(!presses(&mut passing, &world, 7), "the page does not have it");
        assert_eq!((passing, passing.hides(&world)), (Passing::Over, false));
        // Nobody stands on a line.
        show(&mut world, &PAGES[0], 9);
        let mut passing = Passing::Waits { steps: 0, is_idle: true };
        let steps = (0..1000).take_while(|_| !presses(&mut passing, &world, 0) && passing.hides(&world)).count();
        assert_eq!(steps, PATIENCE as usize, "then the page is shown");
        // The page never comes.
        let nothing = self::world();
        let mut passing = Passing::default();
        let steps = (0..1000).take_while(|_| !presses(&mut passing, &nothing, 0) && passing.hides(&nothing)).count();
        assert_eq!(steps, PATIENCE as usize);
    }

    #[test]
    fn what_the_player_holds_comes_first() {
        let mut world = world();
        show(&mut world, &PAGES[0], 2);
        let mut passing = Passing::default();
        // Return still from the film before.
        for _ in 0..10 {
            let mut input = held(&[RETURN]);
            passing.hear(Some(&world), 2, &mut input);
            assert_eq!(input, held(&[RETURN]));
        }
        assert!(!presses(&mut passing, &world, 2), "the game has to see that it was let go of");
        assert!(presses(&mut passing, &world, 2));
        // They go down before that.
        let mut passing = Passing::Waits { steps: 3, is_idle: true };
        let mut input = held(&[208]);
        passing.hear(Some(&world), 2, &mut input);
        assert_eq!(input, held(&[208]));
        show(&mut world, &PAGES[0], 3);
        assert!(!presses(&mut passing, &world, 2) && !passing.hides(&world), "now they choose");
    }

    #[test]
    fn a_player_who_was_faster_is_enough() {
        let mut world = world();
        let mut passing = Passing::default();
        passing.hear(None, 2, &mut StepInput::default());
        // In the first step of the level, before the page is seen.
        passing.hear(Some(&world), 2, &mut held(&[RETURN]));
        show(&mut world, &PAGES[0], 2);
        for _ in 0..10 {
            assert!(!presses(&mut passing, &world, 2) && passing.hides(&world));
        }
        show(&mut world, &MENU, 0);
        assert!(!passing.hides(&world));
    }

    #[test]
    fn a_stick_at_rest_holds_nothing() {
        let pad = |x: i16, buttons: u32| {
            let mut input = StepInput::default();
            input.pad = Some(duck_seam::GamePad { axes: [x, 300, -200], buttons });
            input
        };
        assert!(is_idle(&StepInput::default()) && is_idle(&pad(-900, 0)));
        assert!(!is_idle(&pad(i16::MIN, 0)) && !is_idle(&pad(0, 2)) && !is_idle(&held(&[200])));
    }
}
