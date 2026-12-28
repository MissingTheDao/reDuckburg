//! Indeo 5, as far as the game's videos use it: one band per plane, one tile per band, slant transform.
//!
//! A picture has a plane of brightness and two of colour with a quarter of the width and height. Each plane is cut into
//! macroblocks, 16 pixels wide for brightness and 4 for colour, and these into blocks of 8 or 4 pixels. A macroblock
//! is either painted anew or takes its content from the picture before, moved by a vector; then its blocks add
//! differences. A block is a short list of numbers that the slant transform turns into pixels.
//!
//! The headers, codes and the transform are described in public (see docs/COMMUNITY-TOOLS.md). The tables of runs and
//! values, the quantizer and all rounding were worked out from the videos, which carry a checksum for every plane.

use super::bits::{Bits, Code, signed};
use super::tables;
use crate::bytes::{Error, Result};

/// All pixels are kept with 128 taken off.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Plane {
    /// Whole macroblocks; may be more than is seen.
    width: usize,
    rows: usize,
    seen: (usize, usize),
    pixels: Vec<i16>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Planes([Plane; 3]);

/// A finished picture: brightness, and the colours as difference of blue and red, 128 being none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub y: Vec<u8>,
    /// Both with a quarter of the width and of the height, rounded up.
    pub u: Vec<u8>,
    pub v: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Stands for itself.
    Key,
    /// Builds on the last one that is not `Extra`.
    Next,
    /// The same, but no other builds on it.
    Extra,
}

#[derive(Debug, Clone)]
struct Header {
    kind: Kind,
    macroblocks: Code,
    /// Macroblocks without content may change the quantizer too.
    empty_change_level: bool,
}

/// What a band says about all its blocks.
struct Band {
    inherits_motion: bool,
    changes_level: bool,
    inherits_level: bool,
    /// Run and value for each number.
    pairs: [(u8, i8); 256],
    end: u32,
    escape: u32,
    code: Code,
    level: i32,
    checksum: Option<u16>,
}

#[derive(Debug, Clone, Copy, Default)]
struct Macroblock {
    moved: bool,
    /// One bit per block that has content.
    coded: u32,
    level_change: i32,
    /// In half pixels.
    motion: (i32, i32),
}

/// Keeps the picture on which the next ones build.
#[derive(Debug, Clone)]
pub struct Decoder {
    width: usize,
    height: usize,
    base: Option<Planes>,
    shown: Option<Planes>,
}

const LUMA_MACROBLOCK: usize = 16;
const CHROMA_MACROBLOCK: usize = 4;

impl Planes {
    fn new(width: usize, height: usize) -> Self {
        let (across, down) = (width.div_ceil(LUMA_MACROBLOCK), height.div_ceil(LUMA_MACROBLOCK));
        let plane = |size: usize, seen: (usize, usize)| Plane {
            width: across * size,
            rows: down * size,
            seen,
            pixels: vec![0; across * size * down * size],
        };
        let colour = || plane(CHROMA_MACROBLOCK, (width.div_ceil(4), height.div_ceil(4)));
        Self([plane(LUMA_MACROBLOCK, (width, height)), colour(), colour()])
    }
}

