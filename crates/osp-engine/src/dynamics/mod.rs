//! How actors move: forces, limits and what happens at walls and floors.

pub mod angles;
pub mod contact;
pub mod follow;
mod forces;
mod moves;
pub mod response;
pub mod step;

use crate::collide::Material;
use crate::math::*;
use crate::scene::SceneNode;
use crate::transform::Transform;
use osp_image::{orig_struct, Field, Id, Image, LayoutError, Link, OrigLayout};

/// Below this a number counts as nothing.
const SMALL: f32 = 0.001;

/// Whether a vector counts as nothing. One that is no number does.
fn is_small(v: Vec3) -> bool {
    !v.iter().any(|x| x.abs() >= SMALL)
}

pub(crate) fn sub(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] - b[i])
}

fn negated(v: Vec3) -> Vec3 {
    v.map(|x| -x)
}

/// `a . b`, not rounded.
pub(crate) fn dot(a: Vec3, b: Vec3) -> Wide {
    mul(a[0], b[0]) + mul(a[1], b[1]) + mul(a[2], b[2])
}

/// `v * s`, rounded once.
pub(crate) fn scale_wide(v: Vec3, s: Wide) -> Vec3 {
    v.map(|x| (Wide::from(x) * s) as f32)
}

/// What a body does in a step, `Basic::does`. The lowest 14 come from its [`Kind`].
pub mod does {
    pub const ANIMATION: u32 = 1;
    pub const COLLIDE: u32 = 1 << 1;
    pub const FALL: u32 = 1 << 2;
    pub const TILT: u32 = 1 << 3;
    pub const HANG: u32 = 1 << 4;
    pub const STAND: u32 = 1 << 5;
    pub const CLIMB: u32 = 1 << 6;
    /// Uses its own friction and bounce, whatever it touches.
    pub const OWN_SURFACE: u32 = 1 << 7;
    /// A bounce does not change how fast it falls.
    pub const KEEP_FALLING: u32 = 1 << 8;
    pub const LIMIT_SPEED: u32 = 1 << 9;
    pub const SLIDE_ON: u32 = 1 << 10;
    pub const STREAM: u32 = 1 << 11;
    /// Leans with what carries it; others stay upright.
    pub const LEAN_WITH_CARRIER: u32 = 1 << 12;
    pub const SCALED_SPEED: u32 = 1 << 13;
    /// The speeds are given in world axes, one flag for each of `set_speed`, `add_speed` and `push_speed`.
    pub const SET_IN_WORLD: u32 = 1 << 14;
    pub const ADD_IN_WORLD: u32 = 1 << 15;
    pub const PUSH_IN_WORLD: u32 = 1 << 16;
    /// From here on x, y and z for each of the three.
    pub const SET_X: u32 = 1 << 17;
    pub const ADD_X: u32 = 1 << 20;
    pub const PUSH_X: u32 = 1 << 23;
    /// Do not cross `barrier`, for x, y and z.
    pub const BARRIER_X: u32 = 1 << 26;
    pub const ROTATE: u32 = 1 << 29;
    /// Stays on its platform whatever it touches.
    pub const HELD: u32 = 1 << 30;
    pub const SHIFT: u32 = 1 << 31;
}

