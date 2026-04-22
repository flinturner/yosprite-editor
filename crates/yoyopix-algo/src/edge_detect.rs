/// Compute gradient magnitude at each pixel using the Sobel 3x3 operator.
///
/// `get_luminance(x, y)` should return a value in [0.0, 1.0].
/// Output: `Vec<f32>` of length `width * height`, each value is the gradient
/// magnitude normalized to [0.0, 1.0].
pub fn sobel_gradient(
    width: u32,
    height: u32,
    get_luminance: impl Fn(u32, u32) -> f32,
) -> Vec<f32> {
    let w = width as usize;
    let h = height as usize;
    let mut result = vec![0.0f32; w * h];

    if w < 3 || h < 3 {
        return result;
    }

    // Pre-compute luminance grid for cache-friendly access
    let mut lum = vec![0.0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            lum[y * w + x] = get_luminance(x as u32, y as u32);
        }
    }

    let mut max_mag = 0.0f32;

    // Sobel kernels:
    // Gx = [[-1, 0, 1], [-2, 0, 2], [-1, 0, 1]]
    // Gy = [[-1, -2, -1], [0, 0, 0], [1, 2, 1]]
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let tl = lum[(y - 1) * w + (x - 1)];
            let tc = lum[(y - 1) * w + x];
            let tr = lum[(y - 1) * w + (x + 1)];
            let ml = lum[y * w + (x - 1)];
            let mr = lum[y * w + (x + 1)];
            let bl = lum[(y + 1) * w + (x - 1)];
            let bc = lum[(y + 1) * w + x];
            let br = lum[(y + 1) * w + (x + 1)];

            let gx = -tl + tr - 2.0 * ml + 2.0 * mr - bl + br;
            let gy = -tl - 2.0 * tc - tr + bl + 2.0 * bc + br;
            let mag = (gx * gx + gy * gy).sqrt();

            result[y * w + x] = mag;
            if mag > max_mag {
                max_mag = mag;
            }
        }
    }

    // Normalize to [0.0, 1.0]
    if max_mag > 0.0 {
        let inv = 1.0 / max_mag;
        for val in result.iter_mut() {
            *val *= inv;
        }
    }

    result
}

/// Convert RGBA to luminance in [0.0, 1.0] using standard Rec. 601 luma weights.
#[inline]
pub fn rgba_to_luminance(r: u8, g: u8, b: u8) -> f32 {
    (0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32) / 255.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solid_color_has_zero_gradient() {
        let grad = sobel_gradient(8, 8, |_, _| 0.5);
        for &v in &grad {
            assert!(v < 0.001, "expected ~0, got {}", v);
        }
    }

    #[test]
    fn black_white_split_has_high_gradient_at_boundary() {
        // Left half black, right half white
        let w = 16u32;
        let h = 8u32;
        let grad = sobel_gradient(w, h, |x, _y| {
            if x < w / 2 { 0.0 } else { 1.0 }
        });

        // Gradient should be high at x = w/2 boundary (columns 7-8)
        let boundary_col = (w / 2) as usize;
        let mid_row = (h / 2) as usize;
        let boundary_val = grad[mid_row * w as usize + boundary_col];
        let interior_val = grad[mid_row * w as usize + 2]; // well inside left half

        assert!(boundary_val > 0.5, "boundary gradient should be high, got {}", boundary_val);
        assert!(interior_val < 0.1, "interior gradient should be low, got {}", interior_val);
    }

    #[test]
    fn rgba_luminance_black_white() {
        assert!((rgba_to_luminance(0, 0, 0) - 0.0).abs() < 0.001);
        assert!((rgba_to_luminance(255, 255, 255) - 1.0).abs() < 0.001);
    }
}