impl Plane {
    fn visible(&self) -> impl Iterator<Item = i16> + '_ {
        let rows = self.pixels.chunks(self.width).take(self.seen.1);
        rows.flat_map(|row| &row[..self.seen.0]).copied()
    }

    /// All visible pixels added up.
    fn checksum(&self) -> u16 {
        self.visible().fold(0, |sum, p| sum.wrapping_add(p as u16))
    }

    fn bytes(&self) -> Vec<u8> {
        self.visible().map(|p| (i32::from(p) + 128).clamp(0, 255) as u8).collect()
    }

    /// Copies a square from `from`, moved by half pixels. False if it would lie outside.
    fn copy(&mut self, from: &Self, x: usize, y: usize, size: usize, motion: (i32, i32)) -> bool {
        let place = |at: usize, by: i32, limit: usize| {
            let start = usize::try_from(at as i32 + (by >> 1)).ok()?;
            let half = (by & 1) as usize;
            (start + size + half <= limit).then_some((start, half))
        };
        let (Some((left, right)), Some((top, below))) =
            (place(x, motion.0, self.width), place(y, motion.1, self.rows))
        else {
            return false;
        };
        for row in 0..size {
            for column in 0..size {
                let p = |dx, dy| {
                    i32::from(from.pixels[(top + row + dy) * from.width + left + column + dx])
                };
                let value = match (right, below) {
                    (0, 0) => p(0, 0),
                    (1, 0) => (p(0, 0) + p(1, 0)) >> 1,
                    (0, _) => (p(0, 0) + p(0, 1)) >> 1,
                    _ => (p(0, 0) + p(1, 0) + p(0, 1) + p(1, 1)) >> 2,
                };
                self.pixels[(y + row) * self.width + x + column] = value as i16;
            }
        }
        true
    }

    /// Adds a block of differences, or puts it there.
    fn put(&mut self, x: usize, y: usize, size: usize, block: &[i32], add: bool) {
        for (row, values) in block.chunks(size).enumerate() {
            let at = (y + row) * self.width + x;
            for (pixel, &value) in self.pixels[at..at + size].iter_mut().zip(values) {
                let old = if add { i32::from(*pixel) } else { 0 };
                *pixel = (old + value).clamp(i16::MIN.into(), i16::MAX.into()) as i16;
            }
        }
    }
}

/// Sum and difference.
fn both(a: i32, b: i32) -> (i32, i32) {
    (a + b, a - b)
}

/// The reflection with 5/4 and 1/2.
fn reflect(a: i32, b: i32) -> (i32, i32) {
    ((5 * a + 2 * b + 2) >> 2, (2 * a - 5 * b + 2) >> 2)
}

fn slant4(v: [i32; 4]) -> [i32; 4] {
    let (a, b) = both(v[0], v[2]);
    let (c, d) = reflect(v[1], v[3]);
    [a + c, b + d, b - d, a - c]
}

fn slant8(v: [i32; 8]) -> [i32; 8] {
    // The second and fourth number share the slope.
    let steep = (7 * v[3] + 4 * v[1] + 4) >> 3;
    let flat = (7 * v[1] - 4 * v[3] + 4) >> 3;
    let (a, e) = both(v[0], flat);
    let (b, f) = both(v[4], v[5]);
    let (g, c) = both(v[7], v[6]);
    let (d, h) = both(steep, v[2]);
    let left = slant4([a, d, b, c]);
    let right = slant4([e, h, f, g]);
    [left[0], left[1], left[2], left[3], right[0], right[1], right[2], right[3]]
}

/// Columns first, then rows; the end result is halved.
fn transform<const N: usize>(block: &mut [i32], line: fn([i32; N]) -> [i32; N]) {
    for x in 0..N {
        let column = line(std::array::from_fn(|y| block[y * N + x]));
        column.iter().enumerate().for_each(|(y, &v)| block[y * N + x] = v);
    }
    for row in block.as_chunks_mut().0 {
        *row = line(*row).map(|v| (v + 1) >> 1);
    }
}

/// The number that `value` steps stand for. It lies in the middle of what the encoder rounded to it.
fn restore(value: i32, step: i32) -> i32 {
    let middle = if step == 1 { 0 } else { ((step ^ 1) - 1) / 2 };
    value * step + value.signum() * middle
}

/// A quarter of the motion, for the smaller planes.
fn quarter(motion: i32) -> i32 {
    motion.signum() * ((motion.abs() + 2) / 4)
}

impl Decoder {
    pub fn new(width: u32, height: u32) -> Result<Self> {
        match (width, height) {
            (4..=2048, 4..=2048) if width.is_multiple_of(4) && height.is_multiple_of(4) => {
                Ok(Self { width: width as _, height: height as _, base: None, shown: None })
            }
            _ => Err(Error::new(0, format!("a picture of {width} x {height} is not possible"))),
        }
    }

    /// The picture after the last call of [`Decoder::next`].
    pub fn picture(&self) -> Option<Picture> {
        let Planes([y, v, u]) = self.shown.as_ref()?;
        let (width, height) = (self.width, self.height);
        Some(Picture { width, height, y: y.bytes(), u: u.bytes(), v: v.bytes() })
    }

