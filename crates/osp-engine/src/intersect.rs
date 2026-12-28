//! Tests between points, segments, boxes, spheres, capsules and triangles.
//!
//! A segment is a start and a direction whose length is the segment's. All limits are the original's: what counts as
//! touching differs from test to test and is written out.

use crate::math::{mul, Vec3, Wide};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    pub start: Vec3,
    pub dir: Vec3,
}

impl Segment {
    pub fn end(&self) -> Vec3 {
        std::array::from_fn(|i| self.start[i] + self.dir[i])
    }

    pub fn at(&self, t: f32) -> Vec3 {
        std::array::from_fn(|i| (mul(self.dir[i], t) + Wide::from(self.start[i])) as f32)
    }

    /// Lowest and highest coordinate on one axis.
    fn range(&self, axis: usize) -> (f32, f32) {
        let (start, end) = (self.start[axis], self.end()[axis]);
        if self.dir[axis] > 0.0 { (start, end) } else { (end, start) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sphere {
    pub center: Vec3,
    pub radius: f32,
}

/// Corners and the plane `normal * p + distance = 0`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Triangle {
    pub corners: [Vec3; 3],
    pub normal: Vec3,
    pub distance: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// Share of the segment.
    pub t: f32,
    pub point: Vec3,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Roots {
    None,
    One(f32),
    /// With the plus sign of the root first.
    Two(f32, f32),
}

/// Real solutions of `a x² + b x + c = 0`.
pub fn quadratic_roots(a: f32, b: f32, c: f32) -> Roots {
    let [wide_a, wide_b, wide_c] = [a, b, c].map(Wide::from);
    if a == 0.0 {
        return if b == 0.0 { Roots::None } else { Roots::One(-((wide_c / wide_b) as f32)) };
    }
    let discriminant = (wide_b * wide_b - wide_c * wide_a * 4.0) as f32;
    if discriminant > 0.0 {
        let s = 1.0 / (wide_a + wide_a);
        let root = Wide::from(discriminant).sqrt();
        Roots::Two(((root - wide_b) * s) as f32, ((-wide_b - root) * s) as f32)
    } else if discriminant == 0.0 {
        Roots::One(-((wide_b / (wide_a + wide_a)) as f32))
    } else {
        Roots::None
    }
}

fn difference(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] - b[i])
}

fn dot(a: Vec3, b: Vec3) -> Wide {
    mul(a[0], b[0]) + mul(a[1], b[1]) + mul(a[2], b[2])
}

pub(crate) fn distance_squared(a: Vec3, b: Vec3) -> Wide {
    let d: [Wide; 3] = std::array::from_fn(|i| Wide::from(a[i]) - Wide::from(b[i]));
    d[0] * d[0] + d[1] * d[1] + d[2] * d[2]
}

/// Like [`distance_squared`], but x and z are multiplied by their own rounded values, as some of the original's functions
/// do.
pub(crate) fn distance_squared_mixed(a: Vec3, b: Vec3) -> Wide {
    let [x, y, z]: [Wide; 3] = std::array::from_fn(|i| Wide::from(a[i]) - Wide::from(b[i]));
    let rounded = |v: Wide| Wide::from(v as f32);
    x * rounded(x) + y * y + z * rounded(z)
}

/// Which side of a box a point is outside of; bits 1, 2: below and above on x, 4, 8 on y, 16, 32 on z.
pub fn outside_bits(p: Vec3, b: &Aabb) -> u8 {
    (0..3).fold(0, |bits, i| {
        let side = if p[i] < b.min[i] { 1 } else if b.max[i] < p[i] { 2 } else { 0 };
        bits | side << (2 * i)
    })
}

impl Aabb {
    pub fn around(s: &Sphere) -> Self {
        Self { min: s.center.map(|x| x - s.radius), max: s.center.map(|x| x + s.radius) }
    }

    /// The smallest box around this one and a sphere.
    pub fn with_sphere(&self, s: &Sphere) -> Self {
        let ball = Self::around(s);
        Self {
            min: std::array::from_fn(|i| if self.min[i] <= ball.min[i] { self.min[i] } else { ball.min[i] }),
            max: std::array::from_fn(|i| if ball.max[i] <= self.max[i] { self.max[i] } else { ball.max[i] }),
        }
    }

    pub fn corners(&self) -> [Vec3; 8] {
        std::array::from_fn(|n| std::array::from_fn(|i| if n >> (2 - i) & 1 == 0 { self.min[i] } else { self.max[i] }))
    }

