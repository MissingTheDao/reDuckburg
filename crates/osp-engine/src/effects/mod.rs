//! What scripts show besides the scene: particles, bars and pictures on the screen, and lines of text.
//!
//! A script starts an effect by its number and forgets it. What it left behind moves in every step until it is over.

pub mod backcloth;
mod draw;
mod overlay;
mod prompts;
mod start;
mod wave;

use crate::look::Elapsed;
use crate::math::*;
use crate::world::World;
use osp_image::{Field, Id, Image, LayoutError, Link, OrigLayout};
pub use draw::Looks;
pub use overlay::*;
pub use prompts::*;
pub use start::Impact;
pub use wave::Wave;

/// A picture that effects show. It can be a sequence of pictures.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    /// How many seconds each picture of a sequence is shown. Empty for one that stays as it is.
    lengths: Vec<f32>,
    pub slide: Slide,
}

/// How the texture of a surface moves over it, where a script last put it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Slide {
    pub shift: [f32; 2],
    /// Per picture of the display.
    pub speed: [f32; 2],
    /// 1: it moves.
    pub moves: u32,
}

/// Where the original has [`Slide`].
const SLIDE: u32 = 0x4c;

impl OrigLayout for Picture {
    const SIZE: u32 = 0x78;
    const FIELDS: &'static [Field] = &[];

    fn from_image(image: &Image, at: u32, link: &mut Link) -> Result<Self, LayoutError> {
        const FIRST: u32 = 0x64;
        const COUNT: u32 = 0x6c;
        const STANDS: u32 = 0x74;
        let mut lengths = vec![];
        let [stands] = image.read(at + STANDS)?;
        if i32::from_image(image, at + COUNT, link)? > 1 && stands == 0 {
            let mut entry = u32::from_image(image, at + FIRST, link)?;
            while entry != 0 {
                let [_, length, next] = <[u32; 3]>::from_image(image, entry, link)?;
                lengths.push(f32::from_bits(length));
                entry = next;
            }
        }
        let slide = Slide {
            shift: OrigLayout::from_image(image, at + SLIDE, link)?,
            speed: OrigLayout::from_image(image, at + SLIDE + 8, link)?,
            moves: OrigLayout::from_image(image, at + SLIDE + 0x10, link)?,
        };
        Ok(Self { lengths, slide })
    }

    /// Only how it slides ever changes.
    fn to_image(&self, image: &mut Image, at: u32, link: &Link) -> Result<(), LayoutError> {
        let Slide { shift, speed, moves } = self.slide;
        [shift, speed].to_image(image, at + SLIDE, link)?;
        moves.to_image(image, at + SLIDE + 0x10, link)
    }
}

impl Picture {
    /// Which picture of a sequence is shown that began at `began`, and whether it is at its end.
    ///
    /// Both times are in pictures of the display, as is the unit of the original; `rate` is how many of them a second has.
    pub fn at(&self, began: f32, now: f32, rate: f32) -> (usize, bool) {
        let mut time = began;
        for (i, length) in self.lengths.iter().enumerate() {
            let length = mul(*length, rate);
            if length >= Wide::from(now) - Wide::from(time) {
                return (i, false);
            }
            time = (length + Wide::from(time)) as f32;
        }
        (self.lengths.len().saturating_sub(1), !self.lengths.is_empty())
    }
}

/// How a particle moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    No,
    /// Always on along its way.
    Straight,
    Falls,
    FallsFast,
    /// The way gets shorter along all three axes and turns round.
    Slows,
    /// Towards the place that `way` is.
    Home,
    /// To the place that `way` is in nine equal pieces.
    Pieces,
    /// Not a particle: a dark rectangle on the screen, in hundredths of it, for one picture.
    Rectangle,
}

/// How a particle's size changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Growth {
    No,
    Slow,
    Fast,
    Faster,
    Shrinks,
    /// Has another size in every step.
    Flickers,
}

/// How fast a particle fades away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fade {
    No,
    Slowest,
    Slow,
    Medium,
    Fast,
    Faster,
    Fastest,
}

/// How a particle's picture is put into the scene.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// Faces the eye.
    Facing,
    /// The same, but it stands on its place instead of having it in the middle.
    Standing,
    /// Lies flat.
    Flat,
    /// Its back is turned along the way.
    Along,
    /// Two crossed strips from where it started to where it is.
    Beam,
}

