//! For the log: what the pad was sent, and what it would have been sent if it had been in hand. So the log alone tells whether something was missing,
//! was not felt, or never happened.

use duck_seam::Felt;
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Told {
    /// How often each came: sent, and not sent.
    counts: BTreeMap<String, [usize; 2]>,
    before: Vec<String>,
    /// Those that wait for a command to the motors: how many had gone out, and steps since then.
    waits: Vec<(usize, u32)>,
    without_command: usize,
}

/// Steps after which a command has to have gone out: longer than the silence between two punches.
const PATIENCE: u32 = 6;

impl Told {
    /// Once in each step. What goes on for several steps counts as one.
    /// `commands`: how many have gone to the motors so far.
    pub fn note(&mut self, felt: Vec<Felt>, is_sent: bool, strength: f32, commands: usize) {
        self.waits.iter_mut().for_each(|w| w.1 += 1);
        self.waits.retain(|w| w.0 == commands);
        self.without_command += self.waits.iter().filter(|w| w.1 >= PATIENCE).count();
        self.waits.retain(|w| w.1 < PATIENCE);
        let new = felt.iter().filter(|f| !self.before.contains(&f.name));
        for f in new {
            let count = &mut self.counts.entry(f.name.clone()).or_default()[usize::from(!is_sent)];
            *count += 1;
            if is_sent {
                self.waits.push((commands, 0));
            }
            if *count == 1 && is_sent {
                let [heavy, light] = f.motors.map(|m| m * strength * 100.0);
                crate::tell!("the first {}: up to {heavy:.0} % heavy and {light:.0} % light, for {} steps", f.name, f.steps);
            }
        }
        self.before = felt.into_iter().map(|f| f.name).collect();
    }

    pub fn summary(&self) -> Vec<String> {
        let line = |which: usize, begin: &str| {
            let all: Vec<_> = self.counts.iter().filter(|c| c.1[which] > 0).map(|c| format!("{} {}", c.0, c.1[which])).collect();
            (!all.is_empty()).then(|| format!("{begin}: {}", all.join(", ")))
        };
        let lost = (self.without_command > 0).then(|| format!("of them {} WITHOUT a command to the motors", self.without_command));
        [line(0, "the pad was made to vibrate"), lost, line(1, "not sent, as no pad was in hand or it was switched off")].into_iter().flatten().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_goes_on_counts_once_and_the_two_are_kept_apart() {
        let felt = |names: &[&str]| names.iter().map(|n| Felt { name: n.to_string(), motors: [1.0, 0.5], steps: 3 }).collect::<Vec<_>>();
        let mut told = Told::default();
        for names in [&["Hit"][..], &["Rage"], &["Rage", "Bounce"], &["Rage"], &[], &["Rage"]] {
            told.note(felt(names), true, 1.0, 0);
        }
        told.note(vec![], false, 1.0, 1);
        told.note(felt(&["Bounce"]), false, 1.0, 1);
        assert_eq!(told.summary(), ["the pad was made to vibrate: Bounce 1, Hit 1, Rage 2", "not sent, as no pad was in hand or it was switched off: Bounce 1"]);
        assert_eq!(Told::default().summary(), [""; 0]);
    }

    #[test]
    fn a_moment_without_a_command_is_told() {
        let felt = || vec![Felt { name: "Bounce".into(), motors: [1.0, 0.5], steps: 3 }];
        for (goes_out, want) in [(true, false), (false, true)] {
            let mut told = Told::default();
            told.note(felt(), true, 1.0, 7);
            (0..10).for_each(|_| told.note(vec![], true, 1.0, if goes_out { 8 } else { 7 }));
            assert_eq!(told.summary().iter().any(|l| l.contains("1 WITHOUT")), want);
        }
    }
}
