//! What a camera decides in a step: where it goes, whether it leaves its place to see its target, and how fast it moves.

use super::aim::{is_near, positive, Aim, Eye, SWING};
use super::search::how;
use super::{flag, state, waits, Settings, NO_WAY_ROUND};
use crate::ai::{Result, ScriptError};
use crate::dynamics::angles::angle_between;
use crate::dynamics::follow::{at_once, look_at};
use crate::dynamics::{scale_wide, sub};
use crate::math::*;
use crate::scene::SceneNode;
use crate::world::{Content, World};
use osp_image::Id;
use std::f32::consts::PI;

/// Times, in pictures of the display.
pub(super) const LONG: i32 = 60;
const BETWEEN_LOOKS: i32 = 4;
const BETWEEN_SEARCHES: i32 = 20;

/// Two places nearer than this are the same.
const SAME: f32 = 0.5;

/// Bits of `World::camera_habits`.
mod habit {
    /// Swings although a wall stopped it.
    pub const SWINGS_AT_WALLS: u16 = 0x01;
    /// Jumps only to places that are better than its own.
    pub const PICKY_JUMPS: u16 = 0x04;
    /// Stays exactly at the place aside.
    pub const STANDS_ASIDE: u16 = 0x08;
    /// Comes back as soon as the target moves.
    pub const COMES_BACK: u16 = 0x10;
    pub const STAYS_ASIDE: u16 = 0x20;
}

/// Of a report's `camera_flags`.
mod touched {
    pub const WALL: u8 = 1;
    pub const STUCK: u8 = 2;
}

/// How fast it may go, turn about the target, and turn its look.
struct Speeds {
    go: f32,
    turn: f32,
    look: f32,
}

impl World {
    /// Lets a camera decide where it goes; [`World::step_camera`] then moves it.
    pub fn think_as_camera(&mut self, node: Id<SceneNode>) -> Result<()> {
        let actor = self.actor_id(node);
        let camera = self.actors[actor.index()].camera.take().ok_or(ScriptError::MissingPart("camera"))?;
        let mut eye = Eye {
            ideal: *camera.now,
            ideal_goal: [0.0; 3],
            world: self,
            node,
            camera,
            scenery_hides: true,
            ignores_slope: false,
            axes_given: false,
            comes_back: false,
        };
        let result = think(&mut eye);
        let camera = eye.camera;
        self.actors[actor.index()].camera = Some(camera);
        result
    }
}

fn think(eye: &mut Eye) -> Result<()> {
    let settings = *eye.camera.now_mut();
    eye.body(eye.node).ok_or(ScriptError::MissingPart("body"))?;
    let mut aim = Aim::new(eye, settings)?;
    let target = settings.target.ok_or(ScriptError::MissingPart("target"))?;
    if eye.world.camera_target.is_some_and(|last| last != target) {
        eye.camera.forget_target();
    }
    let Content::Actor(actor) = eye.world.nodes[target.index()].content else {
        return Err(ScriptError::MissingPart("target"));
    };
    if eye.world.actors[actor.index()].mechanics.is_none() {
        return Ok(());
    }
    let body = eye.world.body_mut(target).ok_or(ScriptError::MissingPart("body"))?;
    body.measure_turn();
    let report = *body.report.as_ref().ok_or(ScriptError::MissingPart("report"))?;
    if eye.camera.target_moved == 0 && body.basic.is(crate::dynamics::state::MOVED) {
        eye.camera.target_moved = 1;
    }
    if report.place != [0.0; 3] {
        eye.camera.remember_speed(report.speed);
        eye.camera.remember_place(report.place);
        let seconds = Wide::from(eye.world.clock.step) * Wide::from(0.001f32);
        eye.camera.remember_step(seconds as f32);
    }
    aim.decide(eye)?;
    let speeds = aim.speeds(eye)?;
    aim.forget_place_aside(eye);
    aim.tell_body(eye, &speeds)?;
    *eye.camera.now = aim.settings;
    eye.world.camera_target = aim.settings.target;
    eye.camera.flags = 0;
    Ok(())
}

