//! Where a camera would like to be: at a distance and at two angles from its target.

use super::{flag, state, waits, Camera, Settings, WHOLE};
use crate::ai::{Result, ScriptError};
use crate::dynamics::angles::{angle_about, angle_between, height_angle_between, Turn};
use crate::dynamics::{sub, Body, Report};
use crate::math::*;
use crate::scene::SceneNode;
use crate::transform::Transform;
use crate::world::World;
use osp_image::Id;
use std::f32::consts::{FRAC_PI_2, FRAC_PI_8, PI, TAU};

const UP: Vec3 = [0.0, 0.0, 1.0];

/// How far back the memory of the target's movement counts, in seconds.
const MEMORY: f32 = 0.4;

/// Slower than this nothing moves.
const SLOW: f32 = 0.01;

/// The most that it swings about its target at once.
pub(super) const SWING: f32 = FRAC_PI_8;

/// A camera while it thinks.
pub(super) struct Eye<'w> {
    pub world: &'w mut World,
    pub node: Id<SceneNode>,
    pub camera: Box<Camera>,
    /// Whether scenery counts when it looks for something between it and its target.
    pub scenery_hides: bool,
    pub ignores_slope: bool,
    pub axes_given: bool,
    /// It gave up its place aside in this step.
    pub comes_back: bool,
    /// How and where it would stand if nothing were in its way.
    pub ideal: Settings,
    pub ideal_goal: Vec3,
}

impl Eye<'_> {
    /// Whether a time in milliseconds is less than that many pictures of the display last.
    pub fn is_shorter(&self, milliseconds: f32, pictures: i32) -> bool {
        Wide::from(milliseconds) < Wide::from(pictures) * 1000.0 * Wide::from(self.world.clock.period)
    }

    /// The same for "no longer than".
    pub fn is_at_most(&self, milliseconds: f32, pictures: i32) -> bool {
        Wide::from(milliseconds) <= Wide::from(pictures) * 1000.0 * Wide::from(self.world.clock.period)
    }

    /// A time in milliseconds, one step later.
    pub fn later(&self, milliseconds: f32) -> f32 {
        (Wide::from(self.world.clock.step) + Wide::from(milliseconds)) as f32
    }

    /// What the camera's own body did in the last step.
    pub fn report(&self) -> Result<&Report> {
        self.body(self.node).and_then(|b| b.report.as_ref()).ok_or(ScriptError::MissingPart("report"))
    }

    /// What it was looking at in the last step.
    pub fn last_look_at(&self) -> Result<Vec3> {
        let mechanics = self.world.actors[self.world.actor_id(self.node).index()].mechanics.as_ref();
        Ok(mechanics.ok_or(ScriptError::MissingPart("mechanics"))?.shot.target)
    }

    pub fn transform(&self, node: Id<SceneNode>) -> Result<&Transform> {
        let id = self.world.nodes[node.index()].to_world.ok_or(ScriptError::MissingPart("transform"))?;
        Ok(&self.world.transforms[id.index()])
    }

    /// The limb of an actor, or the actor.
    fn followed(&self, node: Id<SceneNode>, limb: u8) -> Result<Id<SceneNode>> {
        if limb == WHOLE {
            return Ok(node);
        }
        let figure = self.world.actors[self.world.actor_id(node).index()].figure.as_ref();
        let limb = figure.and_then(|f| f.limbs.all.get(usize::from(limb)));
        limb.and_then(|l| l.node).ok_or(ScriptError::MissingPart("limb"))
    }

    pub fn body(&self, node: Id<SceneNode>) -> Option<&Body> {
        self.world.body(node)
    }

    /// The target's speed over the last moments; nothing if it is slow.
    pub fn target_speed(&mut self) -> Result<Option<Vec3>> {
        let target = self.camera.now.target.ok_or(ScriptError::MissingPart("target"))?;
        let place = self.transform(target)?.position;
        let speed = self.camera.average_speed(MEMORY, place);
        Ok((length_squared(speed).sqrt() > Wide::from(SLOW)).then_some(speed))
    }
}

/// How far, and at which angles about the target and above the ground.
#[derive(Clone, Copy, Debug)]
pub(super) struct Angles {
    pub distance: f32,
    pub alpha: f32,
    pub theta: f32,
}

