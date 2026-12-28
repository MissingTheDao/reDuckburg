//! `.cnt` archives: many small files in one, in folders, each lightly scrambled.
//!
//! Layout, all numbers little-endian:
//!
//! | bytes | meaning |
//! |---|---|
//! | 4 + 4 | number of folders, number of files |
//! | 1 + 1 | are names scrambled; is there a checksum of the folder names |
//! | 1 | key for the names (every byte XOR key) |
//! | per folder | length (4), name |
//! | 1 | sum of the folder names' bytes |
//! | per file | folder number or -1 (4), length (4), name, key (4), checksum (4), offset (4), size (4) |
//! | rest | the files' data |
//!
//! In the data every whole 4-byte group is XORed with the file's key; the last one to three bytes
//! are stored as they are. The checksum is the sum of the whole groups after unscrambling.

use crate::bytes::{Error, Reader, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Folder and name, with `/` between the parts.
    pub path: String,
    offset: usize,
    size: usize,
    key: u32,
    checksum: u32,
}

#[derive(Debug, Clone)]
pub struct Archive<'a> {
    data: &'a [u8],
    entries: Vec<Entry>,
}

impl Entry {
    pub fn size(&self) -> usize {
        self.size
    }
}

impl<'a> Archive<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Self> {
        let mut r = Reader::new(data);
        let folder_count = r.u32()?;
        let file_count = r.u32()?;
        let scrambled = r.flag()?;
        let checked = r.flag()?;
        let key = r.u8()?;

        let mut folders = Vec::new();
        let mut sum = 0u8;
        for _ in 0..folder_count {
            let name = read_name(&mut r, scrambled, key)?;
            sum = name.iter().fold(sum, |s, b| s.wrapping_add(*b));
            folders.push(latin1(&name).replace('\\', "/"));
        }
        let at = r.pos();
        if r.u8()? != sum && checked {
            return Err(Error::new(at, "the folder names do not match their checksum"));
        }

        let mut entries = Vec::new();
        for _ in 0..file_count {
            let at = r.pos();
            let folder =
                match r.i32()? {
                    -1 => None,
                    n => Some(usize::try_from(n).ok().and_then(|n| folders.get(n)).ok_or_else(
                        || Error::new(at, "a file is in a folder that does not exist"),
                    )?),
                };
            let name = latin1(&read_name(&mut r, scrambled, key)?);
            let (key, checksum) = (r.u32()?, r.u32()?);
            let (offset, size) = (r.u32()? as usize, r.u32()? as usize);
            let path = match folder {
                Some(folder) => format!("{folder}/{name}"),
                None => name,
            };
            // Keys and checksums count only when the archive says that it uses them.
            let (key, checksum) = if scrambled || checked { (key, checksum) } else { (0, 0) };
            entries.push(Entry { path, offset, size, key, checksum });
        }
        check_layout(&entries, r.pos(), data.len())?;
        Ok(Self { data, entries })
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Finds a file; upper and lower case count as equal.
    pub fn find(&self, path: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.path.eq_ignore_ascii_case(path))
    }

    /// The unscrambled content of a file of this archive.
    pub fn read(&self, entry: &Entry) -> Result<Vec<u8>> {
        let end = entry.offset.checked_add(entry.size);
        let mut bytes = end
            .and_then(|end| self.data.get(entry.offset..end))
            .ok_or_else(|| Error::new(entry.offset, format!("{} is cut off", entry.path)))?
            .to_vec();
        let mut sum = 0u32;
        for group in bytes.as_chunks_mut::<4>().0 {
            let value = u32::from_le_bytes(*group) ^ entry.key;
            sum = sum.wrapping_add(value);
            *group = value.to_le_bytes();
        }
        if entry.checksum != 0 && sum != entry.checksum {
            return Err(Error::new(
                entry.offset,
                format!("{} does not match its checksum", entry.path),
            ));
        }
        Ok(bytes)
    }
}