    /// Takes the next frame. After an error the picture is still the one before.
    pub fn next(&mut self, data: &[u8]) -> Result<()> {
        if data.is_empty() {
            return self.repeat();
        }
        let mut bits = Bits::new(data);
        if bits.take(5)? != 31 {
            return Err(Error::new(0, "this is not a picture in Indeo 5"));
        }
        let kind = match bits.take(3)? {
            0 => Kind::Key,
            1 => Kind::Next,
            3 => Kind::Extra,
            4 => return self.repeat(),
            n => return Err(Error::new(0, format!("unknown kind of picture: {n}"))),
        };
        bits.take(8)?; // its number since the last key picture
        if kind == Kind::Key {
            self.sequence_header(&mut bits)?;
        }
        let header = Header::read(&mut bits, kind)?;
        let old = match (kind, &self.base) {
            (Kind::Key, _) => None,
            (_, Some(base)) => Some(base),
            _ => return Err(Error::new(0, "the video does not begin with a key picture")),
        };
        let mut new = Planes::new(self.width, self.height);
        let mut macroblocks = Vec::new();
        for (i, plane) in new.0.iter_mut().enumerate() {
            let old = old.map(|old| &old.0[i]);
            let begin = bits.byte();
            let size = decode_band(&mut bits, &header, plane, old, i == 0, &mut macroblocks)?;
            bits.align();
            let rest = (begin + size).checked_sub(bits.byte());
            bits.skip_bytes(
                rest.ok_or_else(|| Error::new(begin, "a band is longer than it says"))?,
            )?;
        }
        if kind != Kind::Extra {
            self.base = Some(new.clone());
        }
        self.shown = Some(new);
        Ok(())
    }

    fn repeat(&self) -> Result<()> {
        let missing = || Error::new(0, "there is no picture to repeat yet");
        self.shown.as_ref().map(|_| ()).ok_or_else(missing)
    }
}

impl Decoder {
    /// What a key picture says about those that follow. Only one arrangement is known.
    fn sequence_header(&self, bits: &mut Bits) -> Result<()> {
        let flags = bits.take(8)?;
        if flags != 0x81 {
            return Err(bits.error(format!("unsupported arrangement of the video: {flags:#x}")));
        }
        bits.take(16)?; // size of this header
        let (bands, size) = (bits.take(3)?, bits.take(4)?);
        if (bands, size) != (0, 15) {
            return Err(bits.error("unsupported division into bands, or size by number"));
        }
        let (height, width) = (bits.take(13)? as usize, bits.take(13)? as usize);
        if (width, height) != (self.width, self.height) {
            return Err(bits.error(format!("{width} x {height} pixels are not what the file says")));
        }
        // Brightness: vectors in half pixels, macroblocks of four blocks of 8 pixels. Colour: single blocks of 4.
        if (bits.take(6)?, bits.take(6)?) != (0b00_0001, 0b00_0111) {
            return Err(bits.error("unsupported blocks or transform"));
        }
        bits.align();
        bits.take(8 + 8 + 3 + 4)?; // nobody reads these
        if bits.flag()? {
            while bits.take(16)? & 0x8000 != 0 {}
        }
        bits.align();
        Ok(())
    }
}

impl Header {
    fn read(bits: &mut Bits, kind: Kind) -> Result<Self> {
        let flags = bits.take(8)?;
        if flags & 0x80 == 0 {
            return Err(bits.error("bands without their size are not supported"));
        }
        if flags & 0x01 != 0 {
            bits.take(24)?; // size of the header
        }
        if flags & 0x10 != 0 {
            bits.take(16)?; // a checksum that is not understood; those of the bands suffice
        }
        if flags & 0x20 != 0 {
            return Err(bits.error("a longer header is not supported"));
        }
        let macroblocks = match flags & 0x40 {
            0 => Code::new(tables::MACROBLOCK_CODES[7]),
            _ => Code::read(bits, &tables::MACROBLOCK_CODES)?,
        };
        bits.take(3)?; // nobody reads these
        bits.align();
        Ok(Self { kind, macroblocks, empty_change_level: flags & 0x08 != 0 })
    }
}