#[derive(Clone, Debug)]
pub(super) struct Aim {
    pub settings: Settings,
    pub here: Vec3,
    pub goal: Vec3,
    /// From `here` to `goal`.
    pub way: Vec3,
    pub look_at: Vec3,
    /// Where the target is, and where it was on average: what the camera turns about.
    pub target: Vec3,
    pub center: Vec3,
    pub second_center: Vec3,
    pub up: Vec3,
    /// It has to swing after the target, by `alpha_left`, and would like to be at `next_alpha` in this step.
    pub swings: bool,
    pub next_alpha: f32,
    pub alpha_left: f32,
    pub target_moves: bool,
    /// Something carries the target and moves.
    pub is_carried: bool,
}

/// Whether two points are at most `most` apart.
pub(super) fn is_near(a: Vec3, b: Vec3, most: f32) -> bool {
    length_squared(sub(a, b)) <= mul(most, most)
}

/// An angle between 0 and a whole turn.
pub(super) fn positive(angle: f32) -> f32 {
    let angle = Wide::from(angle);
    let turn = Wide::from(TAU);
    (if angle < 0.0 { angle + turn } else if angle >= turn { angle - turn } else { angle }) as f32
}

/// An angle of at most half a turn to either side.
fn signed(angle: f32) -> f32 {
    let (wide, turn) = (Wide::from(angle), Wide::from(TAU));
    (if angle > PI { wide - turn } else if angle <= -PI { wide + turn } else { wide }) as f32
}

/// The angle nearest to `angle` that is at most `play` from `wish`.
fn within(angle: f32, wish: f32, play: f32) -> f32 {
    const MARGIN: f32 = 0.0001;
    if play <= 0.0 {
        return wish;
    }
    let play = play + MARGIN;
    let mut low = wish - play;
    if low < 0.0 {
        low += TAU;
    }
    let mut high = play + wish;
    if Wide::from(play) + Wide::from(wish) > Wide::from(TAU) {
        high -= TAU;
    }
    let is_inside = if high <= low { !(high < angle && angle < low) } else { low <= angle && angle <= high };
    if is_inside {
        angle
    } else if signed(angle - wish) <= 0.0 {
        low
    } else {
        high
    }
}

/// Takes the part along `n` out of `v`, with each step rounded.
fn flat(v: Vec3, n: Vec3) -> Vec3 {
    let along = (mul(v[1], n[1]) + mul(v[0], n[0]) + mul(n[2], v[2])) as f32;
    if along == 0.0 { v } else { sub(v, scale(n, along)) }
}

impl Aim {
    /// `settings` may be others than the camera's own.
    pub fn new(eye: &mut Eye, settings: Settings) -> Result<Self> {
        let here = eye.transform(eye.node)?.position;
        let mut aim = Self {
            settings,
            here,
            goal: [0.0; 3],
            way: [0.0; 3],
            look_at: [0.0; 3],
            target: [0.0; 3],
            center: [0.0; 3],
            second_center: [0.0; 3],
            up: [0.0; 3],
            swings: false,
            next_alpha: 0.0,
            alpha_left: 0.0,
            target_moves: false,
            is_carried: false,
        };
        if let Some(target) = eye.camera.now.target {
            aim.target_moves = eye.target_speed()?.is_some();
            aim.is_carried = aim.target_moves;
            let body = eye.body(target);
            if let Some(complex) = body.and_then(|b| b.complex.as_ref()).filter(|c| c.platform.is_some()) {
                let before = body.expect("just used").basic.previous.position;
                let carried = sub(complex.previous_before.position, before);
                aim.is_carried = length_squared(carried).sqrt() > Wide::from(SLOW);
            }
        }
        Ok(aim)
    }

    /// Finds out where the targets are.
    pub fn look_for_targets(&mut self, eye: &mut Eye) -> Result<()> {
        if self.settings.second_target.is_some() {
            self.settings.waits |= waits::NO_AVERAGE;
        }
        (self.center, self.target) = self.places_of(eye, self.settings.target)?;
        if let Some(second) = self.settings.second_target {
            let (center, target) = self.places_of(eye, Some(second))?;
            self.second_center = center;
            let share = Wide::from(eye.camera.second_share);
            let between = |a: Vec3, b: Vec3| -> Vec3 {
                std::array::from_fn(|i| {
                    let [a, b] = [a[i], b[i]].map(Wide::from);
                    ((b - a) * share + a) as f32
                })
            };
            self.center = between(self.center, center);
            self.target = between(self.target, target);
        }
        Ok(())
    }

