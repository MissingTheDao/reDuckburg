//! The game's random numbers: one table of numbers drawn at the start, read in turn by up to 50 independent channels.

use crate::math::Wide;
use crate::sound::Dice;

pub const CHANNELS: usize = 50;

#[derive(Clone, Debug, PartialEq)]
pub struct Random {
    table: Vec<u32>,
    next: [u32; CHANNELS],
    /// Largest number of the table plus 1.
    limit: u32,
    /// `1 / limit`.
    scale: f32,
}

/// How many numbers the game draws when the program starts.
const DRAWN: usize = 10_000;

impl Random {
    /// As the game begins: a new table from the C library's random numbers, and these as they go on after it. The original
    /// takes the milliseconds since the PC was started for the seed. The same seed gives the same game.
    pub fn from_seed(seed: u32) -> (Self, Dice) {
        let mut dice = Dice(seed);
        let table = (0..DRAWN).map(|_| dice.roll() as u32).collect();
        (Self::new(table), dice)
    }

    /// Takes the raw numbers and shifts them so that the smallest is 0.
    ///
    /// # Panics
    /// With an empty table.
    pub fn new(mut table: Vec<u32>) -> Self {
        let low = *table.iter().min().expect("at least one number");
        table.iter_mut().for_each(|n| *n -= low);
        let limit = table.iter().max().map_or(0, |n| *n).wrapping_add(1);
        Self { table, next: [0; CHANNELS], limit, scale: (1.0 / (limit as Wide)) as f32 }
    }

    /// The shifted numbers.
    pub fn table(&self) -> &[u32] {
        &self.table
    }

    pub fn places(&self) -> &[u32; CHANNELS] {
        &self.next
    }

    pub fn limit(&self) -> u32 {
        self.limit
    }

    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// Puts a channel at a place of the table; a negative place means the start.
    pub fn seek(&mut self, channel: usize, place: i32) {
        self.next[channel] = u32::try_from(place).map_or(0, |p| p % self.table.len() as u32);
    }

    fn draw(&mut self, channel: usize) -> u32 {
        let next = &mut self.next[channel];
        let n = self.table[*next as usize];
        *next = (*next + 1) % self.table.len() as u32;
        n
    }

    /// `low..=high`. The product wraps for wide ranges, like the original's.
    pub fn integer(&mut self, channel: usize, low: i32, high: i32) -> i32 {
        let width = high.wrapping_sub(low).wrapping_add(1) as u32;
        let n = self.draw(channel).wrapping_mul(width) / self.limit.wrapping_add(1);
        low.wrapping_add(n as i32)
    }

    pub fn real(&mut self, channel: usize, low: f32, high: f32) -> Wide {
        let n = self.draw(channel) as Wide;
        (Wide::from(high) - Wide::from(low)) * n * Wide::from(self.scale) + Wide::from(low)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_seed_gives_the_numbers_of_the_c_library() {
        // The first four after srand(1).
        let mut dice = Dice(1);
        let first = [(); 4].map(|()| dice.roll() as u32);
        assert_eq!(first, [41, 18467, 6334, 26500]);
        let (random, dice) = Random::from_seed(1);
        assert_eq!(random.table().len(), 10_000);
        assert_eq!(random.table()[1] - random.table()[0], 18467 - 41);
        assert_eq!(Random::from_seed(1), (random.clone(), dice));
        assert_ne!(Random::from_seed(2).0, random);
    }
}