impl Band {
    /// The band and its size in bytes; no band if it is empty.
    fn read(bits: &mut Bits) -> Result<Option<(Self, usize)>> {
        let flags = bits.take(8)?;
        if flags & 0x01 != 0 {
            return Ok(None);
        }
        let size = bits.take(24)? as usize;
        let mut swaps = Vec::new();
        if flags & 0x10 != 0 {
            for _ in 0..bits.take(8)? {
                swaps.push((bits.take(8)? as usize, bits.take(8)? as usize));
            }
        }
        let table = if flags & 0x40 != 0 { bits.take(3)? as usize } else { 8 };
        let code = match flags & 0x80 {
            0 => Code::new(tables::BLOCK_CODES[7]),
            _ => Code::read(bits, &tables::BLOCK_CODES)?,
        };
        let checksum = if bits.flag()? { Some(bits.take(16)? as u16) } else { None };
        let level = bits.take(5)? as i32;
        bits.align();
        if flags & 0x20 != 0 {
            return Err(bits.error("a longer header of a band is not supported"));
        }
        let table = &tables::RUN_VALUES[table];
        let mut numbers: [usize; 256] = std::array::from_fn(|i| i);
        swaps.iter().for_each(|&(a, b)| numbers.swap(a, b));
        let now = |wanted: u8| {
            let at = numbers.iter().position(|&n| n == wanted.into());
            at.expect("a swap loses no number") as u32
        };
        let band = Self {
            inherits_motion: flags & 0x02 != 0,
            changes_level: flags & 0x04 != 0,
            inherits_level: flags & 0x08 != 0,
            pairs: numbers.map(|n| table.pairs[n]),
            end: now(table.end),
            escape: now(table.escape),
            code,
            level,
            checksum,
        };
        Ok(Some((band, size)))
    }
}

/// Decodes one plane and gives the number of bytes that it takes. `macroblocks` are those of the brightness, from
/// which the colours may inherit.
fn decode_band(
    bits: &mut Bits,
    header: &Header,
    plane: &mut Plane,
    old: Option<&Plane>,
    luma: bool,
    macroblocks: &mut Vec<Macroblock>,
) -> Result<usize> {
    let begin = bits.byte();
    let count = if luma {
        (plane.width / LUMA_MACROBLOCK) * (plane.rows / LUMA_MACROBLOCK)
    } else {
        macroblocks.len()
    };
    let still = || vec![Macroblock { moved: true, ..Default::default() }; count];
    let band = Band::read(bits)?;
    // The tile: the first bit says that nothing changes.
    let tile_empty = band.is_some() && bits.flag()?;
    let (band, size) = match band {
        Some((band, size)) if !tile_empty => (band, size),
        band => {
            let old = old.ok_or_else(|| Error::new(begin, "a key picture with an empty band"))?;
            let mut own = still();
            if !luma && band.as_ref().is_some_and(|(band, _)| band.inherits_motion) {
                own.iter_mut().zip(&*macroblocks).for_each(|(own, luma)| own.motion = luma.motion);
            }
            if luma {
                *macroblocks = own.clone();
            }
            predict(plane, old, &own, luma, begin)?;
            let size = band.map_or(1, |(_, size)| size);
            return Ok(size);
        }
    };
    if bits.flag()? && bits.take(8)? == 255 {
        bits.take(24)?; // the size of the tile, which is all of the band
    }
    bits.align();
    let own = read_macroblocks(bits, header, &band, count, luma, macroblocks)?;
    bits.align();
    if let Some(old) = old {
        predict(plane, old, &own, luma, begin)?;
    }
    if luma {
        macroblocks.clone_from(&own);
    }
    if luma {
        let shape = Shape {
            per_side: 2,
            scan: &tables::SCAN_8,
            whole: tables::steps(&tables::BASE_8_OWN, &tables::SCALE_8_OWN),
            added: tables::steps(&tables::BASE_8, &tables::SCALE_8),
            line: slant8,
        };
        shape.add_blocks(bits, &band, plane, &own)?;
    } else {
        let shape = Shape {
            per_side: 1,
            scan: &tables::SCAN_4,
            whole: tables::steps(&tables::BASE_4_OWN, &tables::SCALE_4_OWN),
            added: tables::steps(&tables::BASE_4, &tables::SCALE_4),
            line: slant4,
        };
        shape.add_blocks(bits, &band, plane, &own)?;
    }
    match band.checksum {
        Some(wanted) if wanted != plane.checksum() => {
            Err(Error::new(begin, "the plane does not match its checksum"))
        }
        _ => Ok(size),
    }
}

