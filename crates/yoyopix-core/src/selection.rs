//! Selection handling for pixel art operations.
//!
//! Modeled after Aseprite's `Mask` class: the bitmap is only as large as the
//! bounding rect, not the full canvas. Coordinates passed to public methods
//! are always in **canvas space**; the internal bitmap is offset by `bounds`.

/// Integer rectangle in canvas coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectionRect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

impl SelectionRect {
    pub fn new(x: i32, y: i32, w: u32, h: u32) -> Self {
        Self { x, y, w, h }
    }

    /// Compute the union of two rects (smallest rect containing both).
    pub fn union(&self, other: &SelectionRect) -> SelectionRect {
        let x0 = self.x.min(other.x);
        let y0 = self.y.min(other.y);
        let x1 = (self.x + self.w as i32).max(other.x + other.w as i32);
        let y1 = (self.y + self.h as i32).max(other.y + other.h as i32);
        SelectionRect { x: x0, y: y0, w: (x1 - x0) as u32, h: (y1 - y0) as u32 }
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y
            && x < self.x + self.w as i32
            && y < self.y + self.h as i32
    }
}

/// A selection mask stored as a bounded bitmap (1 bit per pixel).
///
/// The bitmap covers only the `bounds` rectangle, not the full canvas.
/// A 10×10 selection on a 4096×4096 canvas allocates ~13 bytes, not 2MB.
///
/// Freeze/unfreeze controls when `shrink()` runs: during batch operations
/// the selection stays frozen to avoid repeated scans.
#[derive(Clone, Debug)]
pub struct Selection {
    /// Bounding rect of the bitmap in canvas coordinates.
    bounds: SelectionRect,
    /// Bitmap data - each byte stores 8 pixels (MSB first).
    /// Sized to `bounds.w × bounds.h` bits.
    data: Vec<u8>,
    /// Freeze counter - when > 0, skip shrink() calls.
    freeze_count: u32,
}

impl Selection {
    /// Create a new empty selection covering the given canvas area.
    /// For backward compat: `new(sprite_w, sprite_h)` allocates full canvas.
    pub fn new(width: u32, height: u32) -> Self {
        Self::new_bounded(SelectionRect::new(0, 0, width, height))
    }

    /// Create an empty selection with a specific bounding rect.
    pub fn new_bounded(bounds: SelectionRect) -> Self {
        let total_bits = (bounds.w as usize) * (bounds.h as usize);
        let bytes_needed = (total_bits + 7) / 8;
        Self {
            bounds,
            data: vec![0u8; bytes_needed],
            freeze_count: 0,
        }
    }

    /// The bounding rect of the allocated bitmap (canvas coordinates).
    pub fn allocated_bounds(&self) -> SelectionRect {
        self.bounds
    }

    /// Width of the allocated bitmap.
    pub fn width(&self) -> u32 {
        self.bounds.w
    }

    /// Height of the allocated bitmap.
    pub fn height(&self) -> u32 {
        self.bounds.h
    }

    // -- Bitmap access (canvas coordinates) --

    /// Map canvas (x, y) to local bitmap index. Returns None if outside bounds.
    #[inline]
    fn local_index(&self, x: u32, y: u32) -> Option<(usize, u8)> {
        let lx = x as i32 - self.bounds.x;
        let ly = y as i32 - self.bounds.y;
        if lx < 0 || ly < 0 || lx >= self.bounds.w as i32 || ly >= self.bounds.h as i32 {
            return None;
        }
        let bit_index = (ly as usize) * (self.bounds.w as usize) + (lx as usize);
        let byte_index = bit_index / 8;
        let bit_offset = 7 - (bit_index % 8); // MSB first
        if byte_index < self.data.len() {
            Some((byte_index, bit_offset as u8))
        } else {
            None
        }
    }

    /// Check if a pixel is selected (canvas coordinates).
    pub fn is_selected(&self, x: u32, y: u32) -> bool {
        match self.local_index(x, y) {
            Some((byte_idx, bit_off)) => (self.data[byte_idx] >> bit_off) & 1 == 1,
            None => false,
        }
    }

