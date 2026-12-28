//! Everything a level contains while it runs.

use crate::again::Kept;
use crate::ai::mind::{Mind, Minds};
use crate::ai::{self, ScriptError};
use crate::camera::Camera;
use crate::collide::Material;
use crate::controls::Controls;
use crate::contacts::Solids;
use crate::dynamics::follow::Shot;
use crate::dynamics::response::{Memory, Touched};
use crate::dynamics::{Body, Kind};
use crate::effects::{Effects, Picture, Text};
use crate::random::Random;
use crate::figure::{Figure, Figures, SoundRequest};
use crate::sound::Sounds;
use crate::view::{View, Window};
use crate::limbs::LimbPool;
use crate::math::Wide;
use crate::routes::{Network, Point, Route};
use crate::scene::{ActiveNodes, SceneNode};
use crate::session::Session;
use crate::sectors::{self, Sector, Whereabouts};
use crate::steps::Play;
use crate::transform::Transform;
use crate::zones::{Choices, Selection, Zones};
use osp_image::{orig_struct, Field, Id, Image, LayoutError, Link, OrigLayout};

/// The game clock. Milliseconds, like the original's.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Clock {
    pub now: u32,
    /// Length of the current step.
    pub step: u32,
    /// Length of one picture of the display, in seconds.
    pub period: f32,
    /// A time that was noted to go back to.
    pub noted: u32,
    /// Counters that begin again after 2, 3, 4 and up to 15 steps.
    pub cycles: [u32; 14],
}

impl Clock {
    /// Goes on by the time that has passed since the last step.
    pub fn advance(&mut self, milliseconds: u32) {
        self.now = self.now.wrapping_add(milliseconds);
        self.step = self.whole_pictures(milliseconds);
        for (count, last) in self.cycles.iter_mut().zip(1..) {
            *count = if *count == last { 0 } else { count.wrapping_add(1) };
        }
    }

    /// The length of a step in whole pictures of the display, at least one and at most eight, in milliseconds.
    pub fn whole_pictures(&self, milliseconds: u32) -> u32 {
        const MOST: Wide = 8.0;
        let period = Wide::from(self.period);
        let picture = period * 1000.0;
        let time = Wide::from(milliseconds as i32);
        let time = if time < picture { picture.trunc() } else { time.min((picture * MOST).trunc()) };
        let count = (time * Wide::from(0.001f32) / period + 0.5).trunc();
        (count * picture) as u32
    }
}

orig_struct! {
    /// A character or thing with behaviour. Its state is spread over the parts it needs. The original has room for four
    /// more parts, but no level uses them.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Actor: 0x38 {
        0x00 figure: Option<Box<Figure>>,
        0x04 standard: Option<Box<Standard>>,
        0x08 mechanics: Option<Box<Mechanics>>,
        0x0c brain: Option<Box<Brain>>,
        0x10 camera: Option<Box<Camera>>,
        0x14 zones: Option<Box<Zones>>,
        0x18 route: Option<Box<Route>>,
        0x20 whereabouts: Option<Box<Whereabouts>>,
        0x24 ears: Option<Box<Ears>>,
        /// Near and far distance of its sounds, in 65536ths.
        0x2c sound_range: Option<Box<[i32; 2]>>,
    }
}

orig_struct! {
    /// Sounds are heard from where this actor is: the camera of the main view.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Ears: 0x8 {
        /// How they are turned on the actor.
        0x00 turn: Option<Id<Transform>>,
        0x04 on: u8,
    }
}

orig_struct! {
    /// The part every actor has.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Standard: 0x34 {
        /// The number of its model, for actors that others are made from.
        0x04 model: u32,
        /// Its number in the level; from 0x10000 on for those made while the level runs.
        0x08 number: u32,
        0x0c node: Option<Id<SceneNode>>,
        /// On which occasions one that was made while the level runs goes.
        0x10 goes: u32,
        /// On which occasions it comes back after it was switched off.
        0x14 comes_back: u32,
        /// The last step it took part in; see [`Play::steps`].
        0x18 last_step: u32,
        0x21 energy: [u8; 2],
        /// Nothing looks at it, but kept games hold it.
        0x23 energy_too: u8,
        /// See [`custom`].
        0x24 custom: u32,
        /// 1: carries what stands on it.
        0x28 carries: u8,
        0x29 flags: u8,
        /// Between which distances it grows faint, if [`custom::FADES`] says so.
        0x2a fades: [u8; 2],
        /// The level's own values.
        0x2c first_custom: u32,
        0x30 first_energy: [u8; 2],
        0x32 first_flags: u8,
        /// From this distance to the hero on it can rest.
        0x33 far_from: u8,
    }
}

