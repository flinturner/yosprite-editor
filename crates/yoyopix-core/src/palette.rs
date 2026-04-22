use crate::color::Rgba;
use crate::image::rgba_to_gray;

/// A single entry in the palette
#[derive(Clone, Debug)]
pub struct PaletteEntry {
    pub color: Rgba,
    pub name: Option<String>,
}

impl Default for PaletteEntry {
    fn default() -> Self {
        Self { color: Rgba::TRANSPARENT, name: None }
    }
}

/// Sort order for palette entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteSortOrder {
    Hue,
    Saturation,
    Brightness,
    Luminance,
    Red,
    Green,
    Blue,
    Alpha,
}

/// Color palette (up to 256 entries)
#[derive(Clone, Debug)]
pub struct Palette {
    entries: Vec<PaletteEntry>,
    /// Index of the transparent color (if any). Typically 0 for indexed mode.
    transparent_index: Option<u8>,
}

impl Palette {
    /// Create a default palette with the given number of entries.
    pub fn new(size: usize) -> Self {
        let size = size.min(256);
        let mut entries = vec![PaletteEntry::default(); size];

        // Set up a basic default palette if we have enough entries
        if size >= 2 {
            entries[0] = PaletteEntry { color: Rgba::BLACK, name: Some("Black".into()) };
            entries[1] = PaletteEntry { color: Rgba::WHITE, name: Some("White".into()) };
        }

        Self {
            entries,
            transparent_index: None,
        }
    }

    /// Create a default 16-color palette with common pixel art colors.
    pub fn default_256() -> Self {
        let colors = [
            Rgba::BLACK,
            Rgba::WHITE,
            Rgba::rgb(255, 0, 0),       // Red
            Rgba::rgb(0, 255, 0),        // Green
            Rgba::rgb(0, 0, 255),        // Blue
            Rgba::rgb(255, 255, 0),      // Yellow
            Rgba::rgb(255, 0, 255),      // Magenta
            Rgba::rgb(0, 255, 255),      // Cyan
            Rgba::rgb(128, 128, 128),    // Gray
            Rgba::rgb(128, 0, 0),        // Dark Red
            Rgba::rgb(0, 128, 0),        // Dark Green
            Rgba::rgb(0, 0, 128),        // Dark Blue
            Rgba::rgb(255, 128, 0),      // Orange
            Rgba::rgb(128, 0, 255),      // Purple
            Rgba::rgb(255, 128, 128),    // Light Red
            Rgba::rgb(128, 255, 128),    // Light Green
        ];

        let entries: Vec<PaletteEntry> = colors.iter().map(|&c| PaletteEntry {
            color: c,
            name: None,
        }).collect();

        Self { entries, transparent_index: None }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, index: u8) -> Option<&PaletteEntry> {
        self.entries.get(index as usize)
    }

    pub fn get_color(&self, index: u8) -> Rgba {
        self.entries.get(index as usize)
            .map(|e| e.color)
            .unwrap_or(Rgba::TRANSPARENT)
    }

    pub fn set_color(&mut self, index: u8, color: Rgba) {
        if let Some(entry) = self.entries.get_mut(index as usize) {
            entry.color = color;
        }
    }

    pub fn entries(&self) -> &[PaletteEntry] {
        &self.entries
    }

    pub fn entries_mut(&mut self) -> &mut [PaletteEntry] {
        &mut self.entries
    }

    /// Resize the palette to a new number of slots (1..=256).
    /// New slots are filled with black. Shrinking truncates from the end.
    pub fn resize(&mut self, new_size: usize) {
        let new_size = new_size.clamp(1, 256);
        if new_size > self.entries.len() {
            self.entries.resize(new_size, PaletteEntry {
                color: Rgba::BLACK,
                name: None,
            });
        } else {
            self.entries.truncate(new_size);
        }
    }

    /// Remove a palette entry at the given index, shifting subsequent entries down.
    /// The palette will always keep at least 1 entry.
    pub fn remove(&mut self, index: u8) {
        let idx = index as usize;
        if idx < self.entries.len() && self.entries.len() > 1 {
            self.entries.remove(idx);
        }
    }

    /// Get the transparent index.
    pub fn transparent_index(&self) -> Option<u8> {
        self.transparent_index
    }

    /// Set the transparent index.
    pub fn set_transparent_index(&mut self, index: Option<u8>) {
        self.transparent_index = index;
    }

    /// Check if a palette index is the transparent color.
    pub fn is_transparent(&self, index: u8) -> bool {
        self.transparent_index == Some(index)
    }

