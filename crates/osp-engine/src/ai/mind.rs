//! What an actor thinks with: its behaviours, where each of them is, and its variables.
//!
//! An actor has two parts that run on their own: the intelligence and the reflexes. Each is in one behaviour at a time. A
//! behaviour is a list of rules, run from the first in every step, or a script that goes on where it stopped.

use std::collections::BTreeMap;
use super::variables::{Slot, Variable};
use super::{Code, Node, Op};
use crate::figure::State;
use crate::steps::Script;
use crate::world::Control;
use osp_image::{Field, Id, Image, LayoutError, Link, OrigLayout};

/// A place in a script.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub code: Id<Code>,
    pub at: usize,
}

impl Place {
    pub fn start(code: Id<Code>) -> Self {
        Self { code, at: 0 }
    }

    /// Finds an address in a script or in the subroutines that it runs.
    fn find(image: &Image, start: u32, at: u32, link: &mut Link) -> Result<Option<Self>, LayoutError> {
        let mut n = 0;
        loop {
            let here = start + Node::SIZE * n;
            if here == at {
                return Ok(link.id(start).map(|code| Self { code, at: n as usize }));
            }
            match image.read(here + 7)? {
                [Node::END] => return Ok(None),
                [Node::SUBROUTINE] => {
                    let start = word(image, word(image, word(image, here)?)?)?;
                    if let Some(found) = Self::find(image, start, at, link)? {
                        return Ok(Some(found));
                    }
                }
                _ => {}
            }
            n += 1;
        }
    }

    fn found(image: &Image, start: u32, at: u32, link: &mut Link) -> Result<Self, LayoutError> {
        Self::find(image, start, at, link)?.ok_or(LayoutError::BadValue { at, what: "place in a script", value: start })
    }

    fn address(self, link: &Link) -> Result<u32, LayoutError> {
        Ok(link.addr(Some(self.code))? + Node::SIZE * self.at as u32)
    }
}

fn word(image: &Image, at: u32) -> Result<u32, LayoutError> {
    Ok(u32::from_le_bytes(image.read(at)?))
}

/// A script that others run by name. All actors of a model share one, and with it the place where it goes on: two of
/// them that wait in it at the same time disturb each other.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Subroutine {
    pub start: Id<Code>,
    pub resume: Place,
}

impl Subroutine {
    pub(super) fn start_again(&mut self) {
        self.resume = Place::start(self.start);
    }
}

impl OrigLayout for Subroutine {
    const SIZE: u32 = 8;
    const FIELDS: &'static [Field] =
        &[Field { name: "start", offset: 0, size: 4 }, Field { name: "resume", offset: 4, size: 4 }];

    fn from_image(image: &Image, at: u32, link: &mut Link) -> Result<Self, LayoutError> {
        let [first, now] = <[u32; 2]>::from_image(image, at, link)?;
        let start = word(image, first)?;
        let resume = Place::found(image, start, word(image, now)?, link)?;
        Ok(Self { start: Id::from_image(image, first, link)?, resume })
    }

    fn to_image(&self, image: &mut Image, at: u32, link: &Link) -> Result<(), LayoutError> {
        let now = word(image, at + 4)?;
        self.resume.address(link)?.to_image(image, now, link)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Behaviour {
    /// Run one after the other in every step.
    pub rules: Vec<Id<Code>>,
    /// Goes on where it stopped, after the rules if they let it.
    pub story: Option<Id<Code>>,
}

impl OrigLayout for Behaviour {
    const SIZE: u32 = 0xc;
    const FIELDS: &'static [Field] = &[
        Field { name: "rules", offset: 0, size: 4 },
        Field { name: "story", offset: 4, size: 4 },
        Field { name: "count", offset: 8, size: 1 },
    ];

    fn from_image(image: &Image, at: u32, link: &mut Link) -> Result<Self, LayoutError> {
        let [rules, story] = <[u32; 2]>::from_image(image, at, link)?;
        let count = u8::from_image(image, at + 8, link)?;
        Ok(Self {
            rules: (0..u32::from(count)).map(|i| Id::from_image(image, rules + 4 * i, link)).collect::<Result<_, _>>()?,
            story: if story == 0 { None } else { Option::from_image(image, story, link)? },
        })
    }

    /// Behaviours never change.
    fn to_image(&self, _: &mut Image, _: u32, _: &Link) -> Result<(), LayoutError> {
        Ok(())
    }
}

/// What several actors have in common.
#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    pub slots: Vec<Slot>,
    /// Values of the variables at the start, for actors that bring none of their own.
    pub initial: Vec<Variable>,
}

impl OrigLayout for Model {
    const SIZE: u32 = 0x10;
    const FIELDS: &'static [Field] = &[Field { name: "variables", offset: 8, size: 4 }];

