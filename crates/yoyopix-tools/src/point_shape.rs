use yoyopix_core::Point;
use std::sync::atomic::{AtomicU64, Ordering};

/// Simple LCG random number generator for reproducible spray patterns
static RNG_STATE: AtomicU64 = AtomicU64::new(12345);

pub(crate) fn random_u32() -> u32 {
    // Linear congruential generator
    let old = RNG_STATE.load(Ordering::Relaxed);
    let new = old.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    RNG_STATE.store(new, Ordering::Relaxed);
    (new >> 32) as u32
}

/// Expands a single point into a set of pixel positions based on brush shape.
pub trait PointShape: Send {
    fn expand(&self, point: Point, brush_size: u32) -> Vec<Point>;
}

/// Single pixel shape (1x1 brush). The simplest case.
pub struct PixelShape;

impl PointShape for PixelShape {
    fn expand(&self, point: Point, _brush_size: u32) -> Vec<Point> {
        vec![point]
    }
}

/// Circle brush shape using Bresenham's filled ellipse algorithm.
/// Produces pixel-perfect circles matching Aseprite's brush output.
pub struct CircleShape;

impl PointShape for CircleShape {
    fn expand(&self, center: Point, brush_size: u32) -> Vec<Point> {
        if brush_size <= 1 {
            return vec![center];
        }

        let d = brush_size as i32;
        let off = -(d / 2); // offset to center the brush on the cursor

        // Scanline buffer: track leftmost and rightmost x for each row.
        // This ensures each pixel is emitted exactly once, preventing
        // duplicate-point artifacts in semi-transparent previews and
        // non-idempotent inks (Darken, Lighten).
        let mut span_left = vec![i32::MAX; d as usize];
        let mut span_right = vec![i32::MIN; d as usize];

        // Bresenham's filled ellipse algorithm for bounding box (0,0)-(d-1,d-1)
        let a0 = d - 1;
        let b0 = d - 1;
        let b1_parity = b0 & 1;

        let mut dx: i64 = 4 * (1 - a0 as i64) * (b0 as i64 * b0 as i64);
        let mut dy: i64 = 4 * (b1_parity as i64 + 1) * (a0 as i64 * a0 as i64);
        let mut err: i64 = dx + dy + b1_parity as i64 * a0 as i64 * a0 as i64;

        let mut left = 0i32;
        let mut right = d - 1;
        let mut top = (b0 + 1) / 2;
        let mut bottom = top - b1_parity;

        let a_coeff = 8 * a0 as i64 * a0 as i64;
        let b_coeff = 8 * b0 as i64 * b0 as i64;

        loop {
            // Record horizontal spans at top and bottom scanlines
            if top >= 0 && (top as usize) < d as usize {
                span_left[top as usize] = span_left[top as usize].min(left);
                span_right[top as usize] = span_right[top as usize].max(right);
            }
            if top != bottom && bottom >= 0 && (bottom as usize) < d as usize {
                span_left[bottom as usize] = span_left[bottom as usize].min(left);
                span_right[bottom as usize] = span_right[bottom as usize].max(right);
            }

            let e2 = 2 * err;
            if e2 <= dy {
                top += 1;
                bottom -= 1;
                dy += a_coeff;
                err += dy;
            }
            if e2 >= dx || 2 * err > dy {
                left += 1;
                right -= 1;
                dx += b_coeff;
                err += dx;
            }
            if left > right {
                break;
            }
        }

        // Fill remaining center column pixels
        while top - bottom <= b0 {
            if top >= 0 && (top as usize) < d as usize {
                span_left[top as usize] = span_left[top as usize].min(left - 1);
                span_right[top as usize] = span_right[top as usize].max(right + 1);
            }
            if top != bottom && bottom >= 0 && (bottom as usize) < d as usize {
                span_left[bottom as usize] = span_left[bottom as usize].min(left - 1);
                span_right[bottom as usize] = span_right[bottom as usize].max(right + 1);
            }
            top += 1;
            bottom -= 1;
        }

        // Generate points from scanline spans (each pixel emitted exactly once)
        let mut points = Vec::new();
        for y in 0..d {
            let sl = span_left[y as usize];
            let sr = span_right[y as usize];
            if sl <= sr {
                for x in sl..=sr {
                    points.push(Point::new(center.x + off + x, center.y + off + y));
                }
            }
        }

        points
    }
}

