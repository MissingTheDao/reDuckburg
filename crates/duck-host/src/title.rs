//! The title of the game, drawn anew from the picture on the player's disc, in the size of the window.
//!
//! The picture has 640 x 480 pixels and four flat colours: a yellow shape on black, blue letters on it, and in most letters a white rim. Every language
//! has one of its own, and all are made alike. Nothing of them is in here: neither shapes nor places, and not their colours either. What is known is
//! only how they are made. The small print below the name and the thin word above it stay as they are, only larger: their strokes are hardly wider than a
//! pixel, and drawn anew they would run together.

use duck_seam::Texture;
use duck_settings::Settings;
use osp_engine::draw::TextureId;
use retro_trace::{outline, unmix, Field, Pen, Piece, Shape};

const PEN: Pen = Pen { strays: 0.35, arm: 3.0, corner: 38.0, least: 3.0, reach: 1.2, soft: 1.8, blur: 0.4, spot: 30.0 };

const SIZE: [u32; 2] = [640, 480];

type Color = [f64; 3];

/// Puts the title drawn anew in the place of its picture, wherever a level shows it.
pub struct Titles {
    is_on: bool,
    /// The one that the renderer has, and how many rows it has there.
    shown: Option<(TextureId, Title, u32)>,
}

impl Titles {
    pub fn new(settings: &Settings) -> Self {
        Self { is_on: settings.redrawn_title, shown: None }
    }

    /// The renderer has let go of all pictures.
    pub fn forget(&mut self) {
        self.shown = None;
    }

    /// What to load in the place of this picture. `None`: itself. `rows`: how high the window is.
    pub fn instead_of(&mut self, id: TextureId, picture: &Texture, rows: u32) -> Option<Texture> {
        if self.shown.as_ref().is_some_and(|s| s.0 == id) {
            self.shown = None;
        }
        let title = Some(picture).filter(|_| self.is_on).and_then(Title::of)?;
        let rows = as_high(rows);
        let drawn = title.drawn(rows);
        self.shown = Some((id, title, rows));
        Some(drawn)
    }

    /// The window has another size now: what to load again.
    pub fn fit(&mut self, rows: u32) -> Option<(TextureId, Texture)> {
        let (id, title, before) = self.shown.as_mut()?;
        let rows = as_high(rows);
        let has_changed = std::mem::replace(before, rows) != rows;
        has_changed.then(|| (*id, title.drawn(rows)))
    }
}

/// Never smaller than on the disc, and no larger than every graphics card takes.
fn as_high(rows: u32) -> u32 {
    const MOST: u32 = 4320;
    rows.clamp(SIZE[1], MOST)
}

/// What is drawn, from back to front.
enum Layer {
    Filled(Vec<Vec<Piece>>, Color),
    /// So wide to each side of the line.
    Border(Vec<Vec<Piece>>, f64, Color),
}

/// The title in outlines.
pub struct Title {
    layers: Vec<Layer>,
    /// What stays as it is, on black.
    kept: Vec<[u8; 3]>,
}

/// The middle value of each part of the colours that are meant. `None`: there are too few.
fn color(pixels: &[[u8; 3]], is_meant: impl Fn([u8; 3]) -> bool) -> Option<Color> {
    const LEAST: usize = 200;
    let all: Vec<[u8; 3]> = pixels.iter().copied().filter(|p| is_meant(*p)).collect();
    (all.len() >= LEAST).then(|| {
        [0, 1, 2].map(|i| {
            let mut part: Vec<u8> = all.iter().map(|p| p[i]).collect();
            part.sort_unstable();
            (f64::from(part[(part.len() - 1) / 2]) + f64::from(part[part.len() / 2])) / 2.0
        })
    })
}

/// Inside is inside and outside is outside: only an edge may be something between. The picture was packed with loss.
fn without_dirt(field: &Field) -> Field {
    let inside = field.smallest_near(1).with(field, |least, own| if least > 0.5 { 1.0 } else { own });
    field.largest_near(1).with(&inside, |most, own| if most < 0.5 { 0.0 } else { own })
}

/// Where a part is, and its edges as far as they belong to no other part.
struct Part {
    left: usize,
    top: usize,
    is_in: Field,
}

