//! Light on actors. Lamps shine on every point of a mesh; how bright a point is depends on its distance and direction.
//!
//! Lamps with a cone or a box are not here yet: no level has them in its sectors.

use crate::math::*;
use crate::transform::Transform;
use osp_image::orig_struct;

orig_struct! {
    #[derive(Clone, Debug, PartialEq)]
    pub struct RawLamp: 0xb0 {
        0x00 is_on: u32,
        0x08 kind: u32,
        /// How far it shines, and how far with full strength.
        0x0c reach: [f32; 2],
        0x24 place: Transform,
        0x94 color: Vec3,
        /// Shines: 1 on scenery, 2 on actors.
        0xa5 on: u8,
        /// Shines on both sides, whatever way a surface looks.
        0xa6 is_even: u8,
        /// 1: only changes the opacity.
        0xa7 changes: u8,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Everywhere,
    /// From far away, along this direction.
    Sun(Vec3),
    Lamp { at: Vec3, reach: f32, full: f32, is_even: bool },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    kind: Kind,
    color: Vec3,
}

/// Points of a mesh in its own space, and where it stands.
#[derive(Clone, Copy)]
pub struct Lit<'a> {
    pub points: &'a [Vec3],
    pub normals: &'a [Vec3],
    pub place: &'a Transform,
    /// Around the whole mesh, in its own space. A radius of 0 stands for no limit.
    pub middle: Vec3,
    pub radius: f32,
    /// Where the points are in the world if something moves them there, like a wave.
    pub moved: Option<&'a [Vec3]>,
}

/// The original's `1 / sqrt(x)` from a table.
fn coarse_inverse_sqrt(x: f32) -> f32 {
    let bits = x.to_bits();
    let exponent = 0xbd80_0000u32.wrapping_sub(bits & 0x7f80_0000) >> 1 & 0x7f80_0000;
    f32::from_bits(exponent.wrapping_add(coarse_inverse_sqrt_mantissa(bits >> 13 & 0x7ff)))
}

fn apart(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] - b[i])
}

fn along(a: Vec3, b: Vec3) -> Wide {
    mul(a[2], b[2]) + mul(a[0], b[0]) + mul(a[1], b[1])
}