    /// Set a pixel as selected or unselected (canvas coordinates).
    pub fn set(&mut self, x: u32, y: u32, selected: bool) {
        match self.local_index(x, y) {
            Some((byte_idx, bit_off)) => {
                if selected {
                    self.data[byte_idx] |= 1 << bit_off;
                } else {
                    self.data[byte_idx] &= !(1 << bit_off);
                }
            }
            None => {}
        }
    }

    // -- Bulk operations --

    /// Select all pixels within the bounds.
    pub fn select_all(&mut self) {
        for byte in &mut self.data {
            *byte = 0xFF;
        }
    }

    /// Deselect all pixels.
    pub fn deselect_all(&mut self) {
        for byte in &mut self.data {
            *byte = 0;
        }
    }

    /// Invert the selection within the bounds.
    pub fn invert(&mut self) {
        for byte in &mut self.data {
            *byte = !*byte;
        }
    }

    /// Check if the selection is empty (nothing selected).
    pub fn is_empty(&self) -> bool {
        self.data.iter().all(|&b| b == 0)
    }

    /// Size of internal data in bytes (for undo memory tracking).
    pub fn data_len(&self) -> usize {
        self.data.len()
    }

    /// Check if everything within bounds is selected.
    pub fn is_all_selected(&self) -> bool {
        let total_bits = (self.bounds.w as usize) * (self.bounds.h as usize);
        let full_bytes = total_bits / 8;
        let remaining_bits = total_bits % 8;

        for i in 0..full_bytes {
            if self.data[i] != 0xFF {
                return false;
            }
        }

        if remaining_bits > 0 && full_bytes < self.data.len() {
            let mask = 0xFF << (8 - remaining_bits);
            if self.data[full_bytes] & mask != mask {
                return false;
            }
        }

        true
    }

    // -- Selection shapes (canvas coordinates) --

    /// Select a rectangular region (canvas coordinates, inclusive).
    pub fn select_rect(&mut self, x1: i32, y1: i32, x2: i32, y2: i32) {
        let left = x1.min(x2).max(self.bounds.x) as u32;
        let right = (x1.max(x2) + 1).min(self.bounds.x + self.bounds.w as i32) as u32;
        let top = y1.min(y2).max(self.bounds.y) as u32;
        let bottom = (y1.max(y2) + 1).min(self.bounds.y + self.bounds.h as i32) as u32;

        for y in top..bottom {
            for x in left..right {
                self.set(x, y, true);
            }
        }
    }

    /// Select an elliptical region (canvas coordinates).
    pub fn select_ellipse(&mut self, x1: i32, y1: i32, x2: i32, y2: i32) {
        let outline = yoyopix_algo::ellipse_outline(x1, y1, x2, y2);
        if outline.is_empty() {
            return;
        }

        let min_y = outline.iter().map(|&(_, y)| y).min().unwrap();
        let max_y = outline.iter().map(|&(_, y)| y).max().unwrap();
        let row_count = (max_y - min_y + 1) as usize;
        let mut spans: Vec<(i32, i32)> = vec![(i32::MAX, i32::MIN); row_count];

        for &(x, y) in &outline {
            let idx = (y - min_y) as usize;
            spans[idx].0 = spans[idx].0.min(x);
            spans[idx].1 = spans[idx].1.max(x);
        }

        for (i, &(span_min, span_max)) in spans.iter().enumerate() {
            if span_min > span_max { continue; }
            let y = min_y + i as i32;
            if y < self.bounds.y || y >= self.bounds.y + self.bounds.h as i32 { continue; }
            let yu = y as u32;
            for x in span_min..=span_max {
                if x >= self.bounds.x && x < self.bounds.x + self.bounds.w as i32 {
                    self.set(x as u32, yu, true);
                }
            }
        }
    }

    // -- Bounds --

    /// Get the tight bounding box of selected pixels (canvas coordinates).
    /// Returns (min_x, min_y, max_x, max_y) or None if empty.
    /// Scans only within the allocated bounds region.
    pub fn bounds(&self) -> Option<(u32, u32, u32, u32)> {
        let bx = self.bounds.x as u32;
        let by = self.bounds.y as u32;
        let mut min_x = bx + self.bounds.w;
        let mut min_y = by + self.bounds.h;
        let mut max_x = bx;
        let mut max_y = by;

        for ly in 0..self.bounds.h {
            for lx in 0..self.bounds.w {
                let bit_index = (ly as usize) * (self.bounds.w as usize) + (lx as usize);
                let byte_index = bit_index / 8;
                let bit_offset = 7 - (bit_index % 8);
                if byte_index < self.data.len() && (self.data[byte_index] >> bit_offset) & 1 == 1 {
                    let cx = bx + lx;
                    let cy = by + ly;
                    min_x = min_x.min(cx);
                    min_y = min_y.min(cy);
                    max_x = max_x.max(cx);
                    max_y = max_y.max(cy);
                }
            }
        }

        if min_x > max_x {
            None
        } else {
            Some((min_x, min_y, max_x, max_y))
        }
    }

