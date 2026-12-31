//! Draws pictures of buttons: our own shapes, and the letters of the player's own game cut out of them, with their slant.

use duck_seam::Texture;
use std::collections::BTreeMap;

const SHAPES: &str = include_str!("buttons.txt");
/// The unit of the shapes: so many are the height of a picture.
const HIGH: f32 = 64.0;

/// Grey values of a letter, 0 to 1. Its edge is where they are one half.
struct Letter {
    size: usize,
    grey: Vec<f32>,
    /// Left, top, right, bottom of what is seen, in texels.
    seen: [f32; 4],
    /// How much the grey changes from one texel to the next at the edge.
    slope: f32,
}

/// Around a letter, so that nothing of it is lost when it gets soft.
const ROOM: usize = 6;

impl Letter {
    fn new(texture: &Texture) -> Option<Self> {
        let (w, h) = (texture.width as usize, texture.height as usize);
        let has_alpha = texture.rgba.chunks_exact(4).any(|t| t[3] < 250);
        let size = w.max(h) + 2 * ROOM;
        let mut grey = vec![0.0; size * size];
        for (i, texel) in texture.rgba.chunks_exact(4).enumerate() {
            let value = if has_alpha { texel[3] } else { texel[1] };
            grey[(i / w + ROOM) * size + i % w + ROOM] = f32::from(value) / 255.0;
        }
        // Letters whose edge has no steps in between would show their texels.
        let count = |range: std::ops::Range<f32>| grey.iter().filter(|g| range.contains(g)).count() as f32;
        let is_hard = count(0.08..0.92) < 0.08 * count(0.92..2.0);
        let softness = if is_hard { 1.0 } else { 0.55 };
        let grey = soften(&soften(&grey, size, softness, 1), size, softness, size);
        let mut letter = Self { size, grey, seen: [f32::MAX, f32::MAX, 0.0, 0.0], slope: 0.4 / (softness * softness + 0.1).sqrt() };
        const PARTS: usize = 4;
        for (y, x) in (0..size * PARTS).flat_map(|y| (0..size * PARTS).map(move |x| (y as f32 / PARTS as f32, x as f32 / PARTS as f32))) {
            if letter.at(x, y) >= 0.5 {
                let [l, t, r, b] = letter.seen;
                letter.seen = [l.min(x), t.min(y), r.max(x), b.max(y)];
            }
        }
        (letter.seen[2] > letter.seen[0]).then_some(letter)
    }

    /// Between the texels, on a curve through them.
    fn at(&self, x: f32, y: f32) -> f32 {
        let weights = |t: f32| {
            let (t2, t3) = (t * t, t * t * t);
            [(-t3 + 2.0 * t2 - t) / 2.0, (3.0 * t3 - 5.0 * t2 + 2.0) / 2.0, (-3.0 * t3 + 4.0 * t2 + t) / 2.0, (t3 - t2) / 2.0]
        };
        let (across, down) = (weights(x - x.floor()), weights(y - y.floor()));
        let texel = |i: isize, j: isize| {
            let inside = 0..self.size as isize;
            if inside.contains(&i) && inside.contains(&j) { self.grey[j as usize * self.size + i as usize] } else { 0.0 }
        };
        let (i, j) = (x.floor() as isize - 1, y.floor() as isize - 1);
        (0..4).map(|b| down[b as usize] * (0..4).map(|a| across[a as usize] * texel(i + a, j + b)).sum::<f32>()).sum()
    }

    fn width(&self) -> f32 {
        self.seen[2] - self.seen[0]
    }

    fn height(&self) -> f32 {
        self.seen[3] - self.seen[1]
    }
}

/// `step`: from one value to the next, along a row or down a column.
fn soften(values: &[f32], size: usize, softness: f32, step: usize) -> Vec<f32> {
    let side = [1.0f32, 2.0, 3.0].map(|d| (-d * d / (2.0 * softness * softness)).exp());
    let all = 1.0 + 2.0 * side.iter().sum::<f32>();
    let place = |i: usize| if step == 1 { i % size } else { i / size };
    let take = |i: usize| {
        let mut sum = values[i];
        for (d, part) in side.iter().enumerate().map(|(d, p)| (d + 1, p)) {
            sum += part * if place(i) >= d { values[i - d * step] } else { 0.0 };
            sum += part * if place(i) + d < size { values[i + d * step] } else { 0.0 };
        }
        sum / all
    };
    (0..values.len()).map(take).collect()
}

/// The letters of a game: the space first, then as in ASCII.
pub struct Font {
    letters: Vec<Option<Letter>>,
    /// Texels of a capital letter.
    capital: f32,
}

