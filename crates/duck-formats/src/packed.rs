//! The packing of saved games: groups of eight bytes are sent as the difference to one of 256 remembered groups.
//!
//! Header: check byte and size, both scrambled. Then per group: number of the remembered group, a bit for every byte that
//! differs, those bytes. The group replaces the remembered one. A last group with fewer bytes is followed by its length.

use std::fmt;

const GROUP: usize = 8;
const CHECK_KEY: u8 = 0x53;
const SIZE_KEY: u32 = 0x5455_5657;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackedError {
    Cut,
    WrongSize { stored: u32, found: u32 },
    WrongCheck { stored: u8, found: u8 },
}

impl fmt::Display for PackedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cut => write!(f, "the packed data ends too early"),
            Self::WrongSize { stored, found } => {
                write!(f, "{found} bytes unpacked, the header says {stored}")
            }
            Self::WrongCheck { stored, found } => {
                write!(f, "check byte {found:#04x}, the header says {stored:#04x}")
            }
        }
    }
}

impl std::error::Error for PackedError {}

/// Key of the `n`th byte after the header.
fn key(n: usize) -> u8 {
    (n as u8).wrapping_add(0x57).reverse_bits() ^ 0xb9
}

/// Sum of the unscrambled bytes after the header.
pub fn check(body: &[u8]) -> u8 {
    body.iter().enumerate().fold(0, |sum, (n, b)| sum.wrapping_add(b ^ key(n)))
}

fn remembered() -> [[u8; GROUP]; 256] {
    std::array::from_fn(|i| [i as u8; GROUP])
}

pub fn pack(data: &[u8]) -> Vec<u8> {
    let body = pack_body(data);
    let mut out = vec![check(&body) ^ CHECK_KEY];
    out.extend((data.len() as u32 ^ SIZE_KEY).to_le_bytes());
    out.extend(body);
    out
}

/// Everything after the header.
pub fn pack_body(data: &[u8]) -> Vec<u8> {
    let mut groups = remembered();
    let mut out = Vec::new();
    for new in data.chunks(GROUP) {
        let equal = |old: &[u8; GROUP]| new.iter().zip(old).filter(|(a, b)| a == b).count();
        // The first of the best.
        let best = (0..256).rev().max_by_key(|&i| equal(&groups[i])).unwrap_or(0);
        let differs = |i: usize| new[i] != groups[best][i];
        let bits = (0..new.len()).filter(|&i| differs(i)).fold(0u8, |bits, i| bits | 1 << i);
        out.push(best as u8);
        out.push(bits);
        out.extend((0..new.len()).filter(|&i| differs(i)).map(|i| new[i]));
        match <[u8; GROUP]>::try_from(new) {
            Ok(full) => groups[best] = full,
            Err(_) => out.push(new.len() as u8),
        }
    }
    out.iter_mut().enumerate().for_each(|(n, b)| *b ^= key(n));
    out
}

pub fn unpack(packed: &[u8]) -> Result<Vec<u8>, PackedError> {
    let (header, body) = packed.split_first_chunk::<5>().ok_or(PackedError::Cut)?;
    let stored = header[0] ^ CHECK_KEY;
    let [_, size @ ..] = *header;
    let size = u32::from_le_bytes(size) ^ SIZE_KEY;
    let data = unpack_body(body)?;
    if data.len() as u32 != size {
        return Err(PackedError::WrongSize { stored: size, found: data.len() as u32 });
    }
    match check(body) {
        found if found == stored => Ok(data),
        found => Err(PackedError::WrongCheck { stored, found }),
    }
}

/// Everything after the header.
pub fn unpack_body(body: &[u8]) -> Result<Vec<u8>, PackedError> {
    let mut bytes = body.iter().enumerate().map(|(n, b)| b ^ key(n));
    let mut groups = remembered();
    let mut out: Vec<u8> = Vec::new();
    while let Some(first) = bytes.next() {
        let Some(bits) = bytes.next() else {
            // A single byte at the end is the length of the last group.
            let whole = out.len().checked_sub(GROUP).ok_or(PackedError::Cut)?;
            out.truncate(whole + usize::from(first).min(GROUP));
            break;
        };
        let group = &mut groups[usize::from(first)];
        for (i, b) in group.iter_mut().enumerate() {
            if bits >> i & 1 != 0 {
                *b = bytes.next().ok_or(PackedError::Cut)?;
            }
        }
        out.extend(*group);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i * i / 7 % 11) as u8).collect()
    }

    #[test]
    fn every_length_comes_back() {
        for len in 0..70 {
            assert_eq!(
                unpack(&pack(&sample(len))).as_deref(),
                Ok(&sample(len)[..]),
                "length {len}"
            );
        }
    }

    #[test]
    fn altered_and_cut_data_is_refused() {
        let good = pack(&sample(61));
        for i in 0..good.len() {
            assert!(unpack(&good[..i]).is_err(), "cut at {i}");
            let mut bad = good.clone();
            bad[i] ^= 4;
            assert!(unpack(&bad).is_err(), "changed at {i}");
        }
    }
}
