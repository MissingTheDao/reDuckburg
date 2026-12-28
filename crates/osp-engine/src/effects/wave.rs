//! The wave by which things tremble as if under water; [`Trembling`](super::Trembling) says which.

use crate::math::{cos, Vec3, Wide};

/// Points move as the camera sees them: across, up and in depth, before they are put into the picture. How far depends
/// on the other two places of a point and on the time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wave {
    /// How fast it runs, for each direction.
    pub speed: [i32; 3],
    /// How far it ran.
    pub phase: Vec3,
    /// Half of the farthest way of a point, for each direction.
    pub strength: Vec3,
}

impl Default for Wave {
    fn default() -> Self {
        Self { speed: [1, 0, 0], phase: [0.0; 3], strength: [1.0, 0.0, 0.0] }
    }
}

/// Places in a period.
const PLACES: usize = 64;
/// Added to a number, it leaves half of that, rounded, in the last bits.
const HALVES: f32 = 25_165_824.0;

impl Wave {
    /// Runs on for some milliseconds.
    pub fn advance(&mut self, milliseconds: u32) {
        let by = Wide::from(milliseconds) * Wide::from(0.0128f32);
        for (phase, speed) in self.phase.iter_mut().zip(self.speed) {
            *phase = (Wide::from(speed) * by + Wide::from(*phase)) as f32;
        }
    }

    /// Twice the cosine at every place.
    pub fn table() -> [f32; PLACES] {
        std::array::from_fn(|i| {
            let x = cos(i as Wide * 0.098_174_773_156_642_91);
            (x + x) as f32
        })
    }

    /// Where a point goes. `table` is that of [`Self::table`].
    pub fn moved(&self, table: &[f32; PLACES], point: Vec3) -> Vec3 {
        let wide = point.map(Wide::from);
        let start = |i: usize| Wide::from(HALVES) + Wide::from(self.phase[i]);
        let along = |i: usize, place: Wide| {
            let place = place as f32;
            let height = table[place.to_bits() as usize % PLACES];
            (Wide::from(height) * Wide::from(self.strength[i]) + wide[i]) as f32
        };
        let [x, y, z] = wide;
        [along(0, start(0) + y + z), along(1, start(1) + x + z), along(2, start(2) + x + y)]
    }

    /// How much farther than usual something can reach in the picture.
    pub fn reach(&self) -> f32 {
        let [x, y, z] = self.strength.map(Wide::from);
        ((x + y + z) * 2.0) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wave_comes_back_after_a_period() {
        let wave = Wave { strength: [0.5, 1.0, 0.0], ..Wave::default() };
        let table = Wave::table();
        // A place for every two units.
        let [a, b] = [0.0, 128.0].map(|y| wave.moved(&table, [3.0, y, 0.0]));
        assert_eq!((a[0], a[2]), (4.0, 0.0));
        assert_eq!(a[0], b[0]);
        assert_eq!(wave.moved(&table, [3.0, 64.0, 0.0])[0], 2.0);
        assert_eq!(wave.reach(), 3.0);
    }

    #[test]
    fn only_directions_with_a_speed_run() {
        let mut wave = Wave::default();
        wave.advance(100);
        assert_eq!(wave.phase, [1.28, 0.0, 0.0]);
    }
}
