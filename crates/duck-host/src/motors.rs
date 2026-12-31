//! From how strong the motors shall be to what is written to the pad.
//!
//! The Steam Controller of 2025 has no wire and stops its motors by itself 50 ms after the last command. SDL writes when a value changes and then
//! only every 40 ms, so of a short punch three or four commands are on the way, and one that is lost is half of it. So for this pad a command is said
//! again every 20 ms: one can get lost and nothing is felt of that. Other pads hold what they were told; they hear of changes only.
//!
//! What gets stronger is sent at once. What fades is sent in steps, not for each picture.

use sdl3_sys::everything::*;
use std::ffi::CStr;
use std::time::Instant;

/// Seconds between two commands: while it fades, and if nothing changes for a pad that forgets and for one that does not.
const FADING: f64 = 0.016;
const FORGETS: f64 = 0.02;
const REMEMBERS: f64 = 0.1;
/// Strengths are rounded to so many steps: nobody feels finer ones.
const FINE: f32 = 50.0;
/// For SDL, in milliseconds. If nothing is asked for any more it ends by itself: while a level is read, or if the program hangs.
const LASTS: u32 = 250;

/// Decides what to send and when.
#[derive(Debug, Default)]
pub struct Sender {
    sent: [u16; 2],
    at: f64,
    is_odd: bool,
}

impl Sender {
    /// `now` in seconds. `None`: nothing is to be sent.
    pub fn next(&mut self, wanted: [f32; 2], now: f64, forgets: bool) -> Option<[u16; 2]> {
        let wanted = wanted.map(|w| ((w.clamp(0.0, 1.0) * FINE).round() / FINE * f32::from(u16::MAX - 1)) as u16 & !1);
        let before = self.sent.map(|s| s & !1);
        let since = now - self.at;
        let is_due = if wanted == [0; 2] {
            before != wanted
        } else if wanted.iter().zip(before).any(|(w, b)| *w > b) {
            true
        } else if wanted != before {
            since >= FADING
        } else {
            since >= if forgets { FORGETS } else { REMEMBERS }
        };
        if !is_due {
            return None;
        }
        // SDL does not write what it has written already. The last bit is not felt, but makes it another value.
        self.is_odd = forgets && wanted != [0; 2] && !self.is_odd;
        self.at = now;
        self.sent = wanted.map(|w| if w > 0 { w | u16::from(self.is_odd) } else { 0 });
        Some(self.sent)
    }
}

/// The motors of the pad that is open.
pub struct Motors {
    sender: Sender,
    begin: Instant,
    pad: Option<u32>,
    commands: usize,
    refused: usize,
    /// The longest that a command took, in seconds.
    longest: f32,
    /// What SDL said so far, for which pad: each is told once.
    answers: Vec<(Option<u32>, Result<(), String>)>,
    /// For a test that must not be disturbed: what SDL said is not told.
    pub is_quiet: bool,
}

impl Default for Motors {
    fn default() -> Self {
        Self { sender: Sender::default(), begin: Instant::now(), pad: None, commands: 0, refused: 0, longest: 0.0, answers: vec![], is_quiet: false }
    }
}

impl Motors {
    /// To be asked for in every picture. The heavy motor and the light one, from 0 to 1.
    pub fn run(&mut self, wanted: [f32; 2]) {
        let is_off = wanted.iter().all(|w| *w <= 0.0);
        if is_off && self.sender.sent == [0; 2] {
            return;
        }
        let pad = open_pad();
        let id = pad.map(|p| p.0 .0);
        if id != self.pad {
            (self.pad, self.sender) = (id, Sender::default());
        }
        let forgets = pad.is_some_and(|(_, pad)| unsafe { is_steam_controller(SDL_GetGamepadVendor(pad), SDL_GetGamepadProduct(pad)) });
        let Some([heavy, light]) = self.sender.next(wanted, self.begin.elapsed().as_secs_f64(), forgets) else { return };
        let result = match pad {
            None => Err("there is no pad".into()),
            Some((_, pad)) => {
                let before = Instant::now();
                let is_written = unsafe { SDL_RumbleGamepad(pad, heavy, light, LASTS) };
                self.longest = self.longest.max(before.elapsed().as_secs_f32());
                self.commands += 1;
                self.refused += usize::from(!is_written);
                if is_written { Ok(()) } else { Err(unsafe { CStr::from_ptr(SDL_GetError()) }.to_string_lossy().into_owned()) }
            }
        };
        let answer = (id, result);
        if self.is_quiet || self.answers.contains(&answer) {
            return;
        }
        match &answer.1 {
            Ok(()) => crate::tell!("the pad is asked to vibrate, and SDL says yes; {}", if forgets { "said again every 20 ms" } else { "said again only if it changes" }),
            Err(why) => crate::tell!("the pad cannot vibrate: {why}"),
        }
        self.answers.push(answer);
    }

