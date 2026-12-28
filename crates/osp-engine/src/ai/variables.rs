//! Variables of the scripts. Each has a type that the level declares, and a value put in is made to fit.

use super::mind::Behaviour;
use super::{Result, ScriptError, Value};
use crate::figure::State;
use crate::math::Vec3;
use crate::routes::{Network, Waypoint};
use crate::scene::SceneNode;
use crate::world::{Content, World};
use osp_image::{Id, Image, LayoutError, Link, OrigLayout};

/// The declaration of one variable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub kind: u8,
    /// Where saved games keep it, 0 for nowhere.
    pub saved: u16,
    /// Up to which occasion it gets its first value back: 0 never.
    pub starts_again: u32,
}

impl Slot {
    const SIZE: u32 = 16;

    pub(super) fn read_all(image: &Image, declaration: u32, link: &mut Link) -> Result<Vec<Self>, LayoutError> {
        let list = u32::from_image(image, declaration + 4, link)?;
        let [count] = image.read(declaration + 0xc)?;
        let one = |i| {
            let [_, kind, saved, starts_again] = <[u32; 4]>::from_image(image, list + Self::SIZE * i, link)?;
            Ok(Self { kind: kind as u8, saved: saved as u16, starts_again })
        };
        (0..u32::from(count)).map(one).collect()
    }

