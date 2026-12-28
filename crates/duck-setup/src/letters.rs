//! Our own letters, for as long as the game's are not there and for words that its alphabet cannot write.

use duck_seam::Texture;
use fontdue::{Font, FontSettings};

const FONT: &[u8] = include_bytes!("../fonts/NotoSans-Regular.ttf");

pub struct Letters {
    font: Font,
}

/// Room around a text, so that nothing of it is cut off: letters may lean over their place.
const EDGE: usize = 2;
/// Between two letters of a word in the menu, for the size of the letters.
const APART: f32 = 0.09;

impl Letters {
    pub fn new() -> Result<Self, String> {
        Ok(Self { font: Font::from_bytes(FONT, FontSettings::default())? })
    }

    pub fn has(&self, letter: char) -> bool {
        self.font.lookup_glyph_index(letter) != 0
    }

    /// Height of a line for letters of a size, in the same unit.
    pub fn line(&self, size: f32) -> f32 {
        self.font.horizontal_line_metrics(size).map_or(size * 1.36, |m| m.ascent - m.descent)
    }

    pub fn width(&self, size: f32, text: &str) -> f32 {
        text.chars().map(|c| self.font.metrics(c, size).advance_width).sum()
    }

    /// Lines that are not wider than `most`. A path has no spaces, so a word that is too long is cut where it has to be.
    pub fn wrapped(&self, size: f32, text: &str, most: f32) -> Vec<String> {
        let mut lines = vec![];
        for paragraph in text.split('\n') {
            let mut line = String::new();
            for word in paragraph.split(' ').filter(|w| !w.is_empty()) {
                let longer = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
                if self.width(size, &longer) <= most {
                    line = longer;
                    continue;
                }
                if !line.is_empty() {
                    lines.push(std::mem::take(&mut line));
                }
                for letter in word.chars() {
                    line.push(letter);
                    if self.width(size, &line) > most && line.chars().count() > 1 {
                        line.pop();
                        // A path is broken behind a folder, unless that would leave most of the line empty.
                        let end = line.rfind(['/', '\\']).map(|at| at + 1).filter(|end| end * 2 >= line.len()).unwrap_or(line.len());
                        let rest = line.split_off(end);
                        lines.push(std::mem::replace(&mut line, rest));
                        line.push(letter);
                    }
                }
            }
            lines.push(line);
        }
        lines
    }

    /// One line in white, with its letters in the alpha. `size` is in pixels.
    pub fn draw(&self, size: f32, text: &str) -> Texture {
        let ascent = self.font.horizontal_line_metrics(size).map_or(size, |m| m.ascent);
        let width = self.width(size, text).ceil() as usize + 2 * EDGE;
        let height = self.line(size).ceil() as usize + 2 * EDGE;
        let mut alpha = vec![0u8; width * height];
        let mut pen = EDGE as f32;
        for letter in text.chars() {
            let (metrics, covered) = self.font.rasterize(letter, size);
            let left = (pen + metrics.xmin as f32).round() as i64;
            let top = EDGE as i64 + ascent.round() as i64 - metrics.height as i64 - i64::from(metrics.ymin);
            for (i, value) in covered.iter().enumerate() {
                let (x, y) = (left + (i % metrics.width) as i64, top + (i / metrics.width) as i64);
                if (0..width as i64).contains(&x) && (0..height as i64).contains(&y) {
                    let texel = &mut alpha[y as usize * width + x as usize];
                    *texel = (*texel).max(*value);
                }
            }
            pen += metrics.advance_width;
        }
        let rgba = alpha.iter().flat_map(|a| [255, 255, 255, *a]).collect();
        Texture { width: width as u32, height: height as u32, rgba, key: None }
    }

    /// How wide [`Self::draw_word`] writes something, without its edges.
    pub fn width_of_word(&self, size: f32, text: &str) -> f32 {
        self.width(size, &text.to_uppercase()) + text.to_uppercase().chars().count() as f32 * size * APART
    }

