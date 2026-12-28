//! The player turns the camera to the side. The game has nothing like it, and scripts go by where the camera is when they say where it
//! goes next. So the game's own camera stays where it would be; only what is shown is turned, about what the camera looks at, and with
//! it the way that the stick for running points, and from where sounds are heard.

use crate::dynamics::angles::Turn;
use crate::dynamics::sub;
use crate::math::*;
use crate::scene::SceneNode;
use crate::sight::Along;
use crate::transform::Transform;
use crate::world::World;
use osp_image::Id;

const UP: Vec3 = [0.0, 0.0, 1.0];
/// How far it turns: where the camera looks along the way that the hero runs, and where it looks across it. There, in a side view, the
/// scenery soon ends.
const MOST_ALONG: f32 = 45.0 * std::f32::consts::PI / 180.0;
const MOST_ACROSS: f32 = 20.0 * std::f32::consts::PI / 180.0;
/// From when on a view counts as one from the side, in part and wholly: the sine of the angle between look and way.
const ACROSS: [f32; 2] = [0.6, 0.85];
/// So many seconds he has to run until his way counts for the most part.
const MEMORY: f32 = 1.5;
/// With the stick all the way, and back while the hero runs; for each second.
const SPEED: f32 = 2.0;
const BACK: f32 = 0.7;
/// How fast it gives way to a wall, and comes back when the wall is over.
const AT_WALLS: f32 = 2.5;
/// So much room it needs behind it.
const BEFORE_WALLS: f32 = 0.5;
/// A place that is this far from the one before is another shot.
const CUT: Wide = 2.0;
/// So far the hero gets in a second when he runs, not only shifts his feet.
const RUNS: f32 = 1.0;

/// Where the camera looks and by how much it is turned about that.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Shown {
    angle: f32,
    about: Vec3,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayersTurn {
    /// What the player wants in this step: 1 looks to the right, -1 to the left.
    pub wish: f32,
    /// In radians, against the clock as seen from above.
    angle: f32,
    /// What walls leave of it, now and a step before.
    now: Shown,
    before: Shown,
    /// How much the hero ran across what the camera looks along, lately: from 0 to 1. A new shot begins as the narrower one.
    across: f32,
    /// Where the game's camera and the hero were in the step before.
    last: Option<[Vec3; 2]>,
}

impl Default for PlayersTurn {
    fn default() -> Self {
        Self { wish: 0.0, angle: 0.0, now: Shown::default(), before: Shown::default(), across: 1.0, last: None }
    }
}

impl PlayersTurn {
    fn most(&self) -> f32 {
        let [some, all] = ACROSS;
        let part = ((self.across - some) / (all - some)).clamp(0.0, 1.0);
        let part = part * part * (3.0 - 2.0 * part);
        MOST_ALONG + (MOST_ACROSS - MOST_ALONG) * part
    }

    /// Looks at how the hero runs under what the camera sees. Only what lies in the plane counts.
    fn note_way(&mut self, seconds: f32, look: Vec3, way: Vec3) {
        let [look, way] = [look, way].map(|v| [v[0], v[1], 0.0]);
        let whole = (length_squared(look) * length_squared(way)).sqrt();
        if whole > 0.0 {
            let across = ((mul(look[0], way[1]) - mul(look[1], way[0])) / whole).abs() as f32;
            self.across += (across - self.across) * (seconds / MEMORY).min(1.0);
        }
    }

    /// By how much what is shown is turned.
    pub fn angle(&self) -> f32 {
        self.now.angle
    }

    /// How it goes on in a step of so many seconds.
    fn go_on(&mut self, seconds: f32, is_cut: bool, may_turn: bool, hero_runs: bool) {
        let wish = if may_turn { self.wish } else { 0.0 };
        self.before = self.now;
        if is_cut {
            (self.angle, self.now.angle, self.before.angle, self.across) = (0.0, 0.0, 0.0, 1.0);
        } else if wish != 0.0 {
            let most = self.most();
            // Beyond what is allowed now, where more was allowed before, it goes back slowly.
            let still = (self.angle.abs() - BACK * seconds).max(most);
            self.angle = (self.angle - wish * SPEED * seconds).clamp(-still, still);
        } else if hero_runs || !may_turn {
            let back = BACK * seconds;
            self.angle = if self.angle.abs() <= back { 0.0 } else { self.angle - back.copysign(self.angle) };
        }
    }

