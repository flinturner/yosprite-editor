/// Magic wand selection algorithm - selects all connected pixels with the same color.
/// Returns all (x, y) coordinates of connected pixels matching the color at (start_x, start_y).
///
/// `get_pixel` returns the color at (x, y) as a 4-byte RGBA value.
/// `width` and `height` define the image bounds.
/// `tolerance` (0-255) allows selecting similar colors.
/// `four_connected` — true: only up/down/left/right neighbors; false: all 8 neighbors (diagonals too).
/// `grid_size` — if Some((gw, gh)), grid lines act as walls (pixels cannot cross grid boundaries).
pub fn magic_wand_select(
    start_x: i32,
    start_y: i32,
    width: u32,
    height: u32,
    tolerance: u8,
    four_connected: bool,
    grid_size: Option<(u32, u32)>,
    get_pixel: impl Fn(u32, u32) -> [u8; 4],
) -> Vec<(i32, i32)> {
    let w = width as i32;
    let h = height as i32;

    if start_x < 0 || start_y < 0 || start_x >= w || start_y >= h {
        return Vec::new();
    }

    let target_color = get_pixel(start_x as u32, start_y as u32);
    let tol = tolerance as i32;

    let colors_match = |a: [u8; 4], b: [u8; 4]| -> bool {
        ((a[0] as i32 - b[0] as i32).abs() <= tol)
            && ((a[1] as i32 - b[1] as i32).abs() <= tol)
            && ((a[2] as i32 - b[2] as i32).abs() <= tol)
            && ((a[3] as i32 - b[3] as i32).abs() <= tol)
    };

    let mut result = Vec::new();
    let mut visited = vec![false; (width as usize) * (height as usize)];
    let mut stack: Vec<(i32, i32)> = vec![(start_x, start_y)];

    while let Some((x, y)) = stack.pop() {
        if x < 0 || y < 0 || x >= w || y >= h {
            continue;
        }

        let idx = (y as usize) * (width as usize) + (x as usize);
        if visited[idx] {
            continue;
        }

        let px = get_pixel(x as u32, y as u32);
        if !colors_match(px, target_color) {
            continue;
        }

        visited[idx] = true;

        // Scan left (stop at grid boundary if grid is active)
        let mut lx = x;
        while lx > 0 {
            // Grid wall check: don't cross a vertical grid line
            if let Some((gw, _)) = grid_size {
                if gw > 0 && (lx as u32) % gw == 0 { break; }
            }
            let nidx = (y as usize) * (width as usize) + (lx as usize - 1);
            if visited[nidx] {
                break;
            }
            let px = get_pixel((lx - 1) as u32, y as u32);
            if !colors_match(px, target_color) {
                break;
            }
            lx -= 1;
            visited[nidx] = true;
        }

        // Scan right (stop at grid boundary if grid is active)
        let mut rx = x;
        while rx < w - 1 {
            // Grid wall check: don't cross a vertical grid line
            if let Some((gw, _)) = grid_size {
                if gw > 0 && ((rx + 1) as u32) % gw == 0 { break; }
            }
            let nidx = (y as usize) * (width as usize) + (rx as usize + 1);
            if visited[nidx] {
                break;
            }
            let px = get_pixel((rx + 1) as u32, y as u32);
            if !colors_match(px, target_color) {
                break;
            }
            rx += 1;
            visited[nidx] = true;
        }

        // Add all pixels in this scanline
        for fx in lx..=rx {
            result.push((fx, y));
        }

        // Push rows above and below.
        // 4-connected: push exact scanline range (lx..=rx) — only flat-edge neighbors.
        // 8-connected: push expanded range (lx-1..=rx+1) — includes diagonal neighbors.
        let mut push_lx = if four_connected { lx } else { (lx - 1).max(0) };
        let mut push_rx = if four_connected { rx } else { (rx + 1).min(w - 1) };
        // Clamp push range to current grid cell so we don't leak across grid boundaries
        if let Some((gw, _)) = grid_size {
            if gw > 0 {
                let cell_left = (lx as u32 / gw * gw) as i32;
                let cell_right = (cell_left as u32 + gw - 1).min(width - 1) as i32;
                push_lx = push_lx.max(cell_left);
                push_rx = push_rx.min(cell_right);
            }
        }
        for fx in push_lx..=push_rx {
            if y > 0 {
                // Grid wall check: don't cross a horizontal grid line
                let blocked = if let Some((_, gh)) = grid_size {
                    gh > 0 && (y as u32) % gh == 0
                } else { false };
                if !blocked {
                    let nidx = ((y - 1) as usize) * (width as usize) + (fx as usize);
                    if !visited[nidx] {
                        stack.push((fx, y - 1));
                    }
                }
            }
            if y < h - 1 {
                // Grid wall check: don't cross a horizontal grid line
                let blocked = if let Some((_, gh)) = grid_size {
                    gh > 0 && ((y + 1) as u32) % gh == 0
                } else { false };
                if !blocked {
                    let nidx = ((y + 1) as usize) * (width as usize) + (fx as usize);
                    if !visited[nidx] {
                        stack.push((fx, y + 1));
                    }
                }
            }
        }
    }

    result
}