/// Square brush shape.
pub struct SquareShape;

impl PointShape for SquareShape {
    fn expand(&self, center: Point, brush_size: u32) -> Vec<Point> {
        if brush_size <= 1 {
            return vec![center];
        }

        let d = brush_size as i32;
        let off = -(d / 2);
        let mut points = Vec::new();

        for y in 0..d {
            for x in 0..d {
                points.push(Point::new(center.x + off + x, center.y + off + y));
            }
        }

        points
    }
}

/// Spray brush shape: randomly sprays pixels within a circular area.
/// Density is 1-100 (percentage of pixels to fill).
pub struct SprayShape {
    pub density: u32,
}

/// Custom brush pattern for use as a PointShape.
/// Stores relative offsets from center and their colors.
#[derive(Clone)]
pub struct CustomBrushPattern {
    /// Pixel offsets relative to center, with their RGBA colors
    pub pixels: Vec<(i32, i32, [u8; 4])>,
    /// Width of the pattern
    pub width: u32,
    /// Height of the pattern
    pub height: u32,
}

impl SprayShape {
    pub fn new(density: u32) -> Self {
        Self { density: density.clamp(1, 100) }
    }
}

impl PointShape for SprayShape {
    fn expand(&self, center: Point, brush_size: u32) -> Vec<Point> {
        if brush_size <= 1 {
            return vec![center];
        }

        // Use the same Bresenham circle as CircleShape, but randomly include points
        let circle = CircleShape;
        let all_points = circle.expand(center, brush_size);
        let mut points: Vec<Point> = all_points
            .into_iter()
            .filter(|_| (random_u32() % 100) < self.density)
            .collect();

        // Always include at least one point
        if points.is_empty() {
            points.push(center);
        }

        points
    }
}

impl CustomBrushPattern {
    /// Create a new custom brush pattern from pixel data.
    /// The pixels should be centered around (0,0).
    pub fn new(pixels: Vec<(i32, i32, [u8; 4])>, width: u32, height: u32) -> Self {
        Self { pixels, width, height }
    }

    /// Create a custom brush from an image.
    /// Only non-transparent pixels are included.
    pub fn from_image(data: &[u8], width: u32, height: u32) -> Self {
        let mut pixels = Vec::new();
        let cx = width as i32 / 2;
        let cy = height as i32 / 2;

        for y in 0..height {
            for x in 0..width {
                let off = ((y as usize) * (width as usize) + (x as usize)) * 4;
                if off + 4 > data.len() { continue; }
                let a = data[off + 3];
                if a > 0 {
                    let rgba = [data[off], data[off + 1], data[off + 2], data[off + 3]];
                    // Store relative to center
                    pixels.push((x as i32 - cx, y as i32 - cy, rgba));
                }
            }
        }

        Self { pixels, width, height }
    }

    /// Get the points that make up this brush (without color info).
    pub fn points(&self) -> Vec<(i32, i32)> {
        self.pixels.iter().map(|(dx, dy, _)| (*dx, *dy)).collect()
    }

    /// Check if this pattern has any pixels.
    pub fn is_empty(&self) -> bool {
        self.pixels.is_empty()
    }
}

/// Custom brush shape that uses a captured pattern.
pub struct CustomBrushShape {
    pub pattern: CustomBrushPattern,
}

impl CustomBrushShape {
    pub fn new(pattern: CustomBrushPattern) -> Self {
        Self { pattern }
    }
}

impl PointShape for CustomBrushShape {
    fn expand(&self, center: Point, _brush_size: u32) -> Vec<Point> {
        self.pattern.pixels.iter()
            .map(|(dx, dy, _)| Point::new(center.x + dx, center.y + dy))
            .collect()
    }
}