    /// Large, thick letters that do not stand straight, like those in the game's menu; they are not the game's. One line in white.
    pub fn draw_word(&self, size: f32, text: &str) -> Texture {
        /// How far each leans, one after the other, in parts of a circle's radius.
        const LEANS: [f32; 6] = [-0.11, 0.07, -0.04, 0.10, 0.02, -0.08];
        /// So many points on a circle around each texel make a letter thicker.
        const AROUND: u32 = 16;
        let around: Vec<[f32; 2]> = (0..AROUND).map(|i| (i as f32 / AROUND as f32 * std::f32::consts::TAU).sin_cos().into()).chain([[0.0, 0.0]]).collect();
        let text = text.to_uppercase();
        let thick = size * 0.05;
        // Accents of large letters stand higher than others.
        let edge = (size * 0.22).ceil() as usize + EDGE;
        let ascent = self.font.horizontal_line_metrics(size).map_or(size, |m| m.ascent);
        let width = self.width_of_word(size, &text).ceil() as usize + 2 * edge;
        let height = self.line(size).ceil() as usize + 2 * edge;
        let mut alpha = vec![0u8; width * height];
        let mut pen = edge as f32 + size * APART / 2.0;
        for (letter, lean) in text.chars().zip(LEANS.iter().cycle()) {
            let (metrics, covered) = self.font.rasterize(letter, size);
            let (wide, high) = (metrics.width as f32, metrics.height as f32);
            let texel = |x: i32, y: i32| {
                let inside = x >= 0 && y >= 0 && x < metrics.width as i32 && y < metrics.height as i32;
                if inside { f32::from(covered[y as usize * metrics.width + x as usize]) } else { 0.0 }
            };
            // Between the middles of four texels, so that a leaning edge has no steps.
            let at = |x: f32, y: f32| {
                let (x, y) = (x - 0.5, y - 0.5);
                let (left, top) = (x.floor(), y.floor());
                let row = |y: i32| texel(left as i32, y) * (1.0 - x + left) + texel(left as i32 + 1, y) * (x - left);
                (row(top as i32) * (1.0 - y + top) + row(top as i32 + 1) * (y - top)).round() as u8
            };
            let left = pen + metrics.xmin as f32;
            let top = edge as f32 + ascent - high - metrics.ymin as f32;
            let (middle, half) = ([left + wide / 2.0, top + high / 2.0], (wide.max(high) / 2.0 + thick + 2.0).ceil());
            let (sin, cos) = lean.sin_cos();
            let range = |middle: f32, most: usize| (middle - half).max(0.0) as usize..((middle + half) as usize + 1).min(most);
            for y in range(middle[1], height) {
                for x in range(middle[0], width) {
                    let texel = &mut alpha[y * width + x];
                    for [dx, dy] in &around {
                        let (from_x, from_y) = (x as f32 + 0.5 + dx * thick - middle[0], y as f32 + 0.5 + dy * thick - middle[1]);
                        *texel = (*texel).max(at(from_x * cos + from_y * sin + wide / 2.0, from_y * cos - from_x * sin + high / 2.0));
                    }
                }
            }
            pen += metrics.advance_width + size * APART;
        }
        let rgba = alpha.iter().flat_map(|a| [255, 255, 255, *a]).collect();
        Texture { width: width as u32, height: height as u32, rgba, key: None }
    }

    /// The letters that the pictures of buttons are written with, from the space on as in ASCII, each alone on its texture.
    pub fn for_buttons(&self) -> Vec<Texture> {
        const LAST: char = 'Z';
        (' '..=LAST).map(|letter| self.draw(48.0, &letter.to_string())).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_of_the_menu_has_room_for_all_of_it() {
        let letters = Letters::new().unwrap();
        for text in ["Édition", "Welkom bij reDuckburg", "Å", "( Italiano )"] {
            let picture = letters.draw_word(40.0, text);
            assert_eq!(picture.rgba.len(), (picture.width * picture.height * 4) as usize);
            let (w, h) = (picture.width as usize, picture.height as usize);
            let is_inked = |x: usize, y: usize| picture.rgba[(y * w + x) * 4 + 3] > 0;
            assert!((0..h).any(|y| (0..w).any(|x| is_inked(x, y))), "{text} is empty");
            let at_the_edge = (0..w).any(|x| is_inked(x, 0) || is_inked(x, h - 1)) || (0..h).any(|y| is_inked(0, y) || is_inked(w - 1, y));
            assert!(!at_the_edge, "{text} is cut off");
        }
    }

    #[test]
    fn a_path_is_broken_behind_a_folder() {
        let letters = Letters::new().unwrap();
        let most = letters.width(20.0, "C:\\Users\\somebody\\App");
        assert_eq!(letters.wrapped(20.0, "C:\\Users\\somebody\\AppData\\game", most), ["C:\\Users\\somebody\\", "AppData\\game"]);
        // Nothing to break behind, or only at the very beginning.
        for word in ["abcdefghijklmnopqrstuvwxyzabcdefghijklmnopqrstuvwxyz", "/abcdefghijklmnopqrstuvwxyzabcdefghijklmnopqrstuvwxyz"] {
            let lines = letters.wrapped(20.0, word, most);
            assert!(lines.len() > 1 && lines[0].len() > 10 && lines.concat() == word, "{lines:?}");
        }
    }
}