    /// Find the closest palette color to the given RGBA color using Euclidean distance in RGB space.
    /// Returns the palette index of the closest match.
    pub fn find_closest_color(&self, color: Rgba) -> u8 {
        let mut best_idx = 0u8;
        let mut best_dist = u32::MAX;

        for (i, entry) in self.entries.iter().enumerate() {
            // Skip transparent index
            if self.transparent_index == Some(i as u8) {
                continue;
            }
            let c = entry.color;
            let dr = color.r as i32 - c.r as i32;
            let dg = color.g as i32 - c.g as i32;
            let db = color.b as i32 - c.b as i32;
            let dist = (dr * dr + dg * dg + db * db) as u32;
            if dist < best_dist {
                best_dist = dist;
                best_idx = i as u8;
            }
            if dist == 0 {
                break;
            }
        }

        best_idx
    }

    /// Reorder palette entries according to a mapping.
    /// `mapping[old_index] = new_index` — entries are rearranged so that old entry i
    /// moves to position mapping[i].
    pub fn remap(&mut self, mapping: &[u8; 256]) {
        let old_entries = self.entries.clone();
        for (old_idx, &new_idx) in mapping.iter().enumerate() {
            if old_idx < old_entries.len() && (new_idx as usize) < self.entries.len() {
                self.entries[new_idx as usize] = old_entries[old_idx].clone();
            }
        }
    }

    /// Create a palette from a list of entries (up to 256). Keeps only the
    /// supplied entries — does **not** pad to 256.
    pub fn from_entries(entries: Vec<PaletteEntry>) -> Self {
        let mut pal_entries = entries;
        pal_entries.truncate(256);
        if pal_entries.is_empty() {
            pal_entries.push(PaletteEntry { color: Rgba::BLACK, name: None });
        }
        Self { entries: pal_entries, transparent_index: None }
    }

    /// Generic sort helper: collects non-empty entries (alpha > 0), sorts by key,
    /// writes them back to the same positions. Transparent/empty entries stay in place.
    fn sort_entries_by<F: FnMut(&PaletteEntry) -> K, K: PartialOrd>(&mut self, mut key_fn: F) {
        // Collect indices of non-empty entries (skip transparent_index and fully transparent entries)
        let skip = self.transparent_index.map(|i| i as usize);
        let positions: Vec<usize> = self.entries.iter().enumerate()
            .filter(|(i, e)| skip != Some(*i) && e.color.a > 0)
            .map(|(i, _)| i)
            .collect();

        let mut items: Vec<PaletteEntry> = positions.iter()
            .map(|&i| self.entries[i].clone())
            .collect();

        items.sort_by(|a, b| {
            let ka = key_fn(a);
            let kb = key_fn(b);
            ka.partial_cmp(&kb).unwrap_or(std::cmp::Ordering::Equal)
        });

        for (pos, entry) in positions.iter().zip(items) {
            self.entries[*pos] = entry;
        }
    }

    /// Sort palette entries by luminance (dark to light).
    pub fn sort_by_luminance(&mut self) {
        self.sort_entries_by(|e| rgba_to_gray(e.color) as i32);
    }

    /// Sort palette entries by hue.
    pub fn sort_by_hue(&mut self) {
        // Use integer key to avoid float PartialOrd issues
        self.sort_entries_by(|e| (color_hue(e.color) * 1000.0) as i32);
    }

    /// Sort palette entries by saturation.
    pub fn sort_by_saturation(&mut self) {
        self.sort_entries_by(|e| (color_saturation(e.color) * 1000.0) as i32);
    }

    /// Sort palette entries by brightness (HSV value).
    pub fn sort_by_brightness(&mut self) {
        self.sort_entries_by(|e| (color_brightness(e.color) * 1000.0) as i32);
    }

    /// Sort by red channel.
    pub fn sort_by_red(&mut self) {
        self.sort_entries_by(|e| e.color.r as i32);
    }

    /// Sort by green channel.
    pub fn sort_by_green(&mut self) {
        self.sort_entries_by(|e| e.color.g as i32);
    }

    /// Sort by blue channel.
    pub fn sort_by_blue(&mut self) {
        self.sort_entries_by(|e| e.color.b as i32);
    }

    /// Sort by alpha channel.
    pub fn sort_by_alpha(&mut self) {
        self.sort_entries_by(|e| e.color.a as i32);
    }