/// `Basic::state`.
pub mod state {
    pub const HAS_ADVANCED: u32 = 1 << 1;
    pub const HAS_COMPLEX: u32 = 1 << 2;
    /// The kind changed since the last step.
    pub const NEW_KIND: u32 = 1 << 4;
    pub const UNKNOWN_5: u32 = 1 << 5;
    /// Stands on an edge and slips off.
    pub const SLIPPING: u32 = 1 << 6;
    /// Not placed yet.
    pub const NEW: u32 = 1 << 7;
    pub const CAMERA: u32 = 1 << 8;
    pub const ONLY_COLLIDE: u32 = 1 << 9;
    /// The scale was set by a script and does not come from the scene.
    pub const KEEP_SCALE: u32 = 1 << 12;
    pub const STEPPED: u32 = 1 << 13;
    /// The inverse of the frame of reference is out of date. See [`super::Axes`].
    pub const NO_INVERSE: u32 = 1 << 11;
    pub const HAS_REPORT: u32 = 1 << 14;
    pub const FLOATS: u32 = 1 << 15;
    /// Could not go on.
    pub const STOPPED: u32 = 1 << 16;
    pub const ON_SLIPPERY_GROUND: u32 = 1 << 17;
    pub const FROM_POOL: u32 = 1 << 18;
    pub const SQUEEZED: u32 = 1 << 19;
    pub const SWIM: u32 = 1 << 20;
    /// Leaves the ground at an edge instead of following it down.
    pub const AT_EDGE: u32 = 1 << 21;
    pub const PUSHES: u32 = 1 << 22;
    pub const LEFT_GROUND: u32 = 1 << 23;
    pub const MOVED: u32 = 1 << 24;
    /// The last step was not a simple one: the next looks ahead.
    pub const TIRED: u32 = 1 << 25;
    /// Never splits a step into parts.
    pub const WHOLE: u32 = 1 << 26;
}

orig_struct! {
    /// How things of one sort move; shared by the bodies. Set with the level.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Kind: 0x3c {
        0x00 class: u32,
        0x04 flags: u32,
        0x08 gravity: f32,
        0x0c friction: f32,
        0x10 bounce: f32,
        /// Tangent of the steepest slope it can stand on.
        0x14 slope: f32,
        0x18 inertia: Vec3,
        0x24 tilt: Tilt,
        0x30 max_speed: Vec3,
    }
}

orig_struct! {
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Tilt: 0xc {
        0x00 strength: f32,
        0x04 inertia: f32,
        /// Height of the axis it turns about.
        0x08 origin: f32,
    }
}

orig_struct! {
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Basic: 0x154 {
        0x04 kind: Option<Id<Kind>>,
        0x08 does: u32,
        0x0c state: u32,
        0x10 gravity: f32,
        0x14 slope: f32,
        /// How upright the normal of the steepest floor is.
        0x18 floor_normal: f32,
        0x1c friction: f32,
        0x20 bounce: f32,
        0x24 set_speed: Vec3,
        0x30 add_speed: Vec3,
        /// Of the last step.
        0x3c speed: Vec3,
        0x48 scale: Vec3,
        0x54 animation_speed: Vec3,
        0x6c shift: Vec3,
        0x78 previous: Transform,
        0xd0 current: Transform,
        0x128 rotation: Mat3,
        0x14c steps: u8,
    }
}

orig_struct! {
    /// Only bodies that walk or fly have this.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Advanced: 0x88 {
        0x00 inertia: Vec3,
        0x0c stream_order: f32,
        0x10 stream_factor: f32,
        0x14 slide: Vec3,
        /// Of the ground.
        0x20 friction: f32,
        0x24 max_speed: Vec3,
        0x30 stream: Vec3,
        0x3c push_speed: Vec3,
        0x48 barrier: Vec3,
        /// Where the last look for collisions was; not every step looks.
        0x54 looked_at: Vec3,
        /// Movement that is not its own and must not turn into speed.
        0x60 carried: Vec3,
        0x6c ground: Vec3,
        0x78 wall: Vec3,
        0x84 steps_to_look: i8,
    }
}

orig_struct! {
    /// Only for the hero and cameras.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Complex: 0x15c {
        0x00 tilt: Tilt,
        0x0c tilt_angle: f32,
        0x10 hanging_height: f32,
        0x20 slipping_way: Vec3,
        /// Of a camera: its angle above the ground.
        0x2c camera_theta: f32,
        /// What a camera should look at, how it should go, and the point it turns around.
        0x30 target: Vec3,
        0x3c way: Vec3,
        /// Largest speed, and how quickly it may become faster and slower.
        0x48 look_limits: [f32; 3],
        0x64 go_limits: [f32; 3],
        0x74 turn_limits: [f32; 3],
        /// See [`follow::at_once`].
        0x82 follow_flags: u16,
        0x84 goal: Vec3,
        /// Into how many steps a change of the direction is spread.
        0x90 way_softness: f32,
        0x94 up: Vec3,
        0xa0 look_softness: f32,
        0xa8 platform: Option<Id<SceneNode>>,
        0xac current_before: Transform,
        0x104 previous_before: Transform,
    }
}

