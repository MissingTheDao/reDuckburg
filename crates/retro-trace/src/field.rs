//! How much of each pixel something covers, and what can be done with that.

/// Rows from top to bottom, each from left to right. 0 is nothing, 1 the whole pixel.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub width: usize,
    pub height: usize,
    pub values: Vec<f64>,
}

impl Field {
    pub fn new(width: usize, height: usize) -> Self {
        Self { width, height, values: vec![0.0; width * height] }
    }

    pub fn at(&self, x: usize, y: usize) -> f64 {
        self.values[y * self.width + x]
    }

    pub fn map(&self, f: impl Fn(f64) -> f64) -> Self {
        Self { values: self.values.iter().map(|v| f(*v)).collect(), ..*self }
    }

    pub fn with(&self, other: &Self, f: impl Fn(f64, f64) -> f64) -> Self {
        assert_eq!((self.width, self.height), (other.width, other.height));
        Self { values: self.values.iter().zip(&other.values).map(|(a, b)| f(*a, *b)).collect(), ..*self }
    }

    pub fn sum(&self) -> f64 {
        self.values.iter().sum()
    }

    /// The largest value in a square of this many pixels to each side.
    pub fn largest_near(&self, reach: usize) -> Self {
        self.near(reach, |a, b| if b > a { b } else { a })
    }

    pub fn smallest_near(&self, reach: usize) -> Self {
        self.near(reach, |a, b| if b < a { b } else { a })
    }

    fn near(&self, reach: usize, pick: impl Fn(f64, f64) -> f64) -> Self {
        let (w, h) = (self.width, self.height);
        let mut across = self.clone();
        for (row, out) in self.values.chunks_exact(w).zip(across.values.chunks_exact_mut(w)) {
            for by in 1..=reach.min(w - 1) {
                out.iter_mut().zip(&row[by..]).for_each(|(o, v)| *o = pick(*o, *v));
                out[by..].iter_mut().zip(row).for_each(|(o, v)| *o = pick(*o, *v));
            }
        }
        let mut all = across.clone();
        for by in 1..=reach.min(h - 1) {
            all.values.iter_mut().zip(&across.values[by * w..]).for_each(|(o, v)| *o = pick(*o, *v));
            all.values[by * w..].iter_mut().zip(&across.values).for_each(|(o, v)| *o = pick(*o, *v));
        }
        all
    }

    /// Numbers for the parts that hang together, over the edges of their pixels, where more than `least` is covered: 1 and up, 0 for none of them.
    /// Gives how many there are, too.
    pub fn parts(&self, least: f64) -> (Vec<u32>, u32) {
        let mut parts = vec![0; self.values.len()];
        let (mut count, mut open) = (0, vec![]);
        for start in 0..parts.len() {
            if self.values[start] <= least || parts[start] != 0 {
                continue;
            }
            count += 1;
            parts[start] = count;
            open.push(start);
            while let Some(at) = open.pop() {
                let (x, y) = (at % self.width, at / self.width);
                let beside = [(y + 1 < self.height, at + self.width), (y > 0, at.wrapping_sub(self.width)), (x + 1 < self.width, at + 1), (x > 0, at.wrapping_sub(1))];
                for (_, next) in beside.into_iter().filter(|b| b.0) {
                    if self.values[next] > least && parts[next] == 0 {
                        parts[next] = count;
                        open.push(next);
                    }
                }
            }
        }
        (parts, count)
    }

    /// Columns and rows from the first to behind the last that has anything.
    pub fn bounds(&self) -> Option<[usize; 4]> {
        let rows: Vec<usize> = (0..self.height).filter(|y| self.values[y * self.width..(y + 1) * self.width].iter().any(|v| *v > 0.0)).collect();
        let columns: Vec<usize> = (0..self.width).filter(|x| rows.iter().any(|y| self.at(*x, *y) > 0.0)).collect();
        Some([*columns.first()?, *rows.first()?, columns.last()? + 1, rows.last()? + 1])
    }

    /// Cut out, with this much around it. Beyond the edge of the picture everything goes on as at the edge.
    pub(crate) fn cut(&self, [left, top, right, bottom]: [usize; 4], around: usize) -> Self {
        let mut cut = Self::new(right - left + 2 * around, bottom - top + 2 * around);
        for y in 0..cut.height {
            let from = (top + y).saturating_sub(around).min(self.height - 1);
            for x in 0..cut.width {
                cut.values[y * cut.width + x] = self.at((left + x).saturating_sub(around).min(self.width - 1), from);
            }
        }
        cut
    }

