//! 4 x 4 matrices for 3D transforms (CSS Transforms 2,
//! <https://drafts.csswg.org/css-transforms-2/>): the matrices of the
//! transform functions, products, and the decomposition that interpolates
//! two of them (§13, "Interpolation of 3D matrices").

/// A 4 x 4 matrix in the order of `matrix3d()`: column after column, so
/// that the entries 12, 13 and 14 are the translation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Matrix4(pub [f64; 16]);

impl Matrix4 {
    /// The identity.
    pub const IDENTITY: Matrix4 = Matrix4::affine([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    /// `matrix(a, b, c, d, e, f)`.
    #[allow(clippy::many_single_char_names)] // The names of the specification.
    pub const fn affine([a, b, c, d, e, f]: [f64; 6]) -> Matrix4 {
        Matrix4([
            a, b, 0.0, 0.0, c, d, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, e, f, 0.0, 1.0,
        ])
    }

    /// `translate3d()`.
    pub const fn translate(x: f64, y: f64, z: f64) -> Matrix4 {
        let mut m = Matrix4::IDENTITY;
        m.0[12] = x;
        m.0[13] = y;
        m.0[14] = z;
        m
    }

    /// `scale3d()`.
    pub const fn scale(x: f64, y: f64, z: f64) -> Matrix4 {
        let mut m = Matrix4::IDENTITY;
        m.0[0] = x;
        m.0[5] = y;
        m.0[10] = z;
        m
    }

    /// `rotate3d()`: the rotation by `degrees` around `axis` (CSS
    /// Transforms 2 §12.1). An axis of length 0 is no rotation.
    #[allow(clippy::many_single_char_names)] // The names of the formula.
    pub fn rotate(axis: [f64; 3], degrees: f64) -> Matrix4 {
        let length = axis[0].hypot(axis[1]).hypot(axis[2]);
        if length == 0.0 || !length.is_finite() {
            return Matrix4::IDENTITY;
        }
        let [x, y, z] = axis.map(|v| v / length);
        let (sin, cos) = sin_cos(degrees);
        let k = 1.0 - cos;
        Matrix4([
            cos + x * x * k,
            z * sin + x * y * k,
            x * z * k - y * sin,
            0.0,
            x * y * k - z * sin,
            cos + y * y * k,
            x * sin + y * z * k,
            0.0,
            y * sin + x * z * k,
            y * z * k - x * sin,
            cos + z * z * k,
            0.0,
            0.0,
            0.0,
            0.0,
            1.0,
        ])
    }

    /// `perspective()` at the distance `d` (`None` is `none`). A distance
    /// below 1 px counts as 1 px (§12.1).
    pub fn perspective(d: Option<f64>) -> Matrix4 {
        let mut m = Matrix4::IDENTITY;
        if let Some(d) = d {
            m.0[11] = -1.0 / d.max(1.0);
        }
        m
    }

    /// The product `self x other`: `other` is applied first.
    #[must_use]
    pub fn multiply(&self, other: &Matrix4) -> Matrix4 {
        Matrix4(std::array::from_fn(|i| {
            let (column, row) = (i / 4, i % 4);
            (0..4)
                .map(|k| self.0[k * 4 + row] * other.0[column * 4 + k])
                .sum()
        }))
    }

    /// This transform around the point (`x`, `y`, `z`) instead of the origin.
    #[must_use]
    pub fn around(&self, x: f64, y: f64, z: f64) -> Matrix4 {
        Matrix4::translate(x, y, z)
            .multiply(self)
            .multiply(&Matrix4::translate(-x, -y, -z))
    }

    /// `[a, b, c, d, e, f]` if the matrix is a 2D transform.
    pub fn as_affine(&self) -> Option<[f64; 6]> {
        let m = &self.0;
        let flat = Matrix4::affine([m[0], m[1], m[4], m[5], m[12], m[13]]);
        (flat == *self).then_some([m[0], m[1], m[4], m[5], m[12], m[13]])
    }

    /// True if all entries are finite.
    pub fn is_finite(&self) -> bool {
        self.0.iter().all(|v| v.is_finite())
    }

    /// The image of the point (`x`, `y`, 0): x, y, z and w, not divided.
    pub fn apply(&self, x: f64, y: f64) -> [f64; 4] {
        std::array::from_fn(|row| self.0[row] * x + self.0[4 + row] * y + self.0[12 + row])
    }

    /// True if the viewer sees the back of the plane z = 0 (CSS Transforms
    /// 2 §6, `backface-visibility`): the z component of the transformed
    /// normal is negative. The edge-on plane shows its front.
    pub fn shows_back(&self) -> bool {
        let m = &self.0;
        let minor = determinant3([
            [m[0], m[4], m[12]],
            [m[1], m[5], m[13]],
            [m[3], m[7], m[15]],
        ]);
        // An entry of the inverse transpose, by its sign.
        let det = self.determinant();
        det != 0.0 && minor * det.signum() < -1e-12
    }

    /// The entry of the matrix of minors for `column` and `row`.
    fn minor(&self, column: usize, row: usize) -> f64 {
        let skip = |i: usize, skipped: usize| if i < skipped { i } else { i + 1 };
        determinant3(std::array::from_fn(|r| {
            std::array::from_fn(|c| self.0[skip(c, column) * 4 + skip(r, row)])
        }))
    }

    /// The determinant.
    fn determinant(&self) -> f64 {
        let part = |c: usize| self.0[c * 4] * self.minor(c, 0);
        part(0) - part(1) + part(2) - part(3)
    }

    /// The matrix between `self` and `to` at `progress` (§13): both
    /// decomposed, the parts interpolated, recomposed. `None` if one of
    /// them cannot be decomposed (it is singular).
    pub(crate) fn interpolate(&self, to: &Matrix4, progress: f64) -> Option<Matrix4> {
        let (a, b) = (Parts::of(self)?, Parts::of(to)?);
        Some(
            a.combine(&b, |x, y| x + (y - x) * progress, progress)
                .matrix(),
        )
    }
}

/// The determinant of a 3 x 3 matrix.
fn determinant3(m: [[f64; 3]; 3]) -> f64 {
    dot3(m[0], cross(m[1], m[2]))
}

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The sine and cosine of an angle in degrees, exact for multiples of 90
/// degrees (as in Chromium: `rotate(0.5turn)` is `matrix(-1, 0, 0, -1, 0,
/// 0)`).
pub(crate) fn sin_cos(degrees: f64) -> (f64, f64) {
    let quarter = degrees / 90.0;
    if quarter.fract() == 0.0 {
        return match quarter.rem_euclid(4.0) as u8 {
            0 => (0.0, 1.0),
            1 => (1.0, 0.0),
            2 => (0.0, -1.0),
            _ => (-1.0, 0.0),
        };
    }
    (degrees % 360.0).to_radians().sin_cos()
}

/// A rotation as a unit quaternion: x, y, z, w.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Quaternion([f64; 4]);

impl Quaternion {
    /// The rotation by `degrees` around `axis`.
    pub(crate) fn of(axis: [f64; 3], degrees: f64) -> Quaternion {
        let length = axis[0].hypot(axis[1]).hypot(axis[2]);
        if length == 0.0 || !length.is_finite() {
            return Quaternion([0.0, 0.0, 0.0, 1.0]);
        }
        let (sin, cos) = ((degrees % 720.0).to_radians() / 2.0).sin_cos();
        let [x, y, z] = axis.map(|v| v / length * sin);
        Quaternion([x, y, z, cos])
    }

    /// The axis and the angle in degrees.
    pub(crate) fn axis_angle(self) -> ([f64; 3], f64) {
        let [x, y, z, w] = self.0;
        let sin = x.hypot(y).hypot(z);
        if sin == 0.0 {
            return ([0.0, 0.0, 1.0], 0.0);
        }
        let angle = 2.0 * sin.atan2(w);
        ([x / sin, y / sin, z / sin], angle.to_degrees())
    }

    /// The rotation between `self` and `to` at `progress` (§13.2, spherical
    /// interpolation).
    pub(crate) fn interpolate(self, to: Quaternion, progress: f64) -> Quaternion {
        let product: f64 = self.0.iter().zip(to.0).map(|(a, b)| a * b).sum();
        let product = product.clamp(-1.0, 1.0);
        if product.abs() == 1.0 {
            return self;
        }
        let theta = product.acos();
        let w = (progress * theta).sin() / (1.0 - product * product).sqrt();
        let v = (progress * theta).cos() - product * w;
        Quaternion(std::array::from_fn(|i| self.0[i] * v + to.0[i] * w))
    }
}

/// The parts of a decomposed matrix.
struct Parts {
    perspective: [f64; 4],
    translate: [f64; 3],
    scale: [f64; 3],
    /// XY, XZ and YZ.
    skew: [f64; 3],
    rotation: Quaternion,
}

impl Parts {
    /// §13.1, "Decomposing a 3D matrix".
    #[allow(clippy::many_single_char_names)] // The names of the quaternion.
    fn of(m: &Matrix4) -> Option<Parts> {
        let last = m.0[15];
        if last == 0.0 || !m.is_finite() {
            return None;
        }
        let mut n = Matrix4(m.0.map(|v| v / last));
        let bottom = [n.0[3], n.0[7], n.0[11], 1.0];
        for (i, v) in [(3, 0.0), (7, 0.0), (11, 0.0), (15, 1.0)] {
            n.0[i] = v;
        }
        let det = n.determinant();
        if det == 0.0 || !det.is_finite() {
            return None;
        }
        // The bottom row times the inverse of the rest.
        let perspective = if bottom[..3] == [0.0; 3] {
            [0.0, 0.0, 0.0, 1.0]
        } else {
            std::array::from_fn(|column| {
                (0..4)
                    .map(|k| {
                        let sign = if (k + column) % 2 == 0 { 1.0 } else { -1.0 };
                        bottom[k] * sign * n.minor(k, column) / det
                    })
                    .sum()
            })
        };
        let column = |i: usize| [n.0[i * 4], n.0[i * 4 + 1], n.0[i * 4 + 2]];
        let length = |v: [f64; 3]| dot3(v, v).sqrt();
        let less = |a: [f64; 3], b: [f64; 3], k: f64| -> [f64; 3] {
            std::array::from_fn(|i| a[i] - b[i] * k)
        };
        let mut row = [column(0), column(1), column(2)];
        let mut scale = [length(row[0]), 0.0, 0.0];
        row[0] = row[0].map(|v| v / scale[0]);
        let mut skew = [dot3(row[0], row[1]), 0.0, 0.0];
        row[1] = less(row[1], row[0], skew[0]);
        scale[1] = length(row[1]);
        row[1] = row[1].map(|v| v / scale[1]);
        skew[0] /= scale[1];
        skew[1] = dot3(row[0], row[2]);
        row[2] = less(row[2], row[0], skew[1]);
        skew[2] = dot3(row[1], row[2]);
        row[2] = less(row[2], row[1], skew[2]);
        scale[2] = length(row[2]);
        row[2] = row[2].map(|v| v / scale[2]);
        skew[1] /= scale[2];
        skew[2] /= scale[2];
        if dot3(row[0], cross(row[1], row[2])) < 0.0 {
            scale = scale.map(|v| -v);
            row = row.map(|r| r.map(|v| -v));
        }
        let half = |v: f64| 0.5 * v.max(0.0).sqrt();
        let (a, b, c) = (row[0][0], row[1][1], row[2][2]);
        let signed = |v: f64, negative: bool| if negative { -v } else { v };
        let rotation = Quaternion([
            signed(half(1.0 + a - b - c), row[2][1] > row[1][2]),
            signed(half(1.0 - a + b - c), row[0][2] > row[2][0]),
            signed(half(1.0 - a - b + c), row[1][0] > row[0][1]),
            half(1.0 + a + b + c),
        ]);
        let parts = Parts {
            perspective,
            translate: [n.0[12], n.0[13], n.0[14]],
            scale,
            skew,
            rotation,
        };
        parts.is_finite().then_some(parts)
    }

    fn is_finite(&self) -> bool {
        self.perspective
            .iter()
            .chain(&self.translate)
            .chain(&self.scale)
            .chain(&self.skew)
            .chain(&self.rotation.0)
            .all(|v| v.is_finite())
    }

    /// The parts combined by `f`, the rotations at `progress`.
    fn combine(&self, to: &Parts, f: impl Fn(f64, f64) -> f64, progress: f64) -> Parts {
        fn each<const N: usize>(
            a: [f64; N],
            b: [f64; N],
            f: &impl Fn(f64, f64) -> f64,
        ) -> [f64; N] {
            std::array::from_fn(|i| f(a[i], b[i]))
        }
        Parts {
            perspective: each(self.perspective, to.perspective, &f),
            translate: each(self.translate, to.translate, &f),
            scale: each(self.scale, to.scale, &f),
            skew: each(self.skew, to.skew, &f),
            rotation: self.rotation.interpolate(to.rotation, progress),
        }
    }

    /// §13.3, "Recomposing to a 3D matrix".
    fn matrix(&self) -> Matrix4 {
        let mut m = Matrix4::IDENTITY;
        [m.0[3], m.0[7], m.0[11], m.0[15]] = self.perspective;
        let (axis, angle) = self.rotation.axis_angle();
        let [x, y, z] = self.translate;
        let mut m = m
            .multiply(&Matrix4::translate(x, y, z))
            .multiply(&Matrix4::rotate(axis, angle));
        // The skews, YZ first: the entry m32, m31, then m21.
        for (value, at) in [(self.skew[2], 9), (self.skew[1], 8), (self.skew[0], 4)] {
            if value != 0.0 {
                let mut skew = Matrix4::IDENTITY;
                skew.0[at] = value;
                m = m.multiply(&skew);
            }
        }
        let [x, y, z] = self.scale;
        m.multiply(&Matrix4::scale(x, y, z))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const Y: [f64; 3] = [0.0, 1.0, 0.0];

    #[test]
    fn products_and_faces() {
        let turn = Matrix4::rotate(Y, 180.0);
        assert!(turn.shows_back());
        assert!(!turn.multiply(&turn).shows_back());
        assert_eq!(
            turn.multiply(&turn).as_affine(),
            Some([1.0, 0.0, 0.0, 1.0, 0.0, 0.0])
        );
        // A mirror image shows its front, and so does an edge.
        assert!(!Matrix4::scale(-1.0, 1.0, 1.0).shows_back());
        assert!(!Matrix4::rotate(Y, 90.0).shows_back());
        // The perspective decides which side of a turned plane is seen.
        let near = Matrix4::perspective(Some(100.0)).multiply(&Matrix4::translate(200.0, 0.0, 0.0));
        assert!(near.multiply(&Matrix4::rotate(Y, 80.0)).shows_back());
        assert!(!near.multiply(&Matrix4::rotate(Y, 20.0)).shows_back());
    }

    #[test]
    fn a_matrix_interpolates_to_itself() {
        let m = Matrix4::perspective(Some(300.0))
            .multiply(&Matrix4::rotate([1.0, 2.0, 3.0], 50.0))
            .multiply(&Matrix4::affine([1.0, 0.2, 0.4, 2.0, 5.0, 6.0]));
        for p in [0.0, 0.3, 1.0] {
            let same = m.interpolate(&m, p).expect("regular");
            // The result is normalized to a last element of 1.
            for (a, b) in m.0.iter().zip(same.0) {
                assert!((a / m.0[15] - b).abs() < 1e-9, "{m:?} {same:?}");
            }
        }
        assert!(m.interpolate(&Matrix4::scale(0.0, 1.0, 1.0), 0.5).is_none());
        assert!(Matrix4([f64::NAN; 16]).interpolate(&m, 0.5).is_none());
    }
}