impl Aim {
    fn decide(&mut self, eye: &mut Eye) -> Result<()> {
        loop {
            self.begin(eye)?;
            // Back from a place aside as soon as the camera is where it wants to be and the target goes on.
            let comes_back = eye.world.camera_habits & habit::COMES_BACK != 0
                && eye.camera.state == state::ASIDE
                && self.is_carried
                && is_near(self.here, self.goal, SAME);
            if !comes_back {
                break;
            }
            if eye.camera.save_flags & flag::SAVED != 0 {
                eye.camera.restore();
            }
            eye.camera.save_flags &= !flag::STAYS_ASIDE;
            eye.camera.flags &= !flag::FOR_THIS_STEP;
            eye.camera.state = state::FREE;
        }
        self.look_whether_hidden(eye)?;
        self.look_at_walls(eye)?;
        self.leave_dead_end(eye)?;
        match eye.camera.state {
            state::ASIDE => {
                self.look_for_way_back(eye)?;
                self.go_on(eye)?;
            }
            state::FREE => self.go_on(eye)?,
            state::JUMPS => self.jump(eye)?,
            state::TWO_TARGETS => eye.camera.state = state::FREE,
            _ => {}
        }
        Ok(())
    }

    /// Finds the goal as if nothing were in the way.
    fn begin(&mut self, eye: &mut Eye) -> Result<()> {
        const STILL: f32 = 0.005;
        eye.scenery_hides = true;
        if Wide::from(STILL) <= length_squared(eye.report()?.last_way).sqrt() {
            eye.camera.still_for = 0.0;
        } else {
            eye.camera.flags |= flag::STILL;
            if eye.is_shorter(eye.camera.still_for, LONG) {
                eye.camera.still_for = eye.later(eye.camera.still_for);
            }
        }
        if self.settings.target.is_some() && self.settings.second_target.is_some() {
            eye.camera.save_flags &= !flag::STAYS_ASIDE;
            self.settings.waits |= waits::ONLY_GOAL;
            eye.camera.state = state::TWO_TARGETS;
        }
        eye.axes_given = self.settings.waits & waits::AXES_GIVEN != 0;
        eye.ignores_slope = self.settings.waits & waits::NO_SLOPE != 0;
        self.look_for_targets(eye)?;
        self.look_at = self.what_to_look_at(eye)?;
        self.find_ideal(eye)?;
        self.settle_itself(eye)?;

        // Once it is there, it may swing freely again.
        let is_on_its_way = eye.camera.save_flags & flag::UNDER_WAY != 0 || self.settings.waits & waits::EXACT != 0;
        if is_on_its_way && (self.is_told(eye) || is_near(self.here, self.goal, SAME)) {
            eye.camera.wanted.waits &= !waits::EXACT;
            self.settings.waits &= !waits::EXACT;
            eye.camera.save_flags &= !flag::UNDER_WAY;
            eye.camera.side = 0;
        }
        Ok(())
    }

    /// Whether scripts say where it is or what it looks at, or it only just began.
    fn is_told(&self, eye: &Eye) -> bool {
        self.settings.waits & (waits::LOOK_GIVEN | waits::PLACE_GIVEN) != 0 || eye.camera.flags & flag::RESET != 0
    }

    /// Where it would be with the settings from before it went aside.
    fn find_ideal(&self, eye: &mut Eye) -> Result<()> {
        let mut other = self.clone();
        if eye.camera.save_flags & flag::SAVED != 0 {
            let Settings { distance_min, distance_max, .. } = self.settings;
            other.settings = Settings { distance_min, distance_max, ..*eye.camera.saved };
        }
        other.settings.waits |= waits::EXACT;
        other.settle(eye)?;
        eye.ideal = other.settings;
        eye.ideal_goal = other.goal;
        Ok(())
    }

    fn may_search(&self, eye: &Eye) -> bool {
        matches!(eye.camera.state, state::FREE | state::ASIDE)
            && self.settings.waits & waits::PLACE_GIVEN == 0
            && eye.camera.flags & flag::RESET == 0
    }

