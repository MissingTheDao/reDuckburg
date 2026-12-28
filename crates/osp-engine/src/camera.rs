//! What a camera actor knows: how it should follow its target, and how the target moved lately.

mod aim;
mod player;
mod search;
mod think;

pub use player::PlayersTurn;

use crate::math::{Mat3, Vec3, Wide};
use crate::scene::SceneNode;
use osp_image::{orig_struct, Id};

/// How many steps of the target's movement are remembered.
pub const HISTORY: usize = 8;

orig_struct! {
    /// Wishes of the scripts to the camera. Names follow the script procedures' order and what the camera does with them.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Settings: 0x7c {
        /// Added to what it looks at, and to what it follows, in the target's axes.
        0x00 target_shift: Vec3,
        0x0c position_shift: Vec3,
        0x18 distance_min: f32,
        0x1c distance_max: f32,
        /// It never looks for a place nearer than this.
        0x20 bound_distance_min: f32,
        0x24 bound_distance_max: f32,
        /// The angle about the target's up, 0 in front of it, and the one above the ground; and how far each may swing freely.
        0x28 alpha: f32,
        0x2c alpha_shift: f32,
        0x30 theta: f32,
        0x34 theta_shift: f32,
        0x38 speed: f32,
        0x3c speed_up: f32,
        0x40 slow_down: f32,
        0x44 turn_speed: f32,
        0x48 turn_speed_up: f32,
        0x4c turn_slow_down: f32,
        0x50 target_speed: f32,
        0x54 target_speed_up: f32,
        0x58 target_slow_down: f32,
        0x5c focal_length: f32,
        /// Heights.
        0x60 lowest: f32,
        0x64 highest: f32,
        0x68 target: Option<Id<SceneNode>>,
        /// It turns about the first and looks at a point between the two.
        0x6c second_target: Option<Id<SceneNode>>,
        /// See [`crate::dynamics::follow::at_once`] and [`STAYS_IN_SECTOR`].
        0x70 behaviour: u16,
        /// See [`waits`].
        0x72 waits: u16,
        /// Which view it feeds; 0 is none.
        0x74 view: u32,
        /// Which limb of the target it follows; [`WHOLE`] for the actor.
        0x78 limb: u8,
        0x79 on: u8,
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            target_shift: [0.0; 3],
            position_shift: [0.0; 3],
            distance_min: 6.0,
            distance_max: 6.0,
            bound_distance_min: 2.0,
            bound_distance_max: 10.0,
            alpha: 0.0,
            alpha_shift: 0.0,
            theta: 0.0,
            theta_shift: 0.0,
            speed: 200.0,
            speed_up: 1.0,
            slow_down: 0.0,
            #[expect(clippy::approx_constant, reason = "the original's number")]
            turn_speed: 3.14,
            turn_speed_up: 1.0,
            turn_slow_down: 0.0,
            target_speed: 200.0,
            target_speed_up: 1.0,
            target_slow_down: 0.0,
            focal_length: 1.5,
            lowest: -3.402_822e38,
            highest: 3.402_822e38,
            target: None,
            second_target: None,
            behaviour: 0,
            waits: 0,
            view: 0,
            limb: WHOLE,
            on: 0,
        }
    }
}

orig_struct! {
    #[derive(Clone, Debug, PartialEq)]
    pub struct Camera: 0x180 {
        /// As the level sets it up.
        0x00 initial: Box<Settings>,
        /// What scripts asked for.
        0x04 wanted: Box<Settings>,
        0x08 saved: Box<Settings>,
        /// In use in this step: `wanted`, and what a script asked for this step only.
        0x0c now: Box<Settings>,
        /// Where it was when it went aside, and where it went to.
        0x10 left_at: Vec3,
        0x1c aside: Vec3,
        /// Given by scripts: what it looks at, where it is, and the axes in place of the target's.
        0x28 look_at: Vec3,
        0x34 place: Vec3,
        0x40 front: Vec3,
        0x4c up: Vec3,
        /// How far it goes from the first target to the second.
        0x58 second_share: f32,
        /// By how much the target had turned away when the camera began to swing after it.
        0x5c swing: f32,
        /// See [`state`].
        0x60 state: u32,
        /// Milliseconds: since it last looked for a better place, since it last looked whether it sees its target, how long
        /// it did not, and how long it has stood still.
        0x64 since_search: f32,
        0x68 since_look: f32,
        0x6c hidden_for: f32,
        0x70 still_for: f32,
        0x74 flags: u8,
        0x75 save_flags: u8,
        /// Which way round it swings, 1 or -1; [`NO_WAY_ROUND`] once it gave up.
        0x76 side: i8,
        /// The target's movement, speeds and places, the newest last.
        0x78 speeds: [Vec3; HISTORY],
        0xd8 places: [Vec3; HISTORY],
        /// How long each step was, in seconds.
        0x138 steps: [f32; HISTORY],
        /// The target's own axes: up, front and side, as last seen.
        0x158 axes: Mat3,
        /// The target moved since the camera last looked for a way back.
        0x17c target_moved: u8,
    }
}

