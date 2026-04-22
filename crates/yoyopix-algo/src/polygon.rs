/// Fill a polygon defined by vertices using the even-odd (parity) rule.
/// Returns a Vec of (x, y) interior pixel coordinates.
/// Handles self-intersecting paths correctly.
pub fn polygon_fill(vertices: &[(i32, i32)]) -> Vec<(i32, i32)> {
    if vertices.len() < 3 {
        return Vec::new();
    }

    let min_y = vertices.iter().map(|v| v.1).min().unwrap();
    let max_y = vertices.iter().map(|v| v.1).max().unwrap();

    let mut result = Vec::new();
    let n = vertices.len();

    for y in min_y..=max_y {
        let mut intersections = Vec::new();

        for i in 0..n {
            let (x0, y0) = vertices[i];
            let (x1, y1) = vertices[(i + 1) % n];

            // Skip horizontal edges
            if y0 == y1 {
                continue;
            }

            // Check if scanline crosses this edge (exclude top vertex to avoid double-counting)
            let (lo, hi) = if y0 < y1 { (y0, y1) } else { (y1, y0) };
            if y < lo || y >= hi {
                continue;
            }

            // Compute x intersection
            let x = x0 as f64 + (y - y0) as f64 * (x1 - x0) as f64 / (y1 - y0) as f64;
            intersections.push(x);
        }

        intersections.sort_by(|a, b| a.partial_cmp(b).unwrap());

        // Fill between pairs (even-odd rule)
        for pair in intersections.chunks(2) {
            if pair.len() == 2 {
                let x_start = pair[0].ceil() as i32;
                let x_end = pair[1].floor() as i32;
                for x in x_start..=x_end {
                    result.push((x, y));
                }
            }
        }
    }

    result
}

/// Build a closed polygon outline by connecting consecutive vertices with Bresenham lines.
/// Automatically closes the polygon (last vertex -> first vertex).
pub fn polygon_outline(vertices: &[(i32, i32)]) -> Vec<(i32, i32)> {
    if vertices.is_empty() {
        return Vec::new();
    }
    if vertices.len() == 1 {
        return vec![vertices[0]];
    }

    let mut result = Vec::new();
    let n = vertices.len();
    for i in 0..n {
        let (x0, y0) = vertices[i];
        let (x1, y1) = vertices[(i + 1) % n];
        let line = crate::bresenham_line(x0, y0, x1, y1);
        for (j, pt) in line.into_iter().enumerate() {
            // Skip first point of subsequent segments to avoid duplicates
            if j == 0 && !result.is_empty() {
                continue;
            }
            result.push(pt);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triangle_fill() {
        // Right triangle: (0,0), (4,0), (0,4)
        let verts = vec![(0, 0), (4, 0), (0, 4)];
        let filled = polygon_fill(&verts);
        assert!(!filled.is_empty());
        // All fill points should be within the bounding box
        for &(x, y) in &filled {
            assert!(x >= 0 && x <= 4 && y >= 0 && y <= 4);
        }
    }

    #[test]
    fn square_fill() {
        let verts = vec![(0, 0), (3, 0), (3, 3), (0, 3)];
        let filled = polygon_fill(&verts);
        // Should fill most of the 4x4 area
        assert!(filled.len() >= 9); // at least 3x3 interior
    }

    #[test]
    fn polygon_outline_closes() {
        let verts = vec![(0, 0), (4, 0), (4, 4), (0, 4)];
        let outline = polygon_outline(&verts);
        // Should have pixels on all 4 edges
        assert!(!outline.is_empty());
        // Check that outline contains points on each edge
        assert!(outline.contains(&(2, 0))); // top edge
        assert!(outline.contains(&(4, 2))); // right edge
        assert!(outline.contains(&(2, 4))); // bottom edge
        assert!(outline.contains(&(0, 2))); // left edge
    }

    #[test]
    fn degenerate_less_than_3() {
        assert!(polygon_fill(&[]).is_empty());
        assert!(polygon_fill(&[(0, 0)]).is_empty());
        assert!(polygon_fill(&[(0, 0), (1, 1)]).is_empty());
    }

    #[test]
    fn single_point_outline() {
        let outline = polygon_outline(&[(5, 5)]);
        assert_eq!(outline, vec![(5, 5)]);
    }

    #[test]
    fn polygon_outline_empty() {
        let outline = polygon_outline(&[]);
        assert!(outline.is_empty());
    }

    #[test]
    fn self_intersecting_polygon() {
        // Figure-8 / bowtie shape
        let verts = vec![(0, 0), (4, 4), (4, 0), (0, 4)];
        let filled = polygon_fill(&verts);
        // Should produce some filled pixels without panicking
        // The even-odd rule creates two separate triangular regions
        assert!(!filled.is_empty());
    }
}