orig_struct! {
    /// The first contact of a sort, as scripts see it.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Touch: 0x28 {
        0x00 time: f32,
        0x04 normal: Vec3,
        0x10 point: Vec3,
        0x1c own: Option<Id<Material>>,
        0x20 other: Option<Id<Material>>,
        0x24 node: Option<Id<SceneNode>>,
    }
}

orig_struct! {
    /// What scripts and cameras can ask about the last step.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Report: 0x16c {
        /// What was touched, see [`response::touched`]: one step ago and in this step.
        0x00 kinds_before: u32,
        0x04 kinds: u32,
        0x08 first: Touch,
        0x30 floor: Touch,
        0x58 wall: Touch,
        0x80 body: Touch,
        0xa8 special: Touch,
        0xd0 ceiling: Touch,
        /// Of a camera: how it went in the last step, and how its target moved.
        0xf8 last_way: Vec3,
        0x114 speed: Vec3,
        /// How fast it turned, and about which axis.
        0x120 turn_angle: f32,
        0x124 turn_axis: Vec3,
        0x130 last_look: Vec3,
        0x14c place: Vec3,
        0x158 unknown_158: [f32; 4],
        0x168 camera_flags: u8,
    }
}

/// A body with the parts its `state` says it has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    pub basic: Basic,
    pub report: Option<Report>,
    pub advanced: Option<Advanced>,
    pub complex: Option<Complex>,
}

/// Where the original keeps its pointer to the report.
const REPORT: u32 = 0x150;

impl OrigLayout for Body {
    /// The smallest; the other parts follow it.
    const SIZE: u32 = Basic::SIZE;
    const FIELDS: &'static [Field] = Basic::FIELDS;
    fn from_image(image: &Image, at: u32, link: &mut Link) -> Result<Self, LayoutError> {
        let basic = Basic::from_image(image, at, link)?;
        let [has_complex, has_advanced] = [state::HAS_COMPLEX, state::HAS_ADVANCED].map(|s| basic.state & s != 0);
        let has_report = basic.state & state::HAS_REPORT != 0;
        let report = has_report.then(|| Box::from_image(image, at + REPORT, link)).transpose()?.map(|r| *r);
        let after = at + Basic::SIZE;
        let advanced = (has_complex || has_advanced).then(|| Advanced::from_image(image, after, link)).transpose()?;
        let after = after + Advanced::SIZE;
        let complex = has_complex.then(|| Complex::from_image(image, after, link)).transpose()?;
        Ok(Self { basic, report, advanced, complex })
    }
    fn to_image(&self, image: &mut Image, at: u32, link: &Link) -> Result<(), LayoutError> {
        self.basic.to_image(image, at, link)?;
        self.report.iter().try_for_each(|r| Box::new(*r).to_image(image, at + REPORT, link))?;
        let after = at + Basic::SIZE;
        self.advanced.iter().try_for_each(|a| a.to_image(image, after, link))?;
        self.complex.iter().try_for_each(|c| c.to_image(image, after + Advanced::SIZE, link))
    }
}

/// A frame of reference, with its inverse once somebody needed it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Axes {
    pub own: Transform,
    pub inverse: Option<Transform>,
}

impl Axes {
    pub fn new(own: Transform) -> Self {
        Self { own, inverse: None }
    }

    fn inverse(&mut self) -> Transform {
        *self.inverse.get_or_insert_with(|| self.own.inverse())
    }

    /// Notes in a body's state whether the inverse was needed. Nothing depends on it; the original's state has it.
    fn note_in(&self, basic: &mut Basic) {
        basic.state &= !state::NO_INVERSE;
        if self.inverse.is_none() {
            basic.state |= state::NO_INVERSE;
        }
    }

    fn into(&mut self, v: Vec3) -> Vec3 {
        self.inverse().turn(v)
    }

    fn out_of(&self, v: Vec3) -> Vec3 {
        self.own.turn(v)
    }
}

impl Basic {
    pub fn does(&self, what: u32) -> bool {
        self.does & what != 0
    }

    pub fn is(&self, state: u32) -> bool {
        self.state & state != 0
    }