/// What a particle does by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Manner {
    pub motion: Motion,
    pub growth: Growth,
    pub fade: Fade,
    pub look: Look,
    /// Is over after `limit` seconds.
    pub is_timed: bool,
    /// Becomes a splash at the height `limit`.
    pub splashes: bool,
    /// Only so many of these are there at once.
    pub is_crowd: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Particle {
    pub manner: Manner,
    /// Goes away with the next step.
    pub is_over: bool,
    /// In seconds, and in whole pictures of the display.
    pub began: f32,
    pub picture_began: i32,
    pub start: Vec3,
    pub position: Vec3,
    pub way: Vec3,
    /// Half its width and height.
    pub size: [f32; 2],
    /// Seconds or a height, see [`Manner`]. For [`Motion::Pieces`] how many are done.
    pub limit: f32,
    pub picture: Option<Id<Picture>>,
    /// Up to 255.
    pub opacity: f32,
}

const MOST_PARTICLES: usize = 150;
const MOST_OF_CROWD: usize = 35;

#[derive(Clone, Debug, PartialEq)]
pub struct Effects {
    pub pictures: Vec<Picture>,
    pub particles: Vec<Particle>,
    /// How many particles are [`Manner::is_crowd`].
    pub crowd: usize,
    /// Time of the last step in seconds, 0 before the first.
    pub last_step: f32,
    /// Its length.
    pub step: f32,
    /// How many pictures of the display there were.
    pub shown_pictures: f32,
    /// What drops become. The last rain sets it.
    pub splash: Option<Id<Picture>>,
    /// When the next rings of rain may come.
    pub next_rings: f32,
    /// What snow drifts with, and the picture behind the bars.
    pub wind: Vec3,
    pub bar_back: Option<Id<Picture>>,
    /// Scripts hide the scene for a menu. The particles go when that begins and when it ends.
    pub hides_scene: bool,
    /// As it was in the last step.
    pub hid_scene: bool,
    pub bars: [Bar; 8],
    pub panels: [Panel; 35],
    pub lines: [Line; 50],
    /// File name of a picture behind all that is on the display. It covers the scene.
    pub picture_behind: Option<Vec<u8>>,
    pub texts: Vec<Text>,
    /// Those that functions of scripts give back. Every kind of answer has one, which the next answer overwrites.
    pub answers: [Option<Id<Text>>; Answer::COUNT],
    pub trembles: Trembling,
    /// How it does.
    pub wave: Wave,
    /// The pictures of the letters, from the space on. Every alphabet has its own hundreds.
    pub alphabets: Vec<Option<Id<Picture>>>,
}

/// The functions that give back a text of their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    DateOfGame,
    LettersOfGame,
    RestOfGame,
    ScreenSize,
}

impl Answer {
    pub const COUNT: usize = 4;
}

/// What is drawn as if under water.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Trembling {
    #[default]
    Nothing,
    /// What has not the uppermost bit of [`crate::scene::SceneNode::drawing`].
    Unmarked,
    /// Only what has it.
    Marked,
    Everything,
}

impl Effects {
    /// The wave, if something with these flags of [`crate::scene::SceneNode::drawing`] trembles now.
    pub fn wave_for(&self, drawing: u32) -> Option<Wave> {
        const MARK: u32 = 1 << 31;
        let trembles = match self.trembles {
            Trembling::Nothing => false,
            Trembling::Unmarked => drawing & MARK == 0,
            Trembling::Marked => drawing & MARK != 0,
            Trembling::Everything => true,
        };
        trembles.then_some(self.wave)
    }
}

impl Trembling {
    pub fn from_number(n: u8) -> Self {
        match n {
            1 => Self::Unmarked,
            2 => Self::Marked,
            3 => Self::Everything,
            _ => Self::Nothing,
        }
    }
}

impl Default for Effects {
    fn default() -> Self {
        Self {
            pictures: vec![],
            particles: vec![],
            crowd: 0,
            last_step: 0.0,
            step: 0.0,
            shown_pictures: 0.0,
            splash: None,
            next_rings: 0.0,
            wind: [0.0; 3],
            bar_back: None,
            hides_scene: false,
            hid_scene: false,
            bars: [Bar::default(); 8],
            panels: [Panel::default(); 35],
            lines: [Line::default(); 50],
            texts: vec![],
            answers: [None; Answer::COUNT],
            trembles: Trembling::Nothing,
            wave: Wave::default(),
            picture_behind: None,
            alphabets: vec![],
        }
    }
}

/// Seconds, not yet rounded.
fn seconds(milliseconds: u32) -> Wide {
    Wide::from(milliseconds) * Wide::from(0.001f32)
}

