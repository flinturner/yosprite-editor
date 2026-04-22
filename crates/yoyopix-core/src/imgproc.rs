//! Image processing primitives for layer style effects:
//! Gaussian blur, morphological dilation/erosion, alpha extraction, offset.

use crate::color::Rgba;
use crate::palette::Palette;

/// Extract the alpha channel from raw pixel data into a flat `Vec<u8>` of length w*h.
pub fn extract_alpha_mask(
    data: &[u8],
    w: u32,
    h: u32,
    bpp: usize,
    color_mode: crate::ColorMode,
    palette: &Palette,
) -> Vec<u8> {
    let len = (w as usize) * (h as usize);
    let mut mask = vec![0u8; len];
    for i in 0..len {
        let off = i * bpp;
        if off + bpp > data.len() {
            break;
        }
        mask[i] = match color_mode {
            crate::ColorMode::Rgba => data[off + 3],
            crate::ColorMode::Grayscale => data[off + 1],
            crate::ColorMode::Indexed => {
                let idx = data[off];
                if palette.is_transparent(idx) {
                    0
                } else {
                    palette.get_color(idx).a
                }
            }
        };
    }
    mask
}

/// Build a 1D Gaussian kernel for the given radius.
/// Returns weights scaled by 256 for integer arithmetic.
fn build_gaussian_kernel(radius: u32) -> Vec<u32> {
    if radius == 0 {
        return vec![256];
    }
    let sigma = (radius as f64) / 2.0;
    let sigma2 = 2.0 * sigma * sigma;
    let size = (2 * radius + 1) as usize;
    let mut kernel = vec![0u32; size];
    let mut sum = 0.0f64;
    for i in 0..size {
        let x = i as f64 - radius as f64;
        let w = (-x * x / sigma2).exp();
        kernel[i] = (w * 65536.0) as u32;
        sum += w;
    }
    // Normalize to sum to 256
    let scale = 256.0 / sum;
    for i in 0..size {
        let x = i as f64 - radius as f64;
        let w = (-x * x / sigma2).exp();
        kernel[i] = (w * scale) as u32;
    }
    kernel
}

/// Separable Gaussian blur on a single-channel (alpha) buffer, in-place.
/// Two-pass: horizontal then vertical. Clamp-to-edge border handling.
pub fn gaussian_blur_alpha(buf: &mut Vec<u8>, w: u32, h: u32, radius: u32) {
    if radius == 0 || w == 0 || h == 0 {
        return;
    }
    let kernel = build_gaussian_kernel(radius);
    let r = radius as i32;
    let wu = w as usize;
    let hu = h as usize;

    // Horizontal pass
    let mut tmp = vec![0u8; wu * hu];
    for y in 0..hu {
        for x in 0..wu {
            let mut acc: u32 = 0;
            for k in -r..=r {
                let sx = (x as i32 + k).clamp(0, wu as i32 - 1) as usize;
                acc += buf[y * wu + sx] as u32 * kernel[(k + r) as usize];
            }
            tmp[y * wu + x] = (acc >> 8).min(255) as u8;
        }
    }

    // Vertical pass
    for y in 0..hu {
        for x in 0..wu {
            let mut acc: u32 = 0;
            for k in -r..=r {
                let sy = (y as i32 + k).clamp(0, hu as i32 - 1) as usize;
                acc += tmp[sy * wu + x] as u32 * kernel[(k + r) as usize];
            }
            buf[y * wu + x] = (acc >> 8).min(255) as u8;
        }
    }
}

/// Morphological dilation: expand opaque regions by `radius` pixels.
/// Uses a circular structuring element.
pub fn dilate_alpha(buf: &[u8], w: u32, h: u32, radius: u32) -> Vec<u8> {
    if radius == 0 {
        return buf.to_vec();
    }
    let wu = w as usize;
    let hu = h as usize;
    let r = radius as i32;
    let mut out = vec![0u8; wu * hu];

    for y in 0..hu {
        for x in 0..wu {
            let mut max_val: u8 = 0;
            for dy in -r..=r {
                let sy = y as i32 + dy;
                if sy < 0 || sy >= hu as i32 {
                    continue;
                }
                for dx in -r..=r {
                    let sx = x as i32 + dx;
                    if sx < 0 || sx >= wu as i32 {
                        continue;
                    }
                    // Circular structuring element
                    if dx * dx + dy * dy <= r * r {
                        let v = buf[sy as usize * wu + sx as usize];
                        if v > max_val {
                            max_val = v;
                        }
                    }
                }
            }
            out[y * wu + x] = max_val;
        }
    }
    out
}

/// Morphological erosion: shrink opaque regions by `radius` pixels.
/// Uses a circular structuring element.
pub fn erode_alpha(buf: &[u8], w: u32, h: u32, radius: u32) -> Vec<u8> {
    if radius == 0 {
        return buf.to_vec();
    }
    let wu = w as usize;
    let hu = h as usize;
    let r = radius as i32;
    let mut out = vec![255u8; wu * hu];

    for y in 0..hu {
        for x in 0..wu {
            let mut min_val: u8 = 255;
            for dy in -r..=r {
                let sy = y as i32 + dy;
                if sy < 0 || sy >= hu as i32 {
                    min_val = 0;
                    continue;
                }
                for dx in -r..=r {
                    let sx = x as i32 + dx;
                    if sx < 0 || sx >= wu as i32 {
                        min_val = 0;
                        continue;
                    }
                    if dx * dx + dy * dy <= r * r {
                        let v = buf[sy as usize * wu + sx as usize];
                        if v < min_val {
                            min_val = v;
                        }
                    }
                }
            }
            out[y * wu + x] = min_val;
        }
    }
    out
}