fn read_macroblocks(
    bits: &mut Bits,
    header: &Header,
    band: &Band,
    count: usize,
    luma: bool,
    from: &[Macroblock],
) -> Result<Vec<Macroblock>> {
    let key = header.kind == Kind::Key;
    if luma && (band.inherits_motion || band.inherits_level) {
        return Err(bits.error("the first band has nothing to inherit from"));
    }
    let mut motion = (0, 0);
    let mut all = Vec::with_capacity(count);
    // The macroblock at the same place in the first band, if there is one before this.
    let nothing = vec![Macroblock::default(); if luma { count } else { 0 }];
    for &first in if luma { &nothing } else { from } {
        let mut m = Macroblock { moved: !key, ..Default::default() };
        if bits.flag()? {
            if key {
                return Err(bits.error("an empty macroblock in a key picture"));
            }
            if band.inherits_level {
                m.level_change = first.level_change;
            } else if band.changes_level && header.empty_change_level {
                m.level_change = signed(header.macroblocks.next(bits)?);
            }
            if band.inherits_motion {
                m.motion = first.motion;
            }
            all.push(m);
            continue;
        }
        if band.inherits_motion {
            m.moved = first.moved;
        } else if !key {
            m.moved = bits.flag()?;
        }
        m.coded = bits.take(if luma { 4 } else { 1 })?;
        if band.inherits_level {
            m.level_change = first.level_change;
        } else if band.changes_level && (m.coded != 0 || header.empty_change_level) {
            m.level_change = signed(header.macroblocks.next(bits)?);
        }
        if m.moved {
            if band.inherits_motion {
                m.motion = first.motion;
            } else {
                motion.1 += signed(header.macroblocks.next(bits)?);
                motion.0 += signed(header.macroblocks.next(bits)?);
                m.motion = motion;
            }
        }
        all.push(m);
    }
    Ok(all)
}

/// Fills the moved macroblocks from the old picture.
fn predict(
    plane: &mut Plane,
    old: &Plane,
    all: &[Macroblock],
    luma: bool,
    at: usize,
) -> Result<()> {
    let size = if luma { LUMA_MACROBLOCK } else { CHROMA_MACROBLOCK };
    let across = plane.width / size;
    for (i, m) in all.iter().enumerate().filter(|(_, m)| m.moved) {
        let (x, y) = m.motion;
        let motion = if luma { (x, y) } else { (quarter(x), quarter(y)) };
        if !plane.copy(old, i % across * size, i / across * size, size, motion) {
            return Err(Error::new(at, "a macroblock comes from outside the picture"));
        }
    }
    Ok(())
}

/// How the blocks of a plane are made, `N` pixels wide.
struct Shape<const N: usize, const PLACES: usize> {
    /// Blocks side by side in a macroblock.
    per_side: usize,
    scan: &'static [u8; PLACES],
    /// Steps by place and level, for blocks that stand for themselves and for those that add to the old picture.
    whole: [[i32; tables::LEVELS]; PLACES],
    added: [[i32; tables::LEVELS]; PLACES],
    line: fn([i32; N]) -> [i32; N],
}