    /// Follows its angle as far as walls let it.
    fn give_way(&mut self, seconds: f32, free: f32) {
        if self.wish != 0.0 {
            // Pushing against a wall does not count for later.
            self.angle = free;
        }
        let most = AT_WALLS * seconds;
        self.now.angle += (free - self.now.angle).clamp(-most, most);
    }

    /// A camera as it is shown, at a moment from the step before the last (0) to the last (1).
    fn turned(&self, camera: Transform, moment: f32) -> Transform {
        let mix = |a: f32, b: f32| if moment >= 1.0 { b } else { a + (b - a) * moment };
        let angle = mix(self.before.angle, self.now.angle);
        if angle == 0.0 {
            return camera;
        }
        let about: Vec3 = std::array::from_fn(|i| mix(self.before.about[i], self.now.about[i]));
        let turn = Turn { angle, axis: UP };
        let mut turned = camera;
        turned.position = add(about, turn.apply(sub(camera.position, about)));
        turned.set_rotation(camera.rotation.map(|axis| turn.apply(axis)));
        turned
    }
}

impl World {
    /// At the end of a step, when everybody is at their place.
    pub(crate) fn step_players_turn(&mut self) {
        let Some(node) = self.showing_camera() else { return };
        let mechanics = self.actors[self.actor_id(node).index()].mechanics.as_ref();
        let (Some(about), Some(camera)) = (mechanics.map(|m| m.shot.target), self.place_in_world(node)) else { return };
        let Some(hero) = self.play.hero.and_then(|hero| self.place_in_world(hero)) else { return };
        let mut turn = self.players_turn;
        let seconds = self.clock.step as f32 / 1000.0;
        let far = |a: Vec3, b: Vec3| length_squared(sub(a, b)).sqrt();
        let is_cut = turn.last.is_none_or(|[last, _]| far(last, camera) > CUT);
        let hero_runs = turn.last.is_some_and(|[_, last]| far(last, hero) > Wide::from(RUNS * seconds));
        if let Some([_, last]) = turn.last.filter(|_| hero_runs && !is_cut) {
            turn.note_way(seconds, sub(about, camera), sub(hero, last));
        }
        turn.last = Some([camera, hero]);
        // Where the player chooses among lines, the scene stays as it was made.
        let chooses = self.effects.lines.iter().any(|l| l.sways && l.opacity > 0 && l.text.is_some());
        turn.go_on(seconds, is_cut, !chooses, hero_runs);
        turn.now.about = about;
        if is_cut {
            turn.before.about = about;
        }
        let free = if turn.angle == 0.0 { 0.0 } else { self.free_angle(node, about, sub(camera, about), turn.angle, turn.now.angle) };
        turn.give_way(seconds, free);
        self.players_turn = turn;
    }

    fn place_in_world(&self, node: Id<SceneNode>) -> Option<Vec3> {
        Some(self.transforms[self.nodes[node.index()].to_world?.index()].position)
    }

    /// The main camera's place as it is shown at a moment; every other camera's as it is.
    pub fn as_shown(&self, node: Id<SceneNode>, place: Transform, moment: f32) -> Transform {
        if self.showing_camera() == Some(node) { self.players_turn.turned(place, moment) } else { place }
    }

