//! From a closed row of points to an outline as somebody would draw it: corners first, and between two of them the fewest lines and curves that lie on it.

use crate::contour::{area, contours, even};
use crate::field::Field;
use crate::{dot, length, minus, plus, times, unit, Piece, Point};

/// How it draws. Lengths are in pixels of the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pen {
    /// So far a curve may be from the points.
    pub strays: f64,
    /// So far to each side of a point its corner is looked at.
    pub arm: f64,
    /// In degrees: what turns by more is a corner.
    pub corner: f64,
    /// Smaller things are left out, in square pixels.
    pub least: f64,
    /// So far a corner may be moved to where its two sides meet.
    pub reach: f64,
    /// How much the points between two corners are smoothed, and the field before.
    pub soft: f64,
    pub blur: f64,
    /// Something round up to this size becomes an ellipse, if it is one but for half a pixel. In square pixels.
    pub spot: f64,
}

/// The points lie this far apart.
const APART: f64 = 0.25;

/// The outlines of what `field` covers: what is inside of an odd number of them.
pub fn outline(field: &Field, pen: &Pen) -> Vec<Vec<Piece>> {
    /// Room for what the edges of a thing do to their neighbours.
    const AROUND: usize = 6;
    const NOT_ROUND: f64 = 0.45;
    let Some(bounds) = field.bounds() else { return vec![] };
    let mut cut = field.cut(bounds, AROUND);
    if pen.blur > 0.0 {
        cut = cut.blurred(pen.blur);
    }
    let shift = [bounds[0] as f64 - AROUND as f64, bounds[1] as f64 - AROUND as f64];
    let mut all = vec![];
    for mut line in contours(&cut, 3.0) {
        line.iter_mut().for_each(|p| *p = plus(*p, shift));
        let size = area(&line).abs();
        if size < pen.least {
            continue;
        }
        let (points, apart) = even(&line, APART);
        let round = if size < pen.spot { ellipse(&points, NOT_ROUND) } else { None };
        all.push(round.unwrap_or_else(|| draw(&points, apart, pen)));
    }
    all
}

/// The mean along the line, near ones more. `by` says for each point how much. The two ends of an open line stay.
fn smoothed(points: &[Point], by: impl Fn(usize) -> f64, apart: f64, is_closed: bool) -> Vec<Point> {
    let n = points.len() as i64;
    if n < 4 {
        return points.to_vec();
    }
    let at = |i: i64| match i {
        _ if (0..n).contains(&i) => points[i as usize],
        _ if is_closed => points[i.rem_euclid(n) as usize],
        // Goes on behind the end as before it, turned round.
        _ if i < 0 => minus(times(points[0], 2.0), points[-i as usize]),
        _ => minus(times(points[n as usize - 1], 2.0), points[(2 * (n - 1) - i) as usize]),
    };
    let mean = |i: i64| {
        let by = by(i as usize);
        let reach = ((3.0 * by / apart) as i64).min(n - 1);
        let near = (-reach..=reach).map(|d| (at(i + d), (-(d as f64 * apart).powi(2) / (2.0 * by * by)).exp()));
        let (all, sum) = near.fold(([0.0; 2], 0.0), |(s, sum), (p, w)| (plus(s, times(p, w)), sum + w));
        times(all, 1.0 / sum)
    };
    (0..n).map(mean).collect()
}

