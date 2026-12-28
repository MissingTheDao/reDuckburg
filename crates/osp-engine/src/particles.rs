//! Particle emitters: when, how many, from which shape and how fast.

use crate::math::{Vec3, Wide};
use crate::random::Random;
use crate::transform::Transform;
use osp_image::{orig_enum, orig_struct};

orig_enum! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum When: u8 { Never = 0, Always = 1, Chance = 2, Interval = 3 }
}
orig_enum! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum HowMany: u8 { Fixed = 0, Range = 1 }
}
orig_enum! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Shape: u8 { Point = 0, Triangle = 1, Tetrahedron = 2 }
}
orig_enum! {
    /// How far new particles follow the emitter's transform.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Follow: u8 {
        /// Velocity and position are turned, the position is not moved.
        Turn = 0,
        /// The position is moved, nothing is turned.
        Move = 1,
        Full = 2,
    }
}
orig_enum! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Life: u8 { Endless = 0, Fixed = 1, Range = 2 }
}

orig_struct! {
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Emitter: 0x68 {
        0x00 when: When,
        0x04 chance: f32,
        /// For `Interval`, in calls: how many before the first, the distance between two, the calls so far.
        0x08 delay: i16,
        0x0a interval: i16,
        0x0c calls: i16,
        0x0e how_many: HowMany,
        0x10 count: i16,
        0x12 least: i16,
        0x14 most: i16,
        0x16 shape: Shape,
        0x17 follow: Follow,
        0x18 corners: [Vec3; 3],
        0x3c direction: Vec3,
        0x48 fourth_corner: Vec3,
        0x54 speed: f32,
        /// Added to each component of the velocity, both ways.
        0x58 spread: f32,
        0x5c life: Life,
        0x60 shortest: f32,
        0x64 longest: f32,
    }
}

/// End of something that does not end.
pub const NEVER: f32 = 3.402_822e38;
/// Channel of the random table.
const CHANNEL: usize = 0;

/// One picture of a sprite's animation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// The original's number of the texture.
    pub texture: u32,
    /// Negative: for ever.
    pub duration: f32,
    /// A new sprite starts with the first frame whose limit is above a random number from 0 to 100.
    pub start_limit: i8,
    pub next: u8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub ends: f32,
    /// Where the line's other end is.
    pub tail: Vec3,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sprite {
    pub ends: f32,
    pub shown: Option<Shown>,
    pub spin: Option<[i8; 2]>,
}

