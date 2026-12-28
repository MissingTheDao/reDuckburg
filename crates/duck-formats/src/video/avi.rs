//! `.avi`: a list of pictures, all in one stream.

use crate::bytes::{Error, Reader, Result};
use std::ops::Range;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Avi {
    pub width: u32,
    pub height: u32,
    /// Four letters that name the way the pictures are packed.
    pub codec: [u8; 4],
    /// Pictures per second as a fraction.
    pub rate: (u32, u32),
    /// Where each picture lies in the file. An empty one repeats the picture before.
    pub frames: Vec<Range<usize>>,
}

/// A named piece of the file and where its content begins.
struct Chunk<'a> {
    name: [u8; 4],
    start: usize,
    data: &'a [u8],
}

fn chunk<'a>(r: &mut Reader<'a>, base: usize) -> Result<Chunk<'a>> {
    let name = r.array()?;
    let size = r.u32()? as usize;
    let start = base + r.pos();
    let data = r.take(size)?;
    if size % 2 == 1 && r.remaining() > 0 {
        r.u8()?;
    }
    Ok(Chunk { name, start, data })
}

/// The content of a list with this name.
fn list<'a>(chunk: &Chunk<'a>, outer: &[u8; 4], name: &[u8; 4]) -> Result<(Reader<'a>, usize)> {
    let mut r = Reader::new(chunk.data);
    if &chunk.name != outer || &r.array::<4>()? != name {
        let name = String::from_utf8_lossy(name).into_owned();
        return Err(Error::new(chunk.start, format!("the list {name} is missing")));
    }
    Ok((r, chunk.start))
}

fn named<'a>(r: &mut Reader<'a>, base: usize, name: &[u8; 4]) -> Result<Chunk<'a>> {
    let c = chunk(r, base)?;
    if &c.name != name {
        let name = String::from_utf8_lossy(name).into_owned();
        return Err(Error::new(c.start, format!("{name} is missing")));
    }
    Ok(c)
}

impl Avi {
    pub fn parse(file: &[u8]) -> Result<Self> {
        let mut outside = Reader::new(file);
        let riff = chunk(&mut outside, 0)?;
        let (mut r, base) = list(&riff, b"RIFF", b"AVI ")?;

        let (mut head, at) = list(&chunk(&mut r, base)?, b"LIST", b"hdrl")?;
        let main = named(&mut head, at, b"avih")?;
        let mut m = Reader::new(main.data);
        m.take(16)?;
        let (count, _, streams) = (m.u32()?, m.u32()?, m.u32()?);
        m.u32()?;
        let (width, height) = (m.u32()?, m.u32()?);
        if streams != 1 {
            return Err(Error::new(main.start + 24, format!("{streams} streams instead of one")));
        }

        let (mut stream, at) = list(&chunk(&mut head, at)?, b"LIST", b"strl")?;
        let about = named(&mut stream, at, b"strh")?;
        let mut s = Reader::new(about.data);
        let (kind, codec) = (s.array::<4>()?, s.array()?);
        s.take(12)?;
        let rate = (s.u32()?, s.u32()?);
        if &kind != b"vids" || rate.0 == 0 || rate.1 == 0 {
            return Err(Error::new(about.start, "the stream has no pictures or no speed"));
        }
        let format = named(&mut stream, at, b"strf")?;
        let mut f = Reader::new(format.data);
        f.u32()?;
        if (f.u32()?, f.u32()?) != (width, height) {
            return Err(Error::new(format.start, "two different picture sizes"));
        }

        let mut frames = Vec::new();
        let mut movie = chunk(&mut r, base)?;
        if &movie.name == b"JUNK" {
            movie = chunk(&mut r, base)?;
        }
        let (mut pictures, at) = list(&movie, b"LIST", b"movi")?;
        while pictures.remaining() > 0 {
            let c = chunk(&mut pictures, at)?;
            if !matches!(&c.name, b"00db" | b"00dc") {
                return Err(Error::new(c.start, "a piece that is not a picture"));
            }
            frames.push(c.start..c.start + c.data.len());
        }
        if frames.len() != count as usize {
            let found = frames.len();
            return Err(Error::new(main.start + 16, format!("{found} pictures, not {count}")));
        }
        // The index repeats what the list says.
        let index = named(&mut r, base, b"idx1")?;
        if index.data.len() != 16 * frames.len() {
            return Err(Error::new(index.start, "the index does not fit the pictures"));
        }
        Ok(Self { width, height, codec, rate: (rate.1, rate.0), frames })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(name: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut b = name.to_vec();
        b.extend((data.len() as u32).to_le_bytes());
        b.extend(data);
        b.resize(b.len().next_multiple_of(2), 0);
        b
    }

    /// A file with these pictures, 20 a second.
    fn file(size: (u32, u32), pictures: &[&[u8]]) -> Vec<u8> {
        let words = |v: &[u32]| v.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>();
        let n = pictures.len() as u32;
        let main = piece(b"avih", &words(&[0, 0, 0, 0, n, 0, 1, 0, size.0, size.1, 0, 0, 0, 0]));
        let about = [b"vidsIV50".to_vec(), words(&[0, 0, 0, 5, 100, 0, n, 0, 0, 0, 0, 0])].concat();
        let format = piece(b"strf", &words(&[40, size.0, size.1, 0, 0, 0, 0, 0, 0, 0]));
        let stream = [b"strl".to_vec(), piece(b"strh", &about), format].concat();
        let head = [b"hdrl".to_vec(), main, piece(b"LIST", &stream)].concat();
        let mut movie = b"movi".to_vec();
        pictures.iter().for_each(|p| movie.extend(piece(b"00dc", p)));
        let index = piece(b"idx1", &vec![0; 16 * pictures.len()]);
        let lists = [piece(b"LIST", &head), piece(b"JUNK", &[0; 3]), piece(b"LIST", &movie)];
        piece(b"RIFF", &[b"AVI ".to_vec(), lists.concat(), index].concat())
    }

    #[test]
    fn finds_the_pictures() {
        let file = file((64, 48), &[b"one", b"", b"four"]);
        let avi = Avi::parse(&file).unwrap();
        assert_eq!((avi.width, avi.height, avi.rate), (64, 48, (100, 5)));
        assert_eq!(&avi.codec, b"IV50");
        let found: Vec<_> = avi.frames.iter().map(|f| &file[f.clone()]).collect();
        assert_eq!(found, [&b"one"[..], b"", b"four"]);
    }

    #[test]
    fn a_cut_file_is_refused() {
        let file = file((64, 48), &[b"one", b"four"]);
        for len in 0..file.len() {
            assert!(Avi::parse(&file[..len]).is_err(), "cut to {len}");
        }
    }
}