/// The ellipse with the same middle, size and stretch, if the points lie on it.
fn ellipse(points: &[Point], strays: f64) -> Option<Vec<Piece>> {
    /// Handles of a quarter of a circle.
    const HANDLE: f64 = 0.5523;
    let n = points.len();
    let first = times(points.iter().fold([0.0; 2], |s, p| plus(s, *p)), 1.0 / n as f64);
    let from_first: Vec<Point> = points.iter().map(|p| minus(*p, first)).collect();
    let (mut size, mut middle, mut xx, mut yy, mut xy) = (0.0, [0.0; 2], 0.0, 0.0, 0.0);
    for i in 0..n {
        let ([x, y], [u, v]) = (from_first[i], from_first[(i + 1) % n]);
        let c = x * v - u * y;
        size += c / 2.0;
        middle = plus(middle, [(x + u) * c / 6.0, (y + v) * c / 6.0]);
        xx += c * (x * x + x * u + u * u) / 12.0;
        yy += c * (y * y + y * v + v * v) / 12.0;
        xy += c * (x * v + 2.0 * x * y + 2.0 * u * v + u * y) / 24.0;
    }
    let middle = times(middle, 1.0 / size);
    let (xx, yy, xy) = (xx / size - middle[0] * middle[0], yy / size - middle[1] * middle[1], xy / size - middle[0] * middle[1]);
    let middle = plus(middle, first);
    // Its two axes.
    let (mean, half) = ((xx + yy) / 2.0, ((xx - yy) / 2.0).hypot(xy));
    let angle = 0.5 * (2.0 * xy).atan2(xx - yy);
    let axes = [[angle.cos(), angle.sin()], [-angle.sin(), angle.cos()]];
    let long = [mean + half, mean - half].map(|r| 2.0 * r.max(1e-9).sqrt());
    let is_off = |p: &Point| {
        let p = minus(*p, middle);
        (length([dot(p, axes[0]) / long[0], dot(p, axes[1]) / long[1]]) - 1.0).abs() * (long[0] * long[1]).sqrt() > strays
    };
    if points.iter().any(is_off) {
        return None;
    }
    let at = |p: Point| plus(middle, plus(times(axes[0], p[0] * long[0]), times(axes[1], p[1] * long[1])));
    let quarters = [[1.0, 0.0], [0.0, 1.0], [-1.0, 0.0], [0.0, -1.0]];
    let quarter = |i: usize| {
        let (a, b): (Point, Point) = (quarters[i], quarters[(i + 1) % 4]);
        Piece::Curve([at(a), at(plus(a, times(b, HANDLE))), at(plus(b, times(a, HANDLE))), at(b)])
    };
    Some((0..4).map(quarter).collect())
}

/// `points` go round and are `apart` from each other.
fn draw(points: &[Point], apart: f64, pen: &Pen) -> Vec<Piece> {
    /// How long a piece says where a line goes at its end, and how near to a corner its sides are not looked at.
    const END: f64 = 2.2;
    const NEAR: f64 = 1.0;
    /// The round end of a narrow slot looks like a corner, too. But a corner has most of its turn within this short length to each side. A round end has
    /// less than this part of it there, and seen from twice as far as usual it turns by so many degrees more: the line goes back to where it came from.
    const SHARP: f64 = 1.25;
    const AT_ONCE: f64 = 0.58;
    const GOES_ON: f64 = 52.0;
    /// Such an end would vanish if it was smoothed like the rest.
    const SOFT_AT_ENDS: f64 = 0.6;
    let n = points.len();
    let steps = |long: f64| (long / apart).round() as usize;
    let arm = steps(pen.arm).max(2).min(n / 6);
    let fine = smoothed(points, |_| 0.5, apart, true);
    let turn = |i: usize, arm: usize| {
        let (before, after) = (minus(fine[i], fine[(i + n - arm) % n]), minus(fine[(i + arm) % n], fine[i]));
        (before[0] * after[1] - before[1] * after[0]).atan2(dot(before, after)).abs().to_degrees()
    };
    let turns: Vec<f64> = (0..n).map(|i| turn(i, arm)).collect();
    let mut corners: Vec<usize> = vec![];
    let mut soft = vec![pen.soft; n];
    for i in 0..n {
        let is_most = || (1..=arm).all(|d| turns[i] >= turns[(i + d) % n] && turns[i] >= turns[(i + n - d) % n]);
        if turns[i] <= pen.corner || !is_most() {
            continue;
        }
        let at_once = turn(i, steps(SHARP).clamp(1, arm));
        if at_once < AT_ONCE * turns[i] && turn(i, (2 * arm).min(n / 4)) - at_once > GOES_ON {
            for d in 0..=2 * arm {
                let own = SOFT_AT_ENDS + (pen.soft - SOFT_AT_ENDS).max(0.0) * (d as f64 / arm as f64 - 1.0).max(0.0);
                for at in [(i + d) % n, (i + 2 * n - d) % n] {
                    soft[at] = soft[at].min(own);
                }
            }
        } else if corners.last().is_none_or(|last| i - last > arm) {
            corners.push(i);
        }
    }
    if corners.len() > 1 && corners[0] + n - corners[corners.len() - 1] <= arm {
        corners.pop();
    }
    let end = steps(END).max(2);
    let mut run = Run { strays: pen.strays, end, pieces: vec![] };
    if corners.is_empty() {
        let mut all = smoothed(points, |i| soft[i], apart, true);
        let (half, end) = (n / 2, end.min(n / 6));
        let along = |i: usize| unit(minus(all[(i + end) % n], all[(i + n - end) % n]));
        let (first, other) = (along(0), along(half));
        all.push(all[0]);
        run.end = end;
        run.fit(&all[..=half], Some(first), Some(times(other, -1.0)), 1);
        run.fit(&all[half..], Some(other), Some(times(first, -1.0)), 1);
        return run.pieces;
    }
    let near = steps(NEAR).max(1);
    let meets = |i: usize| {
        let side = |forward: bool| {
            let at = |j: usize| fine[if forward { i + near + j } else { i + 2 * n - near - j } % n];
            straight(&(0..arm.max(4)).map(at).collect::<Vec<_>>())
        };
        let ((a, u), (b, v)) = (side(true), side(false));
        let across = u[1] * v[0] - u[0] * v[1];
        if across.abs() <= 0.3 {
            return points[i];
        }
        let d = minus(b, a);
        let there = plus(a, times(u, (d[1] * v[0] - d[0] * v[1]) / across));
        let way = minus(there, points[i]);
        plus(points[i], times(way, (pen.reach / length(way).max(1e-9)).min(1.0)))
    };
    let places: Vec<Point> = corners.iter().map(|i| meets(*i)).collect();
    for (a, from) in corners.iter().enumerate() {
        let b = (a + 1) % corners.len();
        let to = corners[b] + if b <= a { n } else { 0 };
        let first = from + near;
        let between: Vec<Point> = (first..(to + 1).saturating_sub(near)).map(|i| points[i % n]).collect();
        if between.len() < 3 {
            run.pieces.push(Piece::Line([places[a], places[b]]));
            continue;
        }
        let mut all = vec![places[a]];
        all.extend(smoothed(&between, |i| soft[(first + i) % n], apart, false));
        all.push(places[b]);
        run.end = end.min((all.len() / 4).max(1));
        run.fit(&all, None, None, 0);
    }
    run.pieces
}