    fn from_image(image: &Image, at: u32, link: &mut Link) -> Result<Self, LayoutError> {
        let declaration = word(image, at + 8)?;
        if declaration == 0 {
            return Ok(Self { slots: vec![], initial: vec![] });
        }
        let slots = Slot::read_all(image, declaration, link)?;
        let initial = word(image, declaration)?;
        Ok(Self { slots, initial: Variable::read_all(image, initial, declaration, link)? })
    }

    fn to_image(&self, _: &mut Image, _: u32, _: &Link) -> Result<(), LayoutError> {
        Ok(())
    }
}

/// How the next statement is treated: set by "do the next thing, then ...".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hold {
    /// The statement itself still runs as usual.
    pub skips_one: bool,
    /// Added to the answer of the one after; see [`super::run::answer`].
    pub answer: u8,
}

impl Hold {
    /// Nothing is held.
    pub const FREE: u8 = 0x20;
    pub const NOTHING: Self = Self { skips_one: true, answer: Self::FREE };
}

/// A "repeat" loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Loop {
    /// First statement in it, a place in the script that runs.
    pub start: usize,
    /// How many times more, this one included.
    pub left: i32,
}

/// What an action that takes several steps waits for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Waiting {
    /// It is over with the next look. An action in a subroutine forgets after its first step what it waits for.
    Nothing,
    Time(u32),
    State { is_taken: bool, state: Option<Id<State>> },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Action {
    /// The action in the script, or the call of the subroutine that it is in.
    pub place: Place,
    /// Number of the rule from 1 on, 0 for the story.
    pub rule: u8,
    pub hold: Hold,
    pub waiting: Waiting,
}

/// One of the two parts that run on their own.
#[derive(Clone, Debug, PartialEq)]
pub struct Runner {
    /// Where the story goes on.
    pub resume: Option<Place>,
    pub behaviour: Id<Behaviour>,
    pub previous: Id<Behaviour>,
    pub first: Id<Behaviour>,
    pub actions: Vec<Option<Action>>,
    /// Not always how many there are: the original counts wrongly when a story's action is dropped.
    pub used: u8,
    /// The action last looked at.
    pub current: u8,
}

/// Parameters of an action in the original: eight, of three words.
const PARAMETERS: u32 = 0x60;
const ACTION: u32 = 0x68;
/// Meta actions, the ones that take several steps.
pub(super) const WAIT: u32 = 0;
/// Goes to a state and waits until its animation is over; the same without the first; waits for the last frame.
pub(super) const PLAY_STATE: u32 = 1;
pub(super) const STATE_OVER: u32 = 2;
pub(super) const LAST_FRAME: u32 = 3;

impl Runner {
    fn action_from_image(image: &Image, at: u32, behaviour: u32, link: &mut Link) -> Result<Option<Action>, LayoutError> {
        let [used, rule, skips_one, answer] = image.read(at + PARAMETERS + 4)?;
        if used == 0 {
            return Ok(None);
        }
        let start = match rule {
            0 => word(image, word(image, behaviour + 4)?)?,
            n => word(image, word(image, behaviour)? + 4 * u32::from(n - 1))?,
        };
        let there = word(image, at + PARAMETERS)?;
        let place = Place::found(image, start, there, link)?;
        let waiting = match Node::read(image, there, link)?.op {
            Op::Action(WAIT) => Waiting::Time(word(image, at)?),
            Op::Action(PLAY_STATE) => {
                Waiting::State { is_taken: word(image, at)? != 0, state: OrigLayout::from_image(image, at + 0xc, link)? }
            }
            _ => Waiting::Nothing,
        };
        Ok(Some(Action { place, rule, hold: Hold { skips_one: skips_one != 0, answer }, waiting }))
    }
}

