//! A play in a small file: everything that went into its steps, so that it can be played again.
//!
//! Text, one line for each thing. First the head: `name = value`. Then a line for every step in which something is other than in the
//! step before: its number, counted from 1 over all levels, and what changed. A value stands until another one comes, but
//! what the mixer said belongs to its step alone. A line that begins with `#` only tells something, such as what a script passed over. Last `end` and the number of steps; without it the program was cut off, and the
//! play goes to the last whole line. Nothing in it says who played or
//! where the game lies, but the player's kept games are in it.
//!
//! | Field | Meaning |
//! |---|---|
//! | `ms` | Length of the step |
//! | `picture` | Length of a picture, in seconds |
//! | `keys` | Scan codes that are down |
//! | `pad` | What the game reads: three axes, and the buttons as bits, button 1 the lowest |
//! | `camera` | The stick for the camera |
//! | `raw` | The pad as it is: both sticks, both triggers, buttons. For looking things up, not for playing |
//! | `now` | The player's date and time |
//! | `can_write` | Whether games could be kept |
//! | `saves_after_level` | Whether a game is kept by itself; not in older plays, which have no such thing |
//! | `continues` | The player took CONTINUE, in this step alone |
//! | `leaves_map` | The player took TO THE MENU on the plates of a world, in this step alone |
//! | `lost` | Milliseconds before the step for which none was made, for this step alone |
//! | `ended`, `moved` | Voices: see `VoiceReport` |

use crate::controls::RealPad;
use duck_seam::{GamePad, StepCause, StepInput};
use osp_engine::session::Moment;
use osp_engine::voice::{VoiceId, VoiceReport};
use std::fmt::Write as _;
use std::io::{self, Write};
use std::str::FromStr;

const FORMAT: &str = "3";
/// Older ones that can still be read. The first had no `now` and no `can_write`, and in both the stick for the camera did nothing yet.
const READABLE: [&str; 3] = ["1", "2", FORMAT];
/// After so many steps at most everything is with the system: about a second.
const STEPS_UNSAFE: u64 = 60;

pub struct Recorder<W: Write> {
    out: W,
    step: u64,
    last: Option<(StepCause, Option<RealPad>)>,
    /// Steps since the last line went out for sure.
    waiting: u64,
}

fn list<T: ToString>(all: impl IntoIterator<Item = T>) -> String {
    let all: Vec<String> = all.into_iter().map(|x| x.to_string()).collect();
    if all.is_empty() { "-".into() } else { all.join(",") }
}

fn keys(input: &StepInput) -> String {
    list((0..=u8::MAX).filter(|k| input.key(*k)))
}

fn pad(pad: Option<GamePad>) -> String {
    pad.map_or("-".into(), |p| list(p.axes.map(i64::from).into_iter().chain([p.buttons.into()])))
}

fn voices(all: &[VoiceId]) -> String {
    list(all.iter().map(|v| v.0))
}

impl<W: Write> Recorder<W> {
    /// `head` is written as it is: names and values without line ends.
    pub fn begin(mut out: W, head: &[(&str, String)]) -> io::Result<Self> {
        writeln!(out, "format = {FORMAT}")?;
        for (name, value) in head {
            writeln!(out, "{name} = {value}")?;
        }
        out.flush()?;
        Ok(Self { out, step: 0, last: None, waiting: 0 })
    }

    /// Before the game makes the step.
    pub fn note(&mut self, cause: &StepCause, raw: Option<RealPad>) -> io::Result<()> {
        self.step += 1;
        self.waiting += 1;
        let before = self.last.as_ref();
        let mut line = String::new();
        let mut field = |name: &str, now: String, then: Option<String>| {
            if then.is_none_or(|then| then != now) {
                let _ = write!(line, " {name}={now}");
            }
        };
        field("ms", cause.step_ms.to_string(), before.map(|b| b.0.step_ms.to_string()));
        // This way of writing reads back as the same number.
        field("picture", format!("{:?}", cause.picture), before.map(|b| format!("{:?}", b.0.picture)));
        field("keys", keys(&cause.input), before.map(|b| keys(&b.0.input)));
        field("pad", pad(cause.input.pad), before.map(|b| pad(b.0.input.pad)));
        field("camera", list(cause.input.camera), before.map(|b| list(b.0.input.camera)));
        let written = |raw: Option<RealPad>| raw.map_or("-".into(), |r| list(r.numbers()));
        field("raw", written(raw), before.map(|b| written(b.1)));
        field("now", cause.now.to_string(), before.map(|b| b.0.now.to_string()));
        field("can_write", cause.can_write.to_string(), before.map(|b| b.0.can_write.to_string()));
        field("saves_after_level", cause.own.saves_after_level.to_string(), Some(before.is_some_and(|b| b.0.own.saves_after_level).to_string()));
        field("continues", cause.own.continues.to_string(), Some("false".into()));
        field("leaves_map", cause.own.leaves_map.to_string(), Some("false".into()));
        field("lost", cause.lost_ms.to_string(), Some("0".into()));
        for (name, said) in [("ended", &cause.voices.ended), ("moved", &cause.voices.moved_on)] {
            field(name, voices(said), Some("-".into()));
        }
        if !line.is_empty() {
            writeln!(self.out, "{}{line}", self.step)?;
        }
        self.last = Some((cause.clone(), raw));
        if self.waiting >= STEPS_UNSAFE {
            self.out.flush()?;
            self.waiting = 0;
        }
        Ok(())
    }

