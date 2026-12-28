//! The sums of the sound code, in its own 16.16 numbers.

use crate::voice::Fixed;

impl Fixed {
    /// Exact for large factors, coarser for small ones.
    pub fn times(self, other: Self) -> Self {
        let (a, b) = (self.0, other.0);
        let (big_a, big_b) = (a.unsigned_abs(), b.unsigned_abs());
        if (0x100..0x800).contains(&big_a) && (0x100..0x800).contains(&big_b) {
            return self.roughly_times(other);
        }
        if big_a < 0x7f {
            return Self((b >> 8).wrapping_mul(a) >> 8);
        }
        if big_b < 0x7f {
            return Self((a >> 8).wrapping_mul(b) >> 8);
        }
        let product = ((u64::from(big_a) * u64::from(big_b)) >> 16) as i32;
        Self(if (a < 0) != (b < 0) { product.wrapping_neg() } else { product })
    }

    fn roughly_times(self, other: Self) -> Self {
        Self((self.0 >> 8).wrapping_mul(other.0 >> 8))
    }

    /// A ratio of two whole numbers.
    pub fn ratio(a: i32, b: i32) -> Self {
        Self((f64::from(a) / f64::from(b) * 65536.0) as i32)
    }

    pub fn from_f32(v: f32) -> Self {
        Self((f64::from(v) * 65536.0) as i32)
    }
}

/// The random numbers of the C library. Sounds and effects draw from it while a level runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dice(pub u32);

impl Dice {
    /// 0 to 32767.
    pub fn roll(&mut self) -> i32 {
        self.0 = self.0.wrapping_mul(214_013).wrapping_add(2_531_011);
        (self.0 >> 16 & 0x7fff) as i32
    }

    /// 0 to `most`, in steps of a 256th of it.
    pub fn up_to(&mut self, most: Fixed) -> Fixed {
        Fixed::ratio(self.roll(), 0x7fff).roughly_times(most)
    }
}
