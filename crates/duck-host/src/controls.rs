//! From a pad in the player's hands to what the game reads.
//!
//! The game knows two devices: a keyboard of 256 scan codes and a pad with numbered buttons, a hat and axes. What a key or
//! button *means* is in the game's own data (its list of actions), so the port does not change it there. Instead a
//! [`PadLayout`] says which numbered button or key each part of a real pad presses. The same table, read backwards, tells
//! which picture belongs into a prompt.

use duck_seam::{GamePad, StepInput};
use duck_settings::{PadLayout, Settings};
use retro_pads::assign::Table;

/// A part of a pad by its place, whatever is printed on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    South,
    East,
    West,
    North,
    LeftShoulder,
    RightShoulder,
    LeftTrigger,
    RightTrigger,
    Back,
    Start,
    LeftStickPress,
    RightStickPress,
    Up,
    Down,
    Left,
    Right,
    LeftStick,
    RightStick,
}

/// One reading of a real pad. Sticks are -32768..=32767 with y down, triggers 0..=32767.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RealPad {
    pub left: [i16; 2],
    pub right: [i16; 2],
    pub triggers: [i16; 2],
    pressed: u32,
}

/// Trigger travel that counts as pressed when the trigger stands for a button.
const TRIGGER_PRESSED: i16 = 0x3fff;

impl RealPad {
    pub fn press(&mut self, part: Part) {
        self.pressed |= 1 << part as u32;
    }

    /// Both sticks, both triggers, and what is pressed as bits, for a record.
    pub fn numbers(&self) -> [i64; 7] {
        let [[a, b], [c, d], [e, f]] = [self.left, self.right, self.triggers];
        [a.into(), b.into(), c.into(), d.into(), e.into(), f.into(), self.pressed.into()]
    }

    pub fn release(&mut self, part: Part) {
        self.pressed &= !(1 << part as u32);
    }

    /// All that is pressed, as bits. Triggers count, sticks do not.
    pub fn buttons(&self) -> u32 {
        let trigger = |part: Part| u32::from(self.is_down(part)) << part as u32;
        self.pressed | trigger(Part::LeftTrigger) | trigger(Part::RightTrigger)
    }

    /// As if these were not pressed.
    pub fn hide(&mut self, buttons: u32) {
        self.pressed &= !buttons;
        for (part, travel) in [Part::LeftTrigger, Part::RightTrigger].into_iter().zip(&mut self.triggers) {
            if buttons & 1 << part as u32 != 0 {
                *travel = 0;
            }
        }
    }

    pub fn is_down(&self, part: Part) -> bool {
        match part {
            Part::LeftTrigger => self.triggers[0] > TRIGGER_PRESSED,
            Part::RightTrigger => self.triggers[1] > TRIGGER_PRESSED,
            _ => self.pressed & (1 << part as u32) != 0,
        }
    }
}

/// Something the game's action list can ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Control {
    /// PC scan code.
    Key(u8),
    /// Numbered from 1.
    Button(u8),
    Axis(Axis),
    /// The port's own camera, to the left or to the right, as far as the right stick does.
    Turn(Side),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Axis {
    X,
    Y,
    /// Both triggers on one axis: the left one pulls it up, the right one down.
    Triggers,
}

pub mod key {
    //! Scan codes the port itself needs.
    pub const ESCAPE: u8 = 1;
    pub const I: u8 = 23;
    pub const LEFT_SHIFT: u8 = 42;
    pub const LEFT_CONTROL: u8 = 29;
    pub const RETURN: u8 = 28;
    pub const BACKSPACE: u8 = 14;
    pub const UP: u8 = 200;
    pub const DOWN: u8 = 208;
    pub const LEFT: u8 = 203;
    pub const RIGHT: u8 = 205;
    /// V and B, the first of those that jump and hit.
    pub const JUMP: u8 = 47;
    pub const HIT: u8 = 48;
}