impl OrigLayout for Runner {
    const SIZE: u32 = 0x18;
    const FIELDS: &'static [Field] = &[
        Field { name: "resume", offset: 4, size: 4 },
        Field { name: "behaviour", offset: 8, size: 4 },
        Field { name: "previous", offset: 0xc, size: 4 },
        Field { name: "actions", offset: 0x10, size: 4 },
        Field { name: "first", offset: 0x14, size: 4 },
    ];

    fn from_image(image: &Image, at: u32, link: &mut Link) -> Result<Self, LayoutError> {
        let [_, resume, behaviour, _, actions, _] = <[u32; 6]>::from_image(image, at, link)?;
        let story = word(image, behaviour + 4)?;
        let [entries, _] = <[u32; 2]>::from_image(image, actions, link)?;
        let [count, used, current, _] = image.read(actions + 4)?;
        Ok(Self {
            resume: if resume == 0 { None } else { Some(Place::found(image, word(image, story)?, resume, link)?) },
            behaviour: Id::from_image(image, at + 8, link)?,
            previous: Id::from_image(image, at + 0xc, link)?,
            first: Id::from_image(image, at + 0x14, link)?,
            actions: (0..u32::from(count))
                .map(|i| Self::action_from_image(image, entries + ACTION * i, behaviour, link))
                .collect::<Result<_, _>>()?,
            used,
            current,
        })
    }

    fn to_image(&self, image: &mut Image, at: u32, link: &Link) -> Result<(), LayoutError> {
        self.resume.map_or(Ok(0), |p| p.address(link))?.to_image(image, at + 4, link)?;
        [self.behaviour, self.previous].to_image(image, at + 8, link)?;
        let table = word(image, at + 0x10)?;
        image.write(table + 5, [self.used, self.current])?;
        let entries = word(image, table)?;
        for (i, action) in self.actions.iter().enumerate() {
            let at = entries + ACTION * i as u32;
            image.write(at, [0; PARAMETERS as usize + 6])?;
            let Some(a) = action else { continue };
            a.place.address(link)?.to_image(image, at + PARAMETERS, link)?;
            image.write(at + PARAMETERS + 4, [1, a.rule, u8::from(a.hold.skips_one), a.hold.answer])?;
            match a.waiting {
                Waiting::Nothing => {}
                Waiting::Time(until) => until.to_image(image, at, link)?,
                Waiting::State { is_taken, state } => {
                    u32::from(is_taken).to_image(image, at, link)?;
                    state.to_image(image, at + 0xc, link)?;
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mind {
    pub model: Id<Model>,
    pub intelligence: Option<Box<Runner>>,
    pub reflexes: Option<Box<Runner>>,
    /// The actor's own values at the start, if it has any.
    pub initial: Option<Vec<Variable>>,
    pub variables: Vec<Variable>,
    /// Which part runs, or ran last.
    pub running: Script,
}

impl Mind {
    pub fn part(&self, part: Script) -> Option<&Runner> {
        match part {
            Script::Intelligence => self.intelligence.as_deref(),
            Script::Reflexes => self.reflexes.as_deref(),
        }
    }

    pub fn part_mut(&mut self, part: Script) -> Option<&mut Runner> {
        match part {
            Script::Intelligence => self.intelligence.as_deref_mut(),
            Script::Reflexes => self.reflexes.as_deref_mut(),
        }
    }
}

impl OrigLayout for Mind {
    const SIZE: u32 = 0x14;
    const FIELDS: &'static [Field] = &[
        Field { name: "model", offset: 0, size: 4 },
        Field { name: "intelligence", offset: 4, size: 4 },
        Field { name: "reflexes", offset: 8, size: 4 },
        Field { name: "variables", offset: 0xc, size: 4 },
        Field { name: "running", offset: 0x10, size: 1 },
    ];

    fn from_image(image: &Image, at: u32, link: &mut Link) -> Result<Self, LayoutError> {
        let [model, _, _, variables, _] = <[u32; 5]>::from_image(image, at, link)?;
        let (mut initial, mut current) = (None, vec![]);
        if variables != 0 {
            let [_, own, now] = <[u32; 3]>::from_image(image, variables, link)?;
            let declaration = word(image, model + 8)?;
            if declaration != 0 {
                if own != 0 {
                    initial = Some(Variable::read_all(image, own, declaration, link)?);
                }
                current = Variable::read_all(image, now, declaration, link)?;
            }
        }
        Ok(Self {
            model: Id::from_image(image, at, link)?,
            intelligence: OrigLayout::from_image(image, at + 4, link)?,
            reflexes: OrigLayout::from_image(image, at + 8, link)?,
            initial,
            variables: current,
            running: if u8::from_image(image, at + 0x10, link)? == 0 { Script::Reflexes } else { Script::Intelligence },
        })
    }

    fn to_image(&self, image: &mut Image, at: u32, link: &Link) -> Result<(), LayoutError> {
        self.intelligence.to_image(image, at + 4, link)?;
        self.reflexes.to_image(image, at + 8, link)?;
        u8::from(self.running == Script::Intelligence).to_image(image, at + 0x10, link)?;
        let variables = word(image, at + 0xc)?;
        if self.variables.is_empty() {
            return Ok(());
        }
        let now = word(image, variables + 8)?;
        let declaration = word(image, word(image, at)? + 8)?;
        for (i, variable) in self.variables.iter().enumerate() {
            variable.write(image, now + Slot::offset(image, declaration, i)?, link)?;
        }
        Ok(())
    }
}

/// Everything about thinking that is not an actor's own.
#[derive(Clone, Debug, PartialEq)]
pub struct Minds {
    pub models: Vec<Model>,
    pub behaviours: Vec<Behaviour>,
    pub codes: Vec<Code>,
    pub subroutines: Vec<Subroutine>,
    pub hold: Hold,
    /// The "repeat" loops that run, the innermost last.
    pub loops: Vec<Loop>,
    /// Set by "actor . function": the next function that can work on another actor takes this one.
    pub target: Option<Id<crate::scene::SceneNode>>,
    pub stick: Stick,
    pub steering: Steering,
    /// Who waited in this step for the player to press the key for hitting, and nothing else was missing: somebody to talk to, a plate, a door. Only for
    /// drawing; no script knows of it.
    pub offers: Vec<Id<crate::world::Actor>>,
    /// What the scripts of others found out about the player's figure or did to it in this step. Only for what the player shall feel; no script knows
    /// of it.
    pub deeds: Vec<Deed>,
    /// How often scripts asked for a place behind the end of a list; see [`super::Machine::number_at`].
    pub beyond: usize,
    /// What was asked for by a number that is not known here, and how often. Something else stood in for it.
    pub unknown: BTreeMap<(&'static str, u32), usize>,
    /// A node that cannot be worked out is passed over. Without this the script stops there with an error, so that a test finds it.
    pub passes_over: bool,
    /// Which ones were, by script and node: what is to be said of them, and how often.
    pub passed: BTreeMap<(usize, usize), (String, usize)>,
    /// Those that are new, until somebody takes them from here.
    pub newly_passed: Vec<String>,
    pub broken: Broken,
}

/// Something between the player's figure and somebody else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Deed {
    pub by: Id<crate::world::Actor>,
    pub what: What,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// It did something because this variable of the player's figure is so. Nobody is told of a blow: whoever can be struck asks for himself, in
    /// every step, whether the figure is near, and what it is about.
    Finds { variable: u8, is: i32 },
    /// It gave the figure's variable a value.
    Sets { variable: u8, to: i32 },
    /// It hit the figure.
    Hits,
}

/// For tests: what shall not work, as if it were not known.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Broken {
    pub ops: Vec<super::Op>,
    /// A place behind the end of a list is an error.
    pub ends_of_lists: bool,
}

impl Default for Minds {
    fn default() -> Self {
        Self {
            models: vec![],
            behaviours: vec![],
            codes: vec![],
            subroutines: vec![],
            hold: Hold::NOTHING,
            loops: vec![],
            target: None,
            stick: Stick::default(),
            steering: Steering::default(),
            offers: vec![],
            deeds: vec![],
            beyond: 0,
            unknown: BTreeMap::new(),
            passes_over: false,
            passed: BTreeMap::new(),
            newly_passed: vec![],
            broken: Broken::default(),
        }
    }
}

/// How the player holds the stick, as a script procedure worked it out for all scripts to read.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stick {
    /// Where it points, in the world.
    pub way: [f32; 3],
    pub x: i16,
    pub y: i16,
    /// How far, up to 100; grows and falls slowly if the script wants that.
    pub strength: f32,
    /// The same without delay.
    pub raw_strength: f32,
    /// Degrees by which the actor would have to turn.
    pub turn: f32,
    pub sector: i32,
}

/// By what the player steers. Scripts of the menu choose the controls, and the player can adjust the stick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Steering {
    /// To the right and back.
    pub axes: [Option<Id<Control>>; 2],
    /// Ahead, back, right, left.
    pub keys: [Option<Id<Control>>; 4],
    /// Held, one goes slowly.
    pub slow: Option<Id<Control>>,
    /// The keys act at once in the next step.
    pub starts_fresh: bool,
    /// What the keys made of both axes: they move towards their goal.
    pub smoothed: [f32; 2],
    /// Where the stick rests.
    pub rest: [i8; 2],
    /// The furthest it ever went on both axes, to the negative side and to the other.
    pub reach: [[i8; 2]; 2],
}

/// What the game learned about the player's stick. It stays from level to level, and is in the settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Adjustment {
    /// See [`Steering`].
    pub rest: [i8; 2],
    pub reach: [[i8; 2]; 2],
}

impl Default for Adjustment {
    fn default() -> Self {
        Steering::default().adjustment()
    }
}

impl Steering {
    pub fn adjustment(&self) -> Adjustment {
        Adjustment { rest: self.rest, reach: self.reach }
    }

    pub fn adjust(&mut self, to: Adjustment) {
        (self.rest, self.reach) = (to.rest, to.reach);
    }
}

impl Default for Steering {
    fn default() -> Self {
        Self {
            axes: [None; 2],
            keys: [None; 4],
            slow: None,
            starts_fresh: false,
            smoothed: [0.0; 2],
            rest: [0; 2],
            reach: [[-50, 50]; 2],
        }
    }
}
