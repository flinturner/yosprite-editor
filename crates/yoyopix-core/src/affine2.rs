/// Lightweight 2D affine transform (3x2 matrix) for pixel-art transforms.
///
/// Stores x_axis (column 0), y_axis (column 1), translation (column 2).
/// A point is transformed as: result = x_axis * p.x + y_axis * p.y + translation.
///
/// Modeled after Graphite's use of glam::DAffine2 but using f32 for pixel coordinates.

use std::ops::Mul;

/// 2D affine transform matrix (2x2 rotation/scale/shear + translation).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine2 {
    /// First column of the 2x2 part.
    pub x_axis: [f32; 2],
    /// Second column of the 2x2 part.
    pub y_axis: [f32; 2],
    /// Translation column.
    pub translation: [f32; 2],
}

impl Affine2 {
    pub const IDENTITY: Self = Self {
        x_axis: [1.0, 0.0],
        y_axis: [0.0, 1.0],
        translation: [0.0, 0.0],
    };

    /// Construct from raw column values.
    pub fn from_cols(x_axis: [f32; 2], y_axis: [f32; 2], translation: [f32; 2]) -> Self {
        Self { x_axis, y_axis, translation }
    }

    /// Pure translation.
    pub fn from_translation(tx: f32, ty: f32) -> Self {
        Self { x_axis: [1.0, 0.0], y_axis: [0.0, 1.0], translation: [tx, ty] }
    }

    /// Non-uniform scale.
    pub fn from_scale(sx: f32, sy: f32) -> Self {
        Self { x_axis: [sx, 0.0], y_axis: [0.0, sy], translation: [0.0, 0.0] }
    }

    /// Rotation by angle (radians, counter-clockwise).
    pub fn from_angle(angle: f32) -> Self {
        let (s, c) = angle.sin_cos();
        Self { x_axis: [c, s], y_axis: [-s, c], translation: [0.0, 0.0] }
    }

    /// Scale + rotate + translate (applied as: scale, then rotate, then translate).
    pub fn from_scale_angle_translation(sx: f32, sy: f32, angle: f32, tx: f32, ty: f32) -> Self {
        let (s, c) = angle.sin_cos();
        Self {
            x_axis: [c * sx, s * sx],
            y_axis: [-s * sy, c * sy],
            translation: [tx, ty],
        }
    }

    /// Horizontal shear: x' = x + shear * y, y' = y.
    pub fn from_shear_x(shear: f32) -> Self {
        Self { x_axis: [1.0, 0.0], y_axis: [shear, 1.0], translation: [0.0, 0.0] }
    }

    /// Vertical shear: x' = x, y' = shear * x + y.
    pub fn from_shear_y(shear: f32) -> Self {
        Self { x_axis: [1.0, shear], y_axis: [0.0, 1.0], translation: [0.0, 0.0] }
    }

    /// Transform a point (applies rotation/scale/shear + translation).
    pub fn transform_point(&self, x: f32, y: f32) -> (f32, f32) {
        (
            self.x_axis[0] * x + self.y_axis[0] * y + self.translation[0],
            self.x_axis[1] * x + self.y_axis[1] * y + self.translation[1],
        )
    }

    /// Transform a vector (applies rotation/scale/shear, NO translation).
    pub fn transform_vector(&self, x: f32, y: f32) -> (f32, f32) {
        (
            self.x_axis[0] * x + self.y_axis[0] * y,
            self.x_axis[1] * x + self.y_axis[1] * y,
        )
    }

    /// Determinant of the 2x2 part.
    pub fn determinant(&self) -> f32 {
        self.x_axis[0] * self.y_axis[1] - self.x_axis[1] * self.y_axis[0]
    }

    /// Compute the inverse transform. Returns IDENTITY if singular.
    pub fn inverse(&self) -> Self {
        let det = self.determinant();
        if det.abs() < 1e-12 {
            return Self::IDENTITY;
        }
        let inv_det = 1.0 / det;
        let a = self.x_axis[0];
        let b = self.x_axis[1];
        let c = self.y_axis[0];
        let d = self.y_axis[1];
        let tx = self.translation[0];
        let ty = self.translation[1];

        let inv_a = d * inv_det;
        let inv_b = -b * inv_det;
        let inv_c = -c * inv_det;
        let inv_d = a * inv_det;

        Self {
            x_axis: [inv_a, inv_b],
            y_axis: [inv_c, inv_d],
            translation: [
                -(inv_a * tx + inv_c * ty),
                -(inv_b * tx + inv_d * ty),
            ],
        }
    }

