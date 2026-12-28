//! The original's own mixing loop: 22050 Hz, 16 bits, nearest sample, its shortcuts and its slips.
//!
//! Only the preset Original uses it. It works on whole numbers and gives the same samples as the original, which
//! `tests/original.rs` checks. The slips kept here can hardly be heard; they are kept because "unfixed" is easier to prove
//! than "almost the same".
//!
//! There are two ways through it. The general one takes the nearest lower sample at any rate. Sounds from memory at exactly
//! the mixer's rate, at half and at twice of it take one of six shortcuts, each with rules of its own at the end of a sound.

use osp_engine::voice::Fixed;
use std::collections::VecDeque;
use std::sync::Arc;

/// Voices the original can hold.
pub const SLOTS: usize = 64;
/// It does not mix a voice that would be this quiet or quieter.
pub const TOO_QUIET: u8 = 3;
/// Rate it mixes at.
pub const RATE: u32 = 22050;
/// Frames mixed at a time; the choice of voices holds for one block.
pub const BLOCK: usize = 220;
/// The loop fetches this many frames at once, and a sound that ends within them loses what is left of them.
const GROUP: usize = 4;

/// A sound in the loop's terms.
#[derive(Clone)]
pub struct Tune {
    pub samples: Arc<[i16]>,
    pub stereo: bool,
    pub rate: u32,
    /// Number of frames. There may be more in `samples`: the loop looks one ahead.
    pub end: usize,
    /// First and end frame of the part that repeats.
    pub repeat: Option<std::ops::Range<usize>>,
    /// Read from the disc while it plays: always goes the general way below.
    pub streamed: bool,
}

/// One voice. Positions count 256ths of a frame.
pub struct Voice {
    tune: Tune,
    at: u32,
    step: u32,
    pub volume: u8,
    pub pan: u8,
    pub priority: i32,
    pub paused: bool,
    pub next: VecDeque<Tune>,
    change: Option<Change>,
    pitch: Fixed,
    /// How often another sound has begun since somebody looked; see [`osp_engine::voice::VoiceReport::moved_on`].
    pub moved_on: usize,
}

/// Another sound that waits until this one has faded out.
struct Change {
    tune: Tune,
    /// Frames until then.
    left: usize,
}

/// Length of the fade: one second.
const FADE: usize = RATE as usize;

/// Way per output frame in 256ths of a frame.
fn step(rate: u32, pitch: Fixed) -> u32 {
    if pitch.0 == 0 { 1 } else { Fixed(((rate << 8) / RATE) as i32).times(pitch).0.max(0) as u32 }
}

/// The loop's last operation: the double, cut to 16 bits.
fn twice(v: i32) -> i16 {
    (v << 1) as i16
}

/// The six shortcuts. Here a position is a whole frame.
struct Shortcut<'a> {
    voice: &'a Voice,
    at: usize,
    end: usize,
    /// Factors for the sides: twice volume times side.
    mono: [i32; 2],
    stereo: i32,
    made: Vec<[i16; 2]>,
}

impl<'a> Shortcut<'a> {
    fn new(voice: &'a Voice) -> Self {
        let (volume, pan) = (i32::from(voice.volume), i32::from(voice.pan));
        // A slip: 128 does not fit into the signed byte used here, so on the far left the left side is turned around.
        let mono = [volume * i32::from((128 - pan) as i8) * 2, volume * pan * 2].map(|f| i32::from(f as i16));
        let stereo = i32::from((volume << 8) as i16);
        Self { voice, at: (voice.at >> 8) as usize, end: voice.end(), mono, stereo, made: vec![] }
    }

    /// Back to where the sound repeats, or `false`.
    fn repeat(&mut self) -> bool {
        self.voice.tune.repeat.as_ref().map(|r| self.at = r.start).is_some()
    }

    /// Four frames from two samples and the one after them.
    fn halves(&mut self, samples: [i32; 3]) {
        let [a, b, c] = samples.map(|s| self.mono.map(|f| (s * f) >> 16));
        let mean = |a: [i32; 2], b: [i32; 2]| [0, 1].map(|s| twice((a[s] + b[s]) >> 1));
        self.made.extend([a.map(twice), mean(a, b), b.map(twice), mean(b, c)]);
    }

