//! IMA ADPCM as the game's streams use it: 4 bits per sample without blocks. The high half of a
//! byte comes first; with two channels, the bytes belong to left and right in turn.

const INDEX_CHANGE: [i8; 8] = [-1, -1, -1, -1, 2, 4, 6, 8];

const STEPS: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449,
    494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272,
    2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493,
    10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
];

/// The decoder of one channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Channel {
    sample: i16,
    index: u8,
}

impl Channel {
    /// `None` when the index is not in the table of step sizes.
    pub fn new(sample: i16, index: u8) -> Option<Self> {
        (usize::from(index) < STEPS.len()).then_some(Self { sample, index })
    }

    /// Decodes the lower four bits of `code`.
    pub fn next(&mut self, code: u8) -> i16 {
        let step = STEPS[usize::from(self.index)];
        let mut change = step >> 3;
        for (bit, part) in [(4, step), (2, step >> 1), (1, step >> 2)] {
            if code & bit != 0 {
                change += part;
            }
        }
        if code & 8 != 0 {
            change = -change;
        }
        let sample = i32::from(self.sample) + change;
        self.sample = sample.clamp(i16::MIN.into(), i16::MAX.into()) as i16;
        let index = self.index as i8 + INDEX_CHANGE[usize::from(code & 7)];
        self.index = index.clamp(0, STEPS.len() as i8 - 1) as u8;
        self.sample
    }
}

/// Decodes whole groups of one byte per channel; each gives two frames. The samples of the
/// channels alternate in `out`.
pub fn decode<const N: usize>(channels: &mut [Channel; N], data: &[u8], out: &mut Vec<i16>) {
    out.reserve(data.len() * 2);
    for group in data.as_chunks::<N>().0 {
        for shift in [4, 0] {
            out.extend(channels.iter_mut().zip(group).map(|(c, byte)| c.next(byte >> shift)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_step_table() {
        let mut c = Channel::new(0, 0).unwrap();
        // 7/8 + 7 + 7/2 + 7/4 = 11, then the step at index 8 is 16.
        assert_eq!(c.next(7), 11);
        assert_eq!(c.next(0), 13);
        assert_eq!(c.next(8), 12);
        assert_eq!(c, Channel { sample: 12, index: 6 });
    }

    #[test]
    fn stays_inside_16_bits() {
        let mut c = Channel::new(32_000, 88).unwrap();
        assert_eq!(c.next(7), i16::MAX);
        assert_eq!(c.next(15), i16::MAX - 32_767 - 16_383 - 8_191 - 4_095);
        assert!(Channel::new(0, 89).is_none());
    }

    #[test]
    fn channels_alternate_and_the_high_half_is_first() {
        let start = [Channel::new(0, 0).unwrap(), Channel::new(100, 0).unwrap()];
        let mut out = Vec::new();
        decode(&mut start.clone(), &[0x70, 0x0F], &mut out);
        assert_eq!(out, [11, 100, 13, 89]);
    }
}
