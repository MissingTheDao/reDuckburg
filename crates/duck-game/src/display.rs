//! What hangs on the display belongs together in groups, and in a wide picture a group stays whole: it goes to the edge that it stands at, or
//! stays in the middle. The game knows no groups. But in all its levels the things of a group hang at the same few places, so the place where
//! something first hangs says who it is. From then on it goes by the thing, wherever it moves.

use osp_engine::draw::{Anchor, Sticks};
use osp_engine::math::{hypot, Vec3};
use osp_engine::scene::SceneNode;
use osp_engine::world::{Content, Standard, World};
use osp_image::Id;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    /// How many stars there are.
    Stars,
    Lives,
    /// How often the boss has to be hit.
    Boss,
    /// What is left in Donald's battery, against the last boss.
    Power,
    /// The time that is left in a book.
    Book,
    /// What was found in the level: the piece and three toys.
    Found,
}

/// In hundredths of the original's screen, from the left and from the top.
type Place = [f32; 2];

impl Group {
    pub const ALL: [Self; 6] = [Self::Stars, Self::Lives, Self::Boss, Self::Power, Self::Book, Self::Found];

    /// Where its things hang. More than one row: there is one for the usual levels, one for those in which Donald runs away, one for the bosses.
    pub fn places(self) -> &'static [&'static [Place]] {
        match self {
            Self::Stars => &[&[[11.4, 8.9], [11.3, 8.9], [2.5, 23.0], [5.7, 23.0]], &[[15.4, 12.9], [14.7, 12.7], [8.0, 23.8], [10.9, 23.8]]],
            Self::Lives => &[
                &[[89.2, 8.9], [89.1, 8.9], [94.5, 23.0], [97.5, 23.0]],
                &[[81.2, 12.8], [81.2, 12.7], [84.8, 23.8], [87.8, 23.8]],
                &[[85.0, 10.4], [72.7, 10.8], [77.2, 10.8]],
            ],
            Self::Boss => &[&[[15.5, 5.7]]],
            Self::Power => &[&[[10.0, 81.8]]],
            Self::Book => &[&[[50.0, 7.3], [47.2, 15.9], [52.2, 15.9]]],
            // It comes up from below.
            Self::Found => &[&[[20.3, 104.9], [50.0, 104.7], [64.9, 104.9], [79.7, 104.9]]],
        }
    }

    pub fn anchor(self) -> Anchor {
        match self {
            Self::Stars | Self::Boss | Self::Power => Anchor::Left,
            Self::Lives => Anchor::Right,
            Self::Book | Self::Found => Anchor::Center,
        }
    }

    /// See [`osp_engine::draw::DrawList::edge`].
    pub fn edge(self) -> f32 {
        match self.anchor() {
            Anchor::Left => -1.0,
            Anchor::Right => 1.0,
            _ => 0.0,
        }
    }

    fn at(place: Place) -> Option<Self> {
        const NEAR: f32 = 0.2;
        let is_here = |p: &Place| (0..2).all(|i| (p[i] - place[i]).abs() < NEAR);
        Self::ALL.into_iter().find(|group| group.places().iter().any(|row| row.iter().any(is_here)))
    }
}

/// Numbers of the models that all levels share: a star that flies to its counter, and what flies from there to the lives for a hundred of them.
const STAR: u32 = 5;
const LIFE_FOR_STARS: u32 = 6;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Who {
    Of(Group),
    /// On its way to a counter: from an edge or from the middle.
    Flies { to: Group, from: f32 },
    /// Stays where the game has it.
    Unknown,
}

#[derive(Clone, Copy, Debug)]
struct Thing {
    who: Who,
    first: Place,
    last: Place,
    /// See [`osp_engine::draw::DrawList::edge`]: in the step before the last and in the last.
    edges: [f32; 2],
}

/// The faces of a boss come rolling in from the right, one after the other, when the fight begins. Before that they wait outside the
/// original's picture, but not outside a wide one. Their places are left of this.
pub const BOSS: Sticks = Sticks::ByPart { left_until: 30.0 };

/// Everything that hangs on the display now.
#[derive(Clone, Debug, Default)]
pub struct Hanging(BTreeMap<usize, Thing>);

fn far(a: Place, b: Place) -> f32 {
    hypot(a[0] - b[0], a[1] - b[1])
}

impl Hanging {
    /// After each step.
    pub fn note(&mut self, world: &World) {
        let mut now = BTreeMap::new();
        for node in (0..world.active.count).filter_map(|i| world.active.get(i)) {
            let Some((place, model)) = place_of(world, node) else { continue };
            let known = self.0.get(&node.index()).copied();
            now.insert(node.index(), goes_on(known, place, model));
        }
        self.0 = now;
    }

    /// How something goes along with the edges, at a moment from the step before the last (0) to the last (1).
    pub fn sticks(&self, node: Id<SceneNode>, moment: f32) -> Sticks {
        let Some(thing) = self.0.get(&node.index()) else { return Sticks::Whole(0.0) };
        if thing.who == Who::Of(Group::Boss) {
            return BOSS;
        }
        let [before, now] = thing.edges;
        Sticks::Whole(if moment >= 1.0 { now } else { before + (now - before) * moment })
    }
}

/// Where an actor hangs, and the number of its model if it was made while the level runs.
fn place_of(world: &World, node: Id<SceneNode>) -> Option<(Place, Option<u32>)> {
    let own = &world.nodes[node.index()];
    let Content::Actor(actor) = own.content else { return None };
    let standard = world.actors[actor.index()].standard.as_ref()?;
    let at: Vec3 = world.transforms[own.to_world?.index()].position;
    let [x, y] = world.display.place_of(at);
    let [width, height] = world.display.size.map(|s| s as f32);
    Some(([x * 100.0 / width, y * 100.0 / height], (standard.number >= Standard::FIRST_SPAWNED).then_some(standard.model)))
}

