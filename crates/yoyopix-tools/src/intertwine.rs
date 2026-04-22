use yoyopix_core::Point;

/// Connects a sequence of points into a continuous path of pixels.
pub trait Intertwine: Send {
    fn intertwine(&self, points: &[Point]) -> Vec<Point>;
}

/// Connect consecutive pairs of points with Bresenham lines.
pub struct AsLines;

impl Intertwine for AsLines {
    fn intertwine(&self, points: &[Point]) -> Vec<Point> {
        if points.is_empty() {
            return Vec::new();
        }
        if points.len() == 1 {
            return vec![points[0]];
        }

        let mut result = Vec::new();
        for pair in points.windows(2) {
            let line = yoyopix_algo::bresenham_line(
                pair[0].x, pair[0].y,
                pair[1].x, pair[1].y,
            );
            for (i, (x, y)) in line.into_iter().enumerate() {
                // Skip first point of subsequent segments to avoid duplicates
                if i == 0 && !result.is_empty() {
                    continue;
                }
                result.push(Point::new(x, y));
            }
        }
        result
    }
}

/// Interpret points as corners of a rectangle outline.
/// Expects exactly 2 points: [top-left, bottom-right].
pub struct AsRectangle;

impl Intertwine for AsRectangle {
    fn intertwine(&self, points: &[Point]) -> Vec<Point> {
        if points.len() < 2 {
            return points.to_vec();
        }
        let p0 = points[0];
        let p1 = points[points.len() - 1];
        yoyopix_algo::rect_outline(p0.x, p0.y, p1.x, p1.y)
            .into_iter()
            .map(|(x, y)| Point::new(x, y))
            .collect()
    }
}

/// Interpret points as bounding box corners of an ellipse outline.
/// Expects exactly 2 points: [top-left, bottom-right].
pub struct AsEllipse;

impl Intertwine for AsEllipse {
    fn intertwine(&self, points: &[Point]) -> Vec<Point> {
        if points.len() < 2 {
            return points.to_vec();
        }
        let p0 = points[0];
        let p1 = points[points.len() - 1];
        yoyopix_algo::ellipse_outline(p0.x, p0.y, p1.x, p1.y)
            .into_iter()
            .map(|(x, y)| Point::new(x, y))
            .collect()
    }
}

/// Interpret points as corners of a filled rectangle.
/// Expects exactly 2 points: [top-left, bottom-right].
pub struct AsFilledRect;

impl Intertwine for AsFilledRect {
    fn intertwine(&self, points: &[Point]) -> Vec<Point> {
        if points.len() < 2 {
            return points.to_vec();
        }
        let p0 = points[0];
        let p1 = points[points.len() - 1];
        yoyopix_algo::rect_filled(p0.x, p0.y, p1.x, p1.y)
            .into_iter()
            .map(|(x, y)| Point::new(x, y))
            .collect()
    }
}

/// Interpret points as bounding box corners of a filled ellipse.
/// Expects exactly 2 points: [top-left, bottom-right].
pub struct AsFilledEllipse;

impl Intertwine for AsFilledEllipse {
    fn intertwine(&self, points: &[Point]) -> Vec<Point> {
        if points.len() < 2 {
            return points.to_vec();
        }
        let p0 = points[0];
        let p1 = points[points.len() - 1];
        yoyopix_algo::ellipse_filled(p0.x, p0.y, p1.x, p1.y)
            .into_iter()
            .map(|(x, y)| Point::new(x, y))
            .collect()
    }
}

/// Interpret points as cubic Bézier control points.
/// Expects 4 points: [start, ctrl1, ctrl2, end].
/// Falls back to Bresenham line for 2 points.
pub struct AsBezierCurve;

impl Intertwine for AsBezierCurve {
    fn intertwine(&self, points: &[Point]) -> Vec<Point> {
        if points.len() < 2 {
            return points.to_vec();
        }
        if points.len() < 4 {
            // Fallback: draw a straight line between first and last
            return AsLines.intertwine(points);
        }
        let p0 = points[0];
        let p1 = points[1];
        let p2 = points[2];
        let p3 = points[3];
        yoyopix_algo::cubic_bezier(
            p0.x, p0.y,
            p1.x, p1.y,
            p2.x, p2.y,
            p3.x, p3.y,
        )
        .into_iter()
        .map(|(x, y)| Point::new(x, y))
        .collect()
    }
}

/// Each point is used individually (no connection between points).
pub struct AsPixels;

impl Intertwine for AsPixels {
    fn intertwine(&self, points: &[Point]) -> Vec<Point> {
        points.to_vec()
    }
}

