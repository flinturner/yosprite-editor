/// Draw a line from (x0, y0) to (x1, y1) using Bresenham's algorithm.
/// Returns a list of (x, y) integer pixel coordinates along the line.
pub fn bresenham_line(x0: i32, y0: i32, x1: i32, y1: i32) -> Vec<(i32, i32)> {
    let mut points = Vec::new();

    let dx = (x1 - x0).abs();
    let dy = -(y1 - y0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut err = dx + dy;

    let mut x = x0;
    let mut y = y0;

    loop {
        points.push((x, y));

        if x == x1 && y == y1 {
            break;
        }

        let e2 = 2 * err;

        if e2 >= dy {
            if x == x1 {
                break;
            }
            err += dy;
            x += sx;
        }

        if e2 <= dx {
            if y == y1 {
                break;
            }
            err += dx;
            y += sy;
        }
    }

    points
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn horizontal_line() {
        let pts = bresenham_line(0, 0, 5, 0);
        assert_eq!(pts, vec![(0, 0), (1, 0), (2, 0), (3, 0), (4, 0), (5, 0)]);
    }

    #[test]
    fn vertical_line() {
        let pts = bresenham_line(0, 0, 0, 3);
        assert_eq!(pts, vec![(0, 0), (0, 1), (0, 2), (0, 3)]);
    }

    #[test]
    fn diagonal_line() {
        let pts = bresenham_line(0, 0, 3, 3);
        assert_eq!(pts, vec![(0, 0), (1, 1), (2, 2), (3, 3)]);
    }

    #[test]
    fn single_point() {
        let pts = bresenham_line(5, 5, 5, 5);
        assert_eq!(pts, vec![(5, 5)]);
    }

    #[test]
    fn reverse_direction() {
        let pts = bresenham_line(3, 0, 0, 0);
        assert_eq!(pts, vec![(3, 0), (2, 0), (1, 0), (0, 0)]);
    }
}