impl World {
    /// Lets everything go on that effects have on the screen.
    ///
    /// The original does this while it draws: the particles once for every view.
    pub fn step_effects(&mut self, by: Elapsed) {
        self.effects.shown_pictures += by.pictures;
        self.effects.wave.advance(self.clock.step);
        self.step_particles(by.rate);
        self.effects.step_lines(self.play.is_paused);
    }

    /// `rate`: pictures of the display per second.
    fn step_particles(&mut self, rate: f32) {
        let exact = seconds(self.clock.now);
        let now = exact as f32;
        let Self { effects, sound, .. } = self;
        let last = std::mem::replace(&mut effects.last_step, now);
        effects.step = 0.0;
        if last == 0.0 {
            return;
        }
        effects.step = (exact - Wide::from(last)) as f32;
        if effects.hides_scene != effects.hid_scene {
            effects.hid_scene = effects.hides_scene;
            effects.particles.clear();
            effects.crowd = 0;
        }
        effects.particles.retain(|p| {
            let is_late = p.manner.is_timed && Wide::from(p.limit) < Wide::from(now) - Wide::from(p.began);
            let goes = is_late || p.opacity <= 0.0 || p.is_over;
            effects.crowd -= usize::from(goes && p.manner.is_crowd);
            !goes
        });
        let around = Around { step: effects.step, now, splash: effects.splash };
        for p in &mut effects.particles {
            p.advance(&around, &mut || sound.dice.roll());
            p.show(&effects.pictures, effects.shown_pictures, rate);
        }
    }
}

/// What a step brings to every particle.
struct Around {
    step: f32,
    now: f32,
    splash: Option<Id<Picture>>,
}

/// One part of the numbers that the C library gives.
const SHARE: f32 = 3.051_851e-5;

fn shorter(way: Vec3, by: f32, step: f32) -> Vec3 {
    let change = mul(step, by);
    way.map(|x| (Wide::from(x) + change) as f32)
}

impl Particle {
    fn advance(&mut self, around: &Around, roll: &mut dyn FnMut() -> i32) {
        let step = around.step;
        let slower = |z: f32, by: f32| (Wide::from(z) - mul(step, by)) as f32;
        const FALL: f32 = 3.5;
        match self.manner.motion {
            Motion::No | Motion::Rectangle => {}
            Motion::Straight => self.go_on(step),
            Motion::Falls | Motion::FallsFast => {
                if self.manner.motion == Motion::FallsFast {
                    self.way[2] = slower(self.way[2], 39.24);
                }
                self.way[2] = slower(slower(self.way[2], FALL), FALL);
                self.go_on(step);
            }
            Motion::Slows => {
                self.way = shorter(self.way, -1.6, step);
                self.go_on(step);
            }
            Motion::Home => self.go_home(step),
            Motion::Pieces => {
                self.position = add(self.start, self.position);
                self.limit += 1.0;
                self.is_over |= self.limit >= 8.0;
            }
        }
        if self.manner.splashes && around.splash.is_some() && !self.manner.is_crowd && self.position[2] <= self.limit {
            self.manner = Manner {
                motion: Motion::No,
                growth: Growth::Slow,
                fade: Fade::Medium,
                look: Look::Flat,
                is_timed: false,
                splashes: false,
                is_crowd: false,
            };
            self.is_over = false;
            self.position[2] = self.limit;
            self.size = [0.1; 2];
            self.opacity = 250.0;
            self.began = around.now;
            self.picture = around.splash;
        }
        self.grow(step, roll);
        self.fade(step);
    }

    fn go_on(&mut self, step: f32) {
        self.position = std::array::from_fn(|i| (mul(self.way[i], step) + Wide::from(self.position[i])) as f32);
    }

    /// Arrives when one of the axes does.
    fn go_home(&mut self, step: f32) {
        for i in 0..3 {
            let rest = Wide::from(self.way[i]) - Wide::from(self.position[i]);
            let left = rest as f32;
            if left.abs() <= 0.1 {
                self.is_over = true;
                continue;
            }
            self.start[i] = self.position[i];
            let part = (rest * Wide::from(step) * Wide::from(6.5f32)) as f32;
            if part.abs() < left.abs() {
                self.position[i] += part;
            } else {
                self.position[i] = self.way[i];
                self.is_over = true;
            }
        }
    }