/// The line through points that lie nearly on one: a point of it, and where it goes.
fn straight(points: &[Point]) -> (Point, Point) {
    let middle = times(points.iter().fold([0.0; 2], |s, p| plus(s, *p)), 1.0 / points.len() as f64);
    let (mut xx, mut yy, mut xy) = (0.0, 0.0, 0.0);
    for p in points {
        let [x, y] = minus(*p, middle);
        (xx, yy, xy) = (xx + x * x, yy + y * y, xy + x * y);
    }
    let angle = 0.5 * (2.0 * xy).atan2(xx - yy);
    (middle, [angle.cos(), angle.sin()])
}

struct Run {
    strays: f64,
    /// So many points say where a line goes at its end.
    end: usize,
    pieces: Vec<Piece>,
}

impl Run {
    /// `out` and `back`: where the line goes at its first point, and at its last one, both into it. `None`: nobody says.
    fn fit(&mut self, points: &[Point], out: Option<Point>, back: Option<Point>, depth: usize) {
        /// Cosine of the angle by which a straight line may leave the way of its neighbours: four degrees.
        const SAME_WAY: f64 = 0.9975;
        const DEEPEST: usize = 16;
        let n = points.len();
        let (a, b) = (points[0], points[n - 1]);
        let long = length(minus(b, a));
        let way = times(minus(b, a), 1.0 / long.max(1e-9));
        let is_straight = || points.iter().all(|p| (minus(*p, a)[1] * way[0] - minus(*p, a)[0] * way[1]).abs() < self.strays * 0.6);
        let goes_on = out.is_none_or(|t| dot(t, way) > SAME_WAY) && back.is_none_or(|t| -dot(t, way) > SAME_WAY);
        if n < 4 || long > 1e-6 && goes_on && is_straight() {
            return self.pieces.push(Piece::Line([a, b]));
        }
        let out = out.unwrap_or_else(|| unit(minus(points[self.end.min(n - 1)], a)));
        let back = back.unwrap_or_else(|| unit(minus(points[(n - 1).saturating_sub(self.end)], b)));
        let (curve, worst, misses) = curve(points, out, back);
        if misses < self.strays || n < 2 * self.end + 2 || depth > DEEPEST {
            return self.pieces.push(Piece::Curve(curve));
        }
        let at = worst.clamp(self.end, n - 1 - self.end);
        let along = unit(minus(points[(at + self.end).min(n - 1)], points[at.saturating_sub(self.end)]));
        self.fit(&points[..=at], Some(out), Some(times(along, -1.0)), depth + 1);
        self.fit(&points[at..], Some(along), Some(back), depth + 1);
    }
}

