//! Pointer tables: which 4-byte slots of a level's data hold an address, and into which block.
//!
//! Layout: number of parts (1), checksum of the image the table belongs to (4, zero where it does
//! not apply), then per part: block (1 + 1), number of slots (4), and per slot: number (4), target
//! block (1 + 1), two bytes without meaning.
//!
//! In the table of an image the number is the address of the slot. In the tables of the other files
//! it is the address stored in the slot, in the order in which the slots follow in the file.

use crate::bytes::{Error, Reader, Result};
use std::fmt;

/// Names a block of level memory: the part of the game that owns it, and its number there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlockId {
    pub owner: u8,
    pub number: u8,
}

impl BlockId {
    pub(crate) fn read(r: &mut Reader) -> Result<Self> {
        Ok(Self { owner: r.u8()?, number: r.u8()? })
    }
}

impl fmt::Display for BlockId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.owner, self.number)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    /// Address of the slot or address in the slot, see the module's description.
    pub address: u32,
    pub target: BlockId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub block: BlockId,
    pub slots: Vec<Slot>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PointerTable {
    pub image_checksum: u32,
    pub parts: Vec<Part>,
}

impl PointerTable {
    /// Reads a table that fills the whole file.
    pub fn parse(data: &[u8]) -> Result<Self> {
        let mut r = Reader::new(data);
        let table = Self::read(&mut r)?;
        r.finish()?;
        Ok(table)
    }

    pub(crate) fn read(r: &mut Reader) -> Result<Self> {
        let count = r.u8()?;
        let image_checksum = r.u32()?;
        let mut parts: Vec<Part> = Vec::new();
        for _ in 0..count {
            let at = r.pos();
            let block = BlockId::read(r)?;
            if parts.iter().any(|p| p.block == block) {
                return Err(Error::new(at, format!("block {block} appears twice")));
            }
            let slots = r.u32()?;
            let slots = (0..slots)
                .map(|_| {
                    let slot = Slot { address: r.u32()?, target: BlockId::read(r)? };
                    r.take(2)?;
                    Ok(slot)
                })
                .collect::<Result<_>>()?;
            parts.push(Part { block, slots });
        }
        Ok(Self { image_checksum, parts })
    }

    /// The slots of a table that has exactly one part, as those of the smaller files have.
    pub fn single(&self) -> Result<&[Slot]> {
        match &self.parts[..] {
            [part] => Ok(&part.slots),
            parts => Err(Error::new(0, format!("{} parts where one is expected", parts.len()))),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn write(table: &PointerTable) -> Vec<u8> {
        let mut b = vec![table.parts.len() as u8];
        b.extend(table.image_checksum.to_le_bytes());
        for part in &table.parts {
            b.extend([part.block.owner, part.block.number]);
            b.extend((part.slots.len() as u32).to_le_bytes());
            for slot in &part.slots {
                b.extend(slot.address.to_le_bytes());
                b.extend([slot.target.owner, slot.target.number, 0xAA, 0x55]);
            }
        }
        b
    }

    pub fn id(owner: u8, number: u8) -> BlockId {
        BlockId { owner, number }
    }

    pub fn slot(address: u32, target: BlockId) -> Slot {
        Slot { address, target }
    }

    #[test]
    fn reads_what_was_written_and_nothing_less() {
        let table = PointerTable {
            image_checksum: 0x1234_5678,
            parts: vec![
                Part { block: id(4, 0), slots: vec![slot(0x1000, id(5, 1)), slot(4, id(4, 0))] },
                Part { block: id(5, 1), slots: vec![] },
            ],
        };
        let mut data = write(&table);
        assert_eq!(PointerTable::parse(&data).unwrap(), table);
        for length in 0..data.len() {
            assert!(PointerTable::parse(&data[..length]).is_err(), "cut to {length}");
        }
        data.push(0);
        assert!(PointerTable::parse(&data).is_err());
    }

    #[test]
    fn a_block_may_appear_only_once() {
        let part = Part { block: id(4, 0), slots: vec![] };
        let table = PointerTable { image_checksum: 0, parts: vec![part.clone(), part] };
        assert!(PointerTable::parse(&write(&table)).is_err());
    }
}
