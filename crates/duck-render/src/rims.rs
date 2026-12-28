//! Dark rims around shapes that were cut out of a black ground.

use duck_seam::Texture;

/// Many shapes were painted with smooth edges on a black ground that is the key colour. That leaves a rim of texels that are the colour beside
/// them mixed with the ground. They get that colour.
///
/// Lines that were painted dark look much the same, but are not to be lost. So a texel only counts as mixed if it
/// - is clearly darker than the shape beside it, also where that gets darker towards its edge,
/// - has the same colour otherwise, and
/// - is not part of a line: a mixture changes from texel to texel, by how much of each the shape covers, a line stays as it is.
///   Where a shape is dark nearly all around, and most of that is a line, all of it is: an outline can be soft in places.
///
/// What could be either stays as it was painted.
pub fn without_dark_rims(texture: &Texture, key: [u8; 3]) -> Vec<u8> {
    /// A brighter ground leaves no dark rims.
    const DARK: u8 = 32;
    /// So bright are mixed texels at most, as a part of the shape beside them.
    const SHARE: f32 = 0.7;
    /// How far a channel may be from the shape's colour made darker, as a part of the shape's brightest channel.
    const OTHER_COLOR: f32 = 0.08;
    /// That many texels near a line that belong to it make another one part of it.
    const BESIDE_A_LINE: usize = 2;
    /// That part of the dark texels around a shape makes the others an outline, too.
    const OUTLINED: f32 = 0.7;
    /// An outline goes around: that part of the edge is dark at least. In grass, only single blades end in a dark line.
    const AROUND_IT: f32 = 0.4;
    let mut out = texture.rgba.clone();
    if key.iter().any(|c| *c > DARK) {
        return out;
    }
    let edge = Edge::new(texture, key);
    let mixed_with = |i: usize| {
        let (way, inner) = AROUND.map(|way| (way, edge.beside(i, way))).into_iter().max_by_key(|(_, n)| edge.brightness(*n))?;
        let behind = edge.beside(inner, way);
        let [own, inner_one, behind_it] = [i, inner, behind].map(|i| edge.brightness(i) as f32);
        // As bright as the shape would be here if it went on getting darker.
        let expected = inner_one.min(2.0 * inner_one - behind_it);
        let part = own / inner_one;
        let brightest = f32::from(edge.brightest_channel(inner));
        let is_same_color = (0..3).all(|c| {
            let [own, inner] = [i, inner].map(|i| f32::from(edge.texels[i][c]));
            (own - inner * part).abs() <= (OTHER_COLOR * brightest).max(LEAST)
        });
        (!edge.is_hole(behind) && own < SHARE * expected && is_same_color).then_some(inner)
    };
    let mixed: Vec<Option<usize>> = (0..edge.texels.len()).map(|i| if edge.is_edge[i] { mixed_with(i) } else { None }).collect();
    let is_line = edge.lines();
    let is_painted = |i: usize| {
        let near = (-2..=2).flat_map(|dy| (-2..=2).map(move |dx| (dx, dy))).filter(|way| *way != (0, 0)).map(|way| edge.beside(i, way));
        is_line[i] || near.filter(|n| is_line[*n] && mixed[*n].is_some()).count() >= BESIDE_A_LINE
    };
    for around_a_shape in edge.together(|_, _| true) {
        let edges = around_a_shape.len();
        let dark: Vec<_> = around_a_shape.into_iter().filter_map(|i| Some((i, mixed[i]?, is_painted(i)))).collect();
        let painted = dark.iter().filter(|d| d.2).count();
        if painted as f32 >= OUTLINED * dark.len() as f32 && dark.len() as f32 >= AROUND_IT * edges as f32 {
            continue;
        }
        for (i, inner, _) in dark.into_iter().filter(|d| !d.2) {
            out[i * 4..i * 4 + 3].copy_from_slice(&edge.texels[inner][..3]);
        }
    }
    out
}

const AROUND: [(isize, isize); 8] = [(0, 1), (0, -1), (1, 0), (-1, 0), (1, 1), (1, -1), (-1, 1), (-1, -1)];

/// Smaller differences come from the few colours of the pictures.
const LEAST: f32 = 3.0;

struct Edge<'a> {
    size: [usize; 2],
    texels: &'a [[u8; 4]],
    key: [u8; 3],
    /// Solid with a hole beside it.
    is_edge: Vec<bool>,
}

