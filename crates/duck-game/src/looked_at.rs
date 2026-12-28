//! Which rooms at the sides (`filled_sides`) may also fill the middle of a wide picture, where the game's own shows the sky or a gap.
//!
//! Most of them look there like houses and hills farther off. But some show their backs or end in the open, because nobody was meant to see them from
//! there. So the middle is only filled by those that a play has shown and that were looked at; all others stay beside it.

use osp_engine::draw::Fills;

/// Rooms by their number in the level's file: the one the camera is in, and the one that fills.
type Pair = (u16, u16);

/// Of a level: the pairs that look right everywhere, and those that do not even look right beside the middle, where they would be cut off.
fn pairs(level: &str) -> (&'static [Pair], &'static [Pair]) {
    match level {
        "city_2_b" => (&[(122, 80)], &[]),
        "edge" => (&[(103, 138), (111, 135), (113, 142), (115, 142), (117, 118), (121, 135)], &[]),
        "Forest_1_B" => (&[(117, 119)], &[]),
        "forest_chase" => (&[(80, 122), (113, 106), (114, 106), (114, 118), (116, 120)], &[]),
        "Haunted_3_1" => (&[(119, 120), (123, 125), (125, 131), (125, 132), (128, 115), (128, 129)], &[]),
        "Haunted_3_2" => (&[(122, 125), (122, 126)], &[]),
        "Inca_4_1" => (&[(77, 115), (95, 115), (119, 101)], &[]),
        "inca_4_3" => (&[(120, 122), (122, 120)], &[]),
        "inca_4_b" => (&[(125, 127)], &[]),
        "sidewalk" => (&[(93, 156), (93, 157), (128, 153), (128, 170), (129, 171), (131, 155), (132, 156), (132, 157), (138, 162), (138, 166), (141, 164), (142, 165)], &[(93, 136), (132, 136), (135, 139), (135, 140), (136, 139), (136, 140)]),
        "TheHike" => (&[(101, 116), (107, 101), (108, 101), (113, 86), (113, 125), (113, 126), (113, 127), (114, 104), (115, 125), (116, 86), (116, 125), (116, 126), (116, 127), (116, 128), (117, 86), (118, 126), (119, 126)], &[]),
        "trail" => (&[(81, 119), (99, 107), (100, 107), (117, 119)], &[]),
        _ => (&[], &[]),
    }
}

/// How `room` fills a picture from `from`.
pub fn fills(level: &str, from: usize, room: usize) -> Fills {
    let (everywhere, never) = pairs(level);
    let is_in = |pairs: &[Pair]| pairs.iter().any(|(f, r)| (usize::from(*f), usize::from(*r)) == (from, room));
    match () {
        _ if is_in(everywhere) => Fills::Everywhere,
        _ if is_in(never) => Fills::No,
        _ => Fills::Beside,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_was_looked_at_fills_the_middle() {
        assert_eq!(fills("sidewalk", 128, 170), Fills::Everywhere);
        assert_eq!(fills("sidewalk", 135, 139), Fills::No, "a bare grey wall over the roofs");
        // The other way round, and in another level, nobody has seen it.
        assert_eq!((fills("sidewalk", 170, 128), fills("trail", 128, 170)), (Fills::Beside, Fills::Beside));
    }
}
