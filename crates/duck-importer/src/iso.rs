//! The ISO 9660 file system, with the long names of its Joliet extension where the disc has them.

use crate::disc::{Disc, DiscError, Result, SECTOR};
use std::collections::HashSet;
use std::io::{Read, Seek};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    /// Path from the root, with `/` between the parts and the upper and lower case of the disc.
    pub path: String,
    pub first_sector: u32,
    pub size: u32,
}

/// Where the file data sits, and everything found while walking the directories.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    pub volume: String,
    /// Sorted by path.
    pub files: Vec<FileEntry>,
}

struct Extent {
    first_sector: u32,
    size: u32,
}

fn bad(why: impl Into<String>) -> DiscError {
    DiscError::BadFileSystem(why.into())
}

/// A number stored twice, little-endian first; both copies must agree.
fn both_endian(bytes: &[u8]) -> Result<u32> {
    let little = u32::from_le_bytes(bytes[..4].try_into().expect("four bytes"));
    let big = u32::from_be_bytes(bytes[4..8].try_into().expect("four bytes"));
    if little == big {
        Ok(little)
    } else {
        Err(bad("a stored position is inconsistent"))
    }
}

pub fn list<F: Read + Seek>(disc: &mut Disc<F>) -> Result<Listing> {
    let mut sector = [0; SECTOR];
    let mut plain = None;
    let mut joliet = None;
    for number in 16.. {
        if number >= disc.sectors() {
            return Err(DiscError::NotAnImage("it holds no CD file system".into()));
        }
        disc.read(number, &mut sector)?;
        if &sector[1..6] != b"CD001" {
            return Err(DiscError::NotAnImage("it holds no CD file system".into()));
        }
        match sector[0] {
            1 => plain = Some(sector),
            2 if matches!(&sector[88..91], b"%/@" | b"%/C" | b"%/E") => joliet = Some(sector),
            255 => break,
            _ => {}
        }
    }
    let plain = plain.ok_or_else(|| DiscError::NotAnImage("it holds no CD file system".into()))?;
    let volume_sectors = both_endian(&plain[80..88])?;
    if volume_sectors > disc.sectors() {
        return Err(DiscError::Truncated(disc.sectors()));
    }
    let volume = String::from_utf8_lossy(&plain[40..72]).trim_end().to_owned();
    let long_names = joliet.is_some();
    let root = joliet.unwrap_or(plain);
    let root =
        Extent { first_sector: both_endian(&root[158..166])?, size: both_endian(&root[166..174])? };

    let mut files = Vec::new();
    let mut seen = HashSet::new();
    let mut open = vec![(String::new(), root)];
    while let Some((prefix, extent)) = open.pop() {
        if !seen.insert(extent.first_sector) {
            return Err(bad("a folder contains itself"));
        }
        if u64::from(extent.first_sector) + u64::from(extent.size.div_ceil(SECTOR as u32))
            > u64::from(disc.sectors())
        {
            return Err(DiscError::Truncated(disc.sectors()));
        }
        let mut data = vec![0; extent.size as usize];
        disc.read(extent.first_sector, &mut data)?;
        // Records never cross a sector; the rest of a sector is zero.
        for sector in data.chunks(SECTOR) {
            let mut rest = sector;
            while let Some(&length) = rest.first().filter(|&&n| n != 0) {
                let length = length as usize;
                if length < 34 || length > rest.len() || 33 + rest[32] as usize > length {
                    return Err(bad("a folder entry is cut off"));
                }
                let (record, tail) = rest.split_at(length);
                rest = tail;
                let name = &record[33..33 + record[32] as usize];
                if matches!(name, [0] | [1]) {
                    continue; // the folder itself and its parent
                }
                let path = format!("{prefix}{}", decode_name(name, long_names)?);
                let extent = Extent {
                    first_sector: both_endian(&record[2..10])?,
                    size: both_endian(&record[10..18])?,
                };
                let flags = record[25];
                if flags & 0x80 != 0 {
                    return Err(bad(format!("{path} is stored in several parts")));
                }
                if flags & 2 != 0 {
                    open.push((path + "/", extent));
                } else {
                    let Extent { first_sector, size } = extent;
                    files.push(FileEntry { path, first_sector, size });
                }
            }
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(Listing { volume, files })
}

/// Decodes a name, drops its version number, and refuses anything that could leave the folder it
/// is extracted into.
fn decode_name(name: &[u8], long: bool) -> Result<String> {
    let text = if long {
        if !name.len().is_multiple_of(2) {
            return Err(bad("a file name is cut off"));
        }
        let units = name.as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes([c[0], c[1]]));
        char::decode_utf16(units)
            .collect::<std::result::Result<String, _>>()
            .map_err(|_| bad("a file name is not readable"))?
    } else {
        name.iter().map(|&b| b as char).collect()
    };
    let text = text.split(';').next().unwrap_or_default();
    let text = text.strip_suffix('.').unwrap_or(text);
    if matches!(text, "" | "." | "..")
        || text.chars().any(|c| c.is_control() || matches!(c, '/' | '\\' | ':'))
    {
        return Err(bad("a file name is not allowed"));
    }
    Ok(text.to_owned())
}
