//! When the game takes a step, how long the step is, and which moment a picture shows.

use duck_settings::{FrameRate, StepLength};
use std::time::{Duration, Instant};

/// The refresh rate the original goes by: what it measures, or 60 when that is not believable.
fn believable(hz: f32) -> f32 {
    if (40.0..210.0).contains(&hz) {
        hz
    } else {
        60.0
    }
}

/// What to do for one picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turn {
    /// Steps to take before drawing; [`Clock::step`] says how long each is.
    pub steps: u32,
    /// Moment to draw: 0 = the step before the last one, 1 = the last one.
    pub blend: f32,
}

/// The length of one step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    /// By how much the game's clock goes on. The original drops what is left of a millisecond in every step, and so does this: at 60
    /// steps a second its clock counts 960 milliseconds, and all animations and waits are made for that.
    pub milliseconds: u32,
    /// Whole milliseconds before it that were given up.
    pub lost: u32,
    /// How long a picture of the screen lasts, as far as the game knows, in seconds.
    pub picture: f32,
}

/// Steps of fixed length that may be made up for after a pause of the machine; what is beyond is lost, not hurried through. So the game keeps
/// its speed down to eight pictures a second.
const MOST_AT_ONCE: u32 = 8;
/// How much faster than the screen the pictures may come.
const ABOVE_SCREEN: f32 = 1.02;
const SIXTIETH: f64 = 1.0 / 60.0;

pub struct Clock {
    length: StepLength,
    rate: FrameRate,
    hz: f32,
    /// The screen really has this rate.
    trusted: bool,
    /// What the screen says, whether the original would believe it or not; 0 if it says nothing.
    screen: f32,
    /// Time of the last turn, in seconds.
    last: Option<f64>,
    /// Time passed but not yet stepped through. Below 0 if a step came a little early.
    open: f64,
    /// Length of the last picture, in seconds; only for measured steps.
    measured: f64,
    /// Seconds given up that no step has told of yet; only for steps of fixed length.
    lost: f64,
}

impl Clock {
    pub fn new(length: StepLength, rate: FrameRate, hz: f32) -> Self {
        let trusted = believable(hz) == hz;
        Self { length, rate, hz: believable(hz), trusted, screen: hz, last: None, open: 0.0, measured: 0.0, lost: 0.0 }
    }

    /// The window is on a screen of another rate now.
    pub fn change_screen(&mut self, hz: f32) {
        (self.hz, self.trusted, self.screen) = (believable(hz), believable(hz) == hz, hz);
    }

    /// Pictures per second not to go beyond, or `None` to follow the screen.
    ///
    /// Waiting for the screen is not enough where several are connected: the desktop may count by the fastest of them. So the rate
    /// of the window's own screen is held here, a little above it so that the two do not work against each other.
    ///
    /// A measured step is never shorter than one picture at the believed rate. So the game would run too fast on a screen
    /// that is faster than that, or that nobody waits for: the rate is held here. A little above a screen that does set the
    /// pace, so that the two do not work against each other.
    pub fn pictures_per_second(&self) -> Option<f32> {
        let rate = match self.rate {
            FrameRate::At(n) => n as f32,
            FrameRate::Display => f32::INFINITY,
            FrameRate::Steps => 60.0,
        };
        match self.length {
            StepLength::Fixed60 => {
                let screen = if self.screen > 0.0 { self.screen * ABOVE_SCREEN } else { f32::INFINITY };
                Some(rate.min(screen)).filter(|r| r.is_finite())
            }
            StepLength::Measured => {
                let screen = if self.trusted { self.hz * ABOVE_SCREEN } else { self.hz };
                Some(if self.rate == FrameRate::Steps { screen } else { rate.min(screen) })
            }
        }
    }

    /// Forgets the time since the last turn: after loading, or when the game was halted.
    pub fn resume(&mut self) {
        self.last = None;
        self.lost = 0.0;
    }

    /// The next turn at time `now` (seconds, never going back).
    pub fn turn(&mut self, now: f64) -> Turn {
        let elapsed = self.last.map_or(SIXTIETH, |last| (now - last).max(0.0));
        self.last = Some(now);
        if self.length == StepLength::Measured {
            // One step for each picture, as long as the last picture took: nothing to blend.
            self.measured = elapsed;
            return Turn { steps: 1, blend: 1.0 };
        }
        self.open += elapsed;
        // One picture for each step: the nearest one, so that a picture that comes a little early or late has one step too.
        // Else a hair of tolerance keeps a screen of exactly 60 from alternating between no step and two.
        let only_steps = self.rate == FrameRate::Steps;
        let early = if only_steps { 0.5 } else { 0.02 };
        let due = ((self.open / SIXTIETH + early).max(0.0) as u32).min(MOST_AT_ONCE);
        let left = self.open - f64::from(due) * SIXTIETH;
        self.open = left.min(SIXTIETH);
        self.lost += left - self.open;
        let blend = if only_steps { 1.0 } else { (self.open.max(0.0) / SIXTIETH) as f32 };
        Turn { steps: due, blend }
    }

