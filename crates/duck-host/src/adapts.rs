//! Weak graphics: where the pictures come too slowly for a while, they are drawn a little smaller and shown as large as before. When there is room again
//! they grow back. Nothing else changes, and never on a computer that keeps up.

/// The parts of the full height and width that a picture can have.
const SIZES: [f32; 4] = [1.0, 0.9, 0.8, 0.7];
/// Fewer pictures a second than this are too few.
const ENOUGH: f32 = 50.0;
/// Seconds that are looked at as a whole: a single hitch, as when a level begins, is not a weak card.
const LOOKS_AT: f32 = 1.5;
/// Seconds before it tries a larger size, and the longest that this can grow to: each time it was too much it waits twice as long.
const TRIES_AFTER: f32 = 20.0;
const LONGEST: f32 = 320.0;
/// If it is too slow again so soon after it grew, that was too much.
const SOON: f32 = 6.0;
/// A picture that took longer than this, in seconds, is a pause and says nothing: a level loads, a window is moved.
const PAUSE: f32 = 0.25;
/// Where the processor alone takes more than this part of the time that there is for a picture, a smaller one would help nothing.
const PROCESSOR: f32 = 0.7;
/// So long after a change it is said what came of it.
const SAYS_AFTER: f32 = 3.0;
/// So often a level may go back to a smaller size after it had grown. Then it stays with that until the next level.
const BACK: u32 = 2;

/// What is known of a picture that was just shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    /// Since the one before.
    pub seconds: f32,
    /// Until the processor had it ready for the graphics card.
    pub prepared: f32,
    /// How many a second there can be: by the screen, if the game waits for it, or by what the player wants.
    pub most: Option<f32>,
    /// No film, no cut, nothing is loaded.
    pub is_played: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Adapts {
    size: usize,
    /// Of the pictures that are looked at now.
    seconds: f32,
    pictures: u32,
    /// Since the size last changed.
    since: f32,
    has_grown: bool,
    waits: f32,
    prepared: f32,
    /// In this level.
    went_back: u32,
    /// Pictures a second, when it last looked.
    rate: f32,
    after: Option<After>,
}

/// What came of a change, for the log.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct After {
    seconds: f32,
    pictures: u32,
    /// The longest time between two pictures, in seconds.
    pub longest: f32,
}

impl After {
    pub fn rate(&self) -> f32 {
        self.pictures as f32 / self.seconds
    }
}

impl Default for Adapts {
    fn default() -> Self {
        Self { size: 0, seconds: 0.0, pictures: 0, since: 0.0, has_grown: false, waits: TRIES_AFTER, prepared: 0.0, went_back: 0, rate: 0.0, after: None }
    }
}

impl Adapts {
    pub fn size(&self) -> f32 {
        SIZES[self.size]
    }

    /// Pictures a second, when it last looked.
    pub fn rate(&self) -> f32 {
        self.rate
    }

    /// Once, some time after each change.
    pub fn came_of_it(&mut self) -> Option<After> {
        self.after.take_if(|after| after.seconds >= SAYS_AFTER)
    }

    /// A level begins, which may have more room, or less.
    pub fn new_level(&mut self) {
        *self = Self { size: self.size, ..Self::default() };
    }

    /// After each picture. Says whether the size has changed.
    pub fn note(&mut self, shown: Shown) -> bool {
        if let Some(after) = &mut self.after {
            after.seconds += shown.seconds;
            after.pictures += 1;
            after.longest = after.longest.max(shown.seconds);
        }
        // Films and cuts keep the size with which they began, and what is loaded or paused says nothing.
        if !shown.is_played || shown.seconds > PAUSE {
            (self.seconds, self.prepared, self.pictures) = (0.0, 0.0, 0);
            return false;
        }
        self.seconds += shown.seconds;
        self.prepared += shown.prepared;
        self.pictures += 1;
        self.since += shown.seconds;
        if self.seconds < LOOKS_AT {
            return false;
        }
        let count = self.pictures as f32;
        let (rate, prepared) = (count / self.seconds, self.prepared / count);
        (self.seconds, self.prepared, self.pictures) = (0.0, 0.0, 0);
        self.rate = rate;
        // A screen of 30 has enough with a little less than that.
        let enough = shown.most.map_or(ENOUGH, |most| ENOUGH.min(most * 0.9));
        if rate < enough {
            if prepared > PROCESSOR / enough {
                return false;
            }
            if self.has_grown && self.since < SOON {
                self.waits = (self.waits * 2.0).min(LONGEST);
                self.went_back += 1;
            }
            return self.change(self.size + 1, false);
        }
        self.since >= self.waits && self.size > 0 && self.went_back < BACK && self.change(self.size - 1, true)
    }

