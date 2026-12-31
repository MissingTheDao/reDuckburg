//! Pictures that are cut out along a line, made larger with a clean edge: letters, numbers and symbols that the game shows larger than they are.
//!
//! On the disc an edge is a staircase of whole pixels. The line that runs through it is found and drawn at the new size. What is inside is only made larger.

use duck_seam::{Assets, Texture};
use duck_settings::Settings;
use osp_engine::draw::TextureId;
use retro_trace::{outline, Field, Pen, Piece, Shape};

/// For an edge that is a staircase. Its steps are half a pixel off the line that is meant, to both sides.
const STAIRS: Pen = Pen { strays: 0.45, arm: 3.4, corner: 42.0, least: 3.0, reach: 1.4, soft: 2.0, blur: 0.8, spot: 130.0 };
/// For one whose pixels say how much of them is covered.
const SMOOTH: Pen = Pen { strays: 0.3, arm: 3.0, corner: 38.0, least: 0.8, reach: 1.2, soft: 1.5, blur: 0.35, spot: 60.0 };

/// The signs of all levels so far. They bring the same ones, so each is drawn once.
pub struct Signs {
    is_on: bool,
    made: Vec<(Texture, Option<Texture>)>,
    /// Of this level: which one is which.
    now: Vec<(TextureId, usize)>,
}

impl Signs {
    pub fn new(settings: &Settings) -> Self {
        Self { is_on: settings.clean_signs, made: vec![], now: vec![] }
    }

    /// Before the pictures of a level are loaded.
    pub fn prepare(&mut self, assets: &Assets) {
        /// Enough for more than two and a half thousand rows on the screen: the largest are shown an eleventh as high as that.
        const TIMES: u32 = 4;
        self.now.clear();
        let signs = assets.textures.iter().filter(|t| self.is_on && assets.signs.contains(&t.0));
        let mut new: Vec<&Texture> = vec![];
        for (id, picture) in signs {
            let known = self.made.iter().map(|m| &m.0).chain(new.iter().copied()).position(|p| p == picture);
            let at = known.unwrap_or(self.made.len() + new.len());
            if known.is_none() {
                new.push(picture);
            }
            self.now.push((*id, at));
        }
        if new.is_empty() {
            return;
        }
        let threads = std::thread::available_parallelism().map_or(1, usize::from).min(8);
        let share = new.len().div_ceil(threads);
        let made: Vec<_> = std::thread::scope(|scope| {
            let work: Vec<_> = new.chunks(share).map(|part| scope.spawn(move || part.iter().map(|p| ((*p).clone(), larger(p, TIMES))).collect::<Vec<_>>())).collect();
            work.into_iter().flat_map(|w| w.join().expect("it only draws")).collect()
        });
        self.made.extend(made);
    }

    /// What to load in the place of this picture. `None`: itself.
    pub fn instead_of(&self, id: TextureId) -> Option<&Texture> {
        let (_, at) = self.now.iter().find(|n| n.0 == id)?;
        self.made[*at].1.as_ref()
    }
}

/// So many times as large. `None`: nothing is cut out of it.
pub fn larger(picture: &Texture, times: u32) -> Option<Texture> {
    let (width, height) = (picture.width as usize, picture.height as usize);
    let cover = Field { width, height, values: picture.rgba.chunks_exact(4).map(|p| f64::from(p[3]) / 255.0).collect() };
    if picture.key.is_some() || cover.values.iter().all(|v| *v > 0.5) || cover.values.iter().all(|v| *v < 0.5) {
        return None;
    }
    let (wide, high, scale) = (width * times as usize, height * times as usize, f64::from(times));
    let edge = Shape::new(&around(&cover), [scale; 2]).filled(wide, high);
    let inside = colors_beyond_the_edge(picture, &cover);
    let parts = [0, 1, 2].map(|i| Field { width, height, values: inside.iter().map(|c| c[i]).collect() }.enlarged(wide, high));
    let byte = |v: f64| v.round().clamp(0.0, 255.0) as u8;
    let rgba = (0..wide * high).flat_map(|at| [parts[0].values[at], parts[1].values[at], parts[2].values[at], edge.values[at] * 255.0].map(byte)).collect();
    Some(Texture { width: wide as u32, height: high as u32, rgba, key: None })
}

/// The lines, also of what reaches to the edge of its picture: there is nothing beyond that.
fn around(cover: &Field) -> Vec<Vec<Piece>> {
    const ROOM: usize = 4;
    let (width, height) = (cover.width + 2 * ROOM, cover.height + 2 * ROOM);
    let mut all = Field::new(width, height);
    for (row, to) in cover.values.chunks_exact(cover.width).zip(all.values.chunks_exact_mut(width).skip(ROOM)) {
        to[ROOM..ROOM + cover.width].copy_from_slice(row);
    }
    let back = |p: [f64; 2]| p.map(|c| c - ROOM as f64);
    let piece = |piece: Piece| match piece {
        Piece::Line(p) => Piece::Line(p.map(back)),
        Piece::Curve(p) => Piece::Curve(p.map(back)),
    };
    // An edge of stairs has whole pixels only.
    let between = cover.values.iter().filter(|v| (0.1..0.9).contains(*v)).count();
    let lies_beside = (0..cover.values.len() - 1).filter(|i| (cover.values[*i] > 0.5) != (cover.values[i + 1] > 0.5)).count();
    let pen = if between * 2 > lies_beside { &SMOOTH } else { &STAIRS };
    outline(&all, pen).into_iter().map(|line| line.into_iter().map(piece).collect()).collect()
}