    // -- Freeze / Unfreeze / Shrink (Aseprite pattern) --

    /// Freeze the selection: prevents `shrink()` from running.
    /// Call before a batch of operations (add/subtract/etc).
    pub fn freeze(&mut self) {
        self.freeze_count += 1;
    }

    /// Unfreeze the selection. When fully unfrozen, auto-shrinks.
    pub fn unfreeze(&mut self) {
        if self.freeze_count > 0 {
            self.freeze_count -= 1;
            if self.freeze_count == 0 {
                self.shrink();
            }
        }
    }

    /// Tighten bounds to the smallest rect containing all selected pixels.
    /// Reallocates the bitmap to the new (smaller) size.
    pub fn shrink(&mut self) {
        if self.freeze_count > 0 { return; }

        match self.bounds() {
            None => {
                // Empty selection: shrink to 0×0
                self.bounds = SelectionRect::new(self.bounds.x, self.bounds.y, 0, 0);
                self.data.clear();
            }
            Some((min_x, min_y, max_x, max_y)) => {
                let new_w = max_x - min_x + 1;
                let new_h = max_y - min_y + 1;
                let new_bounds = SelectionRect::new(min_x as i32, min_y as i32, new_w, new_h);

                if new_bounds == self.bounds {
                    return; // Already tight
                }

                // Copy bits to new smaller bitmap
                let new_total = (new_w as usize) * (new_h as usize);
                let new_bytes = (new_total + 7) / 8;
                let mut new_data = vec![0u8; new_bytes];

                for ly in 0..new_h {
                    for lx in 0..new_w {
                        let cx = min_x + lx;
                        let cy = min_y + ly;
                        if self.is_selected(cx, cy) {
                            let bit_index = (ly as usize) * (new_w as usize) + (lx as usize);
                            let byte_index = bit_index / 8;
                            let bit_offset = 7 - (bit_index % 8);
                            new_data[byte_index] |= 1 << bit_offset;
                        }
                    }
                }

                self.bounds = new_bounds;
                self.data = new_data;
            }
        }
    }

    /// Expand the allocated bounds to include `new_bounds` (union).
    /// Existing bits are preserved in the larger bitmap.
    pub fn reserve(&mut self, new_bounds: SelectionRect) {
        if new_bounds.w == 0 || new_bounds.h == 0 { return; }

        let combined = self.bounds.union(&new_bounds);
        if combined == self.bounds {
            return; // Already covers the requested area
        }

        let new_total = (combined.w as usize) * (combined.h as usize);
        let new_bytes = (new_total + 7) / 8;
        let mut new_data = vec![0u8; new_bytes];

        // Copy existing bits into the expanded bitmap
        for ly in 0..self.bounds.h {
            for lx in 0..self.bounds.w {
                let bit_index = (ly as usize) * (self.bounds.w as usize) + (lx as usize);
                let byte_index = bit_index / 8;
                let bit_offset = 7 - (bit_index % 8);
                if byte_index < self.data.len() && (self.data[byte_index] >> bit_offset) & 1 == 1 {
                    // Map to new bitmap coordinates
                    let nx = (self.bounds.x + lx as i32 - combined.x) as usize;
                    let ny = (self.bounds.y + ly as i32 - combined.y) as usize;
                    let new_bit = ny * (combined.w as usize) + nx;
                    let new_byte = new_bit / 8;
                    let new_off = 7 - (new_bit % 8);
                    new_data[new_byte] |= 1 << new_off;
                }
            }
        }

        self.bounds = combined;
        self.data = new_data;
    }

    // -- Set operations (handle different bounds) --

