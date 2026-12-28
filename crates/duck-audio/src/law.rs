//! The original's laws from a place in the world to loudness left and right, in its own whole-number arithmetic.
//!
//! Loudness falls in a straight line, not with the square of the distance, and "distance" is a quick estimate that is up to
//! a third too long. Both are part of how the game sounds, so they are kept exactly.

use osp_engine::voice::{Fixed, Listener, Place, VoiceParams};

/// Loudest volume and rightmost pan.
pub const FULL: u8 = 127;

/// Full volume up to `near`, then a straight line that would reach zero at eight times `near`. From `far` on the volume stays
/// at what it is there; without a `far` inside that line, the sound fades out completely.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub near: Fixed,
    pub far: Fixed,
}

impl Range {
    /// What the shipped game uses for sounds without a range of their own. Its settings file names a far distance of 30, but
    /// under a name the program does not read.
    pub const DEFAULT: Self = Self { near: Fixed(8 << 16), far: Fixed(0x7fff_fffe) };
}

/// The larger way plus half the smaller one.
fn estimate(a: i32, b: i32) -> i32 {
    let (a, b) = (a.wrapping_abs(), b.wrapping_abs());
    if a < b { (a >> 1) + b } else { (b >> 1) + a }
}

/// Estimated length of a way.
pub fn length(way: [i32; 3]) -> i32 {
    estimate(estimate(way[0], way[1]), way[2])
}

/// Volume of 0 to 127 at a distance.
pub fn volume_at(distance: i32, range: Range) -> u8 {
    let near = range.near.0;
    let far = if range.far.0 < near { i32::MAX } else { range.far.0 };
    let zero = near.wrapping_mul(8);
    let on_line = |d: i32| if d > zero { 0 } else { Fixed(0x7f).times(Fixed::ratio(zero - d, zero - near)).0 as u8 };
    if distance < near {
        FULL
    } else if distance > far {
        on_line(far)
    } else {
        on_line(distance)
    }
}

/// 0 = left, 64 = middle, 127 = right. `side` is the listener's axis towards the right.
pub fn pan_at(way: [i32; 3], side: [i32; 3]) -> u8 {
    let length = length(way);
    let across = (0..3).map(|i| (way[i] >> 8).wrapping_mul(side[i] >> 8)).fold(0, i32::wrapping_add);
    let whole = length.wrapping_mul(2) / 256;
    if whole == 0 {
        64
    } else if across <= -length {
        0
    } else if across >= length {
        FULL
    } else {
        ((across / 256) * 127 / whole + 64).clamp(0, 127) as u8
    }
}

/// Loudness and side of a voice after the laws above, both 0 to 127.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Heard {
    pub volume: u8,
    pub pan: u8,
}

/// What a voice's place makes of its volume.
pub fn heard(params: &VoiceParams, listener: &Listener) -> Heard {
    let range = params.range.map_or(Range::DEFAULT, |[near, far]| Range { near, far });
    match params.place {
        Place::Flat { pan } => Heard { volume: params.volume, pan },
        Place::World { pos, .. } => {
            let way = std::array::from_fn(|i| pos[i].0.wrapping_sub(listener.pos[i].0));
            let volume = (u32::from(volume_at(length(way), range)) * u32::from(params.volume)) >> 7;
            Heard { volume: volume as u8, pan: pan_at(way, listener.side.map(|f| f.0)) }
        }
    }
}

/// Volume of the finished voice: what is heard of it, times the volume stored with the sound. `whole` is for a sound in
/// stereo that is not streamed: it counts half, because it reaches both sides in full where mono is divided between them.
/// Streamed music in stereo is not halved.
pub fn voice_volume(heard: u8, stored: u8, whole: bool) -> u8 {
    ((u32::from(heard) * u32::from(stored)) >> if whole { 8 } else { 7 }) as u8
}

/// What the original's decoder leaves of a streamed sound in stereo, left and right: about half. It treats both sides like a sound in
/// one channel that stands in the middle, and gives each its share, before the mixer has its own volumes and leaves stereo whole.
/// Speech and effects never go through it, so without this all music is 6 dB too loud against them.
pub fn decoded([left, right]: [i16; 2]) -> [i16; 2] {
    const MIDDLE: i32 = 64;
    let full = i32::from(FULL);
    let share = |sample: i16, side: i32| ((i32::from(sample) * ((full * full * side) >> 7)) >> 14) as i16;
    [share(left, full - MIDDLE), share(right, MIDDLE)]
}

/// Factors for the left and the right side.
pub fn gains(volume: u8, pan: u8, stereo: bool) -> [f32; 2] {
    let volume = f32::from(volume) / 128.0;
    if stereo {
        return [volume; 2];
    }
    let right = f32::from(pan) / 128.0;
    [volume * (1.0 - right), volume * right]
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn meters(m: i32) -> i32 {
        m << 16
    }

    #[test]
    fn default_range_is_full_to_8_and_silent_from_64() {
        let at = |m| volume_at(meters(m), Range::DEFAULT);
        assert_eq!([0, 7, 8, 36, 63, 64, 1000].map(at), [127, 127, 127, 63, 2, 0, 0]);
    }

    #[test]
    fn a_far_distance_keeps_what_is_left_there() {
        let range = Range { near: Fixed(meters(10)), far: Fixed(meters(45)) };
        assert_eq!(volume_at(meters(45), range), volume_at(meters(500), range));
        assert_eq!(volume_at(meters(500), range), 63);
    }

    #[test]
    fn sides() {
        let right = [meters(1), 0, 0];
        assert_eq!(pan_at([meters(5), 0, 0], right), 127);
        assert_eq!(pan_at([-meters(5), 0, 0], right), 0);
        assert_eq!(pan_at([0, meters(5), 0], right), 64);
        assert_eq!(pan_at([0, 0, 0], right), 64);
    }

    #[test]
    fn a_decoded_stream_has_half_its_loudness() {
        // 127 * 127 * 63 / 128 / 16384 on the left, 64 instead of 63 on the right.
        assert_eq!(decoded([16384, 16384]), [7938, 8064]);
        assert_eq!(decoded([i16::MIN, i16::MIN]), [-15876, -16128]);
        assert_eq!(decoded([0, 0]), [0, 0]);
    }

    #[test]
    fn mono_is_divided_and_stereo_is_not() {
        assert_eq!(gains(64, 64, false), [0.25, 0.25]);
        assert_eq!(gains(64, 0, false), [0.5, 0.0]);
        assert_eq!(gains(voice_volume(127, 127, true), 0, true), [63.0 / 128.0; 2]);
    }
}