impl<const N: usize, const PLACES: usize> Shape<N, PLACES> {
    fn add_blocks(
        &self,
        bits: &mut Bits,
        band: &Band,
        plane: &mut Plane,
        all: &[Macroblock],
    ) -> Result<()> {
        let per_side = self.per_side;
        let across = plane.width / (N * per_side);
        // The first number of a block that stands for itself continues that of the last such block.
        let mut mean = 0;
        for (i, m) in all.iter().enumerate() {
            for part in 0..per_side * per_side {
                let mut block = [0; PLACES];
                if m.coded >> part & 1 != 0 {
                    let steps = if m.moved { &self.added } else { &self.whole };
                    let level = usize::try_from(band.level + m.level_change).ok();
                    let level = level.filter(|level| *level < tables::LEVELS);
                    let level = level.ok_or_else(|| bits.error("a quantizer level that no known video has"))?;
                    self.read_block(bits, band, &mut block, steps, level)?;
                } else if m.moved {
                    continue;
                }
                if !m.moved {
                    mean += block[0];
                    if mean.abs() > 1 << 14 {
                        return Err(bits.error("an impossible brightness"));
                    }
                    block[0] = mean;
                }
                transform(&mut block, self.line);
                let x = (i % across * per_side + part % per_side) * N;
                let y = (i / across * per_side + part / per_side) * N;
                plane.put(x, y, N, &block, m.moved);
            }
        }
        Ok(())
    }