    /// Touching counts.
    pub fn contains(&self, p: Vec3) -> bool {
        (0..3).all(|i| self.contains_on(p, i))
    }

    fn contains_on(&self, p: Vec3, axis: usize) -> bool {
        self.min[axis] <= p[axis] && p[axis] <= self.max[axis]
    }

    /// Looks at the two other axes only.
    pub fn contains_along(&self, p: Vec3, axis: usize) -> bool {
        (0..3).all(|i| i == axis || self.contains_on(p, i))
    }

    /// Touching counts.
    pub fn touches(&self, o: &Self) -> bool {
        (0..3).all(|i| self.min[i].max(o.min[i]) <= self.max[i].min(o.max[i]))
    }

    /// Touching does not count.
    pub fn overlaps(&self, o: &Self) -> bool {
        (0..3).all(|i| o.max[i] > self.min[i] && o.min[i] < self.max[i])
    }

    /// Touching does not count.
    pub fn overlaps_sphere(&self, s: &Sphere) -> bool {
        let squared = |i: usize| {
            let x = s.center[i];
            let limit = if x < self.min[i] { self.min[i] } else if self.max[i] <= x { self.max[i] } else { return 0.0 };
            let d = Wide::from(x) - Wide::from(limit);
            d * d
        };
        squared(2) + (squared(1) + squared(0)) < mul(s.radius, s.radius)
    }

    /// Where a segment enters; 0 if it starts inside, 1 if it only ends inside on every open axis.
    pub fn entry(&self, s: &Segment) -> Option<f32> {
        let from = outside_bits(s.start, self);
        if from == 0 {
            return Some(0.0);
        }
        let to = outside_bits(s.end(), self);
        if to == 0 {
            return Some(1.0);
        }
        if from & to != 0 {
            return None;
        }
        let face = |axis: usize, above: bool| if above { self.max[axis] } else { self.min[axis] };
        // Outside on one axis only: the segment goes straight through.
        if let Some(axis) = [2, 1, 0].into_iter().find(|&axis| (from | to) & !(3 << (2 * axis)) == 0) {
            return Some((face(axis, from >> (2 * axis) & 1 == 0) - s.start[axis]) / s.dir[axis]);
        }
        for bit in (0..6).filter(|bit| from >> bit & 1 != 0) {
            let axis = bit / 2;
            let gap = Wide::from(face(axis, bit % 2 == 1)) - Wide::from(s.start[axis]);
            let t = (gap / Wide::from(s.dir[axis])) as f32;
            match self.face_crossing(s, t, axis) {
                Crossing::Inside => return Some(t),
                Crossing::GoingAway => return None,
                Crossing::NotYet => {}
            }
        }
        None
    }

    /// Where the segment stands relative to a face when it crosses the face's plane at `t`.
    fn face_crossing(&self, s: &Segment, t: f32, axis: usize) -> Crossing {
        for i in (0..3).filter(|i| *i != axis) {
            let x = s.at(t)[i];
            let (behind, ahead) = if s.dir[i] > 0.0 {
                (x < self.min[i], self.max[i] < x)
            } else {
                (self.max[i] < x, x < self.min[i])
            };
            if ahead {
                return Crossing::GoingAway;
            }
            if behind {
                return Crossing::NotYet;
            }
        }
        Crossing::Inside
    }

    /// Where a segment enters from outside, with the normal of the face. `end` is the segment's end as the caller has
    /// it. A segment that starts inside has no entry.
    pub fn entry_face(&self, s: &Segment, end: Vec3) -> Option<(Hit, Vec3)> {
        let from = outside_bits(s.start, self);
        if from & outside_bits(end, self) != 0 {
            return None;
        }
        (0..6).filter(|bit| from >> bit & 1 != 0).find_map(|bit| {
            let axis = bit / 2;
            let (face, sign) = if bit % 2 == 0 { (self.min[axis], -1.0) } else { (self.max[axis], 1.0) };
            let wide_t = (Wide::from(face) - Wide::from(s.start[axis])) / Wide::from(s.dir[axis]);
            let t = wide_t as f32;
            let mut point = s.at(t);
            // The original has not yet rounded `t` here.
            point[0] = (Wide::from(s.dir[0]) * wide_t + Wide::from(s.start[0])) as f32;
            point[axis] = face;
            let mut normal = [0.0; 3];
            normal[axis] = sign;
            self.contains_along(point, axis).then_some((Hit { t, point }, normal))
        })
    }
}

enum Crossing {
    Inside,
    /// Beside the face and moving further away.
    GoingAway,
    /// Beside the face but moving towards the box: another face may be hit.
    NotYet,
}

impl Sphere {
    /// Touching counts.
    pub fn contains(&self, p: Vec3) -> bool {
        distance_squared_mixed(p, self.center) <= mul(self.radius, self.radius)
    }

