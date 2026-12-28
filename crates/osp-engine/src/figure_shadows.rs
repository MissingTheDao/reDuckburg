//! Where the light on each figure comes from, for shadows in the figures' own shapes. The original has only a round spot under Donald; these
//! are a wish of the host, see [`DrawList::wants_figure_shadows`](crate::draw::DrawList::wants_figure_shadows).
//!
//! The figures have a light of their own, apart from the one that is painted into the scenery: suns and lamps of the sector they are in. All
//! of them together give one direction. It is kept as a vector: where lights from two sides are equally strong it is short, and a short one
//! makes a faint shadow. So when one lamp takes over from another the shadow grows faint and comes back on the other side, and never swings.
//!
//! All of this is only looked at. It lies beside the world, and no step of the game can read it.

use crate::intersect::Segment;
use crate::light::{Kind, Light};
use crate::math::*;
use crate::scene::SceneNode;
use crate::scenery::InSight;
use crate::world::{custom, World};
use osp_image::Id;
use std::collections::HashMap;

/// A sun of our own, for levels in which the game's stands straight above, so that everybody would hide their own shadow, or where it does
/// not fit what is painted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OwnSun {
    /// The way to it.
    pub to_sun: Vec3,
    /// Takes the place of every sun, not only of those straight above.
    pub instead_of_all: bool,
}

impl OwnSun {
    /// From degrees: around the vertical, 0 along x and 90 along y, and above the horizon.
    pub fn at(around: f32, height: f32, instead_of_all: bool) -> Self {
        let [(y, x), (up, flat)] = [around, height].map(|degrees| sin_cos(Wide::from(degrees.to_radians())));
        Self { to_sun: [x * flat, y * flat, up], instead_of_all }
    }
}

/// For every figure near the camera the way to its light, as long as the light is clear: 1 if all comes from one side.
#[derive(Clone, Debug, Default)]
pub struct FigureLights {
    own_sun: Option<OwnSun>,
    before: HashMap<usize, Followed>,
    now: HashMap<usize, Followed>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Followed {
    light: Vec3,
    /// How far it counts as high in the air, from 0 to 1.
    high: f32,
    /// How far its shape lies on the ground below it, from 0 to 1.
    beside: f32,
    /// Where the figure stands.
    at: Vec3,
}

fn length(v: Vec3) -> f32 {
    length_squared(v).sqrt() as f32
}

fn towards(from: Vec3, to: Vec3, share: f32) -> Vec3 {
    std::array::from_fn(|i| from[i] + (to[i] - from[i]) * share)
}

/// No light stands lower than this, as height over width: long shadows come apart, and end behind the next wall.
const LOWEST: f32 = 1.0;

/// The shadow of a figure in its own shape, at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OwnShadow {
    /// Of length 1.
    pub to_light: Vec3,
    /// 1 if all light comes from one side.
    pub clear: f32,
    /// From 0 for who stands or hops to 1 high in the air. Up there the shape lies somewhere else, or on a wall, and says nothing about where
    /// somebody comes down. So it goes, and the round spot straight below comes in its place.
    pub high: f32,
    /// 1 if the shape lies on the same ground as the figure's feet, 0 if on a wall, or beside the crate that the figure is over.
    pub beside: f32,
}

/// Between these heights over the ground one shadow gives way to the other. Donald's hops get 2.9 high, most of his jumps 5.1, his high ones
/// 7.8, and off a spring 12.5: so the spot is there in every usual jump, and not in a hop.
const HIGH: [f32; 2] = [2.5, 5.0];

/// How far a height counts as high.
fn high_at(height: f32) -> f32 {
    let share = ((height - HIGH[0]) / (HIGH[1] - HIGH[0])).clamp(0.0, 1.0);
    share * share * (3.0 - 2.0 * share)
}

/// Whether a figure's shadow, from the legs to the head, lies on the ground that is below the figure, or on a slope of it.
fn lies_beside(world: &World, actor: Id<SceneNode>, sector: Id<SceneNode>, at: Vec3, light: Vec3, ground: Vec3) -> bool {
    const LENGTH: f32 = 20.0;
    const STEP: f32 = 0.5;
    const SLOPE: f32 = 0.5;
    const LEGS_AND_HEAD: [f32; 2] = [0.5, 1.8];
    let way = scale(light, -LENGTH / length(light).max(f32::EPSILON));
    LEGS_AND_HEAD.iter().all(|above| {
        let Some(there) = world.takes_shadow_of(actor, sector, Segment { start: add(at, [0.0, 0.0, *above]), dir: way }) else { return false };
        let [x, y, z] = add(there.point, scale(ground, -1.0));
        there.normal[2] > SLOPE && z.abs() < STEP + SLOPE * hypot(x, y)
    })
}