    fn change(&mut self, to: usize, grows: bool) -> bool {
        let to = to.min(SIZES.len() - 1);
        if to == self.size {
            return false;
        }
        (self.size, self.since, self.has_grown) = (to, 0.0, grows);
        self.after = Some(After::default());
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(seconds: f32) -> Shown {
        Shown { seconds, prepared: 0.004, most: None, is_played: true }
    }

    /// So many seconds with a card that needs `full` milliseconds for a whole picture; it can show no more than 60 a second. Says how often the size changed.
    fn play(adapts: &mut Adapts, seconds: f32, full: f32) -> usize {
        let (mut at, mut changes) = (0.0, 0);
        while at < seconds {
            let took = (4.0 + (full - 4.0) * adapts.size() * adapts.size()).max(1000.0 / 60.0) / 1000.0;
            at += took;
            changes += usize::from(adapts.note(picture(took)));
        }
        changes
    }

    #[test]
    fn who_keeps_up_never_notices() {
        let mut adapts = Adapts::default();
        assert_eq!((play(&mut adapts, 600.0, 19.0), adapts.size()), (0, 1.0));
    }

    #[test]
    fn a_weak_card_gets_what_it_needs_and_not_less() {
        let mut adapts = Adapts::default();
        play(&mut adapts, 10.0, 23.0);
        assert_eq!(adapts.size(), 0.9);
        play(&mut adapts, 10.0, 60.0);
        assert_eq!(adapts.size(), 0.7, "and no smaller");
    }

    #[test]
    fn it_says_once_what_came_of_a_change() {
        let mut adapts = Adapts::default();
        while !adapts.note(picture(0.025)) {}
        assert!((adapts.rate() - 40.0).abs() < 0.1 && adapts.came_of_it().is_none());
        adapts.note(picture(0.5));
        (0..160).for_each(|_| _ = adapts.note(picture(0.016)));
        let after = adapts.came_of_it().unwrap();
        assert!((after.rate() - 161.0 / 3.06).abs() < 0.1 && after.longest == 0.5);
        assert!(adapts.came_of_it().is_none());
    }

    #[test]
    fn it_grows_back_and_does_not_go_to_and_fro() {
        let mut adapts = Adapts::default();
        play(&mut adapts, 10.0, 23.0);
        // It tries twice, and then stays with what works until the next level.
        assert_eq!((play(&mut adapts, 600.0, 23.0), adapts.size()), (4, 0.9));
        assert_eq!((play(&mut adapts, 600.0, 12.0), adapts.size()), (0, 0.9));
        adapts.new_level();
        assert_eq!((play(&mut adapts, 60.0, 12.0), adapts.size()), (1, 1.0));
    }

    #[test]
    fn a_hitch_is_not_a_weak_card() {
        let mut adapts = Adapts::default();
        for _ in 0..200 {
            play(&mut adapts, 1.0, 10.0);
            assert!(!adapts.note(picture(0.12)) && !adapts.note(picture(2.0)));
        }
        assert_eq!(adapts.size(), 1.0);
    }

    /// Whether anything ever changes in a minute of such pictures.
    fn changes(shown: Shown) -> bool {
        let mut adapts = Adapts::default();
        (0..(60.0 / shown.seconds) as usize).any(|_| adapts.note(shown))
    }

    #[test]
    fn only_what_the_graphics_card_is_short_of_counts() {
        let slow = picture(1.0 / 30.0);
        assert!(changes(slow));
        assert!(!changes(Shown { most: Some(30.0), ..slow }), "a screen of 30, or a player who wants no more");
        assert!(!changes(Shown { seconds: 1.0 / 46.0, most: Some(50.0), ..slow }), "a screen of 50");
        assert!(changes(Shown { most: Some(50.0), ..slow }));
        assert!(!changes(Shown { prepared: 0.028, ..slow }), "a slow processor");
        assert!(!changes(Shown { is_played: false, ..slow }), "a film, a cut, a level that is loaded");
        assert!(!changes(Shown { seconds: 0.5, ..slow }), "a window that is hidden is hardly drawn");
    }
}
