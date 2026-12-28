//! Reading single bits, the lowest of each byte first, and the codes of variable length.

use crate::bytes::{Error, Result};

#[derive(Debug, Clone)]
pub struct Bits<'a> {
    data: &'a [u8],
    /// In bits.
    pos: usize,
}

impl<'a> Bits<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    /// The position in whole bytes.
    pub fn byte(&self) -> usize {
        self.pos / 8
    }

    pub fn error(&self, what: impl Into<String>) -> Error {
        Error::new(self.byte(), what)
    }

    /// The next bits as a number, at most 32.
    pub fn take(&mut self, count: u32) -> Result<u32> {
        let mut n = 0;
        let mut have = 0;
        while have < count {
            let byte = *self
                .data
                .get(self.pos / 8)
                .ok_or_else(|| self.error("the data ends too early"))?;
            let shift = (self.pos % 8) as u32;
            let some = (8 - shift).min(count - have);
            n |= (u32::from(byte) >> shift & ((1 << some) - 1)) << have;
            have += some;
            self.pos += some as usize;
        }
        Ok(n)
    }

    pub fn flag(&mut self) -> Result<bool> {
        Ok(self.take(1)? == 1)
    }

    pub fn skip_bytes(&mut self, count: usize) -> Result<()> {
        if self.data.len() * 8 < self.pos + count * 8 {
            return Err(self.error("the data ends too early"));
        }
        self.pos += count * 8;
        Ok(())
    }

    /// Goes on at the next whole byte.
    pub fn align(&mut self) {
        self.pos = self.pos.next_multiple_of(8);
    }
}

/// A code: some ones and a zero, then as many more bits as the number of ones says. The last row has no zero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Code {
    rows: Vec<Row>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Row {
    first: u32,
    more: u32,
}

impl Code {
    pub fn new(more: &[u8]) -> Self {
        let mut first = 0;
        let mut row = |&more: &u8| {
            let row = Row { first, more: more.into() };
            first += 1 << more;
            row
        };
        Self { rows: more.iter().map(&mut row).collect() }
    }

    /// A code as it is described in the data: the number of a known one, or 7 and the rows.
    pub fn read(bits: &mut Bits, known: &[&[u8]]) -> Result<Self> {
        let number = bits.take(3)? as usize;
        if number < 7 {
            return Ok(Self::new(known[number]));
        }
        let count = bits.take(4)?;
        if count == 0 {
            return Err(bits.error("a code without rows"));
        }
        let rows = (0..count).map(|_| Ok(bits.take(4)? as u8)).collect::<Result<Vec<_>>>()?;
        Ok(Self::new(&rows))
    }

    pub fn next(&self, bits: &mut Bits) -> Result<u32> {
        let mut row = 0;
        while row + 1 < self.rows.len() && bits.flag()? {
            row += 1;
        }
        let Row { first, more } = self.rows[row];
        // These bits come the highest first.
        let low = if more == 0 { 0 } else { bits.take(more)?.reverse_bits() >> (32 - more) };
        Ok(first + low)
    }
}

/// 0, 1, 2, 3, 4 stand for 0, 1, -1, 2, -2.
pub fn signed(n: u32) -> i32 {
    let half = (n / 2 + n % 2) as i32;
    if n % 2 == 1 { half } else { -half }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bits_come_lowest_first() {
        let mut b = Bits::new(&[0b0111_0000, 0b1000_0001]);
        assert_eq!((b.take(3), b.take(5), b.take(1)), (Ok(0), Ok(0b01110), Ok(1)));
        b.align();
        assert!(b.take(1).is_err());
        let mut b = Bits::new(&[0x78, 0x56, 0x34, 0x12]);
        assert_eq!(b.take(32), Ok(0x1234_5678));
    }

    #[test]
    fn codes_are_ones_a_zero_and_more_bits() {
        let code = Code::new(&[0, 2, 1]);
        // In the order of reading: 0, 1 0 1 0, 1 1 1, 1 0 0 1.
        let mut b = Bits::new(&[0b1110_1010, 0b1001]);
        let read: Vec<_> = (0..4).map(|_| code.next(&mut b).unwrap()).collect();
        assert_eq!(read, [0, 1 + 0b10, 5 + 1, 1 + 0b01]);
        assert!(Code::new(&[8]).next(&mut Bits::new(&[])).is_err());
    }

    #[test]
    fn signs_alternate() {
        assert_eq!([0, 1, 2, 3, 4].map(signed), [0, 1, -1, 2, -2]);
    }
}