/// Scanline flood fill algorithm with tolerance support.
/// Returns all (x, y) coordinates of connected pixels matching the color at
/// (start_x, start_y) within `tolerance`, starting from (start_x, start_y).
///
/// `get_pixel` returns the color at (x, y) as a 4-byte RGBA value.
/// `width` and `height` define the image bounds.
/// `tolerance` (0-255) allows filling similar colors.
/// `four_connected` — true: only up/down/left/right neighbors; false: all 8 neighbors (diagonals too).
/// `grid_size` — if Some((gw, gh)), grid lines act as walls (pixels cannot cross grid boundaries).
pub fn flood_fill(
    start_x: i32,
    start_y: i32,
    width: u32,
    height: u32,
    target_color: [u8; 4],
    tolerance: u8,
    four_connected: bool,
    grid_size: Option<(u32, u32)>,
    get_pixel: impl Fn(u32, u32) -> [u8; 4],
) -> Vec<(i32, i32)> {
    let w = width as i32;
    let h = height as i32;

    if start_x < 0 || start_y < 0 || start_x >= w || start_y >= h {
        return Vec::new();
    }

    let start_color = get_pixel(start_x as u32, start_y as u32);
    let tol = tolerance as i32;

    let colors_match = |a: [u8; 4], b: [u8; 4]| -> bool {
        ((a[0] as i32 - b[0] as i32).abs() <= tol)
            && ((a[1] as i32 - b[1] as i32).abs() <= tol)
            && ((a[2] as i32 - b[2] as i32).abs() <= tol)
            && ((a[3] as i32 - b[3] as i32).abs() <= tol)
    };

    // Already the target color (within tolerance) — nothing to fill
    if colors_match(start_color, target_color) {
        return Vec::new();
    }

    let mut result = Vec::new();
    let mut visited = vec![false; (width as usize) * (height as usize)];
    let mut stack: Vec<(i32, i32)> = vec![(start_x, start_y)];

    while let Some((x, y)) = stack.pop() {
        if x < 0 || y < 0 || x >= w || y >= h {
            continue;
        }

        let idx = (y as usize) * (width as usize) + (x as usize);
        if visited[idx] {
            continue;
        }

        let px = get_pixel(x as u32, y as u32);
        if !colors_match(px, start_color) {
            continue;
        }

        visited[idx] = true;

        // Scan left (stop at grid boundary if grid is active)
        let mut lx = x;
        while lx > 0 {
            if let Some((gw, _)) = grid_size {
                if gw > 0 && (lx as u32) % gw == 0 { break; }
            }
            let nidx = (y as usize) * (width as usize) + (lx as usize - 1);
            if visited[nidx] {
                break;
            }
            let px = get_pixel((lx - 1) as u32, y as u32);
            if !colors_match(px, start_color) {
                break;
            }
            lx -= 1;
            visited[nidx] = true;
        }

        // Scan right (stop at grid boundary if grid is active)
        let mut rx = x;
        while rx < w - 1 {
            if let Some((gw, _)) = grid_size {
                if gw > 0 && ((rx + 1) as u32) % gw == 0 { break; }
            }
            let nidx = (y as usize) * (width as usize) + (rx as usize + 1);
            if visited[nidx] {
                break;
            }
            let px = get_pixel((rx + 1) as u32, y as u32);
            if !colors_match(px, start_color) {
                break;
            }
            rx += 1;
            visited[nidx] = true;
        }

        // Add all pixels in this scanline
        for fx in lx..=rx {
            result.push((fx, y));
        }

        // Push rows above and below.
        // 4-connected: exact scanline range. 8-connected: expanded by 1 on each side.
        let mut push_lx = if four_connected { lx } else { (lx - 1).max(0) };
        let mut push_rx = if four_connected { rx } else { (rx + 1).min(w - 1) };
        // Clamp push range to current grid cell
        if let Some((gw, _)) = grid_size {
            if gw > 0 {
                let cell_left = (lx as u32 / gw * gw) as i32;
                let cell_right = (cell_left as u32 + gw - 1).min(width - 1) as i32;
                push_lx = push_lx.max(cell_left);
                push_rx = push_rx.min(cell_right);
            }
        }
        for fx in push_lx..=push_rx {
            if y > 0 {
                let blocked = if let Some((_, gh)) = grid_size {
                    gh > 0 && (y as u32) % gh == 0
                } else { false };
                if !blocked {
                    let nidx = ((y - 1) as usize) * (width as usize) + (fx as usize);
                    if !visited[nidx] {
                        stack.push((fx, y - 1));
                    }
                }
            }
            if y < h - 1 {
                let blocked = if let Some((_, gh)) = grid_size {
                    gh > 0 && ((y + 1) as u32) % gh == 0
                } else { false };
                if !blocked {
                    let nidx = ((y + 1) as usize) * (width as usize) + (fx as usize);
                    if !visited[nidx] {
                        stack.push((fx, y + 1));
                    }
                }
            }
        }
    }

    result
}