/// The colours of the inside go on beyond its edge, so that nothing of what lies outside gets into it.
fn colors_beyond_the_edge(picture: &Texture, cover: &Field) -> Vec<[f64; 3]> {
    const FURTHEST: usize = 6;
    let (width, height) = (cover.width, cover.height);
    let mut colors: Vec<[f64; 3]> = picture.rgba.chunks_exact(4).map(|p| [p[0], p[1], p[2]].map(f64::from)).collect();
    let mut is_known: Vec<bool> = cover.values.iter().map(|v| *v > 0.9).collect();
    for _ in 0..FURTHEST {
        let before = (colors.clone(), is_known.clone());
        for at in (0..width * height).filter(|at| !before.1[*at]) {
            let (x, y) = (at % width, at / width);
            let near = (y.saturating_sub(1)..(y + 2).min(height)).flat_map(|v| (x.saturating_sub(1)..(x + 2).min(width)).map(move |u| v * width + u));
            let near: Vec<usize> = near.filter(|n| before.1[*n]).collect();
            if !near.is_empty() {
                colors[at] = [0, 1, 2].map(|i| near.iter().map(|n| before.0[*n][i]).sum::<f64>() / near.len() as f64);
                is_known[at] = true;
            }
        }
    }
    colors
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_round_picture_gets_a_round_edge_and_keeps_its_colour() {
        let is_in = |x: usize, y: usize| (x as f64 - 31.5).hypot(y as f64 - 31.5) < 24.0;
        let rgba = (0..64 * 64).flat_map(|i| if is_in(i % 64, i / 64) { [250, 120, 0, 255] } else { [0, 0, 255, 0] }).collect();
        let large = larger(&Texture { width: 64, height: 64, rgba, key: None }, 4).unwrap();
        assert_eq!((large.width, large.height), (256, 256));
        for (at, p) in large.rgba.chunks_exact(4).enumerate() {
            let far = ((at % 256) as f64 - 127.5).hypot((at / 256) as f64 - 127.5) / 4.0;
            assert!(p[3] == 0 || p[0] > 245 && p[2] < 6, "{far} {p:?}");
            assert!(if far < 23.3 { p[3] == 255 } else { far < 24.7 || p[3] == 0 }, "{far} {p:?}");
        }
    }

    #[test]
    fn what_reaches_to_the_edge_is_whole() {
        let rgba = (0..64 * 64).flat_map(|i| if (i / 64) < 40 { [9, 9, 9, 255] } else { [0; 4] }).collect();
        let large = larger(&Texture { width: 64, height: 64, rgba, key: None }, 4).unwrap();
        let cover = |x: usize, y: usize| large.rgba[(y * 256 + x) * 4 + 3];
        assert_eq!([cover(128, 3), cover(3, 80), cover(252, 80), cover(128, 157), cover(128, 163)], [255, 255, 255, 255, 0]);
    }

    #[test]
    fn signs_are_drawn_once_and_only_they() {
        use duck_settings::Preset;
        let round = |radius: f64| Texture { width: 64, height: 64, rgba: (0..64 * 64).flat_map(|i| [255, 255, 255, if ((i % 64) as f64 - 32.0).hypot((i / 64) as f64 - 32.0) < radius { 255 } else { 0 }]).collect(), key: None };
        let [a, b, c] = [1, 2, 3].map(TextureId);
        let level = Assets { textures: vec![(a, round(20.0)), (b, round(10.0)), (c, round(5.0))], signs: vec![a, b], ..Assets::default() };
        let mut signs = Signs::new(&Settings::new(Preset::Modern));
        signs.prepare(&level);
        assert_eq!([a, b, c].map(|id| signs.instead_of(id).map(|t| t.width)), [Some(256), Some(256), None]);
        // The next level has other numbers for the same ones.
        let next = Assets { textures: vec![(c, round(20.0)), (a, round(12.0))], signs: vec![a, c], ..Assets::default() };
        let first = signs.instead_of(a).cloned();
        signs.prepare(&next);
        assert_eq!((signs.instead_of(c), signs.made.len(), signs.instead_of(b)), (first.as_ref(), 3, None));
        let mut signs = Signs::new(&Settings::new(Preset::Original));
        signs.prepare(&level);
        assert!(signs.instead_of(a).is_none());
    }

    #[test]
    fn a_whole_picture_stays() {
        assert!(larger(&Texture { width: 8, height: 8, rgba: vec![255; 256], key: None }, 4).is_none());
    }
}
