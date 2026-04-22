/// Draw an axis-aligned ellipse outline within the bounding rectangle.
/// Returns a list of (x, y) pixel coordinates on the outline.
///
/// Uses a midpoint ellipse algorithm that traces 4 quadrants simultaneously,
/// producing an 8-connected outline with no gaps and no stray pixels.
pub fn ellipse_outline(x0: i32, y0: i32, x1: i32, y1: i32) -> Vec<(i32, i32)> {
    let (x0, x1) = if x0 <= x1 { (x0, x1) } else { (x1, x0) };
    let (y0, y1) = if y0 <= y1 { (y0, y1) } else { (y1, y0) };

    if x0 == x1 && y0 == y1 {
        return vec![(x0, y0)];
    }
    if y0 == y1 {
        return (x0..=x1).map(|x| (x, y0)).collect();
    }
    if x0 == x1 {
        return (y0..=y1).map(|y| (x0, y)).collect();
    }

    // Use a set to deduplicate symmetric points
    let mut set = std::collections::HashSet::new();

    // Zingl's Bresenham ellipse — works for any bounding box, even/odd sizes.
    // Reference: Alois Zingl, "A Rasterizing Algorithm for Drawing Curves" (2012)
    let mut xa = x0 as i64;
    let mut ya = y0 as i64;
    let mut xb = x1 as i64;
    let mut yb = y1 as i64;

    let a = (xb - xa).abs();
    let b = (yb - ya).abs();
    let b1 = b & 1; // odd diameter correction

    let mut dx: i64 = 4 * (1 - a) * b * b;
    let mut dy: i64 = 4 * (b1 + 1) * a * a;
    let mut err: i64 = dx + dy + b1 as i64 * a * a;

    if xa > xb {
        xa = xb;
        xb += a;
    }
    if ya > yb {
        ya = yb;
    }
    ya += (b + 1) / 2;
    yb = ya - b1;
    let a_sq8 = 8 * a * a;
    let b_sq8 = 8 * b * b;

    // First region: walk from the widest horizontal span inward
    loop {
        set.insert((xa as i32, ya as i32));
        set.insert((xb as i32, ya as i32));
        set.insert((xa as i32, yb as i32));
        set.insert((xb as i32, yb as i32));

        let e2 = 2 * err;
        if e2 <= dy {
            ya += 1;
            yb -= 1;
            dy += a_sq8;
            err += dy;
        }
        if e2 >= dx || 2 * err > dy {
            xa += 1;
            xb -= 1;
            dx += b_sq8;
            err += dx;
        }
        if xa > xb {
            break;
        }
    }

    // Second region: finish the top/bottom caps where the curve is steep
    while (ya - yb) < b {
        set.insert(((xa - 1) as i32, ya as i32));
        set.insert(((xb + 1) as i32, ya as i32));
        set.insert(((xa - 1) as i32, yb as i32));
        set.insert(((xb + 1) as i32, yb as i32));
        ya += 1;
        yb -= 1;
    }

    set.into_iter().collect()
}

/// Draw a solid filled ellipse within the bounding rectangle.
///
/// Uses the same Bresenham outline as `ellipse_outline` to determine the
/// boundary, then fills each scanline between the leftmost and rightmost
/// outline pixels. This guarantees the fill exactly matches the outline
/// with no gaps or stray pixels.
pub fn ellipse_filled(x0: i32, y0: i32, x1: i32, y1: i32) -> Vec<(i32, i32)> {
    let (x0, x1) = if x0 <= x1 { (x0, x1) } else { (x1, x0) };
    let (y0, y1) = if y0 <= y1 { (y0, y1) } else { (y1, y0) };

    if x0 == x1 && y0 == y1 {
        return vec![(x0, y0)];
    }
    if y0 == y1 {
        return (x0..=x1).map(|x| (x, y0)).collect();
    }
    if x0 == x1 {
        return (y0..=y1).map(|y| (x0, y)).collect();
    }

    // Get outline pixels and find min/max x per scanline
    let outline = ellipse_outline(x0, y0, x1, y1);
    let mut row_bounds: std::collections::HashMap<i32, (i32, i32)> =
        std::collections::HashMap::new();
    for (x, y) in outline {
        let e = row_bounds.entry(y).or_insert((x, x));
        e.0 = e.0.min(x);
        e.1 = e.1.max(x);
    }

    let mut points = Vec::new();
    for y in y0..=y1 {
        if let Some(&(xl, xr)) = row_bounds.get(&y) {
            for x in xl..=xr {
                points.push((x, y));
            }
        }
    }

    points
}

/// Draw a solid filled rectangle.
pub fn rect_filled(x0: i32, y0: i32, x1: i32, y1: i32) -> Vec<(i32, i32)> {
    let left = x0.min(x1);
    let right = x0.max(x1);
    let top = y0.min(y1);
    let bottom = y0.max(y1);

    let mut points = Vec::new();
    for y in top..=bottom {
        for x in left..=right {
            points.push((x, y));
        }
    }
    points
}

