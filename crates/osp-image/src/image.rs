use std::fmt;

/// What a region of original memory is. The numbers are the dump file's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum RegionKind {
    /// Code and data of the exe or a DLL, headers included.
    Module = 1,
    Heap = 2,
    Stack = 3,
    /// Thread and process blocks of the operating system.
    System = 4,
    /// A block of a level file, placed at an address chosen by the reader.
    LevelBlock = 5,
    Other = 6,
}

impl RegionKind {
    pub fn from_u32(v: u32) -> Option<Self> {
        Some(match v {
            1 => Self::Module,
            2 => Self::Heap,
            3 => Self::Stack,
            4 => Self::System,
            5 => Self::LevelBlock,
            6 => Self::Other,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    pub base: u32,
    pub kind: RegionKind,
    /// Module file name, or the reader's name for a level block. Not unique.
    pub name: String,
    pub bytes: Vec<u8>,
}

impl Region {
    /// One past the last address; u64 because a region may end at 4 GiB.
    pub fn end(&self) -> u64 {
        self.base as u64 + self.bytes.len() as u64
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImageError {
    /// `len` bytes at `at` are not completely inside one region.
    Unmapped { at: u32, len: u32 },
    Overlap { base: u32 },
    Empty { base: u32 },
    /// A region would reach past 4 GiB.
    TooLarge { base: u32 },
}

impl fmt::Display for ImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unmapped { at, len } => write!(f, "{len} bytes at {at:#010x} are not mapped"),
            Self::Overlap { base } => write!(f, "region at {base:#010x} overlaps another"),
            Self::Empty { base } => write!(f, "region at {base:#010x} is empty"),
            Self::TooLarge { base } => write!(f, "region at {base:#010x} passes 4 GiB"),
        }
    }
}

impl std::error::Error for ImageError {}

/// Address ranges with their bytes, plus the known pointer slots.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Image {
    /// Sorted by base, never overlapping.
    regions: Vec<Region>,
    /// Addresses of 4-byte slots known to hold a pointer, sorted, unique.
    /// `None` means unknown (a memory dump), not "there are none".
    relocs: Option<Vec<u32>>,
    /// What was there before each write, while somebody wants to know.
    journal: Option<Vec<(u32, Vec<u8>)>>,
}

impl Image {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_region(&mut self, region: Region) -> Result<(), ImageError> {
        let base = region.base;
        if region.bytes.is_empty() {
            return Err(ImageError::Empty { base });
        }
        if region.end() > 1 << 32 {
            return Err(ImageError::TooLarge { base });
        }
        let i = self.regions.partition_point(|r| r.base < base);
        let hits_previous = i > 0 && self.regions[i - 1].end() > base as u64;
        let hits_next = self.regions.get(i).is_some_and(|r| region.end() > r.base as u64);
        if hits_previous || hits_next {
            return Err(ImageError::Overlap { base });
        }
        self.regions.insert(i, region);
        Ok(())
    }

    pub fn regions(&self) -> &[Region] {
        &self.regions
    }

    pub fn region_at(&self, at: u32) -> Option<&Region> {
        self.index_at(at).map(|i| &self.regions[i])
    }

    /// The values stored in the slots are already absolute addresses in this
    /// image; the list only says where they are.
    pub fn set_relocs(&mut self, mut slots: Vec<u32>) {
        slots.sort_unstable();
        slots.dedup();
        self.relocs = Some(slots);
    }

    pub fn relocs(&self) -> Option<&[u32]> {
        self.relocs.as_deref()
    }

    pub fn bytes(&self, at: u32, len: u32) -> Result<&[u8], ImageError> {
        let (i, range) = self.locate(at, len)?;
        Ok(&self.regions[i].bytes[range])
    }

    pub fn bytes_mut(&mut self, at: u32, len: u32) -> Result<&mut [u8], ImageError> {
        let (i, range) = self.locate(at, len)?;
        let bytes = &mut self.regions[i].bytes[range];
        if let Some(journal) = &mut self.journal {
            journal.push((at, bytes.to_vec()));
        }
        Ok(bytes)
    }