    /// Touching counts.
    pub fn touches(&self, o: &Self) -> bool {
        let reach = Wide::from(o.radius) + Wide::from(self.radius);
        distance_squared_mixed(self.center, o.center) <= reach * Wide::from(reach as f32)
    }

    /// Whether the boxes around the sphere and the segment touch.
    pub fn box_touches(&self, s: &Segment) -> bool {
        let start = difference(s.start, self.center);
        self.box_touches_relative(&Segment { start, dir: s.dir })
    }

    fn box_touches_relative(&self, s: &Segment) -> bool {
        (0..3).all(|i| {
            let (low, high) = s.range(i);
            low <= self.radius && high >= -self.radius
        })
    }

    /// Whether the segment touches the sphere or starts or ends in it.
    pub fn touches_segment(&self, s: &Segment) -> bool {
        let relative = Segment { start: difference(s.start, self.center), dir: s.dir };
        let (p, d) = (relative.start, relative.dir);
        let radius = self.radius * self.radius;
        let end = relative.end();
        if dot(end, end) <= Wide::from(radius) || dot(p, p) <= Wide::from(radius) {
            return true;
        }
        if !self.box_touches_relative(&relative) {
            return false;
        }
        let along = dot(d, p) as f32;
        let length = dot(d, d) as f32;
        if along > 0.0 || -along > length {
            return false;
        }
        let part = |i: usize, j: usize| {
            let x = mul(d[i], p[j]) - mul(p[i], d[j]);
            x * x
        };
        part(2, 1) + (part(2, 0) + part(1, 0)) < Wide::from(length * radius)
    }

    /// Where the segment enters the sphere, and the sphere's normal there.
    pub fn entry(&self, s: &Segment) -> Option<(Hit, Vec3)> {
        if !self.box_touches(s) {
            return None;
        }
        let p = difference(s.start, self.center);
        let half = dot(s.dir, p);
        let c = dot(p, p) - mul(self.radius, self.radius);
        let t = match quadratic_roots(dot(s.dir, s.dir) as f32, (half + half) as f32, c as f32) {
            Roots::None => return None,
            Roots::One(t) => t,
            Roots::Two(a, b) => a.min(b),
        };
        if !(0.0..=1.0).contains(&t) {
            return None;
        }
        let point = s.at(t);
        let scale = 1.0 / Wide::from(self.radius);
        Some((Hit { t, point }, difference(point, self.center).map(|x| (Wide::from(x) * scale) as f32)))
    }
}

impl Triangle {
    /// Whether a point of the plane lies inside: looks along the axis the normal points to most.
    pub fn contains(&self, p: Vec3) -> bool {
        const DIAGONAL: f32 = 0.577_350_26;
        let axis = if self.normal[2].abs() >= DIAGONAL {
            2
        } else if self.normal[0].abs() >= DIAGONAL {
            0
        } else {
            1
        };
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        let to = self.corners.map(|c| difference(c, p));
        (0..3).all(|i| {
            let (a, b) = (to[i], to[(i + 1) % 3]);
            let turn = (mul(b[v], a[u]) - mul(b[u], a[v])) as f32;
            (turn >= 0.0) == (self.normal[axis] >= 0.0)
        })
    }

    /// Whether the boxes around the triangle and the segment touch.
    pub fn box_touches(&self, s: &Segment) -> bool {
        (0..3).all(|i| {
            let (low, high) = s.range(i);
            let [a, b, c] = self.corners.map(|p| p[i]);
            a.max(b).max(c) >= low && high >= a.min(b).min(c)
        })
    }

    fn height(&self, p: Vec3) -> Wide {
        dot(p, self.normal) + Wide::from(self.distance)
    }