/// Draw a rectangle outline.
pub fn rect_outline(x0: i32, y0: i32, x1: i32, y1: i32) -> Vec<(i32, i32)> {
    let left = x0.min(x1);
    let right = x0.max(x1);
    let top = y0.min(y1);
    let bottom = y0.max(y1);

    let mut points = Vec::new();

    // Top and bottom edges
    for x in left..=right {
        points.push((x, top));
        if bottom != top {
            points.push((x, bottom));
        }
    }

    // Left and right edges (excluding corners)
    for y in (top + 1)..bottom {
        points.push((left, y));
        if right != left {
            points.push((right, y));
        }
    }

    points
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_point_ellipse() {
        let pts = ellipse_outline(5, 5, 5, 5);
        assert_eq!(pts, vec![(5, 5)]);
    }

    #[test]
    fn ellipse_outline_no_gaps() {
        // Every row in the bounding box must have at least one pixel.
        let pts = ellipse_outline(0, 0, 20, 20);
        let mut by_y: std::collections::HashMap<i32, Vec<i32>> = std::collections::HashMap::new();
        for (x, y) in &pts {
            by_y.entry(*y).or_default().push(*x);
        }
        for y in 0..=20 {
            let xs = by_y.get(&y).expect(&format!("y={} has no pixels", y));
            assert!(!xs.is_empty(), "y={} is empty", y);
        }
    }

    #[test]
    fn ellipse_outline_8_connected() {
        // Every pixel in the outline must have at least one 8-connected neighbor
        // also in the outline (i.e. no isolated pixels).
        for &(x0, y0, x1, y1) in &[
            (0, 0, 20, 20),
            (0, 0, 30, 15),
            (0, 0, 10, 30),
            (0, 0, 7, 7),
            (0, 0, 3, 3),
            (0, 0, 50, 50),
        ] {
            let pts = ellipse_outline(x0, y0, x1, y1);
            let set: std::collections::HashSet<(i32, i32)> = pts.iter().copied().collect();
            for &(x, y) in &pts {
                let has_neighbor = [
                    (x - 1, y - 1), (x, y - 1), (x + 1, y - 1),
                    (x - 1, y),                  (x + 1, y),
                    (x - 1, y + 1), (x, y + 1), (x + 1, y + 1),
                ].iter().any(|p| set.contains(p));
                assert!(has_neighbor,
                    "Isolated pixel ({},{}) in ellipse({},{},{},{})", x, y, x0, y0, x1, y1);
            }
        }
    }

    #[test]
    fn ellipse_outline_no_duplicates() {
        let pts = ellipse_outline(0, 0, 20, 20);
        let set: std::collections::HashSet<(i32, i32)> = pts.iter().copied().collect();
        assert_eq!(pts.len(), set.len(), "outline contains duplicate points");
    }

    #[test]
    fn ellipse_filled_no_stray_pixels() {
        // Filled ellipse spans must be contiguous — no row should be skipped.
        let pts = ellipse_filled(0, 0, 20, 20);
        let mut by_y: std::collections::HashMap<i32, (i32, i32)> = std::collections::HashMap::new();
        for (x, y) in &pts {
            let e = by_y.entry(*y).or_insert((*x, *x));
            e.0 = e.0.min(*x);
            e.1 = e.1.max(*x);
        }
        // Every y from 0 to 20 should appear
        for y in 0..=20 {
            assert!(by_y.contains_key(&y), "y={} missing from filled ellipse", y);
        }
    }

    #[test]
    fn ellipse_filled_degenerate_no_panic() {
        // Single point
        let pts = ellipse_filled(5, 5, 5, 5);
        assert_eq!(pts, vec![(5, 5)]);
        // Horizontal line (y0 == y1) — was causing divide by zero
        let pts = ellipse_filled(0, 3, 10, 3);
        assert_eq!(pts.len(), 11);
        assert!(pts.iter().all(|&(_, y)| y == 3));
        // Vertical line (x0 == x1)
        let pts = ellipse_filled(3, 0, 3, 10);
        assert_eq!(pts.len(), 11);
        assert!(pts.iter().all(|&(x, _)| x == 3));
        // Reversed coords
        let pts = ellipse_filled(10, 3, 0, 3);
        assert_eq!(pts.len(), 11);
    }

    #[test]
    fn ellipse_filled_matches_outline() {
        // Every outline pixel must be included in the filled ellipse
        for &(x0, y0, x1, y1) in &[
            (0, 0, 5, 5), (0, 0, 6, 6), (0, 0, 7, 7), (0, 0, 8, 8),
            (0, 0, 10, 10), (0, 0, 15, 10), (0, 0, 10, 15),
            (0, 0, 3, 3), (0, 0, 4, 4), (0, 0, 2, 2), (0, 0, 1, 1),
            (0, 0, 30, 20), (0, 0, 50, 50),
        ] {
            let filled: std::collections::HashSet<(i32, i32)> =
                ellipse_filled(x0, y0, x1, y1).into_iter().collect();
            let outline = ellipse_outline(x0, y0, x1, y1);
            for &(x, y) in &outline {
                assert!(filled.contains(&(x, y)),
                    "Outline pixel ({},{}) missing from fill in ellipse({},{},{},{})",
                    x, y, x0, y0, x1, y1);
            }
        }
    }

    #[test]
    fn rect_outline_basic() {
        let pts = rect_outline(0, 0, 3, 3);
        // Should have 12 unique points (perimeter of 4x4 rect)
        let mut sorted = pts.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), 12);
    }

    #[test]
    fn rect_outline_single_point() {
        let pts = rect_outline(2, 2, 2, 2);
        assert_eq!(pts, vec![(2, 2)]);
    }
}
