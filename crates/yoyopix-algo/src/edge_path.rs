use std::collections::BinaryHeap;
use std::cmp::Ordering;

/// Find the minimum-cost pixel path between `start` and `end` that follows
/// high-contrast edges.
///
/// Uses Dijkstra's algorithm on a pixel graph where the cost to move to a
/// neighbor pixel is `1.0 - gradient[neighbor]` (high gradient = low cost =
/// path prefers edges).
///
/// `search_radius` expands the bounding box around start/end to allow the
/// path to curve around obstacles.
///
/// Returns an ordered list of `(x, y)` pixel coordinates from `start` to `end`.
/// Falls back to a Bresenham straight line if no path is found.
pub fn edge_snap_path(
    start: (i32, i32),
    end: (i32, i32),
    width: u32,
    height: u32,
    gradient: &[f32],
    search_radius: u32,
) -> Vec<(i32, i32)> {
    let w = width as i32;
    let h = height as i32;
    if w <= 0 || h <= 0 { return Vec::new(); }
    let rad = search_radius as i32;

    // Clamp start/end to canvas bounds to prevent huge allocations
    let start = (start.0.max(0).min(w - 1), start.1.max(0).min(h - 1));
    let end = (end.0.max(0).min(w - 1), end.1.max(0).min(h - 1));

    if start == end {
        return vec![start];
    }

    // Compute search bounding box
    let min_x = (start.0.min(end.0) - rad).max(0);
    let min_y = (start.1.min(end.1) - rad).max(0);
    let max_x = (start.0.max(end.0) + rad).min(w - 1);
    let max_y = (start.1.max(end.1) + rad).min(h - 1);

    let box_w = (max_x - min_x + 1) as usize;
    let box_h = (max_y - min_y + 1) as usize;

    if box_w == 0 || box_h == 0 {
        return crate::bresenham_line(start.0, start.1, end.0, end.1);
    }

    // Local coordinate helpers
    let to_local = |x: i32, y: i32| -> Option<usize> {
        let lx = x - min_x;
        let ly = y - min_y;
        if lx >= 0 && ly >= 0 && lx < box_w as i32 && ly < box_h as i32 {
            Some(ly as usize * box_w + lx as usize)
        } else {
            None
        }
    };

    let from_local = |idx: usize| -> (i32, i32) {
        let lx = (idx % box_w) as i32;
        let ly = (idx / box_w) as i32;
        (lx + min_x, ly + min_y)
    };

    let total = box_w * box_h;
    let mut dist = vec![f32::INFINITY; total];
    let mut prev = vec![usize::MAX; total];

    let start_idx = match to_local(start.0, start.1) {
        Some(idx) => idx,
        None => return crate::bresenham_line(start.0, start.1, end.0, end.1),
    };
    let end_idx = match to_local(end.0, end.1) {
        Some(idx) => idx,
        None => return crate::bresenham_line(start.0, start.1, end.0, end.1),
    };

    dist[start_idx] = 0.0;

    let mut heap = BinaryHeap::new();
    heap.push(State { cost: 0, idx: start_idx });

    // 8-connected neighbors (dx, dy, distance_weight)
    let neighbors: [(i32, i32, f32); 8] = [
        (-1, -1, std::f32::consts::SQRT_2),
        ( 0, -1, 1.0),
        ( 1, -1, std::f32::consts::SQRT_2),
        (-1,  0, 1.0),
        ( 1,  0, 1.0),
        (-1,  1, std::f32::consts::SQRT_2),
        ( 0,  1, 1.0),
        ( 1,  1, std::f32::consts::SQRT_2),
    ];

    while let Some(State { cost, idx }) = heap.pop() {
        if idx == end_idx {
            break;
        }

        let current_dist = f32::from_bits(cost);
        if current_dist > dist[idx] {
            continue; // stale entry
        }

        let (cx, cy) = from_local(idx);

        for &(dx, dy, step_dist) in &neighbors {
            let nx = cx + dx;
            let ny = cy + dy;

            if let Some(nidx) = to_local(nx, ny) {
                // Cost: inversely proportional to gradient strength
                let grad_val = if nx >= 0 && ny >= 0 && nx < w && ny < h {
                    gradient[ny as usize * width as usize + nx as usize]
                } else {
                    0.0
                };
                // High gradient → low cost (0.01 to 1.0 range to avoid zero-cost edges)
                let edge_cost = (1.0 - grad_val * 0.99) * step_dist;
                let new_dist = current_dist + edge_cost;

                if new_dist < dist[nidx] {
                    dist[nidx] = new_dist;
                    prev[nidx] = idx;
                    heap.push(State { cost: new_dist.to_bits(), idx: nidx });
                }
            }
        }
    }

    // Reconstruct path
    if dist[end_idx].is_infinite() {
        return crate::bresenham_line(start.0, start.1, end.0, end.1);
    }

    let mut path = Vec::new();
    let mut cur = end_idx;
    while cur != start_idx && cur != usize::MAX {
        path.push(from_local(cur));
        cur = prev[cur];
    }
    path.push(start);
    path.reverse();
    path
}

/// Priority queue entry for Dijkstra — lower cost = higher priority.
#[derive(Clone, Copy)]
struct State {
    cost: u32, // f32 bits stored as u32 for Ord
    idx: usize,
}

impl PartialEq for State {
    fn eq(&self, other: &Self) -> bool {
        self.cost == other.cost
    }
}

impl Eq for State {}

impl PartialOrd for State {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for State {
    fn cmp(&self, other: &Self) -> Ordering {
        // Reverse order: BinaryHeap is a max-heap, we want min
        other.cost.cmp(&self.cost)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn straight_line_on_featureless_image() {
        // All-zero gradient: path should be roughly a straight line
        let gradient = vec![0.0f32; 32 * 32];
        let path = edge_snap_path((2, 16), (29, 16), 32, 32, &gradient, 5);
        assert!(!path.is_empty());
        assert_eq!(path[0], (2, 16));
        assert_eq!(*path.last().unwrap(), (29, 16));
        // All points should be near y=16
        for &(_, y) in &path {
            assert!((y - 16).abs() <= 2, "path deviated too far: y={}", y);
        }
    }

    #[test]
    fn path_follows_clear_edge() {
        // Create a gradient with a strong horizontal edge at y=10
        let w = 32u32;
        let h = 32u32;
        let mut gradient = vec![0.0f32; (w * h) as usize];
        // Strong edge along y=10
        for x in 0..w {
            gradient[10 * w as usize + x as usize] = 1.0;
        }
        let path = edge_snap_path((2, 12), (28, 8), w, h, &gradient, 8);
        assert!(!path.is_empty());
        // The path should pass through the edge at y=10
        let touches_edge = path.iter().any(|&(_, y)| y == 10);
        assert!(touches_edge, "path should follow the strong edge at y=10");
    }

    #[test]
    fn start_equals_end() {
        let gradient = vec![0.0f32; 16 * 16];
        let path = edge_snap_path((5, 5), (5, 5), 16, 16, &gradient, 3);
        assert_eq!(path.len(), 1);
        assert_eq!(path[0], (5, 5));
    }
}
