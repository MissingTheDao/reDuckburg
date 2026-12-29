//! What the player can do, and with which keys, buttons and sticks.
//!
//! The level names controls; what makes one of them is a small tree of conditions that lies in the game's shared data. In
//! every step each control counts for how long it is held or not. Scripts only read these numbers.

use crate::math::Wide;
use crate::world::{Control, World};
use osp_image::{Id, Image, LayoutError, Link, OrigLayout};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
    /// Both triggers of a pad.
    Z,
}

/// The state of keyboard and pad in this step.
pub trait Devices {
    /// By its scan code.
    fn key(&self, code: u8) -> bool;
    /// Counted from 1. Without a pad none is down.
    fn button(&self, number: u8) -> bool;
    /// From -32767 to 32767. `None` without a pad.
    fn axis(&self, axis: Axis) -> Option<i16>;
}

/// What makes a control.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trigger {
    Key(u8),
    Button(u8),
    /// An axis between two hundredths of its way.
    Axis { axis: Axis, from: i16, to: i16 },
    /// Another control that is held.
    Control(Id<Control>),
    Either(Box<[Trigger; 2]>),
}

#[derive(Clone, Debug, PartialEq)]
struct Binding {
    control: Id<Control>,
    trigger: Trigger,
    is_on: bool,
}

/// The controls that a level uses and those that they consist of.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Controls {
    /// In the order in which the original looks at them: one that consists of others comes after them.
    bindings: Vec<Binding>,
    keys_before: [u64; 4],
    /// A key went down in this step.
    pub has_new_key: bool,
}

/// Controls start as if they had been let go of a step ago.
const LONG_GONE: i32 = -2;

impl World {
    /// Looks at the devices, for the scripts of this step.
    pub fn step_controls(&mut self, devices: &impl Devices) {
        for binding in self.bindings.bindings.iter().filter(|b| b.is_on) {
            // The original forgets how far the stick is and finds it out again.
            let mut value = 0.0;
            let is_made = binding.trigger.is_made(devices, &self.controls, &mut value);
            let control = &mut self.controls[binding.control.index()];
            control.value = value;
            control.held = match (is_made, control.held) {
                (true, 1..) => control.held.saturating_add(1),
                (true, ..0) => 1,
                (false, 1..) => -1,
                (false, ..0) => control.held.saturating_sub(1),
                (_, 0) => 0,
            };
        }
        self.bindings.note_keys(devices);
    }

    /// As a level begins: all are on, and none is held.
    pub fn restart_controls(&mut self) {
        self.bindings.bindings.iter_mut().for_each(|b| b.is_on = true);
        self.controls.iter_mut().for_each(|c| c.held = LONG_GONE);
    }

    /// Scripts switch single controls off, and on again.
    pub fn switch_control(&mut self, control: Id<Control>, on: bool) {
        if let Some(binding) = self.bindings.bindings.iter_mut().find(|b| b.control == control) {
            binding.is_on = on;
            self.controls[control.index()].held = LONG_GONE;
        }
    }
}

impl Controls {
    /// The key with which Donald hits, talks and takes. Each level has another number for it, but in all of them the space key and the pad's first
    /// button make it.
    pub fn is_for_hitting(&self, control: Id<Control>) -> bool {
        const SPACE: u8 = 57;
        let made_by = |wanted: Trigger| self.bindings.iter().any(|b| b.control == control && b.trigger.has(&wanted));
        made_by(Trigger::Key(SPACE)) && made_by(Trigger::Button(1))
    }

    fn note_keys(&mut self, devices: &impl Devices) {
        let mut now = [0u64; 4];
        for code in (0..=255).filter(|c| has_name(*c) && devices.key(*c)) {
            now[usize::from(code >> 6)] |= 1 << (code & 63);
        }
        self.has_new_key = now.iter().zip(self.keys_before).any(|(now, before)| now & !before != 0);
        self.keys_before = now;
    }

    /// Reads what makes the `known` first controls and those that they consist of. `link` notes the new ones for
    /// [`World::load`]. `list` and `count` are the original's list of all controls.
    pub fn read(
        image: &Image,
        (list, count): (u32, u32),
        mut known: usize,
        link: &mut Link,
    ) -> Result<Self, LayoutError> {
        const SIZE: u32 = 0x18;
        const IS_ON: u32 = 0x14;
        let mut bindings = vec![];
        let mut next = 0;
        while next < known {
            let control = Id::<Control>::new(next as u32);
            next += 1;
            let at = link.addr(Some(control))?;
            if at < list || at - list >= SIZE * count {
                return Err(LayoutError::BadValue { at, what: "place of a control", value: at });
            }
            let tree = u32::from_image(image, at + 4, link)?;
            let (trigger, _) = Trigger::read(image, tree, link)?;
            trigger.others(&mut |other| known = known.max(other.index() + 1));
            let [is_on] = image.read(at + IS_ON)?;
            bindings.push((at, Binding { control, trigger, is_on: is_on != 0 }));
        }
        bindings.sort_by_key(|(at, _)| *at);
        Ok(Self { bindings: bindings.into_iter().map(|b| b.1).collect(), ..Self::default() })
    }
}

