//! Suns of our own for the shadows of the figures. In more than half of the levels the light on the figures comes from straight above, whatever
//! is painted around them, and everybody would stand on their own shadow. Only the direction of shadows goes by these; how bright a figure
//! is does not.

use osp_engine::figure_shadows::OwnSun;

/// Degrees around the vertical (0 along x, 90 along y) and above the horizon.
type Place = (f32, f32);

/// In place of a sun straight above, where no other place is better: most cameras look along y, so shadows fall towards the player, where
/// they are seen, and the painted light of the levels that have a clear one comes from about there, too.
const USUAL: Place = (90.0, 55.0);

/// Levels with another place (90 above the horizon: straight above), whether it stands in for all suns or only for those straight above, and why.
const OTHERS: &[(&str, Place, bool, &str)] = &[
    ("trail", (90.0, 50.0), false, "the painted light comes from 90, 44"),
    ("TheHike", (100.0, 50.0), false, "the painted light comes from 100, 27"),
    ("brush", (79.0, 60.0), false, "the painted light comes from 79, 85"),
    ("Haunted_3_2", (149.0, 60.0), false, "the painted light comes from 149, 67"),
    ("forest_Boss", (90.0, 90.0), true, "the boss jumps high on a small hill: straight below him his shadow says where he comes down, and lies on the hill as a whole"),
    ("edge", (25.0, 50.0), true, "the painted light comes from 25, 36, and the game's sun stands behind the camera: shadows would hide behind the figures"),
];

/// The sun of a level, by its name.
pub fn own_sun(level: &str) -> OwnSun {
    let other = OTHERS.iter().find(|o| o.0.eq_ignore_ascii_case(level));
    let ((around, height), instead_of_all) = other.map_or((USUAL, false), |o| (o.1, o.2));
    OwnSun::at(around, height, instead_of_all)
}