/// Pixel-perfect mode: connects points with lines, then removes L-shaped
/// staircase artifacts for smoother diagonal strokes.
///
/// An L-shape occurs when three consecutive pixels form a corner like:
/// ```text
///   A B      A .
///   . C  ->  . C   (B is removed)
/// ```
pub struct PixelPerfect;

impl Intertwine for PixelPerfect {
    fn intertwine(&self, points: &[Point]) -> Vec<Point> {
        // First, generate the line using standard Bresenham
        let line_points = AsLines.intertwine(points);

        if line_points.len() < 3 {
            return line_points;
        }

        // Remove L-shaped artifacts
        let mut result = Vec::with_capacity(line_points.len());
        let mut i = 0;

        while i < line_points.len() {
            if i + 2 < line_points.len() {
                let a = line_points[i];
                let b = line_points[i + 1];
                let c = line_points[i + 2];

                // Check if A, B, C form an L-shape
                // L-shape means: A and C are diagonal, and B shares one coord with A and one with C
                if is_l_shape(a, b, c) {
                    // Keep A, skip B (the corner), continue checking from C
                    result.push(a);
                    i += 2; // Skip B, next iteration will handle C
                } else {
                    result.push(a);
                    i += 1;
                }
            } else {
                result.push(line_points[i]);
                i += 1;
            }
        }

        result
    }
}

/// Draw a closed polygon outline + scanline fill from a sequence of vertices.
/// The path is auto-closed (last point connects to first).
/// Returns all pixels: outline + interior fill.
pub struct AsFilledContour;

impl Intertwine for AsFilledContour {
    fn intertwine(&self, points: &[Point]) -> Vec<Point> {
        if points.len() < 3 {
            return AsLines.intertwine(points);
        }

        let vertices: Vec<(i32, i32)> = points.iter().map(|p| (p.x, p.y)).collect();
        let outline = yoyopix_algo::polygon_outline(&vertices);
        let fill = yoyopix_algo::polygon_fill(&vertices);

        let mut seen = std::collections::HashSet::new();
        let mut result = Vec::new();

        for (x, y) in outline {
            if seen.insert((x, y)) {
                result.push(Point::new(x, y));
            }
        }
        for (x, y) in fill {
            if seen.insert((x, y)) {
                result.push(Point::new(x, y));
            }
        }

        result
    }
}

/// Draw a closed polygon outline (no fill) from a sequence of vertices.
/// The path is auto-closed (last point connects to first).
pub struct AsContourOutline;

impl Intertwine for AsContourOutline {
    fn intertwine(&self, points: &[Point]) -> Vec<Point> {
        if points.len() < 2 {
            return points.to_vec();
        }

        let vertices: Vec<(i32, i32)> = points.iter().map(|p| (p.x, p.y)).collect();
        let outline = yoyopix_algo::polygon_outline(&vertices);

        outline.into_iter().map(|(x, y)| Point::new(x, y)).collect()
    }
}

/// Check if three points form an L-shape (corner artifact).
/// Returns true if B is the corner of an L formed by A and C.
fn is_l_shape(a: Point, b: Point, c: Point) -> bool {
    // A and C must be diagonal to each other (differ by 1 in both x and y)
    let dx_ac = (c.x - a.x).abs();
    let dy_ac = (c.y - a.y).abs();

    if dx_ac != 1 || dy_ac != 1 {
        return false;
    }

    // B must be adjacent to both A and C (Manhattan distance of 1 from each)
    let dx_ab = (b.x - a.x).abs();
    let dy_ab = (b.y - a.y).abs();
    let dx_bc = (c.x - b.x).abs();
    let dy_bc = (c.y - b.y).abs();

    // B is adjacent to A if one coord same, other differs by 1
    let b_adj_a = (dx_ab == 0 && dy_ab == 1) || (dx_ab == 1 && dy_ab == 0);
    // B is adjacent to C if one coord same, other differs by 1
    let b_adj_c = (dx_bc == 0 && dy_bc == 1) || (dx_bc == 1 && dy_bc == 0);

    b_adj_a && b_adj_c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixel_perfect_removes_l_shape() {
        // Input: three points forming an L
        // (0,0) -> (1,0) -> (1,1) should become (0,0) -> (1,1)
        let input = vec![
            Point::new(0, 0),
            Point::new(1, 0),
            Point::new(1, 1),
        ];

        let result = PixelPerfect.intertwine(&input);

        assert_eq!(result.len(), 2);
        assert_eq!(result[0], Point::new(0, 0));
        assert_eq!(result[1], Point::new(1, 1));
    }

    #[test]
    fn pixel_perfect_keeps_straight_line() {
        // Horizontal line should remain unchanged
        let input = vec![
            Point::new(0, 0),
            Point::new(1, 0),
            Point::new(2, 0),
        ];

        let result = PixelPerfect.intertwine(&input);

        assert_eq!(result.len(), 3);
    }
}
