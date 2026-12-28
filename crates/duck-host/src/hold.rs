//! Keeps the picture before a level for a while, so that it can be seen.
//!
//! The game knows nothing of it: between two of its steps no step is made. So a recorded play has no trace of it.

use crate::controls::RealPad;
use duck_seam::Loading;

/// What is down: scan codes, and the buttons of the pad as bits.
#[derive(Clone, Debug, Default, PartialEq)]
struct Down {
    keys: Vec<u8>,
    buttons: u32,
}

impl Down {
    fn of(keys: &[u8], pad: Option<&RealPad>) -> Self {
        Self { keys: keys.to_vec(), buttons: pad.map_or(0, RealPad::buttons) }
    }

    fn is_empty(&self) -> bool {
        self.keys.is_empty() && self.buttons == 0
    }

    fn without(&self, other: &Self) -> Self {
        Self { keys: self.keys.iter().copied().filter(|k| !other.keys.contains(k)).collect(), buttons: self.buttons & !other.buttons }
    }

    fn both(&self, other: &Self) -> Self {
        self.without(&self.without(other))
    }
}

/// While a level is read and its picture is there.
#[derive(Debug)]
struct Shown {
    seconds: f64,
    /// When the time was counted last; `None` while the game is halted.
    last: Option<f64>,
    /// Was down already as the picture came. A key counts again once it was let go of.
    before: Down,
    goes_on: bool,
}

#[derive(Debug, Default)]
pub struct Hold {
    shown: Option<Shown>,
    /// Seconds that the last picture was there, and whether a press ended it, until somebody asks.
    ended: Option<(f64, bool)>,
    /// The press that went on, until it is let go of: the level does not hear it.
    hidden: Down,
}

impl Hold {
    /// Before each step, with what is down: whether the game waits instead of making it. `seconds`: how long the picture is
    /// shown in all.
    pub fn waits(&mut self, now: f64, loading: Loading, seconds: u32, keys: &mut Vec<u8>, pad: Option<&mut RealPad>) -> bool {
        let down = Down::of(keys, pad.as_deref());
        if loading == Loading::No || seconds == 0 {
            self.shown = None;
        } else {
            let shown = self.shown.get_or_insert_with(|| Shown { seconds: 0.0, last: Some(now), before: down.clone(), goes_on: false });
            shown.seconds += shown.last.replace(now).map_or(0.0, |last| now - last);
            let new = down.without(&shown.before);
            shown.goes_on |= !new.is_empty();
            shown.before = shown.before.both(&down);
            if loading == Loading::Ready {
                if !shown.goes_on && shown.seconds < seconds.into() {
                    return true;
                }
                // This step begins the level.
                self.ended = Some((shown.seconds, shown.goes_on));
                self.hidden = new;
                self.shown = None;
            }
        }
        self.hidden = self.hidden.both(&down);
        keys.retain(|k| !self.hidden.keys.contains(k));
        if let Some(pad) = pad {
            pad.hide(self.hidden.buttons);
        }
        false
    }

    /// For the log, once after each picture: how long it was there, and whether a press ended it.
    pub fn ended(&mut self) -> Option<(f64, bool)> {
        self.ended.take()
    }

    /// The player is in another window, so nobody sees the picture.
    pub fn halt(&mut self) {
        if let Some(shown) = &mut self.shown {
            shown.last = None;
        }
    }

    /// How much of the time is over, as a share of 1; `None` without a picture that is kept.
    pub fn share(&self, now: f64, seconds: u32) -> Option<f32> {
        let shown = self.shown.as_ref()?;
        let since = shown.last.map_or(0.0, |last| now - last);
        Some(((shown.seconds + since) / f64::from(seconds)).min(1.0) as f32)
    }
}

/// Black instead of a picture that would only flash: most levels are read within a tenth of a second.
#[derive(Debug, Default)]
pub struct Dim {
    /// Seconds in which pictures were shown since the level is read. If a step has to read for itself after all, none is shown for so long, and that does not
    /// count: else the picture would come at once after it, for the moment that is left.
    seen: f64,
    last: Option<f64>,
}

impl Dim {
    /// A thread reads the level meanwhile, for about half a second from a hard disk. The picture must not begin just when that is over.
    const LATER: f64 = 1.0;
    const COMES: f64 = 0.25;
    /// Between two pictures; whatever is longer was a step that reads.
    const LONGEST: f64 = 1.0 / 30.0;

