//! Animations: for every channel (one bone or object) a list of key frames with rotation, scale and position, all of
//! them in tables that the level's animations share.

use crate::math::*;
use crate::transform::Transform;
use osp_image::orig_struct;
use std::ops::Range;

/// Steps of a full turn in the keys' angles.
const TURN: usize = 0x2000;
/// No entry in a table.
const NONE: u16 = u16::MAX;
/// Objects of a channel come from here on; the number itself is the object of the actor's list.
const OBJECT: u16 = 0x7fff;

orig_struct! {
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Animation: 0x38 {
        0x0c channel_count: u16,
        0x0e frame_count: u16,
        /// Number of its first frame; frames count on from there.
        0x18 first_number: u16,
        0x24 blend_count: u16,
        0x2e first_frame: u16,
        0x30 first_channel: u16,
        0x34 first_blend: u16,
    }
}

orig_struct! {
    /// In one frame a channel shows a mixture of its own object and another one.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Blend: 8 {
        /// Number in the actor's list of objects.
        0x00 object: u8,
        /// How much of the other object there is.
        0x01 percent: u8,
        0x02 slot: u16,
        0x04 frame: u16,
    }
}

orig_struct! {
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct FrameEntry: 10 {
        /// Turn of the whole actor.
        0x00 rotation: u16,
        0x02 shift: u16,
        0x04 event_count: u16,
        0x06 first_event: u16,
        /// Where the channels' objects of this frame begin in `numbers`.
        0x08 first_object: u16,
    }
}

orig_struct! {
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Channel: 0x10 {
        /// Which of the actor's channels it moves.
        0x02 slot: u16,
        0x04 pivot: u16,
        0x06 object: u16,
        0x08 first_key: i32,
    }
}

orig_struct! {
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Object: 6 {
        0x00 kind: u8,
        0x02 number: u16,
        0x04 opacity: u8,
    }
}

orig_struct! {
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Key: 0x24 {
        /// Of the pivot.
        0x00 position: Vec3,
        0x0c distance: f32,
        0x10 frame: u16,
        0x12 flags: u16,
        0x14 rotation: u16,
        /// The axes the scale is measured along.
        0x16 scale_axes: u16,
        0x18 scale: u16,
        0x1a direction: u16,
        /// Angles to the next key, for the interpolation.
        0x1c rotation_angle: i16,
        0x1e scale_axes_angle: i16,
        /// How much the movement starts and ends slowly, in parts of 0x2000.
        0x22 ease: i16,
    }
}

pub mod key {
    /// The same up to the next key.
    pub const SAME_ROTATION: u16 = 0x01;
    pub const SAME_SCALE: u16 = 0x02;
    /// The position is `direction * distance`, not interpolated.
    pub const FIXED_POSITION: u16 = 0x08;
    pub const NO_ROTATION: u16 = 0x10;
    pub const PLAIN_SCALE_AXES: u16 = 0x20;
    pub const NO_SCALE: u16 = 0x40;
    /// Together with `NO_SCALE`: nor has the next key.
    pub const NO_SCALE_AFTER: u16 = 0x04;
    pub const LAST: u16 = 0x80;
    /// With `LAST`: goes over into the first.
    pub const LOOPS: u16 = 0x200;
}

/// The tables of a level.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bank {
    pub animations: Vec<Animation>,
    pub frames: Vec<FrameEntry>,
    pub channels: Vec<Channel>,
    pub objects: Vec<Object>,
    pub numbers: Vec<u16>,
    /// Which key holds in a frame, for every channel.
    pub key_of_frame: Vec<u32>,
    pub keys: Vec<Key>,
    pub vectors: Vec<Vec3>,
    pub rotations: Vec<[i16; 4]>,
    pub blends: Vec<Blend>,
}

/// What a frame shows, before the channels' places.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub rotation: Option<Mat3>,
    pub shift: Option<Vec3>,
    /// How the channels hang at each other, in the level's list of joints.
    pub links: Range<usize>,
    pub channels: Vec<Shown>,
}

/// The object a channel shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    pub slot: u8,
    pub object: Option<Object>,
}

impl Object {
    /// The number in the original's running list, whose top bit marks a new entry.
    pub fn list_number(self) -> u16 {
        self.number & OBJECT
    }
}

/// Unit quaternion as `x, y, z, w`.
type Quaternion = [f32; 4];

impl Bank {
    fn animation(&self, id: u16) -> &Animation {
        &self.animations[usize::from(id)]
    }

    fn entry(&self, id: u16, number: u16) -> &FrameEntry {
        let a = self.animation(id);
        &self.frames[usize::from(number.wrapping_sub(a.first_number)) + usize::from(a.first_frame)]
    }

    fn channels_of(&self, id: u16) -> &[Channel] {
        let a = self.animation(id);
        &self.channels[usize::from(a.first_channel)..][..usize::from(a.channel_count)]
    }

    fn rotation(&self, index: u16) -> Quaternion {
        self.rotations[usize::from(index)].map(|x| (Wide::from(x) * Wide::from(1.0f32 / 32767.0)) as f32)
    }