    /// The next of the turn's steps.
    pub fn step(&mut self) -> Step {
        let (length, picture) = match self.length {
            StepLength::Measured => (self.measured, 1.0 / self.hz),
            StepLength::Fixed60 => (SIXTIETH, 1.0 / 60.0),
        };
        let lost = (self.lost * 1000.0) as u32;
        self.lost -= f64::from(lost) / 1000.0;
        // A hair more, so that a whole millisecond is not lost to the way numbers are stored.
        Step { milliseconds: (length * 1000.0 + 1e-6) as u32, lost, picture }
    }
}

/// Sleeps for most of the time and looks at the clock for the rest: a sleep often ends a little late.
pub fn wait_until(moment: Instant) {
    /// By so much earlier the sleep is to end.
    const RESERVE: Duration = Duration::from_micros(500);
    if let Some(sleep) = moment.saturating_duration_since(Instant::now()).checked_sub(RESERVE).filter(|s| !s.is_zero()) {
        std::thread::sleep(sleep);
    }
    while Instant::now() < moment {
        std::hint::spin_loop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use duck_seam::{StepCause, StepInput};
    use duck_settings::{Preset, Settings};
    use osp_engine::voice::VoiceReport;

    #[test]
    fn what_the_original_believes() {
        assert_eq!(
            [24.0, 39.9, 40.0, 75.0, 175.0, 209.9, 210.0, 320.0].map(believable),
            [60.0, 60.0, 40.0, 75.0, 175.0, 209.9, 60.0, 60.0]
        );
    }

    /// Steps and milliseconds in each real second, when pictures come at a rate.
    fn speed(length: StepLength, frames: FrameRate, screen: f64) -> (f64, f64, Vec<f32>) {
        const SECONDS: f64 = 20.0;
        let mut clock = Clock::new(length, frames, screen as f32);
        // Whoever asks for fewer pictures than the screen has gets them.
        let rate = clock.pictures_per_second().map_or(screen, |held| screen.min(held.into()));
        clock.turn(0.0);
        clock.step();
        let (mut steps, mut played, mut blends) = (0, 0, vec![]);
        for i in 1..=(rate * SECONDS) as u32 {
            // Pictures are never quite on time.
            let late = f64::from(i * 7919 % 11) / 11.0 * 0.1;
            let turn = clock.turn((f64::from(i) + late) / rate);
            steps += turn.steps;
            played += (0..turn.steps).map(|_| clock.step().milliseconds).sum::<u32>();
            blends.push(turn.blend);
        }
        (f64::from(steps) / SECONDS, f64::from(played) / 1000.0 / SECONDS, blends)
    }

    /// The first try-out ran at more than twice the speed on a screen of 175 Hz.
    #[test]
    fn the_game_is_as_fast_on_every_screen() {
        for preset in [Preset::Original, Preset::Modern] {
            let settings = Settings::new(preset);
            for screen in [20.0, 30.0, 45.0, 59.94, 60.0, 75.0, 100.0, 120.0, 144.0, 165.0, 175.0, 240.0, 320.0, 500.0] {
                let (steps, played, blends) = speed(settings.step_length, settings.frame_rate, screen);
                assert!((steps - 60.0).abs() < 0.6, "{preset:?}: {steps} steps a second on a screen of {screen} Hz");
                assert!((played - 0.96).abs() < 0.01, "{preset:?}: {played} s of the game in a second on {screen} Hz");
                assert!(blends.iter().all(|b| (0.0..=1.0).contains(b)));
            }
        }
    }

    #[test]
    fn four_pictures_for_a_step_show_four_moments() {
        let mut clock = Clock::new(StepLength::Fixed60, FrameRate::Display, 240.0);
        clock.turn(0.0);
        let blends: Vec<f32> = (1..=240).map(|i| clock.turn(f64::from(i) / 240.0).blend).collect();
        let apart: Vec<f32> = blends.windows(2).map(|w| (w[1] - w[0]).rem_euclid(1.0)).collect();
        assert!(apart.iter().all(|d| (d - 0.25).abs() < 0.01), "{apart:?}");
    }

    /// The game's clock drops what is left of a millisecond in every step, as the original's does; films keep real time.
    #[test]
    fn ten_seconds_are_9600_milliseconds_of_the_game_and_ten_seconds_of_film() {
        for rate in [FrameRate::Display, FrameRate::Steps] {
            let mut clock = Clock::new(StepLength::Fixed60, rate, 175.0);
            let (mut steps, mut game, mut film, mut picture) = (0, 0, 0.0, 0);
            while steps < 600 {
                let turn = clock.turn(f64::from(picture) / 175.0);
                picture += 1;
                for _ in 0..turn.steps {
                    let step = clock.step();
                    let cause = StepCause {
                        input: StepInput::default(),
                        step_ms: step.milliseconds,
                        picture: step.picture,
                        lost_ms: step.lost,
                        voices: VoiceReport::default(),
                        now: Default::default(),
                        can_write: true,
                        own: Default::default(),
                    };
                    (steps, game, film) = (steps + 1, game + step.milliseconds, film + cause.seconds());
                }
            }
            assert_eq!((steps, game), (600, 9600), "{rate:?}");
            assert!((film - 10.0).abs() < 0.001, "{rate:?}: {film} s of film");
            assert!((f64::from(picture) / 175.0 - 10.0).abs() < 0.05, "{rate:?}: in {picture} pictures");
        }
    }

    /// Pictures a fifth of a second apart, more than the clock makes up for: the game falls behind, a film keeps up with its sound.
    #[test]
    fn films_keep_up_with_a_slow_machine() {
        let mut clock = Clock::new(StepLength::Fixed60, FrameRate::Display, 175.0);
        clock.turn(0.0);
        clock.step();
        let (mut steps, mut lost) = (0, 0);
        for i in 1..=100 {
            let turn = clock.turn(f64::from(i) / 5.0);
            steps += turn.steps;
            lost += (0..turn.steps).map(|_| clock.step().lost).sum::<u32>();
        }
        assert_eq!(steps, 800, "the game makes eight steps for a picture");
        let film = f64::from(steps) / 60.0 + f64::from(lost) / 1000.0;
        assert!((film - 20.0).abs() < 0.03, "{film} s of film");
        // Loading is no time that was lost.
        clock.resume();
        clock.turn(99.0);
        assert_eq!(clock.step().lost, 0);
    }

    /// On a weak PC everything is as fast as on others.
    #[test]
    fn the_game_keeps_its_speed_at_eight_pictures_a_second() {
        let mut clock = Clock::new(StepLength::Fixed60, FrameRate::Display, 60.0);
        clock.turn(0.0);
        let steps: u32 = (1..=80).map(|i| clock.turn(f64::from(i) / 8.0).steps).sum();
        assert!((599..=600).contains(&steps), "{steps} in ten seconds");
    }

    #[test]
    fn a_pause_of_the_machine_is_not_hurried_through() {
        for rate in [FrameRate::Display, FrameRate::Steps] {
            let mut clock = Clock::new(StepLength::Fixed60, rate, 60.0);
            clock.turn(0.0);
            assert_eq!(clock.turn(5.0).steps, MOST_AT_ONCE);
            assert!(clock.turn(5.0 + SIXTIETH).steps <= 2);
            clock.resume();
            assert!(clock.turn(99.0).steps <= 2);
        }
    }

    #[test]
    fn nobody_waits_for_what_is_over_and_nothing_comes_too_early() {
        let begin = Instant::now();
        wait_until(begin);
        for wait in [Duration::from_micros(200), Duration::from_millis(3)] {
            let moment = Instant::now() + wait;
            wait_until(moment);
            assert!(Instant::now() >= moment);
        }
    }

    #[test]
    fn who_holds_the_picture_rate() {
        let held = |length, rate, hz| Clock::new(length, rate, hz).pictures_per_second();
        assert_eq!(held(StepLength::Fixed60, FrameRate::Steps, 144.0), Some(60.0));
        // Another, faster screen may set the pace of the desktop: the window's own is held.
        assert_eq!(held(StepLength::Fixed60, FrameRate::Display, 144.0), Some(144.0 * ABOVE_SCREEN));
        assert_eq!(held(StepLength::Fixed60, FrameRate::Display, 240.0), Some(240.0 * ABOVE_SCREEN));
        assert_eq!(held(StepLength::Fixed60, FrameRate::Display, 0.0), None, "nobody knows the screen");
        let mut clock = Clock::new(StepLength::Fixed60, FrameRate::Display, 175.0);
        clock.change_screen(60.0);
        assert_eq!(clock.pictures_per_second(), Some(60.0 * ABOVE_SCREEN));
        assert_eq!(held(StepLength::Fixed60, FrameRate::At(90), 144.0), Some(90.0));
        assert_eq!(held(StepLength::Measured, FrameRate::At(30), 144.0), Some(30.0));
    }

    /// The original's own rule: a step for every picture, in whole milliseconds, and the game knows how long a picture lasts.
    #[test]
    fn measured_steps_drop_the_rest_too() {
        for (hz, milliseconds) in [(50.0, 20), (60.0, 16), (75.0, 13), (144.0, 6), (175.0, 5)] {
            let mut clock = Clock::new(StepLength::Measured, FrameRate::Display, hz);
            for i in 0..100 {
                assert_eq!(clock.turn(f64::from(i) / f64::from(hz)).steps, 1);
                let step = clock.step();
                assert_eq!(step.picture, 1.0 / hz);
                assert!(i == 0 || step.milliseconds == milliseconds, "{hz} Hz: {step:?}");
            }
        }
    }
}
