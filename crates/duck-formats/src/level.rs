//! Puts the shared blocks and the blocks of one level together into an [`Image`].
//!
//! A stored block keeps the address it had when its file was saved. Most levels were saved with the
//! shared blocks at the same places as in the shared file; for the others, the pointers into the
//! shared blocks are moved. [`Moves`] does the same for the level's smaller files.
//!
//! Every pointer must lead into the block that its table names. Some lead into blocks that no file
//! contains: the game fills them while it runs. These blocks are listed in [`Level::missing`] and
//! have no region in the image.

use crate::bytes::{Error, Result};
use crate::pointers::{BlockId, PointerTable};
use crate::snapshot::{Room, Snapshot};
use osp_image::{Image, Region, RegionKind};

/// The checksums of an image and of its table in the one level that was published with a pair that
/// does not match. All its pointers are right, and the original game loads it as well.
const PUBLISHED_MISMATCH: (u32, u32) = (0xB071_12F4, 0x9ADA_918C);

/// An image file and its pointer table.
#[derive(Debug, Clone, Copy)]
pub struct Source<'a> {
    pub snapshot: &'a Snapshot,
    pub pointers: &'a PointerTable,
}

/// Translates the addresses of one saved file into those of the finished image.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Moves {
    /// The place in the file and the address of the same block in the image.
    blocks: Vec<(Room, u32)>,
}