    /// Sort by the given order.
    pub fn sort_by_order(&mut self, order: PaletteSortOrder) {
        match order {
            PaletteSortOrder::Hue => self.sort_by_hue(),
            PaletteSortOrder::Saturation => self.sort_by_saturation(),
            PaletteSortOrder::Brightness => self.sort_by_brightness(),
            PaletteSortOrder::Luminance => self.sort_by_luminance(),
            PaletteSortOrder::Red => self.sort_by_red(),
            PaletteSortOrder::Green => self.sort_by_green(),
            PaletteSortOrder::Blue => self.sort_by_blue(),
            PaletteSortOrder::Alpha => self.sort_by_alpha(),
        }
    }

    /// Reverse the order of non-empty palette entries. Empty/transparent entries stay in place.
    pub fn reverse(&mut self) {
        let skip = self.transparent_index.map(|i| i as usize);
        let positions: Vec<usize> = self.entries.iter().enumerate()
            .filter(|(i, e)| skip != Some(*i) && e.color.a > 0)
            .map(|(i, _)| i)
            .collect();

        let mut items: Vec<PaletteEntry> = positions.iter()
            .map(|&i| self.entries[i].clone())
            .collect();

        items.reverse();

        for (pos, entry) in positions.iter().zip(items) {
            self.entries[*pos] = entry;
        }
    }

    /// Extract unique colors from an RGBA image to build a palette (up to 256 colors).
    pub fn from_image(image: &crate::image::Image) -> Self {
        use std::collections::HashSet;

        let mut seen = HashSet::new();
        let mut colors = Vec::new();
        let w = image.width();
        let h = image.height();

        for y in 0..h {
            for x in 0..w {
                let c = image.get_pixel_rgba(x, y);
                if c.a == 0 { continue; }
                let key = (c.r, c.g, c.b, c.a);
                if seen.insert(key) {
                    colors.push(c);
                    if colors.len() >= 256 {
                        break;
                    }
                }
            }
            if colors.len() >= 256 {
                break;
            }
        }

        if colors.is_empty() {
            return Self::new(1);
        }
        let entries: Vec<PaletteEntry> = colors.into_iter().map(|c| PaletteEntry {
            color: c,
            name: None,
        }).collect();
        Self { entries, transparent_index: None }
    }

    /// Extract a quantized palette from an RGBA image using Median Cut.
    ///
    /// Unlike `from_image()` which only collects unique colors (and stops at 256),
    /// this method uses color quantization to find the most representative colors
    /// when the image has more unique colors than `max_colors`.
    pub fn from_image_quantized(image: &crate::image::Image, max_colors: usize) -> Self {
        let colors = yoyopix_algo::quantize::median_cut_quantize(image.data(), max_colors);

        if colors.is_empty() {
            return Self::new(1);
        }

        let entries: Vec<PaletteEntry> = colors.into_iter().map(|c| PaletteEntry {
            color: Rgba::from_array(c),
            name: None,
        }).collect();

        Self { entries, transparent_index: None }
    }
}

/// Calculate the hue of a color (0..360 degrees).
fn color_hue(c: Rgba) -> f32 {
    let r = c.r as f32 / 255.0;
    let g = c.g as f32 / 255.0;
    let b = c.b as f32 / 255.0;

    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;

    if d.abs() < 1e-6 {
        return 0.0;
    }

    let h = if (max - r).abs() < 1e-6 {
        ((g - b) / d) % 6.0
    } else if (max - g).abs() < 1e-6 {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };

    (h * 60.0 + 360.0) % 360.0
}

/// Calculate the saturation of a color (HSV model, 0.0..1.0).
fn color_saturation(c: Rgba) -> f32 {
    let r = c.r as f32 / 255.0;
    let g = c.g as f32 / 255.0;
    let b = c.b as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    if max < 1e-6 { 0.0 } else { (max - min) / max }
}

