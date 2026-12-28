//! `LEVELS0.DAT`: the pointer tables of all levels in one file.
//!
//! The file is a row of equal sectors. Every table is stored several times, each copy scrambled
//! differently, and the sectors that hold the directories are scattered: their places come out of a
//! formula. All numbers of the header and the directories are hidden by a [`Mask`] that changes
//! from entry to entry.
//!
//! Header: mask (16), then eight masked numbers: size of the tables' part, number of sectors, number
//! of directory columns (four per level), unused, number of copies, number of files the data is
//! spread over, offset of sector 0, size of a sector.
//!
//! Directory of one copy: mask (16), then one masked offset per level and kind.
//!
//! A table: a tag (4) that only depends on level, kind and copy, then the pointer table, all
//! scrambled with a seed made of the same three.

use crate::bytes::{Error, Reader, Result};
use crate::pointers::PointerTable;
use crate::scramble::{step, Scramble};
use std::ops::Range;

/// The files that need a table, in the order of the directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// The level image, `.sna`.
    Image = 0,
    /// The engine's variables, `.gpt`.
    Globals = 1,
    /// Sound events, `.snd`.
    Sounds = 2,
    /// The list of textures, `.ptx`.
    Textures = 3,
}

impl Kind {
    pub const ALL: [Self; 4] = [Self::Image, Self::Globals, Self::Sounds, Self::Textures];
}

/// Hides a row of numbers: entry `n` is stored as `(value ^ (b + n * db)) + (a + n * da)`.
#[derive(Debug, Clone, Copy)]
struct Mask {
    a: u32,
    b: u32,
    da: u32,
    db: u32,
}

impl Mask {
    fn read(r: &mut Reader) -> Result<Self> {
        Ok(Self { a: r.u32()?, b: r.u32()?, da: r.u32()?, db: r.u32()? })
    }

    fn uncover(&self, n: u32, stored: u32) -> u32 {
        stored.wrapping_sub(self.a.wrapping_add(self.da.wrapping_mul(n)))
            ^ self.b.wrapping_add(self.db.wrapping_mul(n))
    }

    fn row(&self, r: &mut Reader, count: u32) -> Result<Vec<u32>> {
        (0..count).map(|n| Ok(self.uncover(n, r.u32()?))).collect()
    }
}

#[derive(Debug)]
pub struct LevelTables<'a> {
    data: &'a [u8],
    levels: u8,
    /// Per copy, the offsets of the tables: four per level.
    directories: Vec<Vec<u32>>,
}

impl<'a> LevelTables<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Self> {
        let mut r = Reader::new(data);
        let mask = Mask::read(&mut r)?;
        let header = mask.row(&mut r, 8)?;
        let [_, sectors, columns, _, copies, files, first, sector] = header[..] else {
            unreachable!("eight numbers were read")
        };
        let bad = |what: &str| Err(Error::new(16, format!("the header is damaged: {what}")));
        // The US edition has something behind the last sector, which nothing leads to. The game never looks how long the file is.
        if u64::from(first) + u64::from(sectors) * u64::from(sector) > data.len() as u64 {
            return bad("the file is shorter than it says");
        }
        if !columns.is_multiple_of(4) || !(4..=4 * 255).contains(&columns) {
            return bad("impossible number of levels");
        }
        if files != 1 {
            return bad("the data is spread over several files");
        }
        if !(1..=16).contains(&copies) {
            return bad("impossible number of copies");
        }
        let directories = (0..copies)
            .map(|copy| {
                let at = first as usize + directory_sector(copy, sectors) * sector as usize;
                let mut r = Reader::new(data);
                r.take(at)?;
                Mask::read(&mut r)?.row(&mut r, columns)
            })
            .collect::<Result<_>>()?;
        Ok(Self { data, levels: (columns / 4) as u8, directories })
    }

    pub fn levels(&self) -> u8 {
        self.levels
    }

    /// The table of a level, numbered as in the game's list of levels.
    pub fn table(&self, level: u8, kind: Kind) -> Result<PointerTable> {
        self.read_copy(level, kind, 0).map(|(table, _)| table)
    }

    /// Reads every copy of every table and makes sure that they agree and do not overlap.
    pub fn check_all(&self) -> Result<()> {
        let mut used = Vec::new();
        for level in 0..self.levels {
            for kind in Kind::ALL {
                let (first, range) = self.read_copy(level, kind, 0)?;
                used.push(range);
                for copy in 1..self.directories.len() as u8 {
                    let (table, range) = self.read_copy(level, kind, copy)?;
                    if table != first {
                        return Err(Error::new(
                            range.start,
                            format!("copy {copy} of level {level}, {kind:?} is different"),
                        ));
                    }
                    used.push(range);
                }
            }
        }
        used.sort_by_key(|r| r.start);
        match used.windows(2).find(|w| w[0].end > w[1].start) {
            Some(w) => Err(Error::new(w[1].start, "two tables overlap")),
            None => Ok(()),
        }
    }

    fn read_copy(&self, level: u8, kind: Kind, copy: u8) -> Result<(PointerTable, Range<usize>)> {
        if level >= self.levels {
            return Err(Error::new(0, format!("there is no level {level}")));
        }
        let start = self.directories[copy as usize][level as usize * 4 + kind as usize] as usize;
        let stored =
            self.data.get(start..).ok_or_else(|| Error::new(start, "a table is missing"))?;
        let key = u32::from_le_bytes([level, kind as u8, copy, !copy]);
        let mut scramble = Scramble::new(step(key));
        let shifted = |e: Error| Error::new(start + e.offset, e.what);

        // The size of a table is only known while reading it: unscramble as far as is needed.
        let mut plain = Vec::new();
        let mut want = 4096;
        loop {
            let end = want.min(stored.len());
            let old = plain.len();
            plain.extend(&stored[old..end]);
            scramble.apply(&mut plain[old..]);
            let mut r = Reader::new(&plain);
            if r.u32().map_err(shifted)? != tag(key) {
                return Err(Error::new(
                    start,
                    format!("this is not the table of level {level}, {kind:?}, copy {copy}"),
                ));
            }
            match PointerTable::read(&mut r) {
                Ok(table) => return Ok((table, start..start + r.pos())),
                Err(_) if end < stored.len() => want *= 4,
                Err(e) => return Err(shifted(e)),
            }
        }
    }
}