    /// Does `f` and gives the old bytes of everything it wrote, in the order of the writes.
    pub fn with_journal<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> (R, Vec<(u32, Vec<u8>)>) {
        let outer = self.journal.replace(vec![]);
        let result = f(self);
        let written = std::mem::replace(&mut self.journal, outer).unwrap_or_default();
        (result, written)
    }

    pub fn read<const N: usize>(&self, at: u32) -> Result<[u8; N], ImageError> {
        Ok(self.bytes(at, N as u32)?.try_into().expect("length was checked"))
    }

    pub fn write<const N: usize>(&mut self, at: u32, v: [u8; N]) -> Result<(), ImageError> {
        self.bytes_mut(at, N as u32)?.copy_from_slice(&v);
        Ok(())
    }

    fn index_at(&self, at: u32) -> Option<usize> {
        let i = self.regions.partition_point(|r| r.base <= at).checked_sub(1)?;
        ((at as u64) < self.regions[i].end()).then_some(i)
    }

    fn locate(&self, at: u32, len: u32) -> Result<(usize, std::ops::Range<usize>), ImageError> {
        let err = ImageError::Unmapped { at, len };
        let i = self.index_at(at).ok_or(err.clone())?;
        if at as u64 + len as u64 > self.regions[i].end() {
            return Err(err);
        }
        let start = (at - self.regions[i].base) as usize;
        Ok((i, start..start + len as usize))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn region(base: u32, len: usize) -> Region {
        Region { base, kind: RegionKind::Heap, name: String::new(), bytes: vec![0; len] }
    }

    #[test]
    fn the_journal_has_the_old_bytes_of_every_write() {
        let mut image = Image::new();
        let region = Region { base: 0x100, kind: RegionKind::Heap, name: String::new(), bytes: vec![7; 8] };
        image.add_region(region).unwrap();
        let before = image.clone();
        let (result, written) = image.with_journal(|image| {
            image.write(0x100, [1, 2]).unwrap();
            image.write(0x101, [3])
        });
        assert_eq!((result, written), (Ok(()), vec![(0x100, vec![7, 7]), (0x101, vec![2])]));
        image.write(0x100, [7, 7]).unwrap();
        assert_eq!(image, before);
    }

    #[test]
    fn regions_stay_sorted_and_apart() {
        let mut m = Image::new();
        m.add_region(region(0x2000, 0x100)).unwrap();
        m.add_region(region(0x1000, 0x1000)).unwrap();
        assert_eq!(m.regions()[0].base, 0x1000);
        assert_eq!(m.add_region(region(0x1fff, 1)), Err(ImageError::Overlap { base: 0x1fff }));
        assert_eq!(m.add_region(region(0x0fff, 2)), Err(ImageError::Overlap { base: 0x0fff }));
        assert_eq!(m.add_region(region(0x5000, 0)), Err(ImageError::Empty { base: 0x5000 }));
        m.add_region(region(0xffff_f000, 0x1000)).unwrap();
        assert!(m.bytes(0xffff_fffc, 4).is_ok());
        assert_eq!(
            m.add_region(region(0xffff_ffff, 2)),
            Err(ImageError::TooLarge { base: 0xffff_ffff })
        );
    }

    #[test]
    fn access_never_crosses_a_region_end() {
        let mut m = Image::new();
        m.add_region(region(0x1000, 0x10)).unwrap();
        m.add_region(region(0x1010, 0x10)).unwrap();
        m.write(0x100c, 7u32.to_le_bytes()).unwrap();
        assert_eq!(m.read(0x100c), Ok(7u32.to_le_bytes()));
        assert_eq!(m.read::<4>(0x100e), Err(ImageError::Unmapped { at: 0x100e, len: 4 }));
        assert_eq!(m.read::<1>(0x0fff), Err(ImageError::Unmapped { at: 0x0fff, len: 1 }));
    }
}
