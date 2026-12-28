//! The three small files that come with every level image: the engine's variables (`.gpt`), the
//! list of textures (`.ptx`) and the sound events (`.snd`).
//!
//! In the first two only a part of the numbers are pointers: a number is one when it is equal to the
//! next unused entry of the file's pointer table. All pointers are given out as addresses of the
//! finished [`Level`](crate::level::Level) image.

use crate::bytes::{Error, Reader, Result};
use crate::level::Moves;
use crate::pointers::{BlockId, PointerTable, Slot};

/// A value that may be a pointer; then the block it leads into is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Value {
    pub bits: u32,
    pub target: Option<BlockId>,
}

/// The pointers of a file that were not met yet.
#[derive(Debug, Clone)]
struct Pending<'a> {
    slots: &'a [Slot],
    moves: &'a Moves,
}

impl Pending<'_> {
    fn next(&mut self, r: &mut Reader) -> Result<Value> {
        let at = r.pos();
        let bits = r.u32()?;
        match self.slots.split_first() {
            Some((slot, rest)) if slot.address == bits => {
                self.slots = rest;
                Ok(Value { bits: moved(self.moves, slot, at)?, target: Some(slot.target) })
            }
            _ => Ok(Value { bits, target: None }),
        }
    }
}

fn moved(moves: &Moves, slot: &Slot, at: usize) -> Result<u32> {
    moves.apply(slot.target, slot.address).ok_or_else(|| {
        Error::new(at, format!("{:#x} is not in block {}", slot.address, slot.target))
    })
}

/// The engine's variables. What they mean is decided by the order in which the game reads them,
/// so this is a cursor and not a finished structure.
#[derive(Debug, Clone)]
pub struct Globals<'a> {
    reader: Reader<'a>,
    pending: Pending<'a>,
}

impl<'a> Globals<'a> {
    pub fn new(data: &'a [u8], table: &'a PointerTable, moves: &'a Moves) -> Result<Self> {
        if !data.len().is_multiple_of(4) {
            return Err(Error::new(data.len(), "the file ends inside a number"));
        }
        Ok(Self { reader: Reader::new(data), pending: Pending { slots: table.single()?, moves } })
    }

    pub fn position(&self) -> usize {
        self.reader.pos()
    }

    pub fn value(&mut self) -> Result<Value> {
        self.pending.next(&mut self.reader)
    }

    /// A structure of `size` bytes in which any whole number may be a pointer.
    pub fn structure(&mut self, size: usize) -> Result<Vec<Value>> {
        (0..size.div_ceil(4)).map(|_| self.value()).collect()
    }

    /// Plain data without pointers. Its size is rounded up to whole numbers in the file.
    pub fn plain(&mut self, size: usize) -> Result<&'a [u8]> {
        Ok(&self.reader.take(size.next_multiple_of(4))?[..size])
    }

    /// Succeeds when every byte and every entry of the pointer table was used.
    pub fn finish(&self) -> Result<()> {
        self.reader.finish()?;
        match self.pending.slots.len() {
            0 => Ok(()),
            n => Err(self.reader.error(format!("{n} pointers were not found in the file"))),
        }
    }
}

/// The textures of a level.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextureList {
    /// Size of the game's table of textures. The shared textures stand at its end, a level's own
    /// in front of them.
    pub capacity: u32,
    /// Descriptions of the textures, most of them empty in small levels.
    pub textures: Vec<Value>,
    /// One number per texture; the file of a level has one for the whole table.
    pub numbers: Vec<u32>,
    /// The single numbers after each of the two lists.
    pub extra: [u32; 2],
}

impl TextureList {
    pub fn parse(data: &[u8], table: &PointerTable, moves: &Moves) -> Result<Self> {
        let mut pending = Pending { slots: table.single()?, moves };
        let mut r = Reader::new(data);
        let (capacity, count) = (r.u32()?, r.u32()?);
        if count > capacity || capacity > 0x1_0000 {
            return Err(Error::new(4, "impossible number of textures"));
        }
        let textures = (0..count).map(|_| pending.next(&mut r)).collect::<Result<Vec<_>>>()?;
        let first = r.u32()?;
        // The shared file stops after its own numbers, that of a level goes through the table.
        let numbers = if r.remaining() == (count as usize + 1) * 4 { count } else { capacity };
        let numbers = (0..numbers).map(|_| r.u32()).collect::<Result<_>>()?;
        let second = r.u32()?;
        r.finish()?;
        if !pending.slots.is_empty() {
            return Err(Error::new(8, format!("{} textures were not found", pending.slots.len())));
        }
        Ok(Self { capacity, textures, numbers, extra: [first, second] })
    }
}

