//! Smaller versions of textures with holes, for shapes that are cut out of them.

/// All levels of a texture whose alpha says where the shape is. A plain mean lets thin shapes such as leaves fade below the
/// `limit` where they are cut, so that they get thinner in the distance and vanish. Here every level keeps the part of the
/// picture that the shape covers, and holes do not colour what is beside them.
pub fn of_cut_out(rgba: Vec<u8>, width: usize, height: usize, limit: f32) -> Vec<Vec<u8>> {
    let covered = share(rgba.as_chunks::<4>().0.iter().map(|t| f32::from(t[3])), limit * 255.0);
    let mut texels: Vec<[f32; 4]> = rgba.as_chunks::<4>().0.iter().map(|t| t.map(f32::from)).collect();
    let (mut w, mut h) = (width, height);
    let mut levels = vec![rgba];
    while w > 1 || h > 1 {
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let half = |x: usize, y: usize| {
            let four = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(i, j)| texels[(2 * y + j).min(h - 1) * w + (2 * x + i).min(w - 1)]);
            mean(&four)
        };
        texels = (0..nw * nh).map(|i| half(i % nw, i / nw)).collect();
        (w, h) = (nw, nh);
        let scale = scale_for(&texels, covered, limit * 255.0);
        let bytes = texels.iter().flat_map(|&[r, g, b, a]| [r, g, b, a * scale].map(|c| c.round().min(255.0) as u8));
        levels.push(bytes.collect());
    }
    levels
}

/// Colours count as much as their texel is there. Holes among themselves keep a colour, for the edges of the next level.
fn mean(four: &[[f32; 4]; 4]) -> [f32; 4] {
    let there: f32 = four.iter().map(|t| t[3]).sum();
    let weight = |t: &[f32; 4]| if there > 0.0 { t[3] / there } else { 0.25 };
    let color = |c: usize| four.iter().map(|t| t[c] * weight(t)).sum();
    [color(0), color(1), color(2), there / 4.0]
}

/// Which part of the texels reaches `limit`.
fn share(alpha: impl ExactSizeIterator<Item = f32>, limit: f32) -> f32 {
    let count = alpha.len() as f32;
    alpha.filter(|a| *a >= limit).count() as f32 / count
}

/// By how much alpha has to grow so that `covered` of the texels reach `limit` again.
fn scale_for(texels: &[[f32; 4]], covered: f32, limit: f32) -> f32 {
    let mut alpha: Vec<f32> = texels.iter().map(|t| t[3]).collect();
    alpha.sort_by(|a, b| b.total_cmp(a));
    let wanted = (covered * alpha.len() as f32).round() as usize;
    // The last texel that has to be there. Where nearly nothing is, nothing has to.
    match wanted.checked_sub(1).map(|last| alpha[last]) {
        Some(least) if least > 0.0 => (limit / least).max(1.0),
        _ => 1.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GREEN: [u8; 4] = [0, 200, 0, 255];
    const HOLE: [u8; 4] = [255, 0, 255, 0];

    #[test]
    fn a_thin_shape_stays_as_wide_and_keeps_its_colour() {
        // One line in four is there: a plain mean falls to a quarter, below any limit.
        let rgba: Vec<u8> = (0..32 * 32).flat_map(|i| if i % 4 == 0 { GREEN } else { HOLE }).collect();
        let levels = of_cut_out(rgba, 32, 32, 0.5);
        assert_eq!(levels.len(), 6);
        for level in &levels[..3] {
            let texels = level.as_chunks::<4>().0;
            let there = texels.iter().filter(|t| t[3] >= 127).count() as f32 / texels.len() as f32;
            assert!((0.2..=1.0).contains(&there), "{there} of {} texels", texels.len());
            assert!(texels.iter().filter(|t| t[3] > 0).all(|t| t[..3] == GREEN[..3]), "holes colour the shape");
        }
    }

    #[test]
    fn a_full_texture_and_an_empty_one_stay_so() {
        for texel in [GREEN, HOLE] {
            let levels = of_cut_out(texel.repeat(16 * 8), 16, 8, 0.5);
            assert_eq!(levels.iter().map(Vec::len).collect::<Vec<_>>(), [512, 128, 32, 8, 4]);
            assert!(levels.iter().flat_map(|l| l.as_chunks::<4>().0).all(|t| t[3] == texel[3]));
        }
    }
}
