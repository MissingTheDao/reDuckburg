//! `.apm` and `.wav`: music and speech that the game plays from the disc.

use super::adpcm::{decode, Channel};
use crate::bytes::{Error, Reader, Result};

/// Decoded sound; the samples of the channels alternate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pcm {
    pub rate: u32,
    pub channels: u16,
    pub samples: Vec<i16>,
}

/// Raw 16-bit samples.
pub fn samples(data: &[u8]) -> Vec<i16> {
    data.as_chunks().0.iter().map(|s| i16::from_le_bytes(*s)).collect()
}

const ADPCM: u16 = 0x2000;
const APM_HEADER: usize = 100;

/// An `.apm` file: a header of 100 bytes and ADPCM data.
///
/// The header: kind (2), channels (2), rate (4), bytes per second (4), 1 (2), bits per sample (2),
/// 80 (4), "vs12", size of the file (4), frames (4), start and length of the loop (4 + 4), state
/// of the decoder at the start and at the start of the loop (28 each), "DATA". No file on the disc
/// has a loop. All have two channels, but for one that the US edition has inside of banks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Apm<'a> {
    pub rate: u32,
    pub frames: u32,
    /// Left and right, or the only one.
    start: Vec<Channel>,
    data: &'a [u8],
}

impl<'a> Apm<'a> {
    pub fn parse(file: &'a [u8]) -> Result<Self> {
        let mut r = Reader::new(file);
        let error = |at: usize, what: &str| Err(Error::new(at, what));
        if r.u16()? != ADPCM {
            return error(0, "this is not an APM file");
        }
        let channels = usize::from(r.u16()?);
        if !matches!(channels, 1 | 2) {
            return error(2, "only one or two channels are supported");
        }
        let rate = r.u32()?;
        r.u32()?; // bytes per second, rounded differently from file to file
        if (r.u16()?, r.u16()?, r.u32()?) != (1, 4, 80) || &r.array()? != b"vs12" {
            return error(12, "unknown version of the APM header");
        }
        if r.u32()? as usize != file.len() {
            return error(24, "the file does not have the size it states");
        }
        let frames = r.u32()?;
        if (r.i32()?, r.u32()?) != (-1, 0) {
            return error(32, "streams with a loop are not supported");
        }
        let half = r.u32()?;
        // With one channel this is the only one.
        let right = channel(&mut r)?;
        r.u32()?; // the bytes that the decoder would have at hand; they are the data's first
        let left = channel(&mut r)?;
        r.u32()?;
        if half != 0 || r.take(28)?.iter().any(|&b| b != 0) || &r.array()? != b"DATA" {
            return error(40, "unknown state of the decoder");
        }
        debug_assert_eq!(r.pos(), APM_HEADER);
        let data = r.take((frames as usize).div_ceil(2) * channels)?;
        r.finish()?;
        let start = match channels {
            2 => vec![left, right],
            _ if Some(left) == Channel::new(0, 0) => vec![right],
            _ => return error(56, "a second channel where there is only one"),
        };
        Ok(Self { rate, frames, start, data })
    }

    pub fn decode(&self) -> Pcm {
        let mut samples = Vec::new();
        match self.start[..] {
            [one] => decode(&mut [one], self.data, &mut samples),
            [left, right] => decode(&mut [left, right], self.data, &mut samples),
            _ => unreachable!("parse allows one or two"),
        }
        samples.truncate(self.frames as usize * self.start.len());
        Pcm { rate: self.rate, channels: self.start.len() as u16, samples }
    }
}

fn channel(r: &mut Reader) -> Result<Channel> {
    let at = r.pos();
    let (sample, index) = (r.i32()?, r.u32()?);
    let channel = i16::try_from(sample).ok().zip(u8::try_from(index).ok());
    channel
        .and_then(|(sample, index)| Channel::new(sample, index))
        .ok_or_else(|| Error::new(at, "impossible state of the decoder"))
}