/// All parts that hang together where more than `least` is covered.
fn parts(field: &Field, least: f64) -> Vec<Part> {
    const EDGE: usize = 2;
    let (numbers, count) = field.parts(least);
    let mut bounds = vec![[usize::MAX, usize::MAX, 0, 0]; count as usize];
    for (at, number) in numbers.iter().enumerate().filter(|n| *n.1 != 0) {
        let (x, y, b) = (at % field.width, at / field.width, &mut bounds[*number as usize - 1]);
        *b = [b[0].min(x), b[1].min(y), b[2].max(x + 1), b[3].max(y + 1)];
    }
    let part = |(i, [left, top, right, bottom]): (usize, [usize; 4])| {
        let (left, top) = (left.saturating_sub(EDGE), top.saturating_sub(EDGE));
        let (right, bottom) = ((right + EDGE).min(field.width), (bottom + EDGE).min(field.height));
        let mut own = Field::new(right - left, bottom - top);
        let number = |x: usize, y: usize| numbers[(top + y) * field.width + left + x];
        for (at, v) in own.values.iter_mut().enumerate() {
            *v = f64::from(u8::from(number(at % (right - left), at / (right - left)) == i as u32 + 1));
        }
        let mut is_in = own.largest_near(EDGE);
        for (at, v) in is_in.values.iter_mut().enumerate() {
            let of = number(at % (right - left), at / (right - left));
            *v *= f64::from(u8::from(of == 0 || of == i as u32 + 1));
        }
        Part { left, top, is_in }
    };
    bounds.into_iter().enumerate().map(part).collect()
}

impl Part {
    /// Every pixel that belongs to it: its place in the picture.
    fn places<'a>(&'a self, picture: &'a Field) -> impl Iterator<Item = usize> + 'a {
        let place = move |at: usize| (self.top + at / self.is_in.width) * picture.width + self.left + at % self.is_in.width;
        self.is_in.values.iter().enumerate().filter(|v| *v.1 > 0.0).map(move |(at, _)| place(at))
    }
}