    /// Combine `other` into `self` using bitwise OR (union).
    /// Handles selections with different bounds by expanding if needed.
    pub fn union_with(&mut self, other: &Selection) {
        if other.is_empty() { return; }
        // Expand our bounds to cover both
        self.reserve(other.bounds);
        // OR the bits from other
        for ly in 0..other.bounds.h {
            for lx in 0..other.bounds.w {
                let bit_index = (ly as usize) * (other.bounds.w as usize) + (lx as usize);
                let byte_index = bit_index / 8;
                let bit_offset = 7 - (bit_index % 8);
                if byte_index < other.data.len() && (other.data[byte_index] >> bit_offset) & 1 == 1 {
                    let cx = (other.bounds.x + lx as i32) as u32;
                    let cy = (other.bounds.y + ly as i32) as u32;
                    self.set(cx, cy, true);
                }
            }
        }
    }

    /// Remove `other` from `self` using AND-NOT (difference).
    pub fn subtract(&mut self, other: &Selection) {
        // Only need to clear bits in the overlapping region
        let ox0 = self.bounds.x.max(other.bounds.x);
        let oy0 = self.bounds.y.max(other.bounds.y);
        let ox1 = (self.bounds.x + self.bounds.w as i32).min(other.bounds.x + other.bounds.w as i32);
        let oy1 = (self.bounds.y + self.bounds.h as i32).min(other.bounds.y + other.bounds.h as i32);
        if ox0 >= ox1 || oy0 >= oy1 { return; } // No overlap

        for cy in oy0..oy1 {
            for cx in ox0..ox1 {
                if other.is_selected(cx as u32, cy as u32) {
                    self.set(cx as u32, cy as u32, false);
                }
            }
        }
    }

    /// Keep only pixels in both `self` AND `other` (intersection).
    pub fn intersect_with(&mut self, other: &Selection) {
        // Clear all bits outside the overlap region, and AND within
        for ly in 0..self.bounds.h {
            for lx in 0..self.bounds.w {
                let cx = (self.bounds.x + lx as i32) as u32;
                let cy = (self.bounds.y + ly as i32) as u32;
                if self.is_selected(cx, cy) && !other.is_selected(cx, cy) {
                    self.set(cx, cy, false);
                }
            }
        }
    }

    // -- Edge detection --

    /// Get edge pixels (selected pixels with at least one unselected neighbor).
    /// Only scans within the allocated bounds, not the full canvas.
    /// Returns (x, y) in canvas coordinates.
    pub fn edge_pixels(&self) -> Vec<(u32, u32)> {
        let mut edges = Vec::new();
        let bx = self.bounds.x;
        let by = self.bounds.y;

        for ly in 0..self.bounds.h {
            for lx in 0..self.bounds.w {
                let cx = (bx + lx as i32) as u32;
                let cy = (by + ly as i32) as u32;
                if self.is_selected(cx, cy) {
                    let mut is_edge = false;
                    for (dx, dy) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
                        let nx = cx as i32 + dx;
                        let ny = cy as i32 + dy;
                        if nx < 0 || ny < 0 {
                            is_edge = true;
                            break;
                        }
                        if !self.is_selected(nx as u32, ny as u32) {
                            is_edge = true;
                            break;
                        }
                    }
                    if is_edge {
                        edges.push((cx, cy));
                    }
                }
            }
        }

        edges
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_selection_basic() {
        let mut sel = Selection::new(10, 10);
        assert!(sel.is_empty());

        sel.set(5, 5, true);
        assert!(sel.is_selected(5, 5));
        assert!(!sel.is_selected(0, 0));
        assert!(!sel.is_empty());

        sel.set(5, 5, false);
        assert!(!sel.is_selected(5, 5));
        assert!(sel.is_empty());
    }

    #[test]
    fn test_select_rect() {
        let mut sel = Selection::new(10, 10);
        sel.select_rect(2, 2, 4, 4);

        assert!(sel.is_selected(2, 2));
        assert!(sel.is_selected(4, 4));
        assert!(!sel.is_selected(1, 1));
        assert!(!sel.is_selected(5, 5));
    }

    #[test]
    fn test_select_all() {
        let mut sel = Selection::new(10, 10);
        sel.select_all();
        assert!(sel.is_all_selected());

        sel.deselect_all();
        assert!(sel.is_empty());
    }