    /// Now and then it looks whether it sees its target. If it did not for long, it jumps.
    fn look_whether_hidden(&mut self, eye: &mut Eye) -> Result<()> {
        const NOTHING: f32 = 0.0001;
        const ALONG: f32 = 0.9;
        const VERY_LONG: Wide = 10000.0;
        if !self.may_search(eye) || self.settings.waits & waits::ONLY_GOAL != 0 {
            return Ok(());
        }
        eye.camera.since_look = eye.later(eye.camera.since_look);
        if eye.is_shorter(eye.camera.since_look, BETWEEN_LOOKS) {
            return Ok(());
        }
        eye.camera.since_look = 0.0;
        if eye.camera.hidden_for == 0.0 {
            // While it goes straight to its target or away from it, scenery does not count; nor after it stood for long.
            if Wide::from(eye.camera.still_for) <= Wide::from(eye.world.clock.period) * VERY_LONG {
                let way = eye.report()?.last_way;
                let look = sub(self.target, self.here);
                if !is_near(way, [0.0; 3], NOTHING) && !is_near(look, [0.0; 3], NOTHING) {
                    let (way, look) = (normalized(way), normalized(look));
                    let along = (mul(look[0], way[0]) + mul(look[1], way[1]) + mul(look[2], way[2])) as f32;
                    if along.abs() > ALONG {
                        eye.scenery_hides = false;
                    }
                }
            } else {
                eye.scenery_hides = false;
            }
        }
        if !self.is_target_hidden(eye, self.here)? {
            eye.camera.hidden_for = 0.0;
            return Ok(());
        }
        eye.camera.hidden_for = eye.later(eye.camera.hidden_for);
        if !eye.is_at_most(eye.camera.hidden_for, LONG) {
            eye.camera.hidden_for = 0.0;
            return self.begin_jump(eye);
        }
        if self.is_bad(eye, self.goal, how::FROM_TARGET | how::FROM_HERE)? {
            eye.camera.since_search = 0.0;
            eye.camera.hidden_for = 0.0;
            self.go_aside(eye, how::FROM_TARGET | how::FROM_HERE, true)?;
        }
        Ok(())
    }

    /// At a wall near its target it looks for a better place.
    fn look_at_walls(&mut self, eye: &mut Eye) -> Result<()> {
        if !self.may_search(eye) || self.is_told(eye) {
            return Ok(());
        }
        let distance = length_squared(sub(self.here, self.target)).sqrt();
        let is_stopped = eye.report()?.camera_flags & touched::WALL != 0 || eye.camera.flags & flag::STILL != 0;
        if distance <= Wide::from(self.settings.bound_distance_min)
            && is_stopped
            && self.is_bad(eye, self.goal, how::FROM_TARGET | how::FROM_HERE)?
        {
            eye.camera.since_search = 0.0;
            self.go_aside(eye, self.how(), true)?;
        }
        Ok(())
    }

    /// If a wall stopped it and it finds no way around, it looks for a better place.
    fn leave_dead_end(&mut self, eye: &mut Eye) -> Result<()> {
        const BOTH: u8 = touched::WALL | touched::STUCK;
        if self.may_search(eye) && !self.is_told(eye) && eye.report()?.camera_flags & BOTH == BOTH {
            eye.camera.since_search = 0.0;
            self.go_aside(eye, self.how(), false)?;
        }
        Ok(())
    }

    fn how(&self) -> u8 {
        if self.settings.waits & waits::ONLY_GOAL != 0 { how::FROM_HERE } else { how::FROM_TARGET | how::FROM_HERE }
    }

    /// Goes to another place, or jumps if there is none it can get to.
    fn go_aside(&mut self, eye: &mut Eye, how: u8, stays: bool) -> Result<()> {
        let Some(found) = self.look_around(eye, how)? else { return self.begin_jump(eye) };
        self.go_to(eye, found.place())?;
        if stays {
            eye.camera.save_flags |= flag::STAYS_ASIDE;
        }
        Ok(())
    }

    fn go_to(&mut self, eye: &mut Eye, place: Vec3) -> Result<()> {
        eye.camera.side = 0;
        eye.camera.save();
        self.ask_for(eye, place)?;
        eye.camera.state = state::ASIDE;
        eye.camera.save_flags |= flag::UNDER_WAY;
        let Settings { alpha, theta, distance_min, distance_max, .. } = *eye.camera.wanted;
        self.settings = Settings { alpha, theta, distance_min, distance_max, ..self.settings };
        self.find_goal(eye)?;
        eye.camera.left_at = self.here;
        eye.camera.aside = place;
        Ok(())
    }

