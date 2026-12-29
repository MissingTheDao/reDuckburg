//! What the game's own camera sees. Scripts and figures go by it: many an actor does nothing until it is on the screen.
//!
//! The original notes this while it draws. Here it belongs to the step, so that the size and the rate of the player's
//! picture change nothing in the game.

use crate::figure::Figure;
use crate::intersect::Aabb;
use crate::look::surface;
use crate::math::*;
use crate::scene::SceneNode;
use crate::transform::Transform;
use crate::view::{View, Window};
use crate::world::{custom, Content, Standard, World};
use osp_image::Id;

/// Flags of a scene node.
mod node_flag {
    pub const HIDDEN: u32 = 0x02;
    pub const LEFT_OUT: u32 = 0x20;
    /// What hangs at it is looked at even if itself is not seen.
    pub const CHILDREN_APART: u32 = 0x200;
}

/// The space that a camera sees: in front of it and between four planes through the eye.
#[derive(Clone, Debug, PartialEq)]
pub struct Sight {
    to_view: Transform,
    near: f32,
    /// Pointing outwards, in the view's space: left, right, top, bottom.
    edges: [Vec3; 4],
}

fn dot(a: Vec3, b: Vec3) -> Wide {
    mul(a[0], b[0]) + mul(a[1], b[1]) + mul(a[2], b[2])
}

fn is_same(a: &Aabb, b: &Aabb) -> bool {
    let apart = |a: Vec3, b: Vec3| (0..3).map(|i| (a[i] - b[i]).abs()).sum::<f32>();
    apart(a.min, b.min) < 0.01 && apart(a.max, b.max) < 0.01
}

/// Reaches farther to every side. At the upper sides the same is not farther.
fn is_around(outer: &Aabb, inner: &Aabb) -> bool {
    (0..3).all(|i| outer.min[i] <= inner.min[i] && outer.max[i] > inner.max[i])
}

/// Which sides of the seen space a box lies wholly within. Nothing in the box is asked for these again, and neither are a sector's
/// actors, though they can stand outside its box: then one is seen who is not in the picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Within {
    near: bool,
    edges: [bool; 4],
}

impl Within {
    const WHOLLY: Self = Self { near: true, edges: [true; 4] };
}

impl Sight {
    pub fn new(view: &View, window: &Window) -> Self {
        let [width, height] = view.size.map(|s| s as f32);
        let [left, top, wide, high] = window.rect([width, height]);
        // From the eye to the picture, in pixels.
        let [across, down] = view.scale.map(|s| s.abs() * view.distance);
        let [x, y] = view.center;
        let edge = |away: f32, reach: f32, along: fn(f32) -> [f32; 2]| {
            let [a, b] = along(away);
            normalized([a, b, -reach])
        };
        // The view's x points to the left, its y up.
        let edges = [
            edge(across, x - left, |a| [a, 0.0]),
            edge(across, left + wide - x, |a| [-a, 0.0]),
            edge(down, y - top, |a| [0.0, a]),
            edge(down, top + high - y, |a| [0.0, -a]),
        ];
        Self { to_view: view.to_view, near: view.near, edges }
    }

    /// Whether any of a sphere can be seen. With `limit`, what begins farther away cannot.
    pub fn sees_sphere(&self, middle: Vec3, radius: f32, limit: Option<f32>) -> bool {
        self.sees_sphere_of(Within::default(), middle, radius, limit)
    }

    fn sees_sphere_of(&self, within: Within, middle: Vec3, radius: f32, limit: Option<f32>) -> bool {
        let p = self.to_view.point(middle);
        let radius = Wide::from(radius);
        let depth = Wide::from(p[2]);
        (within.near || depth + radius >= Wide::from(self.near))
            && limit.is_none_or(|limit| depth - radius <= Wide::from(limit))
            && self.edges.iter().zip(within.edges).all(|(edge, within)| within || dot(*edge, p) <= radius)
    }