    /// For each picture that is drawn: how dark it is, from 0 to 1.
    pub fn darkness(&mut self, now: f64, is_loading: bool) -> f32 {
        if !is_loading {
            *self = Self::default();
            return 0.0;
        }
        self.seen += self.last.replace(now).map_or(0.0, |last| (now - last).min(Self::LONGEST));
        1.0 - ((self.seen - Self::LATER) / Self::COMES).clamp(0.0, 1.0) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controls::Part;

    const JUMP: u8 = 30;
    const RIGHT: u8 = 77;

    /// Keys of a step after the hold, or `None` while it waits.
    fn step(hold: &mut Hold, now: f64, loading: Loading, keys: &[u8]) -> Option<Vec<u8>> {
        let mut keys = keys.to_vec();
        (!hold.waits(now, loading, 3, &mut keys, None)).then_some(keys)
    }

    #[test]
    fn the_picture_stays_for_its_time_loading_included() {
        let mut hold = Hold::default();
        assert_eq!(hold.share(0.0, 3), None);
        assert_eq!(step(&mut hold, 10.0, Loading::Reads, &[RIGHT]), Some(vec![RIGHT]));
        assert_eq!(hold.share(10.75, 3), Some(0.25));
        assert_eq!(step(&mut hold, 11.0, Loading::Reads, &[RIGHT]), Some(vec![RIGHT]));
        assert_eq!(step(&mut hold, 12.9, Loading::Ready, &[RIGHT]), None, "what was down before does not go on");
        assert_eq!(step(&mut hold, 13.1, Loading::Ready, &[RIGHT]), Some(vec![RIGHT]));
        assert_eq!(hold.share(13.1, 3), None);
        assert_eq!(step(&mut hold, 13.2, Loading::No, &[RIGHT]), Some(vec![RIGHT]));
    }

    #[test]
    fn a_press_goes_on_and_the_level_does_not_hear_it() {
        let mut hold = Hold::default();
        step(&mut hold, 0.0, Loading::Reads, &[JUMP, RIGHT]);
        assert_eq!(step(&mut hold, 0.1, Loading::Ready, &[JUMP, RIGHT]), None);
        assert_eq!(step(&mut hold, 0.2, Loading::Ready, &[RIGHT]), None);
        assert_eq!(step(&mut hold, 0.3, Loading::Ready, &[RIGHT, JUMP]), Some(vec![RIGHT]));
        assert_eq!(step(&mut hold, 0.4, Loading::No, &[RIGHT, JUMP]), Some(vec![RIGHT]));
        assert_eq!(step(&mut hold, 0.5, Loading::No, &[RIGHT]), Some(vec![RIGHT]));
        assert_eq!(step(&mut hold, 0.6, Loading::No, &[RIGHT, JUMP]), Some(vec![RIGHT, JUMP]));
    }

    #[test]
    fn a_press_while_the_level_is_read_counts_as_soon_as_that_is_done() {
        let mut hold = Hold::default();
        step(&mut hold, 0.0, Loading::Reads, &[]);
        step(&mut hold, 0.1, Loading::Reads, &[JUMP]);
        assert_eq!(step(&mut hold, 0.2, Loading::Ready, &[]), Some(vec![]));
    }

    #[test]
    fn a_pad_goes_on_with_any_button_but_not_with_a_stick() {
        let mut hold = Hold::default();
        let mut waits = |loading, change: fn(&mut RealPad)| {
            let mut pad = RealPad::default();
            change(&mut pad);
            let waits = hold.waits(0.0, loading, 3, &mut vec![], Some(&mut pad));
            (waits, pad)
        };
        waits(Loading::Reads, |_| {});
        assert!(waits(Loading::Ready, |p| p.left = [0x7fff, 0]).0);
        let (waited, pad) = waits(Loading::Ready, |p| {
            p.left = [0x7fff, 0];
            p.triggers = [0x7fff, 0];
            p.press(Part::South);
        });
        assert_eq!((waited, pad.left, pad.buttons(), pad.triggers), (false, [0x7fff, 0], 0, [0, 0]));
    }

    #[test]
    fn a_picture_never_flashes() {
        let mut dim = Dim::default();
        // 60 pictures a second.
        let mut at = |second: f64, is_loading: bool| (0..(second * 60.0) as u32).map(|i| dim.darkness(f64::from(i) / 60.0, is_loading)).collect::<Vec<_>>();
        assert!(at(1.0, true).iter().all(|d| *d == 1.0), "a level that is there soon");
        assert!(at(0.1, false).iter().all(|d| *d == 0.0), "nothing else is made darker");
        let long = at(1.5, true);
        assert!(long.windows(2).all(|w| (0.0..0.08).contains(&(w[0] - w[1]))), "it comes slowly");
        assert_eq!((long[0], long[89]), (1.0, 0.0));
        // One step that reads for two seconds, and two short ones: the picture does not come for the last moment.
        let mut dim = Dim::default();
        assert_eq!([0.0, 0.02, 2.02, 2.05, 2.07].map(|now| dim.darkness(now, true)), [1.0; 5]);
    }

    #[test]
    fn nobody_waits_without_the_setting_and_a_halt_is_no_time() {
        let mut hold = Hold::default();
        assert!(!hold.waits(0.0, Loading::Ready, 0, &mut vec![], None));
        step(&mut hold, 0.0, Loading::Reads, &[]);
        hold.halt();
        assert_eq!(step(&mut hold, 100.0, Loading::Ready, &[]), None);
        assert_eq!(step(&mut hold, 103.0, Loading::Ready, &[]), Some(vec![]));
    }
}