impl Title {
    /// `None`: it is another picture.
    pub fn of(picture: &Texture) -> Option<Self> {
        let [width, height] = SIZE.map(|s| s as usize);
        if [picture.width, picture.height] != SIZE {
            return None;
        }
        let pixels: Vec<[u8; 3]> = picture.rgba.chunks_exact(4).map(|p| [p[0], p[1], p[2]]).collect();
        let is_dark = |p: &[u8; 3]| p.iter().all(|c| *c < 24);
        // Most of it is black, and so is everything along its edges.
        let edges = (0..width).chain((height - 1) * width..height * width).chain((0..height).flat_map(|y| [y * width, y * width + width - 1]));
        if pixels.iter().filter(|p| is_dark(p)).count() < pixels.len() / 3 || !edges.into_iter().all(|at| is_dark(&pixels[at])) {
            return None;
        }
        let white = color(&pixels, |p| p.iter().all(|c| *c > 235))?;
        let yellow = color(&pixels, |[r, g, b]| r > 225 && g > 200 && b < 60)?;
        let blue = color(&pixels, |[r, g, b]| r < 40 && b > 140 && g > 70)?;
        let ends = 3 + (0..height).rev().find(|y| pixels[y * width..(y + 1) * width].iter().filter(|p| p[0] > 180 && p[2] < 90).count() > 2)?;
        if ends >= height || !Self::is_made_of(&pixels[..ends * width], &[[0.0; 3], white, yellow, blue]) {
            return None;
        }
        let mut shown = pixels.clone();
        shown[ends * width..].fill([0; 3]);
        let [black, whites, yellows, blues] = &unmix(width, height, &shown, &[[0.0; 3], white, yellow, blue])[..] else { unreachable!("four colours") };
        let (shape, letters, with_rims) = std::thread::scope(|threads| {
            let shape = threads.spawn(|| without_dirt(&black.map(|b| if b > 1.0 - 1e-9 { 0.0 } else { 1.0 - b })));
            let letters = threads.spawn(|| without_dirt(blues));
            let with_rims = without_dirt(&whites.with(blues, |w, b| (w + b).clamp(0.0, 1.0)));
            (shape.join().expect("it only counts"), letters.join().expect("it only counts"), with_rims)
        });

        // What has something yellow is the name, all else is around it.
        let (mut name, mut alone) = (Field::new(width, height), Field::new(width, height));
        for part in parts(&shape, 0.35) {
            let is_name = part.places(&shape).any(|at| yellows.values[at] > 0.6);
            let to = if is_name { &mut name } else { &mut alone };
            part.places(&shape).for_each(|at| to.values[at] = to.values[at].max(shape.values[at]));
        }
        // In one language the word above touches the name. But its letters have nothing yellow or white around them, but for that place.
        for part in parts(&letters, 0.5) {
            const LEAST: f64 = 0.15;
            let near = Part { is_in: part.is_in.largest_near(1), ..part };
            let around: Vec<usize> = near.places(&shape).filter(|at| letters.values[*at] < 0.5).collect();
            let color: f64 = around.iter().map(|at| yellows.values[*at] + whites.values[*at]).sum();
            if color < LEAST * around.len() as f64 {
                for at in part.places(&shape).filter(|at| yellows.values[*at] < 0.3) {
                    alone.values[at] = alone.values[at].max(name.values[at]);
                    name.values[at] = 0.0;
                }
            }
        }
        let on_name = letters.with(&name, |l, n| if n > 0.0 { l } else { 0.0 });
        let (mut rimmed, mut plain) = (Field::new(width, height), Field::new(width, height));
        for part in parts(&on_name, 0.5) {
            // The pixels around it say whether it has a rim.
            let near = Part { is_in: part.is_in.largest_near(1), ..part };
            let around: Vec<usize> = near.places(&shape).filter(|at| letters.values[*at] < 0.5).collect();
            let rim: f64 = around.iter().map(|at| whites.values[*at]).sum();
            let to = if rim > 0.3 * around.len() as f64 { &mut rimmed } else { &mut plain };
            part.places(&shape).for_each(|at| to.values[at] = on_name.values[at]);
        }
        let (mut bars, mut small) = (vec![], Field::new(width, height));
        for part in parts(&alone, 0.35) {
            match bar(&part, &alone) {
                Some(bar) => bars.push(bar),
                None => part.places(&shape).for_each(|at| small.values[at] = 1.0),
            }
        }
        // With the soft edges of the word, but nothing of the name's.
        let (small, others) = (small.largest_near(3), name.with(&alone, |n, a| n + a).with(&small, |o, s| if s > 0.0 { 0.0 } else { o }).largest_near(2));
        let mut kept = pixels.clone();
        for (at, pixel) in kept[..ends * width].iter_mut().enumerate() {
            if small.values[at] == 0.0 || others.values[at] > 0.0 {
                *pixel = [0; 3];
            }
        }
        let [name, lines, plain] = std::thread::scope(|threads| {
            [&name, &rimmed, &plain].map(|field| threads.spawn(|| outline(field, &PEN))).map(|t| t.join().expect("it only draws"))
        });
        let mut layers = vec![Layer::Filled(name, yellow)];
        if !lines.is_empty() {
            const FURTHEST: usize = 5;
            let near = rimmed.map(|r| f64::from(u8::from(r > 0.0))).largest_near(FURTHEST);
            let wide = (near.with(&with_rims, |n, w| n * w).sum() - rimmed.sum()) / Shape::new(&lines, [1.0; 2]).length();
            layers.push(Layer::Border(lines.clone(), wide, white));
            layers.push(Layer::Filled(lines, blue));
        }
        layers.extend([plain, bars].map(|lines| Layer::Filled(lines, blue)));
        Some(Self { layers, kept })
    }

    /// Nearly every pixel is one of these colours or lies between two of them.
    fn is_made_of(pixels: &[[u8; 3]], colors: &[Color; 4]) -> bool {
        const NEAR: f64 = 30.0;
        let from = |a: Color, b: Color| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
        let by = |a: Color, b: Color| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let is_between = |p: Color, a: Color, b: Color| {
            let (way, there) = (from(b, a), from(p, a));
            let part = (by(way, there) / by(way, way)).clamp(0.0, 1.0);
            let off = from(there, way.map(|w| w * part));
            by(off, off) < NEAR * NEAR
        };
        let is_known = |p: &&[u8; 3]| (0..4).any(|a| (a + 1..4).any(|b| is_between(p.map(f64::from), colors[a], colors[b])));
        pixels.iter().filter(is_known).count() * 100 > pixels.len() * 97
    }