    pub fn sees_box(&self, bounds: &Aabb) -> bool {
        self.within(bounds).is_some()
    }

    /// For the actors of a sector. What it shows can reach farther than the sector itself. Some sectors have an empty box, one from
    /// the greatest number to the least: that lies within nothing, but is seen.
    fn within_sector(&self, own: &Aabb, shown: Option<&Aabb>) -> Option<Within> {
        let of_own = || if (0..3).all(|i| own.min[i] > own.max[i]) { Some(Within::default()) } else { self.within(own) };
        match shown.map(|shown| (shown, self.within(shown))) {
            Some((shown, within)) if is_same(shown, own) => within,
            // The sector itself is asked again just when all that it shows is in the picture.
            Some((shown, within)) if is_around(shown, own) && within != Some(Within::WHOLLY) => within,
            _ => of_own(),
        }
    }

    /// `None`: nothing of the box can be seen.
    fn within(&self, bounds: &Aabb) -> Option<Within> {
        let corners: [Vec3; 8] = std::array::from_fn(|corner| {
            let at = |i: usize| if corner >> i & 1 == 0 { bounds.min[i] } else { bounds.max[i] };
            self.to_view.point([at(0), at(1), at(2)])
        });
        let is_seen = corners.iter().any(|p| p[2] >= self.near) && self.edges.iter().all(|edge| corners.iter().any(|p| dot(*edge, *p) <= 0.0));
        is_seen.then(|| Within {
            near: corners.iter().all(|p| p[2] > self.near),
            edges: self.edges.map(|edge| corners.iter().all(|p| dot(edge, *p) < 0.0)),
        })
    }
}

impl World {
    /// The sector from which the game's own camera looks: the one noted for the camera, not where its `eye` is. The two change
    /// one step apart.
    pub fn sector_of_view(&self, root: Id<SceneNode>, eye: Vec3) -> Option<Id<SceneNode>> {
        let camera = self.main_camera().map(|c| &self.actors[self.actor_id(c).index()]);
        camera.and_then(|c| c.whereabouts.as_ref()?.sector).or_else(|| self.find_sector(root, eye))
    }

    /// Actors near the camera that a picture `width` times as wide as the game's own shows, but the game's camera does not see,
    /// and that do nothing until it does. True: it was seen before and still has its limbs, so it stands there frozen; false:
    /// nothing is drawn of it. What stands in front of them does not count here.
    pub fn waiting_at_the_sides(&self, width: f32) -> Vec<(Id<SceneNode>, bool)> {
        let (Some(view), Some(root)) = (self.view, self.sector_root) else { return vec![] };
        let [own, height] = view.size;
        let wide = (own as f32 * width).round();
        let center = [view.center[0] + (wide - own as f32) / 2.0, view.center[1]];
        let sight = Sight::new(&View { size: [wide as u32, height], center, ..view }, &Window::WHOLE);
        let from = self.sector_of_view(root, view.to_view.inverse().point([0.0; 3]));
        let others = from.into_iter().flat_map(|s| self.sector(s).in_sight.iter()).filter(|s| !s.1).map(|s| s.0);
        let near = from.into_iter().chain(others).flat_map(|s| self.sector(s).actors.iter().copied());
        near.filter_map(|actor| {
            let standard = self.standard_of(actor)?;
            let waits = standard.custom & custom::UNSEEN != 0
                && standard.custom & (custom::NO_LIMBS_UNSEEN | custom::STILL_UNSEEN) != 0
                && standard.flags & Standard::AWAKE != 0;
            let is_there = waits && self.is_seen(actor, &sight, Within::default(), standard.seen_until(None));
            is_there.then(|| (actor, self.nodes[actor.index()].child_count > 0))
        })
        .collect()
    }