impl<'a> Edge<'a> {
    fn new(texture: &'a Texture, key: [u8; 3]) -> Self {
        let size = [texture.width as usize, texture.height as usize];
        let mut new = Self { size, texels: texture.rgba.as_chunks::<4>().0, key, is_edge: vec![] };
        new.is_edge = (0..new.texels.len()).map(|i| !new.is_hole(i) && AROUND.iter().any(|way| new.is_hole(new.beside(i, *way)))).collect();
        new
    }

    /// The picture goes on beyond its edges.
    fn beside(&self, i: usize, (dx, dy): (isize, isize)) -> usize {
        let [w, h] = self.size;
        (i / w).wrapping_add_signed(dy).wrapping_add(h) % h * w + (i % w).wrapping_add_signed(dx).wrapping_add(w) % w
    }

    fn is_hole(&self, i: usize) -> bool {
        self.texels[i][..3] == self.key
    }

    fn brightness(&self, i: usize) -> u32 {
        self.texels[i][..3].iter().map(|c| u32::from(*c)).sum()
    }

    fn brightest_channel(&self, i: usize) -> u8 {
        self.texels[i][..3].iter().copied().max().unwrap_or(0)
    }

    /// Which texels of the edge hang together with others of nearly their colour.
    fn lines(&self) -> Vec<bool> {
        /// How far channels may be apart, as a part of the brightest beside them.
        const ALIKE: f32 = 0.08;
        /// Mixtures are alike by chance, but seldom so many in a row.
        const TEXELS: usize = 5;
        let inner: Vec<u8> = (0..self.texels.len()).map(|i| AROUND.iter().map(|way| self.brightest_channel(self.beside(i, *way))).max().unwrap_or(0)).collect();
        let are_alike = |a: usize, b: usize| {
            let apart = (0..3).map(|c| self.texels[a][c].abs_diff(self.texels[b][c])).max().unwrap_or(0);
            f32::from(apart) <= (ALIKE * f32::from(inner[a].max(inner[b]))).max(LEAST)
        };
        let mut is_line = vec![false; self.texels.len()];
        self.together(are_alike).into_iter().filter(|t| t.len() >= TEXELS).flatten().for_each(|i| is_line[i] = true);
        is_line
    }