/// The pad as the game's makers had it: buttons in the order the system numbers them.
const ORIGINAL: &[(Part, Control)] = &[
    (Part::South, Control::Button(1)),
    (Part::East, Control::Button(2)),
    (Part::West, Control::Button(3)),
    (Part::North, Control::Button(4)),
    (Part::LeftShoulder, Control::Button(5)),
    (Part::RightShoulder, Control::Button(6)),
    (Part::Back, Control::Button(7)),
    (Part::Start, Control::Button(8)),
    (Part::LeftStickPress, Control::Button(9)),
    (Part::RightStickPress, Control::Button(10)),
    (Part::LeftTrigger, Control::Axis(Axis::Triggers)),
    (Part::RightTrigger, Control::Axis(Axis::Triggers)),
];

/// Jump and "ok" are the game's button 2, hit and "back" its button 1: so the lower button jumps and confirms, and both
/// buttons beside it hit and go back. The shoulders turn the camera as the right stick does: the game has nothing for them. The pad alone
/// reaches every command.
/// The first line of a control is the one shown in prompts.
const MODERN: &[(Part, Control)] = &[
    (Part::South, Control::Button(2)),
    (Part::West, Control::Button(1)),
    (Part::East, Control::Button(1)),
    (Part::LeftShoulder, Control::Turn(Side::Left)),
    (Part::RightShoulder, Control::Turn(Side::Right)),
    (Part::LeftTrigger, Control::Button(5)),
    (Part::RightTrigger, Control::Key(key::LEFT_SHIFT)),
    (Part::Start, Control::Key(key::ESCAPE)),
    (Part::Back, Control::Key(key::I)),
];

/// The keys of the game that a player may want elsewhere, each with the one that it stands for. The first of several is the one to show.
const KEYS: &[(u8, u8)] = &[
    (key::UP, key::UP),
    (key::DOWN, key::DOWN),
    (key::LEFT, key::LEFT),
    (key::RIGHT, key::RIGHT),
    (key::JUMP, key::JUMP),
    (30, key::JUMP),
    (45, key::JUMP),
    (key::HIT, key::HIT),
    (57, key::HIT),
    (46, key::HIT),
    (31, key::HIT),
    (key::LEFT_CONTROL, key::LEFT_CONTROL),
    (key::LEFT_SHIFT, key::LEFT_SHIFT),
];

/// What everything that the player can press does.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub kind: PadLayout,
    pub pad: Table<Part, Control>,
    /// From keys to those that the game knows.
    pub keys: Table<u8, u8>,
}

impl From<PadLayout> for Layout {
    /// As it is before a player changes it.
    fn from(kind: PadLayout) -> Self {
        let pad = match kind {
            PadLayout::Original => ORIGINAL,
            PadLayout::Modern => MODERN,
        };
        Self { kind, pad: Table::new(pad), keys: Table::new(KEYS) }
    }
}

impl Layout {
    /// With what the player has chosen. What cannot be read stays as usual, and is told.
    pub fn of(settings: &Settings) -> (Self, Vec<String>) {
        let mut layout = Self::from(settings.pad_layout);
        let mut problems = vec![];
        if layout.kind == PadLayout::Modern {
            if let Err(why) = layout.pad.read(&settings.pad_buttons.0, Part::named, Control::named) {
                problems.push(format!("pad_buttons: {why:?}"));
            }
        }
        if let Err(why) = layout.keys.read(&settings.keys.0, |k| k.parse().ok(), |w| KEY_NAMES.iter().find(|n| n.0 == w).map(|n| n.1)) {
            problems.push(format!("keys: {why:?}"));
        }
        (layout, problems)
    }

    pub fn written_pad(&self) -> String {
        self.pad.write(|p| p.name().into(), Control::name)
    }

    pub fn written_keys(&self) -> String {
        self.keys.write(|k| k.to_string(), |k| KEY_NAMES.iter().find(|n| n.1 == k).expect("each has a name").0)
    }

    /// What the game hears for a key.
    pub fn key(&self, code: u8) -> u8 {
        if self.keys.is_usual() { code } else { self.keys.does(code).unwrap_or(code) }
    }
}