    /// Where the original has the variable in every block of them.
    pub(super) fn offset(image: &Image, declaration: u32, index: usize) -> Result<u32, LayoutError> {
        let list = u32::from_le_bytes(image.read(declaration + 4)?);
        Ok(u32::from_le_bytes(image.read(list + Self::SIZE * index as u32)?))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Variable {
    Byte(i8),
    UnsignedByte(u8),
    Short(i16),
    UnsignedShort(u16),
    Integer(i32),
    Real(f32),
    Vector(Vec3),
    /// An actor, by its place in the scene.
    Actor(Option<Id<SceneNode>>),
    Behaviour(Option<Id<Behaviour>>),
    State(Option<Id<State>>),
    Point(Waypoint),
    Network(Option<Id<Network>>),
    TextNumber(i32),
    /// Something that no ported function looks into yet; the kind says what.
    Other { kind: u8, word: u32 },
    Array(Vec<Variable>),
}

/// Kinds in declarations.
mod kind {
    pub const VECTOR: u8 = 11;
    pub const ARRAYS: std::ops::RangeInclusive<u8> = 18..=23;
}

/// Kinds of [`Variable::Other`] and the tags of their values.
const TAGS: [(u8, u32); 2] = [(15, 0x26), (16, 0x2b)];

impl Variable {
    /// Reads a block of variables. `declaration` says where each is.
    pub(super) fn read_all(image: &Image, block: u32, declaration: u32, link: &mut Link) -> Result<Vec<Self>, LayoutError> {
        let slots = Slot::read_all(image, declaration, link)?;
        let one = |(i, slot): (usize, &Slot)| Self::read(image, block + Slot::offset(image, declaration, i)?, slot.kind, link);
        slots.iter().enumerate().map(one).collect()
    }

    fn read(image: &Image, at: u32, kind: u8, link: &mut Link) -> Result<Self, LayoutError> {
        Ok(match kind {
            0 | 1 => Self::Byte(OrigLayout::from_image(image, at, link)?),
            2 => Self::UnsignedByte(OrigLayout::from_image(image, at, link)?),
            3 => Self::Short(OrigLayout::from_image(image, at, link)?),
            4 => Self::UnsignedShort(OrigLayout::from_image(image, at, link)?),
            5 | 6 => Self::Integer(OrigLayout::from_image(image, at, link)?),
            7 => Self::Real(OrigLayout::from_image(image, at, link)?),
            9 => Self::Actor(OrigLayout::from_image(image, at, link)?),
            kind::VECTOR => Self::Vector(OrigLayout::from_image(image, at, link)?),
            12 => Self::Behaviour(OrigLayout::from_image(image, at, link)?),
            13 => Self::State(OrigLayout::from_image(image, at, link)?),
            8 => Self::Point(OrigLayout::from_image(image, at, link)?),
            14 => Self::TextNumber(OrigLayout::from_image(image, at, link)?),
            17 => Self::Network(OrigLayout::from_image(image, at, link)?),
            15 | 16 => Self::Other { kind, word: OrigLayout::from_image(image, at, link)? },
            _ if kind::ARRAYS.contains(&kind) => {
                let element = u32::from_image(image, at, link)? as u8;
                let [count] = image.read(at + 4)?;
                let size = if element == kind::VECTOR { 12 } else { 4 };
                let one = |i| Self::read(image, at + 8 + size * i, element, link);
                Self::Array((0..u32::from(count)).map(one).collect::<Result<_, _>>()?)
            }
            _ => return Err(LayoutError::BadValue { at, what: "kind of variable", value: kind.into() }),
        })
    }

    pub(super) fn write(&self, image: &mut Image, at: u32, link: &Link) -> Result<(), LayoutError> {
        match self {
            Self::Byte(x) => x.to_image(image, at, link),
            Self::UnsignedByte(x) => x.to_image(image, at, link),
            Self::Short(x) => x.to_image(image, at, link),
            Self::UnsignedShort(x) => x.to_image(image, at, link),
            Self::Integer(x) => x.to_image(image, at, link),
            Self::Real(x) => x.to_image(image, at, link),
            Self::Vector(x) => x.to_image(image, at, link),
            Self::Actor(x) => x.to_image(image, at, link),
            Self::Behaviour(x) => x.to_image(image, at, link),
            Self::State(x) => x.to_image(image, at, link),
            Self::Point(x) => x.to_image(image, at, link),
            Self::Network(x) => x.to_image(image, at, link),
            Self::TextNumber(x) => x.to_image(image, at, link),
            Self::Other { word, .. } => word.to_image(image, at, link),
            Self::Array(items) => {
                let size = if matches!(items.first(), Some(Self::Vector(_))) { 12 } else { 4 };
                items.iter().zip(0..).try_for_each(|(x, i)| x.write(image, at + 8 + size * i, link))
            }
        }
    }

    /// The value as scripts see it.
    pub fn value(&self, world: &World) -> Result<Value> {
        Ok(match *self {
            Self::Byte(x) => Value::Integer(x.into()),
            Self::UnsignedByte(x) => Value::Integer(x.into()),
            Self::Short(x) => Value::Integer(x.into()),
            Self::UnsignedShort(x) => Value::Integer(x.into()),
            Self::Integer(x) => Value::Integer(x),
            Self::Real(x) => Value::Real(x),
            Self::Vector(x) => Value::Vector(x),
            Self::Actor(node) => Value::Actor(node.and_then(|n| match world.nodes[n.index()].content {
                Content::Actor(actor) => Some(actor),
                _ => None,
            })),
            Self::Behaviour(x) => Value::Behaviour(x),
            Self::State(x) => Value::State(x),
            Self::Point(x) => Value::Point(x),
            Self::Network(x) => Value::Network(x),
            Self::TextNumber(x) => Value::TextNumber(x),
            Self::Other { kind, word } => {
                let (_, tag) = TAGS.iter().find(|(k, _)| *k == kind).expect("a tag for every kind");
                Value::Other { tag: *tag, word }
            }
            Self::Array(_) => return Err(ScriptError::OutOfRange),
        })
    }

    /// Puts a value in.
    pub fn set(&mut self, value: Value, world: &World) -> Result<()> {
        let value = match (value, &*self) {
            (Value::Nothing, Self::TextNumber(_)) => Value::TextNumber(-1),
            (Value::Nothing, Self::Vector(_)) => Value::Vector([0.0; 3]),
            (Value::Nothing, _) => Value::Integer(0),
            _ => value,
        };
        match self {
            // What is too large loses its upper part.
            Self::Byte(x) => *x = whole(value)? as i8,
            Self::UnsignedByte(x) => *x = whole(value)? as u8,
            Self::Short(x) => *x = whole(value)? as i16,
            Self::UnsignedShort(x) => *x = whole(value)? as u16,
            Self::Integer(x) => *x = whole(value)?,
            Self::Real(x) => *x = value.as_real()?,
            Self::Vector(x) => *x = value.as_vector()?,
            Self::Actor(x) => {
                *x = match value {
                    Value::Integer(0) | Value::Actor(None) => None,
                    Value::Actor(Some(actor)) => world.scene_node_of(actor),
                    _ => return Err(ScriptError::WrongType(value)),
                }
            }
            Self::Behaviour(x) => {
                *x = match value {
                    Value::Integer(0) => None,
                    Value::Behaviour(b) => b,
                    _ => return Err(ScriptError::WrongType(value)),
                }
            }
            Self::State(x) => {
                *x = match value {
                    Value::Integer(0) => None,
                    Value::State(s) => s,
                    _ => return Err(ScriptError::WrongType(value)),
                }
            }
            Self::Point(x) => {
                *x = match value {
                    Value::Integer(0) => None,
                    Value::Point(p) => p,
                    _ => return Err(ScriptError::WrongType(value)),
                }
            }
            Self::Network(x) => {
                *x = match value {
                    Value::Integer(0) => None,
                    Value::Network(n) => n,
                    _ => return Err(ScriptError::WrongType(value)),
                }
            }
            Self::TextNumber(x) => {
                *x = match value {
                    Value::TextNumber(n) | Value::Integer(n) => n,
                    _ => return Err(ScriptError::WrongType(value)),
                }
            }
            Self::Other { word, .. } => {
                *word = match value {
                    Value::Other { word, .. } => word,
                    Value::Integer(n) => n as u32,
                    _ => return Err(ScriptError::WrongType(value)),
                }
            }
            Self::Array(_) => return Err(ScriptError::OutOfRange),
        }
        Ok(())
    }

    /// As a kept game has it. Only numbers can be kept: levels mark nothing else.
    pub(crate) fn bytes(&self) -> Vec<u8> {
        match *self {
            Self::Byte(x) => x.to_le_bytes().to_vec(),
            Self::UnsignedByte(x) => vec![x],
            Self::Short(x) => x.to_le_bytes().to_vec(),
            Self::UnsignedShort(x) => x.to_le_bytes().to_vec(),
            Self::Integer(x) => x.to_le_bytes().to_vec(),
            Self::Real(x) => x.to_le_bytes().to_vec(),
            Self::TextNumber(x) => x.to_le_bytes().to_vec(),
            Self::Other { word, .. } => word.to_le_bytes().to_vec(),
            _ => vec![],
        }
    }

    /// Takes as many bytes as [`Self::bytes`] gives.
    pub(crate) fn set_bytes(&mut self, bytes: &[u8]) {
        fn array<const N: usize>(bytes: &[u8]) -> [u8; N] {
            bytes.try_into().expect("as many bytes as were written")
        }
        match self {
            Self::Byte(x) => *x = i8::from_le_bytes(array(bytes)),
            Self::UnsignedByte(x) => *x = u8::from_le_bytes(array(bytes)),
            Self::Short(x) => *x = i16::from_le_bytes(array(bytes)),
            Self::UnsignedShort(x) => *x = u16::from_le_bytes(array(bytes)),
            Self::Integer(x) | Self::TextNumber(x) => *x = i32::from_le_bytes(array(bytes)),
            Self::Real(x) => *x = f32::from_le_bytes(array(bytes)),
            Self::Other { word, .. } => *word = u32::from_le_bytes(array(bytes)),
            _ => {}
        }
    }

    pub fn item(&self, index: u8) -> Result<&Self> {
        match self {
            Self::Array(items) => items.get(usize::from(index)).ok_or(ScriptError::OutOfRange),
            _ => Err(ScriptError::OutOfRange),
        }
    }

    pub fn item_mut(&mut self, index: u8) -> Result<&mut Self> {
        match self {
            Self::Array(items) => items.get_mut(usize::from(index)).ok_or(ScriptError::OutOfRange),
            _ => Err(ScriptError::OutOfRange),
        }
    }
}

/// A number for a whole variable. Real numbers are cut; those out of range become the largest number, or the smallest
/// but one.
fn whole(value: Value) -> Result<i32> {
    match value {
        Value::Real(x) if x.abs() < 2_147_483_648.0 => Ok(x as i32),
        Value::Real(x) => Ok(if x <= 0.0 { i32::MIN + 1 } else { i32::MAX }),
        _ => value.as_integer(),
    }
}
