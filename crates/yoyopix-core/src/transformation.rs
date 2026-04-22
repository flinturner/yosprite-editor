/// Affine-matrix-based transform for pixel-art selection transforms.
///
/// Uses `Affine2` as the single source of truth. `corners()` transforms the
/// local bounding rectangle through the affine matrix to produce canvas-space
/// corner positions. Flips, scale, rotation, and shear are all encoded in the
/// matrix — no separate boolean flags needed.
///
/// Inspired by Graphite editor's transform architecture.

use crate::affine2::{Affine2, Quad};

/// Axis-aligned floating-point rectangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn center(&self) -> PointF {
        PointF { x: self.x + self.w / 2.0, y: self.y + self.h / 2.0 }
    }
}

/// Floating-point 2D point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointF {
    pub x: f32,
    pub y: f32,
}

impl PointF {
    pub fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

/// Unified affine transform: local_bounds + affine matrix.
///
/// `local_bounds` defines the rectangle in local (source image) space.
/// `transform` is an Affine2 that maps local space → canvas space.
///
/// For a freshly-created transform at canvas position (cx, cy) with image
/// size (w, h): local_bounds = (0, 0, w, h), transform = translate(cx, cy).
#[derive(Clone, Debug)]
pub struct Transformation {
    /// The source rectangle in local (floating image) space.
    /// Typically `(0, 0, float_w, float_h)`.
    pub local_bounds: RectF,
    /// Affine matrix: local space → canvas space.
    /// Encodes translation, scale, rotation, shear, and flips.
    pub transform: Affine2,
}

impl Transformation {
    /// Create a new identity transform positioned at (x, y) with size (w, h).
    /// local_bounds = (0, 0, w, h), transform = translate(x, y).
    pub fn new(bounds: RectF) -> Self {
        Self {
            local_bounds: RectF::new(0.0, 0.0, bounds.w, bounds.h),
            transform: Affine2::from_translation(bounds.x, bounds.y),
        }
    }

    /// Create from integer pixel coordinates.
    pub fn from_pixel_rect(x: i32, y: i32, w: u32, h: u32) -> Self {
        Self::new(RectF::new(x as f32, y as f32, w as f32, h as f32))
    }

    /// Compute 4 corners in canvas space: [TL, TR, BR, BL].
    /// This is the single source of truth for where pixels end up.
    pub fn corners(&self) -> [PointF; 4] {
        let q = self.transform * Quad::from_rect(
            self.local_bounds.x, self.local_bounds.y,
            self.local_bounds.w, self.local_bounds.h,
        );
        q.0.map(|(x, y)| PointF::new(x, y))
    }

    /// Transform a point from local space to canvas space.
    pub fn transform_point(&self, p: PointF) -> PointF {
        let (x, y) = self.transform.transform_point(p.x, p.y);
        PointF::new(x, y)
    }

    /// Inverse-transform a point from canvas space to local space.
    /// Used for hit-testing and pixel sampling.
    pub fn inverse_point(&self, p: PointF) -> PointF {
        let inv = self.transform.inverse();
        let (x, y) = inv.transform_point(p.x, p.y);
        PointF::new(x, y)
    }

    /// Axis-aligned bounding box in canvas space.
    pub fn transformed_bounds(&self) -> RectF {
        let q = self.transform * Quad::from_rect(
            self.local_bounds.x, self.local_bounds.y,
            self.local_bounds.w, self.local_bounds.h,
        );
        let ((min_x, min_y), (max_x, max_y)) = q.bounding_box();
        RectF::new(min_x, min_y, max_x - min_x, max_y - min_y)
    }

    /// The pivot point (center of local_bounds, transformed to canvas space).
    pub fn pivot(&self) -> PointF {
        let lc = self.local_bounds.center();
        self.transform_point(lc)
    }

    /// Apply a translation in canvas space.
    pub fn translate(&mut self, dx: f32, dy: f32) {
        self.transform = Affine2::from_translation(dx, dy) * self.transform;
    }

