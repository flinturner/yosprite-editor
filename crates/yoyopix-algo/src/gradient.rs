/// Gradient generation algorithms for pixel art.

/// Gradient shape type
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum GradientShape {
    #[default]
    Linear,
    Radial,
}

/// Dithering pattern for gradients
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum DitherPattern {
    #[default]
    None,
    Ordered2x2,   // Bayer 2x2
    Ordered4x4,   // Bayer 4x4
}

/// Bayer 2x2 dither matrix (normalized to 0.0-1.0 range)
const BAYER_2X2: [[f32; 2]; 2] = [
    [0.0 / 4.0, 2.0 / 4.0],
    [3.0 / 4.0, 1.0 / 4.0],
];

/// Bayer 4x4 dither matrix (normalized to 0.0-1.0 range)
const BAYER_4X4: [[f32; 4]; 4] = [
    [ 0.0 / 16.0,  8.0 / 16.0,  2.0 / 16.0, 10.0 / 16.0],
    [12.0 / 16.0,  4.0 / 16.0, 14.0 / 16.0,  6.0 / 16.0],
    [ 3.0 / 16.0, 11.0 / 16.0,  1.0 / 16.0,  9.0 / 16.0],
    [15.0 / 16.0,  7.0 / 16.0, 13.0 / 16.0,  5.0 / 16.0],
];

/// Calculate the gradient factor (0.0 to 1.0) for a point in a linear gradient.
/// Returns None if the point is outside the gradient area.
fn linear_gradient_factor(
    x: i32, y: i32,
    x1: i32, y1: i32,  // start point
    x2: i32, y2: i32,  // end point
) -> f32 {
    let dx = (x2 - x1) as f32;
    let dy = (y2 - y1) as f32;
    let len_sq = dx * dx + dy * dy;

    if len_sq < 0.001 {
        return 0.5; // Points are too close, use midpoint color
    }

    // Project point onto gradient line
    let px = (x - x1) as f32;
    let py = (y - y1) as f32;
    let t = (px * dx + py * dy) / len_sq;

    t.clamp(0.0, 1.0)
}

/// Calculate the gradient factor for a point in a radial gradient.
fn radial_gradient_factor(
    x: i32, y: i32,
    cx: i32, cy: i32,  // center point
    ex: i32, ey: i32,  // edge point (defines radius)
) -> f32 {
    let dx = (ex - cx) as f32;
    let dy = (ey - cy) as f32;
    let radius = (dx * dx + dy * dy).sqrt();

    if radius < 0.001 {
        return 0.0;
    }

    let px = (x - cx) as f32;
    let py = (y - cy) as f32;
    let dist = (px * px + py * py).sqrt();

    (dist / radius).clamp(0.0, 1.0)
}

/// Get dither threshold for a position based on the dither pattern
fn dither_threshold(x: i32, y: i32, pattern: DitherPattern) -> f32 {
    match pattern {
        DitherPattern::None => 0.5,
        DitherPattern::Ordered2x2 => {
            let px = (x.rem_euclid(2)) as usize;
            let py = (y.rem_euclid(2)) as usize;
            BAYER_2X2[py][px]
        }
        DitherPattern::Ordered4x4 => {
            let px = (x.rem_euclid(4)) as usize;
            let py = (y.rem_euclid(4)) as usize;
            BAYER_4X4[py][px]
        }
    }
}

/// Interpolate between two RGBA colors
fn lerp_color(c1: [u8; 4], c2: [u8; 4], t: f32) -> [u8; 4] {
    let t = t.clamp(0.0, 1.0);
    let inv_t = 1.0 - t;

    [
        (c1[0] as f32 * inv_t + c2[0] as f32 * t).round() as u8,
        (c1[1] as f32 * inv_t + c2[1] as f32 * t).round() as u8,
        (c1[2] as f32 * inv_t + c2[2] as f32 * t).round() as u8,
        (c1[3] as f32 * inv_t + c2[3] as f32 * t).round() as u8,
    ]
}

/// Generate a linear gradient fill.
/// Returns a list of (x, y, color) tuples for all pixels in the rectangular bounds.
pub fn linear_gradient_fill(
    x1: i32, y1: i32,  // start point
    x2: i32, y2: i32,  // end point
    bounds_x: i32, bounds_y: i32, bounds_w: u32, bounds_h: u32,  // area to fill
    color1: [u8; 4],   // start color
    color2: [u8; 4],   // end color
    dither: DitherPattern,
) -> Vec<(i32, i32, [u8; 4])> {
    let mut result = Vec::new();

    for y in bounds_y..(bounds_y + bounds_h as i32) {
        for x in bounds_x..(bounds_x + bounds_w as i32) {
            let t = linear_gradient_factor(x, y, x1, y1, x2, y2);

            let color = if dither == DitherPattern::None {
                lerp_color(color1, color2, t)
            } else {
                // Apply dithering: if t is close to threshold, pick one of the two colors
                let threshold = dither_threshold(x, y, dither);
                if t < threshold {
                    color1
                } else {
                    color2
                }
            };

            result.push((x, y, color));
        }
    }

    result
}

/// Generate a radial gradient fill.
pub fn radial_gradient_fill(
    cx: i32, cy: i32,   // center point
    ex: i32, ey: i32,   // edge point (defines radius)
    bounds_x: i32, bounds_y: i32, bounds_w: u32, bounds_h: u32,
    color1: [u8; 4],    // center color
    color2: [u8; 4],    // edge color
    dither: DitherPattern,
) -> Vec<(i32, i32, [u8; 4])> {
    let mut result = Vec::new();

    for y in bounds_y..(bounds_y + bounds_h as i32) {
        for x in bounds_x..(bounds_x + bounds_w as i32) {
            let t = radial_gradient_factor(x, y, cx, cy, ex, ey);

            let color = if dither == DitherPattern::None {
                lerp_color(color1, color2, t)
            } else {
                let threshold = dither_threshold(x, y, dither);
                if t < threshold {
                    color1
                } else {
                    color2
                }
            };

            result.push((x, y, color));
        }
    }

    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_linear_gradient_factor() {
        // Horizontal gradient from (0,0) to (10,0)
        assert!((linear_gradient_factor(0, 0, 0, 0, 10, 0) - 0.0).abs() < 0.01);
        assert!((linear_gradient_factor(5, 0, 0, 0, 10, 0) - 0.5).abs() < 0.01);
        assert!((linear_gradient_factor(10, 0, 0, 0, 10, 0) - 1.0).abs() < 0.01);
    }

    #[test]
    fn test_radial_gradient_factor() {
        // Radial gradient centered at (5,5) with radius to (10,5)
        assert!((radial_gradient_factor(5, 5, 5, 5, 10, 5) - 0.0).abs() < 0.01);
        assert!((radial_gradient_factor(10, 5, 5, 5, 10, 5) - 1.0).abs() < 0.01);
    }

    #[test]
    fn test_lerp_color() {
        let black = [0, 0, 0, 255];
        let white = [255, 255, 255, 255];

        let mid = lerp_color(black, white, 0.5);
        assert_eq!(mid, [128, 128, 128, 255]);
    }
}
