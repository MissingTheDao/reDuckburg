//! Position, rotation and scale of a node.

use crate::math::*;
use osp_image::{orig_enum, orig_struct};

orig_enum! {
    /// What a transform can contain at most. Shortcuts depend on it, so it is part of the state.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
    pub enum Kind: u32 {
        /// Never set up. Treated like `Scaled` by the setters.
        #[default]
        Unset = 0,
        Identity = 1,
        Translation = 2,
        Rigid = 3,
        Scaled = 4,
    }
}

orig_struct! {
    /// `p -> linear * p + position`.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Transform: 0x58 {
        0x00 kind: Kind,
        0x04 position: Vec3,
        /// Without the scale.
        0x10 rotation: Mat3,
        /// Rotation and scale; equal to `rotation` up to `Rigid`.
        0x34 linear: Mat3,
    }
}

impl Default for Transform {
    fn default() -> Self {
        Self { kind: Kind::Identity, position: [0.0; 3], rotation: IDENTITY, linear: IDENTITY }
    }
}

impl Transform {
    pub fn point(&self, p: Vec3) -> Vec3 {
        match self.kind {
            Kind::Translation => add(self.position, p),
            // Rounded before the position is added.
            Kind::Rigid => add(self.position, apply(&self.rotation, p)),
            Kind::Scaled => add(self.position, apply(&self.linear, p)),
            Kind::Unset | Kind::Identity => p,
        }
    }

    /// Turns and scales, does not move.
    pub fn direction(&self, v: Vec3) -> Vec3 {
        match self.kind {
            Kind::Rigid => apply(&self.rotation, v),
            Kind::Scaled => apply(&self.linear, v),
            _ => v,
        }
    }

    /// Turns only.
    pub fn turn(&self, v: Vec3) -> Vec3 {
        match self.kind {
            Kind::Rigid | Kind::Scaled => apply(&self.rotation, v),
            _ => v,
        }
    }

    /// First `inner`, then `self`.
    pub fn then_after(&self, inner: &Self) -> Self {
        if self.kind == Kind::Identity {
            return *inner;
        }
        if inner.kind == Kind::Identity {
            return *self;
        }
        let kind = self.kind.max(inner.kind);
        let rotation = product(&self.rotation, &inner.rotation);
        Self {
            kind,
            position: std::array::from_fn(|i| {
                let from = |axis: usize| mul(inner.position[axis], self.linear[axis][i]);
                (Wide::from(self.position[i]) + from(0) + from(1) + from(2)) as f32
            }),
            rotation,
            linear: if kind < Kind::Scaled { rotation } else { product(&self.linear, &inner.linear) },
        }
    }

    /// The inverse, ignoring any scale: the result of a scaled transform is rigid.
    pub fn rigid_inverse(&self) -> Self {
        match self.kind {
            Kind::Identity => Self::default(),
            Kind::Translation => {
                Self { kind: Kind::Translation, position: self.position.map(|x| -x), ..Self::default() }
            }
            _ => {
                let rotation = transposed(&self.rotation);
                let position = apply(&rotation, self.position.map(|x| -x));
                Self { kind: Kind::Rigid, position, rotation, linear: rotation }
            }
        }
    }

    pub fn inverse(&self) -> Self {
        if self.kind < Kind::Scaled {
            return self.rigid_inverse();
        }
        let linear = inverse_matrix(&self.linear);
        Self {
            kind: Kind::Scaled,
            position: apply(&linear, self.position.map(|x| -x)),
            rotation: transposed(&self.rotation),
            linear,
        }
    }

    /// Makes the axes right-angled and of length 1 again, keeping the z axis' plane. Drops the scale.
    pub fn orthonormalize(&mut self) {
        if self.kind < Kind::Rigid {
            return;
        }
        let [x, y, z] = &mut self.rotation;
        *y = cross(*z, *x);
        *x = normalized(*x);
        *y = normalized(*y);
        *z = cross(*x, *y);
        self.linear = self.rotation;
        self.kind = Kind::Rigid;
    }

    /// Turns about an axis of its own space.
    pub fn rotate_own(&mut self, axis: Vec3, angle: f32) {
        let turn = from_axis_angle(axis, angle);
        self.rotation = if self.kind < Kind::Rigid { turn } else { product(&self.rotation, &turn) };
        self.linear = if self.kind < Kind::Scaled { self.rotation } else { product(&self.linear, &turn) };
        self.kind = self.kind.max(Kind::Rigid);
    }

    /// [`Self::rotate_own`], and turns the position about the origin as well.
    pub fn rotate_own_and_position(&mut self, axis: Vec3, angle: f32) {
        self.rotate_own(axis, angle);
        self.position = apply(&from_axis_angle(axis, angle), self.position);
    }

