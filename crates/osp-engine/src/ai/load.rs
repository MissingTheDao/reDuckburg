//! Reads scripts from an original image.

use super::*;
use osp_image::{Field, Image, LayoutError, Link, OrigLayout};

impl Node {
    /// Size of a node in the image.
    pub const SIZE: u32 = 8;
    pub(super) const END: u8 = 8;
    pub(super) const SUBROUTINE: u8 = 39;

    /// Reads one node. What its number points to becomes part of it.
    pub fn read(image: &Image, at: u32, link: &mut Link) -> Result<Self, LayoutError> {
        let word = u32::from_le_bytes(image.read(at)?);
        // Bytes 4 and 5 are a cache of the original's.
        let [depth, kind] = image.read(at + 6)?;
        let other = |tag| Op::Literal(Value::Other { tag, word });
        let op = match kind {
            0 => Op::Keyword(word),
            1 => Op::Condition(word),
            2 => Op::Operator(word),
            3 => Op::Function(word),
            4 => Op::Procedure(word),
            5 => Op::Action(word),
            Self::END => Op::End,
            9 => Op::Field(word),
            10 | 11 => Op::Variable(word as u8),
            12 => Op::Literal(Value::Integer(word as i32)),
            13 => Op::Literal(Value::Real(f32::from_bits(word))),
            14 => Op::Literal(Value::Control(link.id(word))),
            15 => Op::Literal(Value::Vector(OrigLayout::from_image(image, word, link)?)),
            16 => Op::MakeVector,
            17 => Op::Literal(Value::Other { tag: 0x1a, word: word & 0xffff }),
            18 | 29 => other(0x16),
            19 => other(0x17),
            20 => Op::Literal(Value::Text(link.id(word))),
            21 => other(0x1c),
            22 => other(0x20),
            23 => Op::Literal(Value::Actor(link.id(word))),
            24 => Op::Literal(Value::State(link.id(word))),
            25 => Op::Literal(Value::Node(link.id(word))),
            26 => Op::Literal(Value::Point(link.id(word))),
            27 => Op::Literal(Value::TextNumber(word as i32)),
            28 => Op::Literal(Value::Behaviour(link.id(word))),
            30 => Op::Literal(Value::Sound(word)),
            31 => Op::Literal(Value::Objects(link.id(word))),
            // A pointer to where the picture is noted.
            32 => Op::Literal(Value::Picture(if word == 0 { None } else { OrigLayout::from_image(image, word, link)? })),
            33 => other(0x25),
            34 => other(0x27),
            35 => other(0x28),
            36 => other(0x2a),
            37 => other(0x2b),
            38 => Op::Literal(Value::Network(link.id(word))),
            Self::SUBROUTINE => Op::Subroutine(OrigLayout::from_image(image, at, link)?),
            _ => return Err(LayoutError::BadValue { at: at + 7, what: "kind of script node", value: kind.into() }),
        };
        Ok(Self { op, depth })
    }

}

impl OrigLayout for Code {
    /// Of one node; a script ends with a node that says so.
    const SIZE: u32 = Node::SIZE;
    const FIELDS: &'static [Field] = &[Field { name: "nodes", offset: 0, size: Node::SIZE }];

    fn from_image(image: &Image, mut at: u32, link: &mut Link) -> Result<Self, LayoutError> {
        let mut nodes = Vec::new();
        loop {
            let node = Node::read(image, at, link)?;
            nodes.push(node);
            if node.op == Op::End {
                return Ok(Self { nodes });
            }
            at += Node::SIZE;
        }
    }

    /// Scripts never change.
    fn to_image(&self, _: &mut Image, _: u32, _: &Link) -> Result<(), LayoutError> {
        Ok(())
    }
}