/// `Standard::custom`, set by the level and by scripts.
pub mod custom {
    /// Has no limbs while it is not seen.
    pub const NO_LIMBS_UNSEEN: u32 = 1 << 0;
    /// Throws a round shadow.
    pub const SHADOW: u32 = 1 << 8;
    /// Shadows fall on it.
    pub const TAKES_SHADOWS: u32 = 1 << 9;
    /// The camera does not see it, or it just woke up.
    pub const UNSEEN: u32 = 1 << 11;
    /// Does nothing while it is not seen, and has no limbs.
    pub const STILL_UNSEEN: u32 = 1 << 12;
    /// Hidden while something hangs at it.
    pub const SHOWS_CHILDREN_ONLY: u32 = 1 << 13;
    pub const NO_BODY: u32 = 1 << 15;
    pub const NO_SCRIPT: u32 = 1 << 16;
    pub const HIDDEN_WHEN_FAR: u32 = 1 << 18;
    pub const NO_SCRIPT_WHEN_FAR: u32 = 1 << 19;
    /// Also while the game is paused.
    pub const NEVER_STOPS: u32 = 1 << 20;
    pub const NO_BODY_WHEN_FAR: u32 = 1 << 22;
    /// Grows faint in the distance.
    pub const FADES: u32 = 1 << 21;
    pub const RESTS_WHEN_FAR: u32 = HIDDEN_WHEN_FAR | NO_SCRIPT_WHEN_FAR | NO_BODY_WHEN_FAR;
    /// The animation goes on although nobody sees it.
    pub const MOVES_WHEN_HIDDEN: u32 = 1 << 23;
    /// Tells its children when it moves, although it does not carry them.
    pub const LEADS_CHILDREN: u32 = 1 << 1;
    /// Some do not want to meet these.
    pub const MARKED: u32 = 1 << 3;
    /// Cannot crush others.
    pub const SOFT: u32 = 1 << 6;
    /// Pushes bodies out of its way.
    pub const PUSHES: u32 = 1 << 26;
    /// Can be squeezed between floor and ceiling, and looks more often.
    pub const CAREFUL: u32 = 1 << 31;
}

orig_struct! {
    #[derive(Clone, Debug, PartialEq)]
    pub struct Mechanics: 0xc {
        0x00 body: Option<Box<Body>>,
        /// Where a camera goes.
        0x04 shot: Box<Shot>,
        /// Class of the kind of body of the last step.
        0x08 last_class: u32,
    }
}

orig_struct! {
    /// Something the player can do. The level says with which keys and buttons.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Control: 0x14 {
        /// For how many steps it is held; below 0, for how many it is not.
        0x0c held: i32,
        /// How far, for sticks.
        0x10 value: f32,
    }
}

orig_struct! {
    #[derive(Clone, Debug, PartialEq)]
    pub struct Brain: 0xc {
        0x00 mind: Option<Box<Mind>>,
        /// Whether special surfaces hold the actor.
        0x08 held_by_special: u8,
    }
}

/// What a scene node stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Content {
    Actor(Id<Actor>),
    Sector(Id<Sector>),
    /// Kinds nobody needed so far, with the address of what they lead to.
    Other { kind: u32, at: u32 },
}

const ACTOR: u32 = 2;

impl Content {
    pub const NOTHING: Self = Self::Other { kind: 1, at: 0 };

    pub fn shape(at: u32) -> Self {
        if at == 0 { Self::NOTHING } else { Self::Other { kind: 8, at } }
    }

    pub fn effect(at: u32) -> Self {
        if at == 0 { Self::NOTHING } else { Self::Other { kind: 0x10, at } }
    }

    /// Whether the node is, or could be, part of a figure.
    pub fn is_of_figure(&self) -> bool {
        matches!(self, Self::Other { kind, .. } if kind & 0x19 != 0)
    }
}

impl OrigLayout for Content {
    const SIZE: u32 = 8;
    const FIELDS: &'static [Field] = &[];
    fn from_image(image: &Image, at: u32, link: &mut Link) -> Result<Self, LayoutError> {
        let [kind, to] = <[u32; 2]>::from_image(image, at, link)?;
        // Only then: asking for an id promises that there is an actor.
        let actor = if kind == ACTOR { link.id(to) } else { None };
        let sector = sectors::content(kind, to, link).map(Self::Sector);
        Ok(actor.map(Self::Actor).or(sector).unwrap_or(Self::Other { kind, at: to }))
    }
    fn to_image(&self, image: &mut Image, at: u32, link: &Link) -> Result<(), LayoutError> {
        match self {
            Self::Actor(id) => [ACTOR, link.addr(Some(*id))?].to_image(image, at, link),
            Self::Sector(id) => sectors::content_to_image(*id, image, at, link),
            Self::Other { kind, at: to } => [*kind, *to].to_image(image, at, link),
        }
    }
}

/// Dynamics of all bodies.
#[derive(Clone, Debug, PartialEq)]
pub struct Dynamics {
    pub kinds: Vec<Kind>,
    pub memory: Memory,
    /// What the last body touched.
    pub touched: Touched,
    /// Into how many parts per meter the next step is split, asked for by scripts: colliding and standing.
    pub parts_per_meter: [f32; 2],
}