    /// Scale around a pivot point (in canvas space).
    pub fn scale_around(&mut self, sx: f32, sy: f32, pivot: PointF) {
        let t = Affine2::from_translation(pivot.x, pivot.y);
        let s = Affine2::from_scale(sx, sy);
        let t_inv = Affine2::from_translation(-pivot.x, -pivot.y);
        self.transform = t * s * t_inv * self.transform;
    }

    /// Rotate around a pivot point (in canvas space), angle in radians.
    pub fn rotate_around(&mut self, angle: f32, pivot: PointF) {
        let t = Affine2::from_translation(pivot.x, pivot.y);
        let r = Affine2::from_angle(angle);
        let t_inv = Affine2::from_translation(-pivot.x, -pivot.y);
        self.transform = t * r * t_inv * self.transform;
    }

    /// Apply horizontal shear around a pivot point.
    pub fn shear_x_around(&mut self, shear: f32, pivot: PointF) {
        let t = Affine2::from_translation(pivot.x, pivot.y);
        let s = Affine2::from_shear_x(shear);
        let t_inv = Affine2::from_translation(-pivot.x, -pivot.y);
        self.transform = t * s * t_inv * self.transform;
    }

    /// Apply vertical shear around a pivot point.
    pub fn shear_y_around(&mut self, shear: f32, pivot: PointF) {
        let t = Affine2::from_translation(pivot.x, pivot.y);
        let s = Affine2::from_shear_y(shear);
        let t_inv = Affine2::from_translation(-pivot.x, -pivot.y);
        self.transform = t * s * t_inv * self.transform;
    }

    /// Flip horizontally around a pivot point.
    pub fn flip_h_around(&mut self, pivot: PointF) {
        self.scale_around(-1.0, 1.0, pivot);
    }

    /// Flip vertically around a pivot point.
    pub fn flip_v_around(&mut self, pivot: PointF) {
        self.scale_around(1.0, -1.0, pivot);
    }

    /// Decompose the affine matrix into (scale_x, scale_y, angle_rad, shear_x).
    /// Translation comes from the matrix directly.
    pub fn decompose(&self) -> (f32, f32, f32, f32) {
        self.transform.decompose()
    }

    /// Rotation angle in degrees (from decomposition).
    pub fn angle_deg(&self) -> f32 {
        let (_, _, angle, _) = self.decompose();
        angle.to_degrees()
    }

    /// Set rotation to a specific angle in degrees, preserving scale/shear/translation.
    pub fn set_angle_deg(&mut self, deg: f32) {
        let (sx, sy, _, shear) = self.decompose();
        let [tx, ty] = self.transform.translation;
        self.transform = Affine2::from_decomposed(sx, sy, deg.to_radians(), shear, tx, ty);
    }

    /// Whether the transform has any distortion (rotation, shear, or non-uniform/negative scale).
    pub fn has_distortion(&self) -> bool {
        let (sx, sy, angle, shear) = self.decompose();
        angle.abs() > 0.001 || shear.abs() > 0.001 || sx < 0.0 || sy < 0.0
    }

    /// Whether the transform is translate-only (no scale, rotation, shear, or flip).
    pub fn is_translate_only(&self, _original_w: f32, _original_h: f32) -> bool {
        let (sx, sy, angle, shear) = self.decompose();
        (sx - 1.0).abs() < 0.001
            && (sy - 1.0).abs() < 0.001
            && angle.abs() < 0.001
            && shear.abs() < 0.001
    }

    /// Canvas-space position of local (0, 0) — i.e., where the top-left of
    /// the floating image lands on the canvas.
    pub fn canvas_origin(&self) -> PointF {
        let (x, y) = self.transform.transform_point(0.0, 0.0);
        PointF::new(x, y)
    }