    /// Weights are the same in both directions.
    pub(crate) fn blurred(&self, by: f64) -> Self {
        let reach = ((3.0 * by + 0.5) as i64).max(1);
        let weights: Vec<f64> = (-reach..=reach).map(|i| (-(i * i) as f64 / (2.0 * by * by)).exp()).collect();
        let sum: f64 = weights.iter().sum();
        let at_edge = |i: i64, size: usize| i.clamp(0, size as i64 - 1) as usize;
        let mut turned = Self::new(self.width, self.height);
        for y in 0..self.height {
            for x in 0..self.width {
                let near = (-reach..=reach).zip(&weights).map(|(i, w)| w * self.at(x, at_edge(y as i64 + i, self.height)));
                turned.values[y * self.width + x] = near.sum::<f64>() / sum;
            }
        }
        let mut all = Self::new(self.width, self.height);
        for y in 0..self.height {
            for x in 0..self.width {
                let near = (-reach..=reach).zip(&weights).map(|(i, w)| w * turned.at(at_edge(x as i64 + i, self.width), y));
                all.values[y * self.width + x] = near.sum::<f64>() / sum;
            }
        }
        all
    }

    /// In another size, by cubic curves through the pixels. Only for larger ones.
    pub fn enlarged(&self, width: usize, height: usize) -> Self {
        let columns = weights(self.width, width);
        let mut wide = Self::new(width, self.height);
        // Rows with nothing in them add nothing.
        let has_any: Vec<bool> = self.values.chunks_exact(self.width).map(|row| row.iter().any(|v| *v != 0.0)).collect();
        for ((row, out), _) in self.values.chunks_exact(self.width).zip(wide.values.chunks_exact_mut(width)).zip(&has_any).filter(|r| *r.1) {
            for (out, (first, weights)) in out.iter_mut().zip(&columns) {
                *out = weights.iter().zip(&row[*first..]).map(|(w, v)| w * v).sum();
            }
        }
        let mut all = Self::new(width, height);
        let rows = weights(self.height, height);
        let work = |out: &mut [f64], rows: &[(usize, Vec<f64>)]| {
            for (out, (first, weights)) in out.chunks_exact_mut(width).zip(rows) {
                let from = wide.values[first * width..].chunks_exact(width).zip(&has_any[*first..]);
                for (weight, (row, _)) in weights.iter().zip(from).filter(|r| *r.1 .1) {
                    out.iter_mut().zip(row).for_each(|(o, v)| *o += weight * v);
                }
            }
        };
        let share = share_of(height);
        std::thread::scope(|threads| {
            for (out, rows) in all.values.chunks_mut(share * width).zip(rows.chunks(share)) {
                threads.spawn(move || work(out, rows));
            }
        });
        all
    }
}

/// So many of these rows are done by one thread.
fn share_of(rows: usize) -> usize {
    const MOST: usize = 4;
    rows.div_ceil(std::thread::available_parallelism().map_or(1, usize::from).min(MOST)).max(1)
}

/// For each new pixel the first of the old ones that it takes something from, and how much of each.
fn weights(from: usize, to: usize) -> Vec<(usize, Vec<f64>)> {
    const REACH: f64 = 2.0;
    let cubic = |x: f64| {
        let x = x.abs();
        match x {
            _ if x < 1.0 => (1.5 * x - 2.5) * x * x + 1.0,
            _ if x < 2.0 => ((-0.5 * x + 2.5) * x - 4.0) * x + 2.0,
            _ => 0.0,
        }
    };
    let part = from as f64 / to as f64;
    let of = |i: usize| {
        let middle = (i as f64 + 0.5) * part;
        let first = (middle - REACH + 0.5).max(0.0) as usize;
        let behind = ((middle + REACH + 0.5) as usize).min(from);
        let mut all: Vec<f64> = (first..behind).map(|x| cubic(x as f64 + 0.5 - middle)).collect();
        let sum: f64 = all.iter().sum();
        all.iter_mut().for_each(|w| *w /= sum);
        (first, all)
    };
    (0..to).map(of).collect()
}

/// How much of each of these colours is in every pixel: the nearest mixture of at most three of them. Fewer are taken if that is hardly further off.
pub fn unmix(width: usize, height: usize, pixels: &[[u8; 3]], colors: &[[f64; 3]]) -> Vec<Field> {
    let share = share_of(height);
    let parts: Vec<Vec<Field>> = std::thread::scope(|threads| {
        let work: Vec<_> = pixels.chunks(share * width).map(|part| threads.spawn(move || unmix_rows(width, part.len() / width, part, colors))).collect();
        work.into_iter().map(|w| w.join().expect("it only counts")).collect()
    });
    let whole = |i: usize| Field { width, height, values: parts.iter().flat_map(|p| &p[i].values).copied().collect() };
    (0..colors.len()).map(whole).collect()
}

