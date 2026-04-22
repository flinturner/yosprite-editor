/// RotSprite algorithm for pixel-art-aware rotation/transformation.
///
/// Algorithm (from Aseprite):
/// 1. Scale2x upscale × 3 passes (1× → 2× → 4× → 8× resolution)
/// 2. Inverse-transform sample at 8× resolution (parallelogram map)
/// 3. Downscale back to target size via nearest-neighbor
///
/// Scale2x preserves pixel art aesthetics — it anti-aliases edges without
/// introducing new colors. Transforming at 8× gives sub-pixel accuracy,
/// producing dramatically smoother rotations than naive nearest-neighbor.

use crate::image::Image;
use crate::ColorMode;

/// Apply one pass of Scale2x (EPX) to an RGBA image, producing a 2× result.
///
/// For each pixel P with neighbors A(up), B(right), C(left), D(down):
/// ```text
/// top-left     = (C==A && C!=D && A!=B) ? A : P
/// top-right    = (A==B && A!=C && B!=D) ? B : P
/// bottom-left  = (D==C && D!=B && C!=A) ? C : P
/// bottom-right = (B==D && B!=A && D!=C) ? D : P
/// ```
pub fn scale2x(src: &Image) -> Image {
    let w = src.width();
    let h = src.height();
    if w == 0 || h == 0 {
        return Image::new(1, 1, ColorMode::Rgba);
    }

    let out_w = w * 2;
    let out_h = h * 2;
    let mut out = Image::new(out_w, out_h, ColorMode::Rgba);

    for y in 0..h {
        for x in 0..w {
            let p = src.get_pixel_rgba(x, y);
            let a = if y > 0 { src.get_pixel_rgba(x, y - 1) } else { p }; // up
            let b = if x + 1 < w { src.get_pixel_rgba(x + 1, y) } else { p }; // right
            let c = if x > 0 { src.get_pixel_rgba(x - 1, y) } else { p }; // left
            let d = if y + 1 < h { src.get_pixel_rgba(x, y + 1) } else { p }; // down

            let tl = if c == a && c != d && a != b { a } else { p };
            let tr = if a == b && a != c && b != d { b } else { p };
            let bl = if d == c && d != b && c != a { c } else { p };
            let br = if b == d && b != a && d != c { d } else { p };

            let ox = x * 2;
            let oy = y * 2;
            out.set_pixel_rgba(ox, oy, tl);
            out.set_pixel_rgba(ox + 1, oy, tr);
            out.set_pixel_rgba(ox, oy + 1, bl);
            out.set_pixel_rgba(ox + 1, oy + 1, br);
        }
    }

    out
}

/// Apply Scale2x three times to produce an 8× upscaled image.
pub fn scale8x(src: &Image) -> Image {
    let s2 = scale2x(src);
    let s4 = scale2x(&s2);
    scale2x(&s4)
}

