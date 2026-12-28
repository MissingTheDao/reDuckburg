//! `.gf` pictures: textures, menu art and loading screens.
//!
//! A header of 14 bytes (pixel format 4, width 4, height 4, number of channels 1, run marker 1) is
//! followed by the colour table when there is only one channel, and then by the channels, one after
//! the other. Each channel is run-length packed: the marker byte is followed by a value and a
//! count, any other byte stands for itself.

use crate::bytes::{Reader, Result};

/// Larger pictures than this are taken for damage. The disc's largest is 640 x 480.
const MAX_SIDE: u32 = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    /// The pixel format the picture was made for, written as bits per colour: 888, 1555, 4444, ...
    pub format: u32,
    pub width: u32,
    pub height: u32,
    /// Bytes per pixel: 1 (number in the palette), 3 (blue, green, red) or 4 (and alpha).
    pub channels: u8,
    /// 256 entries of blue, green, red, alpha; only with one channel.
    pub palette: Option<Vec<[u8; 4]>>,
    /// Pixels, channels interleaved, rows in the order of the file (lowest row first).
    pub pixels: Vec<u8>,
}

impl Picture {
    pub fn parse(data: &[u8]) -> Result<Self> {
        let mut r = Reader::new(data);
        let format = r.u32()?;
        let (width, height) = (r.u32()?, r.u32()?);
        if !(1..=MAX_SIDE).contains(&width) || !(1..=MAX_SIDE).contains(&height) {
            return Err(r.error(format!("a picture of {width} x {height} is not possible")));
        }
        let channels = r.u8()?;
        if !matches!(channels, 1 | 3 | 4) {
            return Err(r.error(format!("a picture with {channels} channels is not possible")));
        }
        let marker = r.u8()?;
        let palette = match channels {
            1 => Some(r.take(256 * 4)?.as_chunks().0.to_vec()),
            _ => None,
        };
        let count = width as usize * height as usize;
        let step = channels as usize;
        let mut pixels = vec![0; count * step];
        for channel in 0..step {
            let mut at = 0;
            while at < count {
                let byte = r.u8()?;
                let (value, run) =
                    if byte == marker { (r.u8()?, r.u8()? as usize) } else { (byte, 1) };
                if run > count - at {
                    return Err(r.error("a run of pixels goes past the end of the picture"));
                }
                for i in at..at + run {
                    pixels[i * step + channel] = value;
                }
                at += run;
            }
        }
        r.finish()?;
        Ok(Self { format, width, height, channels, palette, pixels })
    }

    /// Red, green, blue, alpha per pixel, top row first.
    pub fn to_rgba(&self) -> Vec<u8> {
        let step = self.channels as usize;
        let mut out = Vec::with_capacity(self.pixels.len() / step * 4);
        for row in self.pixels.chunks_exact(self.width as usize * step).rev() {
            for pixel in row.chunks_exact(step) {
                let [b, g, r, a] = match (pixel, &self.palette) {
                    (&[index], Some(palette)) => palette[index as usize],
                    (&[b, g, r], _) => [b, g, r, 255],
                    (&[b, g, r, a], _) => [b, g, r, a],
                    _ => unreachable!("parse allows only these"),
                };
                out.extend([r, g, b, a]);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(width: u32, height: u32, channels: u8) -> Vec<u8> {
        let mut b = Vec::new();
        for v in [888, width, height] {
            b.extend(u32::to_le_bytes(v));
        }
        b.extend([channels, 9]);
        b
    }

    /// Two by two: blue is a run of four, green is written out, red mixes both.
    fn sample() -> Vec<u8> {
        let mut b = header(2, 2, 3);
        b.extend([9, 50, 4]);
        b.extend([1, 2, 3, 4]);
        b.extend([7, 9, 9, 3]);
        b
    }

    #[test]
    fn unpacks_channels_and_turns_rows() {
        let p = Picture::parse(&sample()).unwrap();
        assert_eq!(p.pixels, [50, 1, 7, 50, 2, 9, 50, 3, 9, 50, 4, 9]);
        assert_eq!(p.to_rgba(), [9, 3, 50, 255, 9, 4, 50, 255, 7, 1, 50, 255, 9, 2, 50, 255]);
    }

    #[test]
    fn uses_the_palette() {
        let mut b = header(2, 1, 1);
        b.extend((0..=255).flat_map(|i| [i, 0, 1, 2]));
        b.extend([5, 6]);
        let p = Picture::parse(&b).unwrap();
        assert_eq!(p.to_rgba(), [1, 0, 5, 2, 1, 0, 6, 2]);
    }

    #[test]
    fn cut_long_and_impossible_files_are_refused() {
        let good = sample();
        for length in 0..good.len() {
            assert!(Picture::parse(&good[..length]).is_err(), "cut to {length}");
        }
        assert!(Picture::parse(&[good.clone(), vec![0]].concat()).is_err());
        let mut long_run = good.clone();
        long_run[16] = 5;
        assert!(Picture::parse(&long_run).is_err());
        assert!(Picture::parse(&header(0, 2, 3)).is_err());
        assert!(Picture::parse(&header(2, 2, 2)).is_err());
    }
}
