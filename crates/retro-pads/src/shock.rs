//! Shocks for the two motors of a pad: the heavy one, felt as a thump, and the light one, felt as a buzz. Each begins with a strength, holds it for
//! some steps and then fades. What comes from elsewhere is weaker the farther away it is.
//!
//! Several can be under way at once. For each motor the strongest counts, so a weaker one never cuts off or covers a stronger one. A new punch that
//! would only go on with what the hand feels already gets a short silence before it: two in a row are felt as two.

/// Heavy and light, from 0 to 1.
pub type Motors = [f32; 2];

/// How strong it is, for how many more steps it stays so, and by how much of 1 it fades in each step after that.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shock {
    pub motors: Motors,
    pub lasts: u32,
    pub fades: f32,
}

impl Shock {
    /// The same with another strength.
    pub fn times(self, part: f32) -> Self {
        Self { motors: self.motors.map(|m| m * part), ..self }
    }

    /// As it is felt `away` from it. Beyond `reach` nothing is left.
    pub fn felt(self, away: f32, reach: f32) -> Self {
        self.times((1.0 - away / reach).max(0.0))
    }

    fn is_over(&self) -> bool {
        self.motors.iter().all(|m| *m <= 0.0)
    }
}

/// All that are under way. `K` says of which kind each is: of one kind there is one at a time.
#[derive(Clone, Debug, PartialEq)]
pub struct Shocks<K> {
    all: Vec<(K, Shock)>,
    /// For so many more steps nothing is felt.
    silence: u32,
}

impl<K> Default for Shocks<K> {
    fn default() -> Self {
        Self { all: vec![], silence: 0 }
    }
}

/// Steps of silence before a punch that would not be told from what runs: a twentieth of a second at 60 a second.
const SILENCE: u32 = 3;
/// A motor that runs with this part of the new strength already hides it. So much of what runs a punch has to have to be worth a silence, too.
const HIDES: f32 = 0.6;

impl<K: PartialEq> Shocks<K> {
    /// Something that begins, and not only goes on.
    pub fn punch(&mut self, kind: K, shock: Shock) {
        let runs = self.motors();
        let is_hidden = runs.iter().zip(shock.motors).all(|(runs, new)| *runs >= HIDES * new);
        let strongest = |m: Motors| m[0].max(m[1]);
        if is_hidden && !shock.is_over() && strongest(shock.motors) >= HIDES * strongest(runs) {
            self.silence = SILENCE;
            // One of the same kind that is a little stronger still has been felt.
            self.all.retain(|s| s.0 != kind);
            return self.begin(kind, Shock { lasts: shock.lasts + SILENCE, ..shock });
        }
        self.begin(kind, shock);
    }

    /// What goes on, asked for in every step. Of the same kind the stronger one counts; the same again begins anew.
    pub fn begin(&mut self, kind: K, shock: Shock) {
        if shock.is_over() {
            return;
        }
        let strength = |s: &Shock| s.motors[0].max(s.motors[1]);
        match self.all.iter_mut().find(|s| s.0 == kind) {
            Some((_, now)) if strength(&shock) >= strength(now) => *now = shock,
            Some(_) => {}
            None => self.all.push((kind, shock)),
        }
    }

    /// In every step, before new ones begin.
    pub fn step(&mut self) {
        self.silence = self.silence.saturating_sub(1);
        for (_, shock) in &mut self.all {
            if shock.lasts > 0 {
                shock.lasts -= 1;
            } else {
                shock.motors = shock.motors.map(|m| (m - shock.fades).max(0.0));
            }
        }
        self.all.retain(|s| !s.1.is_over());
    }

    pub fn motors(&self) -> Motors {
        if self.silence > 0 {
            return [0.0; 2];
        }
        self.all.iter().fold([0.0; 2], |all, (_, s)| [all[0].max(s.motors[0]), all[1].max(s.motors[1])])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHOCK: Shock = Shock { motors: [1.0, 0.5], lasts: 2, fades: 0.25 };

    #[test]
    fn it_lasts_and_then_fades() {
        let mut shocks = Shocks::default();
        shocks.begin(1, SHOCK);
        let strengths: Vec<Motors> = (0..7).map(|_| { shocks.step(); shocks.motors() }).collect();
        assert_eq!(strengths, [[1.0, 0.5], [1.0, 0.5], [0.75, 0.25], [0.5, 0.0], [0.25, 0.0], [0.0; 2], [0.0; 2]]);
        assert_eq!(shocks, Shocks::default());
    }

    #[test]
    fn a_weaker_one_does_not_cut_off_a_stronger_one() {
        let mut shocks = Shocks::default();
        shocks.begin(1, SHOCK);
        shocks.begin(1, Shock { lasts: 9, ..SHOCK.times(0.5) });
        shocks.begin(2, Shock { motors: [0.2, 0.9], lasts: 1, fades: 1.0 });
        assert_eq!(shocks.motors(), [1.0, 0.9], "each motor goes by the strongest");
        (0..2).for_each(|_| shocks.step());
        assert_eq!(shocks.motors(), [1.0, 0.5], "the other one is over, and this one was not touched");
    }

    #[test]
    fn two_punches_in_a_row_are_two() {
        let mut shocks = Shocks::default();
        shocks.punch(1, SHOCK);
        assert_eq!(shocks.motors(), SHOCK.motors, "the first one comes at once");
        shocks.step();
        shocks.punch(2, SHOCK);
        let felt: Vec<f32> = (0..6).map(|_| { let m = shocks.motors()[0]; shocks.step(); m }).collect();
        assert_eq!(felt, [0.0, 0.0, 0.0, 1.0, 1.0, 1.0], "a silence, and then all of the second one");
    }

    #[test]
    fn what_can_be_told_apart_or_is_much_weaker_makes_no_silence() {
        let heavy = Shock { motors: [0.8, 0.0], lasts: 9, fades: 1.0 };
        for (new, want) in [([0.4, 0.8], [0.8, 0.8]), ([0.3, 0.0], [0.8, 0.0])] {
            let mut shocks = Shocks::default();
            shocks.begin(1, heavy);
            shocks.punch(2, Shock { motors: new, ..heavy });
            assert_eq!(shocks.motors(), want);
        }
    }

    #[test]
    fn what_is_far_away_is_weaker() {
        let felt = |away| SHOCK.felt(away, 20.0).motors[0];
        assert_eq!([felt(0.0), felt(10.0), felt(20.0), felt(50.0)], [1.0, 0.5, 0.0, 0.0]);
        let mut shocks = Shocks::default();
        shocks.begin(1, SHOCK.felt(50.0, 20.0));
        assert_eq!(shocks, Shocks::default());
    }
}
