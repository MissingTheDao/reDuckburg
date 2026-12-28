//! The search for a place from where the camera sees its target.

use super::aim::{is_near, positive, Aim, Eye};
use super::{flag, state, waits, Settings};
use crate::ai::{Result, ScriptError};
use crate::dynamics::angles::Turn;
use crate::dynamics::sub;
use crate::math::*;
use crate::sight::{Between, Obstacles};
use std::cmp::Ordering;
use std::f32::consts::{FRAC_PI_4, PI, TAU};

/// How it searches.
pub(super) mod how {
    /// Nothing may be between the target and the place.
    pub const FROM_TARGET: u8 = 1;
    /// Nothing may be between the camera and the place.
    pub const FROM_HERE: u8 = 2;
    /// The way from the target must be wide. It also looks at places halfway.
    pub const WIDE: u8 = 4;
    /// Only for places that are better than the one it has.
    pub const BETTER: u8 = 8;
}

/// Bits of `World::camera_habits`.
mod habit {
    pub const NOT_HALFWAY: u16 = 0x40;
}

/// Lets it look around a little further out than the nearest distance.
const MARGIN: f32 = 0.05;

/// A place, seen from the target; the lower the rating, the more it is like what the camera wants.
#[derive(Clone, Copy, Debug)]
struct Candidate {
    offset: Vec3,
    rating: f32,
}

/// What a place was found by.
pub(super) enum Found {
    /// The place that comes nearest to what the camera wants.
    Best(Vec3),
    Other(Vec3),
}

impl Found {
    pub fn place(&self) -> Vec3 {
        let (Self::Best(p) | Self::Other(p)) = self;
        *p
    }
}

/// How different two numbers are, counted in hundredths the way the original does it.
fn hundredths(difference: f32) -> Wide {
    let count = Wide::from(difference.abs()) * 100.0;
    Wide::from((count * 2.0) as i32 - count as i32)
}

impl Aim {
    /// Whether something is between two points.
    fn is_hidden(&self, eye: &Eye, from: Vec3, to: Vec3) -> Result<bool> {
        let sector_of = |node| -> Result<_> {
            let actor = &eye.world.actors[eye.world.actor_id(node).index()];
            actor.whereabouts.as_ref().and_then(|w| w.sector).ok_or(ScriptError::MissingPart("sector"))
        };
        let own = sector_of(eye.node)?;
        let between = Between { own, other: self.settings.target.map_or(Ok(own), sector_of)? };
        let actors = if self.settings.waits & waits::THROUGH_ACTORS == 0 {
            let zones = eye.world.actors[eye.world.actor_id(eye.node).index()].zones.as_ref();
            Some(zones.ok_or(ScriptError::MissingPart("zones"))?.rank)
        } else {
            None
        };
        Ok(eye.world.is_hidden(from, to, &between, Obstacles { scenery: eye.scenery_hides, actors }))
    }

    pub fn is_target_hidden(&self, eye: &Eye, from: Vec3) -> Result<bool> {
        self.is_hidden(eye, self.target, from)
    }

    /// The same for three lines around the one between the points.
    fn is_way_hidden(&self, eye: &Eye, from: Vec3, to: Vec3) -> Result<bool> {
        const LINES: i32 = 3;
        const WIDTH: f32 = 0.35;
        let axis = normalized(sub(to, from));
        let mut side = cross(axis, [0.0, 0.0, 1.0]);
        if side == [0.0; 3] {
            side = cross(axis, [1.0, 0.0, 0.0]);
        }
        let one = 1.0 / length_squared(side).sqrt();
        let mut side = side.map(|x| (one * Wide::from(x) * Wide::from(WIDTH)) as f32);
        let turn = Turn { angle: (Wide::from(TAU) / Wide::from(LINES)) as f32, axis };
        for _ in 0..LINES {
            // The width counts twice, so the lines are much nearer to each other than it says.
            let shift = scale(side, WIDTH);
            if self.is_hidden(eye, add(shift, from), add(shift, to))? {
                return Ok(true);
            }
            side = turn.apply(side);
        }
        Ok(false)
    }