    /// For whoever looks into the file. It is with the system at once.
    pub fn say(&mut self, text: &str) -> io::Result<()> {
        writeln!(self.out, "# after step {}: {}", self.step, text.replace(['\n', '\r'], " "))?;
        self.out.flush()
    }

    pub fn end(mut self) -> io::Result<W> {
        writeln!(self.out, "end {}", self.step)?;
        self.out.flush()?;
        Ok(self.out)
    }
}

/// A play that was read.
#[derive(Clone, Debug, PartialEq)]
pub struct Play {
    pub head: Vec<(String, String)>,
    pub steps: Vec<StepCause>,
    /// The file has its end.
    pub is_whole: bool,
}

fn numbers<T: FromStr>(text: &str) -> Option<Vec<T>> {
    if text == "-" { Some(vec![]) } else { text.split(',').map(|n| n.parse().ok()).collect() }
}

/// Changes a step by the fields of a line.
fn change(cause: &mut StepCause, fields: &str) -> Option<()> {
    for field in fields.split_whitespace() {
        let (name, value) = field.split_once('=')?;
        match name {
            "ms" => cause.step_ms = value.parse().ok()?,
            "picture" => cause.picture = value.parse().ok()?,
            "keys" => {
                let mut input = StepInput::default();
                (input.pad, input.camera) = (cause.input.pad, cause.input.camera);
                numbers(value)?.into_iter().for_each(|k| input.press_key(k));
                cause.input = input;
            }
            "pad" => {
                cause.input.pad = match numbers::<i64>(value)?[..] {
                    [] => None,
                    [x, y, z, buttons] => {
                        let axis = |v: i64| i16::try_from(v).ok();
                        Some(GamePad { axes: [axis(x)?, axis(y)?, axis(z)?], buttons: buttons.try_into().ok()? })
                    }
                    _ => return None,
                }
            }
            "camera" => cause.input.camera = numbers(value)?.try_into().ok()?,
            "lost" => cause.lost_ms = value.parse().ok()?,
            "ended" => cause.voices.ended = numbers(value)?.into_iter().map(VoiceId).collect(),
            "moved" => cause.voices.moved_on = numbers(value)?.into_iter().map(VoiceId).collect(),
            "now" => cause.now = Moment::read(value)?,
            "can_write" => cause.can_write = value.parse().ok()?,
            "saves_after_level" => cause.own.saves_after_level = value.parse().ok()?,
            "continues" => cause.own.continues = value.parse().ok()?,
            "leaves_map" => cause.own.leaves_map = value.parse().ok()?,
            "raw" => {}
            _ => return None,
        }
    }
    Some(())
}