fn read_name(r: &mut Reader, scrambled: bool, key: u8) -> Result<Vec<u8>> {
    let at = r.pos();
    let length = r.u32()? as usize;
    // The game reads names into a buffer of 260 bytes.
    if length >= 260 {
        return Err(Error::new(at, "a name is too long"));
    }
    let mut name = r.take(length)?.to_vec();
    if scrambled {
        name.iter_mut().for_each(|b| *b ^= key);
    }
    Ok(name)
}

fn latin1(name: &[u8]) -> String {
    name.iter().map(|&b| b as char).collect()
}

/// The files must fill the archive from `start` to `end` without a gap or an overlap.
fn check_layout(entries: &[Entry], start: usize, end: usize) -> Result<()> {
    let mut order: Vec<&Entry> = entries.iter().collect();
    order.sort_by_key(|e| (e.offset, e.size));
    let mut at = start;
    for entry in order {
        if entry.offset != at {
            return Err(Error::new(at, format!("{} is not where it should be", entry.path)));
        }
        at += entry.size;
    }
    if at != end {
        return Err(Error::new(end, format!("the archive should be {at} bytes long")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(files: &[(i32, &str, &[u8])]) -> Vec<u8> {
        let name = |s: &str| {
            let mut b = (s.len() as u32).to_le_bytes().to_vec();
            b.extend(s.bytes().map(|c| c ^ 0x5A));
            b
        };
        let mut b = [1u32.to_le_bytes(), (files.len() as u32).to_le_bytes()].concat();
        b.extend([1, 1, 0x5A]);
        b.extend(name("Dir\\Sub"));
        b.push("Dir\\Sub".bytes().fold(0, u8::wrapping_add));
        let mut offset = b.len() + files.iter().map(|f| 24 + f.1.len()).sum::<usize>();
        let mut data = Vec::new();
        for (i, (folder, file, content)) in files.iter().enumerate() {
            let key = 0x01020304u32.wrapping_mul(i as u32 + 1);
            let mut stored = content.to_vec();
            let mut sum = 0u32;
            for group in stored.as_chunks_mut::<4>().0 {
                let v = u32::from_le_bytes(*group);
                sum = sum.wrapping_add(v);
                *group = (v ^ key).to_le_bytes();
            }
            b.extend(folder.to_le_bytes());
            b.extend(name(file));
            for v in [key, sum, offset as u32, content.len() as u32] {
                b.extend(v.to_le_bytes());
            }
            offset += content.len();
            data.extend(stored);
        }
        b.extend(data);
        b
    }

    fn sample() -> Vec<u8> {
        build(&[(0, "a.gf", b"0123456789"), (-1, "b.gf", b"wxyz")])
    }

    fn read_all(data: &[u8]) -> Result<Vec<(String, Vec<u8>)>> {
        let archive = Archive::parse(data)?;
        archive.entries().iter().map(|e| Ok((e.path.clone(), archive.read(e)?))).collect()
    }

    #[test]
    fn reads_names_and_contents() {
        let data = sample();
        let files = read_all(&data).unwrap();
        assert_eq!(files[0], ("Dir/Sub/a.gf".into(), b"0123456789".to_vec()));
        assert_eq!(files[1], ("b.gf".into(), b"wxyz".to_vec()));
        assert!(Archive::parse(&data).unwrap().find("DIR/sub/A.GF").is_some());
    }

    #[test]
    fn every_cut_and_every_extra_byte_is_refused() {
        let mut data = sample();
        for length in 0..data.len() {
            assert!(Archive::parse(&data[..length]).is_err(), "cut to {length}");
        }
        data.push(0);
        assert!(Archive::parse(&data).is_err());
    }

    #[test]
    fn altered_content_is_refused() {
        let clean = sample();
        let start = clean.len() - 14;
        // The two bytes after the last whole group of the first file carry no checksum.
        for i in (start..start + 8).chain(start + 10..start + 14) {
            let mut data = clean.clone();
            data[i] ^= 0x10;
            assert!(read_all(&data).is_err(), "byte {i}");
        }
        let mut data = clean;
        data[16] ^= 1; // a folder name
        assert!(Archive::parse(&data).is_err());
    }
}