    /// Reads the numbers of one block to their places.
    fn read_block(
        &self,
        bits: &mut Bits,
        band: &Band,
        block: &mut [i32; PLACES],
        steps: &[[i32; tables::LEVELS]; PLACES],
        level: usize,
    ) -> Result<()> {
        let mut place = 0;
        loop {
            let number = band.code.next(bits)?;
            if number == band.end {
                return Ok(());
            }
            let (run, value) = if number == band.escape {
                let run = band.code.next(bits)? as usize;
                let (low, high) = (band.code.next(bits)?, band.code.next(bits)?);
                (run, signed(low | high << 6))
            } else {
                let pair = band.pairs.get(number as usize).filter(|pair| pair.1 != 0);
                let &(run, value) = pair.ok_or_else(|| bits.error("a number without a meaning"))?;
                (run.into(), value.into())
            };
            place += run;
            if place >= PLACES || value.abs() > 1 << 12 {
                return Err(bits.error("a block has too many or impossible numbers"));
            }
            block[usize::from(self.scan[place])] = restore(value, steps[place][level]);
            place += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes bits, the lowest first.
    #[derive(Default)]
    struct Pen {
        bits: Vec<bool>,
    }

    impl Pen {
        fn put(&mut self, count: u32, n: u32) -> &mut Self {
            self.bits.extend((0..count).map(|i| n >> i & 1 != 0));
            self
        }

        fn align(&mut self) -> &mut Self {
            self.bits.resize(self.bits.len().next_multiple_of(8), false);
            self
        }

        fn bytes(&self) -> Vec<u8> {
            let byte = |b: &[bool]| b.iter().rev().fold(0, |n, &bit| n << 1 | u8::from(bit));
            self.bits.chunks(8).map(byte).collect()
        }

        /// A number in the code with one row of eight bits, which come the highest first.
        fn number(&mut self, n: u8) -> &mut Self {
            self.put(8, n.reverse_bits().into())
        }

        /// A band with run-value table 5, whose end is 2; numbers 0 and 1 are the values 1 and -1.
        fn band(&mut self, flags: u32, sum: u16, content: &Pen) -> &mut Self {
            let mut head = Pen::default();
            head.put(3, 5).put(3, 7).put(4, 1).put(4, 8).put(1, 1).put(16, sum.into()).put(5, 0);
            let size = 4 + (head.bits.len().div_ceil(8) + content.bits.len().div_ceil(8)) as u32;
            self.put(8, 0xc0 | flags).put(24, size);
            self.bits.extend(&head.bits);
            self.align().bits.extend(&content.bits);
            self.align()
        }
    }

    fn picture(kind: u32, planes: [(u32, i32, Pen); 3]) -> Vec<u8> {
        let mut pen = Pen::default();
        pen.put(5, 31).put(3, kind).put(8, 0);
        if kind == 0 {
            pen.put(8, 0x81).put(16, 0).put(3, 0).put(4, 15).put(13, 16).put(13, 16);
            pen.put(6, 1).put(6, 7).align().put(23, 0).put(1, 0).align();
        }
        pen.put(8, 0xc0).put(3, 7).put(4, 1).put(4, 8).put(3, 0).align();
        for (flags, sum, content) in &planes {
            pen.band(*flags, *sum as u16, content);
        }
        pen.bytes()
    }

    /// One macroblock with a slope in its first block, on a plain ground that is one step brighter.
    fn key_with(luma_sum: i32) -> Vec<u8> {
        let mut luma = Pen::default();
        // Not empty, no size; coded: the first block.
        luma.put(1, 0).put(1, 0).align().put(1, 0).put(4, 1).align();
        luma.number(0).number(0).number(2);
        let plain = |pen: &mut Pen| {
            pen.put(2, 0).align().put(1, 0).put(1, 0).align();
        };
        let (mut v, mut u) = (Pen::default(), Pen::default());
        plain(&mut v);
        plain(&mut u);
        // The slope is 2 2 1 1 1 1 0 0 in every row.
        picture(0, [(0, luma_sum, luma), (2, 0, v), (2, 0, u)])
    }

    const SUM: i32 = 8 * 8 + 3 * 64;

    fn key() -> Vec<u8> {
        key_with(SUM)
    }

    /// All of it taken from the picture before.
    fn moved() -> Vec<u8> {
        let mut luma = Pen::default();
        luma.put(1, 0).put(1, 0).align().put(1, 0).put(1, 1).put(4, 0);
        luma.number(0).number(0);
        let still = |pen: &mut Pen| {
            pen.put(1, 1).align();
        };
        let (mut v, mut u) = (Pen::default(), Pen::default());
        still(&mut v);
        still(&mut u);
        picture(1, [(0, SUM, luma), (2, 0, v), (2, 0, u)])
    }

    #[test]
    fn a_key_picture_and_one_that_copies_it() {
        let mut decoder = Decoder::new(16, 16).unwrap();
        assert_eq!(decoder.picture(), None);
        assert!(decoder.next(&moved()).is_err(), "nothing to build on");
        decoder.next(&key()).unwrap();
        let first = decoder.picture().unwrap();
        assert_eq!(
            first.y[..16],
            [130, 130, 129, 129, 129, 129, 128, 128, 129, 129, 129, 129, 129, 129, 129, 129]
        );
        assert_eq!((first.u.len(), first.v[0], first.y[255]), (16, 128, 129));
        decoder.next(&moved()).unwrap();
        assert_eq!(decoder.picture().unwrap(), first);
        decoder.next(&[]).unwrap();
        decoder.next(&[0x9f, 0]).unwrap();
        assert_eq!(decoder.picture().unwrap(), first);
    }

    #[test]
    fn cut_or_altered_pictures_never_stop_the_program() {
        for good in [key(), moved()] {
            let mut start = Decoder::new(16, 16).unwrap();
            start.next(&key()).unwrap();
            for len in 1..good.len() {
                assert!(start.clone().next(&good[..len]).is_err(), "cut to {len}");
            }
            for bit in 0..good.len() * 8 {
                let mut bad = good.clone();
                bad[bit / 8] ^= 1 << (bit % 8);
                let mut decoder = start.clone();
                if decoder.next(&bad).is_err() {
                    assert_eq!(decoder.picture(), start.picture());
                }
            }
        }
    }

    #[test]
    fn a_wrong_checksum_is_an_error() {
        let error = Decoder::new(16, 16).unwrap().next(&key_with(SUM + 1)).unwrap_err();
        assert!(error.what.contains("checksum"), "{error}");
    }

    #[test]
    fn slants_are_straight_lines() {
        assert_eq!(slant4([8, 0, 0, 0]), [8; 4]);
        let line = slant8([0, 64, 0, 0, 0, 0, 0, 0]);
        assert!(line.windows(2).all(|w| w[0] > w[1]) && line[0] == -line[7]);
    }

    #[test]
    fn steps_restore_to_the_middle() {
        assert_eq!([1, 2, 3, 4, 5].map(|step| restore(1, step)), [1, 3, 3, 6, 6]);
        assert_eq!([1, 2, 3, 4, 5].map(|step| restore(-2, step)), [-2, -5, -6, -10, -11]);
    }
}