impl Light {
    pub fn new(kind: Kind, color: Vec3) -> Self {
        Self { kind, color }
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// The way from a place to where the light comes from, of length 1, and how bright it is there. `None` for light from everywhere, and
    /// for a lamp that does not reach the place. For shadows, not for what is lit: how a surface looks at the light does not count.
    pub fn comes_from(&self, place: Vec3) -> Option<(Vec3, f32)> {
        const SEEN_BRIGHTNESS: Vec3 = [0.3, 0.59, 0.11];
        let brightness = self.color.iter().zip(SEEN_BRIGHTNESS).map(|(c, w)| c * w).sum::<f32>();
        match self.kind {
            Kind::Everywhere => None,
            Kind::Sun(direction) => Some((direction.map(|c| -c), brightness)),
            Kind::Lamp { at, reach, full, .. } => {
                let way = apart(at, place);
                let distance = length_squared(way).sqrt() as f32;
                if distance >= reach || distance == 0.0 {
                    return None;
                }
                let share = if distance <= full { 1.0 } else { (reach * reach - distance * distance) / (reach * reach - full * full) };
                Some((way.map(|c| c / distance), brightness * share))
            }
        }
    }

    /// `None` for a lamp that is off or does not shine on actors.
    pub fn on_actors(raw: &RawLamp) -> Option<Result<Self, u32>> {
        const ACTORS: u8 = 2;
        const ONLY_OPACITY: u8 = 1;
        if raw.is_on == 0 || raw.on & ACTORS == 0 || raw.changes == ONLY_OPACITY {
            return None;
        }
        let kind = match raw.kind {
            1 => Kind::Sun(raw.place.rotation.map(|axis| axis[2])),
            2 => {
                let [reach, full] = raw.reach;
                Kind::Lamp { at: raw.place.position, reach, full, is_even: raw.is_even != 0 }
            }
            4 => Kind::Everywhere,
            // Fog hangs in the same list. It gives no light, whatever it says about actors.
            6 => return None,
            other => return Some(Err(other)),
        };
        Some(Ok(Self { kind, color: raw.color }))
    }

    /// Whether it can shine on something inside a sphere.
    pub fn reaches(&self, middle: Vec3, radius: f32) -> bool {
        match self.kind {
            Kind::Lamp { at, reach, .. } => {
                let limit = reach + radius;
                length_squared(apart(middle, at)) < mul(limit, limit)
            }
            _ => true,
        }
    }

    /// Adds its light to every point; what is the same everywhere goes into `ambient`.
    pub fn shine(&self, on: &Lit, ambient: &mut Vec3, light: &mut [Vec3]) {
        let give = |sum: &mut Vec3, strength: f32| {
            for (sum, color) in sum.iter_mut().zip(self.color) {
                *sum = (mul(color, strength) + Wide::from(*sum)) as f32;
            }
        };
        match self.kind {
            Kind::Everywhere => give(ambient, 1.0),
            Kind::Sun(direction) => {
                let own = on.place.rotation.map(|axis| along(axis, direction) as f32);
                for (sum, n) in light.iter_mut().zip(on.normals) {
                    let mut facing = mul(own[0], n[0]) as f32;
                    facing = (mul(own[1], n[1]) + Wide::from(facing)) as f32;
                    facing = (mul(own[2], n[2]) + Wide::from(facing)) as f32;
                    if facing < 0.0 {
                        give(sum, -facing);
                    }
                }
            }
            Kind::Lamp { at, reach, full, is_even } => {
                let stretch = on.place.largest_scale() as f32;
                let radius = on.radius * stretch;
                if radius != 0.0 {
                    let distance = length_squared(apart(at, on.place.point(on.middle))) as f32;
                    if reach < coarse_sqrt(distance) - radius {
                        return;
                    }
                }
                let [near, far] = [full, reach].map(|x| mul(x, x) as f32);
                let falling = if near == far { 1.0 } else { 1.0 / (Wide::from(far) - Wide::from(near)) as f32 };
                let own = on.place.inverse().point(at);
                /// A shape that is stretched by less counts as not stretched, and is lit in its own space.
                const STRETCHED: f32 = 0.05;
                let is_plain = !is_even && (Wide::from(stretch) - 1.0).abs() < Wide::from(STRETCHED);
                let stretch = if is_plain { 1.0 } else { stretch };
                for (i, ((sum, p), n)) in light.iter_mut().zip(on.points).zip(on.normals).enumerate() {
                    // Only what is not lit in its own space is lit where a wave took it.
                    let there = || on.moved.map_or_else(|| on.place.point(*p), |moved| moved[i]);
                    let way = if is_plain { apart(*p, own) } else { apart(at, there()) };
                    let squared = length_squared(way) as f32;
                    if squared >= far {
                        continue;
                    }
                    let mut strength = if squared < near { stretch } else { (far - squared) * stretch * falling };
                    if squared == 0.0 && near > 0.0 {
                        strength = 1.0;
                    } else if !is_even {
                        let facing = along(apart(*p, own), *n) as f32;
                        if facing >= 0.0 {
                            continue;
                        }
                        strength *= -facing * coarse_inverse_sqrt(squared);
                    }
                    give(sum, strength);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shine(light: Kind, at: Vec3, normal: Vec3) -> f32 {
        let place = Transform::default();
        let on = Lit { points: &[at], normals: &[normal], place: &place, middle: at, radius: 1.0, moved: None };
        let (mut ambient, mut sum) = ([0.0; 3], [[0.0; 3]]);
        Light { kind: light, color: [1.0, 0.5, 0.0] }.shine(&on, &mut ambient, &mut sum);
        assert_eq!(sum[0][1], sum[0][0] * 0.5);
        sum[0][0] + ambient[0]
    }

    const LAMP: Kind = Kind::Lamp { at: [0.0; 3], reach: 4.0, full: 2.0, is_even: false };

    #[test]
    fn a_lamp_grows_dim_between_its_two_distances() {
        let front = [-1.0, 0.0, 0.0];
        let close = |x: f32, y: f32| (x - y).abs() < 2e-3;
        assert!(close(shine(LAMP, [1.0, 0.0, 0.0], front), 1.0));
        assert!(close(shine(LAMP, [3.0, 0.0, 0.0], front), 7.0 / 12.0));
        assert_eq!(shine(LAMP, [4.0, 0.0, 0.0], front), 0.0);
        assert_eq!(shine(LAMP, [1.0, 0.0, 0.0], [1.0, 0.0, 0.0]), 0.0, "its back is dark");
        let even = Kind::Lamp { at: [0.0; 3], reach: 4.0, full: 2.0, is_even: true };
        assert_eq!(shine(even, [1.0, 0.0, 0.0], [1.0, 0.0, 0.0]), 1.0);
    }

    #[test]
    fn a_little_stretching_changes_no_light() {
        let lit = |stretch: f32| {
            let mut place = Transform::default();
            place.set_scale(&[[1.0, 0.0, 0.0], [0.0, stretch, 0.0], [0.0, 0.0, 1.0]]);
            let on = Lit { points: &[[1.0, 0.0, 0.0]], normals: &[[-1.0, 0.0, 0.0]], place: &place, middle: [0.0; 3], radius: 2.0, moved: None };
            let mut sum = [[0.0; 3]];
            Light { kind: LAMP, color: [1.0; 3] }.shine(&on, &mut [0.0; 3], &mut sum);
            sum[0][0]
        };
        assert_eq!(lit(1.04), lit(1.0));
        assert!(lit(1.2) > lit(1.0) * 1.1);
    }

    #[test]
    fn only_what_is_stretched_is_lit_where_a_wave_took_it() {
        let lit = |stretch: f32, moved: Option<&[Vec3]>| {
            let mut place = Transform::default();
            place.set_scale(&[[1.0, 0.0, 0.0], [0.0, stretch, 0.0], [0.0, 0.0, 1.0]]);
            let on = Lit { points: &[[3.0, 0.0, 0.0]], normals: &[[-1.0, 0.0, 0.0]], place: &place, middle: [0.0; 3], radius: 4.0, moved };
            let mut sum = [[0.0; 3]];
            Light { kind: LAMP, color: [1.0; 3] }.shine(&on, &mut [0.0; 3], &mut sum);
            sum[0][0]
        };
        let nearer: Option<&[Vec3]> = Some(&[[2.5, 0.0, 0.0]]);
        assert_eq!(lit(1.0, nearer), lit(1.0, None));
        assert!(lit(1.2, nearer) > lit(1.2, None) * 1.1);
    }

    #[test]
    fn the_sun_shines_against_its_direction() {
        let sun = Kind::Sun([0.0, 0.0, -1.0]);
        assert_eq!(shine(sun, [9.0; 3], [0.0, 0.0, 1.0]), 1.0);
        assert_eq!(shine(sun, [9.0; 3], [0.0, 0.0, -1.0]), 0.0);
        assert_eq!(shine(Kind::Everywhere, [9.0; 3], [0.0; 3]), 1.0);
    }

    #[test]
    fn the_coarse_root_is_close() {
        for x in [0.3f32, 1.0, 2.0, 5.5, 1000.0] {
            assert!((coarse_inverse_sqrt(x) * x.sqrt() - 1.0).abs() < 2e-3, "{x}");
        }
    }
}