    /// Whether a place is no good: too near to the target, or with something in between.
    pub fn is_bad(&self, eye: &Eye, place: Vec3, how: u8) -> Result<bool> {
        const BEHIND: f32 = 0.35;
        let v = sub(place, self.target);
        let distance = length_squared(v).sqrt();
        if Wide::from(self.settings.bound_distance_min) + Wide::from(MARGIN) > distance {
            return Ok(true);
        }
        if how & how::FROM_TARGET != 0 {
            let is_hidden = if how & how::WIDE == 0 {
                self.is_hidden(eye, self.target, place)?
            } else {
                // A little further than the place.
                let length = (distance + Wide::from(BEHIND)) as f32;
                let one = 1.0 / distance;
                let [x, y] = [v[0], v[1]].map(|x| length * (one * Wide::from(x)) as f32);
                let z = (Wide::from(length) * (one * Wide::from(v[2]))) as f32;
                self.is_way_hidden(eye, self.target, add([x, y, z], self.target))?
            };
            if is_hidden {
                return Ok(true);
            }
        }
        Ok(how & how::FROM_HERE != 0 && self.is_way_hidden(eye, self.here, place)?)
    }

    /// How much a place differs from what the camera wants: by its angles and a little by its distance.
    fn rate(&mut self, eye: &mut Eye, offset: Vec3) -> Result<f32> {
        const ALPHA: f32 = 0.01;
        const THETA: f32 = 0.1;
        const DISTANCE: f32 = 0.01;
        let settings = self.settings;
        let place = self.measure(eye, &settings, add(self.center, offset))?;
        let turn = Wide::from(TAU);
        let shorter = |angle: f32| if angle > PI { turn - Wide::from(angle) } else { angle.into() };
        // A slip of the original: past half a turn the angle becomes negative here.
        let slipped = if place.theta > PI { Wide::from(place.theta) - turn } else { place.theta.into() };
        let alpha = hundredths((shorter(eye.ideal.alpha) - shorter(place.alpha)) as f32) * Wide::from(ALPHA);
        let theta = hundredths((shorter(eye.ideal.theta) - slipped) as f32) * Wide::from(THETA);
        let distance = hundredths(eye.ideal.distance_min - place.distance) * Wide::from(DISTANCE);
        Ok((alpha + theta + distance * Wide::from(THETA)) as f32)
    }

    /// Places all around the target, the best first.
    fn candidates(&mut self, eye: &mut Eye, how: u8) -> Result<Vec<Candidate>> {
        const STEP: f32 = FRAC_PI_4;
        const HEIGHTS: [f32; 3] = [0.0, FRAC_PI_4, -FRAC_PI_4];
        let settings = eye.ideal;
        let halfway: &[f32] = if how & how::WIDE == 0 || eye.world.camera_habits & habit::NOT_HALFWAY != 0 {
            &[]
        } else if how & how::BETTER == 0 {
            &[0.5]
        } else {
            &[0.5, 0.33]
        };
        let distance = length_squared(sub(eye.ideal_goal, self.center)).sqrt() as f32;
        let mut other = Self::new(eye, settings)?;
        other.look_for_targets(eye)?;
        let state = std::mem::replace(&mut eye.camera.state, state::FREE);
        let mut offsets = vec![];
        let mut alpha = settings.alpha;
        for _ in 0..(TAU / STEP) as u32 {
            other.settings.alpha = positive(alpha);
            other.settings.waits |= waits::EXACT;
            for (i, theta) in std::iter::once(settings.theta).chain(HEIGHTS).enumerate() {
                other.settings.theta = theta;
                other.settle(eye)?;
                let offset = sub(other.goal, other.center);
                offsets.push(offset);
                if i == 0 {
                    let one = 1.0 / length_squared(offset).sqrt();
                    offsets.extend(halfway.iter().map(|part| {
                        let length = mul(distance, *part);
                        offset.map(|x| (one * Wide::from(x) * length) as f32)
                    }));
                }
            }
            alpha += STEP;
        }
        eye.camera.state = state;
        let mut all = vec![];
        for offset in offsets {
            all.push(Candidate { offset, rating: self.rate(eye, offset)? });
        }
        sort_like_windows(&mut all, |a, b| a.rating.total_cmp(&b.rating));
        Ok(all)
    }