    /// So many rows high, and as wide as that asks for.
    pub fn drawn(&self, height: u32) -> Texture {
        let [w, h] = SIZE.map(|s| s as usize);
        let height = height as usize;
        let width = (height * w + h / 2) / h;
        let scale = [width as f64 / w as f64, height as f64 / h as f64];
        let mut colors = vec![[0.0; 3]; width * height];
        // The slow part is to say how much each layer covers. What was kept comes last.
        let (covers, kept): (Vec<(Field, &Color)>, Vec<Field>) = std::thread::scope(|threads| {
            let layers: Vec<_> = self.layers.iter().map(|layer| threads.spawn(move || match layer {
                Layer::Filled(lines, color) => (Shape::new(lines, scale).filled(width, height), color),
                Layer::Border(lines, wide, color) => (Shape::new(lines, scale).border(wide * scale[1], width, height), color),
            })).collect();
            let kept = [0, 1, 2].map(|i| threads.spawn(move || Field { width: w, height: h, values: self.kept.iter().map(|p| f64::from(p[i])).collect() }.enlarged(width, height)));
            (layers.into_iter().map(|l| l.join().expect("it only draws")).collect(), kept.map(|k| k.join().expect("it only draws")).into())
        });
        for (cover, color) in covers {
            for (under, part) in colors.iter_mut().zip(cover.values).filter(|c| c.1 > 0.0) {
                (0..3).for_each(|i| under[i] += (color[i] - under[i]) * part.min(1.0));
            }
        }
        // Where something is kept, nothing is drawn.
        for (i, kept) in kept.into_iter().enumerate() {
            colors.iter_mut().zip(kept.values).filter(|c| c.1 > 0.0).for_each(|(c, v)| c[i] = c[i].max(v));
        }
        let mut rgba = Vec::with_capacity(colors.len() * 4);
        colors.iter().for_each(|c| rgba.extend_from_slice(&[c[0], c[1], c[2], 255.0].map(|v| v.round().clamp(0.0, 255.0) as u8)));
        Texture { width: width as u32, height: height as u32, rgba, key: None }
    }
}