/// A place in the image that receives the sound event with this number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SoundSlot {
    pub event: u32,
    pub address: u32,
    pub block: BlockId,
}

pub fn sound_slots(data: &[u8], table: &PointerTable, moves: &Moves) -> Result<Vec<SoundSlot>> {
    let slots = table.single()?;
    let mut r = Reader::new(data);
    let result = slots
        .iter()
        .map(|slot| {
            let event = r.u32()?;
            let address = r.u32()?;
            if address != slot.address {
                return Err(r.error("a sound event does not match the pointer table"));
            }
            let address = moved(moves, slot, r.pos())?;
            Ok(SoundSlot { event, address, block: slot.target })
        })
        .collect::<Result<_>>()?;
    r.finish()?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level::{Level, Source};
    use crate::pointers::tests::{id, slot};
    use crate::pointers::Part;
    use crate::snapshot::tests::{room, write};
    use crate::snapshot::Snapshot;

    fn table(addresses: &[u32]) -> PointerTable {
        let slots = addresses.iter().map(|&a| slot(a, id(4, 0))).collect();
        PointerTable { image_checksum: 0, parts: vec![Part { block: id(10, 0), slots }] }
    }

    /// One block that did not move.
    fn moves() -> Moves {
        let block = id(4, 0);
        let snapshot = Snapshot::parse(&write(&[(room(block, 0x10, 12), &[0; 12])])).unwrap();
        let pointers = PointerTable { image_checksum: snapshot.checksum, parts: vec![] };
        let source = Source { snapshot: &snapshot, pointers: &pointers };
        Level::build(source, None).unwrap().shared_moves
    }

    fn words(v: &[u32]) -> Vec<u8> {
        v.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    #[test]
    fn globals_mark_pointers_in_order() {
        let (data, table, moves) =
            (words(&[0x20, 0x10, 7, 0x20, 0x20]), table(&[0x10, 0x20]), moves());
        let mut g = Globals::new(&data, &table, &moves).unwrap();
        assert_eq!(g.value().unwrap().target, None);
        let s = g.structure(6).unwrap();
        assert_eq!((s[0].target, s[1].target), (Some(id(4, 0)), None));
        assert!(g.clone().finish().is_err());
        assert_eq!(g.plain(3).unwrap(), [0x20, 0, 0]);
        assert_eq!(g.value().unwrap().target, Some(id(4, 0)));
        g.finish().unwrap();
        assert!(g.value().is_err());
        assert!(Globals::new(&data[..5], &table, &moves).is_err());
    }

    #[test]
    fn texture_lists_of_both_kinds() {
        let shared = words(&[4, 2, 0x10, 0, 55, 1, 1, 66]);
        let list = TextureList::parse(&shared, &table(&[0x10]), &moves()).unwrap();
        assert_eq!((list.numbers.len(), list.extra), (2, [55, 66]));
        let level = words(&[4, 2, 0x10, 0, 55, 1, 1, 9, 9, 66]);
        let list = TextureList::parse(&level, &table(&[0x10]), &moves()).unwrap();
        assert_eq!((list.numbers.len(), list.textures[1].target), (4, None));
        for length in (0..shared.len()).chain(33..level.len()) {
            assert!(
                TextureList::parse(&level[..length], &table(&[0x10]), &moves()).is_err(),
                "{length}"
            );
        }
        assert!(TextureList::parse(&level, &table(&[0x11]), &moves()).is_err());
    }

    #[test]
    fn sound_slots_must_match_the_table() {
        let data = words(&[5, 0x10, 6, 0x20]);
        let slots = sound_slots(&data, &table(&[0x10, 0x20]), &moves()).unwrap();
        assert_eq!((slots[1].event, slots[1].address), (6, 0x20));
        assert!(sound_slots(&data, &table(&[0x10, 0x24]), &moves()).is_err());
        assert!(sound_slots(&data, &table(&[0x10]), &moves()).is_err());
        assert!(sound_slots(&data[..12], &table(&[0x10, 0x20]), &moves()).is_err());
    }
}
