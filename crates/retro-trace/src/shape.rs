//! Drawing outlines at any size, with every pixel covered as much as they cover it.

use crate::field::Field;
use crate::pen::on_curve;
use crate::{dot, length, minus, plus, times, unit, Piece, Point};

/// Closed lines of short straight parts, in pixels of what is drawn.
pub struct Shape {
    lines: Vec<Vec<Point>>,
}

/// Rows of a pixel that are looked at, each exactly from left to right.
const ROWS: usize = 16;

impl Shape {
    /// `scale`: pixels to draw for one of the picture, to the right and down.
    pub fn new(outline: &[Vec<Piece>], scale: Point) -> Self {
        /// Pixels.
        const SHORT: f64 = 2.0;
        let there = |p: Point| [p[0] * scale[0], p[1] * scale[1]];
        let line = |pieces: &Vec<Piece>| {
            let mut points = vec![];
            for piece in pieces {
                match piece {
                    Piece::Line([a, _]) => points.push(there(*a)),
                    Piece::Curve(c) => {
                        let c = c.map(there);
                        let long: f64 = c.windows(2).map(|w| length(minus(w[1], w[0]))).sum();
                        let parts = (long / SHORT).ceil().max(4.0) as usize;
                        points.extend((0..parts).map(|i| on_curve(&c, i as f64 / parts as f64)));
                    }
                }
            }
            points.dedup_by(|a, b| length(minus(*a, *b)) < 1e-6);
            points
        };
        Self { lines: outline.iter().map(line).filter(|l| l.len() > 2).collect() }
    }

    /// How long all lines are together.
    pub fn length(&self) -> f64 {
        self.lines.iter().flat_map(|l| (0..l.len()).map(|i| length(minus(l[(i + 1) % l.len()], l[i])))).sum()
    }

    /// What is inside of an odd number of lines.
    pub fn filled(&self, width: usize, height: usize) -> Field {
        let mut field = Field::new(width, height);
        let mut crossings = vec![vec![]; height * ROWS];
        for line in &self.lines {
            for i in 0..line.len() {
                cross(line[i], line[(i + 1) % line.len()], &mut crossings);
            }
        }
        for (row, mut at) in crossings.into_iter().enumerate() {
            at.sort_by(f64::total_cmp);
            at.chunks_exact(2).for_each(|c| cover(&mut field, row, c[0], c[1]));
        }
        field
    }

    /// A border along all lines, this wide to each side of them, with sharp corners.
    pub fn border(&self, wide: f64, width: usize, height: usize) -> Field {
        const THREADS: usize = 4;
        // Each line by itself, the longest first, so that all threads have about as much to do.
        let mut lines: Vec<&Vec<Point>> = self.lines.iter().collect();
        lines.sort_by_key(|l| std::cmp::Reverse(l.len()));
        let parts: Vec<Vec<Vec<[f64; 2]>>> = std::thread::scope(|threads| {
            let work: Vec<_> = (0..THREADS).map(|i| lines.iter().skip(i).step_by(THREADS).copied().collect::<Vec<_>>()).map(|own| threads.spawn(move || spans_along(&own, wide, height))).collect();
            work.into_iter().map(|w| w.join().expect("it only draws")).collect()
        });
        let mut spans = vec![vec![]; height * ROWS];
        for part in parts {
            spans.iter_mut().zip(part).for_each(|(all, own)| all.extend(own));
        }
        let mut field = Field::new(width, height);
        for (row, mut all) in spans.into_iter().enumerate() {
            all.sort_by(|a, b| a[0].total_cmp(&b[0]));
            let mut all = all.into_iter();
            let Some(mut now) = all.next() else { continue };
            for next in all {
                if next[0] > now[1] {
                    cover(&mut field, row, now[0], now[1]);
                    now = next;
                } else {
                    now[1] = now[1].max(next[1]);
                }
            }
            cover(&mut field, row, now[0], now[1]);
        }
        field
    }
}