pub fn on_curve(c: &[Point; 4], t: f64) -> Point {
    let u = 1.0 - t;
    let parts = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
    parts.iter().zip(c).fold([0.0; 2], |s, (w, p)| plus(s, times(*p, *w)))
}

/// The curve nearest to the points that begins and ends as they do and goes these ways there. Gives also which point is furthest off, and how far.
fn curve(points: &[Point], out: Point, back: Point) -> ([Point; 4], usize, f64) {
    const ROUNDS: usize = 5;
    const LOOKED_AT: usize = 40;
    let (a, b) = (points[0], points[points.len() - 1]);
    let mut places = vec![0.0];
    for w in points.windows(2) {
        places.push(places[places.len() - 1] + length(minus(w[1], w[0])));
    }
    let (whole, long) = (places[places.len() - 1], length(minus(b, a)));
    places.iter_mut().for_each(|t| *t /= whole);
    let mut c = [a, a, b, b];
    for _ in 0..ROUNDS {
        // How long the two handles are, by least squares.
        let (mut oo, mut ob, mut bb, mut ro, mut rb) = (1e-6, 0.0, 1e-6, 0.0, 0.0);
        for (p, t) in points.iter().zip(&places) {
            let u = 1.0 - t;
            let (first, second) = (3.0 * u * u * t, 3.0 * u * t * t);
            let left = minus(*p, plus(times(a, u * u * u + first), times(b, t * t * t + second)));
            oo += first * first * dot(out, out);
            ob += first * second * dot(out, back);
            bb += second * second * dot(back, back);
            ro += first * dot(out, left);
            rb += second * dot(back, left);
        }
        let whole_of = oo * bb - ob * ob;
        let handles = [(ro * bb - rb * ob) / whole_of, (rb * oo - ro * ob) / whole_of];
        let usual = |x: f64| if x < 0.05 * long || x > 1.6 * long.max(0.6 * whole) { long.max(0.8 * whole) / 3.0 } else { x };
        c = [a, plus(a, times(out, usual(handles[0]))), plus(b, times(back, usual(handles[1]))), b];
        // Where on the curve each point is nearest.
        for (p, t) in points.iter().zip(&mut places) {
            let u = 1.0 - *t;
            let along = [u * u, 2.0 * u * *t, *t * *t].iter().enumerate().fold([0.0; 2], |s, (i, w)| plus(s, times(minus(c[i + 1], c[i]), 3.0 * w)));
            *t = (*t - dot(minus(on_curve(&c, *t), *p), along) / dot(along, along).max(1e-9)).clamp(0.0, 1.0);
        }
    }
    let seen: Vec<Point> = (0..LOOKED_AT).map(|i| on_curve(&c, i as f64 / (LOOKED_AT - 1) as f64)).collect();
    let (mut worst, mut misses) = (0, 0.0);
    for (i, p) in points.iter().enumerate() {
        let off = seen.windows(2).map(|w| from_line(*p, w[0], w[1])).fold(f64::MAX, f64::min);
        if off > misses {
            (worst, misses) = (i, off);
        }
    }
    (c, worst, misses)
}