    fn mono_half(&mut self, frames: usize) -> bool {
        let v = self.voice;
        for _ in 0..frames / 4 {
            self.halves([0, 1, 2].map(|i| v.one(self.at + i)));
            self.at += 2;
            if self.at + 3 >= self.end {
                // The rest, with the very first samples of the sound behind it, comes on top of the frames asked for.
                let next = if self.at + 1 == self.end { v.one(0) } else { v.one(self.at + 1) };
                let last = if self.at + 1 == self.end { v.one(1) } else { v.one(0) };
                self.halves([v.one(self.at), next, last]);
                if !self.repeat() {
                    return false;
                }
            }
        }
        true
    }

    fn mono_same(&mut self, frames: usize) -> bool {
        let v = self.voice;
        let frame = |s: &Self, at| s.mono.map(|f| ((v.one(at) * f) >> 16) as i16);
        for _ in 0..frames / 4 {
            self.made.extend([0, 1, 2, 3].map(|i| frame(self, self.at + i).map(|x| twice(x.into()))));
            self.at += 4;
            if self.at + 4 > self.end {
                // What is left of a length that is no multiple of four, on top of the frames asked for, and at half volume.
                let rest: Vec<_> = (self.end - self.end % 4..self.end).map(|at| frame(self, at)).collect();
                self.made.extend(rest);
                if !self.repeat() {
                    return false;
                }
            }
        }
        true
    }

    fn mono_double(&mut self, frames: usize) -> bool {
        let v = self.voice;
        for _ in 0..frames / 2 {
            let mut s = [0, 1, 2, 3].map(|i| v.one(self.at + i));
            self.at += 4;
            let over = self.at + 4 > self.end;
            let goes_on = !over || self.repeat();
            if over && goes_on {
                // The first two samples of the repeat are added to the last two of the sound, and so heard at the same time.
                for i in 0..2 {
                    s[2 + i] = (s[2 + i] + v.one(self.at + i)).clamp(-32768, 32767);
                }
                self.at += 2;
            }
            self.made.extend([s[0] + s[1], s[2] + s[3]].map(|sum| self.mono.map(|f| ((sum * f) >> 16) as i16)));
            if !goes_on {
                return false;
            }
        }
        true
    }

    /// After a stereo shortcut has taken frames: goes back if the end is reached; `false` when the sound is over.
    fn stereo_goes_on(&mut self) -> bool {
        self.at < self.end || self.repeat()
    }

    fn stereo_half(&mut self, frames: usize) -> bool {
        let v = self.voice;
        let sum = |s: &Self, a: [i32; 2], b: [i32; 2]| [0, 1].map(|i| (((a[i] + b[i]) * s.stereo) >> 16) as i16);
        for _ in 0..frames / 4 {
            // The frame after each one is what follows in memory for the second pair, and comes from the repeat for the first.
            let (a, behind) = (v.both(self.at), v.both(self.at + 1));
            let single = |s: &Self, a: [i32; 2]| a.map(|x| ((x * s.stereo) >> 16) as i16);
            self.at += 1;
            if !self.stereo_goes_on() {
                // Slips at the end: half volume, and the frame behind the sound in full.
                self.made.extend([single(self, a), single(self, a), behind.map(|x| x as i16), behind.map(|x| x as i16)]);
                return false;
            }
            let (b, c) = (v.both(self.at), v.both(self.at + 1));
            self.at += 1;
            if !self.stereo_goes_on() {
                self.made.extend([single(self, a), single(self, a), single(self, behind), single(self, behind)]);
                return false;
            }
            self.made.extend([sum(self, a, a), sum(self, a, b), sum(self, b, b), sum(self, behind, c)]);
        }
        true
    }

    fn stereo_same(&mut self, frames: usize) -> bool {
        let v = self.voice;
        for _ in 0..frames / 4 {
            let mut group = [[0i16; 2]; 4];
            for pair in 0..2 {
                for frame in &mut group[pair * 2..][..2] {
                    *frame = v.both(self.at).map(|s| ((s * self.stereo) >> 16) as i16);
                    self.at += 1;
                }
                if !self.stereo_goes_on() {
                    // The last frames stay at half volume.
                    self.made.extend(group);
                    return false;
                }
            }
            // A slip: the doubling runs across the four samples of a pair, so each takes over the sign of the one before it.
            for pair in group.chunks_mut(2) {
                let mut before = 0;
                for sample in pair.as_flattened_mut() {
                    let now = *sample;
                    *sample = twice(now.into()) | i16::from(before < 0);
                    before = now;
                }
            }
            self.made.extend(group);
        }
        true
    }