    /// Whether an actor of a sector only has no limbs because the game's own camera has not seen it, and a wider picture with this sight shows where it is.
    /// Some, like the magic books, get them although nobody sees them, as soon as the hero is near.
    ///
    /// So it is, too, with one that sleeps because the hero is not near its sector yet, and with one that rests while he is farther away than its own limit.
    /// That can last while it stands in the middle of the picture, where the game shows nothing of it either: see `Fills::OwnIfWide`.
    ///
    /// But one that the game only shows when the hero is as good as at it is a surprise, and stays one: a star high above the city chase. All others with a
    /// limit have one of 20 and more.
    ///
    /// In the step in which that camera begins to see it, it still has none: they come with the next one. So this does not ask whether it is seen.
    pub(crate) fn waits_to_be_seen(&self, actor: Id<SceneNode>, sector: Id<SceneNode>, sight: &Sight) -> bool {
        let Some(standard) = self.standard_of(actor) else { return false };
        let node = &self.nodes[actor.index()];
        let has = |bits: u32| standard.custom & bits != 0;
        // One that is set up anew on waking can look otherwise then.
        let is_ready = standard.flags & Standard::AWAKE != 0 || standard.goes != 0;
        let is_here = standard.flags & (Standard::ACTIVE | Standard::SWITCHED_OFF) == Standard::ACTIVE && is_ready && node.flags & node_flag::LEFT_OUT == 0 && node.drawing & surface::IS_ACTOR != 0;
        const SURPRISE: u8 = 10;
        let is_surprise = has(custom::HIDDEN_WHEN_FAR) && standard.far_from < SURPRISE;
        let is_hidden_from_afar = has(custom::HIDDEN_WHEN_FAR) && (standard.flags & Standard::FAR != 0 || standard.flags & Standard::AWAKE == 0);
        let ends_at = Some(self.sector(sector).ends_at).filter(|end| *end != 0.0);
        is_here
            && !is_surprise
            && node.child_count == 0
            && (has(custom::NO_LIMBS_UNSEEN | custom::STILL_UNSEEN) || is_hidden_from_afar)
            && self.is_seen(actor, sight, Within::default(), standard.seen_until(ends_at))
    }

    /// The sector of the view and what one sees from it.
    fn drawn_sectors(&self, from: Option<Id<SceneNode>>) -> Vec<Id<SceneNode>> {
        let others = from.into_iter().flat_map(|s| self.sector(s).in_sight.iter()).filter(|s| !s.1).map(|s| s.0);
        from.into_iter().chain(others).collect()
    }

    /// Which sectors the picture seen from `from` shows in a flash. Only for these the flash comes nearer to its
    /// end: one that is out of sight still lights up when it comes into sight.
    pub(crate) fn step_flashes(&mut self, from: Option<Id<SceneNode>>, pictures: u8) {
        self.flashing.clear();
        if self.effects.hides_scene {
            return;
        }
        for sector in self.drawn_sectors(from) {
            let flash = &mut self.sector_mut(sector).flash;
            if *flash > 0 {
                *flash = flash.saturating_sub(pictures);
                self.flashing.push(sector);
            }
        }
    }

    /// Notes for every actor near the camera, and for those on the display, whether it is seen now. While the player has turned what is
    /// shown, also what only the game's own camera sees counts: nobody falls asleep who would be awake without that.
    /// `pictures`: how many the display shows meanwhile.
    pub fn note_seen(&mut self, pictures: u8) {
        if let (Some(view), Some(root)) = (self.view, self.sector_root) {
            let own = self.main_shot().filter(|_| self.players_turn.angle() != 0.0);
            let own = own.map(|(place, opening)| View::new(&place, opening, view.size));
            let sights: Vec<_> = [Some(view), own].iter().flatten().map(|view| Sight::new(view, &self.window)).collect();
            let from = self.sector_of_view(root, view.to_view.inverse().point([0.0; 3]));
            self.step_flashes(from, pictures);
            for sector in self.drawn_sectors(from) {
                self.note_seen_in(sector, &sights);
            }
        }
        let display = Sight::new(&self.display, &Window::WHOLE);
        for actor in (0..self.active.count).filter_map(|i| self.active.get(i)).collect::<Vec<_>>() {
            if self.nodes[actor.index()].child_count > 0 {
                let is_seen = self.is_seen(actor, &display, Within::default(), None);
                self.note(actor, is_seen);
            }
        }
    }

