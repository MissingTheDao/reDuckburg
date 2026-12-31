//! The effects that scripts start, by their numbers. Only those that a level uses.

use super::*;
use crate::sound::Dice;

/// Makes the particles of one effect.
struct Maker<'a> {
    effects: &'a mut Effects,
    dice: &'a mut Dice,
    /// Seconds.
    now: f32,
    picture: Option<Id<Picture>>,
}

const STILL: Manner = Manner {
    motion: Motion::No,
    growth: Growth::No,
    fade: Fade::No,
    look: Look::Facing,
    is_timed: false,
    splashes: false,
    is_crowd: false,
};

const BLAST: Manner = Manner { growth: Growth::Faster, fade: Fade::Fastest, ..STILL };
const SPLINTER: Manner = Manner { motion: Motion::Falls, growth: Growth::Shrinks, fade: Fade::Slow, ..STILL };
const SHARD: Manner = Manner { motion: Motion::FallsFast, growth: Growth::Flickers, fade: Fade::Medium, ..STILL };
const JET: Manner = Manner { motion: Motion::Slows, fade: Fade::Medium, ..STILL };
const PUFF_OF_BRAWL: Manner = Manner { motion: Motion::Straight, growth: Growth::Slow, fade: Fade::Slowest, ..STILL };
const PUFF_OF_RING: Manner = Manner { motion: Motion::Straight, growth: Growth::Fast, fade: Fade::Medium, ..STILL };

/// Sizes and heights when the rain has come down.
const RINGS: Manner = Manner { growth: Growth::Fast, fade: Fade::Medium, look: Look::Flat, ..STILL };

impl World {
    /// Starts an effect. What `position`, `way` and `size` mean depends on the effect.
    pub fn start_effect(&mut self, number: u32, position: Vec3, way: Vec3, picture: Option<Id<Picture>>, size: f32) {
        let now = seconds(self.clock.now) as f32;
        let mut maker = Maker { effects: &mut self.effects, dice: &mut self.sound.dice, now, picture };
        if !maker.start(number, position, way, size) {
            *self.minds.unknown.entry(("effect", number)).or_default() += 1;
        }
    }
}

/// What a new effect stands for, as far as somebody could feel it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Impact {
    Blast,
    /// Wood that breaks.
    Splinters,
    /// Something heavy comes down: dust all around it.
    Stomp,
    /// Donald and somebody else in a cloud.
    Brawl,
    /// Shards fly: from a magic book beside Donald, or from a boss that was hit.
    Shards,
    /// Light from what Donald has just got.
    Light,
}

impl World {
    /// Everything of this kind that began in the last step, and where. One effect can be there several times.
    pub fn impacts(&self) -> impl Iterator<Item = (Impact, Vec3)> + '_ {
        // The clock goes on between the scripts and the effects, so what is new has the time from before this step.
        const ROUNDING: f32 = 0.001;
        let since = self.effects.last_step - self.effects.step - ROUNDING;
        self.effects.particles.iter().filter(move |p| p.began >= since).filter_map(|p| match p.manner {
            BLAST => Some((Impact::Blast, p.start)),
            SPLINTER => Some((Impact::Splinters, p.start)),
            // Each puff goes outwards by as much as it is away from the middle.
            PUFF_OF_RING => Some((Impact::Stomp, [p.start[0] - p.way[0], p.start[1] - p.way[1], p.start[2]])),
            PUFF_OF_BRAWL => Some((Impact::Brawl, p.start)),
            SHARD => Some((Impact::Shards, p.start)),
            JET => Some((Impact::Light, p.start)),
            _ => None,
        })
    }
}