    fn begin_jump(&mut self, eye: &mut Eye) -> Result<()> {
        let picky = if eye.world.camera_habits & habit::PICKY_JUMPS != 0 { how::BETTER } else { 0 };
        if let Some(found) = self.look_around(eye, how::FROM_TARGET | how::WIDE | picky)? {
            eye.camera.state = state::JUMPS;
            eye.camera.aside = found.place();
        }
        Ok(())
    }

    fn jump(&mut self, eye: &mut Eye) -> Result<()> {
        let place = eye.camera.aside;
        let (node, target) = (eye.node, self.look_at);
        let own_up = eye.transform(node)?.rotation[2];
        let rotation = look_at(place, target, self.up, own_up);
        let SceneNode { to_parent, to_world, .. } = eye.world.nodes[node.index()];
        for id in [to_parent, to_world].into_iter().flatten() {
            let at = &mut eye.world.transforms[id.index()];
            at.set_position(place);
            at.set_rotation(rotation);
        }
        eye.world.place_in_sector(node, place);
        let mechanics = eye.world.actor_mut(node).mechanics.as_mut().expect("a camera's body");
        mechanics.shot.target = target;
        let report = mechanics.body.as_mut().and_then(|b| b.report.as_mut()).ok_or(ScriptError::MissingPart("report"))?;
        report.last_way = [0.0; 3];
        report.last_look = [0.0; 3];
        self.here = place;
        self.go_to(eye, place)
    }

    /// From time to time it looks for a place nearer to where it wants to be.
    fn look_for_way_back(&mut self, eye: &mut Eye) -> Result<()> {
        eye.camera.since_search = eye.later(eye.camera.since_search);
        if eye.is_shorter(eye.camera.since_search, BETWEEN_SEARCHES)
            || eye.world.camera_habits & habit::STAYS_ASIDE != 0
            || eye.camera.target_moved == 0
        {
            return Ok(());
        }
        eye.camera.since_search = 0.0;
        match self.look_around(eye, how::FROM_TARGET | how::FROM_HERE | how::BETTER)? {
            None => return Ok(()),
            Some(super::search::Found::Best(_)) => {
                eye.camera.state = state::FREE;
                eye.camera.restore();
                eye.camera.use_saved_now();
                self.settings = *eye.camera.now;
                eye.camera.save_flags |= flag::UNDER_WAY;
                eye.camera.save_flags &= !flag::STAYS_ASIDE;
                self.settle(eye)?;
            }
            Some(found) => {
                self.go_to(eye, found.place())?;
                eye.comes_back = eye.camera.save_flags & flag::STAYS_ASIDE != 0;
                eye.camera.save_flags &= !flag::STAYS_ASIDE;
            }
        }
        eye.camera.target_moved = 0;
        Ok(())
    }

    /// Stays aside, or swings after its target.
    fn go_on(&mut self, eye: &mut Eye) -> Result<()> {
        if eye.camera.flags & flag::RESET != 0 || self.settings.waits & waits::PLACE_GIVEN != 0 || self.settings.target.is_none() {
            return Ok(());
        }
        if self.is_past_aside(eye, self.goal) {
            eye.camera.save_flags &= !flag::STAYS_ASIDE;
        }
        if eye.camera.save_flags & flag::STAYS_ASIDE != 0 {
            return self.stay_aside(eye);
        }
        if !self.swings || self.settings.waits & waits::NO_SWING != 0 {
            eye.camera.side = 0;
            return Ok(());
        }
        self.swing(eye)
    }

    /// Stays at the place aside; while the target is carried, it moves along the line to it.
    fn stay_aside(&mut self, eye: &mut Eye) -> Result<()> {
        let aside = eye.camera.aside;
        let mut place = aside;
        if self.is_carried && eye.world.camera_habits & habit::STANDS_ASIDE == 0 {
            let to_goal = sub(self.goal, aside);
            let to_center = sub(self.center, aside);
            if to_goal != [0.0; 3] && to_center != [0.0; 3] {
                let line = normalized(to_center);
                let along = mul(line[0], to_goal[0]) + mul(line[1], to_goal[1]) + mul(line[2], to_goal[2]);
                place = add(scale_wide(line, along), aside);
            }
        }
        self.set_goal(place);
        self.ask_for(eye, place)?;
        eye.camera.aside = place;
        Ok(())
    }