/// The sector of a copy's directory. The numbers are the original's, to the digit.
#[allow(clippy::approx_constant)]
fn directory_sector(copy: u32, sectors: u32) -> usize {
    let mut x = 1.06913f64;
    for i in 0..copy {
        let i = f64::from(i);
        x += (i * i * 1.69314).sin().abs() * 0.69314 + 0.52658;
    }
    let part = (x.fract() * 1_000_000.0).floor() * 0.000_001;
    (part * f64::from(sectors)).floor() as usize
}

fn tag(key: u32) -> u32 {
    (u64::from(key ^ 123_459_876) * 48_271 % 0x7FFF_FFFF) as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pointers::tests::{id, slot, write};
    use crate::pointers::{Part, PointerTable};

    const SECTOR: u32 = 512;
    const SECTORS: u32 = 60;

    fn cover(mask: Mask, values: &[u32]) -> Vec<u8> {
        let mut b: Vec<u8> =
            [mask.a, mask.b, mask.da, mask.db].iter().flat_map(|v| v.to_le_bytes()).collect();
        for (n, v) in (0u32..).zip(values) {
            let hidden = (v ^ mask.b.wrapping_add(mask.db.wrapping_mul(n)))
                .wrapping_add(mask.a.wrapping_add(mask.da.wrapping_mul(n)));
            b.extend(hidden.to_le_bytes());
        }
        b
    }

    fn table(level: u8, kind: Kind) -> PointerTable {
        let block = id(level, kind as u8);
        let slots = (0..40).map(|i| slot(i * 4 + u32::from(level), block)).collect();
        PointerTable { image_checksum: 7, parts: vec![Part { block, slots }] }
    }

    /// Two levels, three copies.
    fn sample() -> Vec<u8> {
        let mask = Mask { a: 0xF000_0001, b: 0x1357_9BDF, da: 0x7654_3210, db: 0x0F0F_0F0F };
        let mut data = cover(mask, &[0, SECTORS, 8, 0, 3, 1, SECTOR, SECTOR]);
        assert_eq!(data.len(), 16 + 8 * 4);
        data.resize((SECTOR * (SECTORS + 1)) as usize, 0xEE);
        let taken: Vec<u32> = (0..3).map(|c| directory_sector(c, SECTORS) as u32).collect();
        let mut free = (0..SECTORS).filter(|s| !taken.contains(s));
        for copy in 0..3u8 {
            let mut offsets = Vec::new();
            for level in 0..2 {
                for kind in Kind::ALL {
                    let key = u32::from_le_bytes([level, kind as u8, copy, !copy]);
                    let mut b = tag(key).to_le_bytes().to_vec();
                    b.extend(write(&table(level, kind)));
                    Scramble::new(step(key)).apply(&mut b);
                    let at = (free.next().unwrap() + 1) * SECTOR;
                    data[at as usize..][..b.len()].copy_from_slice(&b);
                    offsets.push(at);
                }
            }
            let at = (taken[copy as usize] + 1) * SECTOR;
            let b = cover(mask, &offsets);
            data[at as usize..][..b.len()].copy_from_slice(&b);
        }
        data
    }

    #[test]
    fn finds_every_table() {
        let data = sample();
        let tables = LevelTables::parse(&data).unwrap();
        tables.check_all().unwrap();
        assert_eq!(tables.levels(), 2);
        assert_eq!(tables.table(1, Kind::Sounds).unwrap(), table(1, Kind::Sounds));
        assert!(tables.table(2, Kind::Image).is_err());
    }

    #[test]
    fn what_lies_behind_the_last_sector_does_not_count() {
        let data = [sample(), vec![0xAB; 9 * SECTOR as usize + 1]].concat();
        let tables = LevelTables::parse(&data).unwrap();
        tables.check_all().unwrap();
        assert_eq!(tables.table(1, Kind::Sounds).unwrap(), table(1, Kind::Sounds));
    }

    #[test]
    fn cut_or_altered_files_are_refused() {
        let good = sample();
        for length in [0, 15, 47, 48, good.len() / 2, good.len() - 1] {
            assert!(LevelTables::parse(&good[..length]).is_err(), "cut to {length}");
        }
        let start = LevelTables::parse(&good).unwrap().directories[0][0] as usize;
        for at in [start, start + 4, start + 9, start + 20] {
            let mut data = good.clone();
            data[at] ^= 4;
            assert!(LevelTables::parse(&data).unwrap().check_all().is_err(), "byte {at}");
        }
    }
}