    #[test]
    fn test_union() {
        let mut a = Selection::new(10, 10);
        a.select_rect(0, 0, 4, 4);
        let mut b = Selection::new(10, 10);
        b.select_rect(3, 3, 7, 7);
        a.union_with(&b);
        assert!(a.is_selected(0, 0));
        assert!(a.is_selected(3, 3));
        assert!(a.is_selected(7, 7));
        assert!(!a.is_selected(9, 9));
    }

    #[test]
    fn test_subtract() {
        let mut a = Selection::new(10, 10);
        a.select_rect(0, 0, 6, 6);
        let mut b = Selection::new(10, 10);
        b.select_rect(3, 3, 9, 9);
        a.subtract(&b);
        assert!(a.is_selected(0, 0));
        assert!(a.is_selected(2, 2));
        assert!(!a.is_selected(4, 4));
        assert!(!a.is_selected(8, 8));
    }

    #[test]
    fn test_intersect() {
        let mut a = Selection::new(10, 10);
        a.select_rect(0, 0, 6, 6);
        let mut b = Selection::new(10, 10);
        b.select_rect(3, 3, 9, 9);
        a.intersect_with(&b);
        assert!(a.is_selected(4, 4));
        assert!(!a.is_selected(0, 0));
        assert!(!a.is_selected(8, 8));
    }

    #[test]
    fn test_bounded_selection() {
        // Create a small bounded selection in the middle of a large canvas
        let mut sel = Selection::new_bounded(SelectionRect::new(100, 100, 10, 10));
        assert_eq!(sel.width(), 10);
        assert_eq!(sel.height(), 10);

        // Set pixels using canvas coordinates
        sel.set(105, 105, true);
        assert!(sel.is_selected(105, 105));
        assert!(!sel.is_selected(0, 0));  // Outside bounds
        assert!(!sel.is_selected(99, 99)); // Just outside

        // Bounds should reflect canvas coords
        let b = sel.bounds().unwrap();
        assert_eq!(b, (105, 105, 105, 105));
    }

    #[test]
    fn test_shrink() {
        let mut sel = Selection::new(100, 100);
        sel.select_rect(10, 10, 20, 20);
        sel.shrink();

        // After shrink, bounds should be tight around the selected pixels
        assert_eq!(sel.width(), 11); // 10..=20
        assert_eq!(sel.height(), 11);
        assert_eq!(sel.allocated_bounds().x, 10);
        assert_eq!(sel.allocated_bounds().y, 10);

        // Selected pixels should still be accessible with canvas coords
        assert!(sel.is_selected(10, 10));
        assert!(sel.is_selected(20, 20));
        assert!(!sel.is_selected(9, 9));
        assert!(!sel.is_selected(21, 21));
    }

    #[test]
    fn test_reserve_and_union_different_bounds() {
        let mut a = Selection::new_bounded(SelectionRect::new(0, 0, 5, 5));
        a.select_rect(0, 0, 4, 4);
        let mut b = Selection::new_bounded(SelectionRect::new(10, 10, 5, 5));
        b.select_rect(10, 10, 14, 14);

        a.union_with(&b);
        assert!(a.is_selected(0, 0));
        assert!(a.is_selected(12, 12));
        assert!(!a.is_selected(5, 5)); // Gap between the two rects
    }

    #[test]
    fn test_freeze_unfreeze() {
        let mut sel = Selection::new(100, 100);
        sel.select_rect(10, 10, 20, 20);
        sel.freeze();
        sel.shrink(); // Should be a no-op while frozen
        assert_eq!(sel.width(), 100); // Not shrunk
        sel.unfreeze(); // Should auto-shrink
        assert_eq!(sel.width(), 11); // Now shrunk
    }

    #[test]
    fn test_edge_pixels_bounded() {
        let mut sel = Selection::new_bounded(SelectionRect::new(5, 5, 3, 3));
        sel.select_rect(5, 5, 7, 7); // 3x3 block
        let edges = sel.edge_pixels();
        // 8 edge pixels (center pixel (6,6) has all 4 neighbors selected)
        assert_eq!(edges.len(), 8);
        // Canvas coordinates
        assert!(edges.contains(&(5, 5)));
        assert!(edges.contains(&(7, 7)));
        assert!(!edges.contains(&(6, 6))); // Center is not an edge
    }
}