    /// Movement of this step so far.
    pub fn way(&self) -> Vec3 {
        sub(self.current.position, self.previous.position)
    }

    fn set_way(&mut self, way: Vec3) {
        self.current.position = add(self.previous.position, way);
    }

    pub fn shift_by(&mut self, v: Vec3) {
        self.current.position = add(self.current.position, v);
    }

    /// Turned or moved in this step.
    pub fn has_moved(&self) -> bool {
        self.current.position != self.previous.position || self.current.rotation != self.previous.rotation
    }

    pub fn update_speed(&mut self, seconds: f32) {
        self.speed = scale_wide(self.way(), 1.0 / Wide::from(seconds));
    }

    /// Moves the origin next to the body, so that small steps are not lost far from it. Gives the way back.
    pub fn to_near_origin(&mut self) -> Vec3 {
        let origin = self.previous.position.map(|x| x as i32 as f32);
        self.current.position = sub(self.current.position, origin);
        self.previous.position = sub(self.previous.position, origin);
        origin
    }

    /// Gives a transform this body's scale.
    pub fn scale_transform(&self, t: &mut Transform) {
        t.set_scale(&std::array::from_fn(|c| std::array::from_fn(|r| if c == r { self.scale[c] } else { 0.0 })));
    }

    /// The same with exactly right-angled axes.
    pub fn straighten(&self, t: &mut Transform) {
        t.orthonormalize();
        self.scale_transform(t);
    }

    pub fn scaled(&self, v: Vec3) -> Vec3 {
        std::array::from_fn(|i| self.scale[i] * v[i])
    }

    /// Keeps the direction of the step, and as much of it as the speed says.
    pub fn follow_speed(&mut self, seconds: f32) {
        let way = self.way();
        if is_small(way) {
            self.set_way([0.0; 3]);
            return;
        }
        let s = 1.0 / length_squared(way).sqrt();
        // The x direction stays exact, y and z are rounded on the way.
        let x = s * Wide::from(way[0]);
        let [y, z] = [way[1], way[2]].map(|v| s as f32 * v);
        let speed = self.speed.map(Wide::from);
        let length = (speed[1] * Wide::from(y) + speed[0] * x + speed[2] * Wide::from(z)) * Wide::from(seconds);
        self.set_way([(length * x) as f32, length as f32 * y, length as f32 * z]);
    }

    /// Splits the step into `parts` equal ones and leaves the first of them.
    pub fn first_part(&mut self, parts: i32) {
        let share = (1.0 / Wide::from(parts)) as f32;
        self.set_way(scale(self.way(), share));
        self.speed = scale(self.speed, share);
    }

    pub fn next_part(&mut self) {
        let way = self.way();
        self.previous.position = self.current.position;
        self.shift_by(way);
    }

    /// Makes the step `parts` times as long again, back from where it ended.
    pub fn whole_from_part(&mut self, parts: i32) {
        self.previous.position = sub(self.current.position, scale(self.way(), parts as f32));
        self.speed = scale(self.speed, parts as f32);
    }

    /// Asks for a shift to a place.
    pub fn ask_place(&mut self, place: Vec3) {
        if self.is(state::NEW) {
            return;
        }
        self.does |= does::SHIFT;
        self.shift = sub(place, self.current.position);
        self.speed = [0.0; 3];
    }

    /// Takes over what a kind says.
    fn take_kind(&mut self, kind: &Kind) {
        // The two numbers keep their flags in different places.
        self.does = self.does & !0x3fff | kind.flags & 0x7f | kind.flags >> 2 & 0x3f80;
        for (flag, of) in [(state::CAMERA, 0x80), (state::ONLY_COLLIDE, 0x100), (state::SWIM, 0x20000)] {
            self.state = self.state & !flag | if kind.flags & of != 0 { flag } else { 0 };
        }
        self.state = self.state & !(state::AT_EDGE | state::TIRED) | state::NEW_KIND;
        self.gravity = kind.gravity;
        self.slope = kind.slope;
        self.floor_normal = (1.0 / (mul(kind.slope, kind.slope) + 1.0)).sqrt() as f32;
    }
}

