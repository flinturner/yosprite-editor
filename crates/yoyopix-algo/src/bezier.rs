use crate::bresenham_line;

/// Rasterize a cubic Bézier curve to pixel coordinates.
///
/// Uses recursive De Casteljau subdivision to flatten the curve into segments,
/// then connects each segment with Bresenham lines for pixel-perfect output.
///
/// Parameters: start (x0,y0), control point 1 (cx1,cy1),
/// control point 2 (cx2,cy2), end (x1,y1).
pub fn cubic_bezier(
    x0: i32, y0: i32,
    cx1: i32, cy1: i32,
    cx2: i32, cy2: i32,
    x1: i32, y1: i32,
) -> Vec<(i32, i32)> {
    let mut result = Vec::new();
    flatten_cubic(
        x0 as f64, y0 as f64,
        cx1 as f64, cy1 as f64,
        cx2 as f64, cy2 as f64,
        x1 as f64, y1 as f64,
        &mut result,
        0,
    );
    // Ensure we always include the start point
    if result.is_empty() {
        result.push((x0, y0));
    }
    result
}

/// Flatness threshold: maximum distance of control points from the baseline
/// before we consider the segment flat enough to draw as a straight line.
const FLATNESS: f64 = 0.5;
const MAX_DEPTH: u32 = 16;

fn flatten_cubic(
    x0: f64, y0: f64,
    cx1: f64, cy1: f64,
    cx2: f64, cy2: f64,
    x1: f64, y1: f64,
    result: &mut Vec<(i32, i32)>,
    depth: u32,
) {
    // Check if the curve is flat enough to approximate with a line.
    // We measure the perpendicular distance of control points from the baseline.
    let dx = x1 - x0;
    let dy = y1 - y0;
    let len_sq = dx * dx + dy * dy;

    let is_flat = if len_sq < 1.0 {
        // Degenerate: start ≈ end, check control point distances
        let d1 = (cx1 - x0) * (cx1 - x0) + (cy1 - y0) * (cy1 - y0);
        let d2 = (cx2 - x0) * (cx2 - x0) + (cy2 - y0) * (cy2 - y0);
        d1 < 1.0 && d2 < 1.0
    } else {
        // Distance of control points from baseline (using cross product)
        let d1 = ((cx1 - x1) * dy - (cy1 - y1) * dx).abs();
        let d2 = ((cx2 - x1) * dy - (cy2 - y1) * dx).abs();
        let len = len_sq.sqrt();
        (d1 / len) < FLATNESS && (d2 / len) < FLATNESS
    };

    if is_flat || depth >= MAX_DEPTH {
        // Flat enough: draw a line from (x0,y0) to (x1,y1)
        let line = bresenham_line(x0 as i32, y0 as i32, x1 as i32, y1 as i32);
        for p in line {
            // Skip if same as last point to avoid duplicates at segment joins
            if result.last() != Some(&p) {
                result.push(p);
            }
        }
        return;
    }

    // Subdivide at t=0.5 using De Casteljau
    let m01x = (x0 + cx1) * 0.5;
    let m01y = (y0 + cy1) * 0.5;
    let m12x = (cx1 + cx2) * 0.5;
    let m12y = (cy1 + cy2) * 0.5;
    let m23x = (cx2 + x1) * 0.5;
    let m23y = (cy2 + y1) * 0.5;

    let m012x = (m01x + m12x) * 0.5;
    let m012y = (m01y + m12y) * 0.5;
    let m123x = (m12x + m23x) * 0.5;
    let m123y = (m12y + m23y) * 0.5;

    let mx = (m012x + m123x) * 0.5;
    let my = (m012y + m123y) * 0.5;

    // Recurse on both halves
    flatten_cubic(x0, y0, m01x, m01y, m012x, m012y, mx, my, result, depth + 1);
    flatten_cubic(mx, my, m123x, m123y, m23x, m23y, x1, y1, result, depth + 1);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn straight_line_as_bezier() {
        // A cubic bezier where control points are on the line = straight line
        let pts = cubic_bezier(0, 0, 3, 3, 7, 7, 10, 10);
        // Should produce a diagonal line
        assert!(!pts.is_empty());
        assert_eq!(pts[0], (0, 0));
        assert_eq!(*pts.last().unwrap(), (10, 10));
    }

    #[test]
    fn single_point_bezier() {
        let pts = cubic_bezier(5, 5, 5, 5, 5, 5, 5, 5);
        assert_eq!(pts, vec![(5, 5)]);
    }

    #[test]
    fn simple_curve() {
        // A curve that bends upward
        let pts = cubic_bezier(0, 10, 3, 0, 7, 0, 10, 10);
        assert!(!pts.is_empty());
        assert_eq!(pts[0], (0, 10));
        assert_eq!(*pts.last().unwrap(), (10, 10));
        // The curve should go above y=10 (toward y=0)
        let min_y = pts.iter().map(|p| p.1).min().unwrap();
        assert!(min_y < 10);
    }

    #[test]
    fn no_duplicate_consecutive_pixels() {
        let pts = cubic_bezier(0, 0, 10, 0, 0, 20, 10, 20);
        for pair in pts.windows(2) {
            assert_ne!(pair[0], pair[1], "Found consecutive duplicate pixels");
        }
    }
}
