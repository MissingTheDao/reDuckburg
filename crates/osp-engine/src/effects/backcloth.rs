//! What is behind a menu while the scene is hidden: a grid of colours, dark red and dark blue, that go slowly to and fro. The
//! middle of it stays dark, for the letters.

use crate::math::{sin, Wide};

/// Places of the waves that make it. They run on with every picture that shows it, and stand still in between.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Backcloth {
    across: [f32; 3],
    down: [f32; 2],
}

/// Points from left to right, and from top to bottom.
pub const COLUMNS: usize = 6;
pub const ROWS: usize = 5;

type Color = [u8; 3];

/// How far a wave goes, how far it is on at the next point, and how fast it runs. The numbers are fractions of a half turn.
struct Runs {
    height: Wide,
    apart: f32,
    by: f32,
}

const ACROSS: [Runs; 3] = [
    Runs { height: 14.0, apart: 1.047_197_6, by: 0.012_271_847 },
    Runs { height: 8.0, apart: 1.570_796_4, by: 0.036_815_54 },
    Runs { height: 6.0, apart: 2.094_395_2, by: 0.024_543_693 },
];
const DOWN: [Runs; 2] = [
    Runs { height: 12.0, apart: 1.570_796_4, by: 0.033_659_92 },
    Runs { height: 10.0, apart: 0.942_477_8, by: 0.016_829_96 },
];
/// In which the terms are added: the last bits depend on it.
const ORDER: [&[usize]; 2] = [&[1, 0, 2], &[1, 0]];

fn heights<const N: usize>(places: &[f32], runs: &[Runs], order: &[usize]) -> [i32; N] {
    let mut at: Vec<Wide> = places.iter().map(|p| Wide::from(*p)).collect();
    std::array::from_fn(|_| {
        let sum: Wide = order.iter().map(|i| sin(at[*i]) * runs[*i].height).fold(0.0, |all, x| all + x);
        at.iter_mut().zip(runs).for_each(|(at, run)| *at += Wide::from(run.apart));
        sum as i32
    })
}

fn color(height: i32) -> Color {
    const DARK: Wide = 5.0;
    const RED: [Wide; 3] = [94.0, 17.0, 9.0];
    const BLUE: [Wide; 3] = [8.0, 23.0, 34.0];
    /// One in 52, a little more than the farthest height.
    const PART: f32 = -0.019_230_77;
    let height = Wide::from(height);
    // Below 0 the difference has the other sign, and so has the height.
    let part = |end: Wide| if height < 0.0 { DARK - end } else { end - DARK };
    [0, 1, 2].map(|c| (DARK - part(if height < 0.0 { BLUE[c] } else { RED[c] }) * height * Wide::from(PART)) as u8)
}

impl Backcloth {
    /// The colours, row by row from the top.
    pub fn colors(&self) -> [[Color; COLUMNS]; ROWS] {
        const MIDDLE: Color = [5; 3];
        let across: [i32; COLUMNS] = heights(&self.across, &ACROSS, ORDER[0]);
        let down: [i32; ROWS] = heights(&self.down, &DOWN, ORDER[1]);
        std::array::from_fn(|row| {
            std::array::from_fn(|column| match (row, column) {
                (2 | 3, 2 | 3) => MIDDLE,
                _ => color(across[column] + down[row]),
            })
        })
    }

    pub fn advance(&mut self) {
        let run = |places: &mut [f32], runs: &[Runs]| {
            places.iter_mut().zip(runs).for_each(|(p, r)| *p = (Wide::from(*p) + Wide::from(r.by)) as f32);
        };
        run(&mut self.across, &ACROSS);
        run(&mut self.down, &DOWN);
    }

    /// For the proof against the original: across, then down.
    pub fn at(places: [f32; 5]) -> Self {
        let [a, b, c, d, e] = places;
        Self { across: [a, b, c], down: [d, e] }
    }

    pub fn places(&self) -> [f32; 5] {
        let ([a, b, c], [d, e]) = (self.across, self.down);
        [a, b, c, d, e]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_go_from_red_over_dark_to_blue() {
        assert_eq!([0, 52, -52].map(color), [[5; 3], [94, 17, 9], [8, 23, 34]].map(|c: Color| c));
        let mut cloth = Backcloth::default();
        let first = cloth.colors();
        (0..60).for_each(|_| cloth.advance());
        assert_ne!(cloth.colors(), first);
        assert!(cloth.colors()[2][2..4].iter().all(|c| *c == [5; 3]));
    }
}
