//! The behaviour scripts: a level's characters are driven by trees of small functions, stored as flat node lists.
//!
//! A node is a function or a literal. Arguments follow their function one level deeper. A function evaluates as many of
//! its arguments as it wants, in order, and gives back the place of the next node, so branches can be left out.

mod camera;
mod conditions;
mod directions;
mod functions;
mod load;
mod menu;
mod moves;
pub mod mind;
mod operators;
mod around;
mod others;
mod places;
mod presence;
mod procedures;
mod questions;
pub mod run;
mod steering;
mod things;
pub mod variables;

use crate::effects::{Picture, Text};
use crate::figure::{ObjectList, State};
use crate::math::{length_squared, Vec3, Wide};
use crate::scene::SceneNode;
use crate::steps::Script;
use crate::routes::{Network, Waypoint};
use crate::world::{Actor, Control, World};
use mind::{Behaviour, Mind, Minds, Place, Stick, Subroutine};
use osp_image::Id;
use variables::Variable;

/// What a script works with. The variant is part of the result: arithmetic on two integers stays whole.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    Integer(i32),
    /// Milliseconds of the game clock.
    Time(u32),
    Real(f32),
    Vector(Vec3),
    Actor(Option<Id<Actor>>),
    Behaviour(Option<Id<Behaviour>>),
    State(Option<Id<State>>),
    Point(Waypoint),
    Control(Option<Id<Control>>),
    /// A sound event, by its number.
    Sound(u32),
    /// A node of the scene that is no actor, such as a sector.
    Node(Option<Id<SceneNode>>),
    Objects(Option<Id<ObjectList>>),
    Picture(Option<Id<Picture>>),
    /// A text of the level, and one of the player's language by its number.
    Text(Option<Id<Text>>),
    TextNumber(i32),
    Network(Option<Id<Network>>),
    /// What a statement gives back; see [`run::answer`].
    Answer(u8),
    /// In the place of what could not be worked out: 0, or nobody, whatever it is wanted as.
    Nothing,
    /// Bits or a number of its own kind: abilities, surfaces, limbs.
    Other { tag: u32, word: u32 },
}

impl Value {
    /// As arithmetic and comparisons see it: everything that is not a real number counts as a whole one.
    ///
    /// # Errors
    /// For values without a numeric meaning.
    pub fn as_real(self) -> Result<f32> {
        match self {
            Self::Real(x) => Ok(x),
            Self::Integer(n) | Self::TextNumber(n) => Ok(n as f32),
            Self::Time(t) => Ok(t as i32 as f32),
            Self::Other { word, .. } => Ok(word as i32 as f32),
            Self::Nothing => Ok(0.0),
            _ => Err(ScriptError::WrongType(self)),
        }
    }

    pub fn as_integer(self) -> Result<i32> {
        match self {
            Self::Integer(n) | Self::TextNumber(n) => Ok(n),
            Self::Time(t) => Ok(t as i32),
            Self::Other { word, .. } => Ok(word as i32),
            Self::Nothing => Ok(0),
            Self::Real(x) => Ok(truncated(x)),
            _ => Err(ScriptError::WrongType(self)),
        }
    }

    pub fn as_vector(self) -> Result<Vec3> {
        match self {
            Self::Vector(v) => Ok(v),
            Self::Nothing => Ok([0.0; 3]),
            _ => Err(ScriptError::WrongType(self)),
        }
    }

    pub fn as_actor(self) -> Result<Option<Id<Actor>>> {
        match self {
            Self::Actor(a) => Ok(a),
            Self::Nothing => Ok(None),
            _ => Err(ScriptError::WrongType(self)),
        }
    }

    /// Whether it stands for something that is there, or for nothing.
    fn is_thing(self) -> bool {
        matches!(
            self,
            Self::Actor(_)
                | Self::Behaviour(_)
                | Self::State(_)
                | Self::Point(_)
                | Self::Control(_)
                | Self::Node(_)
                | Self::Objects(_)
                | Self::Picture(_)
                | Self::Text(_)
                | Self::Network(_)
        )
    }

    /// Whether a condition holds. For a real number the bits decide: -0 is true.
    pub fn is_true(self) -> bool {
        match self {
            Self::Integer(n) => n != 0,
            Self::Time(t) => t != 0,
            Self::Real(x) => x.to_bits() != 0,
            Self::Vector(v) => v[0].to_bits() != 0,
            Self::Actor(a) => a.is_some(),
            Self::Behaviour(b) => b.is_some(),
            Self::State(s) => s.is_some(),
            Self::Point(p) => p.is_some(),
            Self::Control(c) => c.is_some(),
            Self::Sound(n) => n != 0,
            Self::Node(n) => n.is_some(),
            Self::Objects(o) => o.is_some(),
            Self::Picture(p) => p.is_some(),
            Self::Text(t) => t.is_some(),
            Self::TextNumber(n) => n != 0,
            Self::Network(n) => n.is_some(),
            Self::Answer(a) => a != 0,
            Self::Nothing => false,
            Self::Other { word, .. } => word != 0,
        }
    }
}