/// The thin line below the name: a long part is exactly level, and as high as it covers its rows.
fn bar(part: &Part, field: &Field) -> Option<Vec<Piece>> {
    /// At both ends.
    const LEFT_OUT: usize = 5;
    let places: Vec<(usize, usize)> = part.places(field).filter(|at| field.values[*at] > 0.35).map(|at| (at % field.width, at / field.width)).collect();
    let most = |f: fn(&(usize, usize)) -> usize| (places.iter().map(f).min().unwrap_or(0), places.iter().map(f).max().unwrap_or(0));
    let ((left, right), (top, bottom)) = (most(|p| p.0), most(|p| p.1));
    if right - left <= 30 * (bottom - top + 1) {
        return None;
    }
    let covers = |x: usize, y: usize| if part.places(field).any(|at| at == y * field.width + x) { field.at(x, y) } else { 0.0 };
    let (mut high, mut middle) = (0.0, 0.0);
    for y in part.top..part.top + part.is_in.height {
        let columns = left + LEFT_OUT..right + 1 - LEFT_OUT;
        let row = columns.clone().map(|x| field.at(x, y)).sum::<f64>() / columns.len() as f64;
        high += row;
        middle += row * (y as f64 + 0.5);
    }
    let above = middle / high - high / 2.0;
    let end = |x: usize| (above as usize - 1..above as usize + 3).map(|y| covers(x, y)).fold(0.0, f64::max);
    let (from, to) = (left as f64 + 1.0 - end(left), right as f64 + end(right));
    let corners = [[from, above], [to, above], [to, above + high], [from, above + high]];
    Some((0..4).map(|i| Piece::Line([corners[i], corners[(i + 1) % 4]])).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use duck_settings::Preset;

    const YELLOW: [u8; 3] = [250, 230, 10];
    const BLUE: [u8; 3] = [5, 130, 195];
    const WHITE: [u8; 3] = [255; 3];

    /// Made as those of the disc are, but with nothing of them: a letter with a rim on a yellow plate, one without, a line below, and small print.
    fn made() -> Texture {
        let [width, height] = SIZE;
        let mut rgba = [0, 0, 0, 255].repeat((width * height) as usize);
        let mut fill = |[left, top, right, bottom]: [u32; 4], color: [u8; 3]| {
            for y in top..bottom {
                for x in left..right {
                    let at = ((y * width + x) * 4) as usize;
                    rgba[at..at + 3].copy_from_slice(&color);
                }
            }
        };
        fill([100, 100, 500, 300], YELLOW);
        fill([147, 137, 253, 253], WHITE);
        fill([150, 140, 250, 250], BLUE);
        fill([350, 140, 450, 250], BLUE);
        fill([100, 60, 500, 62], BLUE);
        fill([200, 400, 210, 410], WHITE);
        // The word above: a thin stroke with a soft edge.
        fill([280, 20, 284, 50], [1, 40, 60]);
        fill([281, 21, 283, 49], BLUE);
        Texture { width, height, rgba, key: None }
    }

    fn at(t: &Texture, x: u32, y: u32) -> [u8; 3] {
        let at = ((y * t.width + x) * 4) as usize;
        [t.rgba[at], t.rgba[at + 1], t.rgba[at + 2]]
    }

    #[test]
    fn a_title_is_drawn_in_any_size_with_its_own_colours() {
        let title = Title::of(&made()).unwrap();
        for rows in [480, 720, 1080, 1440] {
            let drawn = title.drawn(rows);
            assert_eq!([drawn.width, drawn.height, drawn.rgba.len() as u32], [rows * 4 / 3, rows, rows * rows * 4 / 3 * 4]);
            let color = |x: u32, y: u32| at(&drawn, x * rows / 480, y * rows / 480);
            let seen = [(120, 120), (200, 200), (400, 200), (300, 61), (205, 405), (50, 50), (300, 350)].map(|(x, y)| color(x, y));
            assert_eq!(seen, [YELLOW, BLUE, BLUE, BLUE, WHITE, [0; 3], [0; 3]], "{rows}");
            // Between pixels it is made larger by curves, which go a little beyond a thin stroke.
            assert!(color(282, 35).iter().zip(BLUE).all(|(a, b)| a.abs_diff(b) < 24), "{:?}", color(282, 35));
            // The rim, three wide, is there and not the other letter's.
            assert_eq!((at(&drawn, 148 * rows / 480 + rows / 480 / 2, rows * 200 / 480), color(347, 200)), (WHITE, YELLOW), "{rows}");
        }
    }

    #[test]
    fn the_word_above_is_the_discs_own() {
        let picture = made();
        let drawn = Title::of(&picture).unwrap().drawn(480);
        for (x, y) in (270..295).flat_map(|x| (10..58).map(move |y| (x, y))) {
            assert_eq!(at(&drawn, x, y), at(&picture, x, y), "{x} {y}");
        }
    }

    #[test]
    fn a_word_that_touches_the_name_still_is_no_part_of_it() {
        let mut picture = made();
        for (x, y) in (281..283).flat_map(|x| (30..100).map(move |y| (x, y))).filter(|(_, y)| !(56..66).contains(y)) {
            let at = (y * 640 + x) * 4;
            picture.rgba[at..at + 3].copy_from_slice(&BLUE);
        }
        // The line in between is left out here.
        picture.rgba[56 * 640 * 4..66 * 640 * 4].copy_from_slice(&[0, 0, 0, 255].repeat(640 * 10));
        for (x, y) in (281..283).flat_map(|x| (56..66).map(move |y| (x, y))) {
            let at = (y * 640 + x) * 4;
            picture.rgba[at..at + 3].copy_from_slice(&BLUE);
        }
        let drawn = Title::of(&picture).unwrap().drawn(480);
        for (x, y) in (270..295).flat_map(|x| (10..95).map(move |y| (x, y))) {
            assert_eq!(at(&drawn, x, y), at(&picture, x, y), "{x} {y}");
        }
        assert_eq!((at(&drawn, 200, 102), at(&drawn, 282, 104)), (YELLOW, YELLOW));
    }

    #[test]
    fn other_pictures_stay_what_they_are() {
        let mut picture = made();
        for (at, p) in picture.rgba.chunks_exact_mut(4).enumerate().filter(|p| p.0 / 640 < 300 && p.0 % 3 == 0) {
            p[..3].copy_from_slice(&[180, (at % 100) as u8 + 60, 120]);
        }
        assert!(Title::of(&picture).is_none(), "other colours");
        let grey = Texture { rgba: [90, 90, 90, 255].repeat(640 * 480), ..made() };
        assert!(Title::of(&grey).is_none());
        assert!(Title::of(&Texture { width: 320, height: 960, ..made() }).is_none());
    }

    #[test]
    fn it_follows_the_window_and_is_a_setting() {
        let id = TextureId(7);
        assert!(Titles::new(&Settings::new(Preset::Original)).instead_of(id, &made(), 1080).is_none());
        let mut titles = Titles::new(&Settings::new(Preset::Modern));
        assert_eq!(titles.instead_of(id, &made(), 1080).unwrap().height, 1080);
        assert!(titles.fit(1080).is_none());
        assert_eq!(titles.fit(300).map(|(i, t)| (i, t.height)), Some((id, 480)));
        titles.forget();
        assert!(titles.fit(1440).is_none());
    }
}