impl Play {
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut play = Self { head: vec![], steps: vec![], is_whole: false };
        let mut now = StepCause { input: StepInput::default(), step_ms: 0, picture: 0.0, lost_ms: 0, voices: VoiceReport::default(), now: Default::default(), can_write: true, own: Default::default() };
        // A last line without its end was cut off.
        for (i, line) in text.split_inclusive('\n').enumerate().filter(|(_, l)| l.ends_with('\n')) {
            // Not more than the end of the line: a value may be empty.
            let line = line.trim_end_matches(['\n', '\r']);
            if line.starts_with('#') {
                continue;
            }
            let bad = || format!("line {} is no line of a play: {line}", i + 1);
            if play.steps.is_empty() {
                if let Some((name, value)) = line.split_once(" = ") {
                    play.head.push((name.into(), value.into()));
                    continue;
                }
            }
            let (first, rest) = line.split_once(' ').ok_or_else(bad)?;
            let is_end = first == "end";
            let step: usize = if is_end { rest } else { first }.parse().map_err(|_| bad())?;
            let same = if is_end { step } else { step.checked_sub(1).ok_or_else(bad)? };
            if same < play.steps.len() || play.is_whole {
                return Err(bad());
            }
            // What the mixer said was for one step, and so were lost time and what the player took on our own lines.
            (now.voices, now.lost_ms, now.own.continues, now.own.leaves_map) = (VoiceReport::default(), 0, false, false);
            play.steps.resize(same, now.clone());
            if is_end {
                play.is_whole = true;
            } else {
                change(&mut now, rest).ok_or_else(bad)?;
                play.steps.push(now.clone());
            }
        }
        match play.value("format") {
            Some(FORMAT) => Ok(play),
            Some(format) if READABLE.contains(&format) => {
                play.steps.iter_mut().for_each(|s| s.input.camera = [0, 0]);
                Ok(play)
            }
            other => Err(format!("a play of the format {other:?}, not {FORMAT}")),
        }
    }

    pub fn value(&self, name: &str) -> Option<&str> {
        self.head.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Steps in which now this and now that changes.
    fn steps() -> Vec<StepCause> {
        (0..400u32)
            .map(|i| {
                let mut input = StepInput::default();
                if i % 50 > 20 {
                    input.press_key(200);
                }
                if i % 7 == 0 {
                    input.press_key(45);
                }
                input.pad = (i > 100).then(|| GamePad { axes: [(i / 9) as i16 * -300, 5, -32767], buttons: i / 40 });
                input.camera = [0, (i / 200) as i16];
                let ended = if i % 60 == 59 { vec![VoiceId(i), VoiceId(3)] } else { vec![] };
                let voices = VoiceReport { ended, moved_on: if i == 399 { vec![VoiceId(9)] } else { vec![] } };
                let now = Moment { year: 2026, month: 12, day: 31, hour: 23, minute: 59, second: (i / 60) as u8 };
                StepCause { input, step_ms: 16 + u32::from(i % 3 != 0), picture: 1.0 / 60.0, lost_ms: if i % 90 == 40 { i } else { 0 }, voices, now, can_write: i != 300, own: Default::default() }
            })
            .collect()
    }

    fn written(steps: &[StepCause]) -> Recorder<Vec<u8>> {
        let mut recorder = Recorder::begin(vec![], &[("level", "trail".into()), ("original", "no, because: a = b".into())]).unwrap();
        steps.iter().for_each(|s| recorder.note(s, None).unwrap());
        recorder
    }

    #[test]
    fn a_play_reads_back() {
        let steps = steps();
        let text = String::from_utf8(written(&steps).end().unwrap()).unwrap();
        let play = Play::parse(&text).unwrap();
        assert!(play.is_whole && play.steps == steps);
        assert_eq!((play.value("level"), play.value("original")), (Some("trail"), Some("no, because: a = b")));
        // Nothing changes for long: nothing is written.
        let still = vec![steps[1].clone(); 1000];
        assert!(written(&still).end().unwrap().len() < 200);
        assert_eq!(Play::parse(&String::from_utf8(written(&still).end().unwrap()).unwrap()).unwrap().steps, still);
    }

    #[test]
    fn a_play_that_was_cut_off_goes_to_its_last_whole_line() {
        let steps = steps();
        let text = String::from_utf8(written(&steps).end().unwrap()).unwrap();
        let play = Play::parse(&text[..text.len() / 2]).unwrap();
        assert!(!play.is_whole && play.steps.len() > 100);
        assert_eq!(play.steps[..], steps[..play.steps.len()]);
    }

    /// The player moved the stick already when it turned nothing.
    #[test]
    fn in_older_plays_the_stick_for_the_camera_does_nothing() {
        let camera = |format: u32| Play::parse(&format!("format = {format}\n1 ms=16 camera=500,0\nend 1\n")).unwrap().steps[0].input.camera;
        assert_eq!([1, 2, 3].map(camera), [[0, 0], [0, 0], [500, 0]]);
    }

    #[test]
    fn mistakes_are_refused() {
        for bad in ["", "format = 4\n", "format = 1\n1 ms=x\n", "format = 1\n5 ms=16\n3 ms=17\n", "format = 1\nnonsense\n", "format = 1\n1 what=1\n"] {
            assert!(Play::parse(bad).is_err(), "{bad:?}");
        }
    }
}
