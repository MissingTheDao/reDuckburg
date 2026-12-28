//! Vectors and matrices with the original's rounding.
//!
//! The original computes on the x87 and rounds to `f32` when it stores. Here that is: intermediate results in [`Wide`],
//! one `as f32` at the end. Sums are written in the original's order, because the order decides the
//! last bit when terms nearly cancel.

/// How exactly the original's intermediate results are kept: 53 bits. The x87 keeps them that way in normal play, on real
/// Windows too. This line is the only place to change if that ever proves wrong.
pub type Wide = f64;

pub type Vec3 = [f32; 3];

/// Three columns.
pub type Mat3 = [Vec3; 3];

pub const IDENTITY: Mat3 = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

pub fn mul(a: f32, b: f32) -> Wide {
    Wide::from(a) * Wide::from(b)
}

pub fn add(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] + b[i])
}

pub fn scale(v: Vec3, s: f32) -> Vec3 {
    v.map(|x| x * s)
}

/// `m * v`, not yet rounded.
pub fn apply_wide(m: &Mat3, v: Vec3) -> [Wide; 3] {
    std::array::from_fn(|row| mul(v[0], m[0][row]) + mul(v[1], m[1][row]) + mul(v[2], m[2][row]))
}

pub fn apply(m: &Mat3, v: Vec3) -> Vec3 {
    apply_wide(m, v).map(|x| x as f32)
}

/// `a * b`: first `b`, then `a`.
pub fn product(a: &Mat3, b: &Mat3) -> Mat3 {
    b.map(|column| apply(a, column))
}

pub fn transposed(m: &Mat3) -> Mat3 {
    std::array::from_fn(|c| std::array::from_fn(|r| m[r][c]))
}

pub fn cross(a: Vec3, b: Vec3) -> Vec3 {
    let part = |i: usize, j: usize| (mul(a[i], b[j]) - mul(a[j], b[i])) as f32;
    [part(1, 2), part(2, 0), part(0, 1)]
}

pub fn length_squared(v: Vec3) -> Wide {
    mul(v[0], v[0]) + mul(v[1], v[1]) + mul(v[2], v[2])
}

pub fn normalized(v: Vec3) -> Vec3 {
    let s = 1.0 / length_squared(v).sqrt();
    v.map(|x| (Wide::from(x) * s) as f32)
}

/// Rotation matrix of a unit quaternion. The products are rounded to `f32` first, except two the original kept wide.
pub fn from_quaternion([x, y, z]: Vec3, w: f32) -> Mat3 {
    let [x2, y2, z2] = [x + x, y + y, z + z];
    let (xy, xz) = (mul(y2, x), mul(z2, x));
    let [xx, yy, zz] = [x2 * x, y2 * y, z2 * z].map(Wide::from);
    let [xw, yw, zw, yz] = [x2 * w, y2 * w, z2 * w, z2 * y].map(Wide::from);
    let rounded = |v: Wide| Wide::from(v as f32);
    [
        [1.0 - (zz + yy), rounded(xy) - zw, rounded(xz) + yw],
        [xy + zw, 1.0 - (zz + xx), yz - xw],
        [xz - yw, yz + xw, 1.0 - (yy + xx)],
    ]
    .map(|column| column.map(|v| v as f32))
}

// The functions of angles and the power. Everything that a step of the game computes takes them from here and nowhere else: Rust asks the
// system's own library, and those of Windows and of the versions of Linux do not agree in the last bit.

pub fn sin(x: Wide) -> Wide {
    x.sin()
}

pub fn cos(x: Wide) -> Wide {
    x.cos()
}

pub fn tan(x: Wide) -> Wide {
    x.tan()
}

pub fn acos(x: Wide) -> Wide {
    x.acos()
}

pub fn power(x: Wide, y: Wide) -> Wide {
    x.powf(y)
}

pub fn asin(x: Wide) -> Wide {
    x.asin()
}

/// The angle of the direction `x`, `y`.
pub fn atan2(y: Wide, x: Wide) -> Wide {
    y.atan2(x)
}

pub fn exp(x: Wide) -> Wide {
    x.exp()
}

/// The length of the direction `a`, `b`. No step can be so long that its square is too large.
pub fn hypot(a: f32, b: f32) -> f32 {
    (mul(a, a) + mul(b, b)).sqrt() as f32
}

/// Sine and cosine, rounded when stored. The x87 computes them in full whatever its precision is set to.
pub fn sin_cos(angle: Wide) -> (f32, f32) {
    (sin(angle) as f32, cos(angle) as f32)
}

/// Rotation by `angle` about a unit `axis`.
pub fn from_axis_angle(axis: Vec3, angle: f32) -> Mat3 {
    let (sin, cos) = sin_cos(Wide::from(angle) * 0.5);
    from_quaternion(scale(axis, sin), cos)
}

