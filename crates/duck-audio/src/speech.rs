//! How loud speech was recorded. Its files are up to 12 dB apart, from one figure to the next and from one language to the next.

/// Of one file of speech.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Recorded {
    /// Its loudness where somebody speaks, in decibels below the loudest that a file can hold. `None` if it is silent.
    level: Option<f32>,
    /// Its loudest sample; 1 is the most that a file can hold.
    peak: f32,
}

impl Recorded {
    /// As loud as the loudest of them.
    const WANTED: f32 = -11.0;
    const AT_MOST: f32 = 8.0;
    /// So loud its loudest sample may become on either side, with room for what else is heard.
    const ROOM: f32 = 0.8;

    pub fn of(samples: &[i16], channels: usize, rate: u32) -> Self {
        /// Breath and gaps between words are quieter than this below the loudest part.
        const GAP: f64 = 0.01;
        let peak = samples.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
        // A twentieth of a second each.
        let block = (rate as usize / 20).max(1) * channels;
        let powers: Vec<f64> = samples.chunks(block).map(|b| b.iter().map(|s| (f64::from(*s) / 32768.0).powi(2)).sum::<f64>() / b.len() as f64).collect();
        let loudest = powers.iter().copied().fold(0.0, f64::max);
        let (sum, count) = powers.iter().filter(|p| **p > loudest * GAP).fold((0.0, 0), |(sum, count), p| (sum + p, count + 1));
        Self { level: (count > 0).then(|| 10.0 * (sum / f64::from(count)).log10() as f32), peak: f32::from(peak) / 32768.0 }
    }

    /// The factor that makes it as loud as the others. `ear` is how much of it reaches the louder side as it is; nothing is made quieter.
    pub fn raise(&self, ear: f32) -> f32 {
        let Some(level) = self.level else { return 1.0 };
        let wanted = 10.0f32.powf((Self::WANTED - level).clamp(0.0, Self::AT_MOST) / 20.0);
        let heard = self.peak * ear;
        if heard > 0.0 { wanted.min((Self::ROOM / heard).max(1.0)) } else { 1.0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A second of a tone, just as many whole blocks, and a second of nothing.
    fn speech(loudest: f32) -> Vec<i16> {
        let tone = |i: usize| ((i as f32 * 0.1).sin() * loudest * 32767.0) as i16;
        (0..44_100).map(|i| if i < 20 * 1102 { tone(i) } else { 0 }).collect()
    }

    fn decibels(factor: f32) -> f32 {
        20.0 * factor.log10()
    }

    #[test]
    fn quiet_speech_becomes_as_loud_as_the_rest() {
        // A tone is 3 dB below its loudest sample. Gaps do not make it quieter.
        let level = |loudest: f32| Recorded::of(&speech(loudest), 1, 22_050).level.unwrap();
        assert!((level(0.25) + 15.05).abs() < 0.1, "{}", level(0.25));
        let raise = |loudest: f32| decibels(Recorded::of(&speech(loudest), 1, 22_050).raise(0.5));
        assert!((raise(0.25) - 4.05).abs() < 0.1, "{}", raise(0.25));
        assert!((raise(0.05) - 8.0).abs() < 0.01, "not without an end: {}", raise(0.05));
        assert_eq!(raise(0.9), 0.0, "nothing is made quieter");
    }

    #[test]
    fn a_raised_speech_keeps_room() {
        let mut one_shout = speech(0.1);
        one_shout[500] = 29_000;
        let recorded = Recorded::of(&one_shout, 1, 22_050);
        for ear in [0.1, 0.5, 0.98] {
            let loudest = recorded.peak * ear * recorded.raise(ear);
            assert!(loudest <= Recorded::ROOM.max(recorded.peak * ear) + 1e-6, "{ear}: {loudest}");
        }
        assert_eq!(recorded.raise(0.98), 1.0);
    }

    #[test]
    fn silence_stays_as_it_is() {
        for samples in [vec![], vec![0; 100]] {
            assert_eq!(Recorded::of(&samples, 1, 22_050).raise(0.5), 1.0);
        }
    }
}