/// The animation frame of a sprite.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    pub texture: u32,
    pub ends: f32,
    pub next: Option<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Look {
    Points,
    Lines(Vec<Line>),
    Sprites { sprites: Vec<Sprite>, frames: Vec<Frame>, spinning: bool },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Particle {
    pub position: Vec3,
    pub velocity: Vec3,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Swarm {
    pub capacity: i16,
    pub particles: Vec<Particle>,
    /// One entry per particle for lines and sprites.
    pub look: Look,
}

impl Emitter {
    /// Whether this call emits. Counts the call.
    pub fn is_due(&mut self, random: &mut Random) -> bool {
        match self.when {
            When::Never => false,
            When::Always => true,
            When::Chance => random.real(CHANNEL, 0.0, 1.0) < Wide::from(self.chance),
            When::Interval if self.calls < self.delay => {
                self.calls += 1;
                false
            }
            When::Interval => {
                self.calls = ((i32::from(self.calls) + 1) % i32::from(self.interval)) as i16;
                true
            }
        }
    }

    pub fn amount(&self, random: &mut Random) -> i16 {
        match self.how_many {
            HowMany::Fixed => self.count,
            HowMany::Range => random.integer(CHANNEL, self.least.into(), self.most.into()) as i16,
        }
    }

    /// `look` only decides the order in which the original adds up the position.
    fn particle(&self, random: &mut Random, at: &Transform, look: &Look) -> Particle {
        let push: Vec3 = std::array::from_fn(|_| random.real(CHANNEL, -self.spread, self.spread) as f32);
        let mut velocity = std::array::from_fn(|i| {
            (Wide::from(self.direction[i]) * Wide::from(self.speed) + Wide::from(push[i])) as f32
        });
        let mut position = self.start(random, look);
        match self.follow {
            Follow::Turn => {
                velocity = at.direction(velocity);
                position = at.direction(position);
            }
            Follow::Move => position = std::array::from_fn(|i| at.position[i] + position[i]),
            Follow::Full => {
                velocity = at.direction(velocity);
                position = at.point(position);
            }
        }
        Particle { position, velocity }
    }

    /// A random place in the shape.
    fn start(&self, random: &mut Random, look: &Look) -> Vec3 {
        let mut draw = || random.real(CHANNEL, 0.0, 1.0);
        let [a, b, c] = self.corners;
        // Terms in the order in which they are added.
        let sum = |i: usize, terms: &[(Vec3, Wide)], order: &[usize]| {
            order.iter().map(|&t| Wide::from(terms[t].0[i]) * terms[t].1).reduce(|x, y| x + y).unwrap_or(0.0) as f32
        };
        match self.shape {
            Shape::Point => a,
            Shape::Triangle => {
                let u = Wide::from(draw() as f32);
                let v = draw();
                let terms = [(a, 1.0 - u - v), (b, u), (c, v)];
                let z: &[usize] = match look {
                    Look::Points => &[2, 0, 1],
                    Look::Lines(_) => &[2, 1, 0],
                    Look::Sprites { .. } => &[0, 1, 2],
                };
                [sum(0, &terms, &[2, 1, 0]), sum(1, &terms, &[2, 1, 0]), sum(2, &terms, z)]
            }
            Shape::Tetrahedron => {
                let u = Wide::from(draw() as f32);
                let v = Wide::from(draw() as f32);
                let w = draw();
                let terms = [(a, 1.0 - u - v - w), (b, u), (c, v), (self.fourth_corner, w)];
                let (xy, z): (&[usize], &[usize]) = match look {
                    Look::Points => (&[3, 2, 1, 0], &[3, 2, 0, 1]),
                    Look::Lines(_) => (&[3, 2, 1, 0], &[3, 2, 1, 0]),
                    Look::Sprites { .. } => (&[3, 1, 2, 0], &[3, 0, 1, 2]),
                };
                [sum(0, &terms, xy), sum(1, &terms, xy), sum(2, &terms, z)]
            }
        }
    }

    fn end_of_life(&self, random: &mut Random, now: f32) -> f32 {
        match self.life {
            Life::Endless => NEVER,
            Life::Fixed => self.shortest + now,
            Life::Range => (random.real(CHANNEL, self.shortest, self.longest) + Wide::from(now)) as f32,
        }
    }
}

impl Swarm {
    /// Adds what the emitter gives now. `density` scales the amount.
    pub fn emit(&mut self, emitter: &mut Emitter, at: &Transform, now: f32, density: f32, random: &mut Random) {
        if !emitter.is_due(random) {
            return;
        }
        let amount = ((emitter.amount(random) as Wide) * Wide::from(density)) as i32 as i16;
        let free = i32::from(self.capacity) - self.particles.len() as i32;
        for _ in 0..i32::from(amount).min(free) {
            let new = emitter.particle(random, at, &self.look);
            self.particles.push(new);
            match &mut self.look {
                Look::Points => {}
                Look::Lines(lines) => {
                    let ends = emitter.end_of_life(random, now);
                    lines.push(Line { ends, tail: new.position });
                }
                Look::Sprites { sprites, frames, spinning } => {
                    let ends = emitter.end_of_life(random, now);
                    let mut spin = || random.integer(CHANNEL, 0, 9) as i8 - 4;
                    let spin = spinning.then(|| [spin(), spin()]);
                    let shown = first_frame(frames, random).map(|f| Shown {
                        texture: f.texture,
                        ends: if f.duration >= 0.0 { now + f.duration } else { NEVER },
                        next: (f.duration >= 0.0).then_some(f.next),
                    });
                    sprites.push(Sprite { ends, shown, spin });
                }
            }
        }
    }
}

fn first_frame<'a>(frames: &'a [Frame], random: &mut Random) -> Option<&'a Frame> {
    if frames.is_empty() {
        return None;
    }
    let n = random.integer(CHANNEL, 0, 100) as i8;
    frames.iter().find(|f| f.start_limit > n)
}