    fn grow(&mut self, step: f32, roll: &mut dyn FnMut() -> i32) {
        let rate: f32 = match self.manner.growth {
            Growth::No | Growth::Flickers => 0.0,
            Growth::Slow => 1.3,
            Growth::Fast => 6.5,
            Growth::Faster => 9.5,
            Growth::Shrinks => -0.5,
        };
        if rate != 0.0 {
            self.size = self.size.map(|s| (mul(rate, step) + Wide::from(s)) as f32);
        }
        if self.manner.growth == Growth::Flickers {
            self.size = [(Wide::from(roll()) * Wide::from(SHARE)) as f32; 2];
        }
        for size in &mut self.size {
            if *size <= 0.0 {
                *size = 0.01;
                self.is_over = true;
            }
        }
    }

    fn fade(&mut self, step: f32) {
        let rate: f32 = match self.manner.fade {
            Fade::No => 0.0,
            Fade::Slowest => 100.0,
            Fade::Slow => 160.0,
            Fade::Medium => 260.0,
            Fade::Fast => 350.0,
            Fade::Faster => 850.0,
            Fade::Fastest => 2500.0,
        };
        self.opacity = (Wide::from(self.opacity) - mul(step, rate)) as f32;
        if self.opacity < 0.0 {
            self.opacity = 0.0;
            self.is_over = true;
        }
    }

    /// What drawing changes in the original.
    fn show(&mut self, pictures: &[Picture], now: f32, rate: f32) {
        let Some(picture) = self.picture else { return };
        if self.manner.motion == Motion::Rectangle {
            self.is_over = true;
            return;
        }
        if self.manner.look == Look::Beam {
            if let Some(half) = self.beam().map(|b| b.half_length) {
                self.size[0] = half;
            }
            return;
        }
        if self.manner.look == Look::Standing {
            // There and back again, with what that loses.
            let up = self.size[1] + self.position[2];
            self.position[2] = up - self.size[1];
        }
        self.is_over |= pictures[picture.index()].at(self.picture_began as f32, now, rate).1;
    }

    /// The strip that a beam is. None if it is too steep to have a side.
    pub fn beam(&self) -> Option<Beam> {
        const LEAST: f32 = 0.05;
        let line: Vec3 = std::array::from_fn(|i| self.position[i] - self.start[i]);
        let flat = mul(line[0], line[0]) + mul(line[1], line[1]);
        if flat < Wide::from(LEAST) {
            return None;
        }
        let length = (mul(line[2], line[2]) + flat).sqrt() as f32;
        let one = 1.0 / Wide::from(length);
        let across = 1.0 / flat.sqrt();
        Some(Beam {
            middle: std::array::from_fn(|i| (Wide::from(self.start[i]) - mul(line[i], -0.5)) as f32),
            half_length: length * 0.5,
            along: [(one * Wide::from(line[0])) as f32, one as f32 * line[1], one as f32 * line[2]],
            side: [(across * Wide::from(-line[1])) as f32, across as f32 * line[2], 0.0],
        })
    }
}

/// A strip from one place to another.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beam {
    pub middle: Vec3,
    pub half_length: f32,
    pub along: Vec3,
    /// The original takes the height of the line for its second part where the width should be: the strip leans.
    pub side: Vec3,
}

/// Two directions that are square to a third and to each other.
pub fn sides_of(way: Vec3) -> (Vec3, Vec3) {
    let [x, y, z] = way;
    // The largest of three candidates. Meant are squares; the original adds instead of multiplying in two of them.
    let twice = |a: f32| mul(z, z) + Wide::from(a) + Wide::from(a);
    let by_z = (mul(y, y) + mul(x, x)) as f32;
    let (mut candidate, mut best) = ([-y, x, 0.0], by_z);
    if twice(y) > Wide::from(by_z) {
        (candidate, best) = ([0.0, -z, y], twice(y) as f32);
    }
    if twice(x) as f32 > best {
        (candidate, best) = ([-z, 0.0, x], twice(x) as f32);
    }
    let s = 1.0 / Wide::from(best).sqrt();
    let rounded = Wide::from(s as f32);
    let wide = [rounded * Wide::from(candidate[0]), s * Wide::from(candidate[1]), rounded * Wide::from(candidate[2])];
    let first = wide.map(|v| v as f32);
    let second = [
        wide[2] * Wide::from(y) - wide[1] * Wide::from(z),
        wide[0] * Wide::from(z) - mul(x, first[2]),
        mul(x, first[1]) - mul(first[0], y),
    ];
    (first, second.map(|v| v as f32))
}