const KEY_NAMES: [(&str, u8); 8] = [
    ("up", key::UP),
    ("down", key::DOWN),
    ("left", key::LEFT),
    ("right", key::RIGHT),
    ("jump", key::JUMP),
    ("hit", key::HIT),
    ("sideways", key::LEFT_CONTROL),
    ("slowly", key::LEFT_SHIFT),
];

const PART_NAMES: [(&str, Part); 12] = [
    ("south", Part::South),
    ("east", Part::East),
    ("west", Part::West),
    ("north", Part::North),
    ("left_shoulder", Part::LeftShoulder),
    ("right_shoulder", Part::RightShoulder),
    ("left_trigger", Part::LeftTrigger),
    ("right_trigger", Part::RightTrigger),
    ("back", Part::Back),
    ("start", Part::Start),
    ("left_stick", Part::LeftStickPress),
    ("right_stick", Part::RightStickPress),
];

const CONTROL_NAMES: [(&str, Control); 8] = [
    ("jump", Control::Button(2)),
    ("hit", Control::Button(1)),
    ("sideways", Control::Button(5)),
    ("slowly", Control::Key(key::LEFT_SHIFT)),
    ("camera_left", Control::Turn(Side::Left)),
    ("camera_right", Control::Turn(Side::Right)),
    ("pause", Control::Key(key::ESCAPE)),
    ("info", Control::Key(key::I)),
];

impl Part {
    /// What the player can choose from: everything but the sticks and the cross, which move.
    pub const BUTTONS: [Self; 12] = {
        let mut all = [Self::South; 12];
        let mut i = 0;
        while i < all.len() {
            all[i] = PART_NAMES[i].1;
            i += 1;
        }
        all
    };

    fn name(self) -> &'static str {
        PART_NAMES.iter().find(|n| n.1 == self).map_or("none", |n| n.0)
    }

    fn named(name: &str) -> Option<Self> {
        PART_NAMES.iter().find(|n| n.0 == name).map(|n| n.1)
    }
}

impl Control {
    fn name(self) -> &'static str {
        CONTROL_NAMES.iter().find(|n| n.1 == self).map_or("none", |n| n.0)
    }

    fn named(name: &str) -> Option<Self> {
        CONTROL_NAMES.iter().find(|n| n.0 == name).map(|n| n.1)
    }
}

/// The part of a pad to show for something the game asks for, `None` if no part of the pad does it.
pub fn part_for(layout: &Layout, wanted: Control) -> Option<Part> {
    if matches!(wanted, Control::Axis(Axis::X | Axis::Y)) {
        return Some(Part::LeftStick);
    }
    layout.pad.first(wanted)
}

/// Takes the rest out of a stick, round, and lets the way behind it start at zero.
fn without_rest(stick: [i16; 2], rest_percent: u32) -> [i16; 2] {
    let [x, y] = stick.map(|v| f32::from(v.max(-32767)) / 32767.0);
    let length = x.hypot(y);
    let rest = rest_percent.min(95) as f32 / 100.0;
    if length <= rest {
        return [0; 2];
    }
    let scale = (length.min(1.0) - rest) / (1.0 - rest) / length;
    [x, y].map(|v| (v * scale * 32767.0).round() as i16)
}

/// What the original's layout remembers of a pad from one step to the next.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PadMemory {
    /// The right trigger was pulled more than half of its way.
    is_pulled: bool,
}

/// Opens the menu when the pad that the player uses is gone.
#[derive(Clone, Copy, Debug, Default)]
pub struct PadWatch {
    was_there: bool,
    /// The player still has nothing in hand.
    is_gone: bool,
    /// Steps in which the key is still held, and steps until it is tried again.
    held: u32,
    wait: u32,
}

impl PadWatch {
    /// As short as a quick press.
    const HELD: u32 = 3;
    /// In a scene the game does not open its menu. Then it is asked again, about once in a second.
    const PATIENCE: u32 = 60;

