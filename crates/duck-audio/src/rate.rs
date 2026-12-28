//! Sounds at a higher rate than they have, for music whose parts have two.

use crate::original::Tune;
use std::f64::consts::PI;

/// Zero crossings to each side.
const REACH: isize = 16;

/// Between the samples by the usual formula: a sinc in a Blackman window. Nothing above the old half rate is added.
fn weight(x: f64) -> f64 {
    let far = x / REACH as f64;
    if far.abs() >= 1.0 {
        return 0.0;
    }
    let sinc = if x == 0.0 { 1.0 } else { (PI * x).sin() / (PI * x) };
    sinc * (0.42 + 0.5 * (PI * far).cos() + 0.08 * (2.0 * PI * far).cos())
}

/// The same sound with `rate` samples in a second. Other music follows without a gap, so its ends must not sink to silence: beyond them it is
/// taken to go on as it came, turned around the last sample.
pub fn raised(tune: &Tune, rate: u32) -> Tune {
    let channels = if tune.stereo { 2 } else { 1 };
    let (from, to) = (u64::from(tune.rate), u64::from(rate));
    let place = |frame: usize| (frame as u64 * to).div_ceil(from) as usize;
    // Places between two old samples come round again after so many new ones.
    let turn = to / gcd(from, to);
    let tables: Vec<Vec<f32>> = (0..turn).map(|n| {
        let part = (n * from % to) as f64 / to as f64;
        (1 - REACH..=REACH).map(|i| weight(i as f64 - part) as f32).collect()
    }).collect();
    let end = place(tune.end);
    let mut samples = vec![0i16; end * channels];
    let fill = |first: usize, part: &mut [i16]| {
        for (n, frame) in (first as u64..).zip(part.chunks_exact_mut(channels)) {
            let old = (n * from / to) as usize;
            if n * from % to == 0 {
                // Exactly on an old one.
                frame.copy_from_slice(&tune.samples[old * channels..][..channels]);
                continue;
            }
            let table = &tables[(n % turn) as usize];
            for (channel, new) in frame.iter_mut().enumerate() {
                let sum: f32 = table.iter().zip(old as isize + 1 - REACH..).map(|(w, i)| {
                    w * beyond(i, tune.end, |frame| f32::from(tune.samples[frame * channels + channel]))
                }).sum();
                *new = sum.round() as i16; // Stops at the ends of its range.
            }
        }
    };
    // The music of the map is minutes long, and the player waits for it.
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let share = end.div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        for (i, part) in samples.chunks_mut(share * channels).enumerate() {
            let fill = &fill;
            scope.spawn(move || fill(i * share, part));
        }
    });
    let repeat = tune.repeat.as_ref().map(|r| place(r.start)..place(r.end));
    Tune { samples: samples.into(), rate, end, repeat, ..tune.clone() }
}

/// A sample, or what a sound of `end` samples is taken for in front of its first and behind its last one.
fn beyond(at: isize, end: usize, sample: impl Fn(usize) -> f32) -> f32 {
    let last = end as isize - 1;
    let edge = at.clamp(0, last);
    if edge == at {
        return sample(at as usize);
    }
    let other = (2 * edge - at).clamp(0, last);
    2.0 * sample(edge as usize) - sample(other as usize)
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, frames: usize) -> Tune {
        let at = |i: usize| (f64::sin(2.0 * PI * 1000.0 * i as f64 / f64::from(rate)) * 10000.0).round() as i16;
        let samples: Vec<i16> = (0..frames).flat_map(|i| [at(i), -at(i)]).collect();
        Tune { samples: samples.into(), stereo: true, rate, end: frames, repeat: Some(100..frames), streamed: true }
    }

    #[test]
    fn a_tone_stays_the_same_tone() {
        for rate in [44100, 32000] {
            let (new, wanted) = (raised(&tone(22050, 4000), rate), tone(rate, 4000 * rate as usize / 22050 + 1));
            assert_eq!((new.rate, new.samples.len()), (rate, new.end * 2));
            assert!(new.end.abs_diff(wanted.end) <= 1 && new.repeat.unwrap().end == new.end);
            // At the ends a tone that is cut off is not known as well.
            let edge = |i: usize| (new.samples[i] - wanted.samples[i]).abs();
            assert!([0, 1, new.end * 2 - 4, new.end * 2 - 3].iter().all(|i| edge(*i) < 600), "{rate}");
            let off = (200..new.end * 2 - 200).map(|i| (new.samples[i] - wanted.samples[i]).abs()).max();
            assert!(off < Some(30), "{rate}: {off:?}");
        }
    }

    #[test]
    fn at_twice_the_rate_every_old_sample_is_still_there() {
        let old = tone(22050, 500);
        let new = raised(&old, 44100);
        assert_eq!((new.end, new.repeat.clone()), (1000, Some(200..1000)));
        (0..500).for_each(|i| assert_eq!(new.samples[i * 4..i * 4 + 2], old.samples[i * 2..i * 2 + 2]));
    }
}
