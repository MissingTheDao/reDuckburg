//! Where the light on each figure comes from, for shadows in the figures' own shapes. The original has only a round spot under Donald; these
//! are a wish of the host, see [`DrawList::wants_figure_shadows`](crate::draw::DrawList::wants_figure_shadows).
//!
//! Who has a round spot in the original has their own shape in its place, straight below, wherever the light is: so it says where one comes down.
//! The shadows of the others fall away from one light, which is the same everywhere in a room. The lamps in it would turn a shadow and make it
//! fainter with every step.
//!
//! All of this is only looked at. It lies beside the world, and no step of the game can read it.

use crate::light::{Kind, Light};
use crate::math::*;
use crate::scene::SceneNode;
use crate::scenery::InSight;
use crate::world::World;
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

/// The way to the light on every figure near the camera, of length 1 or a little less while it turns.
#[derive(Clone, Debug, Default)]
pub struct FigureLights {
    own_sun: Option<OwnSun>,
    before: HashMap<usize, Vec3>,
    now: HashMap<usize, Vec3>,
}

fn towards(from: Vec3, to: Vec3, share: f32) -> Vec3 {
    std::array::from_fn(|i| from[i] + (to[i] - from[i]) * share)
}

/// The way to the main light of a room: its strongest sun, or our own one. Of length 1.
pub fn main_light(lights: &[Light], own_sun: Option<OwnSun>) -> Vec3 {
    /// As height of a way of length 1. Under such a sun everybody would hide their own shadow.
    const STRAIGHT_ABOVE: f32 = 0.97;
    /// No light stands lower than this, as height over width: long shadows come apart, and end behind the next wall.
    const LOWEST: f32 = 1.3;
    const USUAL: Vec3 = [0.0, 0.5, 1.0];
    // Light from below throws nothing on the ground, and some suns take light away.
    let suns = lights.iter().filter(|l| matches!(l.kind(), Kind::Sun(_))).filter_map(|l| l.comes_from([0.0; 3])).filter(|(way, strength)| *strength > 0.0 && way[2] > 0.0);
    let strongest = suns.max_by(|a, b| a.1.total_cmp(&b.1)).map(|(way, _)| way);
    let fits = |way: &Vec3| own_sun.is_none_or(|own| !own.instead_of_all) && way[2] <= STRAIGHT_ABOVE;
    let mut way = strongest.filter(fits).unwrap_or(own_sun.map_or(USUAL, |own| own.to_sun));
    way[2] = way[2].max(hypot(way[0], way[1]) * LOWEST);
    normalized(way)
}

impl FigureLights {
    pub fn new(own_sun: Option<OwnSun>) -> Self {
        Self { own_sun, ..Self::default() }
    }

    /// After every step of the game, from the first one of the level on. Follows the light of each figure in these sectors.
    pub fn step<'a>(&mut self, world: &World, sectors: impl Iterator<Item = InSight<'a>>, seconds: f32) {
        /// In this time two thirds of a change are made.
        const LAG: f32 = 0.4;
        std::mem::swap(&mut self.before, &mut self.now);
        self.now.clear();
        let share = 1.0 - exp(Wide::from(-seconds / LAG)) as f32;
        for InSight { sector, lights, .. } in sectors {
            let light = main_light(lights, self.own_sun);
            for actor in &world.sector(sector).actors {
                let node = &world.nodes[actor.index()];
                if node.to_world.is_some() && node.child_count > 0 {
                    let followed = self.before.get(&actor.index()).map_or(light, |before| towards(*before, light, share));
                    self.now.insert(actor.index(), followed);
                }
            }
        }
    }

    /// The way to the light on a figure that has stood still in this light for long.
    pub fn at_rest(&self, lights: &[Light]) -> Vec3 {
        normalized(main_light(lights, self.own_sun))
    }

    /// The way to the light on a figure, of length 1, at a moment between the last two steps.
    pub fn of(&self, actor: Id<SceneNode>, moment: f32) -> Option<Vec3> {
        let now = self.now.get(&actor.index())?;
        let before = self.before.get(&actor.index()).unwrap_or(now);
        Some(normalized(towards(*before, *now, moment)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sun(to_sun: Vec3, strength: f32) -> Light {
        Light::new(Kind::Sun(scale(to_sun, -1.0)), [strength; 3])
    }

    #[test]
    fn a_lamp_turns_no_shadow() {
        let lamp = Light::new(Kind::Lamp { at: [3.0, 0.0, 0.0], reach: 10.0, full: 5.0, is_even: false }, [4.0; 3]);
        let suns = [sun([0.6, 0.0, 0.8], 1.0)];
        assert_eq!(main_light(&[suns[0].clone(), lamp.clone()], None), main_light(&suns, None));
        assert_eq!(main_light(&[lamp], Some(OwnSun::at(90.0, 60.0, false))), main_light(&[], Some(OwnSun::at(90.0, 60.0, false))));
    }

    #[test]
    fn our_sun_stands_in_for_one_straight_above_and_for_others_only_if_told() {
        let own = |all| Some(OwnSun::at(90.0, 60.0, all));
        assert!((main_light(&[sun([0.0, 0.0, 1.0], 1.0)], own(false))[1] - 0.5).abs() < 1e-3);
        let slanted = [sun([0.6, 0.0, 0.8], 1.0)];
        assert!((main_light(&slanted, own(false))[0] - 0.6).abs() < 1e-3);
        assert!(main_light(&slanted, own(true))[0].abs() < 1e-3);
    }

    #[test]
    fn the_strongest_sun_counts_and_none_from_below_or_that_darkens() {
        let suns = [sun([0.6, 0.0, 0.8], 1.0), sun([-0.6, 0.0, 0.8], 0.4), sun([0.0, 0.6, -0.8], 3.0), sun([0.0, 0.6, 0.8], -1.0)];
        assert!((main_light(&suns, None)[0] - 0.6).abs() < 1e-3);
    }

    #[test]
    fn a_low_sun_is_raised() {
        let [x, _, z] = main_light(&[sun([0.9, 0.0, 0.436], 1.0)], None);
        assert!((z / x - 1.3).abs() < 1e-3);
    }
}
