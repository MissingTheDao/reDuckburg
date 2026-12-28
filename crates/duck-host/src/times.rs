//! How long things took, for as many of them as there are, in the same room.

/// Parts of a millisecond that are told apart.
const PARTS: f32 = 20.0;
/// What takes longer than half a second counts as that, but the longest of all is known.
const MOST: usize = 10_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Times {
    counts: Vec<u32>,
    count: u64,
    longest: f32,
}

impl Default for Times {
    fn default() -> Self {
        Self { counts: vec![0; MOST + 1], count: 0, longest: 0.0 }
    }
}

impl Times {
    pub fn note(&mut self, milliseconds: f32) {
        self.counts[((milliseconds * PARTS) as usize).min(MOST)] += 1;
        self.count += 1;
        self.longest = self.longest.max(milliseconds);
    }

    /// The time that `percent` of all stay below, to a twentieth of a millisecond; 0 without any.
    pub fn percentile(&self, percent: f32) -> f32 {
        let wanted = (self.count.saturating_sub(1) as f64 * f64::from(percent) / 100.0).round() as u64;
        if self.count == 0 || wanted + 1 == self.count {
            return self.longest;
        }
        let mut before = 0;
        let place = self.counts.iter().position(|n| {
            before += u64::from(*n);
            before > wanted
        });
        place.map_or(self.longest, |i| if i == MOST { self.longest } else { (i as f32 + 0.5) / PARTS })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_percentile_is_near_one_of_the_times() {
        let mut times = Times::default();
        assert_eq!(times.percentile(50.0), 0.0);
        [5.0, 1.0, 4.0, 2.0, 3.0, 900.0].into_iter().for_each(|t| times.note(t));
        let near = |percent, wanted: f32| assert!((times.percentile(percent) - wanted).abs() <= 0.05, "{percent}: {}", times.percentile(percent));
        near(0.0, 1.0);
        near(40.0, 3.0);
        near(80.0, 5.0);
        near(100.0, 900.0);
    }
}