/// From a figure's feet to its middle.
const MIDDLE: f32 = 1.0;

/// The way to the light at a place, as long as it is clear.
pub fn light_at(lights: &[Light], place: Vec3, own_sun: Option<OwnSun>) -> Vec3 {
    /// As height of a way of length 1.
    const STRAIGHT_ABOVE: f32 = 0.97;
    /// Some lamps are nine times as strong as any sun, and would take over within a few steps.
    const STRONGEST: f32 = 1.5;
    let (mut sum, mut weights) = ([0.0; 3], 0.0);
    for light in lights {
        let Some((mut way, strength)) = light.comes_from(place) else { continue };
        let is_sun = matches!(light.kind(), Kind::Sun(_));
        // Light from below throws nothing on the ground, and some suns take light away. A lamp, though, can be jumped over.
        if strength <= 0.0 || is_sun && way[2] < 0.0 {
            continue;
        }
        if let Some(own) = own_sun.filter(|own| is_sun && (own.instead_of_all || way[2] > STRAIGHT_ABOVE)) {
            way = own.to_sun;
        }
        way[2] = way[2].max(hypot(way[0], way[1]) * LOWEST);
        let weight = strength.min(STRONGEST).powi(2);
        sum = add(sum, scale(way, weight / length(way).max(f32::EPSILON)));
        weights += weight;
    }
    if weights > 0.0 { scale(sum, 1.0 / weights) } else { sum }
}

impl FigureLights {
    pub fn new(own_sun: Option<OwnSun>) -> Self {
        Self { own_sun, ..Self::default() }
    }