    /// How many went out.
    pub fn commands(&self) -> usize {
        self.commands - self.refused
    }

    /// For the log.
    pub fn summary(&self) -> Option<String> {
        let Self { commands, refused, longest, .. } = self;
        (*commands > 0).then(|| format!("{commands} commands to the motors, {refused} refused, the longest took {:.1} ms", longest * 1000.0))
    }
}

/// With its puck, by cable and by Bluetooth.
fn is_steam_controller(vendor: u16, product: u16) -> bool {
    vendor == 0x28de && (0x1302..=0x1305).contains(&product)
}

/// The pad that is read, among all that are connected.
pub fn open_pad() -> Option<(SDL_JoystickID, *mut SDL_Gamepad)> {
    unsafe {
        let mut count = 0;
        let ids = SDL_GetGamepads(&mut count);
        if ids.is_null() {
            return None;
        }
        let all = std::slice::from_raw_parts(ids, count as usize);
        let open = all.iter().map(|id| (*id, SDL_GetGamepadFromID(*id))).find(|p| !p.1.is_null());
        SDL_free(ids.cast());
        open
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// When something is sent and how strong the heavy motor is then, in milliseconds and percent, if this is wanted in each picture of 6 ms.
    fn sent(wanted: impl Fn(u32) -> f32, forgets: bool) -> Vec<(u32, u32)> {
        let mut sender = Sender::default();
        let percent = |v: u16| (f32::from(v) / 655.35).round() as u32;
        (0..50).map(|i| i * 6).filter_map(|ms| Some((ms, percent(sender.next([wanted(ms), 0.0], 1.0 + f64::from(ms) / 1000.0, forgets)?[0])))).collect()
    }

    #[test]
    fn a_punch_is_said_at_once_and_again_and_its_end_too() {
        let punch = |ms| if (12..100).contains(&ms) { 1.0 } else { 0.0 };
        assert_eq!(sent(punch, true), [(12, 100), (36, 100), (60, 100), (84, 100), (102, 0)]);
        assert_eq!(sent(punch, false), [(12, 100), (102, 0)], "a pad that holds what it was told");
    }

    #[test]
    fn a_new_one_does_not_wait_and_what_fades_goes_in_steps() {
        let two = |ms| if ms < 30 { 0.5 } else if ms < 48 { 1.0 } else { 0.0 };
        assert_eq!(sent(two, true), [(0, 50), (24, 50), (30, 100), (48, 0)]);
        let fades = sent(|ms| 1.0 - ms as f32 / 100.0, true);
        // Only the end does not wait.
        let fading = &fades[..fades.len() - 1];
        assert!(fading.len() > 4 && fading.windows(2).all(|w| w[1].0 - w[0].0 >= 16 && w[1].1 < w[0].1), "{fades:?}");
    }

    #[test]
    fn the_same_again_is_another_value_for_sdl() {
        let mut sender = Sender::default();
        let values: Vec<_> = (0..4).filter_map(|i| sender.next([1.0, 0.4], f64::from(i) * 0.03 + 1.0, true)).collect();
        assert_eq!(values.len(), 4);
        assert!(values.windows(2).all(|w| w[0] != w[1] && w[0][0].abs_diff(w[1][0]) == 1));
    }

    #[test]
    fn only_the_steam_controller_forgets() {
        assert!(is_steam_controller(0x28de, 0x1304) && !is_steam_controller(0x28de, 0x11ff) && !is_steam_controller(0x045e, 0x1304));
    }
}