/// In [`Settings::behaviour`].
pub const STAYS_IN_SECTOR: u16 = 0x40;

pub mod flag {
    /// `now` differs from `wanted` in this step.
    pub const FOR_THIS_STEP: u8 = 1;
    pub const RESET: u8 = 2;
    /// It stands still.
    pub const STILL: u8 = 4;
    /// In `save_flags`.
    pub const SAVED: u8 = 2;
    /// It goes to a place it found and is not there yet: angles count exactly.
    pub const UNDER_WAY: u8 = 4;
    /// It stays aside because it saw nothing of its target.
    pub const STAYS_ASIDE: u8 = 8;
}

/// In [`Settings::waits`].
pub mod waits {
    /// Goes by where the target is, not by where it was on average.
    pub const NO_AVERAGE: u16 = 0x02;
    pub const NO_SWING: u16 = 0x04;
    /// Does not care whether it sees its target on the way.
    pub const ONLY_GOAL: u16 = 0x08;
    /// Looks through actors.
    pub const THROUGH_ACTORS: u16 = 0x10;
    pub const NO_SLOPE: u16 = 0x20;
    /// Angles count exactly.
    pub const EXACT: u16 = 0x40;
    /// Speeds as set, not from how far it has to go.
    pub const OWN_SPEEDS: u16 = 0x80;
    /// Scripts give what it looks at, where it is, or the axes.
    pub const LOOK_GIVEN: u16 = 0x1000;
    pub const PLACE_GIVEN: u16 = 0x2000;
    pub const AXES_GIVEN: u16 = 0x4000;
}

/// What the camera is about.
pub mod state {
    pub const FREE: u32 = 0;
    /// At a place it found, from where it sees more.
    pub const ASIDE: u32 = 1;
    /// Jumps to such a place.
    pub const JUMPS: u32 = 2;
    pub const TWO_TARGETS: u32 = 5;
}

/// `Settings::limb` for the target itself.
pub const WHOLE: u8 = 0xff;

const NO_WAY_ROUND: i8 = -2;

/// Length of a step in a history that was made up.
const MADE_UP_STEP: f32 = 0.03;

impl Default for Camera {
    fn default() -> Self {
        Self {
            initial: Box::default(),
            wanted: Box::new(Settings::blank()),
            saved: Box::new(Settings::blank()),
            now: Box::new(Settings::blank()),
            left_at: [0.0; 3],
            aside: [0.0; 3],
            look_at: [0.0; 3],
            place: [0.0; 3],
            front: [0.0; 3],
            up: [0.0; 3],
            second_share: 0.0,
            swing: 0.0,
            state: state::FREE,
            since_search: 0.0,
            since_look: 0.0,
            hidden_for: 0.0,
            still_for: 0.0,
            flags: 0,
            save_flags: 0,
            side: 0,
            speeds: [[0.0; 3]; HISTORY],
            places: [[0.0; 3]; HISTORY],
            steps: [0.0; HISTORY],
            axes: [[0.0; 3]; 3],
            target_moved: 0,
        }
    }
}