    /// Decompose into (scale_x, scale_y, angle, shear_x).
    /// Assumes shear_y = 0 (horizontal shear only), matching Graphite's convention.
    pub fn decompose(&self) -> (f32, f32, f32, f32) {
        let a = self.x_axis[0];
        let b = self.x_axis[1];
        let c = self.y_axis[0];
        let d = self.y_axis[1];

        let angle = b.atan2(a);
        let (sin_a, cos_a) = angle.sin_cos();

        let scale_x = if cos_a.abs() > 1e-6 {
            a / cos_a
        } else {
            b / sin_a
        };

        // y_axis = [-sin*sy + cos*shear*sy, cos*sy + sin*shear*sy]
        // After removing rotation: local_c = cos*c + sin*d, local_d = -sin*c + cos*d
        let local_c = cos_a * c + sin_a * d;
        let local_d = -sin_a * c + cos_a * d;

        let scale_y = local_d;
        let shear_x = if scale_y.abs() > 1e-6 { local_c / scale_y } else { 0.0 };

        (scale_x, scale_y, angle, shear_x)
    }

    /// Recompose from decomposed values: scale, angle, shear_x (plus translation from self).
    pub fn from_decomposed(scale_x: f32, scale_y: f32, angle: f32, shear_x: f32, tx: f32, ty: f32) -> Self {
        // Compose: Scale * Shear_X * Rotate * Translate
        // But we build it as: result = Rotate(angle) * Scale(sx, sy) * Shear_X(shear)
        // Which gives x_axis = R * [sx, 0], y_axis = R * [shear*sy, sy]
        let (sin_a, cos_a) = angle.sin_cos();
        Self {
            x_axis: [cos_a * scale_x, sin_a * scale_x],
            y_axis: [
                -sin_a * scale_y + cos_a * shear_x * scale_y,
                cos_a * scale_y + sin_a * shear_x * scale_y,
            ],
            translation: [tx, ty],
        }
    }
}

