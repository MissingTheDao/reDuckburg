//! The disc image as a row of 2048-byte sectors.
//!
//! Two layouts are accepted: the raw dump (`.bin`), where each sector is stored with its sync
//! pattern, header, checksum and error correction in 2352 bytes, and the plain `.iso`.

use std::fmt;
use std::io::{self, Read, Seek, SeekFrom};

pub const SECTOR: usize = 2048;
const RAW: usize = 2352;
const SYNC: [u8; 12] = [0, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 0];

#[derive(Debug)]
pub enum DiscError {
    Io(io::Error),
    /// Not a disc image at all, or one of an unsupported kind.
    NotAnImage(String),
    /// A sector does not match its own checksum or header.
    BadSector(u32),
    /// The file ends inside or before this sector.
    Truncated(u32),
    /// The directory structure on the disc makes no sense.
    BadFileSystem(String),
}

impl fmt::Display for DiscError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "The disc image could not be read: {e}"),
            Self::NotAnImage(why) => write!(f, "This file is not a usable disc image: {why}."),
            Self::BadSector(n) => write!(
                f,
                "The disc image is damaged (sector {n} fails its checksum). Please dump the disc again."
            ),
            Self::Truncated(n) => write!(
                f,
                "The disc image is incomplete (it ends at sector {n}). Please dump the disc again."
            ),
            Self::BadFileSystem(why) => {
                write!(f, "The file list of the disc image is damaged: {why}.")
            }
        }
    }
}

impl std::error::Error for DiscError {}

impl From<io::Error> for DiscError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, DiscError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// 2352 bytes per sector, mode 1.
    Raw,
    /// 2048 bytes per sector.
    Plain,
}

pub struct Disc<F> {
    file: F,
    layout: Layout,
    sectors: u32,
}

impl<F: Read + Seek> Disc<F> {
    pub fn open(mut file: F) -> Result<Self> {
        let length = file.seek(SeekFrom::End(0))?;
        file.seek(SeekFrom::Start(0))?;
        let mut start = [0; 16];
        if length < start.len() as u64 {
            return Err(DiscError::NotAnImage("it is too small".into()));
        }
        file.read_exact(&mut start)?;
        let layout = if start[..12] == SYNC {
            if start[15] != 1 {
                return Err(DiscError::NotAnImage(format!(
                    "its first track is of mode {}, this game's disc is mode 1",
                    start[15]
                )));
            }
            Layout::Raw
        } else {
            let mut mark = [0; 6];
            file.seek(SeekFrom::Start(16 * SECTOR as u64))?;
            if file.read_exact(&mut mark).is_err() || &mark[1..] != b"CD001" {
                return Err(DiscError::NotAnImage("it holds no CD file system".into()));
            }
            Layout::Plain
        };
        let size = layout.stored_size() as u64;
        let sectors = u32::try_from(length / size)
            .map_err(|_| DiscError::NotAnImage("it is far larger than a CD".into()))?;
        if length % size != 0 {
            return Err(DiscError::Truncated(sectors));
        }
        Ok(Self { file, layout, sectors })
    }

    pub fn layout(&self) -> Layout {
        self.layout
    }

    pub fn sectors(&self) -> u32 {
        self.sectors
    }

    /// Reads `out.len()` bytes that start at the beginning of `first`, checking each sector.
    pub fn read(&mut self, first: u32, out: &mut [u8]) -> Result<()> {
        let count = out.len().div_ceil(SECTOR);
        let end = u64::from(first) + count as u64;
        if end > u64::from(self.sectors) {
            return Err(DiscError::Truncated(self.sectors));
        }
        let size = self.layout.stored_size();
        self.file.seek(SeekFrom::Start(u64::from(first) * size as u64))?;
        let mut all = vec![0; size * count];
        self.file.read_exact(&mut all)?;
        for ((number, stored), chunk) in (first..).zip(all.chunks(size)).zip(out.chunks_mut(SECTOR)) {
            let user = match self.layout {
                Layout::Plain => stored,
                Layout::Raw => {
                    check_raw_sector(number, stored)?;
                    &stored[16..16 + SECTOR]
                }
            };
            chunk.copy_from_slice(&user[..chunk.len()]);
        }
        Ok(())
    }

    /// Hands every stored byte of the image to `sink`, in order and in large pieces.
    pub fn for_each_block(&mut self, mut sink: impl FnMut(&[u8])) -> Result<()> {
        self.file.seek(SeekFrom::Start(0))?;
        let mut buffer = vec![0; 1 << 20];
        loop {
            match self.file.read(&mut buffer)? {
                0 => return Ok(()),
                n => sink(&buffer[..n]),
            }
        }
    }

    /// The first sector that does not match its own checksum. A plain image has no checksums.
    pub fn first_bad_sector(&mut self) -> Result<Option<u32>> {
        if self.layout == Layout::Plain {
            return Ok(None);
        }
        let mut sector = [0; SECTOR];
        for n in 0..self.sectors {
            match self.read(n, &mut sector) {
                Err(DiscError::BadSector(n)) => return Ok(Some(n)),
                other => other?,
            }
        }
        Ok(None)
    }
}

impl Layout {
    fn stored_size(self) -> usize {
        match self {
            Self::Raw => RAW,
            Self::Plain => SECTOR,
        }
    }
}

fn check_raw_sector(number: u32, stored: &[u8]) -> Result<()> {
    let bcd = |v: u32| (v / 10 * 16 + v % 10) as u8;
    // The address in the header counts from two seconds before the first sector, 75 per second.
    let time = number + 150;
    let address = [bcd(time / 75 / 60), bcd(time / 75 % 60), bcd(time % 75)];
    let checksum = u32::from_le_bytes(stored[2064..2068].try_into().expect("four bytes"));
    if stored[..12] != SYNC
        || stored[12..15] != address
        || stored[15] != 1
        || edc(&stored[..2064]) != checksum
    {
        return Err(DiscError::BadSector(number));
    }
    Ok(())
}

/// The CD-ROM error detection code (ECMA-130, 14.3), a reflected CRC-32 with its own polynomial.
pub fn edc(data: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0; 256];
        let mut i = 0;
        while i < 256 {
            let mut v = i as u32;
            let mut bit = 0;
            while bit < 8 {
                v = if v & 1 != 0 { v >> 1 ^ 0xD801_8001 } else { v >> 1 };
                bit += 1;
            }
            table[i] = v;
            i += 1;
        }
        table
    };
    data.iter().fold(0, |crc, &b| crc >> 8 ^ TABLE[(crc as u8 ^ b) as usize])
}