/// Towards zero. Numbers beyond 32 bits lose their upper part, those beyond 64 bits become 0.
fn truncated(x: f32) -> i32 {
    let wide = x as i64;
    if wide == i64::MAX { 0 } else { wide as i32 }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Keyword(u32),
    Condition(u32),
    Operator(u32),
    Function(u32),
    Procedure(u32),
    /// Takes several steps.
    Action(u32),
    /// Something that the engine knows about an actor.
    Field(u32),
    Variable(u8),
    Subroutine(Id<Subroutine>),
    Literal(Value),
    /// A vector from three arguments.
    MakeVector,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Node {
    pub op: Op,
    pub depth: u8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScriptError {
    /// No script of the game needs it.
    Unknown(Op),
    /// The script gives a function something it cannot use. The original would read the bits as they are.
    WrongType(Value),
    /// The actor lacks a part that the function needs.
    MissingPart(&'static str),
    /// Something is wanted from nobody.
    Nobody,
    /// The list ends inside an expression.
    OutOfNodes,
    /// There is no such variable, or no such place in an array.
    OutOfRange,
    /// Behaviours that change into each other without end. The original would hang.
    Endless,
    /// More actions at once than the actor has room for.
    TooManyActions,
}

pub type Result<T, E = ScriptError> = std::result::Result<T, E>;

/// A script: its nodes one after the other, the last one an [`Op::End`].
#[derive(Clone, Debug, PartialEq)]
pub struct Code {
    pub nodes: Vec<Node>,
}

impl Minds {
    fn op(&self, place: Place) -> Result<Op> {
        self.codes[place.code.index()].nodes.get(place.at).map(|n| n.op).ok_or(ScriptError::OutOfNodes)
    }
}

impl World {
    fn mind(&self, actor: Id<Actor>) -> Result<&Mind> {
        let brain = self.actors[actor.index()].brain.as_ref();
        brain.and_then(|b| b.mind.as_deref()).ok_or(ScriptError::MissingPart("mind"))
    }

    fn mind_mut(&mut self, actor: Id<Actor>) -> Result<&mut Mind> {
        let brain = self.actors[actor.index()].brain.as_mut();
        brain.and_then(|b| b.mind.as_deref_mut()).ok_or(ScriptError::MissingPart("mind"))
    }

    fn variable(&self, actor: Id<Actor>, index: u8) -> Result<&Variable> {
        self.mind(actor)?.variables.get(usize::from(index)).ok_or(ScriptError::OutOfRange)
    }

    /// Something that the engine knows, by the number that scripts have for it.
    fn field(&self, actor: Id<Actor>, id: u32) -> Result<Value> {
        let speed = || {
            let body = self.actors[actor.index()].mechanics.as_ref().and_then(|m| m.body.as_ref());
            body.map_or([0.0; 3], |b| b.basic.speed)
        };
        let Stick { way, x, y, strength, raw_strength, turn, sector } = self.minds.stick;
        Ok(match id {
            0 => Value::Vector(self.transform_of(actor)?.position),
            2 => Value::Vector(speed()),
            3 => Value::Real(length_squared(speed()).sqrt() as f32),
            11 => Value::Vector(way),
            12 => Value::Integer(x.into()),
            13 => Value::Integer(y.into()),
            14 => Value::Real(strength),
            15 => Value::Real(raw_strength),
            16 => Value::Real(turn),
            17 => Value::Integer(sector),
            _ => return Err(ScriptError::Unknown(Op::Field(id))),
        })
    }
}

/// Runs one part of one actor's mind.
pub struct Machine<'a> {
    pub world: &'a mut World,
    /// The actor the script belongs to.
    pub me: Id<Actor>,
    /// Which part runs.
    part: Script,
    /// The script that runs.
    code: Id<Code>,
    /// Number of the rule from 1 on, 0 for the story.
    rule: u8,
    is_story: bool,
    /// The call of the subroutine that runs.
    within: Option<Place>,
    /// An action that takes several steps has something to do.
    has_started: bool,
    /// How often the behaviour changed in this step.
    changes: u32,
    /// Answer to the last statement.
    answered: u8,
    /// What the running procedure wants to be answered.
    asks: u8,
    /// How many nodes were passed over in this step.
    passed: u32,
    /// Variables of the player's figure that are as the running condition wants them, and what they are.
    found: Vec<(u8, i32)>,
    /// Branches that were taken because of such variables, until something is done in them.
    because: Vec<Because>,
}

/// A script may ask first how the figure is and then how near, or the other way round: it has met the figure when it does something after all that.
struct Because {
    code: Id<Code>,
    branch: std::ops::Range<usize>,
    found: Vec<(u8, i32)>,
}

/// So many nodes are passed over in one step before the script stops for this step after all: a loop without its action would never end.
const MOST_PASSED: u32 = 1000;

/// A value and the place of the next node.
pub type Step = Result<(Value, usize)>;

impl<'a> Machine<'a> {
    pub fn new(world: &'a mut World, me: Id<Actor>, part: Script) -> Self {
        Self {
            world,
            me,
            part,
            code: Id::new(0),
            rule: 0,
            is_story: false,
            within: None,
            has_started: false,
            changes: 0,
            answered: 0,
            asks: 0,
            passed: 0,
            found: vec![],
            because: vec![],
        }
    }

    /// Evaluates one node of a script.
    pub fn eval_in(&mut self, code: Id<Code>, at: usize) -> Step {
        self.code = code;
        self.eval(at)
    }

    fn nodes(&self) -> &[Node] {
        &self.world.minds.codes[self.code.index()].nodes
    }

    fn node(&self, at: usize) -> Result<Node> {
        self.nodes().get(at).copied().ok_or(ScriptError::OutOfNodes)
    }

    /// In a game that is played no script stops for good because of one node: that is passed over, with all that belongs to it, and gives
    /// nothing. The player would lose the level otherwise.
    fn eval(&mut self, at: usize) -> Step {
        let code = self.code;
        let result = self.eval_node(at);
        match result {
            Err(why) if self.world.minds.passes_over && self.passed < MOST_PASSED && !self.is_gone() => {
                self.code = code;
                self.pass_over(at, why)
            }
            other => other,
        }
    }

    fn pass_over(&mut self, at: usize, why: ScriptError) -> Step {
        let Node { op, depth } = self.node(at)?;
        // Without a next node there is nothing to go on with.
        let Ok(next) = self.first_after(at, |n| n.depth <= depth) else { return Err(why) };
        self.passed += 1;
        // What comes next must not work on the actor that was meant for this one.
        self.world.minds.target = None;
        self.asks = 0;
        if let Op::Action(_) = op {
            let here = Place { code: self.code, at };
            self.drop_action([here, self.within.unwrap_or(here)])?;
        }
        // The one inside has been told already.
        if why != ScriptError::WrongType(Value::Nothing) {
            self.note_passed(at, op, &why);
        }
        Ok((Value::Nothing, next))
    }

    fn note_passed(&mut self, at: usize, op: Op, why: &ScriptError) {
        let node = (self.code.index(), at);
        if let Some(known) = self.world.minds.passed.get_mut(&node) {
            known.1 += 1;
            return;
        }
        let number = self.world.actors[self.me.index()].standard.as_ref().map(|s| s.number);
        let behaviour = self.world.mind(self.me).ok().and_then(|m| m.part(self.part)).map(|r| r.behaviour);
        let level = String::from_utf8_lossy(&self.world.session.level).into_owned();
        let (part, (code, at)) = (self.part, node);
        let text = format!("{why:?} at {op:?} in {level}, actor {number:?}, {part:?}, {behaviour:?}, script {code}, node {at}");
        self.world.minds.newly_passed.push(text.clone());
        self.world.minds.passed.insert(node, (text, 1));
    }

    fn eval_node(&mut self, at: usize) -> Step {
        let next = at + 1;
        if self.world.minds.broken.ops.contains(&self.node(at)?.op) {
            return Err(ScriptError::Unknown(self.node(at)?.op));
        }
        match self.node(at)?.op {
            Op::Literal(v) => Ok((v, next)),
            Op::MakeVector => {
                let (x, at) = self.real(next)?;
                let (y, at) = self.real(at)?;
                let (z, at) = self.real(at)?;
                Ok((Value::Vector([x, y, z]), at))
            }
            Op::Condition(id) => {
                let (holds, next) = self.condition(id, next)?;
                Ok((Value::Integer(i32::from(holds)), next))
            }
            Op::Operator(id) => self.operator(id, next),
            Op::Function(id) => self.function(id, next),
            Op::Variable(i) => Ok((self.world.variable(self.me, i)?.value(self.world)?, next)),
            Op::Field(id) => Ok((self.world.field(self.me, id)?, next)),
            Op::Keyword(id) => self.keyword(id, next),
            Op::Action(id) => self.action(id, at),
            Op::Subroutine(id) => self.call(id, at),
            Op::End => Ok((Value::Answer(run::answer::OVER), at)),
            Op::Procedure(id) => {
                self.asks = 0;
                let next = self.procedure(id, next)?;
                Ok((Value::Answer(self.asks & !run::answer::DONE), next))
            }
        }
    }

    fn real(&mut self, at: usize) -> Result<(f32, usize)> {
        let (v, next) = self.eval(at)?;
        Ok((v.as_real()?, next))
    }

    fn integer(&mut self, at: usize) -> Result<(i32, usize)> {
        let (v, next) = self.eval(at)?;
        Ok((v.as_integer()?, next))
    }

    fn vector(&mut self, at: usize) -> Result<(Vec3, usize)> {
        let (v, next) = self.eval(at)?;
        Ok((v.as_vector()?, next))
    }

    fn point(&mut self, at: usize) -> Result<(Waypoint, usize)> {
        match self.eval(at)? {
            (Value::Point(p), next) => Ok((p, next)),
            (Value::Nothing, next) => Ok((None, next)),
            (other, _) => Err(ScriptError::WrongType(other)),
        }
    }

    /// How a control is held; none is like one that nobody ever touched.
    fn control(&mut self, at: usize) -> Result<(Control, usize)> {
        const UNTOUCHED: Control = Control { held: i32::MIN, value: 0.0 };
        match self.eval(at)? {
            (Value::Control(c), next) => Ok((c.map_or(UNTOUCHED, |c| self.world.controls[c.index()]), next)),
            (Value::Nothing, next) => Ok((UNTOUCHED, next)),
            (other, _) => Err(ScriptError::WrongType(other)),
        }
    }

    fn text(&mut self, at: usize) -> Result<(Option<Id<Text>>, usize)> {
        match self.eval(at)? {
            (Value::Text(t), next) => Ok((t, next)),
            (Value::Nothing, next) => Ok((None, next)),
            (Value::TextNumber(-1), next) => Ok((None, next)),
            (Value::TextNumber(n), next) => Ok((self.world.text(n).ok_or(ScriptError::OutOfRange)?, next)),
            (other, _) => Err(ScriptError::WrongType(other)),
        }
    }

    fn network(&mut self, at: usize) -> Result<(Option<Id<Network>>, usize)> {
        match self.eval(at)? {
            (Value::Network(n), next) => Ok((n, next)),
            (Value::Nothing, next) => Ok((None, next)),
            (other, _) => Err(ScriptError::WrongType(other)),
        }
    }

    fn behaviour(&mut self, at: usize) -> Result<(Option<Id<Behaviour>>, usize)> {
        match self.eval(at)? {
            (Value::Behaviour(b), next) => Ok((b, next)),
            (Value::Nothing, next) => Ok((None, next)),
            (other, _) => Err(ScriptError::WrongType(other)),
        }
    }

    fn state(&mut self, at: usize) -> Result<(Option<Id<State>>, usize)> {
        match self.eval(at)? {
            (Value::State(s), next) => Ok((s, next)),
            (Value::Nothing, next) => Ok((None, next)),
            (other, _) => Err(ScriptError::WrongType(other)),
        }
    }

    fn actor(&mut self, at: usize) -> Result<(Option<Id<Actor>>, usize)> {
        let (v, next) = self.eval(at)?;
        Ok((v.as_actor()?, next))
    }

    /// The place after one argument that is not evaluated.
    pub fn skip_one(&self, at: usize) -> Result<usize> {
        let depth = self.node(at)?.depth;
        self.first_after(at, |n| n.depth <= depth)
    }

    /// The place after this argument and all that follow it in the same call.
    pub fn skip_rest(&self, at: usize) -> Result<usize> {
        let depth = self.node(at)?.depth;
        self.first_after(at, |n| n.depth < depth)
    }

    fn first_after(&self, at: usize, stop: impl Fn(&Node) -> bool) -> Result<usize> {
        let after = self.nodes()[at + 1..].iter().position(|n| n.op == Op::End || stop(n));
        after.map(|n| at + 1 + n).ok_or(ScriptError::OutOfNodes)
    }

    /// The actor before a dot.
    fn owner(&mut self, at: usize) -> Result<(Id<Actor>, usize)> {
        let (actor, next) = self.actor(at)?;
        Ok((actor.ok_or(ScriptError::Nobody)?, next))
    }

    /// The actor a function works on.
    fn take_target(&mut self) -> Id<Actor> {
        self.world.minds.target.take().map_or(self.me, |node| self.world.actor_id(node))
    }
}
