use crate::{Image, ImageError, Region, RegionKind};
use std::fmt;

const MAGIC: &[u8; 8] = b"DUCKDMP1";
const HEADER: usize = 128;
const ENTRY: usize = 64;
const PAGE: usize = 4096;

/// The fixed part of a dump file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DumpHeader {
    pub exe_sha256: [u8; 32],
    /// Game steps finished when the dump was taken.
    pub step: u64,
    /// The virtual clock at that moment: milliseconds and counter ticks.
    pub clock_ms: u64,
    pub clock_ticks: u64,
    pub ticks_per_second: u64,
    /// The engine's thread at that moment.
    pub fpu_control: u16,
    pub esp: u32,
    pub teb: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dump {
    pub header: DumpHeader,
    pub image: Image,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DumpError {
    NotADump,
    Truncated,
    /// A dump without regions compares equal to anything, so it is refused.
    NoRegions,
    BadKind(u32),
    Image(ImageError),
}

impl fmt::Display for DumpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotADump => write!(f, "not a DUCKDMP1 file"),
            Self::Truncated => write!(f, "the dump file is cut off"),
            Self::NoRegions => write!(f, "the dump holds no memory"),
            Self::BadKind(k) => write!(f, "unknown region kind {k}"),
            Self::Image(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for DumpError {}

fn get<const N: usize>(b: &[u8], at: usize) -> Result<[u8; N], DumpError> {
    let end = at.checked_add(N).ok_or(DumpError::Truncated)?;
    Ok(b.get(at..end).ok_or(DumpError::Truncated)?.try_into().expect("length was checked"))
}

impl Dump {
    pub fn parse(b: &[u8]) -> Result<Self, DumpError> {
        if b.get(..8) != Some(MAGIC) {
            return Err(DumpError::NotADump);
        }
        let u32_at = |at| get(b, at).map(u32::from_le_bytes);
        let u64_at = |at| get(b, at).map(u64::from_le_bytes);
        let count = u32_at(8)? as usize;
        let header = DumpHeader {
            fpu_control: u32_at(12)? as u16,
            step: u64_at(16)?,
            clock_ms: u64_at(24)?,
            clock_ticks: u64_at(32)?,
            ticks_per_second: u64_at(40)?,
            esp: u32_at(48)?,
            teb: u32_at(52)?,
            exe_sha256: get(b, 56)?,
        };
        if count == 0 {
            return Err(DumpError::NoRegions);
        }
        let mut image = Image::new();
        for i in 0..count {
            let e = HEADER + i * ENTRY;
            let kind = u32_at(e + 8)?;
            let start = usize::try_from(u64_at(e + 16)?).map_err(|_| DumpError::Truncated)?;
            let end = start.checked_add(u32_at(e + 4)? as usize).ok_or(DumpError::Truncated)?;
            let name: [u8; 40] = get(b, e + 24)?;
            let len = name.iter().position(|&c| c == 0).unwrap_or(name.len());
            image
                .add_region(Region {
                    base: u32_at(e)?,
                    kind: RegionKind::from_u32(kind).ok_or(DumpError::BadKind(kind))?,
                    name: String::from_utf8_lossy(&name[..len]).into_owned(),
                    bytes: b.get(start..end).ok_or(DumpError::Truncated)?.to_vec(),
                })
                .map_err(DumpError::Image)?;
        }
        Ok(Self { header, image })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let h = &self.header;
        let regions = self.image.regions();
        let mut out = vec![0u8; HEADER + regions.len() * ENTRY];
        let mut put = |at: usize, v: &[u8]| out[at..at + v.len()].copy_from_slice(v);
        put(0, MAGIC);
        put(8, &(regions.len() as u32).to_le_bytes());
        put(12, &(h.fpu_control as u32).to_le_bytes());
        put(16, &h.step.to_le_bytes());
        put(24, &h.clock_ms.to_le_bytes());
        put(32, &h.clock_ticks.to_le_bytes());
        put(40, &h.ticks_per_second.to_le_bytes());
        put(48, &h.esp.to_le_bytes());
        put(52, &h.teb.to_le_bytes());
        put(56, &h.exe_sha256);
        let mut start = (HEADER + regions.len() * ENTRY).next_multiple_of(PAGE);
        for (i, r) in regions.iter().enumerate() {
            let e = HEADER + i * ENTRY;
            put(e, &r.base.to_le_bytes());
            put(e + 4, &(r.bytes.len() as u32).to_le_bytes());
            put(e + 8, &(r.kind as u32).to_le_bytes());
            put(e + 16, &(start as u64).to_le_bytes());
            put(e + 24, &r.name.as_bytes()[..r.name.len().min(40)]);
            start = (start + r.bytes.len()).next_multiple_of(PAGE);
        }
        for r in regions {
            out.resize(out.len().next_multiple_of(PAGE), 0);
            out.extend_from_slice(&r.bytes);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Dump {
        let mut image = Image::new();
        for (base, len) in [(0x40_0000u32, 5000usize), (0x7ffd_0000, 4096)] {
            image
                .add_region(Region {
                    base,
                    kind: RegionKind::Module,
                    name: "Donald.exe".into(),
                    bytes: (0..len).map(|i| i as u8).collect(),
                })
                .unwrap();
        }
        let header = DumpHeader { step: 9, fpu_control: 0x27f, exe_sha256: [7; 32], ..Default::default() };
        Dump { header, image }
    }

    #[test]
    fn round_trip_with_page_aligned_data() {
        let d = sample();
        let b = d.to_bytes();
        assert_eq!(Dump::parse(&b), Ok(d));
        assert_eq!(u64::from_le_bytes(b[128 + 16..128 + 24].try_into().unwrap()), 4096);
        assert_eq!(u64::from_le_bytes(b[192 + 16..192 + 24].try_into().unwrap()), 12288);
    }

    #[test]
    fn empty_and_damaged_files_are_refused() {
        assert_eq!(Dump::parse(&[]), Err(DumpError::NotADump));
        let empty = Dump { header: DumpHeader::default(), image: Image::new() };
        assert_eq!(Dump::parse(&empty.to_bytes()), Err(DumpError::NoRegions));
        let b = sample().to_bytes();
        assert_eq!(Dump::parse(&b[..b.len() - 1]), Err(DumpError::Truncated));
    }
}
