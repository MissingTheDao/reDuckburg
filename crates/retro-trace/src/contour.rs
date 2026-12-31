//! The line at which half is covered, found between the pixels.

use crate::field::Field;
use crate::{length, minus, plus, times, Point};
use std::collections::HashMap;

/// Every closed line at which `field` crosses one half, in its pixels.
pub fn contours(field: &Field, shortest: f64) -> Vec<Vec<Point>> {
    /// The field is looked at on a finer grid, by cubic curves through its pixels.
    const FINER: usize = 4;
    const LEVEL: f64 = 0.5;
    let fine = field.enlarged(field.width * FINER, field.height * FINER);
    let width = fine.width;
    let point = |at: usize| [(at % width) as f64, (at / width) as f64];
    let cross = |(a, b): (usize, usize)| {
        let (from, to) = (fine.values[a], fine.values[b]);
        let place = plus(point(a), times(minus(point(b), point(a)), (LEVEL - from) / (to - from)));
        place.map(|c| (c + 0.5) / FINER as f64)
    };
    // From each crossed edge of the grid to the next one, with what is covered always on the same hand.
    let mut order = vec![];
    let mut next = HashMap::new();
    for y in 0..fine.height - 1 {
        let (above, below) = (&fine.values[y * width..(y + 1) * width], &fine.values[(y + 1) * width..(y + 2) * width]);
        for x in 0..width - 1 {
            // Nearly everywhere all four corners are on the same side.
            let is_in = above[x] > LEVEL;
            if (above[x + 1] > LEVEL) == is_in && (below[x] > LEVEL) == is_in && (below[x + 1] > LEVEL) == is_in {
                continue;
            }
            let at = y * width + x;
            let corners = [at, at + 1, at + width + 1, at + width];
            let is_in = corners.map(|c| fine.values[c] > LEVEL);
            let edge = |i: usize| {
                let (a, b) = (corners[i], corners[(i + 1) % 4]);
                (a.min(b), a.max(b))
            };
            let leaves = (0..4).filter(|i| is_in[*i] && !is_in[(i + 1) % 4]);
            let enters: Vec<usize> = (0..4).filter(|i| !is_in[*i] && is_in[(i + 1) % 4]).collect();
            for out in leaves {
                let to = enters.iter().copied().min_by_key(|i| (i + 4 - out) % 4).expect("who leaves comes back");
                order.push(edge(out));
                next.insert(edge(out), edge(to));
            }
        }
    }
    let mut lines = vec![];
    for start in order {
        let (mut line, mut at) = (vec![], start);
        while let Some(to) = next.remove(&at) {
            line.push(cross(at));
            at = to;
        }
        if line.len() > 6 && around(&line) > shortest {
            lines.push(line);
        }
    }
    lines
}

fn around(line: &[Point]) -> f64 {
    (0..line.len()).map(|i| length(minus(line[(i + 1) % line.len()], line[i]))).sum()
}

/// More than nothing one way round, less the other way.
pub fn area(line: &[Point]) -> f64 {
    let n = line.len();
    0.5 * (0..n).map(|i| line[i][0] * line[(i + 1) % n][1] - line[(i + 1) % n][0] * line[i][1]).sum::<f64>()
}

/// The same line with points this far apart, or nearly: all are equally far. Gives how far.
pub fn even(line: &[Point], apart: f64) -> (Vec<Point>, f64) {
    const LEAST: usize = 12;
    let whole = around(line);
    let count = ((whole / apart).round() as usize).max(LEAST);
    let step = whole / count as f64;
    let mut points = Vec::with_capacity(count);
    let (mut at, mut passed) = (0, 0.0);
    let ends = |at: usize| (line[at % line.len()], line[(at + 1) % line.len()]);
    for i in 0..count {
        let wanted = step * i as f64;
        loop {
            let (a, b) = ends(at);
            let long = length(minus(b, a));
            if passed + long >= wanted || at + 1 == line.len() {
                points.push(plus(a, times(minus(b, a), ((wanted - passed) / long.max(1e-12)).clamp(0.0, 1.0))));
                break;
            }
            passed += long;
            at += 1;
        }
    }
    (points, step)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_square_and_its_hole_go_round_in_opposite_ways() {
        let mut field = Field::new(20, 20);
        for y in 4..16 {
            for x in 4..16 {
                field.values[y * 20 + x] = if (8..12).contains(&x) && (8..12).contains(&y) { 0.0 } else { 1.0 };
            }
        }
        let areas: Vec<f64> = contours(&field, 3.0).iter().map(|l| area(l)).collect();
        assert_eq!(areas.len(), 2);
        assert!((areas[0].abs() - 144.0).abs() < 2.0 && (areas[1].abs() - 16.0).abs() < 2.0 && areas[0] * areas[1] < 0.0, "{areas:?}");
    }

    #[test]
    fn an_edge_lies_where_its_pixel_says() {
        // A quarter of the column at 5 is covered.
        let field = Field { width: 12, height: 12, values: (0..144).map(|i| [0.0, 0.25, 1.0][((i % 12) as i32 - 4).clamp(0, 2) as usize]).collect() };
        let field = field.with(&Field { width: 12, height: 12, values: (0..144).map(|i| f64::from(u8::from((2..10).contains(&(i / 12)) && i % 12 < 10))).collect() }, |a, b| a * b);
        let line = &contours(&field, 3.0)[0];
        let left = line.iter().filter(|p| (5.0..7.0).contains(&p[1])).map(|p| p[0]).fold(f64::MAX, f64::min);
        assert!((left - 5.75).abs() < 0.12, "{left}");
        let (points, step) = even(line, 0.25);
        assert!(points.windows(2).all(|w| length(minus(w[1], w[0])) < step + 1e-9));
    }
}