/// The original's square root: it halves the exponent and takes the mantissa from a table of 2048 steps, so the result
/// is up to about 1/2000 too small. Game code compares distances computed this way.
pub fn coarse_sqrt(x: f32) -> f32 {
    let bits = x.to_bits();
    let exponent = (bits & 0x7f80_0000).wrapping_add(0x3f80_0000) >> 1 & 0x7f80_0000;
    f32::from_bits(exponent.wrapping_add(coarse_sqrt_mantissa(bits >> 13 & 0x7ff)))
}

/// Entry of the original's table: the lowest exponent bit and the top ten of the mantissa select it.
/// Always in `f64`, whatever [`Wide`] is.
pub fn coarse_sqrt_mantissa(step: u32) -> u32 {
    let root = (f64::from(step & 0x3ff) / 1024.0 + 1.0).sqrt();
    // The table's first half belongs to odd powers of 2.
    let root = if step < 0x400 { root * 2f64.sqrt() } else { root } as f32;
    root.to_bits() & 0x7f_ffff
}

/// The original's `1 / x` for projections, from a table of 1024 steps.
pub fn coarse_reciprocal(x: f32) -> f32 {
    let bits = x.to_bits();
    let exponent = 0x7e80_0000u32.wrapping_sub(bits & 0xff80_0000);
    f32::from_bits(exponent.wrapping_add(coarse_reciprocal_mantissa(bits >> 13 & 0x3ff)))
}

/// Entry of the original's table, by the top ten bits of the mantissa. The first carries into the exponent.
pub fn coarse_reciprocal_mantissa(step: u32) -> u32 {
    if step == 0 {
        return 0x80_0000;
    }
    ((1.0 / (f64::from(step) / 1024.0 + 1.0)) as f32).to_bits() & 0x7f_ffff
}

/// The original's `1 / sqrt(x)`, made like [`coarse_sqrt`].
pub fn coarse_inverse_sqrt(x: f32) -> f32 {
    let bits = x.to_bits();
    let exponent = 0xbd80_0000u32.wrapping_sub(bits & 0x7f80_0000) >> 1 & 0x7f80_0000;
    f32::from_bits(exponent.wrapping_add(coarse_inverse_sqrt_mantissa(bits >> 13 & 0x7ff)))
}

/// Entry of the table for `1 / sqrt(x)`; the steps are those of [`coarse_sqrt_mantissa`].
pub fn coarse_inverse_sqrt_mantissa(step: u32) -> u32 {
    let root = (f64::from(step & 0x3ff) / 1024.0 + 1.0).sqrt();
    match step {
        0x400 => 0x80_0000,
        0..=0x3ff => (((2f64.sqrt() / root) as f32).to_bits() & 0x7f_ffff) + 0x80_0000,
        _ => ((2.0 / root) as f32).to_bits() & 0x7f_ffff,
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    /// Recordings of players and the plays of our tests only go the same way everywhere if nothing asks the system for these.
    #[test]
    fn nothing_else_asks_the_system_for_a_function_of_angles() {
        const NAMES: [&str; 22] = [
            "sin", "cos", "tan", "sin_cos", "asin", "acos", "atan", "atan2", "sinh", "cosh", "tanh", "powf", "exp", "exp2", "exp_m1", "ln", "ln_1p",
            "log", "log2", "log10", "hypot", "cbrt",
        ];
        fn look(folder: &Path, seen: &mut usize, wrong: &mut Vec<String>) {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    look(&path, seen, wrong);
                    continue;
                }
                if path.extension().is_none_or(|e| e != "rs") || path.ends_with("osp-engine/src/math.rs") {
                    continue;
                }
                *seen += 1;
                let text = std::fs::read_to_string(&path).unwrap();
                // What only a test computes changes no play. Tests stand at the end of a file.
                let rules = text.split("#[cfg(test)]\nmod tests").next().unwrap();
                for (i, line) in rules.lines().enumerate() {
                    let code = line.split("//").next().unwrap();
                    if NAMES.iter().any(|n| code.contains(&format!(".{n}(")) || code.contains(&format!("f32::{n}")) || code.contains(&format!("f64::{n}"))) {
                        wrong.push(format!("{}:{}: {}", path.display(), i + 1, line.trim()));
                    }
                }
            }
        }
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let (mut seen, mut wrong) = (0, vec![]);
        ["osp-engine", "duck-game"].iter().for_each(|name| look(&crates.join(name).join("src"), &mut seen, &mut wrong));
        assert!(seen > 80, "only {seen} files were found");
        assert!(wrong.is_empty(), "take these from osp_engine::math:\n{}", wrong.join("\n"));
    }

    #[test]
    fn a_length_is_right_to_the_last_bit() {
        assert_eq!([super::hypot(3.0, -4.0), super::hypot(0.0, 0.0), super::hypot(1e-20, 0.0)], [5.0, 0.0, 1e-20]);
    }
}
