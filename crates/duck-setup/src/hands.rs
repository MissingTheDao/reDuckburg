//! From keys and pads to what a page understands. Everything counts once for each press.

use crate::pages::Press;
use duck_host::controls::{Part, RealPad};

#[derive(Default)]
pub struct Hands {
    before: Vec<Press>,
    /// What is held while the window opens began elsewhere: the key that started the program, for one.
    has_looked: bool,
}

/// Scan codes, as the host counts them.
const KEYS: [(u8, Press); 13] = [
    (200, Press::Up),
    (72, Press::Up),
    (208, Press::Down),
    (80, Press::Down),
    (203, Press::Left),
    (75, Press::Left),
    (205, Press::Right),
    (77, Press::Right),
    (28, Press::Confirm),
    (156, Press::Confirm),
    (57, Press::Confirm),
    (1, Press::Back),
    (14, Press::Back),
];

const PARTS: [(Part, Press); 7] = [
    (Part::Up, Press::Up),
    (Part::Down, Press::Down),
    (Part::Left, Press::Left),
    (Part::Right, Press::Right),
    (Part::South, Press::Confirm),
    (Part::Start, Press::Confirm),
    (Part::East, Press::Back),
];

/// A stick counts from here on, and until it is back below the second.
const PUSHED: i16 = 18000;
const BACK: i16 = 10000;

impl Hands {
    /// What was pressed since the last call.
    pub fn presses(&mut self, keys: &[u8], pad: Option<&RealPad>) -> Vec<Press> {
        let mut now: Vec<Press> = KEYS.iter().filter(|(key, _)| keys.contains(key)).map(|k| k.1).collect();
        if let Some(pad) = pad {
            now.extend(PARTS.iter().filter(|(part, _)| pad.buttons() & 1 << *part as u32 != 0).map(|p| p.1));
            let [x, y] = pad.left;
            let ways = [(x.saturating_neg(), Press::Left), (x, Press::Right), (y.saturating_neg(), Press::Up), (y, Press::Down)];
            // One way at a time: a stick is never pushed quite straight.
            let farthest = ways.into_iter().max_by_key(|w| w.0);
            now.extend(farthest.filter(|(far, press)| *far > if self.before.contains(press) { BACK } else { PUSHED }).map(|w| w.1));
        }
        // Two keys for the same are one press.
        let mut held: Vec<Press> = vec![];
        now.into_iter().for_each(|press| if !held.contains(&press) { held.push(press) });
        let new = held.iter().filter(|press| !self.before.contains(press)).copied().collect();
        self.before = held;
        if std::mem::replace(&mut self.has_looked, true) { new } else { vec![] }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: [Press; 0] = [];

    #[test]
    fn each_press_counts_once_and_what_was_held_before_does_not() {
        let mut hands = Hands::default();
        assert_eq!(hands.presses(&[28], None), NONE);
        assert_eq!(hands.presses(&[28], None), NONE);
        assert_eq!(hands.presses(&[], None), NONE);
        assert_eq!(hands.presses(&[28], None), [Press::Confirm]);
        assert_eq!(hands.presses(&[28, 208], None), [Press::Down]);
        assert_eq!(hands.presses(&[208], None), NONE);
    }

    #[test]
    fn a_stick_that_trembles_at_the_edge_counts_once() {
        let mut hands = Hands::default();
        let mut pad = RealPad::default();
        let mut at = |x, y| {
            pad.left = [x, y];
            hands.presses(&[], Some(&pad))
        };
        assert_eq!(at(0, 0), NONE);
        assert_eq!(at(3000, 19000), [Press::Down]);
        assert_eq!([at(0, 17000), at(0, 19000)], [NONE, NONE]);
        assert_eq!(at(0, 0), NONE);
        assert_eq!(at(i16::MIN, 0), [Press::Left]);
    }

    #[test]
    fn a_pad_confirms_and_goes_back() {
        let mut hands = Hands::default();
        let mut pad = RealPad::default();
        hands.presses(&[], Some(&pad));
        pad.press(Part::South);
        assert_eq!(hands.presses(&[], Some(&pad)), [Press::Confirm]);
        pad.press(Part::East);
        assert_eq!(hands.presses(&[], Some(&pad)), [Press::Back]);
    }
}