    /// The texels of the edge in groups that hang together, from one to the next where `goes_on` says so.
    fn together(&self, goes_on: impl Fn(usize, usize) -> bool) -> Vec<Vec<usize>> {
        let (mut all, mut was_seen) = (vec![], vec![false; self.texels.len()]);
        for first in (0..self.texels.len()).filter(|i| self.is_edge[*i]) {
            if std::mem::replace(&mut was_seen[first], true) {
                continue;
            }
            let (mut group, mut at) = (vec![first], 0);
            while let Some(&one) = group.get(at) {
                for next in AROUND.map(|way| self.beside(one, way)) {
                    if self.is_edge[next] && !was_seen[next] && goes_on(one, next) {
                        was_seen[next] = true;
                        group.push(next);
                    }
                }
                at += 1;
            }
            all.push(group);
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEAF: [u8; 3] = [40, 200, 80];

    /// A disc of one colour on black, its outermost texels as `edge` makes them out of the part that the disc covers.
    fn disc(edge: impl Fn(f32) -> [u8; 3]) -> Texture {
        let covered = |i: u32| {
            let inside = (0..256).filter(|s| ((i % 32) as f32 + (s % 16) as f32 / 16.0 - 16.2).hypot((i / 32) as f32 + (s / 16) as f32 / 16.0 - 15.7) < 11.3);
            inside.count() as f32 / 256.0
        };
        let rgba = (0..32 * 32).flat_map(|i| {
            let [r, g, b] = match covered(i) {
                0.0 => [0; 3],
                1.0 => LEAF,
                part => edge(part),
            };
            [r, g, b, 255]
        });
        Texture { width: 32, height: 32, rgba: rgba.collect(), key: Some([0; 3]) }
    }

    fn mixed(color: [u8; 3], part: f32) -> [u8; 3] {
        color.map(|c| (f32::from(c) * part).round() as u8)
    }

    /// How many texels are there and clearly darker than the leaf.
    fn dark(rgba: &[u8]) -> usize {
        rgba.as_chunks::<4>().0.iter().filter(|t| t[..3] != [0; 3] && t[1] < 130).count()
    }

    #[test]
    fn a_smooth_edge_on_black_gets_clean() {
        let texture = disc(|part| mixed(LEAF, part));
        let (before, after) = (dark(&texture.rgba), dark(&without_dark_rims(&texture, [0; 3])));
        assert!(before > 30 && after * 5 <= before, "{after} of {before} dark texels are left");
    }

    #[test]
    fn painted_lines_stay() {
        // A dark one in the colour of the shape, one in another colour, and one that is not quite even.
        for line in [[8, 40, 16], [10, 30, 90]] {
            let texture = disc(|_| line);
            assert_eq!(without_dark_rims(&texture, [0; 3]), texture.rgba, "{line:?}");
        }
        let texture = disc(|part| mixed(LEAF, 0.3 + 0.05 * part));
        assert_eq!(without_dark_rims(&texture, [0; 3]), texture.rgba);
    }

    #[test]
    fn an_outline_that_gets_soft_stays_whole() {
        // Sharp above, and at the lowest texels mixed with the ground.
        let from = |first_soft: usize| {
            let (mut sharp, soft) = (disc(|_| [8, 40, 16]), disc(|part| mixed(LEAF, part)));
            sharp.rgba[first_soft * 32 * 4..].copy_from_slice(&soft.rgba[first_soft * 32 * 4..]);
            sharp
        };
        let texture = from(25);
        assert_ne!(texture.rgba, from(32).rgba);
        assert_eq!(without_dark_rims(&texture, [0; 3]), texture.rgba);
        // A line at one end of a shape that is bright all around is no outline: what is mixed beside it goes, the line stays.
        let texture = {
            let (mut line, mut soft, bright) = (disc(|_| [8, 40, 16]), disc(|part| mixed(LEAF, part)), disc(|_| LEAF));
            soft.rgba[10 * 32 * 4..].copy_from_slice(&bright.rgba[10 * 32 * 4..]);
            line.rgba[8 * 32 * 4..].copy_from_slice(&soft.rgba[8 * 32 * 4..]);
            line
        };
        let out = without_dark_rims(&texture, [0; 3]);
        assert_eq!(out[..7 * 32 * 4], texture.rgba[..7 * 32 * 4]);
        assert!(dark(&out[8 * 32 * 4..]) < dark(&texture.rgba[8 * 32 * 4..]));
        // A short piece of a line makes no outline of a dirty rim.
        let texture = from(8);
        let (before, after) = (dark(&texture.rgba), dark(&without_dark_rims(&texture, [0; 3])));
        assert!(after * 2 < before, "{after} of {before} dark texels are left");
    }

    #[test]
    fn a_rim_of_another_colour_never_takes_the_shape_s() {
        let texture = disc(|part| mixed([200, 60, 40], part));
        let out = without_dark_rims(&texture, [0; 3]);
        // Nearly black has no colour that anybody could tell.
        let red = |rgba: &[u8]| rgba.as_chunks::<4>().0.iter().map(|t| t[0] > t[1]).collect::<Vec<_>>();
        let (before, after) = (red(&texture.rgba), red(&out));
        let clear = texture.rgba.as_chunks::<4>().0.iter().map(|t| t[0].max(t[1]) >= 40);
        assert!(clear.zip(before.into_iter().zip(after)).all(|(is_clear, (before, after))| !is_clear || before == after));
    }

    /// From left to right it gets darker step by step, up to the hole.
    #[test]
    fn shading_towards_the_edge_stays() {
        let row = [200u8, 200, 160, 110, 60, 0, 0, 200].map(|g| [0, g, 0, 255]).concat();
        // Uneven, so that it is no line.
        let rgba: Vec<u8> = (0..8).flat_map(|y| row.iter().enumerate().map(move |(i, c)| if i == 17 { c - 9 * (y % 3) } else { *c }).collect::<Vec<_>>()).collect();
        let texture = Texture { width: 8, height: 8, rgba, key: Some([0; 3]) };
        assert_eq!(without_dark_rims(&texture, [0; 3]), texture.rgba);
    }

    #[test]
    fn thin_shapes_and_other_grounds_stay() {
        let blade: Vec<u8> = (0..64).flat_map(|i| [0, if i % 8 == 3 { 90 + i as u8 } else { 0 }, 0, 255]).collect();
        let texture = Texture { width: 8, height: 8, rgba: blade, key: Some([0; 3]) };
        assert_eq!(without_dark_rims(&texture, [0; 3]), texture.rgba);
        let texture = disc(|part| mixed(LEAF, part));
        assert_eq!(without_dark_rims(&texture, [255, 0, 255]), texture.rgba);
    }

    #[test]
    fn tiny_pictures_are_no_trouble() {
        for (width, height) in [(1, 1), (2, 1), (1, 3), (2, 2)] {
            let rgba = (0..width * height).flat_map(|i| [i as u8 * 60, 0, 0, 255]).collect();
            without_dark_rims(&Texture { width, height, rgba, key: Some([0; 3]) }, [0; 3]);
        }
    }
}