    fn vector(&self, index: u16) -> Vec3 {
        self.vectors[usize::from(index)]
    }

    /// Turn of the whole actor in a frame.
    pub fn frame_rotation(&self, id: u16, number: u16) -> Option<Mat3> {
        let index = self.entry(id, number).rotation;
        (index != NONE).then(|| matrix(self.rotation(index)))
    }

    /// Way of the whole actor per second in a frame.
    pub fn frame_shift(&self, id: u16, number: u16) -> Option<Vec3> {
        let index = self.entry(id, number).shift;
        (index != NONE).then(|| self.vector(index))
    }

    /// The mixtures of a frame.
    pub fn blends(&self, id: u16, number: u16) -> impl Iterator<Item = &Blend> {
        let a = self.animation(id);
        let own = &self.blends[usize::from(a.first_blend)..][..usize::from(a.blend_count)];
        own.iter().filter(move |b| b.frame == number)
    }

    pub fn frame(&self, id: u16, number: u16) -> Frame {
        let entry = self.entry(id, number);
        let first = if entry.event_count == 0 { 0 } else { usize::from(entry.first_event) };
        let shown = |c: &Channel| {
            let object = self.numbers[usize::from(c.object) + usize::from(entry.first_object)];
            Shown { slot: c.slot as u8, object: (object != NONE).then(|| self.objects[usize::from(object)]) }
        };
        Frame {
            rotation: self.frame_rotation(id, number),
            shift: self.frame_shift(id, number),
            links: first..first + usize::from(entry.event_count),
            channels: self.channels_of(id).iter().map(shown).collect(),
        }
    }

    /// Where the channels stand in a frame: slot and transform. Slots that `held` names are left out.
    pub fn places(&self, id: u16, number: u16, held: impl Fn(u16) -> bool) -> Vec<(u16, Transform)> {
        self.channels_of(id)
            .iter()
            .filter(|c| c.slot != NONE && !held(c.slot))
            .map(|c| (c.slot, self.place(self.animation(id), c, number)))
            .collect()
    }

    fn place(&self, animation: &Animation, channel: &Channel, number: u16) -> Transform {
        let key_at = |frame: u16| self.key_of_frame[(channel.first_key + i32::from(frame)) as usize] as usize;
        let at = key_at(number.wrapping_sub(animation.first_number));
        let from = &self.keys[at];
        // The key it moves to and how many frames that takes; none if it stands still.
        let next = if from.flags & key::LAST == 0 {
            let next = &self.keys[at + 1];
            Some((next, i32::from(next.frame) - i32::from(from.frame))).filter(|n| n.1 != 0)
        } else if from.flags & key::LOOPS == 0 {
            None
        } else {
            let first = &self.keys[key_at(0)];
            Some((first, i32::from(animation.frame_count) + i32::from(first.frame) - i32::from(from.frame)))
        };
        let Some((to, steps)) = next else {
            let to = self.keys.get(at + 1).filter(|_| from.flags & key::LAST == 0).unwrap_or(from);
            return self.between(from, to, self.vector(channel.pivot), 0.0);
        };
        let mut t = (Wide::from(i32::from(number) - i32::from(from.frame)) / Wide::from(steps)) as f32;
        if from.ease != 0 && t != 0.0 {
            let ease = Wide::from(to.ease) / TURN as Wide;
            t = (((ease * Wide::from(t) + 1.0) - ease) * Wide::from(t)) as f32;
        }
        self.between(from, to, self.vector(channel.pivot), t)
    }

    /// The transform `t` of the way from one key to the next.
    pub fn between(&self, from: &Key, to: &Key, pivot: Vec3, t: f32) -> Transform {
        let mut place = Transform::default();
        let has = |flag: u16| from.flags & flag != 0;
        let at_key = |flag: u16| t == 0.0 || has(flag);
        let turn = |a: u16, b: u16, angle: i16, flag: u16| {
            let a = self.rotation(a);
            matrix(if at_key(flag) { a } else { between_rotations(a, self.rotation(b), t, angle) })
        };

        let mut rotation = IDENTITY;
        if !(at_key(key::SAME_ROTATION) && has(key::NO_ROTATION)) {
            rotation = turn(from.rotation, to.rotation, from.rotation_angle, key::SAME_ROTATION);
            place.set_rotation(rotation);
        }

        let mut linear = rotation;
        if !(has(key::NO_SCALE) && (has(key::NO_SCALE_AFTER) || t == 0.0)) {
            let s = mix(self.vector(from.scale), self.vector(to.scale), t);
            if (1..3).all(|i| Wide::from((s[0] - s[i]).abs()) < 0.01) {
                place.set_uniform_scale(s[0]);
            } else if at_key(key::SAME_SCALE) && has(key::PLAIN_SCALE_AXES) {
                place.set_linear(std::array::from_fn(|c| scale(rotation[c], s[c])));
            } else {
                let axes = turn(from.scale_axes, to.scale_axes, from.scale_axes_angle, key::SAME_SCALE);
                place.set_linear(scaled_rotation(&rotation, &stretch(&axes, s)));
            }
            linear = place.linear;
        }

        place.set_position(if at_key(key::FIXED_POSITION) {
            scale(self.vector(from.direction), from.distance)
        } else {
            let pivot = turned(&linear, pivot);
            let position = mix(from.position, to.position, t);
            std::array::from_fn(|i| position[i] - pivot[i])
        });
        place
    }
}