/// Translate an alpha buffer by (dx, dy) pixels, filling exposed areas with 0.
pub fn offset_alpha(buf: &[u8], w: u32, h: u32, dx: i32, dy: i32) -> Vec<u8> {
    let wu = w as usize;
    let hu = h as usize;
    let mut out = vec![0u8; wu * hu];

    for y in 0..hu {
        let src_y = y as i32 - dy;
        if src_y < 0 || src_y >= hu as i32 {
            continue;
        }
        for x in 0..wu {
            let src_x = x as i32 - dx;
            if src_x < 0 || src_x >= wu as i32 {
                continue;
            }
            out[y * wu + x] = buf[src_y as usize * wu + src_x as usize];
        }
    }
    out
}

/// Apply spread/choke to an alpha buffer. Spread 0 = no change, 100 = full threshold to hard edge.
pub fn apply_spread(buf: &mut [u8], spread_pct: u8) {
    if spread_pct == 0 {
        return;
    }
    // threshold: at 100% spread, everything > 0 becomes 255
    // at 50% spread, threshold is at alpha 128
    let threshold = 255u16 - (spread_pct as u16 * 255 / 100);
    if threshold == 0 {
        // Everything non-zero becomes 255
        for v in buf.iter_mut() {
            if *v > 0 {
                *v = 255;
            }
        }
    } else {
        for v in buf.iter_mut() {
            let val = *v as u16;
            if val >= threshold {
                *v = 255;
            } else {
                *v = (val * 255 / threshold).min(255) as u8;
            }
        }
    }
}

/// Colorize an alpha mask into an RGBA buffer: fill with color, multiply alpha by opacity.
pub fn colorize_alpha(mask: &[u8], w: u32, h: u32, color: Rgba, opacity: u8) -> Vec<u8> {
    let len = (w as usize) * (h as usize);
    let mut rgba = vec![0u8; len * 4];
    let op = opacity as u16;
    for i in 0..len {
        let a = mask[i] as u16;
        if a == 0 {
            continue;
        }
        let final_a = (a * op / 255).min(255) as u8;
        if final_a == 0 {
            continue;
        }
        let off = i * 4;
        rgba[off] = color.r;
        rgba[off + 1] = color.g;
        rgba[off + 2] = color.b;
        rgba[off + 3] = final_a;
    }
    rgba
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blur_radius_zero_is_identity() {
        let mut buf = vec![0, 0, 0, 0, 255, 0, 0, 0, 0];
        let original = buf.clone();
        gaussian_blur_alpha(&mut buf, 3, 3, 0);
        assert_eq!(buf, original);
    }

    #[test]
    fn blur_spreads_single_pixel() {
        // 5x5 buffer with center pixel set
        let mut buf = vec![0u8; 25];
        buf[12] = 255; // center
        gaussian_blur_alpha(&mut buf, 5, 5, 1);
        // Center should be reduced, neighbors should be non-zero
        assert!(buf[12] > 0);
        assert!(buf[11] > 0); // left
        assert!(buf[13] > 0); // right
        assert!(buf[7] > 0);  // above
        assert!(buf[17] > 0); // below
    }

    #[test]
    fn dilate_expands_single_pixel() {
        let mut buf = vec![0u8; 25];
        buf[12] = 255; // center of 5x5
        let out = dilate_alpha(&buf, 5, 5, 1);
        assert_eq!(out[12], 255); // center
        assert_eq!(out[11], 255); // left
        assert_eq!(out[13], 255); // right
        assert_eq!(out[7], 255);  // above
        assert_eq!(out[17], 255); // below
        // Corners of the 3x3 around center should also be set (radius 1 circle includes them)
    }

    #[test]
    fn erode_shrinks_filled_square() {
        // 5x5 fully opaque
        let buf = vec![255u8; 25];
        let out = erode_alpha(&buf, 5, 5, 1);
        // Corner pixel (0,0) should be eroded (has out-of-bounds neighbors = 0)
        assert_eq!(out[0], 0);  // (0,0) corner
        // Edge pixel (2,0) top edge should be eroded (neighbor above is out of bounds)
        assert_eq!(out[2], 0);  // (2,0) top edge
        // Interior pixel (1,1) has all neighbors within bounds: should survive
        assert_eq!(out[6], 255);  // (1,1) one step in
        // Center should remain
        assert_eq!(out[12], 255);
    }

    #[test]
    fn offset_shifts_correctly() {
        let mut buf = vec![0u8; 9]; // 3x3
        buf[0] = 255; // top-left
        let out = offset_alpha(&buf, 3, 3, 1, 1);
        // Should be at (1,1) = index 4
        assert_eq!(out[4], 255);
        assert_eq!(out[0], 0);
    }

    #[test]
    fn spread_at_100_makes_hard_edge() {
        let mut buf = vec![0, 50, 128, 200, 255];
        apply_spread(&mut buf, 100);
        assert_eq!(buf, vec![0, 255, 255, 255, 255]);
    }

    #[test]
    fn colorize_produces_correct_rgba() {
        let mask = vec![0, 128, 255];
        let rgba = colorize_alpha(&mask, 3, 1, Rgba::new(255, 0, 0, 255), 255);
        // First pixel: alpha 0 → all zeros
        assert_eq!(rgba[0..4], [0, 0, 0, 0]);
        // Second pixel: alpha 128
        assert_eq!(rgba[4], 255);
        assert_eq!(rgba[5], 0);
        assert_eq!(rgba[6], 0);
        assert_eq!(rgba[7], 128);
        // Third pixel: alpha 255
        assert_eq!(rgba[8..12], [255, 0, 0, 255]);
    }
}
