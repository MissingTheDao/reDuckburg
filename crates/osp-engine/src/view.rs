//! Places on the screen: for what scripts hang there, and where things of the world are seen.

use crate::draw;
use crate::math::{coarse_reciprocal, mul, sin_cos, tan, Vec3, Wide};
use crate::transform::Transform;
use std::f32::consts::{FRAC_PI_2, PI};

/// How a picture is taken, in the original's terms: the screen is a plane of some size at some distance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// Width and height in pixels.
    pub size: [u32; 2],
    pub to_view: Transform,
    /// Of the plane from the eye.
    pub distance: f32,
    /// Pixels per unit on the plane. Below 0: the view's x points to the left and its y up.
    pub scale: [f32; 2],
    pub center: [f32; 2],
    /// Nearer things are not seen.
    pub near: f32,
}

/// The part of the screen that a picture fills, in thousandths. It does not change where things are, only hides them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    pub top: i32,
    pub bottom: i32,
    pub left: i32,
    pub right: i32,
}

impl Window {
    pub const WHOLE: Self = Self { top: 0, bottom: 1000, left: 0, right: 1000 };

    /// Left, top, width and height on a screen of this size.
    pub fn rect(&self, size: [f32; 2]) -> [f32; 4] {
        let part = |thousandths: i32, size: f32| (thousandths as f32 * 0.001 * size).clamp(0.0, size);
        let (left, top) = (part(self.left, size[0]), part(self.top, size[1]));
        let (right, bottom) = (part(self.right, size[0]), part(self.bottom, size[1]));
        [left, top, (right - left).max(0.0), (bottom - top).max(0.0)]
    }
}

/// Width of a pixel, on every screen.
const PIXEL: f32 = 1.0 / 3200.0;
/// What the scripts' pictures are made for.
const USUAL_WIDTH: f32 = 640.0;

impl View {
    /// What a camera actor at `place` sees. `opening` is the angle between the left and the right edge.
    pub fn new(place: &Transform, opening: f32, size: [u32; 2]) -> Self {
        /// The angle between top and bottom is this part of the other one.
        const HEIGHT: f32 = 0.75;
        Self::with(crate::scenery::seen_from(place).rigid_inverse(), opening, opening * HEIGHT, size)
    }

    fn with(to_view: Transform, opening: f32, top_to_bottom: f32, size: [u32; 2]) -> Self {
        const NEAR: f32 = 0.25;
        let [width, height] = size.map(Wide::from);
        let half = |angle: f32| tan(Wide::from(angle) * 0.5);
        let distance = (1.0 / half(opening) * width * Wide::from(PIXEL) * 0.5) as f32;
        let down = half(top_to_bottom) as f32;
        Self {
            size,
            to_view,
            distance,
            scale: [-(1.0 / Wide::from(PIXEL)) as f32, -(height / (Wide::from(distance + distance) * Wide::from(down))) as f32],
            center: [(width * 0.5) as f32, (height * 0.5) as f32],
            near: NEAR,
        }
    }

    /// The stage in front of the world on which scripts hang the display and the menus. Its camera never moves: it stands five
    /// units before the world's origin and looks along the y axis.
    pub fn of_display(size: [u32; 2]) -> Self {
        const OPENING: f32 = 1.5;
        const TOP_TO_BOTTOM: f32 = 1.125;
        // Made by turning half around, then by a right angle, with what `f32` leaves of those angles.
        let half = sin_cos(PI.into()).0;
        let right = sin_cos(FRAC_PI_2.into()).1;
        let mut to_view = Transform::default();
        to_view.set_rotation([[-1.0, half, 0.0], [-half * right, -right, 1.0], [half, 1.0, right]]);
        to_view.set_position([0.0, 0.0, 5.0]);
        Self::with(to_view, OPENING, TOP_TO_BOTTOM, size)
    }

    /// The same for drawing, on a screen that is `screen` large.
    pub fn camera(&self, screen: [f32; 2]) -> draw::Camera {
        let times = [0, 1].map(|i| screen[i] / self.size[i] as f32);
        draw::Camera {
            world_to_view: crate::look::matrix(&self.to_view),
            scale: [0, 1].map(|i| self.scale[i] * self.distance * times[i]),
            center: [0, 1].map(|i| self.center[i] * times[i]),
            near: self.near,
        }
    }

    /// Where a point of the world is on the screen, in pixels. What is not in front of the eye is far outside.
    pub fn place_of(&self, point: Vec3) -> [f32; 2] {
        self.place_in_view(self.to_view.point(point))
    }

    /// The same for a point as the eye has it.
    pub(crate) fn place_in_view(&self, [x, y, depth]: Vec3) -> [f32; 2] {
        const OUTSIDE: f32 = 8000.0;
        if depth < self.near {
            return [x, y].map(|v| -OUTSIDE.copysign(v));
        }
        let nearness = self.distance * coarse_reciprocal(depth);
        [
            (mul(self.scale[0], nearness) * Wide::from(x) + Wide::from(self.center[0])) as f32,
            (mul(self.scale[1], y) * Wide::from(nearness) + Wide::from(self.center[1])) as f32,
        ]
    }

    /// The point in the world behind a part of the screen, from the left and from the top. The depth is such that it lies on
    /// the plane for a very large one and comes from far away for a small one; 0 stands for the eye's own plane.
    pub fn point_at(&self, [across, down, depth]: Vec3) -> Vec3 {
        let [width, height] = self.size;
        let pixel = [(Wide::from(width) * Wide::from(across)) as f32, (Wide::from(height) * Wide::from(down)) as f32];
        let on_plane = |i: usize| (Wide::from(pixel[i]) - Wide::from(self.center[i])) / Wide::from(self.scale[i]);
        let depth = Wide::from(depth);
        let seen = if depth == 0.0 {
            [on_plane(0) as f32, on_plane(1) as f32, 0.0]
        } else {
            [(on_plane(0) / depth) as f32, (on_plane(1) / depth) as f32, ((depth + 1.0) / depth * Wide::from(self.distance)) as f32]
        };
        self.to_view.inverse().point(seen)
    }

    /// By how much things are larger so that they cover the same part of any screen.
    pub fn size_of_pixels(&self) -> f32 {
        mul(self.size[0] as f32, 1.0 / USUAL_WIDTH) as f32
    }
}
