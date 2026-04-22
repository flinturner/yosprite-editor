/// ExtraCel: pre-rendered transform preview (modeled after Aseprite's ExtraCel).
///
/// Instead of duplicating inverse-transform pixel sampling in both the canvas
/// compositor and the transform confirm path, `render_transformed()` produces
/// a single `ExtraCel` image that both paths can consume.

use crate::image::Image;
use crate::selection::Selection;
use crate::transformation::{Transformation, PointF};
use crate::ColorMode;

/// A pre-rendered transformed image positioned on the canvas.
pub struct ExtraCel {
    /// Rendered RGBA pixels covering the transform's axis-aligned bounding box.
    pub image: Image,
    /// Canvas X of the image's top-left corner.
    pub x: i32,
    /// Canvas Y of the image's top-left corner.
    pub y: i32,
}

/// Render a floating image through a transform into a new `ExtraCel`.
///
/// This is the single rasterization path for transforms — used by both the
/// canvas preview compositor and `confirm_transform()`.
///
/// Returns `None` if nothing to render (empty image, fully off-canvas, etc.).
pub fn render_transformed(
    floating_image: &Image,
    floating_mask: &Selection,
    transform: &Transformation,
    canvas_w: u32,
    canvas_h: u32,
    use_rotsprite: bool,
) -> Option<ExtraCel> {
    let float_w = floating_image.width();
    let float_h = floating_image.height();
    if float_w == 0 || float_h == 0 {
        return None;
    }

    if transform.is_translate_only(float_w as f32, float_h as f32) {
        render_translate_only(floating_image, floating_mask, transform, float_w, float_h, canvas_w, canvas_h)
    } else {
        render_full(floating_image, floating_mask, transform, float_w, float_h, canvas_w, canvas_h, use_rotsprite)
    }
}

/// Full inverse-transform path (rotation, scale, skew, flip).
///
/// When the transform involves rotation or skew, uses RotSprite for pixel-art-aware
/// rendering (Scale2x × 3 → sample at 8× → produces smoother edges).
/// For scale-only or flip-only transforms, uses standard nearest-neighbor.
fn render_full(
    floating_image: &Image,
    floating_mask: &Selection,
    transform: &Transformation,
    float_w: u32,
    float_h: u32,
    canvas_w: u32,
    canvas_h: u32,
    use_rotsprite: bool,
) -> Option<ExtraCel> {
    let tb = transform.transformed_bounds();
    let iter_x0 = (tb.x.floor() as i32).max(0);
    let iter_y0 = (tb.y.floor() as i32).max(0);
    let iter_x1 = ((tb.x + tb.w).ceil() as i32).min(canvas_w as i32);
    let iter_y1 = ((tb.y + tb.h).ceil() as i32).min(canvas_h as i32);

    if iter_x1 <= iter_x0 || iter_y1 <= iter_y0 {
        return None;
    }

    // Guard against singular transform (determinant near zero)
    if transform.transform.determinant().abs() < 0.001 {
        return None;
    }

    let out_w = (iter_x1 - iter_x0) as u32;
    let out_h = (iter_y1 - iter_y0) as u32;

    // Use RotSprite when rotation/skew/flip is present and the user has it enabled
    if use_rotsprite && transform.has_distortion() {
        // Build masked source image (apply mask to a clean copy)
        let masked = build_masked_source(floating_image, floating_mask, float_w, float_h);

        let result = crate::rotsprite::rotsprite_transform(
            &masked,
            out_w,
            out_h,
            |dx, dy| {
                // Map output pixel to canvas coords, then inverse-transform to source
                let canvas_x = dx + iter_x0 as f32;
                let canvas_y = dy + iter_y0 as f32;
                let src = transform.inverse_point(PointF::new(canvas_x, canvas_y));
                (src.x, src.y)
            },
        );

        Some(ExtraCel { image: result, x: iter_x0, y: iter_y0 })
    } else {
        // Scale-only or non-RotSprite: standard nearest-neighbor
        render_full_nn(floating_image, floating_mask, transform,
            float_w, float_h, iter_x0, iter_y0, out_w, out_h)
    }
}