    fn stereo_double(&mut self, frames: usize) -> bool {
        let v = self.voice;
        for _ in 0..frames / 2 {
            let mut group = [[0i16; 2]; 2];
            for frame in &mut group {
                let (a, b) = (v.both(self.at), v.both(self.at + 1));
                // A slip: the left side is made of the right one of the first frame.
                *frame = [a[1] + b[0], a[1] + b[1]].map(|sum| ((sum * self.stereo) >> 16) as i16);
                self.at += 2;
                if !self.stereo_goes_on() {
                    return false;
                }
            }
            self.made.extend(group);
        }
        true
    }
}

impl Voice {
    pub fn new(tune: Tune, pitch: Fixed, priority: i32) -> Self {
        let step = step(tune.rate, pitch);
        Self { tune, at: 0, step, volume: 0, pan: 64, priority, paused: false, next: VecDeque::new(), change: None, pitch, moved_on: 0 }
    }

    pub fn set_pitch(&mut self, pitch: Fixed) {
        self.pitch = pitch;
        self.step = step(self.tune.rate, pitch);
    }

    pub fn tune(&self) -> &Tune {
        &self.tune
    }

    /// Fades out, then begins `tune`.
    pub fn change(&mut self, tune: Tune) {
        self.change = Some(Change { tune, left: FADE });
    }

    /// What begins when the sound is at its end.
    fn next(&mut self) -> Option<Tune> {
        let next = self.next.pop_front();
        self.moved_on += usize::from(next.is_some() && self.change.is_none());
        next
    }

    /// Takes `frames` off a fade, and gives the volume for them.
    fn fade(&mut self, frames: usize) -> u8 {
        let Some(change) = &mut self.change else { return self.volume };
        let volume = usize::from(self.volume) * change.left / FADE;
        change.left = change.left.saturating_sub(frames);
        if volume == 0 && change.left == 0 {
            self.tune = change.tune.clone();
            self.change = None;
            self.next.clear();
            self.at = 0;
            self.moved_on += 1;
            self.set_pitch(self.pitch);
            return self.volume;
        }
        volume as u8
    }

    /// The next part begins, at its own rate.
    fn go_on_with(&mut self, next: Tune) {
        self.tune = next;
        self.set_pitch(self.pitch);
    }

    fn end(&self) -> usize {
        self.tune.repeat.as_ref().map_or(self.tune.end, |r| r.end)
    }

    /// Before a frame is fetched: takes a voice that is past its end to where it goes on. `false` when it is over.
    fn settle(&mut self) -> bool {
        let end = (self.end() << 8) as u32;
        if self.at < end {
            return true;
        }
        if let Some(next) = self.next() {
            self.at -= end;
            self.go_on_with(next);
        } else if let Some(repeat) = &self.tune.repeat {
            let over = self.at - end;
            // A slip: it puts a mono voice behind the start by what was missing to the next step, not by what was over.
            let ahead = if self.tune.stereo { over } else { self.step.saturating_sub(over) };
            self.at = (repeat.start << 8) as u32 + ahead;
        } else {
            return false;
        }
        true
    }

    /// One sample of a mono sound.
    fn one(&self, frame: usize) -> i32 {
        self.tune.samples.get(frame).copied().unwrap_or(0).into()
    }

    /// Both samples of a frame of a stereo sound.
    fn both(&self, frame: usize) -> [i32; 2] {
        [self.one(frame * 2), self.one(frame * 2 + 1)]
    }

    /// Adds the voice to a block. `false` when it is over.
    fn mix(&mut self, out: &mut [[i16; 2]]) -> bool {
        if self.tune.streamed || !matches!(self.step, 0x80 | 0x100 | 0x200) {
            return self.mix_general(out);
        }
        let mut short = Shortcut::new(self);
        let goes_on = match (self.tune.stereo, self.step) {
            (false, 0x80) => short.mono_half(out.len()),
            (false, 0x100) => short.mono_same(out.len()),
            (false, _) => short.mono_double(out.len()),
            (true, 0x80) => short.stereo_half(out.len()),
            (true, 0x100) => short.stereo_same(out.len()),
            (true, _) => short.stereo_double(out.len()),
        };
        let (made, at) = (short.made, short.at);
        // Where a sound repeats, a shortcut can make more than was asked for. The original writes that behind the block, where
        // the next one covers it up.
        add(out, &made);
        self.at = (at << 8) as u32;
        if goes_on {
            return true;
        }
        let next = self.next();
        self.at = if next.is_some() { 0 } else { self.at };
        next.map(|next| self.go_on_with(next)).is_some()
    }