impl Moves {
    /// The new address, or `None` when the old one is not in the block.
    pub fn apply(&self, block: BlockId, address: u32) -> Option<u32> {
        let (room, base) = self.blocks.iter().find(|(room, _)| room.block == block)?;
        room.contains(address).then(|| base.wrapping_add(address - room.base))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Level {
    pub image: Image,
    /// Places of the stored blocks; a room is larger than its content.
    pub rooms: Vec<Room>,
    /// Places of the blocks that are pointed to but not stored in the files.
    pub missing: Vec<Room>,
    /// For the smaller files of the shared data and of the level.
    pub shared_moves: Moves,
    pub level_moves: Moves,
}

impl Level {
    /// The shared data, with a level or alone.
    pub fn build(shared: Source, level: Option<Source>) -> Result<Self> {
        let sources = || [Some(shared), level].into_iter().flatten();
        let mut image = Image::new();
        let mut rooms: Vec<Room> = Vec::new();
        for (source, part) in sources().zip(["shared", "level"]) {
            let sums = (source.snapshot.checksum, source.pointers.image_checksum);
            if sums.0 != sums.1 && sums != PUBLISHED_MISMATCH {
                return Err(fail("the level image does not match the checksum of its table"));
            }
            for block in &source.snapshot.blocks {
                let name = format!("{part} {}", block.room.block);
                if rooms.iter().any(|r| r.block == block.room.block) {
                    return Err(fail(format!("block {name} is already in the shared data")));
                }
                rooms.push(block.room);
                image
                    .add_region(Region {
                        base: block.room.base,
                        kind: RegionKind::LevelBlock,
                        name,
                        bytes: block.bytes.clone(),
                    })
                    .map_err(|e| fail(e.to_string()))?;
            }
        }
        let last = level.unwrap_or(shared).snapshot;
        let is_stored = |id: BlockId| rooms.iter().any(|r| r.block == id);
        let missing: Vec<Room> =
            last.rooms.iter().filter(|r| !is_stored(r.block)).copied().collect();

        let moves = |snapshot: &Snapshot| {
            let places = rooms.iter().chain(&missing);
            let blocks = places.filter_map(|r| Some((*snapshot.room(r.block)?, r.base))).collect();
            Moves { blocks }
        };
        let shared_moves = moves(shared.snapshot);
        let level_moves = level.map(|l| moves(l.snapshot)).unwrap_or_default();

        let mut slots = Vec::new();
        for (source, moves) in sources().zip([&shared_moves, &level_moves]) {
            for part in &source.pointers.parts {
                if source.snapshot.blocks.iter().all(|b| b.room.block != part.block) {
                    return Err(fail(format!("block {} is missing", part.block)));
                }
                for slot in &part.slots {
                    let at = slot.address;
                    let moved = moves
                        .apply(part.block, at)
                        .and_then(|_| image.read(at).ok())
                        .and_then(|old| moves.apply(slot.target, u32::from_le_bytes(old)));
                    let Some(moved) = moved else {
                        return Err(fail(format!(
                            "the pointer at {at:#x} does not lead from block {} to block {}",
                            part.block, slot.target
                        )));
                    };
                    image.write(at, moved.to_le_bytes()).map_err(|e| fail(e.to_string()))?;
                    slots.push(at);
                }
            }
        }
        let count = slots.len();
        image.set_relocs(slots);
        if image.relocs().map_or(0, <[u32]>::len) != count {
            return Err(fail("a pointer is listed twice"));
        }
        Ok(Self { image, rooms, missing, shared_moves, level_moves })
    }
}

fn fail(what: impl Into<String>) -> Error {
    Error::new(0, what)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pointers::tests::{id, slot};
    use crate::pointers::{Part, Slot};
    use crate::snapshot::tests::{room, write};

    fn words(v: &[u32]) -> Vec<u8> {
        v.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    fn table(snapshot: &Snapshot, block: BlockId, slots: Vec<Slot>) -> PointerTable {
        PointerTable { image_checksum: snapshot.checksum, parts: vec![Part { block, slots }] }
    }

    /// The shared block 4.0 points into itself; the level's 4.1 into 4.0 and into 10.0, which is
    /// not stored.
    fn build(shared_word: u32, level_words: [u32; 2]) -> Result<Level> {
        build_moved(0x1000, shared_word, level_words)
    }

    /// The same, with the block 4.0 at `saved_at` when the level was saved.
    fn build_moved(saved_at: u32, shared_word: u32, [x, y]: [u32; 2]) -> Result<Level> {
        let (a, b, c) = (id(4, 0), id(4, 1), id(10, 0));
        let shared = [(room(a, 0x1000, 12), &words(&[shared_word, 1, 2])[..])];
        let shared = Snapshot::parse(&write(&shared)).unwrap();
        let level = [
            (room(c, 0x9000, 0), &[][..]),
            (room(a, saved_at, 12), &[][..]),
            (room(b, 0x4000, 12), &words(&[x, y, 3])[..]),
        ];
        let level = Snapshot::parse(&write(&level)).unwrap();
        let shared_table = table(&shared, a, vec![slot(0x1000, a)]);
        let level_table = table(&level, b, vec![slot(0x4000, a), slot(0x4004, c)]);
        Level::build(
            Source { snapshot: &shared, pointers: &shared_table },
            Some(Source { snapshot: &level, pointers: &level_table }),
        )
    }

    #[test]
    fn a_level_becomes_an_image() {
        let level = build(0x1004, [0x1000, 0x9010]).unwrap();
        assert_eq!(level.image.relocs(), Some(&[0x1000, 0x4000, 0x4004][..]));
        assert_eq!(level.image.read(0x4000), Ok(0x1000u32.to_le_bytes()));
        assert_eq!(level.image.region_at(0x4000).unwrap().name, "level 4.1");
        assert_eq!(level.missing.len(), 1);
        assert_eq!(level.missing[0].block, id(10, 0));
        assert!(level.image.region_at(0x9010).is_none());
    }

    #[test]
    fn pointers_follow_a_moved_block() {
        let level = build_moved(0x6000, 0x1004, [0x6008, 0x9010]).unwrap();
        assert_eq!(level.image.read(0x4000), Ok(0x1008u32.to_le_bytes()));
        assert_eq!(level.image.read(0x1000), Ok(0x1004u32.to_le_bytes()));
        assert_eq!(level.level_moves.apply(id(4, 0), 0x6004), Some(0x1004));
        assert_eq!(level.shared_moves.apply(id(4, 0), 0x6004), None);
    }

    #[test]
    fn pointers_into_the_wrong_block_are_refused() {
        assert!(build(0x4000, [0x1000, 0x9010]).is_err());
        assert!(build(0x1004, [0x1000, 0x1000]).is_err());
        assert!(build(0x1004, [0, 0x9010]).is_err());
    }

    #[test]
    fn a_wrong_checksum_is_refused() {
        let a = id(4, 0);
        let shared = Snapshot::parse(&write(&[(room(a, 0x1000, 12), &[1; 12])])).unwrap();
        let mut pointers = table(&shared, a, vec![]);
        assert!(Level::build(Source { snapshot: &shared, pointers: &pointers }, None).is_ok());
        pointers.image_checksum ^= 1;
        assert!(Level::build(Source { snapshot: &shared, pointers: &pointers }, None).is_err());
    }
}