    /// Where a target was on average, and where it is.
    fn places_of(&self, eye: &mut Eye, target: Option<Id<SceneNode>>) -> Result<(Vec3, Vec3)> {
        let Some(target) = target else { return Ok(([0.0; 3], [0.0; 3])) };
        let s = &self.settings;
        let node = eye.followed(target, s.limb)?;
        let at = *eye.transform(node)?;
        let now = at.position;
        let average = eye.camera.flags & flag::RESET == 0
            && s.waits & waits::NO_AVERAGE == 0
            && s.limb == WHOLE
            && eye.world.actors[eye.world.actor_id(target).index()].mechanics.is_some();
        let mut before = now;
        if average {
            let first = eye.camera.now.target.ok_or(ScriptError::MissingPart("target"))?;
            let first = eye.transform(first)?.position;
            before = eye.camera.average_place(MEMORY, first);
        }
        let shift = at.turn(s.position_shift);
        Ok((add(before, shift), add(now, shift)))
    }

    /// What the camera looks at.
    pub fn what_to_look_at(&self, eye: &Eye) -> Result<Vec3> {
        let s = &self.settings;
        if s.waits & waits::LOOK_GIVEN != 0 {
            return Ok(eye.camera.look_at);
        }
        let Some(target) = s.target else { return Ok([0.0; 3]) };
        if s.second_target.is_some() {
            return Ok(self.center);
        }
        let node = eye.followed(target, s.limb)?;
        Ok(add(self.center, eye.transform(node)?.turn(s.target_shift)))
    }

    /// Where the target's front is; angles count from there. Also sets what is up.
    fn front(&mut self, eye: &mut Eye, settings: &Settings) -> Result<Vec3> {
        const NOTHING: f32 = 0.0001;
        if !eye.axes_given {
            self.up = UP;
            if settings.second_target.is_some() {
                return Ok(normalized(sub(self.second_center, self.center)));
            }
            let target = settings.target.ok_or(ScriptError::MissingPart("target"))?;
            return Ok(eye.transform(eye.followed(target, settings.limb)?)?.rotation[1]);
        }
        let camera = &mut eye.camera;
        let front = if is_near(camera.front, [0.0; 3], NOTHING) {
            camera.front = [0.0, -1.0, 0.0];
            camera.front
        } else {
            normalized(camera.front)
        };
        if is_near(camera.up, [0.0; 3], NOTHING) {
            // The original forgets to use it in this step, and goes nowhere that has a number. No level gives axes.
            camera.up = UP;
        } else {
            self.up = normalized(camera.up);
        }
        Ok(front)
    }

    /// The angles of `v`, seen from the front. Above the ground there is only a quarter turn to each side.
    fn angles_of(&self, front: Vec3, v: Vec3) -> (f32, f32) {
        let alpha = angle_about(front, v, self.up);
        let mut theta = height_angle_between(front, v, self.up) as f32;
        if theta.abs() > FRAC_PI_2 {
            theta = (if theta > 0.0 { PI } else { -PI }) - theta;
        }
        (positive(alpha), positive(theta))
    }

    /// Distance and angles of a place, for a camera with these settings.
    pub fn measure(&mut self, eye: &mut Eye, settings: &Settings, place: Vec3) -> Result<Angles> {
        let front = self.front(eye, settings)?;
        let v = sub(place, self.center);
        let (alpha, theta) = self.angles_of(front, v);
        Ok(Angles { distance: length_squared(v).sqrt() as f32, alpha, theta })
    }

    /// The angles that the settings ask for, as near to those of `v` as they allow.
    fn wished_angles(&mut self, eye: &Eye, front: Vec3, v: Vec3) -> (f32, f32) {
        let s = &self.settings;
        let (alpha, theta) = self.angles_of(front, v);
        let is_exact = eye.camera.save_flags & flag::UNDER_WAY != 0 || s.waits & waits::EXACT != 0;
        let [alpha_play, theta_play] = if is_exact { [0.0; 2] } else { [s.alpha_shift, s.theta_shift] };
        let wished_theta = if eye.camera.state == state::ASIDE { eye.camera.wanted.theta } else { s.theta };

        self.swings = false;
        let new = if alpha_play >= PI {
            self.next_alpha = alpha;
            alpha
        } else {
            let new = within(alpha, s.alpha, alpha_play);
            self.alpha_left = signed(new - alpha);
            self.next_alpha = new;
            if self.alpha_left.abs() >= SWING {
                self.next_alpha = positive(if self.alpha_left > 0.0 { alpha + SWING } else { alpha - SWING });
            }
            new
        };
        self.swings = new != self.next_alpha;
        (new, if theta_play >= PI { theta } else { within(theta, wished_theta, theta_play) })
    }

