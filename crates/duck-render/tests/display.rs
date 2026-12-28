//! Groups on the display stay together in wide pictures.

use duck_game::display::{Group, BOSS};
use duck_render::frame::{build, Shape};
use osp_engine::draw::{Camera, DrawList, Material, Rgba8, Space, Vertex, View, IDENTITY};

/// Where the middle of something at a place is in the picture, in hundredths of the height, from the middle of the picture.
fn shown(place: [f32; 2], edge: f32, size: (u32, u32)) -> [f32; 2] {
    let camera = Camera { world_to_view: IDENTITY, scale: [320.0, 240.0], center: [320.0, 240.0], near: 0.1 };
    let mut list = DrawList { screen: [640.0, 480.0], ..DrawList::default() };
    list.views.push(View { rect: [0.0, 0.0, 640.0, 480.0], camera, clear: None, items: vec![] });
    list.edge = edge;
    let [x, y] = [place[0] / 50.0 - 1.0, place[1] / 50.0 - 1.0];
    let corners = [[x - 0.01, y, 1.0], [x + 0.01, y, 1.0], [x, y, 1.0]];
    list.push(Space::World { object_to_world: IDENTITY }, Material::default(), &corners.map(|pos| Vertex { pos, uv: [0.0; 2], color: Rgba8::WHITE }), &[[0, 1, 2]]);
    let shape = Shape { size, aspect: size.0 as f32 / size.1 as f32, shifted_pixels: false, smooth_cutouts: false, display_at_edges: true, sorted_limit: usize::MAX };
    let [x, y, _, w] = build(&list, &shape).corners[2].clip;
    [x / w * 50.0 * shape.aspect, y / w * 50.0]
}

/// A simpler rule, to compare with: whatever lies in the outer 30 hundredths of the original's screen goes to the edge by itself.
fn by_place(place: [f32; 2]) -> f32 {
    f32::from(i8::from(place[0] >= 70.0) - i8::from(place[0] <= 30.0))
}

/// The greatest change of a distance between two things of a group, against the original's picture, over all shapes; and how far
/// something of it is outside.
fn changes(group: Group, edge: impl Fn([f32; 2]) -> f32) -> [f32; 2] {
    let mut most = [0.0, f32::NEG_INFINITY];
    for size in [(1600, 1000), (1920, 1080), (3440, 1440), (3840, 1080)] {
        let half = 50.0 * size.0 as f32 / size.1 as f32;
        for row in group.places() {
            let at = |size, stays: bool| row.iter().map(|p| shown(*p, if stays { 0.0 } else { edge(*p) }, size)).collect::<Vec<_>>();
            let (usual, wide) = (at((640, 480), true), at(size, false));
            for i in 0..row.len() {
                most[1] = most[1].max(wide[i][0].abs() - half);
                for j in 0..i {
                    let apart = |all: &[[f32; 2]]| [0, 1].map(|k| all[i][k] - all[j][k]);
                    let (a, b) = (apart(&usual), apart(&wide));
                    most[0] = most[0].max((a[0] - b[0]).abs()).max((a[1] - b[1]).abs());
                }
            }
        }
    }
    most
}

#[test]
fn groups_stay_together_and_in_the_picture() {
    for group in Group::ALL {
        let [torn, outside] = changes(group, |_| group.edge());
        assert!(torn < 0.01 && outside < 0.0, "{group:?}: {torn} {outside}");
    }
}

/// The fault that a player found: the row of what was found was torn into three.
#[test]
fn by_their_place_alone_they_do_not() {
    assert!(changes(Group::Found, by_place)[0] > 5.0);
}

#[test]
fn counters_keep_their_distance_from_the_edge() {
    let from_edge = |place: [f32; 2], edge: f32, size: (u32, u32)| 50.0 * size.0 as f32 / size.1 as f32 - shown(place, edge, size)[0].abs();
    for group in [Group::Stars, Group::Lives, Group::Boss, Group::Power] {
        for place in group.places().iter().copied().flatten() {
            let usual = from_edge(*place, 0.0, (640, 480));
            assert!((from_edge(*place, group.edge(), (3440, 1440)) - usual).abs() < 0.01, "{group:?} {place:?}");
        }
    }
}

/// They wait to the right of the original's picture, and that has to be to the right of a wide one too.
#[test]
fn the_faces_of_a_boss_come_in_from_the_real_right_edge() {
    for size in [(640, 480), (1600, 1000), (1920, 1080), (3440, 1440), (3840, 1080)] {
        let half = 50.0 * size.0 as f32 / size.1 as f32;
        let way: Vec<f32> = (50..=1500).map(|x| x as f32 / 10.0).map(|x| shown([x, 6.0], BOSS.at(x), size)[0]).collect();
        let at = |x: f32| way[(x * 10.0) as usize - 50];
        for x in [100.0, 110.0, 139.0, 150.0] {
            assert!(at(x) > half - 0.01, "{size:?}: a face that waits at {x} is seen at {}", at(x));
        }
        // At their places as far from the left edge as in 4:3, and never back on the way.
        for x in [8.5, 16.0, 24.0] {
            assert!((at(x) + half - x * 4.0 / 3.0).abs() < 0.02, "{size:?}: {x} at {}", at(x));
        }
        assert!(way.windows(2).all(|w| w[1] > w[0]), "{size:?}");
    }
}