impl Maker<'_> {
    /// A random part of `span`, not yet rounded.
    fn part(&mut self, span: Wide) -> Wide {
        Wide::from(self.dice.roll()) * span * Wide::from(SHARE)
    }

    /// From `least` to `least + span`.
    fn between(&mut self, least: f32, span: f32) -> f32 {
        (self.part(span.into()) + Wide::from(least)) as f32
    }

    /// The original also gives most particles a random number that nothing looks at.
    fn unused(&mut self) {
        self.dice.roll();
    }

    fn make(&mut self, manner: Manner, position: Vec3, way: Vec3, limit: f32, size: [f32; 2]) -> Option<&mut Particle> {
        let effects = &mut *self.effects;
        if effects.particles.len() == MOST_PARTICLES || manner.is_crowd && effects.crowd == MOST_OF_CROWD {
            return None;
        }
        effects.crowd += usize::from(manner.is_crowd);
        let mut new = Particle {
            manner,
            is_over: false,
            began: self.now,
            picture_began: effects.shown_pictures as i32,
            start: position,
            position,
            way,
            size,
            limit,
            picture: self.picture,
            opacity: 255.0,
        };
        if manner == RINGS {
            // The original gives the rings their limit as their opacity: that is what makes them fade.
            new.opacity = way[0];
        }
        if manner.motion == Motion::Pieces {
            const NINTH: f32 = 0.111_111_11;
            new.limit = 0.0;
            new.start = std::array::from_fn(|i| {
                ((Wide::from(way[i]) - Wide::from(position[i])) * Wide::from(NINTH)) as f32
            });
        }
        effects.particles.push(new);
        effects.particles.last_mut()
    }

    /// False if the number is not known, and what the original makes of a number that it does not know stood in for it.
    fn start(&mut self, number: u32, at: Vec3, way: Vec3, size: f32) -> bool {
        let square = |s: f32| [s, s];
        match number {
            1 => {
                self.make(Manner { is_timed: true, ..STILL }, at, way, 2.0, square(size + 1.0));
            }
            5 => self.dust(at, size),
            // Rings of the rain on the ground, and the picture that its drops become.
            7 | 777 => self.rings(number, at, way, size),
            9 => {
                let first = self.between(0.5, 0.3);
                let shrinks = Manner { growth: Growth::Shrinks, fade: Fade::Fast, ..STILL };
                self.make(shrinks, at, way, size, square(first));
                for _ in 0..8 {
                    let way = [self.between(-2.0, 4.0), self.between(-2.0, 4.0), self.between(-0.2, 6.2)];
                    let s = self.between(0.19, 0.16);
                    self.make(Manner { motion: Motion::Falls, fade: Fade::Medium, ..STILL }, at, way, size, square(s));
                }
            }
            11 | 711 => self.ring_of_puffs(at, way[0], way[1] as i32, number == 711, size),
            15 => self.jet(at, way, size),
            20 => {
                let square_length = mul(way[1], way[1]) + mul(way[2], way[2]) + mul(way[0], way[0]);
                if square_length > Wide::from(0.001f32) {
                    let s = 1.0 / square_length.sqrt();
                    let way = way.map(|x| (s * Wide::from(x)) as f32);
                    let flash = Manner { growth: Growth::Faster, fade: Fade::Faster, look: Look::Along, ..STILL };
                    self.make(flash, at, way, size, [0.5; 2]);
                }
            }
            // From somewhere around the place into it.
            23 => {
                let s = self.between(0.1, 0.050_000_004);
                let from = at.map(|x| (self.part(2.0) - 1.0 + Wide::from(x)) as f32);
                self.make(Manner { motion: Motion::Home, ..STILL }, from, at, size, square(s));
            }
            // Beside the place, to the left or right of the way: what a fireball leaves behind.
            33 => {
                let aside = self.part((size + size).into()) - Wide::from(size);
                let from = [
                    (Wide::from(at[0]) - aside * Wide::from(way[1])) as f32,
                    (aside * Wide::from(way[0]) + Wide::from(at[1])) as f32,
                    at[2],
                ];
                self.make(Manner { fade: Fade::Medium, ..STILL }, from, way, 2.0, [2.0; 2]);
            }
            39 => {
                let glow = Manner { growth: Growth::Slow, fade: Fade::Slowest, look: Look::Standing, ..STILL };
                self.make(glow, at, way, 0.01, square(way[1] * 0.5));
            }
            42 => {
                self.unused();
                let s = self.between(0.2, 0.6);
                let mut from = at;
                for x in &mut from[..2] {
                    *x = (self.part(2.0) - 1.0 + Wide::from(*x)) as f32;
                }
                let way = [self.between(-0.2, 0.4), self.between(-0.2, 0.4), self.between(1.0, 1.0)];
                let bubble = Manner { motion: Motion::Straight, growth: Growth::Slow, ..STILL };
                self.make(bubble, from, way, 0.01, square(s));
            }
            45 => self.splinters(at, size),
            // Two that grow: one at the place, one somewhere around it.
            46 => {
                let grows = Manner { growth: Growth::Slow, ..STILL };
                let half = mul(size, 0.5) as f32;
                self.make(grows, at, way, 0.01, square(half));
                let least = mul(size, -2.0) as f32;
                let span = (Wide::from(size + size) - Wide::from(least)) as f32;
                let from = [
                    (self.part(span.into()) + Wide::from(least) + Wide::from(at[0])) as f32,
                    (self.part(span.into()) + Wide::from(least) + Wide::from(at[1])) as f32,
                    at[2],
                ];
                self.make(grows, from, way, 0.01, square(half));
            }
            47 => {
                self.make(BLAST, at, way, 0.01, square(size));
            }
            50 => {
                self.effects.wind = at;
                self.effects.bar_back = self.picture;
            }
            52 => self.snow(at, way),
            55 => {
                let puff = Manner { motion: Motion::Straight, fade: Fade::Medium, ..STILL };
                self.burst(puff, (way[1] as i32).wrapping_add(1) as u32, at, size, way[0]);
            }
            // Drops that jump up from the rain.
            60 => {
                let drop = Manner { motion: Motion::Falls, fade: Fade::Slowest, splashes: true, ..STILL };
                for _ in 0..10 {
                    let way = [self.between(-3.0, 6.0), self.between(-3.0, 6.0), self.between(2.0, 4.0)];
                    let s = self.between(0.03, 0.020_000_001);
                    self.make(drop, at, way, at[2], square(s));
                }
            }
            62 => {
                let spark = Manner { motion: Motion::Straight, is_timed: true, ..STILL };
                for _ in 0..10 {
                    let way = [self.between(-1.0, 2.0), self.between(-1.0, 2.0), 0.0];
                    let s = self.between(0.01, 0.09);
                    let lasts = self.between(1.0, 2.0);
                    self.make(spark, at, way, lasts, square(s));
                }
            }
            69 => self.lightning(at, way),
            105 | 700 => {
                let (count, s) = if number == 700 { (5, 0.4) } else { ((way[1] as i32).wrapping_add(1) as u32, way[0]) };
                self.burst(SHARD, count, at, size, s);
            }
            110 => {
                let dark = self.make(Manner { motion: Motion::Rectangle, ..STILL }, at, way, size, [1.0; 2]);
                if let Some(dark) = dark {
                    dark.opacity = size;
                }
            }
            175 => self.trail(at, way, size),
            120 => self.effects.set_bar(size as i32, at, way, self.picture),
            125 => self.effects.set_panel(size as i32, at, way, self.picture),
            // Ends another effect in a version that had it.
            260 => {}
            770 => {
                self.unused();
                for i in -2..3 {
                    let i = i as f32;
                    let s = ((0.5 - mul(i, -0.2)) * 0.7) as f32;
                    let from = [
                        (self.part(1.2f32.into()) - Wide::from(0.6f32) + Wide::from(at[0])) as f32,
                        (self.part(1.2f32.into()) - Wide::from(0.6f32) + Wide::from(at[1])) as f32,
                        (self.part(0.399_999_98f32.into()) + Wide::from(1.2f32) + Wide::from(at[2])) as f32,
                    ];
                    let smoke = Manner { growth: Growth::Shrinks, is_timed: true, ..STILL };
                    let lasts = (0.5 - mul(i, 0.2)) as f32;
                    self.make(smoke, from, way, lasts, square(s));
                }
            }
            // The original has the same for a number that it does not know: 262 is one.
            _ => {
                self.make(Manner { is_timed: true, ..STILL }, at, way, 2.0, [1.0; 2]);
                return number == 262;
            }
        }
        true
    }

    /// Four puffs at one's feet.
    fn dust(&mut self, at: Vec3, size: f32) {
        let z = (Wide::from(at[2]) + Wide::from(0.6f32)) as f32;
        let puffs: [(f32, f32, Vec3, [f32; 2]); 4] = [
            (0.5, 0.8, [1.0, 0.56, -0.53], [0.8, 0.8]),
            (-0.5, 1.5, [-0.5, -0.98, 0.23], [0.5, 0.6]),
            (0.5, -0.5, [0.5, 0.16, 0.13], [0.3, 0.3]),
            (-0.5, 0.0, [1.0, -0.29, -0.63], [1.0, 1.0]),
        ];
        for (y, up, way, s) in puffs {
            self.unused();
            self.make(PUFF_OF_BRAWL, [at[0], at[1] + y, z + up], way, size, s);
        }
    }

    fn rings(&mut self, number: u32, at: Vec3, way: Vec3, size: f32) {
        self.effects.splash = self.picture;
        if self.effects.next_rings == 0.0 {
            self.effects.next_rings = self.now;
        }
        if self.now < self.effects.next_rings {
            return;
        }
        self.effects.next_rings = self.now + 0.2;
        let strength = if way[0] > 300.0 { 250.0 } else { way[0] };
        let way = [strength, way[1], way[2]];
        if number == 7 {
            self.make(RINGS, at, way, strength, [way[2]; 2]);
            return;
        }
        // Many small ones in a rectangle around the place.
        let mut i = 0;
        while (i as f32) < size {
            let mut from = at;
            for (x, reach) in from.iter_mut().zip([way[1], way[2]]) {
                let least = Wide::from(-reach);
                *x = (self.part(Wide::from(reach) - least) + least + Wide::from(*x)) as f32;
            }
            // In double precision, unlike everything else.
            let s = (Wide::from(self.dice.roll()) * 0.005 * 3.051_850_947_599_719e-5 + 0.005) as f32;
            self.make(Manner { growth: Growth::Slow, ..RINGS }, from, way, strength, [s; 2]);
            i += 1;
        }
    }

    fn ring_of_puffs(&mut self, at: Vec3, radius: f32, count: i32, is_timed: bool, size: f32) {
        // The original's circle is not quite one.
        #[expect(clippy::approx_constant)]
        const CIRCLE: f32 = 6.28;
        let puff = Manner { is_timed, ..PUFF_OF_RING };
        for i in 0..count {
            let (sin, cos) = sin_cos(mul(i as f32, CIRCLE) / Wide::from(count as f32));
            self.unused();
            let from = [
                (Wide::from(at[0]) + mul(cos, radius)) as f32,
                (mul(sin, radius) + Wide::from(at[1])) as f32,
                at[2],
            ];
            let s = self.between(0.2, 1.0);
            self.make(puff, from, [cos * radius, sin * radius, 1.53], size, [s; 2]);
        }
    }

    fn jet(&mut self, at: Vec3, way: Vec3, size: f32) {
        for _ in 0..8 {
            self.unused();
            let ahead = self.between(-0.5, 1.3);
            let speed = ((self.part(1.7f32.into()) + 0.5) * Wide::from(size)) as f32;
            let s = self.between(0.8, 0.7);
            let from = std::array::from_fn(|i| (mul(ahead, way[i]) + Wide::from(at[i])) as f32);
            self.make(JET, from, way.map(|x| speed * x), speed, [s; 2]);
        }
    }

    fn splinters(&mut self, at: Vec3, size: f32) {
        let wide = Wide::from(size);
        let [least, least_up, least_size] = [-2.0, -0.2, 0.8].map(|s: f32| size * s);
        let span = (wide + wide - Wide::from(least)) as f32;
        let span_up = (wide * 6.0 - Wide::from(least_up)) as f32;
        let span_size = (mul(size, 0.16) - Wide::from(least_size)) as f32;
        for _ in 0..9 {
            let way = [self.between(least, span), self.between(least, span), self.between(least_up, span_up)];
            let s = self.between(least_size, span_size);
            self.make(SPLINTER, at, way, size, [s; 2]);
        }
    }

    /// One flake somewhere in front of the eye, where the eye and the wind go.
    fn snow(&mut self, at: Vec3, way: Vec3) {
        let wind = self.effects.wind;
        let (mut from, mut drift) = (at, way);
        for i in 0..3 {
            let ahead = mul(way[i], -4.0) + mul(wind[i], -0.3);
            from[i] = (self.part(8.0) - 4.0 - ahead + Wide::from(at[i])) as f32;
            drift[i] = (self.part(0.4f32.into()) - Wide::from(0.2f32) + Wide::from(wind[i])) as f32;
        }
        let s = self.between(0.4, 0.049_999_982);
        let flake = Manner {
            motion: Motion::Straight,
            growth: Growth::No,
            fade: Fade::No,
            look: Look::Facing,
            is_timed: true,
            splashes: false,
            is_crowd: true,
        };
        self.make(flake, from, drift, 1.0, [s; 2]);
    }

    /// Particles in all directions, at most as fast as `speed` along each axis.
    fn burst(&mut self, manner: Manner, count: u32, at: Vec3, speed: f32, size: f32) {
        let least = -speed;
        let span = (Wide::from(speed) - Wide::from(least)) as f32;
        for _ in 0..count {
            let way = std::array::from_fn(|_| self.between(least, span));
            self.make(manner, at, way, 1.0, [size; 2]);
        }
    }

    /// Three bolts to one's hand from somewhere around it.
    fn lightning(&mut self, at: Vec3, way: Vec3) {
        // From the middle of a figure that looks along `way` to its hand.
        let moved = |x: f32, by: f32, s: f32| (Wide::from(x) - mul(by, s)) as f32;
        let mut hand = [moved(at[0], way[0], -0.13), moved(at[1], way[1], -0.13), 0.0];
        hand[2] = (Wide::from(at[2]) - mul(way[2], -0.1) + Wide::from(0.2f32)) as f32;
        hand[1] = moved(hand[1], -way[0], -0.3);
        hand[0] = moved(hand[0], way[1], -0.3);
        for _ in 0..3 {
            let start = hand.map(|x| (self.part(3.0) - 1.5 + Wide::from(x)) as f32);
            let bolt = Manner { fade: Fade::Fastest, look: Look::Beam, ..STILL };
            if let Some(bolt) = self.make(bolt, hand, way, 0.1, [5.0; 2]) {
                bolt.start = start;
            }
        }
    }

    /// Twelve that run together from a disc around the end of the way to its beginning.
    fn trail(&mut self, at: Vec3, end: Vec3, size: f32) {
        if size == 0.0 {
            return;
        }
        let along: Vec3 = std::array::from_fn(|i| end[i] - at[i]);
        let mut square_length = 0.0;
        for i in 0..3 {
            let d = Wide::from(end[i]) - Wide::from(at[i]);
            square_length += d * d;
        }
        if square_length == 0.0 {
            return;
        }
        let s = 1.0 / square_length.sqrt();
        let (one, other) = sides_of(along.map(|x| (s * Wide::from(x)) as f32));
        let radius = size * 0.5;
        for _ in 0..12 {
            let mut out = [0.0f32; 3];
            let mut square_length = 0.0f32;
            for i in 0..3 {
                let first = ((self.part(16.0) - 8.0) * Wide::from(other[i])) as f32;
                let both = (self.part(16.0) - 8.0) * Wide::from(one[i]) + Wide::from(first);
                square_length = (both * both + Wide::from(square_length)) as f32;
                out[i] = both as f32;
            }
            if square_length != 0.0 {
                let s = 1.0 / Wide::from(square_length).sqrt() * Wide::from(radius);
                out = std::array::from_fn(|i| (s * Wide::from(out[i]) + Wide::from(end[i])) as f32);
            }
            let s = self.between(0.05, 0.25);
            self.make(Manner { motion: Motion::Pieces, ..STILL }, out, at, 2.0, [s; 2]);
        }
    }
}