    pub fn set_goal(&mut self, goal: Vec3) {
        self.goal = goal;
        self.way = sub(goal, self.here);
    }

    pub fn find_goal(&mut self, eye: &mut Eye) -> Result<()> {
        const NEAREST: f32 = 0.01;
        let s = self.settings;
        let is_given = s.waits & waits::PLACE_GIVEN != 0;
        if is_given || s.target.is_none() {
            self.up = if eye.axes_given { normalized(eye.camera.up) } else { UP };
            if is_given {
                eye.ignores_slope = true;
                self.set_goal(eye.camera.place);
            } else {
                self.front(eye, &s)?;
                self.set_goal(self.here);
            }
            return Ok(());
        }
        let mut v = sub(self.here, self.center);
        if v[0] == self.up[0] && v[1] == self.up[1] {
            v[0] += 0.5;
        }
        let front = self.front(eye, &s)?;
        let (alpha, theta) = self.wished_angles(eye, front, v);
        let direction = Turn { angle: alpha, axis: self.up }.apply(front);
        let side = normalized(cross(direction, self.up));
        let direction = Turn { angle: theta, axis: side }.apply(direction);

        let [least, most] = [s.distance_min, s.distance_max];
        let squared = length_squared(v) as f32;
        let distance = if mul(least, least) > Wide::from(squared) {
            least.into()
        } else if mul(most, most) < Wide::from(squared) {
            most.into()
        } else {
            Wide::from(squared).sqrt()
        };
        let distance = distance.max(NEAREST.into());
        let mut goal = add(self.center, direction.map(|x| (distance * Wide::from(x)) as f32));
        let height = goal[2];
        if eye.camera.now.highest < height {
            goal[2] = eye.camera.now.highest;
        }
        if height < eye.camera.now.lowest {
            goal[2] = eye.camera.now.lowest;
        }
        self.set_goal(goal);
        Ok(())
    }

    /// Follows the slope that the target stands on. Says whether the angle above the ground changed.
    fn follow_slope(&mut self, eye: &mut Eye) -> Result<bool> {
        const FLOOR: u32 = 1;
        let target = self.settings.target.expect("the caller looked");
        let report = eye.body(target).and_then(|b| b.report.as_ref());
        let Some(normal) = report.filter(|r| r.kinds & FLOOR != 0).map(|r| r.floor.normal) else { return Ok(false) };
        let s = self.settings;
        let ahead = normalized(flat(self.front(eye, &s)?, normal));
        let slope = Wide::from(angle_between(UP, ahead) as f32) - Wide::from(FRAC_PI_2);
        let look = normalized(sub(self.center, self.goal));
        let mut change = (mul(look[0], ahead[0]) + mul(look[1], ahead[1]) + mul(look[2], ahead[2])) * slope;
        let theta = if eye.camera.save_flags & flag::SAVED == 0 { s.theta } else { eye.camera.saved.theta };
        if change * Wide::from(theta) >= 0.0 {
            // It looks down already.
            if (change as f32).abs() < theta.abs() {
                return Ok(false);
            }
            change -= Wide::from(theta);
        }
        self.settings.theta = (Wide::from(theta) + change) as f32;
        Ok(true)
    }

    /// Finds the goal, and once more if the ground is not even.
    pub fn settle(&mut self, eye: &mut Eye) -> Result<()> {
        self.find_goal(eye)?;
        let may = eye.camera.flags & flag::RESET == 0 && self.settings.target.is_some() && !eye.ignores_slope;
        if may && self.follow_slope(eye)? {
            self.find_goal(eye)?;
        }
        Ok(())
    }

    /// The same for the camera itself, which does not follow slopes while it stays aside.
    pub fn settle_itself(&mut self, eye: &mut Eye) -> Result<()> {
        if eye.camera.save_flags & flag::STAYS_ASIDE != 0 || self.settings.waits & waits::PLACE_GIVEN != 0 {
            self.find_goal(eye)
        } else {
            self.settle(eye)
        }
    }
}