/// A RIFF `.wav` file with 16-bit samples. Parts other than the format and the data are skipped.
pub fn wav(file: &[u8]) -> Result<Pcm> {
    let mut r = Reader::new(file);
    let magic = r.array()?;
    let size = r.u32()?;
    if &magic != b"RIFF" || &r.array()? != b"WAVE" {
        return Err(Error::new(0, "this is not a WAV file"));
    }
    if size as usize != file.len() - 8 {
        return Err(Error::new(4, "the file does not have the size it states"));
    }
    let mut format = None;
    let mut data = None;
    while r.remaining() > 0 {
        let at = r.pos();
        let name: [u8; 4] = r.array()?;
        let size = r.u32()? as usize;
        let content = r.take(size)?;
        if size % 2 == 1 && r.remaining() > 0 {
            r.u8()?;
        }
        match &name {
            b"fmt " => {
                let mut f = Reader::new(content);
                let (kind, channels, rate) = (f.u16()?, f.u16()?, f.u32()?);
                f.u32()?;
                let (block, bits) = (f.u16()?, f.u16()?);
                if (kind, bits) != (1, 16) || !matches!(channels, 1 | 2) || block != 2 * channels {
                    return Err(Error::new(at, "only plain 16-bit sound is supported"));
                }
                format = Some((channels, rate));
            }
            b"data" => data = Some(content),
            _ => {}
        }
    }
    let ((channels, rate), data) =
        format.zip(data).ok_or_else(|| r.error("the format or the data is missing"))?;
    if !data.len().is_multiple_of(2 * usize::from(channels)) {
        return Err(r.error("the data ends inside a sample"));
    }
    Ok(Pcm { rate, channels, samples: samples(data) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(v: &[u32]) -> Vec<u8> {
        v.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    fn apm(frames: u32, data: &[u8]) -> Vec<u8> {
        let mut b = words(&[0x0002_2000, 22_050, 0, 0x0004_0001, 80]);
        b.extend(b"vs12");
        b.extend(words(&[(100 + data.len()) as u32, frames, u32::MAX, 0]));
        b.extend(words(&[0, 100, 0, 0xAB, -5i32 as u32, 0, 0xCD]));
        b.extend([0; 28]);
        b.extend(b"DATA");
        b.extend(data);
        b
    }

    #[test]
    fn an_apm_file_is_decoded_to_its_last_frame() {
        let file = apm(3, &[0x70, 0x0F, 0x00, 0x00]);
        let pcm = Apm::parse(&file).unwrap().decode();
        assert_eq!((pcm.rate, pcm.channels), (22_050, 2));
        assert_eq!(pcm.samples.len(), 6);
        assert_eq!(pcm.samples[..4], [6, 100, 8, 89]);
    }

    /// Its first decoder is the one of the only channel, and the second one is not used.
    fn apm_of_one_channel(frames: u32, data: &[u8]) -> Vec<u8> {
        let mut b = apm(frames, data);
        b[2] = 1;
        b[44..48].copy_from_slice(&7u32.to_le_bytes());
        b[56..68].fill(0);
        b
    }

    #[test]
    fn an_apm_file_of_one_channel_is_decoded() {
        let file = apm_of_one_channel(3, &[0x70, 0x0F]);
        let pcm = Apm::parse(&file).unwrap().decode();
        assert_eq!((pcm.rate, pcm.channels), (22_050, 1));
        // From 7 on: as in the table of steps, the first code adds 11 and the second one 2.
        assert_eq!(pcm.samples, [18, 20, 21]);
        // Two channels would need more, and the second decoder must be as if it had never run.
        assert!(Apm::parse(&apm(3, &[0x70, 0x0F])).is_err());
        for at in [2, 48, 56, 60] {
            let mut altered = file.clone();
            altered[at] ^= 0xFF;
            assert!(Apm::parse(&altered).is_err(), "byte {at}");
        }
        for length in 0..file.len() {
            assert!(Apm::parse(&file[..length]).is_err(), "cut to {length}");
        }
    }

    #[test]
    fn altered_apm_files_are_refused() {
        let file = apm(3, &[0x70, 0x0F, 0x00, 0x00]);
        for length in 0..file.len() {
            assert!(Apm::parse(&file[..length]).is_err(), "cut to {length}");
        }
        // Not the rate, the bytes per second, the frames' last bit and the decoder's bytes.
        for at in [0, 2, 12, 14, 16, 20, 24, 29, 32, 36, 40, 46, 49, 58, 62, 68, 96] {
            let mut altered = file.clone();
            altered[at] ^= 0xFF;
            assert!(Apm::parse(&altered).is_err(), "byte {at}");
        }
    }

    fn wav_file(channels: u8, data: &[u8]) -> Vec<u8> {
        let mut b = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0".to_vec();
        b.extend([channels, 0, 0x11, 0x2B, 0, 0, 0, 0, 0, 0, 2 * channels, 0, 16, 0]);
        b.extend(b"junk\x01\0\0\0x\0data");
        b.extend((data.len() as u32).to_le_bytes());
        b.extend(data);
        let size = b.len() as u32 - 8;
        b[4..8].copy_from_slice(&size.to_le_bytes());
        b
    }

    #[test]
    fn wav_files() {
        let file = wav_file(2, &[1, 0, 255, 255]);
        let pcm = wav(&file).unwrap();
        assert_eq!(pcm, Pcm { rate: 11_025, channels: 2, samples: vec![1, -1] });
        for length in 0..file.len() {
            assert!(wav(&file[..length]).is_err(), "cut to {length}");
        }
        assert!(wav(&wav_file(3, &[0; 6])).is_err());
        assert!(wav(&wav_file(2, &[0; 6])).is_err());
    }
}