/// Whether "press any key" counts it. These are the keys with a name in the menu of the controls: the locks, Tab, Pause and
/// a few more have none.
fn has_name(code: u8) -> bool {
    matches!(code,
        1..=14 | 16..=25 | 27..=57 | 59..=68 | 71..=83 | 86..=88 | 156 | 157 | 181 | 184 | 199..=201 | 203 | 205 | 207..=211)
}

impl Trigger {
    /// Whether this is one of the things that make it. Controls that it consists of are not looked into.
    fn has(&self, wanted: &Self) -> bool {
        self == wanted || matches!(self, Self::Either(two) if two.iter().any(|t| t.has(wanted)))
    }

    /// Looks at both sides of an "either" whatever the first says. Of several sticks the last one gives the value.
    fn is_made(&self, devices: &impl Devices, controls: &[Control], value: &mut f32) -> bool {
        match self {
            Self::Key(code) => devices.key(*code),
            Self::Button(number) => devices.button(*number),
            Self::Axis { axis, from, to } => {
                let Some(place) = devices.axis(*axis) else { return false };
                let percent = Wide::from(place) / 32767.0 * 100.0;
                let is_there = (i32::from(*from)..=i32::from(*to)).contains(&(percent as i32));
                if is_there {
                    *value = percent as f32;
                }
                is_there
            }
            Self::Control(other) => controls[other.index()].held > 0,
            Self::Either(sides) => {
                let [first, second] = sides.each_ref().map(|s| s.is_made(devices, controls, value));
                first || second
            }
        }
    }

    fn others(&self, f: &mut impl FnMut(Id<Control>)) {
        match self {
            Self::Control(other) => f(*other),
            Self::Either(sides) => sides.iter().for_each(|s| s.others(f)),
            _ => {}
        }
    }

    /// Reads a tree that lies in cells of eight bytes, each node before what belongs to it. Gives the place behind it.
    fn read(image: &Image, at: u32, link: &mut Link) -> Result<(Self, u32), LayoutError> {
        const CELL: u32 = 8;
        const EITHER: u16 = 0xf002;
        const KEY: u16 = 0xf006;
        const CONTROL: u16 = 0xf00a;
        const AXIS: u16 = 0xf010;
        const BUTTON: u16 = 0xf01a;
        /// Button 1 has this number; those before are the four sides of a cross.
        const FIRST_BUTTON: i16 = 10;
        let half = |cell: u32| image.read(at + CELL * cell).map(i16::from_le_bytes);
        let kind = u16::from_le_bytes(image.read(at)?);
        let unknown = |what, value: i16| LayoutError::BadValue { at, what, value: value as u16 as u32 };
        // How many steps it may be held. No control that a level uses has a limit.
        let any_time = |cell: u32| match image.read(at + CELL * cell + 5)? {
            [0, 0xff] => Ok(()),
            [least, _] => Err(unknown("time of a control", least.into())),
        };
        Ok(match kind {
            EITHER => {
                let (first, next) = Self::read(image, at + CELL, link)?;
                let (second, next) = Self::read(image, next, link)?;
                (Self::Either(Box::new([first, second])), next)
            }
            KEY => {
                any_time(1)?;
                let code = half(1)?;
                (Self::Key(code.try_into().map_err(|_| unknown("key", code))?), at + 2 * CELL)
            }
            CONTROL => {
                let other = u32::from_image(image, at + CELL, link)?;
                let other = link.id(other);
                (Self::Control(other.ok_or(unknown("control", 0))?), at + 2 * CELL)
            }
            AXIS => {
                let axis = match (half(1)?, half(2)?) {
                    (0, 4) => Axis::X,
                    (0, 5) => Axis::Y,
                    (0, 6) => Axis::Z,
                    (_, axis) => return Err(unknown("axis", axis)),
                };
                (Self::Axis { axis, from: half(3)?, to: half(4)? }, at + 5 * CELL)
            }
            BUTTON => {
                any_time(2)?;
                let number = half(2)?;
                match (half(1)?, u8::try_from(number - FIRST_BUTTON + 1)) {
                    (0, Ok(button @ 1..=32)) => (Self::Button(button), at + 3 * CELL),
                    _ => return Err(unknown("button of a pad", number)),
                }
            }
            _ => return Err(unknown("kind of condition for a control", kind as i16)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_for_hitting_is_known_by_what_makes_it() {
        let two = |a, b| Trigger::Either(Box::new([a, b]));
        let triggers = [
            two(two(two(two(Trigger::Button(1), Trigger::Key(57)), Trigger::Key(46)), Trigger::Key(48)), Trigger::Key(31)),
            two(Trigger::Button(1), Trigger::Key(14)),
            two(Trigger::Button(2), Trigger::Key(57)),
        ];
        let bindings = triggers.into_iter().zip(0..).map(|(trigger, i)| Binding { control: Id::new(i), trigger, is_on: true }).collect();
        let controls = Controls { bindings, ..Controls::default() };
        assert_eq!([0, 1, 2, 3].map(|i| controls.is_for_hitting(Id::new(i))), [true, false, false, false]);
    }
}