/// What a border along these lines covers in each row, one piece after the other.
fn spans_along(lines: &[&Vec<Point>], wide: f64, height: usize) -> Vec<Vec<[f64; 2]>> {
    /// Sharper corners are cut off.
    const SHARPEST: f64 = 3.0;
    let mut spans = vec![vec![]; height * ROWS];
    let mut part = |corners: &[Point]| {
        let from = corners.iter().map(|c| c[1]).fold(f64::MAX, f64::min);
        let to = corners.iter().map(|c| c[1]).fold(f64::MIN, f64::max);
        for row in rows(from, to, height) {
            let y = middle(row);
            let (mut left, mut right) = (f64::MAX, f64::MIN);
            for i in 0..corners.len() {
                let (a, b) = (corners[i], corners[(i + 1) % corners.len()]);
                if (a[1] <= y) != (b[1] <= y) {
                    let x = a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
                    (left, right) = (left.min(x), right.max(x));
                }
            }
            if left < right {
                spans[row].push([left, right]);
            }
        }
    };
    for line in lines {
        let n = line.len();
        for i in 0..n {
            let (a, b, c) = (line[i], line[(i + 1) % n], line[(i + 2) % n]);
            let (along, next) = (unit(minus(b, a)), unit(minus(c, b)));
            let side = |t: Point| [-t[1] * wide, t[0] * wide];
            let (s, t) = (side(along), side(next));
            part(&[plus(a, s), plus(b, s), minus(b, s), minus(a, s)]);
            // The outer side of the turn is open.
            let turn = along[0] * next[1] - along[1] * next[0];
            let (s, t) = if turn > 0.0 { (times(s, -1.0), times(t, -1.0)) } else { (s, t) };
            let half = ((1.0 + dot(along, next)) / 2.0).max(0.0).sqrt();
            if half * SHARPEST > 1.0 {
                let tip = plus(b, times(unit(plus(s, t)), wide / half));
                part(&[b, plus(b, s), tip, plus(b, t)]);
            } else {
                part(&[b, plus(b, s), plus(b, t)]);
            }
        }
    }
    spans
}

fn middle(row: usize) -> f64 {
    (row as f64 + 0.5) / ROWS as f64
}

/// Those whose middle lies from here to there.
fn rows(from: f64, to: f64, height: usize) -> std::ops::Range<usize> {
    let row = |y: f64| (y * ROWS as f64 - 0.5).ceil().clamp(0.0, (height * ROWS) as f64) as usize;
    row(from)..row(to)
}

fn cross(a: Point, b: Point, crossings: &mut [Vec<f64>]) {
    let (from, to) = (a[1].min(b[1]), a[1].max(b[1]));
    for row in rows(from, to, crossings.len() / ROWS) {
        crossings[row].push(a[0] + (middle(row) - a[1]) / (b[1] - a[1]) * (b[0] - a[0]));
    }
}

fn cover(field: &mut Field, row: usize, left: f64, right: f64) {
    const PART: f64 = 1.0 / ROWS as f64;
    let (left, right) = (left.max(0.0), right.min(field.width as f64));
    if left >= right {
        return;
    }
    let start = row / ROWS * field.width;
    let (first, last) = (left as usize, (right as usize).min(field.width - 1));
    let row = &mut field.values[start..start + field.width];
    if first == last {
        row[first] += (right - left) * PART;
        return;
    }
    row[first] += ((first + 1) as f64 - left) * PART;
    row[first + 1..last].iter_mut().for_each(|v| *v += PART);
    row[last] += (right - last as f64) * PART;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(from: f64, to: f64) -> Vec<Piece> {
        let corners = [[from, from], [to, from], [to, to], [from, to]];
        (0..4).map(|i| Piece::Line([corners[i], corners[(i + 1) % 4]])).collect()
    }

    #[test]
    fn a_square_with_a_hole_covers_what_it_should() {
        let shape = Shape::new(&[square(1.0, 9.5), square(3.0, 5.0)], [2.0, 1.0]);
        let field = shape.filled(20, 10);
        assert!((field.sum() - 2.0 * (8.5 * 8.5 - 4.0)).abs() < 1e-9, "{}", field.sum());
        assert_eq!((field.at(1, 5), field.at(2, 5), field.at(7, 4), field.at(18, 9)), (0.0, 1.0, 0.0, 0.5));
        assert!((shape.length() - 2.0 * (17.0 + 8.5 + 4.0 + 2.0)).abs() < 1e-9);
    }

    #[test]
    fn a_border_is_even_and_has_sharp_corners() {
        let border = Shape::new(&[square(4.0, 12.0)], [1.0; 2]).border(1.5, 16, 16);
        assert!((border.sum() - (11.0 * 11.0 - 5.0 * 5.0)).abs() < 1e-9, "{}", border.sum());
        assert_eq!((border.at(3, 3), border.at(2, 2), border.at(8, 8)), (1.0, 0.25, 0.0));
    }
}