#[derive(Clone, Debug, PartialEq)]
pub struct World {
    pub clock: Clock,
    pub random: Random,
    pub nodes: Vec<SceneNode>,
    /// Counts the updates of the scene tree; see [`SceneNode::updated`].
    pub scene_update: u32,
    pub active: ActiveNodes,
    pub transforms: Vec<Transform>,
    pub actors: Vec<Actor>,
    pub materials: Vec<Material>,
    pub figures: Figures,
    pub limb_pool: LimbPool,
    pub zone_choices: Vec<Choices>,
    pub zone_selections: Vec<Selection>,
    pub solids: Solids,
    /// Sounds that something asked for and that did not begin yet.
    pub sounds: Vec<SoundRequest>,
    /// The texts of every language, by their numbers. Which one it is says the session.
    pub languages: Vec<Vec<Option<Id<Text>>>>,
    /// Those that are the same in all languages: scripts count them from [`Self::FIRST_COMMON_TEXT`] on.
    pub common_texts: Vec<Option<Id<Text>>>,
    /// How the display is seen.
    pub display: View,
    /// Surfaces whose textures scripts put into motion, for whoever draws them.
    pub slid: Vec<Id<Picture>>,
    /// How the last picture was taken by the camera of the main view.
    pub view: Option<View>,
    /// Where on the screen the main picture is.
    pub window: Window,
    /// What sounds now.
    pub sound: Sounds,
    /// Particles, and what lies over the picture.
    pub effects: Effects,
    pub dynamics: Dynamics,
    pub play: Play,
    /// The places that scripts and routes know.
    pub points: Vec<Point>,
    pub networks: Vec<Network>,
    /// What the player can do, and how the buttons for it are held.
    pub controls: Vec<Control>,
    /// What makes them.
    pub bindings: Controls,
    pub minds: Minds,
    /// Where the level has its actors, by their numbers: noted when the level starts, for those that come back.
    pub first_places: Vec<Option<Transform>>,
    pub kept: Kept,
    /// The actors that are cameras, in the order they began.
    pub cameras: Vec<Id<SceneNode>>,
    /// What the camera that thought last was looking at.
    pub camera_target: Option<Id<SceneNode>>,
    /// Bits by which scripts change how all cameras think.
    pub camera_habits: u16,
    /// How the player turned the main camera; the original knows no such thing.
    pub players_turn: crate::camera::PlayersTurn,
    pub sectors: Vec<Sector>,
    /// Sectors that the present picture shows in a flash, see [`Sector::flash`].
    pub flashing: Vec<Id<SceneNode>>,
    /// They stay with the hero from level to level.
    pub companions: Vec<Id<SceneNode>>,
    /// Nodes for actors that are made while the level runs.
    pub pool: Vec<Id<SceneNode>>,
    /// Who made the actors that were made while the level runs, by their numbers from [`Standard::FIRST_SPAWNED`] on.
    pub makers: Vec<Option<Id<SceneNode>>>,
    /// Actors that others are made from while the level runs.
    pub models: Vec<Id<Actor>>,
    /// Parents in the scene: of everything that moves on its own, of what sleeps, and of the sectors.
    pub loose: Option<Id<SceneNode>>,
    pub asleep: Option<Id<SceneNode>>,
    pub sector_root: Option<Id<SceneNode>>,
    pub hero_sector: Option<Id<SceneNode>>,
    pub loading: Loading,
    pub session: Session,
}

/// Whether the world is being put together from a saved picture of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Loading {
    /// 0 and 1: no; 2: the level's part; 4: the part that all levels share.
    pub mode: u8,
    /// Actors that go from level to level.
    pub shared: Vec<Id<Actor>>,
}

impl World {
    /// The actor of a node.
    ///
    /// # Panics
    /// If the node stands for something else.
    pub fn actor_id(&self, node: Id<SceneNode>) -> Id<Actor> {
        let Content::Actor(actor) = self.nodes[node.index()].content else { panic!("no actor at {node:?}") };
        actor
    }

    pub fn actor_mut(&mut self, node: Id<SceneNode>) -> &mut Actor {
        let id = self.actor_id(node);
        &mut self.actors[id.index()]
    }

    pub fn standard(&self, node: Id<SceneNode>) -> &Standard {
        self.actors[self.actor_id(node).index()].standard.as_ref().expect("a standard part")
    }

    /// While a saved picture is loaded, only its own part of the world may change.
    pub fn may_change(&self, node: Id<SceneNode>) -> bool {
        let is_shared = self.loading.shared.contains(&self.actor_id(node));
        match self.loading.mode {
            0 | 1 => true,
            2 => !is_shared,
            4 => is_shared,
            _ => false,
        }
    }

    /// Where an actor stands.
    pub fn transform_of(&self, actor: Id<Actor>) -> ai::Result<&Transform> {
        let standard = self.actors[actor.index()].standard.as_ref().ok_or(ScriptError::MissingPart("standard"))?;
        let node = standard.node.ok_or(ScriptError::MissingPart("scene node"))?;
        let transform = self.nodes[node.index()].to_world.ok_or(ScriptError::MissingPart("transform"))?;
        Ok(&self.transforms[transform.index()])
    }
}