/// Matrix composition: self * rhs (apply rhs first, then self).
impl Mul for Affine2 {
    type Output = Self;
    fn mul(self, rhs: Self) -> Self {
        let a = self.x_axis;
        let b = self.y_axis;
        let t = self.translation;
        Self {
            x_axis: [
                a[0] * rhs.x_axis[0] + b[0] * rhs.x_axis[1],
                a[1] * rhs.x_axis[0] + b[1] * rhs.x_axis[1],
            ],
            y_axis: [
                a[0] * rhs.y_axis[0] + b[0] * rhs.y_axis[1],
                a[1] * rhs.y_axis[0] + b[1] * rhs.y_axis[1],
            ],
            translation: [
                a[0] * rhs.translation[0] + b[0] * rhs.translation[1] + t[0],
                a[1] * rhs.translation[0] + b[1] * rhs.translation[1] + t[1],
            ],
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Quad: 4 corner points (oriented bounding box)
// ─────────────────────────────────────────────────────────────────────────────

/// An oriented quadrilateral defined by 4 corner points [TL, TR, BR, BL].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quad(pub [(f32, f32); 4]);

impl Quad {
    /// Create an axis-aligned quad from a rectangle (x, y, w, h).
    pub fn from_rect(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self([
            (x, y),
            (x + w, y),
            (x + w, y + h),
            (x, y + h),
        ])
    }

    /// Axis-aligned bounding box: ((min_x, min_y), (max_x, max_y)).
    pub fn bounding_box(&self) -> ((f32, f32), (f32, f32)) {
        let mut min_x = f32::MAX;
        let mut min_y = f32::MAX;
        let mut max_x = f32::MIN;
        let mut max_y = f32::MIN;
        for &(x, y) in &self.0 {
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
        ((min_x, min_y), (max_x, max_y))
    }

    /// Point-in-quad test using ray casting (crossing number algorithm).
    pub fn contains(&self, px: f32, py: f32) -> bool {
        let pts = &self.0;
        let mut inside = false;
        let n = pts.len();
        let mut j = n - 1;
        for i in 0..n {
            let (xi, yi) = pts[i];
            let (xj, yj) = pts[j];
            if ((yi > py) != (yj > py))
                && (px < (xj - xi) * (py - yi) / (yj - yi) + xi)
            {
                inside = !inside;
            }
            j = i;
        }
        inside
    }

    /// Center of the quad (average of 4 corners).
    pub fn center(&self) -> (f32, f32) {
        let (mut cx, mut cy) = (0.0, 0.0);
        for &(x, y) in &self.0 {
            cx += x;
            cy += y;
        }
        (cx / 4.0, cy / 4.0)
    }

    /// Midpoint of edge i→(i+1)%4.
    pub fn edge_midpoint(&self, edge: usize) -> (f32, f32) {
        let a = self.0[edge % 4];
        let b = self.0[(edge + 1) % 4];
        ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0)
    }
}

/// Transform a quad's 4 corners through an affine transform.
impl Mul<Quad> for Affine2 {
    type Output = Quad;
    fn mul(self, rhs: Quad) -> Quad {
        Quad(rhs.0.map(|(x, y)| self.transform_point(x, y)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f32, b: f32) -> bool { (a - b).abs() < 0.01 }
    fn pt_approx(a: (f32, f32), b: (f32, f32)) -> bool { approx(a.0, b.0) && approx(a.1, b.1) }

    #[test]
    fn identity_transform_point() {
        let a = Affine2::IDENTITY;
        assert_eq!(a.transform_point(3.0, 4.0), (3.0, 4.0));
    }

    #[test]
    fn translation() {
        let a = Affine2::from_translation(10.0, 20.0);
        assert_eq!(a.transform_point(1.0, 2.0), (11.0, 22.0));
    }

    #[test]
    fn scale() {
        let a = Affine2::from_scale(2.0, 3.0);
        assert_eq!(a.transform_point(4.0, 5.0), (8.0, 15.0));
    }

    #[test]
    fn rotation_90() {
        let a = Affine2::from_angle(std::f32::consts::FRAC_PI_2);
        let p = a.transform_point(1.0, 0.0);
        assert!(pt_approx(p, (0.0, 1.0)));
    }

    #[test]
    fn composition() {
        let t = Affine2::from_translation(5.0, 0.0);
        let s = Affine2::from_scale(2.0, 2.0);
        // t * s: scale first, then translate
        let c = t * s;
        assert!(pt_approx(c.transform_point(1.0, 0.0), (7.0, 0.0)));
    }

    #[test]
    fn inverse_roundtrip() {
        let a = Affine2::from_scale_angle_translation(2.0, 3.0, 0.5, 10.0, 20.0);
        let inv = a.inverse();
        let p = a.transform_point(7.0, 11.0);
        let back = inv.transform_point(p.0, p.1);
        assert!(pt_approx(back, (7.0, 11.0)));
    }

    #[test]
    fn decompose_recompose_roundtrip() {
        // Test with scale + rotation + shear
        let original = Affine2::from_decomposed(2.0, 3.0, 0.7, 0.3, 10.0, 20.0);
        let (sx, sy, angle, shear) = original.decompose();
        let reconstructed = Affine2::from_decomposed(sx, sy, angle, shear, original.translation[0], original.translation[1]);
        // Check that all points match
        for &(px, py) in &[(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (5.0, 7.0)] {
            let a = original.transform_point(px, py);
            let b = reconstructed.transform_point(px, py);
            assert!(pt_approx(a, b), "mismatch at ({}, {}): {:?} vs {:?}", px, py, a, b);
        }
    }

    #[test]
    fn decompose_identity() {
        let (sx, sy, angle, shear) = Affine2::IDENTITY.decompose();
        assert!(approx(sx, 1.0));
        assert!(approx(sy, 1.0));
        assert!(approx(angle, 0.0));
        assert!(approx(shear, 0.0));
    }

    #[test]
    fn quad_from_rect() {
        let q = Quad::from_rect(10.0, 20.0, 30.0, 40.0);
        assert_eq!(q.0[0], (10.0, 20.0));
        assert_eq!(q.0[1], (40.0, 20.0));
        assert_eq!(q.0[2], (40.0, 60.0));
        assert_eq!(q.0[3], (10.0, 60.0));
    }

    #[test]
    fn quad_contains() {
        let q = Quad::from_rect(0.0, 0.0, 10.0, 10.0);
        assert!(q.contains(5.0, 5.0));
        assert!(!q.contains(15.0, 5.0));
        assert!(!q.contains(-1.0, 5.0));
    }

    #[test]
    fn quad_bounding_box() {
        let q = Quad::from_rect(5.0, 10.0, 20.0, 30.0);
        let (min, max) = q.bounding_box();
        assert_eq!(min, (5.0, 10.0));
        assert_eq!(max, (25.0, 40.0));
    }

    #[test]
    fn affine_mul_quad() {
        let t = Affine2::from_translation(5.0, 10.0);
        let q = Quad::from_rect(0.0, 0.0, 2.0, 3.0);
        let tq = t * q;
        assert!(pt_approx(tq.0[0], (5.0, 10.0)));
        assert!(pt_approx(tq.0[1], (7.0, 10.0)));
        assert!(pt_approx(tq.0[2], (7.0, 13.0)));
        assert!(pt_approx(tq.0[3], (5.0, 13.0)));
    }

    #[test]
    fn rotated_quad_contains() {
        // Rotate a unit square 45 degrees around its center
        let q = Quad::from_rect(-1.0, -1.0, 2.0, 2.0);
        let r = Affine2::from_angle(std::f32::consts::FRAC_PI_4);
        let rq = r * q;
        // Center should still be inside
        assert!(rq.contains(0.0, 0.0));
        // A point on the original corner (now rotated) is on the edge
        // Point well outside should be out
        assert!(!rq.contains(2.0, 2.0));
    }

    #[test]
    fn shear_x() {
        let s = Affine2::from_shear_x(1.0);
        // (0, 1) -> (1, 1) with shear_x=1
        assert!(pt_approx(s.transform_point(0.0, 1.0), (1.0, 1.0)));
    }

    #[test]
    fn negative_scale_for_flip() {
        let flip_h = Affine2::from_scale(-1.0, 1.0);
        assert!(pt_approx(flip_h.transform_point(3.0, 5.0), (-3.0, 5.0)));
        let flip_v = Affine2::from_scale(1.0, -1.0);
        assert!(pt_approx(flip_v.transform_point(3.0, 5.0), (3.0, -5.0)));
    }
}