/// RotSprite transform: upscale 8×, inverse-transform sample, downscale back.
///
/// `transform_fn` maps a destination pixel `(dx, dy)` in the output image to
/// a source pixel `(sx, sy)` in the original (1×) floating image. The function
/// handles the 8× coordinate scaling internally.
///
/// Returns an image of size `(out_w, out_h)`.
pub fn rotsprite_transform(
    src: &Image,
    out_w: u32,
    out_h: u32,
    transform_fn: impl Fn(f32, f32) -> (f32, f32),
) -> Image {
    if src.width() == 0 || src.height() == 0 || out_w == 0 || out_h == 0 {
        return Image::new(out_w.max(1), out_h.max(1), ColorMode::Rgba);
    }

    // Step 1: Scale2x × 3 → 8× resolution
    let hi_res = scale8x(src);
    let hi_w = hi_res.width();
    let hi_h = hi_res.height();

    // Step 2: Sample at 8× resolution using inverse transform
    // The transform_fn maps output coords to source coords in 1× space.
    // We scale those to 8× space to sample from hi_res.
    let mut out = Image::new(out_w, out_h, ColorMode::Rgba);

    for dy in 0..out_h {
        for dx in 0..out_w {
            let (sx, sy) = transform_fn(dx as f32 + 0.5, dy as f32 + 0.5);

            // Map 1× source coords to 8× hi-res coords
            let hx = (sx * 8.0).floor() as i32;
            let hy = (sy * 8.0).floor() as i32;

            if hx >= 0 && hy >= 0 && (hx as u32) < hi_w && (hy as u32) < hi_h {
                let color = hi_res.get_pixel_rgba(hx as u32, hy as u32);
                if color.a != 0 {
                    out.set_pixel_rgba(dx, dy, color);
                }
            }
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Rgba;

    #[test]
    fn test_scale2x_solid_color() {
        // A solid-color image should produce a solid-color output (no new colors)
        let mut img = Image::new(3, 3, ColorMode::Rgba);
        let red = Rgba::new(255, 0, 0, 255);
        for y in 0..3 {
            for x in 0..3 {
                img.set_pixel_rgba(x, y, red);
            }
        }
        let result = scale2x(&img);
        assert_eq!(result.width(), 6);
        assert_eq!(result.height(), 6);
        for y in 0..6 {
            for x in 0..6 {
                assert_eq!(result.get_pixel_rgba(x, y), red);
            }
        }
    }

    #[test]
    fn test_scale2x_no_new_colors() {
        // Scale2x should never introduce colors not present in the source
        let mut img = Image::new(4, 4, ColorMode::Rgba);
        let red = Rgba::new(255, 0, 0, 255);
        let blue = Rgba::new(0, 0, 255, 255);
        // Checkerboard
        for y in 0..4 {
            for x in 0..4 {
                if (x + y) % 2 == 0 { img.set_pixel_rgba(x, y, red); }
                else { img.set_pixel_rgba(x, y, blue); }
            }
        }
        let result = scale2x(&img);
        for y in 0..result.height() {
            for x in 0..result.width() {
                let px = result.get_pixel_rgba(x, y);
                assert!(px == red || px == blue,
                    "Scale2x introduced a new color at ({},{}): {:?}", x, y, px);
            }
        }
    }

    #[test]
    fn test_scale2x_edge_smoothing() {
        // A diagonal edge should get smoothed corners
        let mut img = Image::new(3, 3, ColorMode::Rgba);
        let black = Rgba::new(0, 0, 0, 255);
        let white = Rgba::new(255, 255, 255, 255);
        // Top-left triangle black, rest white
        img.set_pixel_rgba(0, 0, black);
        img.set_pixel_rgba(1, 0, black);
        img.set_pixel_rgba(0, 1, black);
        img.set_pixel_rgba(2, 0, white);
        img.set_pixel_rgba(1, 1, white);
        img.set_pixel_rgba(2, 1, white);
        img.set_pixel_rgba(0, 2, white);
        img.set_pixel_rgba(1, 2, white);
        img.set_pixel_rgba(2, 2, white);

        let result = scale2x(&img);
        assert_eq!(result.width(), 6);
        assert_eq!(result.height(), 6);
        // Just verify no panics and valid output
        let mut has_black = false;
        let mut has_white = false;
        for y in 0..6 {
            for x in 0..6 {
                let px = result.get_pixel_rgba(x, y);
                if px == black { has_black = true; }
                if px == white { has_white = true; }
            }
        }
        assert!(has_black && has_white);
    }

    #[test]
    fn test_scale8x_dimensions() {
        let img = Image::new(4, 4, ColorMode::Rgba);
        let result = scale8x(&img);
        assert_eq!(result.width(), 32);
        assert_eq!(result.height(), 32);
    }

    #[test]
    fn test_rotsprite_identity_transform() {
        // Identity transform should reproduce the original
        let mut img = Image::new(4, 4, ColorMode::Rgba);
        let red = Rgba::new(255, 0, 0, 255);
        for y in 0..4 {
            for x in 0..4 {
                img.set_pixel_rgba(x, y, red);
            }
        }

        let result = rotsprite_transform(&img, 4, 4, |dx, dy| (dx, dy));
        assert_eq!(result.width(), 4);
        assert_eq!(result.height(), 4);
        for y in 0..4 {
            for x in 0..4 {
                assert_eq!(result.get_pixel_rgba(x, y), red,
                    "Identity transform lost pixel at ({},{})", x, y);
            }
        }
    }

    #[test]
    fn test_rotsprite_no_new_colors() {
        // RotSprite should never introduce new colors
        let mut img = Image::new(4, 4, ColorMode::Rgba);
        let red = Rgba::new(255, 0, 0, 255);
        // Only fill interior, leave transparent border
        for y in 0..4 {
            for x in 0..4 {
                img.set_pixel_rgba(x, y, red);
            }
        }

        // 45-degree rotation
        let angle = std::f32::consts::FRAC_PI_4;
        let cos_a = angle.cos();
        let sin_a = angle.sin();
        let cx = 2.0;
        let cy = 2.0;

        let result = rotsprite_transform(&img, 6, 6, |dx, dy| {
            // Inverse rotate around center
            let rx = dx - cx - 1.0; // offset for larger output
            let ry = dy - cy - 1.0;
            let sx = rx * cos_a + ry * sin_a + cx;
            let sy = -rx * sin_a + ry * cos_a + cy;
            (sx, sy)
        });

        for y in 0..result.height() {
            for x in 0..result.width() {
                let px = result.get_pixel_rgba(x, y);
                assert!(px == red || px.a == 0,
                    "RotSprite introduced a new color at ({},{}): {:?}", x, y, px);
            }
        }
    }
}