    /// How far a camera can turn before scenery comes between it and what it looks at. `way` leads from there to the camera.
    fn free_angle(&self, node: Id<SceneNode>, look: Vec3, way: Vec3, wanted: f32, shown: f32) -> f32 {
        const PARTS: i32 = 12;
        const FINER: usize = 4;
        let length = length_squared(way).sqrt() as f32;
        if length == 0.0 {
            return wanted;
        }
        let is_free = |angle: f32, room: f32| {
            let way = Turn { angle, axis: UP }.apply(scale(way, (1.0 + room / length).into()));
            self.first_on_line(node, look, way, Along::Scenery).flatten().is_none()
        };
        // The game's own place may be behind something. Then nothing changes, but for the way back.
        if !is_free(0.0, 0.0) {
            return if shown * wanted > 0.0 && shown.abs() < wanted.abs() { shown } else { wanted };
        }
        // Or it has a wall close behind it.
        let room = if is_free(0.0, BEFORE_WALLS) { BEFORE_WALLS } else { 0.0 };
        let is_free = |angle: f32| is_free(angle, room);
        let part = |n: i32| wanted * n as f32 / PARTS as f32;
        // From its own side on: what is free behind a wall is not for it.
        let Some(blocked) = (1..=PARTS).find(|n| !is_free(part(*n))) else { return wanted };
        let (mut free, mut met) = (part(blocked - 1), part(blocked));
        for _ in 0..FINER {
            let middle = (free + met) / 2.0;
            *(if is_free(middle) { &mut free } else { &mut met }) = middle;
        }
        free
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP: f32 = 0.016;

    fn after(turn: &mut PlayersTurn, steps: usize, runs: bool) -> f32 {
        for _ in 0..steps {
            turn.go_on(STEP, false, true, runs);
            turn.give_way(STEP, turn.angle);
        }
        turn.angle().to_degrees()
    }

    #[test]
    fn it_turns_to_its_limit_and_stays_until_the_hero_runs() {
        let mut turn = PlayersTurn { wish: 1.0, across: 0.0, ..PlayersTurn::default() };
        assert!((after(&mut turn, 10, false) + 18.3).abs() < 0.1, "looks to the right: goes round to the left");
        assert!((after(&mut turn, 100, true) + 45.0).abs() < 0.01, "also while it runs");
        turn.wish = 0.0;
        assert!((after(&mut turn, 500, false) + 45.0).abs() < 0.01, "stays");
        let one_second = after(&mut turn, 62, true);
        assert!((-6.0..-3.0).contains(&one_second), "{one_second}");
        assert_eq!(after(&mut turn, 62, true), 0.0);
    }

    #[test]
    fn a_wall_stops_it_and_pushing_on_does_not_count() {
        let mut turn = PlayersTurn { wish: -1.0, across: 0.0, ..PlayersTurn::default() };
        for _ in 0..200 {
            turn.go_on(STEP, false, true, false);
            turn.give_way(STEP, turn.angle.min(0.3));
        }
        assert!((turn.angle() - 0.3).abs() < 0.001);
        turn.wish = 0.0;
        after(&mut turn, 100, false);
        assert!((turn.angle() - 0.3).abs() < 0.001, "the wall is gone, and it stays");
    }

    #[test]
    fn a_view_from_the_side_turns_less_and_the_change_is_soft() {
        let mut turn = PlayersTurn { wish: 1.0, ..PlayersTurn::default() };
        assert!((after(&mut turn, 200, false) + 20.0).abs() < 0.01, "a new shot begins with the smaller limit");
        // Runs along the look, then across it, with the stick held all the time.
        for (way, limit) in [([1.0, 0.1, 0.0], -45.0f32), ([0.1, -1.0, 0.0], -20.0)] {
            let mut last = turn.angle();
            for _ in 0..600 {
                turn.note_way(STEP, [2.0, 0.0, -1.0], way);
                turn.go_on(STEP, false, true, true);
                turn.give_way(STEP, turn.angle);
                assert!((turn.angle() - last).abs() <= SPEED * STEP + 1e-5);
                last = turn.angle();
            }
            assert!((turn.angle().to_degrees() - limit).abs() < 0.1, "{way:?}: {}", turn.angle().to_degrees());
        }
    }

    #[test]
    fn a_cut_ends_it_at_once_and_a_question_slowly() {
        let mut turn = PlayersTurn { wish: -1.0, across: 0.0, ..PlayersTurn::default() };
        after(&mut turn, 100, false);
        turn.go_on(STEP, false, false, false);
        turn.give_way(STEP, turn.angle);
        let after_a_step = turn.angle().to_degrees();
        assert!((44.0..45.0).contains(&after_a_step), "{after_a_step}");
        turn.go_on(STEP, true, true, false);
        assert_eq!(turn.angle(), 0.0);
    }
    #[test]
    fn what_it_looks_at_stays_in_the_middle() {
        let mut turn = PlayersTurn::default();
        (turn.before, turn.now) = (Shown { angle: 0.0, about: [1.0, 2.0, 3.0] }, Shown { angle: 1.0, about: [1.0, 2.0, 3.0] });
        // It stands ahead of its own y axis, 5 away.
        let mut camera = Transform { position: [1.0, 7.0, 3.0], ..Transform::default() };
        camera.set_rotation([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
        for (moment, angle) in [(0.0f32, 0.0f32), (0.5, 0.5), (1.0, 1.0)] {
            let shown = turn.turned(camera, moment);
            let ahead: Vec3 = std::array::from_fn(|i| shown.position[i] - 5.0 * shown.rotation[1][i]);
            assert!(length_squared(sub(ahead, [1.0, 2.0, 3.0])) < 1e-9, "{moment}: {shown:?}");
            assert!((shown.position[0] - (1.0 - 5.0 * angle.sin())).abs() < 1e-5, "{moment}: {shown:?}");
        }
    }
}
