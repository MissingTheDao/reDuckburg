//! The player's settings and the names of the kept games, packed like these (see [`crate::packed`]).
//!
//! A version text with its length; the games, each a name of 11 bytes and the number of its folder; two numbers that
//! nothing uses, brightness in percent, three volumes; how far the axes of a gamepad reach and where they rest; the keys
//! and buttons that the player can choose: length of the control's name with its 0, the name, and the code of the key, or
//! the number of the gamepad and that of its button, or nothing if it consists of other controls. The byte 255 ends them.

use crate::bytes::{Error, Reader, Result};

/// Before it stands its length without the 0.
const VERSION: &[u8] = b"V1\0";
const END: u8 = 0xff;
/// More games than anybody has. It keeps a damaged file from asking for all memory.
const MOST_GAMES: u32 = 10_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    pub games: Vec<NamedGame>,
    pub unused: [u32; 2],
    /// In percent.
    pub brightness: i32,
    /// Up to 127. The third is not used.
    pub effects: u32,
    pub music: u32,
    pub third: u32,
    /// Lowest and highest place of the axes across and up, then where they rest.
    pub axes: [i8; 6],
    pub controls: Vec<Chosen>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedGame {
    /// Ends with a 0; what is behind it is left from older names.
    pub name: [u8; 11],
    pub folder: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chosen {
    /// Without the 0.
    pub control: Vec<u8>,
    pub by: By,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Key(u16),
    Button {
        pad: u16,
        button: u16,
    },
    /// It consists of others, which stay as they are.
    Others,
}

/// How a control is made. The file does not say it: whoever reads it has to know.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Key,
    Button,
    Others,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            games: vec![],
            unused: [0; 2],
            brightness: 50,
            effects: 127,
            music: 127,
            third: 127,
            axes: [-50, 50, -50, 50, 0, 0],
            controls: vec![],
        }
    }
}

impl Options {
    /// `sort_of` knows the controls by their names.
    ///
    /// # Errors
    /// If the file ends too early or is of another version.
    pub fn read(bytes: &[u8], sort_of: impl Fn(&[u8]) -> Sort) -> Result<Self> {
        let mut r = Reader::new(bytes);
        let mut options = Self::read_first(&mut r)?;
        loop {
            let length = match r.u8()? {
                END => break,
                0 => return Err(r.error("a control without a name")),
                length => usize::from(length),
            };
            let control = r.take(length)?[..length - 1].to_vec();
            let by = match sort_of(&control) {
                Sort::Key => By::Key(r.u16()?),
                Sort::Button => By::Button { pad: r.u16()?, button: r.u16()? },
                Sort::Others => By::Others,
            };
            options.controls.push(Chosen { control, by });
        }
        Ok(options)
    }

    /// Without the controls, for whoever does not know them. Their part of the file comes as it is, for [`Self::write_with`].
    ///
    /// # Errors
    /// If the file ends too early or is of another version.
    pub fn read_without_controls(bytes: &[u8]) -> Result<(Self, Vec<u8>)> {
        let mut r = Reader::new(bytes);
        let options = Self::read_first(&mut r)?;
        let controls = r.take(bytes.len() - r.pos())?.to_vec();
        if controls.last() != Some(&END) {
            return Err(r.error("the controls have no end"));
        }
        Ok((options, controls))
    }

    /// The part of the file for no controls at all.
    pub const NO_CONTROLS: &'static [u8] = &[END];

    fn read_first(r: &mut Reader) -> Result<Self> {
        let length = r.u32()? as usize;
        if length + 1 != VERSION.len() || r.take(VERSION.len())? != VERSION {
            return Err(Error::new(0, "settings of another version"));
        }
        let count = r.u32()?;
        if count > MOST_GAMES {
            return Err(r.error(format!("{count} kept games")));
        }
        let games = (0..count).map(|_| Ok(NamedGame { name: r.array()?, folder: r.u32()? })).collect::<Result<_>>()?;
        let unused = [r.u32()?, r.u32()?];
        let (brightness, effects, music, third) = (r.i32()?, r.u32()?, r.u32()?, r.u32()?);
        let axes = r.array::<6>()?.map(|b| b as i8);
        Ok(Self { games, unused, brightness, effects, music, third, axes, controls: vec![] })
    }

    pub fn write(&self) -> Vec<u8> {
        let mut controls = vec![];
        for chosen in &self.controls {
            controls.push(chosen.control.len() as u8 + 1);
            controls.extend(&chosen.control);
            controls.push(0);
            match chosen.by {
                By::Others => {}
                By::Key(code) => controls.extend(code.to_le_bytes()),
                By::Button { pad, button } => controls.extend([pad, button].into_iter().flat_map(u16::to_le_bytes)),
            }
        }
        controls.push(END);
        self.write_with(&controls)
    }

    /// With the part for the controls from [`Self::read_without_controls`]; `self.controls` does not count.
    pub fn write_with(&self, controls: &[u8]) -> Vec<u8> {
        let mut out = (VERSION.len() as u32 - 1).to_le_bytes().to_vec();
        out.extend(VERSION);
        out.extend((self.games.len() as u32).to_le_bytes());
        for game in &self.games {
            out.extend(game.name);
            out.extend(game.folder.to_le_bytes());
        }
        let [a, b] = self.unused;
        for number in [a, b, self.brightness as u32, self.effects, self.music, self.third] {
            out.extend(number.to_le_bytes());
        }
        out.extend(self.axes.map(|a| a as u8));
        out.extend(controls);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sort_of(name: &[u8]) -> Sort {
        match name {
            b"both" => Sort::Button,
            b"any" => Sort::Others,
            _ => Sort::Key,
        }
    }

    fn sample() -> Options {
        Options {
            games: vec![NamedGame { name: *b"abc 12.5\0x\0", folder: 2 }, NamedGame { name: [0; 11], folder: 1 }],
            brightness: 70,
            controls: vec![
                Chosen { control: b"jump".to_vec(), by: By::Key(0x39) },
                Chosen { control: b"any".to_vec(), by: By::Others },
                Chosen { control: b"both".to_vec(), by: By::Button { pad: 0, button: 12 } },
            ],
            ..Options::default()
        }
    }

    #[test]
    fn what_is_written_is_read_again() {
        for options in [sample(), Options::default()] {
            assert_eq!(Options::read(&options.write(), sort_of), Ok(options));
        }
    }

    #[test]
    fn every_byte_has_its_place() {
        let bytes = sample().write();
        assert_eq!(bytes[..11], *b"\x02\0\0\0V1\0\x02\0\0\0");
        assert_eq!(bytes.len(), 11 + 2 * 15 + 24 + 6 + (1 + 5 + 2) + (1 + 4) + (1 + 5 + 4) + 1);
    }

    #[test]
    fn cut_files_and_other_versions_are_refused() {
        let bytes = sample().write();
        let read = |b: &[u8]| Options::read(b, sort_of);
        assert!((0..bytes.len()).all(|n| read(&bytes[..n]).is_err()));
        let mut other = bytes;
        other[5] = b'2';
        assert!(read(&other).is_err());
    }
}