    /// Actors of a sector that is not seen stay as they were.
    fn note_seen_in(&mut self, sector: Id<SceneNode>, sights: &[Sight]) {
        let hides = self.effects.hides_scene;
        let own = self.sector(sector);
        let within = |sight: &Sight| if hides { Some(Within::default()) } else { self.actors_within(sector, sight) };
        let sights: Vec<_> = sights.iter().filter_map(|sight| Some((sight, within(sight)?))).collect();
        if sights.is_empty() {
            return;
        }
        let ends_at = Some(own.ends_at).filter(|end| *end != 0.0);
        for actor in own.actors.clone() {
            let Some(standard) = self.standard_of(actor) else { continue };
            let node = &self.nodes[actor.index()];
            if node.flags & node_flag::LEFT_OUT != 0
                || standard.flags & Standard::AWAKE == 0
                || node.drawing & surface::IS_ACTOR == 0
                || hides && standard.custom & custom::NEVER_STOPS == 0
            {
                continue;
            }
            let limit = standard.seen_until(ends_at);
            // Who grows faint in the distance is asked how far away he is in any case.
            let fades = standard.custom & custom::FADES != 0;
            let is_seen = sights.iter().any(|(sight, within)| self.is_seen(actor, sight, Within { near: within.near && !fades, ..*within }, limit));
            self.note(actor, is_seen);
            if is_seen && self.nodes[actor.index()].child_count > 0 {
                self.figure_mut(actor).count_shown();
            }
        }
    }

    fn is_seen(&self, actor: Id<SceneNode>, sight: &Sight, within: Within, limit: Option<f32>) -> bool {
        let node = &self.nodes[actor.index()];
        node.flags & node_flag::HIDDEN == 0 && surface::shows(node.drawing) && self.sees_ball(actor, sight, within, limit)
    }

    /// Whether anything of a sector can be in a picture.
    pub fn sees_room(&self, sector: Id<SceneNode>, sight: &Sight) -> bool {
        self.sees_actors_of(sector, sight)
    }

    /// Whether the actors of a sector can be seen at all.
    pub(crate) fn sees_actors_of(&self, sector: Id<SceneNode>, sight: &Sight) -> bool {
        self.actors_within(sector, sight).is_some()
    }

    fn actors_within(&self, sector: Id<SceneNode>, sight: &Sight) -> Option<Within> {
        sight.within_sector(&self.sector(sector).bounds, self.box_of(sector).as_ref())
    }

    /// Whether the ball around an actor, as its authors made it, reaches into the picture.
    pub(crate) fn sees_ball_of(&self, actor: Id<SceneNode>, sight: &Sight, limit: Option<f32>) -> bool {
        self.sees_ball(actor, sight, Within::default(), limit)
    }

    fn sees_ball(&self, actor: Id<SceneNode>, sight: &Sight, within: Within, limit: Option<f32>) -> bool {
        let node = &self.nodes[actor.index()];
        let (Some(bounds), Some(place)) = (node.bounds, node.to_world) else { return true };
        let [x, y, z, radius, ..] = self.solids.bounds[bounds.index()].0;
        let place = &self.transforms[place.index()];
        sight.sees_sphere_of(within, place.point([x, y, z]), (place.largest_scale() * Wide::from(radius)) as f32, limit)
    }

    /// The box around a piece of scenery and all that hangs at it.
    fn box_of(&self, node: Id<SceneNode>) -> Option<Aabb> {
        let node = &self.nodes[node.index()];
        let [a, b, c, d, e, f] = self.solids.bounds[node.bounds?.index()].0;
        let by = node.to_world.map_or([0.0; 3], |t| self.transforms[t.index()].position);
        Some(Aabb { min: add([a, b, c], by), max: add([d, e, f], by) })
    }