/// Build a clean source image with mask applied.
fn build_masked_source(
    floating_image: &Image,
    floating_mask: &Selection,
    float_w: u32,
    float_h: u32,
) -> Image {
    let mut masked = Image::new(float_w, float_h, ColorMode::Rgba);
    for y in 0..float_h {
        for x in 0..float_w {
            if floating_mask.is_selected(x, y) {
                let color = floating_image.get_pixel_rgba(x, y);
                if color.a != 0 {
                    masked.set_pixel_rgba(x, y, color);
                }
            }
        }
    }
    masked
}

/// Standard nearest-neighbor inverse transform.
fn render_full_nn(
    floating_image: &Image,
    floating_mask: &Selection,
    transform: &Transformation,
    float_w: u32,
    float_h: u32,
    iter_x0: i32,
    iter_y0: i32,
    out_w: u32,
    out_h: u32,
) -> Option<ExtraCel> {
    let mut out = Image::new(out_w, out_h, ColorMode::Rgba);

    let iter_x1 = iter_x0 + out_w as i32;
    let iter_y1 = iter_y0 + out_h as i32;

    for canvas_y in iter_y0..iter_y1 {
        for canvas_x in iter_x0..iter_x1 {
            // Inverse-transform canvas position to local (source) space
            let src = transform.inverse_point(PointF::new(
                canvas_x as f32 + 0.5,
                canvas_y as f32 + 0.5,
            ));

            let src_xi = src.x.floor() as i32;
            let src_yi = src.y.floor() as i32;

            if src_xi >= 0 && src_yi >= 0
                && (src_xi as u32) < float_w && (src_yi as u32) < float_h
            {
                if floating_mask.is_selected(src_xi as u32, src_yi as u32) {
                    let color = floating_image.get_pixel_rgba(src_xi as u32, src_yi as u32);
                    if color.a != 0 {
                        let ox = (canvas_x - iter_x0) as u32;
                        let oy = (canvas_y - iter_y0) as u32;
                        out.set_pixel_rgba(ox, oy, color);
                    }
                }
            }
        }
    }

    Some(ExtraCel { image: out, x: iter_x0, y: iter_y0 })
}