/// Calculate the brightness of a color (HSV value, 0.0..1.0).
fn color_brightness(c: Rgba) -> f32 {
    let r = c.r as f32 / 255.0;
    let g = c.g as f32 / 255.0;
    let b = c.b as f32 / 255.0;
    r.max(g).max(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_closest_exact() {
        let mut pal = Palette::new(256);
        pal.set_color(5, Rgba::rgb(255, 0, 0));
        assert_eq!(pal.find_closest_color(Rgba::rgb(255, 0, 0)), 5);
    }

    #[test]
    fn find_closest_nearest() {
        let mut pal = Palette::new(16);
        pal.set_color(0, Rgba::BLACK);
        pal.set_color(1, Rgba::WHITE);
        pal.set_color(2, Rgba::rgb(255, 0, 0));
        // Gray should be closest to black or white
        let idx = pal.find_closest_color(Rgba::rgb(200, 200, 200));
        assert_eq!(idx, 1); // Closest to white
    }

    #[test]
    fn transparent_index() {
        let mut pal = Palette::new(256);
        pal.set_transparent_index(Some(0));
        assert!(pal.is_transparent(0));
        assert!(!pal.is_transparent(1));
    }

    #[test]
    fn from_entries_keeps_actual_size() {
        let entries = vec![
            PaletteEntry { color: Rgba::rgb(255, 0, 0), name: Some("Red".into()) },
            PaletteEntry { color: Rgba::rgb(0, 255, 0), name: Some("Green".into()) },
        ];
        let pal = Palette::from_entries(entries);
        assert_eq!(pal.len(), 2);
        assert_eq!(pal.get_color(0), Rgba::rgb(255, 0, 0));
        assert_eq!(pal.get_color(1), Rgba::rgb(0, 255, 0));
        // Out of bounds returns TRANSPARENT
        assert_eq!(pal.get_color(2), Rgba::TRANSPARENT);
    }

    #[test]
    fn sort_by_red() {
        let entries = vec![
            PaletteEntry { color: Rgba::rgb(100, 0, 0), name: None },
            PaletteEntry { color: Rgba::rgb(50, 0, 0), name: None },
            PaletteEntry { color: Rgba::rgb(200, 0, 0), name: None },
        ];
        let mut pal = Palette::from_entries(entries);
        pal.sort_by_red();
        // Only the 3 non-transparent entries at positions 0-2 get sorted
        assert_eq!(pal.get_color(0).r, 50);
        assert_eq!(pal.get_color(1).r, 100);
        assert_eq!(pal.get_color(2).r, 200);
        // Transparent entries stay in place
        assert_eq!(pal.get_color(3), Rgba::TRANSPARENT);
    }

    #[test]
    fn reverse_entries() {
        let entries = vec![
            PaletteEntry { color: Rgba::rgb(1, 0, 0), name: None },
            PaletteEntry { color: Rgba::rgb(2, 0, 0), name: None },
            PaletteEntry { color: Rgba::rgb(3, 0, 0), name: None },
        ];
        let mut pal = Palette::from_entries(entries);
        pal.reverse();
        // Only the 3 non-transparent entries at positions 0-2 get reversed
        assert_eq!(pal.get_color(0).r, 3);
        assert_eq!(pal.get_color(1).r, 2);
        assert_eq!(pal.get_color(2).r, 1);
        // Transparent entries stay in place
        assert_eq!(pal.get_color(3), Rgba::TRANSPARENT);
    }

    #[test]
    fn sort_by_order_brightness() {
        let entries = vec![
            PaletteEntry { color: Rgba::rgb(200, 200, 200), name: None },
            PaletteEntry { color: Rgba::rgb(50, 50, 50), name: None },
            PaletteEntry { color: Rgba::rgb(128, 128, 128), name: None },
        ];
        let mut pal = Palette::from_entries(entries);
        pal.sort_by_order(PaletteSortOrder::Brightness);
        // Only the 3 non-transparent entries at positions 0-2 get sorted
        assert_eq!(pal.get_color(0).r, 50);
        assert_eq!(pal.get_color(1).r, 128);
        assert_eq!(pal.get_color(2).r, 200);
        // Transparent entries stay in place
        assert_eq!(pal.get_color(3), Rgba::TRANSPARENT);
    }

    #[test]
    fn from_image_extracts_colors() {
        let mut img = crate::image::Image::new(2, 2, crate::color::ColorMode::Rgba);
        img.set_pixel_rgba(0, 0, Rgba::rgb(255, 0, 0));
        img.set_pixel_rgba(1, 0, Rgba::rgb(0, 255, 0));
        img.set_pixel_rgba(0, 1, Rgba::rgb(255, 0, 0)); // duplicate
        img.set_pixel_rgba(1, 1, Rgba::rgb(0, 0, 255));

        let pal = Palette::from_image(&img);
        // Should have 3 unique non-transparent colors
        assert_eq!(pal.get_color(0), Rgba::rgb(255, 0, 0));
        assert_eq!(pal.get_color(1), Rgba::rgb(0, 255, 0));
        assert_eq!(pal.get_color(2), Rgba::rgb(0, 0, 255));
    }
}
