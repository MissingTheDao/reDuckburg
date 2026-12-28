//! The byte scrambling used by the level images, the pointer tables and the script files.
//!
//! A number is stepped once per byte (the "minimal standard" generator of Park and Miller, with
//! its state masked before each step) and its second byte is XORed onto the data.

use crate::bytes::{Reader, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scramble {
    state: u32,
}

/// One step of the generator, with the original's 32-bit wrapping.
pub(crate) fn step(state: u32) -> u32 {
    let x = state ^ 123_459_876;
    x.wrapping_mul(16_807).wrapping_sub((x / 127_773).wrapping_mul(0x7FFF_FFFF))
}

impl Scramble {
    pub fn new(seed: u32) -> Self {
        Self { state: seed }
    }

    /// Unscrambles (or scrambles, it is the same) the next bytes of the stream.
    pub fn apply(&mut self, data: &mut [u8]) {
        for byte in data {
            *byte ^= (self.state >> 8) as u8;
            self.state = step(self.state);
        }
    }
}

/// A file that begins with its own seed in four plain bytes. Returns the rest, unscrambled.
pub fn open_file(data: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(data);
    let mut scramble = Scramble::new(r.u32()?);
    let mut rest = r.take(r.remaining())?.to_vec();
    scramble.apply(&mut rest);
    Ok(rest)
}

/// The checksum of the level images: all whole groups of four bytes XORed together.
pub fn xor_of_groups(data: &[u8]) -> u32 {
    data.as_chunks().0.iter().fold(0, |sum, group| sum ^ u32::from_le_bytes(*group))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_are_the_masked_minimal_standard_generator() {
        // Below 2^31 the step is x * 16807 modulo 2^31 - 1, x being the masked state.
        for x in [1u32, 2, 127_773, 127_774, 0x7FFF_FFFD] {
            let exact = (u64::from(x) * 16_807 % 0x7FFF_FFFF) as u32;
            let got = step(x ^ 123_459_876);
            // The original leaves a small negative number uncorrected.
            assert!(got == exact || got == exact.wrapping_sub(0x7FFF_FFFF), "{x}: {got:#x}");
        }
    }

    #[test]
    fn applying_twice_gives_the_original() {
        let mut data = *b"some bytes to hide";
        Scramble::new(77).apply(&mut data);
        assert_ne!(&data, b"some bytes to hide");
        let (a, b) = data.split_at_mut(5);
        let mut scramble = Scramble::new(77);
        scramble.apply(a);
        scramble.apply(b);
        assert_eq!(&data, b"some bytes to hide");
    }

    #[test]
    fn the_checksum_ignores_an_incomplete_group() {
        assert_eq!(xor_of_groups(&[1, 0, 0, 0, 3, 0, 0, 0x80, 9]), 0x8000_0002);
    }
}