/// Simple translate-only path (no rotation, scale, skew, or flip).
fn render_translate_only(
    floating_image: &Image,
    floating_mask: &Selection,
    transform: &Transformation,
    float_w: u32,
    float_h: u32,
    canvas_w: u32,
    canvas_h: u32,
) -> Option<ExtraCel> {
    // Extract integer translation from the affine matrix
    let origin = transform.canvas_origin();
    let tx = origin.x.round() as i32;
    let ty = origin.y.round() as i32;

    // Compute output bounds clipped to canvas
    let out_x0 = tx.max(0);
    let out_y0 = ty.max(0);
    let out_x1 = (tx + float_w as i32).min(canvas_w as i32);
    let out_y1 = (ty + float_h as i32).min(canvas_h as i32);

    if out_x1 <= out_x0 || out_y1 <= out_y0 {
        return None;
    }

    let out_w = (out_x1 - out_x0) as u32;
    let out_h = (out_y1 - out_y0) as u32;
    let mut out = Image::new(out_w, out_h, ColorMode::Rgba);

    for fy in 0..float_h {
        let canvas_y = fy as i32 + ty;
        if canvas_y < 0 || canvas_y >= canvas_h as i32 { continue; }

        for fx in 0..float_w {
            if floating_mask.is_selected(fx, fy) {
                let color = floating_image.get_pixel_rgba(fx, fy);
                if color.a != 0 {
                    let canvas_x = fx as i32 + tx;
                    if canvas_x >= 0 && canvas_x < canvas_w as i32 {
                        let ox = (canvas_x - out_x0) as u32;
                        let oy = (canvas_y - out_y0) as u32;
                        out.set_pixel_rgba(ox, oy, color);
                    }
                }
            }
        }
    }

    Some(ExtraCel { image: out, x: out_x0, y: out_y0 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Rgba, Selection};
    use crate::transformation::Transformation;

    #[test]
    fn test_render_identity_transform() {
        // 3x3 floating image with a 2x2 red square at (0,0)
        let mut img = Image::new(3, 3, ColorMode::Rgba);
        let red = Rgba::new(255, 0, 0, 255);
        img.set_pixel_rgba(0, 0, red);
        img.set_pixel_rgba(1, 0, red);
        img.set_pixel_rgba(0, 1, red);
        img.set_pixel_rgba(1, 1, red);

        let mut mask = Selection::new(3, 3);
        mask.set(0, 0, true);
        mask.set(1, 0, true);
        mask.set(0, 1, true);
        mask.set(1, 1, true);

        // Identity transform at origin
        let xform = Transformation::from_pixel_rect(0, 0, 3, 3);
        let cel = render_transformed(&img, &mask, &xform, 10, 10, true).unwrap();

        assert_eq!(cel.x, 0);
        assert_eq!(cel.y, 0);
        assert_eq!(cel.image.width(), 3);
        assert_eq!(cel.image.height(), 3);
        assert_eq!(cel.image.get_pixel_rgba(0, 0), red);
        assert_eq!(cel.image.get_pixel_rgba(1, 1), red);
        assert_eq!(cel.image.get_pixel_rgba(2, 2), Rgba::TRANSPARENT);
    }

    #[test]
    fn test_render_translated() {
        let mut img = Image::new(2, 2, ColorMode::Rgba);
        let blue = Rgba::new(0, 0, 255, 255);
        img.set_pixel_rgba(0, 0, blue);
        img.set_pixel_rgba(1, 0, blue);
        img.set_pixel_rgba(0, 1, blue);
        img.set_pixel_rgba(1, 1, blue);

        let mut mask = Selection::new(2, 2);
        mask.select_all();

        // Translate to (5, 5)
        let xform = Transformation::from_pixel_rect(5, 5, 2, 2);
        let cel = render_transformed(&img, &mask, &xform, 10, 10, true).unwrap();

        assert_eq!(cel.x, 5);
        assert_eq!(cel.y, 5);
        assert_eq!(cel.image.width(), 2);
        assert_eq!(cel.image.height(), 2);
        assert_eq!(cel.image.get_pixel_rgba(0, 0), blue);
    }

    #[test]
    fn test_render_off_canvas_returns_none() {
        let mut img = Image::new(2, 2, ColorMode::Rgba);
        img.set_pixel_rgba(0, 0, Rgba::new(255, 0, 0, 255));

        let mut mask = Selection::new(2, 2);
        mask.select_all();

        // Completely off-canvas
        let xform = Transformation::from_pixel_rect(100, 100, 2, 2);
        let result = render_transformed(&img, &mask, &xform, 10, 10, true);
        assert!(result.is_none());
    }

    #[test]
    fn test_render_flip_h() {
        let mut img = Image::new(2, 1, ColorMode::Rgba);
        let red = Rgba::new(255, 0, 0, 255);
        let green = Rgba::new(0, 255, 0, 255);
        img.set_pixel_rgba(0, 0, red);
        img.set_pixel_rgba(1, 0, green);

        let mut mask = Selection::new(2, 1);
        mask.select_all();

        let mut xform = Transformation::from_pixel_rect(0, 0, 2, 1);
        let pivot = xform.pivot();
        xform.flip_h_around(pivot);
        let cel = render_transformed(&img, &mask, &xform, 10, 10, true).unwrap();

        // Flipped horizontally: pixel 0 should be green, pixel 1 should be red
        assert_eq!(cel.image.get_pixel_rgba(0, 0), green);
        assert_eq!(cel.image.get_pixel_rgba(1, 0), red);
    }

    #[test]
    fn test_render_scaled_2x() {
        let mut img = Image::new(2, 2, ColorMode::Rgba);
        let red = Rgba::new(255, 0, 0, 255);
        img.set_pixel_rgba(0, 0, red);
        img.set_pixel_rgba(1, 0, red);
        img.set_pixel_rgba(0, 1, red);
        img.set_pixel_rgba(1, 1, red);

        let mut mask = Selection::new(2, 2);
        mask.select_all();

        // Scale 2x from origin: transform maps local (0,0)-(2,2) to canvas (0,0)-(4,4)
        let mut xform = Transformation::from_pixel_rect(0, 0, 2, 2);
        // Scale 2x around the canvas origin (0,0) to keep it at top-left
        xform.scale_around(2.0, 2.0, PointF::new(0.0, 0.0));
        let cel = render_transformed(&img, &mask, &xform, 10, 10, true).unwrap();

        assert_eq!(cel.image.width(), 4);
        assert_eq!(cel.image.height(), 4);
        // All pixels should be red (nearest-neighbor 2x upscale)
        for y in 0..4 {
            for x in 0..4 {
                assert_eq!(cel.image.get_pixel_rgba(x, y), red);
            }
        }
    }
}