    /// Once in each step: whether Escape is to be pressed in it. `is_used`: the player pressed something on a pad last, no key.
    /// `is_played`: the menu could open and has not. So no press ever closes it.
    pub fn presses(&mut self, is_there: bool, is_used: bool, is_played: bool) -> bool {
        let was_there = std::mem::replace(&mut self.was_there, is_there);
        self.is_gone = is_used && !is_there && (self.is_gone || was_there);
        if !self.is_gone {
            (self.held, self.wait) = (0, 0);
            return false;
        }
        if !is_played {
            // In a film or on the map it stays gone. In the menu there is nothing more to do, until the next level.
            self.held = 0;
            return false;
        }
        if self.held == 0 {
            self.wait = self.wait.saturating_sub(1);
            if self.wait > 0 {
                return false;
            }
            (self.held, self.wait) = (Self::HELD, Self::PATIENCE);
        }
        self.held -= 1;
        true
    }
}

/// The original takes the third axis for this button, too, beyond half of its way down: a step after it got there.
const BUTTON_OF_TRIGGER: u8 = 5;
const HALF_WAY: i16 = -16383;

/// Adds what a pad does to the input of a step. `rest_percent` counts in the modern layout only: the game makes a rest of its own
/// for menus and for walking, and in the original nothing comes before that.
pub fn apply_pad(
    input: &mut StepInput,
    real: &RealPad,
    memory: &mut PadMemory,
    layout: &Layout,
    rest_percent: u32,
    stick_camera: bool,
) {
    let [mut x, mut y] = match layout.kind {
        PadLayout::Original => real.left.map(|v| v.max(-32767)),
        PadLayout::Modern => without_rest(real.left, rest_percent),
    };
    if layout.kind == PadLayout::Modern && (x, y) == (0, 0) {
        let way = |less, more| (i16::from(real.is_down(more)) - i16::from(real.is_down(less))) * 32767;
        (x, y) = (way(Part::Left, Part::Right), way(Part::Up, Part::Down));
    }
    let mut pad = GamePad { axes: [x, y, 0], buttons: 0 };
    let mut turn = 0;
    for &(part, control) in layout.pad.rows() {
        match control {
            Control::Button(n) if real.is_down(part) => pad.buttons |= 1 << (n - 1),
            Control::Key(code) if real.is_down(part) => input.press_key(code),
            Control::Axis(Axis::Triggers) => pad.axes[2] = real.triggers[0].max(0) - real.triggers[1].max(0),
            Control::Turn(Side::Left) if real.is_down(part) => turn -= 32767,
            Control::Turn(Side::Right) if real.is_down(part) => turn += 32767,
            _ => {}
        }
    }
    if layout.kind == PadLayout::Original {
        pad.buttons |= u32::from(memory.is_pulled) << (BUTTON_OF_TRIGGER - 1);
        memory.is_pulled = pad.axes[2] < HALF_WAY;
    }
    input.pad = Some(pad);
    if stick_camera {
        input.camera = without_rest(real.right, rest_percent);
        if turn != 0 {
            input.camera[0] = turn as i16;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn applied(real: &RealPad, layout: PadLayout) -> StepInput {
        let mut input = StepInput::default();
        apply_pad(&mut input, real, &mut PadMemory::default(), &layout.into(), 15, true);
        input
    }

    /// Numbers of the steps with a press, for steps of: the pad is there, it is used, a level is played.
    fn pressed(steps: impl IntoIterator<Item = (bool, bool, bool)>) -> Vec<usize> {
        let mut watch = PadWatch::default();
        steps.into_iter().enumerate().filter_map(|(i, (a, b, c))| watch.presses(a, b, c).then_some(i)).collect()
    }

    #[test]
    fn a_pad_that_goes_opens_the_menu_once() {
        // The menu opens in the step after the first one with the key.
        let menu = |i: usize| (i < 10, true, i <= 11);
        assert_eq!(pressed((0..500).map(menu)), [10, 11]);
        // In a scene the game does not listen: then again and again, but never in the menu.
        assert_eq!(pressed((0..150).map(|i| (i < 10, true, i < 135))), [10, 11, 12, 72, 73, 74, 134]);
    }

    #[test]
    fn it_does_not_open_for_others() {
        let of = |step: fn(usize) -> (bool, bool, bool)| pressed((0..300).map(step));
        assert_eq!(of(|_| (false, false, true)), [0; 0], "nobody has a pad");
        assert_eq!(of(|i| (i < 10, false, true)), [0; 0], "a pad that only lay there");
        assert_eq!(of(|i| (!(10..14).contains(&i), true, false)), [0; 0], "in the menu");
        assert_eq!(of(|i| (i < 10, i < 100, i > 200)), [0; 0], "the player took the keyboard");
        assert_eq!(of(|i| (!(10..100).contains(&i), true, i > 150)), [0; 0], "it is back before the film ends");
    }

    #[test]
    fn it_opens_as_soon_as_the_level_goes_on() {
        assert_eq!(pressed((0..300).map(|i| (i < 10, true, (200..202).contains(&i)))), [200, 201]);
    }

    #[test]
    fn original_layout_numbers_the_buttons() {
        let mut real = RealPad::default();
        assert_eq!(applied(&real, PadLayout::Original).pad, Some(GamePad::default()));
        real.press(Part::South);
        real.press(Part::Start);
        real.triggers = [0, 32767];
        let input = applied(&real, PadLayout::Original);
        let pad = input.pad.unwrap();
        assert!(pad.is_down(1) && pad.is_down(8) && !pad.is_down(2));
        assert_eq!(pad.axes[2], -32767);
        assert!(!input.key(key::ESCAPE));
    }

    #[test]
    fn the_original_gets_the_stick_as_it_is() {
        let real = RealPad { left: [3000, -32768], ..RealPad::default() };
        assert_eq!(applied(&real, PadLayout::Original).pad.unwrap().axes[..2], [3000, -32767]);
        let small = RealPad { left: [3000, 0], ..RealPad::default() };
        assert_eq!(applied(&small, PadLayout::Modern).pad.unwrap().axes[..2], [0, 0]);
    }

    #[test]
    fn a_trigger_beyond_half_of_its_way_is_a_button_one_step_later() {
        let mut memory = PadMemory::default();
        let mut is_down = |pulled: i16| {
            let mut input = StepInput::default();
            let real = RealPad { triggers: [0, pulled], ..RealPad::default() };
            apply_pad(&mut input, &real, &mut memory, &PadLayout::Original.into(), 15, false);
            input.pad.unwrap().is_down(5)
        };
        assert_eq!([16000, 20000, 20000, 0, 0].map(&mut is_down), [false, false, true, true, false]);
    }

    #[test]
    fn a_start_that_was_let_go_of_does_nothing() {
        let mut real = RealPad::default();
        real.press(Part::Start);
        real.release(Part::Start);
        for layout in [PadLayout::Original, PadLayout::Modern] {
            let input = applied(&real, layout);
            assert!(!input.key(key::ESCAPE) && input.pad == Some(GamePad::default()));
        }
    }

    #[test]
    fn modern_layout_jumps_with_the_lower_button_and_presses_keys() {
        let mut real = RealPad::default();
        real.press(Part::South);
        real.press(Part::Start);
        real.press(Part::Left);
        real.triggers = [32767, 100];
        let input = applied(&real, PadLayout::Modern);
        let pad = input.pad.unwrap();
        assert!(pad.is_down(2) && pad.is_down(5) && !pad.is_down(1));
        assert!(input.key(key::ESCAPE) && !input.key(key::LEFT_SHIFT));
        assert_eq!(pad.axes, [-32767, 0, 0], "the cross moves too, and a trigger that is a button leaves the axis alone");
    }

    #[test]
    fn stick_rest_is_round_and_starts_at_zero() {
        assert_eq!(without_rest([3000, -3000], 15), [0, 0]);
        assert_eq!(without_rest([32767, 0], 15), [32767, 0]);
        assert_eq!(without_rest([-32768, 0], 15), [-32767, 0]);
        let [x, y] = without_rest([5000, 0], 15);
        assert!(x > 0 && x < 200 && y == 0, "just outside the rest: {x}");
        let [x, y] = without_rest([32767, 32767], 15);
        assert!((i32::from(x) - 23170).abs() < 3 && x == y, "a corner is not farther than the rim: {x}");
    }

    #[test]
    fn camera_stick_only_when_asked() {
        let real = RealPad { right: [32767, 0], ..Default::default() };
        let mut input = StepInput::default();
        apply_pad(&mut input, &real, &mut PadMemory::default(), &PadLayout::Original.into(), 15, false);
        assert_eq!(input.camera, [0, 0]);
        assert_eq!(applied(&real, PadLayout::Original).camera, [32767, 0]);
    }

    #[test]
    fn prompts_follow_the_layout() {
        let jump = Control::Button(2);
        assert_eq!(part_for(&PadLayout::Original.into(), jump), Some(Part::East));
        assert_eq!(part_for(&PadLayout::Modern.into(), jump), Some(Part::South));
        assert_eq!(part_for(&PadLayout::Modern.into(), Control::Button(1)), Some(Part::West));
        assert_eq!(part_for(&PadLayout::Modern.into(), Control::Key(key::ESCAPE)), Some(Part::Start));
        assert_eq!(part_for(&PadLayout::Original.into(), Control::Key(key::ESCAPE)), None);
        // Every pad button that a level of the game listens to exists in both layouts.
        for n in [1, 2, 5] {
            assert!(part_for(&PadLayout::Original.into(), Control::Button(n)).is_some());
            assert!(part_for(&PadLayout::Modern.into(), Control::Button(n)).is_some());
        }
    }

    #[test]
    fn the_shoulders_turn_the_camera_like_the_stick() {
        let mut real = RealPad::default();
        real.press(Part::LeftShoulder);
        assert_eq!(applied(&real, PadLayout::Modern).camera, [-32767, 0]);
        assert_eq!(applied(&real, PadLayout::Original).camera, [0, 0]);
        real.press(Part::RightShoulder);
        assert_eq!(applied(&real, PadLayout::Modern).camera, [0, 0], "both at once");
    }

    #[test]
    fn a_player_who_has_chosen_nothing_changes_nothing() {
        for preset in [duck_settings::Preset::Original, duck_settings::Preset::Modern] {
            let settings = Settings::new(preset);
            assert_eq!(Layout::of(&settings), (settings.pad_layout.into(), vec![]));
        }
        let layout = Layout::from(PadLayout::Modern);
        assert!((0..=255).all(|code| layout.key(code) == code));
        // Every key that stands for another one is one of those in the game that do the same.
        let same: [&[u8]; 2] = [&[key::JUMP, 30, 45], &[key::HIT, 57, 46, 31]];
        assert!(KEYS.iter().all(|(k, stands)| k == stands || same.iter().any(|s| s.contains(k) && s.contains(stands))));
    }

    #[test]
    fn chosen_buttons_and_keys_come_back_from_the_settings() {
        let mut layout = Layout::from(PadLayout::Modern);
        layout.pad.give(Part::North, Control::Button(2));
        layout.pad.give(Part::LeftTrigger, Control::Key(key::ESCAPE));
        const W: u8 = 17;
        layout.keys.give(W, key::UP);
        layout.keys.give(30, key::LEFT);
        let mut settings = Settings::new(duck_settings::Preset::Modern);
        settings.set("pad_buttons", &layout.written_pad()).unwrap();
        settings.set("keys", &layout.written_keys()).unwrap();
        let (again, problems) = Layout::of(&settings);
        assert_eq!((&again, problems), (&layout, vec![]));
        assert_eq!([W, 30, key::UP, key::JUMP, key::RETURN].map(|k| again.key(k)), [key::UP, key::LEFT, key::UP, key::JUMP, key::RETURN]);
        assert_eq!(part_for(&again, Control::Button(2)), Some(Part::North));
        assert_eq!(part_for(&again, Control::Button(5)), Some(Part::Start), "the two have changed places");
        settings.set("keys", "17:fly").unwrap();
        let (usual, problems) = Layout::of(&settings);
        assert!(usual.keys.is_usual() && problems.len() == 1);
    }
}