    /// Whether a piece of scenery can be seen: its box and those of all that it hangs at. The boxes stand still, even if the
    /// piece sways.
    pub(crate) fn sees_scenery(&self, piece: Id<SceneNode>, sight: &Sight) -> bool {
        let sees = |node: Id<SceneNode>| self.box_of(node).is_none_or(|b| sight.sees_box(&b));
        let apart = |node: Id<SceneNode>| self.nodes[node.index()].flags & node_flag::CHILDREN_APART != 0;
        let above = std::iter::successors(self.nodes[piece.index()].parent, |n| self.nodes[n.index()].parent);
        sees(piece) && above.take_while(|n| Some(*n) != self.sector_root).all(|n| apart(n) || sees(n))
    }

    fn standard_of(&self, node: Id<SceneNode>) -> Option<&Standard> {
        let Content::Actor(actor) = self.nodes[node.index()].content else { return None };
        self.actors[actor.index()].standard.as_deref()
    }

    fn note(&mut self, actor: Id<SceneNode>, is_seen: bool) {
        let Content::Actor(actor) = self.nodes[actor.index()].content else { return };
        let Some(standard) = self.actors[actor.index()].standard.as_deref_mut() else { return };
        if is_seen {
            standard.custom &= !custom::UNSEEN;
            standard.flags |= Standard::SEEN;
        } else {
            standard.custom |= custom::UNSEEN;
            standard.flags &= !Standard::SEEN;
        }
    }
}

impl Figure {
    /// Goes round from 0 to `shown_every`, which does not come up itself.
    fn count_shown(&mut self) {
        self.shown_count = self.shown_count.wrapping_add(1);
        if i32::from(self.shown_count) == i32::from(self.shown_every) {
            self.shown_count = 0;
        }
    }
}

