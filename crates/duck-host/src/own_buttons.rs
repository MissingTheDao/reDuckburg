//! The pages on which the player chooses buttons and keys: what stands on them, and the wait for the press that answers.
//!
//! The game draws them as it draws the page with the settings, and only says which row was taken. All else is here.

use crate::controls::{key, Control, Layout, Part, RealPad, Side};
use crate::glyph::Family;
use duck_seam::{Deed, MenuRow, MenuValue, Name};
use duck_settings::{PadLayout, Settings, Written};
use retro_pads::assign::{Heard, Listener};

const FOR_PADS: [(Deed, Control); 7] = [
    (Deed::Jump, Control::Button(2)),
    (Deed::Hit, Control::Button(1)),
    (Deed::WalkSlowly, Control::Key(key::LEFT_SHIFT)),
    (Deed::WalkSideways, Control::Button(5)),
    (Deed::CameraLeft, Control::Turn(Side::Left)),
    (Deed::CameraRight, Control::Turn(Side::Right)),
    (Deed::Pause, Control::Key(key::ESCAPE)),
];

const FOR_KEYS: [(Deed, u8); 8] = [
    (Deed::Up, key::UP),
    (Deed::Down, key::DOWN),
    (Deed::Left, key::LEFT),
    (Deed::Right, key::RIGHT),
    (Deed::Jump, key::JUMP),
    (Deed::Hit, key::HIT),
    (Deed::WalkSlowly, key::LEFT_SHIFT),
    (Deed::WalkSideways, key::LEFT_CONTROL),
];

/// These stay what they are, so that every menu can be left, and the window switched.
const FIXED: [u8; 6] = [key::ESCAPE, key::RETURN, key::BACKSPACE, 56, 219, 220];

/// So long the question stays, in steps: ten seconds.
const PATIENCE: u32 = 600;

/// The names of the keys are the window's: they depend on the keyboard.
pub type KeyName = fn(u8) -> String;

#[derive(Default)]
pub struct OwnButtons {
    open: Option<MenuRow>,
    asks: Option<(Deed, Listener)>,
}

impl OwnButtons {
    /// The page that is open, if it is one of these.
    pub fn page(&self) -> Option<MenuRow> {
        self.open
    }

    pub fn close(&mut self) {
        *self = Self::default();
    }

    /// `family`: whose buttons are named.
    pub fn rows(&self, layout: &Layout, family: Family, name: KeyName) -> Vec<(MenuRow, MenuValue)> {
        let is_asked = |deed| self.asks.as_ref().is_some_and(|(d, l)| *d == deed && l.asks());
        let row = |deed, text: Option<String>| {
            let value = if is_asked(deed) { MenuValue::Asks } else { MenuValue::Named(Name::new(&text.unwrap_or_default())) };
            (MenuRow::Does(deed), value)
        };
        let mut rows: Vec<_> = if self.open == Some(MenuRow::Keys) {
            FOR_KEYS.iter().map(|(deed, code)| row(*deed, layout.keys.first(*code).map(name))).collect()
        } else {
            FOR_PADS.iter().map(|(deed, control)| row(*deed, layout.pad.first(*control).map(|p| short(family, p)))).collect()
        };
        rows.push((MenuRow::UsualOnes, MenuValue::Leads));
        rows
    }

    /// The player took a row, on the page with the settings or here. Whether it was one of these. `layout` changes if it was the last one.
    pub fn take(&mut self, row: MenuRow, layout: &mut Layout) -> bool {
        match row {
            MenuRow::PadButtons | MenuRow::Keys => self.open = Some(row),
            MenuRow::Does(deed) => self.asks = Some((deed, Listener::new(PATIENCE))),
            MenuRow::UsualOnes if self.open == Some(MenuRow::Keys) => layout.keys.reset(),
            MenuRow::UsualOnes => layout.pad.reset(),
            _ => return false,
        }
        true
    }

    /// Once in each step, before anybody else hears what is pressed. `None`: nobody asks. Else all of it belongs to the question, and it says whether
    /// `layout` has changed.
    pub fn listen(&mut self, keys: &[u8], pad: Option<&RealPad>, layout: &mut Layout) -> Option<bool> {
        let (deed, listener) = self.asks.as_mut()?;
        let buttons: Vec<Part> = Part::BUTTONS.into_iter().filter(|part| pad.is_some_and(|p| p.is_down(*part))).collect();
        let is_any_down = !keys.is_empty() || pad.is_some_and(|p| p.buttons() != 0);
        let gives_up = keys.contains(&key::ESCAPE);
        let is_done;
        let mut has_changed = false;
        if self.open == Some(MenuRow::Keys) {
            let free: Vec<u8> = keys.iter().copied().filter(|k| !FIXED.contains(k)).collect();
            let heard = listener.step(&free, is_any_down, gives_up);
            if let (Heard::Press(code), Some((_, what))) = (heard, FOR_KEYS.iter().find(|f| f.0 == *deed)) {
                layout.keys.give(code, *what);
                has_changed = true;
            }
            is_done = heard == Heard::Done;
        } else {
            let heard = listener.step(&buttons, is_any_down, gives_up);
            if let (Heard::Press(part), Some((_, what))) = (heard, FOR_PADS.iter().find(|f| f.0 == *deed)) {
                layout.pad.give(part, *what);
                has_changed = true;
            }
            is_done = heard == Heard::Done;
        }
        if is_done {
            self.asks = None;
        }
        Some(has_changed)
    }
}