    fn mix_general(&mut self, out: &mut [[i16; 2]]) -> bool {
        let (volume, pan) = (i32::from(self.volume), i32::from(self.pan));
        let factors = if self.tune.stereo { [volume << 8; 2] } else { [volume * (128 - pan) * 2, volume * pan * 2] };
        let factors = factors.map(|f| i32::from(f as i16));
        for group in out.chunks_mut(GROUP) {
            let mut heard = [[0i16; 2]; GROUP];
            for heard in heard.iter_mut().take(group.len()) {
                // The group in which a sound ends is thrown away.
                if !self.settle() {
                    return false;
                }
                let frame = (self.at >> 8) as usize;
                let from = if self.tune.stereo { self.both(frame) } else { [self.one(frame); 2] };
                *heard = [0, 1].map(|s| twice((from[s] * factors[s]) >> 16));
                self.at += self.step;
            }
            add(group, &heard);
        }
        true
    }

    /// Goes on without being heard, for a block. A slip of the original: at double speed.
    fn skip(&mut self, frames: usize) -> bool {
        self.at += self.step * 2 * frames as u32;
        if self.at < (self.end() << 8) as u32 {
            return true;
        }
        if let Some(next) = self.next() {
            self.at = 0;
            self.go_on_with(next);
            return true;
        }
        self.at = self.tune.repeat.as_ref().map_or(0, |r| (r.start << 8) as u32);
        self.tune.repeat.is_some()
    }
}

fn add(out: &mut [[i16; 2]], more: &[[i16; 2]]) {
    for (out, more) in out.iter_mut().zip(more) {
        *out = [out[0].saturating_add(more[0]), out[1].saturating_add(more[1])];
    }
}

/// Which voices are mixed: the first `limit` that can be heard, each later one taking the place of the first that is less
/// important, or as important and quieter. Takes (importance, volume), `None` for silent slots.
pub fn chosen(voices: &[Option<(i32, u8)>], limit: usize) -> Vec<usize> {
    let mut chosen: Vec<usize> = vec![];
    for (slot, voice) in voices.iter().enumerate() {
        let Some(rank) = voice.filter(|(_, volume)| *volume > TOO_QUIET) else { continue };
        if chosen.len() < limit {
            chosen.push(slot);
        } else if let Some(place) = chosen.iter_mut().find(|s| voices[**s].is_some_and(|other| other < rank)) {
            *place = slot;
        }
    }
    chosen
}

/// All voices, by slot.
#[derive(Default)]
pub struct Table {
    pub slots: Vec<Option<Voice>>,
    pub limit: usize,
    pub paused: bool,
}

impl Table {
    /// Mixes the next block. Slots whose sound is over become empty.
    pub fn mix(&mut self, out: &mut [[i16; 2]]) {
        assert!(self.slots.len() <= SLOTS);
        out.fill([0; 2]);
        if self.paused {
            return;
        }
        let rank = |v: &Option<Voice>| v.as_ref().filter(|v| !v.paused).map(|v| (v.priority, v.volume));
        let chosen = chosen(&self.slots.iter().map(rank).collect::<Vec<_>>(), self.limit);
        for (index, slot) in self.slots.iter_mut().enumerate() {
            let Some(voice) = slot.as_mut().filter(|v| !v.paused) else { continue };
            let whole = voice.volume;
            voice.volume = voice.fade(out.len());
            let goes_on = if chosen.contains(&index) { voice.mix(out) } else { voice.skip(out.len()) };
            voice.volume = whole;
            if !goes_on {
                *slot = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ten_voices_by_importance_then_loudness() {
        let full: Vec<_> = (0..10).map(|i| Some((0, 50 + i))).collect();
        assert_eq!(chosen(&full, 10), Vec::from_iter(0..10));
        // Quieter than all: not taken. Louder than some: takes the first quieter one's place, not the quietest's.
        let with = |last| chosen(&[full.clone(), vec![Some(last)]].concat(), 10);
        assert_eq!(with((0, 50)), Vec::from_iter(0..10));
        assert_eq!(with((0, 56))[0], 10);
        assert_eq!(with((1, 4))[0], 10, "importance beats loudness");
        assert_eq!(with((1, 3)), Vec::from_iter(0..10), "too quiet to count at all");
        assert_eq!(chosen(&[None, Some((0, 9)), None], 10), [1]);
        assert_eq!(chosen(&[], 10), [0; 0]);
    }

    #[test]
    fn steps() {
        assert_eq!(step(22050, Fixed::ONE), 0x100);
        assert_eq!(step(11025, Fixed::ONE), 0x80);
        assert_eq!(step(44100, Fixed(0x8000)), 0x100);
        assert_eq!(step(22050, Fixed(0)), 1);
    }
}