    /// After every step of the game, from the first one of the level on: who begins in the middle finds the light where it stands then, and
    /// has another picture for the first half second. So films and pictures of a play come from its beginning.
    ///
    /// Follows the light of each figure in these sectors.
    pub fn step<'a>(&mut self, world: &World, sectors: impl Iterator<Item = InSight<'a>>, seconds: f32) {
        /// In this time two thirds of a change are made.
        const LAG: f32 = 0.2;
        /// Nobody runs or falls as far in one step.
        const JUMP: f32 = 2.0;
        /// One shadow needs at least so long to give way to the other: at an edge the ground is far below from one step to the next.
        const GIVES_WAY: f32 = 0.15;
        /// The spot is back sooner where the shape comes onto a wall: a jump there is short.
        const COMES_BACK: f32 = 0.07;
        std::mem::swap(&mut self.before, &mut self.now);
        self.now.clear();
        // In the first picture of a level nothing grows.
        let is_first = self.before.is_empty();
        let share = 1.0 - exp(Wide::from(-seconds / LAG)) as f32;
        for InSight { sector, lights, .. } in sectors {
            for actor in &world.sector(sector).actors {
                let node = &world.nodes[actor.index()];
                let Some(place) = node.to_world.filter(|_| node.child_count > 0) else { continue };
                let at = world.transforms[place.index()].position;
                let light = light_at(lights, add(at, [0.0, 0.0, MIDDLE]), self.own_sun);
                let followed = match self.before.get(&actor.index()) {
                    // Set somewhere else, there is nothing to follow.
                    Some(before) if length(add(before.at, scale(at, -1.0))) > JUMP => light,
                    Some(before) => towards(before.light, light, share),
                    None if is_first => light,
                    None => [0.0; 3],
                };
                // Only who has a round spot can do without the shape, and only where the spot has ground to lie on.
                let has_spot = world.standard(*actor).custom & custom::SHADOW != 0;
                let ground = has_spot.then(|| world.ground_below(*actor, sector)).flatten();
                let high = ground.map_or(0.0, |ground| high_at(at[2] - ground.point[2]));
                let is_beside = ground.is_none_or(|ground| {
                    let steep = [followed[0], followed[1], followed[2].max(hypot(followed[0], followed[1]) * LOWEST)];
                    lies_beside(world, *actor, sector, at, steep, ground.point)
                });
                let (mut high, mut beside) = (high, f32::from(u8::from(is_beside)));
                if let Some(before) = self.before.get(&actor.index()) {
                    let most = seconds / GIVES_WAY;
                    high = high.clamp(before.high - most, before.high + most);
                    beside = beside.clamp(before.beside - seconds / COMES_BACK, before.beside + most);
                }
                self.now.insert(actor.index(), Followed { light: followed, high, beside, at });
            }
        }
    }

    /// The shadow of a figure at a moment between the last two steps. `None` in even light.
    pub fn of(&self, actor: Id<SceneNode>, moment: f32) -> Option<OwnShadow> {
        const EVEN: f32 = 0.02;
        let now = self.now.get(&actor.index())?;
        let before = self.before.get(&actor.index()).unwrap_or(now);
        let mut way = towards(before.light, now.light, moment);
        let clear = length(way);
        // On the way from one light to another it could sink.
        way[2] = way[2].max(hypot(way[0], way[1]) * LOWEST);
        let between = |before: f32, now: f32| before + (now - before) * moment;
        let (high, beside) = (between(before.high, now.high), between(before.beside, now.beside));
        (clear > EVEN).then(|| OwnShadow { to_light: scale(way, 1.0 / length(way)), clear: clear.min(1.0), high, beside })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sun(to_sun: Vec3) -> Light {
        Light::new(Kind::Sun(scale(to_sun, -1.0)), [1.0; 3])
    }

    fn lamp(at: Vec3) -> Light {
        Light::new(Kind::Lamp { at, reach: 10.0, full: 5.0, is_even: false }, [4.0; 3])
    }

    #[test]
    fn two_equal_lights_from_two_sides_make_none() {
        let light = light_at(&[lamp([3.0, 0.0, 0.0]), lamp([-3.0, 0.0, 0.0])], [0.0; 3], None);
        let [x, y, _] = light;
        assert!(x.abs() < 1e-6 && y.abs() < 1e-6 && length(light) < 0.75, "{light:?}");
        let one = light_at(&[lamp([3.0, 0.0, 0.0])], [0.0; 3], None);
        assert!((length(one) - 1.0).abs() < 1e-5 && one[0] > 0.7 && one[2] > 0.7, "raised to 45 degrees: {one:?}");
    }

    #[test]
    fn our_sun_stands_in_for_one_straight_above_and_for_others_only_if_told() {
        let own = |all| Some(OwnSun::at(90.0, 60.0, all));
        let above = light_at(&[sun([0.0, 0.0, 1.0])], [0.0; 3], own(false));
        assert!((above[1] - 0.5).abs() < 1e-3, "{above:?}");
        let slanted = [sun([0.6, 0.0, 0.8])];
        assert!((light_at(&slanted, [0.0; 3], own(false))[0] - 0.6).abs() < 1e-3);
        assert!(light_at(&slanted, [0.0; 3], own(true))[0].abs() < 1e-3);
    }

    #[test]
    fn a_sun_below_and_one_that_darkens_do_not_count() {
        let dark = Light::new(Kind::Sun([1.0, 0.0, 0.0]), [-1.0; 3]);
        assert_eq!(light_at(&[sun([0.0, 0.0, -1.0]), dark], [0.0; 3], None), [0.0; 3]);
    }

    #[test]
    fn a_hop_keeps_the_shape_and_every_jump_has_the_spot() {
        assert_eq!([0.0, 2.5, 7.8, 12.5].map(high_at), [0.0, 0.0, 1.0, 1.0]);
        assert!(high_at(2.9) < 0.1 && high_at(5.1) == 1.0, "a hop and a usual jump");
        // No jump of its own at either end: over a step at full speed it changes little.
        assert!((0..80).all(|i| (high_at(i as f32 / 10.0 + 0.3) - high_at(i as f32 / 10.0)).abs() < 0.2));
    }

    #[test]
    fn a_light_that_jumps_fades_over_and_the_time_counts_not_the_steps() {
        // For the same reason a run that begins later is not the same at once, see `FigureLights::step`.
        let follow = |steps: usize| {
            let mut light = [1.0, 0.0, 1.0];
            for _ in 0..steps {
                light = towards(light, [-1.0, 0.0, 1.0], 1.0 - (-0.4 / 0.2 / steps as f32).exp());
            }
            light
        };
        let [few, many] = [follow(4), follow(40)];
        assert!((few[0] - many[0]).abs() < 1e-4, "{few:?} {many:?}");
    }
}