fn unmix_rows(width: usize, height: usize, pixels: &[[u8; 3]], colors: &[[f64; 3]]) -> Vec<Field> {
    /// What one more colour has to bring, in squares of steps of 255.
    const ANOTHER: f64 = 40.0;
    let mut fields = vec![Field::new(width, height); colors.len()];
    let n = colors.len();
    // How many of the three count.
    let mut sets: Vec<([usize; 3], usize)> = (0..n).map(|a| ([a, 0, 0], 1)).collect();
    sets.extend((0..n).flat_map(|a| (a + 1..n).map(move |b| ([a, b, 0], 2))));
    sets.extend((0..n).flat_map(|a| (a + 1..n).flat_map(move |b| (b + 1..n).map(move |c| ([a, b, c], 3)))));
    let from = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let by = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    // Neighbours are often of the same colour.
    let mut last: Option<([u8; 3], [usize; 3], [f64; 3], usize)> = None;
    for (at, pixel) in pixels.iter().enumerate() {
        if last.as_ref().is_none_or(|l| l.0 != *pixel) {
            let color = pixel.map(f64::from);
            let (mut best, mut shares) = (f64::INFINITY, ([0; 3], [0.0; 3], 0));
            for (set, count) in &sets {
                let first = colors[set[0]];
                let to = from(color, first);
                let mixture = match set[..*count] {
                    [_] => [1.0, 0.0, 0.0],
                    [_, b] => {
                        let d = from(colors[b], first);
                        let share = by(d, to) / by(d, d);
                        [1.0 - share, share, 0.0]
                    }
                    [_, b, c] => {
                        let (d, e) = (from(colors[b], first), from(colors[c], first));
                        let (dd, de, ee, dt, et) = (by(d, d), by(d, e), by(e, e), by(d, to), by(e, to));
                        let whole = dd * ee - de * de;
                        let (s, t) = ((dt * ee - et * de) / whole, (et * dd - dt * de) / whole);
                        [1.0 - s - t, s, t]
                    }
                    _ => unreachable!("at most three"),
                };
                if !mixture.iter().all(|s| *s >= -1e-6) {
                    continue;
                }
                let mut left = color;
                for (share, i) in mixture.iter().zip(set).take(*count) {
                    left = from(left, colors[*i].map(|c| c * share));
                }
                let misses = by(left, left) + (count - 1) as f64 * ANOTHER;
                if misses < best {
                    (best, shares) = (misses, (*set, mixture, *count));
                }
            }
            last = Some((*pixel, shares.0, shares.1, shares.2));
        }
        let (_, set, mixture, count) = last.as_ref().expect("just made");
        for (i, share) in set.iter().zip(mixture).take(*count) {
            fields[*i].values[at] = *share;
        }
    }
    fields
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pixel_is_taken_apart() {
        let colors = [[0.0; 3], [255.0; 3], [250.0, 230.0, 0.0]];
        let fields = unmix(4, 1, &[[0, 0, 0], [128, 128, 128], [250, 230, 0], [125, 115, 0]], &colors);
        let shares: Vec<Vec<f64>> = (0..4).map(|x| fields.iter().map(|f| (f.at(x, 0) * 100.0).round() / 100.0).collect()).collect();
        assert_eq!(shares, [[1.0, 0.0, 0.0], [0.5, 0.5, 0.0], [0.0, 0.0, 1.0], [0.5, 0.0, 0.5]]);
    }

    #[test]
    fn a_flat_field_stays_flat_and_parts_hang_together_over_edges() {
        let flat = Field { width: 3, height: 3, values: vec![0.7; 9] };
        for made in [flat.blurred(0.5), flat.enlarged(12, 12), flat.cut([0, 0, 3, 3], 4)] {
            assert!(made.values.iter().all(|v| (v - 0.7).abs() < 1e-12), "{made:?}");
        }
        let two = Field { width: 3, height: 2, values: vec![1.0, 0.0, 1.0, 0.0, 1.0, 1.0] };
        assert_eq!(two.parts(0.5), (vec![1, 0, 2, 0, 2, 2], 2));
        assert_eq!(two.bounds(), Some([0, 0, 3, 2]));
        assert_eq!(two.largest_near(1).values, [1.0; 6]);
        assert_eq!(two.smallest_near(1).values, [0.0; 6]);
    }
}