    /// Current scale factors derived from decomposition.
    pub fn scale_factors(&self) -> (f32, f32) {
        let (sx, sy, _, _) = self.decompose();
        (sx, sy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    fn point_approx_eq(a: PointF, b: PointF) -> bool {
        approx_eq(a.x, b.x) && approx_eq(a.y, b.y)
    }

    #[test]
    fn test_identity_corners() {
        let t = Transformation::new(RectF::new(10.0, 20.0, 30.0, 40.0));
        let c = t.corners();
        assert!(point_approx_eq(c[0], PointF::new(10.0, 20.0)));
        assert!(point_approx_eq(c[1], PointF::new(40.0, 20.0)));
        assert!(point_approx_eq(c[2], PointF::new(40.0, 60.0)));
        assert!(point_approx_eq(c[3], PointF::new(10.0, 60.0)));
    }

    #[test]
    fn test_90_degree_rotation() {
        let mut t = Transformation::new(RectF::new(0.0, 0.0, 10.0, 10.0));
        let pivot = t.pivot();
        t.rotate_around(std::f32::consts::FRAC_PI_2, pivot);
        let c = t.corners();
        // Pivot is (5, 5). After 90° CCW:
        assert!(point_approx_eq(c[0], PointF::new(10.0, 0.0)));
        assert!(point_approx_eq(c[1], PointF::new(10.0, 10.0)));
        assert!(point_approx_eq(c[2], PointF::new(0.0, 10.0)));
        assert!(point_approx_eq(c[3], PointF::new(0.0, 0.0)));
    }

    #[test]
    fn test_inverse_roundtrip() {
        let mut t = Transformation::new(RectF::new(5.0, 10.0, 20.0, 30.0));
        let pivot = t.pivot();
        t.rotate_around(0.5, pivot);
        t.shear_x_around(0.3, pivot);
        let original = PointF::new(15.0, 25.0);
        let transformed = t.transform_point(original);
        let back = t.inverse_point(transformed);
        assert!(point_approx_eq(original, back));
    }

    #[test]
    fn test_transformed_bounds_no_rotation() {
        let t = Transformation::new(RectF::new(10.0, 20.0, 30.0, 40.0));
        let b = t.transformed_bounds();
        assert!(approx_eq(b.x, 10.0));
        assert!(approx_eq(b.y, 20.0));
        assert!(approx_eq(b.w, 30.0));
        assert!(approx_eq(b.h, 40.0));
    }

    #[test]
    fn test_translate() {
        let mut t = Transformation::new(RectF::new(0.0, 0.0, 10.0, 10.0));
        t.translate(5.0, 3.0);
        let c = t.corners();
        assert!(point_approx_eq(c[0], PointF::new(5.0, 3.0)));
        assert!(point_approx_eq(c[2], PointF::new(15.0, 13.0)));
    }

    #[test]
    fn test_scale_around_center() {
        let mut t = Transformation::new(RectF::new(0.0, 0.0, 10.0, 10.0));
        let pivot = t.pivot(); // (5, 5)
        t.scale_around(2.0, 2.0, pivot);
        let c = t.corners();
        // Scaled 2x around center: corners go from (0,0)-(10,10) to (-5,-5)-(15,15)
        assert!(point_approx_eq(c[0], PointF::new(-5.0, -5.0)));
        assert!(point_approx_eq(c[2], PointF::new(15.0, 15.0)));
    }

    #[test]
    fn test_flip_h() {
        let mut t = Transformation::new(RectF::new(0.0, 0.0, 10.0, 10.0));
        let pivot = t.pivot();
        t.flip_h_around(pivot);
        let c = t.corners();
        // Flip H around center (5, 5): TL (0,0) → (10, 0), TR (10, 0) → (0, 0)
        assert!(point_approx_eq(c[0], PointF::new(10.0, 0.0)));
        assert!(point_approx_eq(c[1], PointF::new(0.0, 0.0)));
    }

    #[test]
    fn test_is_translate_only() {
        let t = Transformation::new(RectF::new(5.0, 10.0, 20.0, 30.0));
        assert!(t.is_translate_only(20.0, 30.0));

        let mut t2 = Transformation::new(RectF::new(0.0, 0.0, 10.0, 10.0));
        let pivot = t2.pivot();
        t2.rotate_around(0.1, pivot);
        assert!(!t2.is_translate_only(10.0, 10.0));
    }
}