impl Standard {
    /// How far away it can be seen: some grow faint in the distance until nothing is left.
    fn seen_until(&self, sector_ends: Option<f32>) -> Option<f32> {
        let [start, end] = self.fades.map(f32::from);
        if self.custom & custom::FADES == 0 {
            return sector_ends;
        }
        match sector_ends {
            None => Some(end).filter(|end| *end != 0.0),
            Some(sector) if start < sector => Some(end.min(sector)).filter(|end| *end != 0.0),
            sector => sector,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sight(window: Window) -> Sight {
        // Looks along the view's z, a right angle wide.
        let view = View {
            size: [640, 480],
            to_view: Transform::default(),
            distance: 0.1,
            scale: [-3200.0, -3200.0],
            center: [320.0, 240.0],
            near: 0.25,
        };
        Sight::new(&view, &window)
    }

    #[test]
    fn a_sphere_is_seen_until_its_last_bit_is_outside() {
        let sight = sight(Window::WHOLE);
        assert!(sight.sees_sphere([0.0, 0.0, 10.0], 1.0, None));
        // The edges are at 45 degrees: a sphere of 1 touches them from 10 + the root of 2.
        for side in [-1.0, 1.0] {
            assert!(sight.sees_sphere([11.4 * side, 0.0, 10.0], 1.0, None));
            assert!(!sight.sees_sphere([11.5 * side, 0.0, 10.0], 1.0, None));
            // Up and down it is 240 in 320.
            assert!(sight.sees_sphere([0.0, 8.7 * side, 10.0], 1.0, None));
            assert!(!sight.sees_sphere([0.0, 8.8 * side, 10.0], 1.0, None));
        }
        assert!(sight.sees_sphere([0.0, 0.0, -0.7], 1.0, None));
        assert!(!sight.sees_sphere([0.0, 0.0, -0.8], 1.0, None));
        assert!(sight.sees_sphere([0.0, 0.0, 10.0], 1.0, Some(9.0)));
        assert!(!sight.sees_sphere([0.0, 0.0, 10.0], 1.0, Some(8.9)));
    }

    /// The boxes and what the original makes of them.
    #[test]
    fn a_sector_goes_by_its_own_box_or_by_what_it_shows() {
        let sight = sight(Window::WHOLE);
        let of = |x: f32, y: f32, near: f32, far: f32| Aabb { min: [-x, -y, near], max: [x, y, far] };
        let nothing = Aabb { min: [f32::MAX; 3], max: [-f32::MAX; 3] };
        let (inside, wide, wider) = (of(1.0, 1.0, 9.0, 11.0), of(50.0, 1.0, 9.0, 11.0), of(60.0, 2.0, 8.0, 12.0));
        let [of_wide, of_wider] = [wide, wider].map(|b| sight.within(&b).unwrap());
        assert!(of_wide != Within::WHOLLY && of_wide != Within::default());
        for (own, shown, within) in [
            (inside, None, Within::WHOLLY),
            (inside, Some(wider), of_wider),
            // Does not reach farther to every side.
            (inside, Some(wide), Within::WHOLLY),
            (wide, Some(inside), of_wide),
            (wide, Some(wide), of_wide),
            // Empty: only what is shown in part counts.
            (nothing, Some(wide), of_wide),
            (nothing, Some(inside), Within::default()),
            (nothing, None, Within::default()),
        ] {
            assert_eq!(sight.within_sector(&own, shown.as_ref()), Some(within), "{own:?} {shown:?}");
        }
        assert_eq!(sight.within_sector(&nothing, Some(&of(1.0, 1.0, -9.0, -8.0))), None);
    }

    /// A room that lies wholly between two edges of the picture vouches for its actors there, wherever they stand.
    #[test]
    fn what_a_box_lies_within_is_not_asked_again() {
        let sight = sight(Window::WHOLE);
        let small = Aabb { min: [-1.0, -1.0, 9.0], max: [1.0, 1.0, 11.0] };
        let all = Within::WHOLLY;
        assert_eq!(sight.within(&small), Some(all));
        assert_eq!(sight.within(&Aabb { min: [90.0, 0.0, 1.0], max: [91.0, 1.0, 2.0] }), None);
        // The view's x points to the left.
        let left = sight.within(&Aabb { min: [-1.0, -1.0, 9.0], max: [30.0, 1.0, 11.0] }).unwrap();
        assert_eq!((left.near, left.edges.iter().filter(|within| !**within).count()), (true, 1));
        let sees = |within: Within, middle: Vec3, limit: Option<f32>| sight.sees_sphere_of(within, middle, 1.0, limit);
        for (middle, by_left) in [([50.0, 0.0, 10.0], false), ([-50.0, 0.0, 10.0], true), ([0.0, 50.0, 10.0], true), ([0.0, 0.0, -10.0], true)] {
            assert_eq!([Within::default(), left, all].map(|within| sees(within, middle, None)), [false, by_left && middle[2] > 0.0, true], "{middle:?}");
        }
        assert!(!sees(all, [0.0, 0.0, 50.0], Some(20.0)), "how far one sees is always asked");
    }

    #[test]
    fn a_narrow_window_shows_less() {
        let half = sight(Window { left: 500, ..Window::WHOLE });
        // The view's x points to the left.
        assert!(half.sees_sphere([-3.0, 0.0, 10.0], 1.0, None));
        assert!(half.sees_sphere([0.9, 0.0, 10.0], 1.0, None));
        assert!(!half.sees_sphere([1.1, 0.0, 10.0], 1.0, None));
    }

    #[test]
    fn a_box_around_the_eye_is_seen() {
        let sight = sight(Window::WHOLE);
        assert!(sight.sees_box(&Aabb { min: [-50.0; 3], max: [50.0; 3] }));
        assert!(!sight.sees_box(&Aabb { min: [-50.0, -50.0, -50.0], max: [50.0, 50.0, 0.0] }));
        assert!(!sight.sees_box(&Aabb { min: [20.0, -1.0, 1.0], max: [30.0, 1.0, 10.0] }));
        assert!(sight.sees_box(&Aabb { min: [9.0, -1.0, 1.0], max: [30.0, 1.0, 10.0] }));
    }
}