fn mix(a: Vec3, b: Vec3, t: f32) -> Vec3 {
    std::array::from_fn(|i| {
        let (a, b) = (Wide::from(a[i]), Wide::from(b[i]));
        ((b - a) * Wide::from(t) + a) as f32
    })
}

/// Sine as a whole number, 0x7fff for 1. In `f32`, unlike everything else: the game fills this table while Direct3D has
/// lowered the precision, before the sound library raises it again.
pub fn sine(angle: usize) -> i16 {
    let step = angle % TURN;
    let x = sin(Wide::from(step as f32 * std::f32::consts::TAU / TURN as f32)) * 32767.0;
    let x = x as f32;
    (if step < TURN / 2 { x + 0.5 } else { x - 0.5 }) as i16
}

/// `angle` is the one between the two, in parts of a full turn; the shorter way round is taken.
fn between_rotations(a: Quaternion, b: Quaternion, t: f32, angle: i16) -> Quaternion {
    let wrap = |angle: i32| (angle & (TURN as i32 - 1)) as usize;
    let opposite = sine(wrap(i32::from(angle) + 0x800)) < 0;
    let (b, angle) = if opposite { (b.map(|x| -x), 0x1000i16.wrapping_sub(angle)) } else { (b, angle) };
    let angle = i32::from(angle);
    let whole = Wide::from(sine(wrap(angle)));
    let (of_a, of_b) = if whole == 0.0 {
        ((1.0 - Wide::from(t)) as f32, Wide::from(t))
    } else {
        let part = i32::from((Wide::from(angle) * Wide::from(t)) as i32 as i16);
        let unit = 1.0 / whole;
        ((Wide::from(sine(wrap(angle - part))) * unit) as f32, unit * Wide::from(sine(wrap(part))))
    };
    std::array::from_fn(|i| (Wide::from(b[i]) * of_b + mul(a[i], of_a)) as f32)
}

/// Like [`from_quaternion`], but nearly every product is rounded.
fn matrix([x, y, z, w]: Quaternion) -> Mat3 {
    let [x2, y2, z2] = [x + x, y + y, z + z];
    let [xw, yw, zw] = [x2 * w, y2 * w, z2 * w].map(Wide::from);
    let [xx, xy, xz] = [x2 * x, y2 * x, z2 * x].map(Wide::from);
    let [yy, yz, zz] = [y2 * y, z2 * y, z2 * z].map(Wide::from);
    [
        [1.0 - (mul(z2, z) + yy), xy - zw, xz + yw],
        [xy + zw, 1.0 - (zz + xx), yz - xw],
        [xz - yw, yz + xw, 1.0 - (yy + xx)],
    ]
    .map(|column| column.map(|v| v as f32))
}

/// Sum of three products in a given order.
fn dot(a: Vec3, b: Vec3, order: [usize; 3]) -> f32 {
    let [i, j, k] = order.map(|n| mul(a[n], b[n]));
    (i + j + k) as f32
}

fn row(m: &Mat3, r: usize) -> Vec3 {
    m.map(|column| column[r])
}

/// `m * v`; the original adds in this order here.
fn turned(m: &Mat3, v: Vec3) -> Vec3 {
    const ORDER: [[usize; 3]; 3] = [[2, 1, 0], [1, 2, 0], [2, 1, 0]];
    std::array::from_fn(|r| dot(row(m, r), v, ORDER[r]))
}

/// `a * b`, with orders of its own again.
fn scaled_rotation(a: &Mat3, b: &Mat3) -> Mat3 {
    const ORDER: [[[usize; 3]; 3]; 3] =
        [[[1, 2, 0], [0, 2, 1], [0, 1, 2]], [[0, 1, 2], [0, 2, 1], [2, 1, 0]], [[0, 2, 1], [2, 1, 0], [0, 1, 2]]];
    std::array::from_fn(|c| std::array::from_fn(|r| dot(row(a, r), b[c], ORDER[c][r])))
}

/// Scale `s` along the columns of `axes`' transposed.
fn stretch(axes: &Mat3, s: Vec3) -> Mat3 {
    let scaled = axes.map(|column| std::array::from_fn(|r| column[r] * s[r]));
    let xx = dot(scaled[0], axes[0], [0, 2, 1]);
    let xy = dot(scaled[0], axes[1], [2, 0, 1]);
    let xz = dot(scaled[0], axes[2], [0, 1, 2]);
    let yy = dot(scaled[1], axes[1], [2, 0, 1]);
    let yz = dot(scaled[1], axes[2], [0, 1, 2]);
    let [a, b, c] = s.map(Wide::from);
    // The diagonal's sum does not change with the axes.
    let zz = (c + b + a - Wide::from(xx) - Wide::from(yy)) as f32;
    [[xx, xy, xz], [xy, yy, yz], [xz, yz, zz]]
}