    /// Swings in steps to where it should be, and the other way round if something is there.
    fn swing(&mut self, eye: &mut Eye) -> Result<()> {
        let half = Wide::from(PI) - Wide::from(SWING);
        let left = self.alpha_left;
        if eye.camera.side == NO_WAY_ROUND {
            return Ok(());
        }
        if eye.report()?.camera_flags & touched::WALL != 0 && eye.world.camera_habits & habit::SWINGS_AT_WALLS == 0 {
            eye.camera.side = NO_WAY_ROUND;
            return Ok(());
        }
        // The target turned past the camera to its other side.
        if mul(eye.camera.swing, left) < 0.0 && Wide::from(left.abs()) < half {
            eye.camera.side = 0;
        }
        if eye.camera.side == 0 {
            eye.camera.swing = left;
        }
        let side = eye.camera.side;
        let goes_long_way = side == -1 && left > 0.0 || side == 1 && left < 0.0;
        let alpha = if goes_long_way { self.other_way_round() } else { self.next_alpha };
        if self.try_alpha(eye, alpha)? {
            if side == 0 {
                eye.camera.side = if left > 0.0 { 1 } else { -1 };
            }
        } else if side == 0 {
            let may = half <= Wide::from(left.abs());
            eye.camera.side = if !may || !self.try_alpha(eye, self.other_way_round())? {
                NO_WAY_ROUND
            } else if left <= 0.0 {
                1
            } else {
                -1
            };
        } else {
            eye.camera.side = NO_WAY_ROUND;
        }
        Ok(())
    }

    fn other_way_round(&self) -> f32 {
        let back = SWING + SWING;
        positive(self.next_alpha + if self.alpha_left > 0.0 { -back } else { back })
    }

    /// Goes on to an angle unless it is no good.
    fn try_alpha(&mut self, eye: &mut Eye, alpha: f32) -> Result<bool> {
        let mut other = Self::new(eye, Settings { alpha, ..self.settings })?;
        other.look_for_targets(eye)?;
        other.settle(eye)?;
        let camera = &eye.camera;
        if eye.comes_back {
            let distance = |p: Vec3| length_squared(sub(camera.left_at, p)).sqrt();
            if distance(other.goal) < distance(self.here) {
                return Ok(false);
            }
        }
        let is_careful = camera.save_flags & flag::UNDER_WAY != 0 && camera.state == state::ASIDE;
        let how = if is_careful { self.how() } else { 0 };
        if other.is_bad(eye, other.goal, how)? {
            return Ok(false);
        }
        self.goal = other.goal;
        self.way = other.way;
        Ok(true)
    }

    /// The further it has to go, and the faster its target is, the faster it goes.
    fn speeds(&mut self, eye: &mut Eye) -> Result<Speeds> {
        let s = self.settings;
        let is_at_once = |bit: u16| s.behaviour & bit != 0;
        if s.waits & waits::OWN_SPEEDS != 0 {
            return Ok(Speeds { go: s.speed, turn: s.turn_speed, look: s.target_speed });
        }
        const FASTEST: f32 = 10.0;
        let speed_for = |way: Vec3, factor: f32| (length_squared(way).sqrt() * Wide::from(factor)).min(FASTEST.into()) as f32;
        let target_speed = match s.target {
            Some(_) => eye.target_speed()?.map_or(0.0, |v| length_squared(v).sqrt()),
            None => 0.0,
        };
        let (go, turn);
        if s.waits & waits::PLACE_GIVEN != 0 || s.target.is_none() {
            (go, turn) = (s.speed, s.turn_speed);
        } else {
            go = if is_at_once(at_once::GO) { 0.0 } else { speed_for(sub(self.goal, self.here), 3.0).max((target_speed * 1.5) as f32) };
            // A camera that turns at once gets the other speed here; nothing uses it.
            turn = if is_at_once(at_once::TURN) { go } else { self.turn_speed() };
        }
        let mut look = s.target_speed;
        if s.target.is_some() {
            let way = if is_at_once(at_once::LOOK) { [0.0; 3] } else { sub(self.look_at, eye.last_look_at()?) };
            look = speed_for(way, 4.0).max(target_speed as f32);
            let last = eye.report()?.last_look;
            const BACK: f32 = -0.9;
            const SOFT: f32 = 40.0;
            let turns = mul(last[1], way[1]) + mul(last[0], way[0]) + mul(last[2], way[2]);
            if way != [0.0; 3] && last != [0.0; 3] && turns < Wide::from(BACK) {
                self.settings.target_speed_up = SOFT;
                self.settings.target_slow_down = SOFT;
            }
        }
        Ok(Speeds { go, turn, look })
    }