    /// Looks for a place around the target from where the camera sees it. `how` says which are good enough.
    pub fn look_around(&mut self, eye: &mut Eye, how: u8) -> Result<Option<Found>> {
        const CLEARLY: f32 = 0.05;
        const SAME: f32 = 0.5;
        let is_better = how & how::BETTER != 0;
        let mut now = 0.0;
        if is_better {
            let from = if how & how::WIDE == 0 { self.goal } else { self.here };
            now = self.rate(eye, sub(from, self.center))?;
        }
        for (i, Candidate { offset, rating }) in self.candidates(eye, how)?.into_iter().enumerate() {
            let place = add(offset, self.target);
            if is_better {
                let gain = Wide::from(now) - Wide::from(rating);
                if rating >= now || gain < Wide::from(CLEARLY) || !self.is_past_aside(eye, place) {
                    continue;
                }
            }
            let nearest = Wide::from(self.settings.bound_distance_min) + Wide::from(MARGIN);
            if nearest > length_squared(offset).sqrt()
                || how & how::WIDE == 0 && is_near(place, self.goal, SAME)
                || (how & how::WIDE == 0 || is_better) && is_near(place, self.here, SAME)
            {
                continue;
            }
            let place = add(offset, self.center);
            if !self.is_bad(eye, place, how)? {
                return Ok(Some(if i == 0 { Found::Best(place) } else { Found::Other(place) }));
            }
        }
        Ok(None)
    }

    /// Whether a place is further away than the one where the camera stays aside; always, if it does not or if it has stood
    /// still for long.
    pub fn is_past_aside(&self, eye: &Eye, place: Vec3) -> bool {
        const FURTHER: Wide = 0.5;
        let camera = &eye.camera;
        if camera.state == state::FREE || !eye.is_shorter(camera.still_for, super::think::LONG) || camera.save_flags & flag::STAYS_ASIDE == 0 {
            return true;
        }
        let distance = |to: Vec3| length_squared(sub(to, camera.left_at)).sqrt();
        distance(camera.aside) + FURTHER < Wide::from(distance(place) as f32)
    }

    /// Distance and angles of a place, noted as a camera's wish.
    pub fn ask_for(&mut self, eye: &mut Eye, place: Vec3) -> Result<()> {
        let wanted: Settings = *eye.camera.wanted;
        let to = self.measure(eye, &wanted, place)?;
        let wanted = &mut eye.camera.wanted;
        [wanted.distance_min, wanted.distance_max] = [to.distance; 2];
        [wanted.alpha, wanted.theta] = [to.alpha, to.theta];
        Ok(())
    }
}

/// Sorts in the order of `qsort` in Windows: what is equal to each other can change places, and the camera takes the first.
fn sort_like_windows<T: Copy>(all: &mut [T], compare: impl Fn(&T, &T) -> Ordering + Copy) {
    const SHORT: usize = 8;
    let is_above = |all: &[T], a: usize, b: usize| compare(&all[a], &all[b]) == Ordering::Greater;
    if all.len() <= SHORT {
        // Again and again the largest goes to the end.
        for end in (1..all.len()).rev() {
            let largest = (1..=end).fold(0, |largest, i| if is_above(all, i, largest) { i } else { largest });
            all.swap(largest, end);
        }
        return;
    }
    let last = all.len() - 1;
    let (mut low, mut high) = (0, last);
    let mut middle = all.len() / 2;
    for (a, b) in [(low, middle), (low, high), (middle, high)] {
        if is_above(all, a, b) {
            all.swap(a, b);
        }
    }
    low += 1;
    high -= 1;
    loop {
        while low <= high && (low == middle || !is_above(all, low, middle)) {
            low += 1;
        }
        while high != middle && is_above(all, high, middle) {
            high -= 1;
        }
        if high < low {
            break;
        }
        all.swap(low, high);
        if high == middle {
            middle = low;
        }
        low += 1;
        high -= 1;
    }
    while high > 0 && (high == middle || compare(&all[high], &all[middle]) == Ordering::Equal) {
        high -= 1;
    }
    sort_like_windows(&mut all[..=high], compare);
    sort_like_windows(&mut all[low..], compare);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_every_length() {
        for count in 0..60usize {
            let numbers: Vec<usize> = (0..count).map(|i| i * 7919 % 13).collect();
            let mut sorted = numbers.clone();
            sort_like_windows(&mut sorted, |a, b| a.cmp(b));
            let mut expected = numbers;
            expected.sort_unstable();
            assert_eq!(sorted, expected);
        }
    }
}