/// Puts what was chosen into the settings, and gives the lines for the player's file: those that have changed.
pub fn keep(layout: &Layout, settings: &mut Settings) -> Vec<(String, String)> {
    let mut lines = vec![];
    let mut note = |name: &str, setting: &mut Written, now: String| {
        if setting.0 != now {
            lines.push((name.to_string(), now.clone()));
            setting.0 = now;
        }
    };
    note("keys", &mut settings.keys, layout.written_keys());
    // The other layout has nothing to choose, and must not lose what was chosen for this one.
    if layout.kind == PadLayout::Modern {
        note("pad_buttons", &mut settings.pad_buttons, layout.written_pad());
    }
    lines
}

/// What is printed on a button, short enough for a line.
fn short(family: Family, part: Part) -> String {
    match part {
        Part::LeftStickPress => "L3".into(),
        Part::RightStickPress => "R3".into(),
        _ => family.glyph(part).name.to_uppercase(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(code: u8) -> String {
        format!("K{code}")
    }

    fn texts(own: &OwnButtons, layout: &Layout) -> Vec<String> {
        let text = |v| match v {
            MenuValue::Named(n) => n.text(),
            MenuValue::Asks => "?".into(),
            _ => "-".into(),
        };
        own.rows(layout, Family::PlayStation, name).into_iter().map(|r| text(r.1)).collect()
    }

    #[test]
    fn a_pad_is_asked_and_answers() {
        let (mut own, mut layout) = (OwnButtons::default(), Layout::from(PadLayout::Modern));
        assert!(own.take(MenuRow::PadButtons, &mut layout));
        assert_eq!(texts(&own, &layout), ["CROSS", "SQUARE", "R2", "L2", "L1", "R1", "OPTIONS", "-"]);
        assert_eq!(own.listen(&[], None, &mut layout), None, "nobody asks yet");
        own.take(MenuRow::Does(Deed::Jump), &mut layout);
        let mut pad = RealPad::default();
        pad.press(Part::South);
        assert_eq!(own.listen(&[], Some(&pad), &mut layout), Some(false), "it took the row");
        assert_eq!(texts(&own, &layout)[0], "?");
        assert_eq!(own.listen(&[], Some(&RealPad::default()), &mut layout), Some(false));
        let mut pad = RealPad::default();
        pad.press(Part::Up);
        assert_eq!(own.listen(&[], Some(&pad), &mut layout), Some(false), "the cross only moves");
        pad.press(Part::North);
        assert_eq!(own.listen(&[], Some(&pad), &mut layout), Some(true));
        assert_eq!(own.listen(&[], Some(&pad), &mut layout), Some(false), "still held");
        assert_eq!(texts(&own, &layout)[0], "TRIANGLE");
        own.listen(&[], Some(&RealPad::default()), &mut layout);
        assert_eq!(own.listen(&[], Some(&pad), &mut layout), None);
        let mut settings = Settings::new(duck_settings::Preset::Modern);
        assert_eq!(keep(&layout, &mut settings), [("pad_buttons".to_string(), layout.written_pad())]);
        assert_eq!((keep(&layout, &mut settings), Layout::of(&settings)), (vec![], (layout.clone(), vec![])));
        own.take(MenuRow::UsualOnes, &mut layout);
        assert_eq!(layout, PadLayout::Modern.into());
    }

    #[test]
    fn a_key_is_asked_and_the_fixed_ones_do_not_answer() {
        let (mut own, mut layout) = (OwnButtons::default(), Layout::from(PadLayout::Modern));
        own.take(MenuRow::Keys, &mut layout);
        own.take(MenuRow::Does(Deed::Up), &mut layout);
        for keys in [&[][..], &[key::RETURN], &[56]] {
            assert_eq!(own.listen(keys, None, &mut layout), Some(false));
        }
        assert_eq!(own.listen(&[17], None, &mut layout), Some(true));
        assert_eq!((layout.key(17), layout.key(key::UP)), (key::UP, key::UP));
        own.listen(&[], None, &mut layout);
        own.take(MenuRow::Does(Deed::Down), &mut layout);
        own.listen(&[key::ESCAPE], None, &mut layout);
        assert_eq!(texts(&own, &layout)[1], "K208", "Escape gives up");
        assert_eq!(own.listen(&[], None, &mut layout), Some(false));
        assert_eq!(own.listen(&[31], None, &mut layout), None);
    }
}
