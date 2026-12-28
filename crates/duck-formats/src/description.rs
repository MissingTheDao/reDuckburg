//! `.dsb`: the settings of the game and of each level, as a list of numbered commands.
//!
//! The file is scrambled (see [`crate::scramble::open_file`]). It is a row of sections; a section
//! is its number and its commands, up to the number 0xFFFF. What a command carries follows from
//! its number alone. Texts are a length (2, with the closing zero) and the characters.
//!
//! This only takes the file apart. The game's own code gives the commands their meaning.

use crate::bytes::{Error, Reader, Result};
use crate::scramble::open_file;

const END: u32 = 0xFFFF;

/// The numbers of the sections.
pub mod section {
    /// Sizes of the engine's memory pools.
    pub const MEMORY: u32 = 0x00;
    /// Names of the levels, in the order of their numbers.
    pub const LEVELS: u32 = 0x1E;
    /// The table of random numbers.
    pub const RANDOM: u32 = 0x20;
    pub const FOLDERS: u32 = 0x28;
    /// Names of the picture archives.
    pub const ARCHIVES: u32 = 0x40;
    /// The picture and the bar shown while a level loads.
    pub const LOADING_SCREEN: u32 = 0x46;
    pub const SOUND: u32 = 0x5A;
    /// Numbers of the sound banks; also found inside [`SOUND`].
    pub const SOUND_BANKS: u32 = 0x5C;
    pub const INPUT: u32 = 0x64;
    /// A single number without commands.
    pub const SAVED_GAME: u32 = 0x6E;
    pub const DEVICES: u32 = 0x78;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Number(u32),
    Text(String),
    /// Small structures: colours, places on the screen.
    Bytes(Vec<u8>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    /// One of the numbers in [`section`].
    pub section: u32,
    /// `None` for the number that some sections begin with.
    pub code: Option<u32>,
    pub values: Vec<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Description {
    pub commands: Vec<Command>,
}

impl Description {
    pub fn parse(data: &[u8]) -> Result<Self> {
        let plain = open_file(data)?;
        let mut commands = Vec::new();
        let mut r = Reader::new(&plain);
        while r.remaining() > 0 {
            let number = r.u32()?;
            // Offsets in errors count from the start of the file.
            read_section(&mut r, number, &mut commands)
                .map_err(|e| Error::new(e.offset + 4, e.what))?;
        }
        if commands.is_empty() {
            return Err(Error::new(0, "the file has no commands"));
        }
        Ok(Self { commands })
    }

    /// The values of all commands with this number.
    pub fn find(&self, section: u32, code: u32) -> impl Iterator<Item = &[Value]> {
        self.commands
            .iter()
            .filter(move |c| c.section == section && c.code == Some(code))
            .map(|c| &c.values[..])
    }
}

fn read_section(r: &mut Reader, section: u32, commands: &mut Vec<Command>) -> Result<()> {
    let mut first = 0;
    if matches!(section, section::LEVELS | section::RANDOM | section::SAVED_GAME) {
        first = r.u32()?;
        commands.push(Command { section, code: None, values: vec![Value::Number(first)] });
        if section == section::SAVED_GAME {
            return Ok(());
        }
    }
    loop {
        let at = r.pos();
        let code = r.u32()?;
        if code == END {
            return Ok(());
        }
        let numbers = |r: &mut Reader, n: u32| (0..n).map(|_| number(r)).collect::<Result<_>>();
        let values: Vec<Value> = match (section, code) {
            (section::MEMORY, 0x01..=0x08 | 0x0B..=0x0F) => vec![number(r)?],
            (section::MEMORY, 0x10) => numbers(r, 2)?,
            (section::LEVELS, 0x1F) => vec![text(r)?],
            (section::RANDOM, 0x21) => vec![],
            (section::RANDOM, 0x22) => numbers(r, first)?,
            (section::FOLDERS, 0x29..=0x31) => vec![text(r)?],
            (section::ARCHIVES, 0x41 | 0x42) => vec![text(r)?],
            (section::LOADING_SCREEN, 0x47 | 0x48) => vec![text(r)?],
            (section::LOADING_SCREEN, 0x49 | 0x4B | 0x50) => vec![],
            (section::LOADING_SCREEN, 0x4C | 0x4D) => vec![bytes(r, 16)?],
            (section::LOADING_SCREEN, 0x4E) => {
                (0..4).map(|_| bytes(r, 16)).collect::<Result<_>>()?
            }
            (section::LOADING_SCREEN, 0x4F) => numbers(r, 4)?,
            (section::LOADING_SCREEN, 0x51) => vec![number(r)?],
            (section::SOUND, 0x5B) => vec![number(r)?],
            (section::SOUND, section::SOUND_BANKS) => {
                read_section(r, section::SOUND_BANKS, commands)?;
                continue;
            }
            (section::SOUND_BANKS, 0x5D) => {
                let count = r.u32()?;
                numbers(r, count)?
            }
            (section::SOUND_BANKS, 0x5E) => vec![number(r)?],
            (section::INPUT, 0x65 | 0x66) => vec![text(r)?],
            (section::INPUT, 0x67) => vec![text(r)?, text(r)?, text(r)?],
            (section::DEVICES, 0x79 | 0x7A) => vec![number(r)?],
            (section::DEVICES, 0x7B | 0x7C) => vec![],
            _ => {
                let what = format!("unknown command {code:#x} in section {section:#x}");
                return Err(Error::new(at, what));
            }
        };
        commands.push(Command { section, code: Some(code), values });
    }
}

fn number(r: &mut Reader) -> Result<Value> {
    r.u32().map(Value::Number)
}

fn bytes(r: &mut Reader, len: usize) -> Result<Value> {
    Ok(Value::Bytes(r.take(len)?.to_vec()))
}

fn text(r: &mut Reader) -> Result<Value> {
    let at = r.pos();
    let len = r.u16()?;
    match r.take(len.into())?.split_last() {
        Some((0, text)) if text.iter().all(|c| (b' '..0x7F).contains(c)) => {
            Ok(Value::Text(text.iter().map(|&c| char::from(c)).collect()))
        }
        _ => Err(Error::new(at, "this is not a text")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scramble::Scramble;

    fn file(plain: &[u8]) -> Vec<u8> {
        let mut data = plain.to_vec();
        Scramble::new(5).apply(&mut data);
        [5u32.to_le_bytes().to_vec(), data].concat()
    }

    fn example() -> Vec<u8> {
        let mut b = Vec::new();
        let mut put = |v: &[u32]| b.extend(v.iter().flat_map(|n| n.to_le_bytes()));
        put(&[section::MEMORY, 2, 500, END, section::SAVED_GAME, 9]);
        put(&[section::SOUND, section::SOUND_BANKS, 0x5D, 2, 7, 8, END, END]);
        put(&[section::LEVELS, 1, 0x1F]);
        b.extend(*b"\x04\0one\0");
        b.extend(END.to_le_bytes());
        b
    }

    #[test]
    fn reads_all_kinds_of_values() {
        let d = Description::parse(&file(&example())).unwrap();
        assert_eq!(d.commands.len(), 5);
        assert_eq!(d.find(section::MEMORY, 2).next().unwrap(), [Value::Number(500)]);
        let banks = d.find(section::SOUND_BANKS, 0x5D).next().unwrap();
        assert_eq!(banks, [Value::Number(7), Value::Number(8)]);
        assert_eq!(d.find(section::LEVELS, 0x1F).next().unwrap(), [Value::Text("one".into())]);
    }

    #[test]
    fn cut_or_altered_files_are_refused() {
        let data = file(&example());
        // Between two sections a cut cannot be seen.
        let whole_sections = [0, 16, 24, 56, data.len() - 4].map(|n| n + 4);
        for length in 0..data.len() {
            let result = Description::parse(&data[..length]);
            assert_eq!(result.is_ok(), length > 4 && whole_sections.contains(&length), "{length}");
        }
        let mut unknown = example();
        unknown[4] = 0x99;
        assert!(Description::parse(&file(&unknown)).is_err());
    }
}