impl Body {
    /// Nothing would move it.
    pub fn is_idle(&self) -> bool {
        use does::*;
        let mut moves = ANIMATION | FALL | (7 * SET_X) | (7 * ADD_X) | ROTATE;
        if self.advanced.is_some() {
            moves |= SLIDE_ON | STREAM | (7 * PUSH_X);
        }
        self.basic.speed == [0.0; 3] && !self.basic.does(moves) && self.complex.is_none_or(|c| c.platform.is_none())
    }

    /// `kind` is what `id` stands for.
    pub fn set_kind(&mut self, id: Id<Kind>, kind: &Kind) {
        let basic = &mut self.basic;
        if kind.class == 1 {
            basic.take_kind(kind);
            if basic.is(state::HAS_ADVANCED) {
                basic.friction = kind.friction;
                basic.bounce = kind.bounce;
                let advanced = self.advanced.as_mut().expect("an advanced body");
                advanced.inertia = kind.inertia;
                advanced.max_speed = kind.max_speed;
                advanced.looked_at = basic.current.position;
            }
            // The original means to hand the tilt to a complex body, but every such body is also an advanced one and has
            // left the function by then: `kind.tilt` is never used.
        }
        self.basic.kind = Some(id);
    }

    /// Ends a step: what is now is what was before.
    pub fn end_step(&mut self) {
        if let Some(complex) = &mut self.complex {
            complex.previous_before = self.basic.previous;
            complex.current_before = self.basic.current;
        }
        self.basic.previous = self.basic.current;
    }

    /// Asks for a rotation.
    pub fn ask_rotation(&mut self, rotation: Mat3) {
        if !self.basic.is(state::NEW) {
            self.basic.does |= does::ROTATE;
            self.basic.rotation = rotation;
        }
    }

    /// Asks for a transform.
    pub fn ask_transform(&mut self, t: &Transform) {
        let basic = &mut self.basic;
        if basic.is(state::NEW) {
            return;
        }
        basic.does |= does::ROTATE;
        basic.rotation = t.rotation;
        basic.shift = sub(t.position, basic.current.position);
        self.untilt();
    }

    /// Turns the body further by a rotation in its own axes.
    pub fn turn_by(&mut self, turn: &Mat3) {
        if self.basic.is(state::NEW) {
            return;
        }
        let [x, y, z] = self.basic.current.rotation;
        let sum = |v: Vec3, i: usize| (mul(v[0], x[i]) + mul(v[1], y[i]) + mul(v[2], z[i])) as f32;
        self.basic.current.rotation = turn.map(|column| std::array::from_fn(|i| sum(column, i)));
        self.rescale();
        self.untilt();
    }

    /// Turns about the vertical axis: the world's when it tilts, else its own.
    pub fn turn_upright(&mut self, angle: f32) {
        let basic = &mut self.basic;
        if basic.is(state::NEW) || angle == 0.0 {
            return;
        }
        if basic.does(does::TILT) {
            let mut turn = Transform::default();
            turn.set_rotation_about_z(angle);
            let position = basic.current.position;
            basic.current = Transform { position, ..turn.then_after(&basic.current) };
        } else {
            basic.current.rotate_own([0.0, 0.0, -1.0], angle);
        }
    }

    /// Turns so that the back points along `v`, as upright as it was.
    pub fn look_along(&mut self, v: Vec3) {
        if self.basic.is(state::NEW) || v == [0.0; 3] {
            return;
        }
        let [_, _, z] = self.basic.current.rotation;
        let x = cross(negated(normalized(v)), z);
        self.basic.current.rotation = [x, cross(z, x), z];
        self.rescale();
        self.untilt();
    }

    fn rescale(&mut self) {
        let mut t = self.basic.current;
        self.basic.scale_transform(&mut t);
        self.basic.current = t;
    }

    /// Takes the tilt back out of the current transform.
    fn untilt(&mut self) {
        let Some(complex) = &mut self.complex else { return };
        if complex.tilt_angle != 0.0 {
            self.basic.current.rotate_own([0.0, 1.0, 0.0], -complex.tilt_angle);
            complex.tilt_angle = 0.0;
        }
    }
}