    /// Where the segment goes through the triangle from the front. It must go beyond the plane, not only touch it.
    pub fn crossing(&self, s: &Segment) -> Option<Hit> {
        if !self.box_touches(s) {
            return None;
        }
        let fall = dot(s.dir, self.normal) as f32;
        let height = self.height(s.start) as f32;
        if fall < 0.0 && height > 0.0 { self.crossing_at(s, fall, height) } else { None }
    }

    /// Like [`Self::crossing`], but a start within a thousandth of the plane is a hit at 0. `fall` is the direction
    /// times the normal.
    pub fn crossing_or_touch(&self, s: &Segment, fall: f32) -> Option<Hit> {
        if !self.box_touches(s) {
            return None;
        }
        let height = self.height(s.start) as f32;
        if height.abs() < 0.001 && fall < -0.001 {
            return Some(Hit { t: 0.0, point: s.start });
        }
        if height >= 0.0 { self.crossing_at(s, fall, height) } else { None }
    }

    fn crossing_at(&self, s: &Segment, fall: f32, height: f32) -> Option<Hit> {
        if -fall <= height {
            return None;
        }
        let t = -((Wide::from(height) / Wide::from(fall)) as f32);
        let point = s.at(t);
        self.contains(point).then_some(Hit { t, point })
    }

    /// Whether the segment goes through from the front; touching the plane at either end counts.
    pub fn is_crossed(&self, s: &Segment) -> bool {
        if !self.box_touches(s) {
            return false;
        }
        let fall = dot(s.dir, self.normal) as f32;
        if fall >= 0.0 {
            return false;
        }
        let t = -((self.height(s.start) / Wide::from(fall)) as f32);
        (0.0..=1.0).contains(&t) && self.contains(s.at(t))
    }
}

/// Nearest point of the whole line through a segment: its share of the segment, the point and the distance.
pub fn nearest_on_line(p: Vec3, line: &Segment) -> (Hit, Wide) {
    let hit = if line.dir == [0.0; 3] {
        Hit { t: 0.0, point: line.start }
    } else {
        let along = dot(line.dir, difference(p, line.start));
        let t = (along / dot(line.dir, line.dir)) as f32;
        Hit { t, point: line.at(t) }
    };
    (hit, distance_squared(hit.point, p).sqrt())
}

/// Whether a point lies in the cone with its tip at `tip`, its base around `base`, and `radius` at the base.
pub fn in_cone(p: Vec3, tip: Vec3, base: Vec3, radius: f32) -> bool {
    let (hit, distance) = nearest_on_line(p, &Segment { start: tip, dir: difference(base, tip) });
    (0.0..=1.0).contains(&hit.t) && distance <= mul(hit.t, radius)
}

/// Where a moving point first comes within `radius` of the line through `axis`, if that is beside the segment `axis`
/// itself. Also gives the nearest point on the axis. The round ends do not count.
pub fn capsule_side_entry(s: &Segment, axis: &Segment, radius: f32) -> Option<(Hit, Vec3)> {
    let near = (0..3).all(|i| {
        let ((low, high), (axis_low, axis_high)) = (s.range(i), axis.range(i));
        let [low, high, axis_low, axis_high, radius] = [low, high, axis_low, axis_high, radius].map(Wide::from);
        axis_high + radius >= low && high >= axis_low - radius
    });
    let length = dot(axis.dir, axis.dir) as f32;
    if !near || length == 0.0 {
        return None;
    }
    let scale = (1.0 / Wide::from(length)) as f32;
    let offset = difference(s.start, axis.start);
    let along_dir = dot(axis.dir, s.dir) as f32;
    let along_start = dot(axis.dir, offset) as f32;
    // Movement and start, without their share along the axis.
    let part = |along: f32| axis.dir.map(|x| (mul(scale, along) * Wide::from(x)) as f32);
    if part(along_dir) == s.dir {
        return None;
    }
    let (u, w) = (difference(part(along_dir), s.dir), difference(part(along_start), offset));
    let half = dot(w, u);
    let c = dot(w, w) - mul(radius, radius);
    let t = match quadratic_roots(dot(u, u) as f32, (half + half) as f32, c as f32) {
        Roots::None => return None,
        Roots::One(t) => t,
        Roots::Two(a, b) => a.min(b),
    };
    if !(0.0..=1.0).contains(&t) {
        return None;
    }
    let place = ((mul(along_dir, t) + Wide::from(along_start)) * Wide::from(scale)) as f32;
    (0.0..=1.0).contains(&place).then(|| (Hit { t, point: s.at(t) }, axis.at(place)))
}