impl Font {
    pub fn new<'a>(letters: impl Iterator<Item = Option<&'a Texture>>) -> Option<Self> {
        let letters: Vec<_> = letters.map(|t| t.and_then(Letter::new)).collect();
        let capital = letters.get(usize::from(b'H' - b' '))?.as_ref()?.height();
        Some(Self { letters, capital })
    }

    fn letter(&self, letter: u8) -> Option<&Letter> {
        self.letters.get(usize::from(letter.checked_sub(b' ')?))?.as_ref()
    }

    /// Each letter with its left edge, for capital letters that are `height` high, and the width of all.
    fn row(&self, text: &str, height: f32) -> Option<(Vec<(&Letter, f32)>, f32)> {
        const APART: f32 = 0.045;
        let (mut row, mut x) = (vec![], 0.0);
        for byte in text.bytes() {
            let letter = self.letter(byte)?;
            row.push((letter, x));
            x += letter.width() * height / self.capital + APART * height;
        }
        Some((row, x - APART * height))
    }
}

enum Shape<'a> {
    Disc { at: [f32; 2], radius: f32 },
    Ring { at: [f32; 2], radius: f32, width: f32 },
    Box { rect: [f32; 4], round: f32 },
    Poly(Vec<[f32; 2]>),
    /// From its middle, `per_unit` texels each.
    Letter { letter: &'a Letter, at: [f32; 2], per_unit: f32 },
}

impl Shape<'_> {
    /// How much of a pixel it covers, 0 to 1. `scale`: pixels per unit.
    fn covers(&self, at: [f32; 2], scale: f32) -> f32 {
        let inside = match self {
            // Never softer than the letter is: far from it there is nothing left.
            Self::Letter { letter, at: middle, per_unit } => {
                let [l, t, r, b] = letter.seen;
                let [x, y] = std::array::from_fn(|i| (at[i] - middle[i]) * per_unit);
                (letter.at((l + r) / 2.0 + x, (t + b) / 2.0 + y) - 0.5) * (scale / per_unit / letter.slope).max(1.0)
            }
            _ => -self.distance(at) * scale,
        };
        (inside + 0.5).clamp(0.0, 1.0)
    }

    /// How far a point is outside; inside it is less than 0.
    fn distance(&self, [x, y]: [f32; 2]) -> f32 {
        match self {
            Self::Disc { at, radius } => (x - at[0]).hypot(y - at[1]) - radius,
            Self::Ring { at, radius, width } => {
                let far = (x - at[0]).hypot(y - at[1]);
                (far - radius).max(radius - width - far)
            }
            Self::Box { rect: [l, t, r, b], round } => {
                let round = round.min((r - l) / 2.0).min((b - t) / 2.0);
                let dx = (x - (l + r) / 2.0).abs() - (r - l) / 2.0 + round;
                let dy = (y - (t + b) / 2.0).abs() - (b - t) / 2.0 + round;
                dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - round
            }
            Self::Poly(corners) => {
                let (mut nearest, mut is_inside) = (f32::MAX, false);
                let mut before = *corners.last().expect("corners");
                for &[cx, cy] in corners {
                    let [bx, by] = before;
                    let (ex, ey) = (cx - bx, cy - by);
                    let along = (((x - bx) * ex + (y - by) * ey) / (ex * ex + ey * ey)).clamp(0.0, 1.0);
                    nearest = nearest.min((x - bx - along * ex).hypot(y - by - along * ey));
                    if (cy > y) != (by > y) && x < bx + (y - by) * ex / ey {
                        is_inside = !is_inside;
                    }
                    before = [cx, cy];
                }
                if is_inside { -nearest } else { nearest }
            }
            Self::Letter { .. } => unreachable!("a letter has no distance"),
        }
    }
}

/// The lines of a picture by its name, `family/button`.
/// Before the text of a key, in the place of the name of a picture.
pub const ANY_KEY: &str = "key/";

fn lines(name: &str) -> Option<Vec<&'static str>> {
    let mut all = SHAPES.lines().skip_while(|l| *l != name);
    all.next()?;
    Some(all.take_while(|l| l.starts_with(' ')).map(str::trim).collect())
}

