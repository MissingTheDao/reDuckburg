//! Measuring of the game's texts. A text holds tags of the form `/x123:` that change how the rest is set.

use crate::math::Wide;

/// Widths of the letters as parts of a line height. Capitals and small letters share theirs.
#[derive(Clone, Debug, PartialEq)]
pub struct Font {
    pub widths: [f32; 256],
    /// Sizes that the letters of a text go through in turn when the style has none; empty: all are 1.
    pub sizes: Vec<f32>,
}

impl Font {
    pub fn even(width: f32) -> Self {
        Self { widths: [width; 256], sizes: Vec::new() }
    }

    /// Number of a letter's picture and width. Bytes from 128 on count as the space, as in the original, which reads
    /// them as negative numbers.
    pub fn letter(byte: u8) -> u8 {
        match byte {
            0..=0x1f | 0x80.. => 0,
            b'a'..=b'z' => byte - 0x40,
            _ => byte - 0x20,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tag {
    Center,
    LineHeight(i32),
    NewLine,
    Option(i32),
    LetterWidth(i32),
    Size(i32),
    Unknown,
}

impl Tag {
    /// Reads a tag after its slash. Also gives the number of bytes up to and with the colon.
    pub fn parse(text: &[u8]) -> Option<(Self, usize)> {
        let (kind, rest) = text.split_first()?;
        let length = rest.iter().position(|b| *b == b':')? + 2;
        let number = leading_number(rest);
        let tag = match kind.to_ascii_lowercase() {
            b'c' => Self::Center,
            b'h' => Self::LineHeight(number),
            b'l' => Self::NewLine,
            b'o' => Self::Option(number),
            b'w' => Self::LetterWidth(number),
            b'z' => Self::Size(number),
            _ => Self::Unknown,
        };
        Some((tag, length))
    }
}

/// The number at the start of a text, 0 if there is none. Wraps when it is too large.
fn leading_number(text: &[u8]) -> i32 {
    let text = text.trim_ascii_start();
    let (sign, digits) = match text.split_first() {
        Some((b'-', rest)) => (-1, rest),
        Some((b'+', rest)) => (1, rest),
        _ => (1i32, text),
    };
    let digits = digits.iter().take_while(|b| b.is_ascii_digit());
    digits.fold(0i32, |n, b| n.wrapping_mul(10).wrapping_add(i32::from(b - b'0'))).wrapping_mul(sign)
}

/// What new texts start with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Defaults {
    pub letter_width: f32,
    pub line_height: f32,
    pub size: f32,
}

impl Defaults {
    /// Sets the letters to their font again. A negative number leaves the old value.
    pub fn set(&mut self, line_height: f32, size: f32) {
        self.letter_width = 0.0;
        if line_height >= 0.0 {
            self.line_height = line_height;
        }
        if size >= 0.0 {
            self.size = size;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    pub x: f32,
    pub y: f32,
    /// 0: each letter has its own.
    pub letter_width: f32,
    pub line_height: f32,
    /// 0: from the font's list.
    pub size: f32,
    pub centered: bool,
    pub option: Option<i32>,
}

impl Style {
    pub fn apply(&mut self, tag: Tag) {
        let thousandths = |n: i32| ((n as Wide) * Wide::from(0.001f32)) as f32;
        match tag {
            Tag::Center => self.centered = true,
            Tag::LineHeight(n) => self.line_height = thousandths(n),
            Tag::NewLine => self.y -= self.line_height,
            Tag::Option(n) => self.option = Some(n),
            Tag::LetterWidth(n) => self.letter_width = thousandths(n),
            Tag::Size(n) => self.size = thousandths(n),
            Tag::Unknown => {}
        }
    }

    /// Leaves the width of the longest line in `x`, and applies all tags on the way.
    ///
    /// A tag without a colon ends the text; the original runs on into the memory behind it.
    pub fn measure(&mut self, font: &Font, text: &[u8]) {
        let mut longest = 0.0;
        let mut letters = 0;
        let mut rest = text;
        while let Some((&byte, after)) = rest.split_first() {
            rest = after;
            if byte == b'/' {
                let Some((tag, length)) = Tag::parse(after) else { break };
                rest = &after[length..];
                self.apply(tag);
                if tag == Tag::NewLine {
                    longest = f32::max(longest, self.x);
                    self.x = 0.0;
                }
                continue;
            }
            let size = match (self.size, &font.sizes[..]) {
                (0.0, []) => 1.0,
                (0.0, sizes) => sizes[letters % sizes.len()],
                (size, _) => size,
            };
            letters += 1;
            let width = match self.letter_width {
                0.0 => font.widths[usize::from(Font::letter(byte))],
                width => width,
            };
            self.x = (Wide::from(width) * Wide::from(size) + Wide::from(self.x)) as f32;
        }
        self.x = f32::max(longest, self.x);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tag_without_an_end_stops_the_text() {
        let font = Font { widths: [0.5; 256], sizes: vec![] };
        let mut style =
            Style { x: 0.0, y: 0.0, letter_width: 0.0, line_height: 1.0, size: 0.0, centered: false, option: None };
        style.measure(&font, b"ab/z500");
        assert_eq!(style.x, 1.0);
        assert_eq!(Tag::parse(b""), None);
        assert_eq!(Tag::parse(b"Z-12x:rest"), Some((Tag::Size(-12), 6)));
    }
}
