//! The collision shapes of an actor, in four kinds for four questions.

use crate::chain::Chain;
use crate::contacts::ZoneShapes;
use crate::math::Vec3;
use osp_image::{orig_struct, Id};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Zero,
    One,
    Two,
    Three,
}

/// What a script says about one shape, against the state's own choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Force {
    /// As the state says.
    No,
    On,
    Off,
    /// Never set by the game, but it can be stored.
    Both,
}

impl Kind {
    pub const ALL: [Self; 4] = [Self::Zero, Self::One, Self::Two, Self::Three];
}

/// Numbers of the shapes that are on.
pub type Selection = Chain<u16>;
/// One for every state of the figure, in their order.
pub type Choices = Chain<Option<Id<Selection>>>;

orig_struct! {
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Zones: 0x68 {
        /// In the order of `PLACE`.
        0x00 shapes: [Option<Id<ZoneShapes>>; 4],
        /// For every state of the figure the shapes that are on.
        0x10 choices: [Option<Id<Choices>>; 4],
        /// The choice of the actor's current state, in the order of `CHOICE_PLACE`.
        0x20 current: [Option<Id<Selection>>; 4],
        /// Two bits per shape, see [`Force`].
        0x30 forced: [u32; 4],
        /// How many steps there are between two looks for contacts.
        0x40 look_every: u8,
        /// Actors with a higher number do not notice this one.
        0x41 rank: u8,
        0x42 flags: u8,
        /// Two directions that somebody gave with a hit.
        0x44 hit_ways: [Vec3; 2],
        /// What the actor was hit with last, and how strong that was; its scripts take the rank away.
        0x64 hit: u8,
        0x65 hit_rank: u8,
    }
}

const PLACE: [usize; 4] = [0, 2, 1, 3];
const CHOICE_PLACE: [usize; 4] = [0, 3, 1, 2];

impl Default for Zones {
    fn default() -> Self {
        Self {
            shapes: [None; 4],
            choices: [None; 4],
            current: [None; 4],
            forced: [0; 4],
            look_every: 1,
            rank: 0,
            flags: 0,
            hit_ways: [[0.0; 3]; 2],
            hit: 0,
            hit_rank: 0,
        }
    }
}

impl Zones {
    pub fn shapes(&self, kind: Kind) -> Option<Id<ZoneShapes>> {
        self.shapes[PLACE[kind as usize]]
    }

    pub fn choices(&self, kind: Kind) -> Option<Id<Choices>> {
        self.choices[PLACE[kind as usize]]
    }

    pub fn current(&self, kind: Kind) -> Option<Id<Selection>> {
        self.current[CHOICE_PLACE[kind as usize]]
    }

    pub fn set_current(&mut self, kind: Kind, choice: Option<Id<Selection>>) {
        self.current[CHOICE_PLACE[kind as usize]] = choice;
    }

    pub fn forced(&self, kind: Kind) -> u32 {
        self.forced[PLACE[kind as usize]]
    }

    pub fn set_forced(&mut self, kind: Kind, bits: u32) {
        self.forced[PLACE[kind as usize]] = bits;
    }

    pub fn force(&mut self, kind: Kind, shape: u32, force: Force) {
        let shift = (shape * 2) & 31;
        let bits = match force {
            Force::No => 0,
            Force::On => 1,
            Force::Off => 2,
            Force::Both => 3,
        };
        self.set_forced(kind, self.forced(kind) & !(3 << shift) | bits << shift);
    }

    pub fn force_of(&self, kind: Kind, shape: u32) -> Force {
        match self.forced(kind) >> ((shape * 2) & 31) & 3 {
            0 => Force::No,
            1 => Force::On,
            2 => Force::Off,
            _ => Force::Both,
        }
    }

    /// Forgets what scripts have forced.
    pub fn reset(&mut self) {
        self.hit_rank = 0;
        self.forced = [0; 4];
    }

    /// Takes over a model's zones. What the original keeps behind `flags` is not copied.
    pub fn copy_from(&mut self, model: &Self) {
        *self = Self { hit_ways: self.hit_ways, hit: self.hit, hit_rank: self.hit_rank, ..*model };
    }
}