    fn turn_speed(&self) -> f32 {
        const FACTOR: f32 = 3.0;
        const FASTEST: f32 = 3.0;
        let unit = |v: Vec3| if v == [0.0; 3] { v } else { normalized(v) };
        let way = sub(self.center, self.here);
        let angle = angle_between(unit(way), unit(sub(self.center, self.goal)));
        let speed = (angle * Wide::from(FACTOR)).min(FASTEST.into()) as f32;
        // The further it is from the right distance, the slower.
        let off = Wide::from(self.settings.distance_min) - length_squared(way).sqrt();
        let rounded = off as f32;
        if off > 1.0 {
            (Wide::from(speed) / Wide::from(rounded)) as f32
        } else if rounded < -1.0 {
            // The original multiplies here.
            rounded.abs() * speed
        } else {
            speed
        }
    }

    /// Without a search going on, nothing of the last one counts.
    fn forget_place_aside(&self, eye: &mut Eye) {
        if self.is_told(eye) || eye.camera.state == state::FREE {
            let camera = &mut eye.camera;
            camera.left_at = [0.0; 3];
            camera.aside = [0.0; 3];
            camera.since_search = 0.0;
            camera.hidden_for = 0.0;
            camera.save_flags &= !flag::STAYS_ASIDE;
        }
    }

    /// Hands what was decided to the body.
    fn tell_body(&mut self, eye: &mut Eye, speeds: &Speeds) -> Result<()> {
        const AT_ONCE: f32 = 0.001;
        let target = self.look_at;
        let s = &mut self.settings;
        let go_limits = [speeds.go, if s.speed_up == 0.0 { AT_ONCE } else { s.speed_up }, s.slow_down];
        let turn_limits = [speeds.turn, s.turn_speed_up, s.turn_slow_down];
        // A slip of the original: it looks at the wrong numbers, and sets the first one instead of these.
        if s.speed_up == 0.0 || s.turn_speed_up == 0.0 {
            s.speed_up = AT_ONCE;
        }
        if s.turn_speed_up == 0.0 {
            s.target_speed_up = AT_ONCE;
        }
        let look_limits = [speeds.look, s.target_speed_up, s.target_slow_down];
        let is_given = s.waits & waits::PLACE_GIVEN != 0;
        if eye.camera.flags & flag::RESET != 0 {
            s.behaviour |= at_once::GO | at_once::TURN | at_once::LOOK;
        }
        if is_given {
            s.behaviour |= at_once::TURN;
        }
        if s.behaviour & at_once::KEEP_ROTATION != 0 {
            s.behaviour |= at_once::LOOK;
        }
        for (all, change) in [
            (at_once::GO, at_once::CHANGE_SPEED),
            (at_once::TURN, at_once::CHANGE_TURN),
            (at_once::LOOK, at_once::CHANGE_LOOK),
        ] {
            if s.behaviour & all != 0 {
                s.behaviour |= change;
            }
        }
        let (settings, goal) = (*s, if s.target.is_none() || is_given { [0.0; 3] } else { self.center });
        let complex = eye.world.body_mut(eye.node).and_then(|b| b.complex.as_mut()).ok_or(ScriptError::MissingPart("camera's body"))?;
        complex.camera_theta = settings.theta;
        complex.target = target;
        complex.way = self.way;
        complex.look_limits = look_limits;
        complex.go_limits = go_limits;
        complex.turn_limits = turn_limits;
        complex.follow_flags = settings.behaviour;
        complex.goal = goal;
        complex.up = self.up;
        complex.way_softness = 1.0;
        complex.look_softness = 1.0;
        if let Some(target) = settings.target.filter(|_| settings.behaviour & super::STAYS_IN_SECTOR != 0) {
            let theirs = eye.world.actor_mut(target).whereabouts.as_ref().ok_or(ScriptError::MissingPart("whereabouts"))?.sector;
            eye.world.actor_mut(eye.node).whereabouts.as_mut().ok_or(ScriptError::MissingPart("whereabouts"))?.sector = theirs;
        }
        Ok(())
    }
}