fn from_line(p: Point, a: Point, b: Point) -> f64 {
    let way = minus(b, a);
    let part = (dot(minus(p, a), way) / dot(way, way).max(1e-12)).clamp(0.0, 1.0);
    length(minus(p, plus(a, times(way, part))))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PEN: Pen = Pen { strays: 0.35, arm: 3.0, corner: 38.0, least: 3.0, reach: 1.2, soft: 1.8, blur: 0.4, spot: 30.0 };

    /// How much of each pixel a thing covers that says of every point whether it is inside.
    fn field(size: usize, is_in: impl Fn(Point) -> bool) -> Field {
        const PARTS: usize = 16;
        let part = |i: usize, n: usize| i as f64 + (n as f64 + 0.5) / PARTS as f64;
        let cover = |i: usize| {
            let all = (0..PARTS * PARTS).filter(|n| is_in([part(i % size, n % PARTS), part(i / size, n / PARTS)]));
            all.count() as f64 / (PARTS * PARTS) as f64
        };
        Field { width: size, height: size, values: (0..size * size).map(cover).collect() }
    }

    #[test]
    fn a_leaning_square_is_four_lines_with_sharp_corners() {
        let (s, c) = 0.3f64.sin_cos();
        let square = field(60, |[x, y]| {
            let (x, y) = (x - 30.0, y - 30.0);
            (c * x + s * y).abs() < 15.0 && (c * y - s * x).abs() < 15.0
        });
        let all = outline(&square, &PEN);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].len(), 4, "{all:?}");
        for piece in &all[0] {
            let Piece::Line([a, _]) = piece else { panic!("{piece:?}") };
            let (x, y) = (a[0] - 30.0, a[1] - 30.0);
            let (x, y) = ((c * x + s * y).abs(), (c * y - s * x).abs());
            assert!((x - 15.0).abs() < 0.3 && (y - 15.0).abs() < 0.3, "{x} {y}");
        }
    }

    #[test]
    fn a_ring_is_two_round_lines() {
        let ring = field(60, |p| (10.0..20.0).contains(&length(minus(p, [30.0, 30.0]))));
        let all = outline(&ring, &PEN);
        assert_eq!(all.len(), 2);
        for (pieces, radius) in all.iter().zip([20.0, 10.0]) {
            assert!(pieces.len() <= 8, "{}", pieces.len());
            for piece in pieces {
                let Piece::Curve(c) = piece else { panic!("{piece:?}") };
                for i in 0..=10 {
                    let off = length(minus(on_curve(c, f64::from(i) / 10.0), [30.0, 30.0])) - radius;
                    assert!(off.abs() < 0.4, "{off}");
                }
            }
        }
    }

    #[test]
    fn the_round_end_of_a_slot_stays_round() {
        // A field with a slot 5 wide, open at the top.
        let slot = field(60, |[x, y]| (10.0..50.0).contains(&x) && (10.0..50.0).contains(&y) && !((x - 30.0).abs() < 2.5 && y < 35.0 || length([x - 30.0, y - 35.0]) < 2.5));
        let all = outline(&slot, &PEN);
        assert_eq!(all.len(), 1);
        let lines: Vec<Point> = all[0].iter().flat_map(|p| match p {
            Piece::Line([a, _]) => vec![*a],
            Piece::Curve(c) => (0..20).map(|i| on_curve(c, f64::from(i) / 20.0)).collect(),
        }).collect();
        let lowest = lines.iter().filter(|p| (p[0] - 30.0).abs() < 2.0 && p[1] < 45.0).map(|p| p[1]).fold(0.0, f64::max);
        assert!((lowest - 37.5).abs() < 0.35, "{lowest}");
        // As wide just above its end as a round one is.
        let wide = lines.iter().filter(|p| (35.0..36.5).contains(&p[1])).map(|p| (length(minus(*p, [30.0, 35.0])) - 2.5).abs()).fold(0.0, f64::max);
        assert!(wide < 0.4, "{wide}");
        assert_eq!(all[0].iter().filter(|p| matches!(p, Piece::Line(_))).count(), 5, "{all:?}");
    }

    #[test]
    fn a_small_spot_is_an_ellipse() {
        let spot = field(20, |[x, y]| ((x - 9.3) / 3.0).powi(2) + ((y - 10.0) / 2.0).powi(2) < 1.0);
        let all = outline(&spot, &Pen { least: 0.6, ..PEN });
        assert_eq!((all.len(), all[0].len()), (1, 4));
        let Piece::Curve([a, ..]) = all[0][0] else { panic!() };
        assert!((length(minus(a, [9.3, 10.0])) - 3.0).abs() < 0.25, "{a:?}");
    }
}