/// Non-contiguous selection: returns ALL pixels in the image whose color matches
/// the color at (start_x, start_y) within `tolerance`, regardless of connectivity.
pub fn select_all_matching(
    start_x: i32,
    start_y: i32,
    width: u32,
    height: u32,
    tolerance: u8,
    get_pixel: impl Fn(u32, u32) -> [u8; 4],
) -> Vec<(i32, i32)> {
    let w = width as i32;
    let h = height as i32;

    if start_x < 0 || start_y < 0 || start_x >= w || start_y >= h {
        return Vec::new();
    }

    let target_color = get_pixel(start_x as u32, start_y as u32);
    let tol = tolerance as i32;

    let colors_match = |a: [u8; 4]| -> bool {
        ((a[0] as i32 - target_color[0] as i32).abs() <= tol)
            && ((a[1] as i32 - target_color[1] as i32).abs() <= tol)
            && ((a[2] as i32 - target_color[2] as i32).abs() <= tol)
            && ((a[3] as i32 - target_color[3] as i32).abs() <= tol)
    };

    let mut result = Vec::new();
    for y in 0..height {
        for x in 0..width {
            if colors_match(get_pixel(x, y)) {
                result.push((x as i32, y as i32));
            }
        }
    }
    result
}

/// Non-contiguous fill: returns ALL pixels whose color matches the color at
/// (start_x, start_y) within `tolerance`. Skips if start pixel already matches
/// target_color (within tolerance).
pub fn fill_all_matching(
    start_x: i32,
    start_y: i32,
    width: u32,
    height: u32,
    target_color: [u8; 4],
    tolerance: u8,
    get_pixel: impl Fn(u32, u32) -> [u8; 4],
) -> Vec<(i32, i32)> {
    let w = width as i32;
    let h = height as i32;

    if start_x < 0 || start_y < 0 || start_x >= w || start_y >= h {
        return Vec::new();
    }

    let start_color = get_pixel(start_x as u32, start_y as u32);
    let tol = tolerance as i32;

    let colors_match = |a: [u8; 4], b: [u8; 4]| -> bool {
        ((a[0] as i32 - b[0] as i32).abs() <= tol)
            && ((a[1] as i32 - b[1] as i32).abs() <= tol)
            && ((a[2] as i32 - b[2] as i32).abs() <= tol)
            && ((a[3] as i32 - b[3] as i32).abs() <= tol)
    };

    // Already the target color — nothing to fill
    if colors_match(start_color, target_color) {
        return Vec::new();
    }

    let mut result = Vec::new();
    for y in 0..height {
        for x in 0..width {
            if colors_match(get_pixel(x, y), start_color) {
                result.push((x as i32, y as i32));
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_single_color_region() {
        // 4x4 image, all black except a 2x2 white square in top-left
        let mut pixels = vec![[0u8, 0, 0, 255]; 16];
        pixels[0] = [255, 255, 255, 255];
        pixels[1] = [255, 255, 255, 255];
        pixels[4] = [255, 255, 255, 255];
        pixels[5] = [255, 255, 255, 255];

        let filled = flood_fill(0, 0, 4, 4, [128, 128, 128, 255], 0, false, None, |x, y| {
            pixels[(y * 4 + x) as usize]
        });

        assert_eq!(filled.len(), 4); // Should fill the 2x2 white region
    }

    #[test]
    fn fill_already_target_color() {
        let pixels = vec![[255u8, 0, 0, 255]; 4];
        let filled = flood_fill(0, 0, 2, 2, [255, 0, 0, 255], 0, false, None, |x, y| {
            pixels[(y * 2 + x) as usize]
        });
        assert!(filled.is_empty());
    }

    #[test]
    fn fill_with_tolerance() {
        // 2x2: top-left is (100,0,0), top-right is (110,0,0), bottom are black
        let pixels = [
            [100u8, 0, 0, 255], [110, 0, 0, 255],
            [0, 0, 0, 255],     [0, 0, 0, 255],
        ];
        // Tolerance 0: only exact match
        let filled_0 = flood_fill(0, 0, 2, 2, [200, 0, 0, 255], 0, false, None, |x, y| {
            pixels[(y * 2 + x) as usize]
        });
        assert_eq!(filled_0.len(), 1);

        // Tolerance 15: both reds match
        let filled_15 = flood_fill(0, 0, 2, 2, [200, 0, 0, 255], 15, false, None, |x, y| {
            pixels[(y * 2 + x) as usize]
        });
        assert_eq!(filled_15.len(), 2);
    }

    #[test]
    fn select_all_matching_finds_disconnected() {
        // 4x4: red pixels at corners, black elsewhere
        let mut pixels = vec![[0u8, 0, 0, 255]; 16];
        pixels[0] = [255, 0, 0, 255];   // (0,0)
        pixels[3] = [255, 0, 0, 255];   // (3,0)
        pixels[12] = [255, 0, 0, 255];  // (0,3)
        pixels[15] = [255, 0, 0, 255];  // (3,3)

        let selected = select_all_matching(0, 0, 4, 4, 0, |x, y| {
            pixels[(y * 4 + x) as usize]
        });
        assert_eq!(selected.len(), 4); // All 4 red corners
    }

    #[test]
    fn fill_all_matching_finds_disconnected() {
        let mut pixels = vec![[0u8, 0, 0, 255]; 16];
        pixels[0] = [255, 0, 0, 255];
        pixels[3] = [255, 0, 0, 255];
        pixels[12] = [255, 0, 0, 255];
        pixels[15] = [255, 0, 0, 255];

        let filled = fill_all_matching(0, 0, 4, 4, [0, 255, 0, 255], 0, |x, y| {
            pixels[(y * 4 + x) as usize]
        });
        assert_eq!(filled.len(), 4);
    }

    #[test]
    fn fill_all_matching_skips_if_already_target() {
        let pixels = vec![[255u8, 0, 0, 255]; 4];
        let filled = fill_all_matching(0, 0, 2, 2, [255, 0, 0, 255], 0, |x, y| {
            pixels[(y * 2 + x) as usize]
        });
        assert!(filled.is_empty());
    }

    #[test]
    fn magic_wand_with_tolerance() {
        // 3x1: pixels are (100,0,0), (105,0,0), (200,0,0)
        let pixels = [
            [100u8, 0, 0, 255], [105, 0, 0, 255], [200, 0, 0, 255],
        ];
        // Tolerance 0: only exact
        let sel_0 = magic_wand_select(0, 0, 3, 1, 0, false, None, |x, y| {
            pixels[(y * 3 + x) as usize]
        });
        assert_eq!(sel_0.len(), 1);

        // Tolerance 10: first two match
        let sel_10 = magic_wand_select(0, 0, 3, 1, 10, false, None, |x, y| {
            pixels[(y * 3 + x) as usize]
        });
        assert_eq!(sel_10.len(), 2);
    }

    #[test]
    fn connectivity_checkerboard() {
        // 4x4 checkerboard: B W B W / W B W B / B W B W / W B W B
        let b = [0u8, 0, 0, 255];
        let w = [255u8, 255, 255, 255];
        let pixels = [
            b, w, b, w,
            w, b, w, b,
            b, w, b, w,
            w, b, w, b,
        ];
        let get = |x: u32, y: u32| -> [u8; 4] { pixels[(y * 4 + x) as usize] };

        // 4-connected: black at (0,0) only selects that single square
        let sel_4 = magic_wand_select(0, 0, 4, 4, 0, true, None, get);
        assert_eq!(sel_4.len(), 1);

        // 8-connected: black at (0,0) selects ALL 8 black squares (diagonal connectivity)
        let sel_8 = magic_wand_select(0, 0, 4, 4, 0, false, None, get);
        assert_eq!(sel_8.len(), 8);
    }

    #[test]
    fn stop_at_grid() {
        // 8x4 image, all same color — grid 4x4 should confine fill to one cell
        let r = [255u8, 0, 0, 255];
        let pixels = vec![r; 32]; // 8x4 all red
        let get = |x: u32, y: u32| -> [u8; 4] { pixels[(y * 8 + x) as usize] };

        // Without grid: selects entire image
        let sel_no_grid = magic_wand_select(1, 1, 8, 4, 0, false, None, get);
        assert_eq!(sel_no_grid.len(), 32);

        // With 4x4 grid: click at (1,1) stays in top-left cell (0..3, 0..3)
        let sel_grid = magic_wand_select(1, 1, 8, 4, 0, false, Some((4, 4)), get);
        assert_eq!(sel_grid.len(), 16); // 4x4 cell
        for (px, py) in &sel_grid {
            assert!(*px >= 0 && *px < 4 && *py >= 0 && *py < 4,
                "pixel ({},{}) outside grid cell", px, py);
        }
    }
}