/// Draws a picture that is `height` pixels high. `None` if there is no such picture, or a letter of it is missing.
pub fn draw(name: &str, font: &Font, height: u32) -> Option<Texture> {
    // A name of a key that has no shapes of its own.
    let any = name.strip_prefix(ANY_KEY).map(|text| [format!("key {text} 28 22"), format!("-text {text} M 29.5 28")]);
    let mut wide = HIGH;
    let mut shapes: Vec<(bool, Shape)> = vec![];
    let lines = any.as_ref().map_or_else(|| lines(name), |any| Some(any.iter().map(String::as_str).collect()))?;
    for line in lines {
        let words: Vec<&str> = line.split_whitespace().collect();
        let numbers = |from: usize| words[from..].iter().map(|w| w.parse().ok()).collect::<Option<Vec<f32>>>();
        match words[0] {
            "width" => wide = numbers(1)?[0],
            frame @ ("key" | "pill") => {
                let n = numbers(2)?;
                wide = (font.row(words[1], n[0])?.1 + n[1]).max(60.0) + 4.0;
                let (top, bottom, round) = if frame == "key" { (3.0, 61.0, 11.0) } else { (12.0, 52.0, 19.0) };
                shapes.push((true, Shape::Box { rect: [2.0, top, wide - 2.0, bottom], round }));
                if frame == "key" {
                    shapes.push((false, Shape::Box { rect: [6.0, 55.0, wide - 6.0, 57.2], round: 1.0 }));
                }
            }
            word => {
                let adds = word.starts_with('+');
                if &word[1..] == "text" {
                    let middle = if words[2] == "M" { wide / 2.0 } else { words[2].parse().ok()? };
                    let n = numbers(3)?;
                    let (row, all) = font.row(words[1], n[1])?;
                    let per_unit = font.capital / n[1];
                    shapes.extend(row.into_iter().map(|(letter, x)| {
                        let at = [middle - all / 2.0 + x + letter.width() / per_unit / 2.0, n[0]];
                        (adds, Shape::Letter { letter, at, per_unit })
                    }));
                    continue;
                }
                let n = numbers(1)?;
                shapes.push((adds, match &word[1..] {
                    "disc" => Shape::Disc { at: [n[0], n[1]], radius: n[2] },
                    "ring" => Shape::Ring { at: [n[0], n[1]], radius: n[2], width: n[3] },
                    "box" => Shape::Box { rect: [n[0], n[1], n[2], n[3]], round: n[4] },
                    "poly" => Shape::Poly(n.chunks_exact(2).map(|c| [c[0], c[1]]).collect()),
                    _ => return None,
                }));
            }
        }
    }
    let scale = height as f32 / HIGH;
    let width = (wide * scale).round() as u32;
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for (y, x) in (0..height).flat_map(|y| (0..width).map(move |x| (y, x))) {
        let at = [(x as f32 + 0.5) / scale, (y as f32 + 0.5) / scale];
        let mut alpha = 0.0f32;
        for (adds, shape) in &shapes {
            let covered = shape.covers(at, scale);
            alpha = if *adds { alpha.max(covered) } else { alpha.min(1.0 - covered) };
        }
        rgba.extend([255, 255, 255, (alpha * 255.0).round() as u8]);
    }
    Some(Texture { width, height, rgba, key: None })
}

/// The names of all pictures, by family.
pub fn names() -> BTreeMap<&'static str, Vec<&'static str>> {
    let mut all = BTreeMap::<_, Vec<_>>::new();
    for (family, name) in SHAPES.lines().filter(|l| !l.starts_with(['#', ' '])).filter_map(|l| l.split_once('/')) {
        all.entry(family).or_default().push(name);
    }
    all
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::controls::Part;
    use crate::glyph::Family;

    /// Every letter is an upright bar with an edge between two texels.
    pub fn font() -> Font {
        let mut rgba = vec![];
        for (y, x) in (0..64).flat_map(|y| (0..64).map(move |x| (y, x))) {
            let alpha = match x {
                20 | 43 => 128,
                21..=42 => 255,
                _ => 0,
            };
            rgba.extend([255, 255, 255, if (4..60).contains(&y) { alpha } else { 0 }]);
        }
        let letter = Texture { width: 64, height: 64, rgba, key: None };
        Font::new((0..0x3b).map(|_| Some(&letter))).unwrap()
    }

    #[test]
    fn every_button_of_every_family_has_a_picture() {
        use Part::*;
        let parts = [
            South, East, West, North, LeftShoulder, RightShoulder, LeftTrigger, RightTrigger, Back, Start, LeftStickPress,
            RightStickPress, Up, Down, Left, Right, LeftStick, RightStick,
        ];
        let font = font();
        for (family, part) in Family::ALL.into_iter().flat_map(|f| parts.map(|p| (f, p))) {
            let name = format!("{}/{}", family.folder(), family.glyph(part).name);
            assert!(draw(&name, &font, 32).is_some(), "{name}");
        }
        for (family, names) in names() {
            for name in names {
                let picture = draw(&format!("{family}/{name}"), &font, 48).unwrap_or_else(|| panic!("{family}/{name}"));
                let seen = picture.rgba.chunks_exact(4).filter(|t| t[3] > 200).count();
                assert!(seen > 200, "{family}/{name} is empty");
                assert!(picture.width >= 48 && picture.width < 4 * 48, "{family}/{name} is {} wide", picture.width);
            }
        }
        assert!(draw("xbox/nothing", &font, 32).is_none());
    }

    #[test]
    fn a_letter_is_cut_out_with_its_edge() {
        let picture = draw("xbox/a", &font(), 256).unwrap();
        let alpha = |x: u32| picture.rgba[((128 * picture.width + x) * 4 + 3) as usize];
        assert_eq!((alpha(128), alpha(20), alpha(2)), (0, 255, 0));
        let row: Vec<_> = (8..128).map(alpha).collect();
        let soft = row.iter().filter(|a| (1..255).contains(*a)).count();
        assert!((1..=6).contains(&soft), "{soft} pixels of its edge are soft");
    }
}
