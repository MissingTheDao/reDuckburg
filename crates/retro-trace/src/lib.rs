//! Draws a flat picture anew at any size.
//!
//! A picture made of a few flat colours says more than its pixels: a pixel at an edge is a mixture, and the mixture says where the edge runs. So first
//! every pixel is taken apart into its colours ([`unmix`]). How much of each pixel a colour covers is a [`Field`]; its outline runs where it covers half
//! ([`outline`]), and becomes few straight lines and curves with sharp corners. Those are drawn at the size that is wanted ([`Shape`]).

mod contour;
mod field;
mod pen;
mod shape;

pub use field::{unmix, Field};
pub use pen::{outline, Pen};
pub use shape::Shape;

pub type Point = [f64; 2];

/// A part of an outline: from the first point to the last.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Piece {
    Line([Point; 2]),
    /// With its two handles between the ends.
    Curve([Point; 4]),
}

fn plus(a: Point, b: Point) -> Point {
    [a[0] + b[0], a[1] + b[1]]
}

fn minus(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

fn times(a: Point, by: f64) -> Point {
    [a[0] * by, a[1] * by]
}

fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn length(a: Point) -> f64 {
    a[0].hypot(a[1])
}

fn unit(a: Point) -> Point {
    times(a, 1.0 / length(a).max(1e-9))
}
