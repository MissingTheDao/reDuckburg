//! Which button picture a prompt shows: a part of the pad in the drawing style of the pad's maker.

use crate::controls::Part;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    Xbox,
    PlayStation,
    Switch,
    GameCube,
    Steam,
    /// Unknown maker: the four buttons as a cross with one filled.
    Generic,
}

/// Name of a picture, the same for the picture file: `playstation/cross`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Glyph {
    pub family: Family,
    pub name: &'static str,
}

impl Family {
    pub const ALL: [Self; 6] = [Self::Xbox, Self::PlayStation, Self::Switch, Self::GameCube, Self::Steam, Self::Generic];

    /// From USB vendor and product, SDL's gamepad type, and whether this machine is a Steam Deck. Steam's virtual pads carry
    /// the type of the pad behind them, on a Deck they are its own controls; the Steam Controller of 2015 has Xbox letters.
    pub fn of(vendor: u16, product: u16, sdl_type: i32, steam_deck: bool) -> Self {
        let by_type = |unknown| match sdl_type {
            2 | 3 => Self::Xbox,
            4..=6 => Self::PlayStation,
            7..=10 => Self::Switch,
            11 => Self::GameCube,
            12 => Self::Steam,
            _ => unknown,
        };
        match (vendor, product) {
            (0x28de, 0x11ff) if !steam_deck => by_type(Self::Xbox),
            (0x28de, 0x1100..=0x11fe) => Self::Xbox,
            (0x28de, _) => Self::Steam,
            _ => by_type(Self::Generic),
        }
    }

    pub fn folder(self) -> &'static str {
        match self {
            Self::Xbox => "xbox",
            Self::PlayStation => "playstation",
            Self::Switch => "switch",
            Self::GameCube => "gamecube",
            Self::Steam => "steam",
            Self::Generic => "generic",
        }
    }

    pub fn glyph(self, part: Part) -> Glyph {
        use Family::*;
        // Xbox (and Steam), PlayStation, Switch, GameCube, generic.
        let [xbox, playstation, switch, gamecube, generic] = match part {
            Part::South => ["a", "cross", "b", "a", "south"],
            Part::East => ["b", "circle", "a", "x", "east"],
            Part::West => ["x", "square", "y", "b", "west"],
            Part::North => ["y", "triangle", "x", "y", "north"],
            Part::LeftShoulder => ["lb", "l1", "l", "l", "l1"],
            Part::RightShoulder => ["rb", "r1", "r", "z", "r1"],
            Part::LeftTrigger => ["lt", "l2", "zl", "l", "l2"],
            Part::RightTrigger => ["rt", "r2", "zr", "r", "r2"],
            Part::Back => ["view", "create", "minus", "minus", "back"],
            Part::Start => ["menu", "options", "plus", "start", "start"],
            Part::LeftStickPress => ["left_stick_press"; 5],
            Part::RightStickPress => ["right_stick_press"; 5],
            Part::Up => ["up"; 5],
            Part::Down => ["down"; 5],
            Part::Left => ["left"; 5],
            Part::Right => ["right"; 5],
            Part::LeftStick => ["left_stick"; 5],
            Part::RightStick => ["right_stick"; 5],
        };
        let name = match self {
            Xbox | Steam => xbox,
            PlayStation => playstation,
            Switch => switch,
            GameCube => gamecube,
            Generic => generic,
        };
        Glyph { family: self, name }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn families() {
        let of = |v, p, t| Family::of(v, p, t, false);
        assert_eq!(of(0x045e, 0x02ea, 3), Family::Xbox);
        assert_eq!(of(0x054c, 0x0ce6, 6), Family::PlayStation);
        assert_eq!(of(0x057e, 0x2009, 7), Family::Switch);
        assert_eq!(of(0x057e, 0x0337, 11), Family::GameCube);
        assert_eq!(of(0x28de, 0x11ff, 5), Family::PlayStation);
        assert_eq!(Family::of(0x28de, 0x11ff, 2, true), Family::Steam);
        assert_eq!(of(0x28de, 0x1142, 12), Family::Xbox);
        assert_eq!(of(0x28de, 0x1205, 0), Family::Steam);
        assert_eq!(of(0x1209, 1, 1), Family::Generic);
    }

    #[test]
    fn same_place_other_print() {
        let south = Family::ALL.map(|f| f.glyph(Part::South).name);
        assert_eq!(south, ["a", "cross", "b", "a", "a", "south"]);
    }
}
