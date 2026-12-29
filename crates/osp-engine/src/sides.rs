//! Rooms that the game does not draw because its own picture of 4:3 hardly ever shows them. A wider one does: without them things appear and vanish at
//! its sides whenever the camera comes into another room.
//!
//! Only pictures know of this. No step of the game asks for it.

use crate::math::Vec3;
use crate::scene::SceneNode;
use crate::scenery::Scenery;
use crate::seen::Sight;
use crate::transform::Transform;
use crate::view::{View, Window};
use osp_image::Id;

type Room = Id<SceneNode>;

/// What the last picture showed besides the game's own rooms.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sides {
    shown: Vec<Room>,
    /// Where the camera was.
    eye: Option<Vec3>,
}

/// From the game's own rooms on, each sees its next ones: so many times. With one, large parts still appeared at the doors of Donald's house; with two
/// hardly anything did in long recorded plays that only the wide part shows.
const AWAY: usize = 2;

/// A camera that moves farther than this between two pictures has jumped.
const JUMP: f32 = 2.0;

/// The space that the widest picture there is shows from a camera of the game: 32:9.
pub fn widest_sight(place: &Transform, opening: f32) -> Sight {
    sight_of(place, opening, [HEIGHT * 32 / 9, HEIGHT])
}

/// The same with half as much again to each side, above and below, for actors. The ball that says where one is can be smaller than what it shows: a book floats
/// high above its place. So nothing goes while some of it is still in the picture.
pub fn sight_to_spare(place: &Transform, opening: f32) -> Sight {
    sight_of(place, opening, [HEIGHT * 32 / 9 * 3 / 2, HEIGHT * 3 / 2])
}

const HEIGHT: u32 = 480;

fn sight_of(place: &Transform, opening: f32, size: [u32; 2]) -> Sight {
    let own = [640, HEIGHT];
    let view = View::new(place, opening, own);
    let center = [0, 1].map(|i| view.center[i] + (size[i] - own[i]) as f32 / 2.0);
    Sight::new(&View { size, center, ..view }, &Window::WHOLE)
}

impl Sides {
    /// The rooms to draw from `sector` besides the game's own, before each picture. That is what can be seen from a room that the game draws, and from
    /// there once more, and what was shown before until it has left the widest picture: so nothing vanishes in plain sight as the camera comes into another room.
    /// `is_there`: whether any of a room can be in that picture.
    pub fn look(&mut self, scenery: &Scenery, sector: Room, eye: Vec3, is_there: impl Fn(Room) -> bool) -> &[Room] {
        let has_jumped = self.eye.replace(eye).is_none_or(|last| (0..3).map(|i| (last[i] - eye[i]).powi(2)).sum::<f32>() > JUMP * JUMP);
        let own = scenery.rooms(sector);
        let before = std::mem::take(&mut self.shown);
        let mut near = own.clone();
        for _ in 0..AWAY {
            let next: Vec<Room> = near.iter().flat_map(|room| scenery.rooms(*room)).collect();
            next.into_iter().for_each(|room| if !near.contains(&room) { near.push(room) });
        }
        let mut all: Vec<Room> = own.clone();
        for room in near.into_iter().chain(before.into_iter().filter(|_| !has_jumped)) {
            if !all.contains(&room) && is_there(room) {
                all.push(room);
            }
        }
        // The game's own rooms count as shown, too, for the next picture.
        self.shown = all;
        &self.shown[own.len()..]
    }
}
