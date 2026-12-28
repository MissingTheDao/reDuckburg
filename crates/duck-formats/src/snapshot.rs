//! `.sna`: the memory blocks of a level (or of the data that all levels share), as they were in the
//! memory of the tool that saved them.
//!
//! The file is scrambled (see [`crate::scramble::open_file`]). It is a row of blocks: block name
//! (1 + 1), group (1), base address (4) and, unless that is -1, last address of the room (4),
//! first free address (4), last used address (4), number of bytes (4), and the bytes.
//!
//! Blocks without bytes come first: they repeat the places of the shared blocks and announce the
//! level's own.

use crate::bytes::{Error, Reader, Result};
use crate::pointers::BlockId;
use crate::scramble::{open_file, xor_of_groups};

const NONE: u32 = u32::MAX;

/// After the last used address the file still holds the 8 bytes with which the allocator marks the
/// free space behind it.
const FREE_MARK: u32 = 8;

/// The place that a block had in memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Room {
    pub block: BlockId,
    pub base: u32,
    /// Last address that belongs to the block.
    pub last: u32,
    /// Where the block's allocator would continue.
    pub first_free: Option<u32>,
    pub last_used: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub room: Room,
    /// The content from the base to the last used address, and the mark of the free space.
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    /// Must be equal to the one in the pointer table of the same level.
    pub checksum: u32,
    /// Places without content, in the order of the file, each block once.
    pub rooms: Vec<Room>,
    pub blocks: Vec<Block>,
}

impl Room {
    pub(crate) fn contains(&self, address: u32) -> bool {
        (self.base..=self.last).contains(&address)
    }
}

impl Snapshot {
    /// The place of a block, stored or only announced.
    pub fn room(&self, block: BlockId) -> Option<&Room> {
        self.blocks.iter().map(|b| &b.room).chain(&self.rooms).find(|r| r.block == block)
    }

    pub fn parse(data: &[u8]) -> Result<Self> {
        // Offsets in errors count from the start of the file.
        Self::read(&open_file(data)?).map_err(|e| Error::new(e.offset + 4, e.what))
    }

    fn read(plain: &[u8]) -> Result<Self> {
        let mut r = Reader::new(plain);
        let mut rooms: Vec<Room> = Vec::new();
        let mut blocks: Vec<Block> = Vec::new();
        while r.remaining() > 0 {
            let at = r.pos();
            let block = BlockId::read(&mut r)?;
            r.u8()?; // group: 1 shared, 2 level, 255 neither; the game does not use it
            let base = r.u32()?;
            if base == NONE {
                continue;
            }
            let (last, first_free) = (r.u32()?, r.u32()?);
            let (last_used, size) = (r.u32()?, r.u32()?);
            let first_free = (first_free != NONE).then_some(first_free);
            let room = Room { block, base, last, first_free, last_used };
            let error = |what: &str| Err(Error::new(at, format!("block {block} {what}")));
            if last <= base || !(base..=last).contains(&last_used) {
                return error("has an impossible place");
            }
            if size == 0 {
                match rooms.iter().find(|r| r.block == block) {
                    Some(known) if *known != room => return error("is in two places"),
                    Some(_) => {}
                    None => rooms.push(room),
                }
                continue;
            }
            if size - 1 != last_used - base + FREE_MARK {
                return error("has the wrong size");
            }
            if blocks.iter().any(|b| b.room.block == block) {
                return error("appears twice");
            }
            if rooms.iter().any(|r| r.block == block && *r != room) {
                return error("is not where it was announced");
            }
            blocks.push(Block { room, bytes: r.take(size as usize)?.to_vec() });
        }
        if blocks.is_empty() {
            return Err(Error::new(0, "there are no blocks"));
        }
        rooms.retain(|r| blocks.iter().all(|b| b.room.block != r.block));
        Ok(Self { checksum: xor_of_groups(plain), rooms, blocks })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::pointers::tests::id;
    use crate::scramble::Scramble;

    pub fn room(block: BlockId, base: u32, size: u32) -> Room {
        let last_used = base + size.max(9) - 9;
        Room { block, base, last: base + 0xFFF, first_free: Some(last_used + 1), last_used }
    }

    pub fn write(entries: &[(Room, &[u8])]) -> Vec<u8> {
        let mut b = Vec::new();
        for (room, bytes) in entries {
            b.extend([room.block.owner, room.block.number, 1]);
            let first_free = room.first_free.unwrap_or(NONE);
            for v in [room.base, room.last, first_free, room.last_used, bytes.len() as u32] {
                b.extend(v.to_le_bytes());
            }
            b.extend(*bytes);
        }
        Scramble::new(99).apply(&mut b);
        [99u32.to_le_bytes().to_vec(), b].concat()
    }

    #[test]
    fn reads_rooms_and_blocks() {
        let (a, b) = (room(id(10, 0), 0x9000, 0), room(id(4, 0), 0x1000, 12));
        let s = Snapshot::parse(&write(&[(a, &[]), (b, &[]), (b, b"hello...mark")])).unwrap();
        assert_eq!(s.rooms, [a]);
        assert_eq!(s.blocks, [Block { room: b, bytes: b"hello...mark".to_vec() }]);
    }

    #[test]
    fn cut_or_contradicting_files_are_refused() {
        let a = room(id(4, 0), 0x1000, 12);
        let data = write(&[(a, b"hello...mark")]);
        assert!(Snapshot::parse(&data).is_ok());
        for length in 0..data.len() {
            assert!(Snapshot::parse(&data[..length]).is_err(), "cut to {length}");
        }
        let moved = room(id(4, 0), 0x2000, 12);
        assert!(Snapshot::parse(&write(&[(moved, &[]), (a, b"hello...mark")])).is_err());
        assert!(Snapshot::parse(&write(&[(a, b"hello...mark"), (a, b"hello...mark")])).is_err());
        assert!(Snapshot::parse(&write(&[(a, b"hello...mar")])).is_err());
    }
}