fn goes_on(known: Option<Thing>, place: Place, model: Option<u32>) -> Thing {
    /// Further away from its goal by so much, it is another one that begins.
    const ANOTHER: f32 = 5.0;
    let begin = || {
        let who = match (model, Group::at(place)) {
            (Some(STAR), _) => Who::Flies { to: Group::Stars, from: 0.0 },
            (Some(LIFE_FOR_STARS), _) => Who::Flies { to: Group::Lives, from: Group::Stars.edge() },
            (_, Some(group)) => Who::Of(group),
            _ => Who::Unknown,
        };
        let edge = match who {
            Who::Of(group) => group.edge(),
            Who::Flies { from, .. } => from,
            Who::Unknown => 0.0,
        };
        Thing { who, first: place, last: place, edges: [edge; 2] }
    };
    let Some(mut thing) = known else { return begin() };
    if let Who::Unknown = thing.who {
        // What comes from outside the picture to its place, and what Donald found and flies to the lives.
        if Group::at(place).is_some() {
            return begin();
        }
        if flies_to_lives(thing.last, place) {
            (thing.who, thing.first) = (Who::Flies { to: Group::Lives, from: 0.0 }, thing.last);
        }
    }
    if let Who::Flies { to, from } = thing.who {
        let goal = goal(to);
        if far(place, goal) > far(thing.last, goal) + ANOTHER {
            return begin();
        }
        let edge = from + (to.edge() - from) * part_of_way(thing.first, place, goal);
        thing.edges = [thing.edges[1], edge];
    } else {
        thing.edges[0] = thing.edges[1];
    }
    thing.last = place;
    thing
}

/// The picture of a counter. In the levels in which Donald runs away it hangs a little nearer to the middle, which is near enough.
fn goal(to: Group) -> Place {
    to.places()[0][0]
}

/// 0 where it began, 1 at the counter: flying things are gone shortly before they reach it.
fn part_of_way(first: Place, place: Place, goal: Place) -> f32 {
    const GONE: f32 = 9.5;
    let whole = far(first, goal) - GONE;
    if whole <= 0.0 { 1.0 } else { ((far(first, goal) - far(place, goal)) / whole).clamp(0.0, 1.0) }
}

/// Fast and straight. Nothing else on the display moves like this.
fn flies_to_lives(last: Place, place: Place) -> bool {
    const FAST: f32 = 1.5;
    const STRAIGHT: f32 = 0.995;
    let goal = goal(Group::Lives);
    let (way, left) = ([place[0] - last[0], place[1] - last[1]], [goal[0] - last[0], goal[1] - last[1]]);
    let (step, whole) = (far(last, place), far(last, goal));
    step > FAST && step < whole && (way[0] * left[0] + way[1] * left[1]) / (step * whole) > STRAIGHT
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_group_is_known_by_its_first_place_and_keeps_together_afterwards() {
        for group in Group::ALL {
            for place in group.places().iter().copied().flatten() {
                let hangs = goes_on(None, *place, None);
                assert_eq!((hangs.who, hangs.edges), (Who::Of(group), [group.edge(); 2]), "{place:?}");
                // Wherever it goes, for example up from below into the picture.
                let moved = goes_on(Some(hangs), [place[0], place[1] - 20.0], None);
                assert_eq!(moved.edges, [group.edge(); 2], "{group:?}");
            }
        }
        assert_eq!(goes_on(None, [30.0, 40.0], None).who, Who::Unknown);
    }

    /// Goes from one place to another in so many steps, and gives where it goes along with the edge.
    fn flight(from: Place, to: Place, steps: usize, model: Option<u32>) -> Vec<f32> {
        let mut thing = None;
        let along = |n: usize| std::array::from_fn(|i| from[i] + (to[i] - from[i]) * n as f32 / steps as f32);
        (0..=steps).map(|n| *thing.insert(goes_on(thing, along(n), model))).map(|t| t.edges[1]).collect()
    }

    /// Ways that were seen in the game.
    #[test]
    fn what_flies_does_not_jump() {
        let star = flight([49.9, 50.7], [17.3, 15.9], 40, Some(STAR));
        assert!(star[0] == 0.0 && star[40] < -0.99, "{star:?}");
        let life = flight([17.5, 12.8], [79.5, 12.9], 29, Some(LIFE_FOR_STARS));
        assert!(life[0] == -1.0 && life[29] > 0.95, "{life:?}");
        for (from, to, steps) in [([35.8, 53.5], [85.0, 12.3], 15), ([54.6, 64.9], [86.4, 13.2], 15), ([33.6, 58.9], [77.5, 17.4], 10)] {
            let found = flight(from, to, steps, None);
            assert!(found[0] == 0.0 && found[steps] > 0.9, "{found:?}");
            assert!(found.windows(2).all(|w| w[1] >= w[0] && w[1] - w[0] < 2.5 / steps as f32), "{found:?}");
        }
        assert!([star, life].iter().all(|way| way.windows(2).all(|w| (w[1] - w[0]).abs() < 0.1)));
    }

    #[test]
    fn the_next_star_begins_anew() {
        let mut thing = goes_on(None, [50.0, 50.0], Some(STAR));
        for n in 0..10 {
            thing = goes_on(Some(thing), [50.0 - 3.0 * n as f32, 50.0 - 3.0 * n as f32], Some(STAR));
        }
        assert!(thing.edges[1] < -0.5);
        assert_eq!(goes_on(Some(thing), [60.0, 40.0], Some(STAR)).edges, [0.0; 2]);
    }
}