impl Settings {
    /// Before the first [`Camera::reset`].
    fn blank() -> Self {
        Self {
            distance_min: 0.0,
            distance_max: 0.0,
            bound_distance_min: 0.0,
            bound_distance_max: 0.0,
            speed: 0.0,
            speed_up: 0.0,
            turn_speed: 0.0,
            turn_speed_up: 0.0,
            target_speed: 0.0,
            target_speed_up: 0.0,
            focal_length: 0.0,
            lowest: 0.0,
            highest: 0.0,
            limb: 0,
            ..Self::default()
        }
    }
}

impl Camera {
    /// Back to the initial settings, with no memory of the target.
    pub fn reset(&mut self) {
        self.forget_target();
        let Self { initial, wanted: _, saved, now, speeds, places, steps, axes, .. } = self;
        *self = Self {
            wanted: initial.clone(),
            initial: std::mem::take(initial),
            saved: std::mem::take(saved),
            now: std::mem::take(now),
            speeds: *speeds,
            places: *places,
            steps: *steps,
            axes: *axes,
            flags: flag::RESET,
            target_moved: 1,
            ..Self::default()
        };
    }

    /// Clears the target's history, for a new target. Without a target nothing happens.
    pub fn forget_target(&mut self) {
        if self.now.target.is_none() {
            return;
        }
        self.speeds = [[0.0; 3]; HISTORY];
        self.places = [[0.0; 3]; HISTORY];
        self.steps = [0.0; HISTORY];
        self.axes = [[0.0, -1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, -1.0]];
    }

    /// Settings that hold for this step only.
    pub fn now_mut(&mut self) -> &mut Settings {
        if self.flags & flag::FOR_THIS_STEP == 0 {
            self.flags |= flag::FOR_THIS_STEP;
            self.now = self.wanted.clone();
        }
        &mut self.now
    }

    /// Keeps the wanted settings for [`Self::restore`]. An older copy stays.
    pub fn save(&mut self) {
        if self.save_flags & flag::SAVED == 0 {
            self.saved = self.wanted.clone();
            self.save_flags |= flag::SAVED;
        }
    }

    pub fn restore(&mut self) {
        self.wanted = self.saved.clone();
        self.save_flags &= !flag::SAVED;
    }

    pub fn use_saved_now(&mut self) {
        self.now = self.saved.clone();
    }

    pub fn remember_speed(&mut self, speed: Vec3) {
        push(&mut self.speeds, speed);
    }

    pub fn remember_place(&mut self, place: Vec3) {
        push(&mut self.places, place);
    }

    pub fn remember_step(&mut self, seconds: f32) {
        push(&mut self.steps, seconds);
    }

    /// Without any history the target has always stood where it is now.
    fn make_up_history(&mut self, target: Vec3) {
        if self.steps == [0.0; HISTORY] {
            self.steps = [MADE_UP_STEP; HISTORY];
            self.speeds = [[0.0; 3]; HISTORY];
            self.places = [target; HISTORY];
        }
    }

    /// The target's speed, averaged over the oldest `seconds` it is remembered for.
    pub fn average_speed(&mut self, seconds: f32, target: Vec3) -> Vec3 {
        self.make_up_history(target);
        average(&self.speeds, &self.steps, seconds)
    }

    pub fn average_place(&mut self, seconds: f32, target: Vec3) -> Vec3 {
        self.make_up_history(target);
        average(&self.places, &self.steps, seconds)
    }
}

fn push<T: Copy>(history: &mut [T; HISTORY], new: T) {
    history.rotate_left(1);
    history[HISTORY - 1] = new;
}

/// Weighted by the steps' lengths. A vector of zeros counts as missing.
fn average(vectors: &[Vec3; HISTORY], steps: &[f32; HISTORY], seconds: f32) -> Vec3 {
    let (mut sum, mut time) = ([0.0f32; 3], 0.0f32);
    for (v, step) in vectors.iter().zip(*steps) {
        if step != 0.0 && *v != [0.0; 3] {
            time += step;
            sum = std::array::from_fn(|i| (Wide::from(v[i]) * Wide::from(step) + Wide::from(sum[i])) as f32);
            if seconds <= time {
                break;
            }
        }
    }
    if time != 0.0 {
        let share = 1.0 / Wide::from(time);
        sum = sum.map(|x| (share * Wide::from(x)) as f32);
    }
    sum
}