    pub fn set_rotation(&mut self, rotation: Mat3) {
        if matches!(self.kind, Kind::Unset | Kind::Scaled) {
            let scale = self.scale_matrix();
            self.rotation = rotation;
            self.linear = product(&rotation, &scale);
        } else {
            self.rotation = rotation;
            self.linear = rotation;
            self.kind = Kind::Rigid;
        }
    }

    pub fn set_rotation_about_x(&mut self, angle: f32) {
        let (s, c) = sin_cos(Wide::from(angle));
        self.set_rotation([[1.0, 0.0, 0.0], [0.0, c, s], [0.0, -s, c]]);
    }

    pub fn set_rotation_about_z(&mut self, angle: f32) {
        let (s, c) = sin_cos(Wide::from(angle));
        self.set_rotation([[c, s, 0.0], [-s, c, 0.0], [0.0, 0.0, 1.0]]);
    }

    /// Scale as a matrix applied before the rotation. A diagonal within a hundredth of 1 counts as no scale, whatever
    /// the other elements are.
    pub fn set_scale(&mut self, scale: &Mat3) {
        if (0..3).all(|i| (Wide::from(scale[i][i]) - 1.0).abs() < Wide::from(0.01f32)) {
            self.linear = self.rotation;
            self.kind = Kind::Rigid;
            return;
        }
        let turned = matches!(self.kind, Kind::Unset | Kind::Rigid | Kind::Scaled);
        self.linear = if turned { product(&self.rotation, scale) } else { *scale };
        self.kind = Kind::Scaled;
    }

    pub fn set_uniform_scale(&mut self, s: f32) {
        self.linear = self.rotation.map(|column| scale(column, s));
        self.kind = Kind::Scaled;
    }

    pub fn set_linear(&mut self, linear: Mat3) {
        self.linear = linear;
        self.kind = Kind::Scaled;
    }

    pub fn set_position(&mut self, position: Vec3) {
        self.position = position;
        if self.kind == Kind::Identity {
            self.kind = Kind::Translation;
        }
    }

    /// The scale [`Self::set_scale`] was given: `rotation` transposed times `linear`.
    pub fn scale_matrix(&self) -> Mat3 {
        if self.kind < Kind::Scaled {
            return IDENTITY;
        }
        // The original adds the three products of each element in another order.
        const ORDER: [[[usize; 3]; 3]; 3] =
            [[[2, 1, 0], [0, 1, 2], [0, 1, 2]], [[1, 0, 2], [1, 2, 0], [1, 0, 2]], [[0, 1, 2], [2, 1, 0], [1, 2, 0]]];
        std::array::from_fn(|c| {
            std::array::from_fn(|r| {
                let [i, j, k] = ORDER[c][r].map(|n| mul(self.rotation[r][n], self.linear[c][n]));
                (i + j + k) as f32
            })
        })
    }

    /// Length of the first row of `linear`: how wide a sprite at this node is.
    pub fn x_scale(&self) -> Wide {
        self.row_length(0)
    }

    pub fn y_scale(&self) -> Wide {
        self.row_length(1)
    }

    fn row_length(&self, row: usize) -> Wide {
        if self.kind < Kind::Scaled {
            return 1.0;
        }
        let [x, y, z] = self.linear.map(|column| mul(column[row], column[row]));
        (x + y + z).sqrt()
    }

    /// The largest stretch of an axis, for bounding spheres.
    pub fn largest_scale(&self) -> Wide {
        if self.kind < Kind::Scaled {
            return 1.0;
        }
        let [x, y, z] = self.linear.map(|column| Wide::from(length_squared(column) as f32));
        let largest = if y < x { x } else { y };
        (if largest <= z { z } else { largest }).sqrt()
    }
}

fn inverse_matrix(m: &Mat3) -> Mat3 {
    let [a, b, c] = m;
    let minor = |p: f32, q: f32, r: f32, s: f32| mul(p, q) - mul(r, s);
    let first = [minor(b[1], c[2], b[2], c[1]), minor(b[2], c[0], b[0], c[2]), minor(b[0], c[1], b[1], c[0])];
    let determinant = first[0] * Wide::from(a[0]) + first[1] * Wide::from(a[1]) + first[2] * Wide::from(a[2]);
    let s = 1.0 / determinant;
    let part = |x: Wide| (s * x) as f32;
    [
        [part(first[0]), part(minor(a[2], c[1], a[1], c[2])), part(minor(a[1], b[2], a[2], b[1]))],
        [part(first[1]), part(minor(a[0], c[2], a[2], c[0])), part(minor(a[2], b[0], a[0], b[2]))],
        [part(first[2]), part(minor(a[1], c[0], a[0], c[1])), part(minor(a[0], b[1], a[1], b[0]))],
    ]
}
