use std::sync::atomic::{AtomicU64, Ordering};
use crate::color::ColorMode;
use crate::image::Image;

/// Unique identifier for tilesets.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, serde::Serialize, serde::Deserialize)]
pub struct TilesetId(pub u64);

static NEXT_TILESET_ID: AtomicU64 = AtomicU64::new(1);

impl TilesetId {
    pub fn next() -> Self {
        Self(NEXT_TILESET_ID.fetch_add(1, Ordering::Relaxed))
    }
}

/// How pixel drawing on a tilemap layer modifies tiles.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum TileEditMode {
    /// Modify existing tiles in-place (all instances update simultaneously).
    Manual,
    /// Auto-deduplicate: match existing tile or create new one (default).
    #[default]
    Auto,
    /// Always create a new tile copy before editing.
    Stack,
}

// ── Tile flip flags (bit-packed into u16 tile cell values) ──

/// Bit mask for the tile index (bits 0-12).
pub const TILE_INDEX_MASK: u16 = 0x1FFF;
/// Bit flag for horizontal flip (bit 15).
pub const FLIP_H_BIT: u16 = 0x8000;
/// Bit flag for vertical flip (bit 14).
pub const FLIP_V_BIT: u16 = 0x4000;
/// Bit flag for diagonal flip / transpose (bit 13).
pub const FLIP_D_BIT: u16 = 0x2000;

/// Per-cell flip flags for tilemap tiles (H, V, D).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct TileFlipFlags {
    pub flip_h: bool,
    pub flip_v: bool,
    pub flip_d: bool,
}

impl TileFlipFlags {
    pub fn none() -> Self { Self::default() }

    pub fn any(&self) -> bool {
        self.flip_h || self.flip_v || self.flip_d
    }
}

/// Extract the tile index (bits 0-12) from a packed u16.
pub fn tile_index(packed: u16) -> usize {
    (packed & TILE_INDEX_MASK) as usize
}

/// Extract the flip flags (bits 13-15) from a packed u16.
pub fn tile_flags(packed: u16) -> TileFlipFlags {
    TileFlipFlags {
        flip_h: packed & FLIP_H_BIT != 0,
        flip_v: packed & FLIP_V_BIT != 0,
        flip_d: packed & FLIP_D_BIT != 0,
    }
}

/// Pack a tile index and flip flags into a single u16.
pub fn pack_tile(index: usize, flags: TileFlipFlags) -> u16 {
    let mut v = (index as u16) & TILE_INDEX_MASK;
    if flags.flip_h { v |= FLIP_H_BIT; }
    if flags.flip_v { v |= FLIP_V_BIT; }
    if flags.flip_d { v |= FLIP_D_BIT; }
    v
}

/// A tileset is a collection of fixed-size tile images.
#[derive(Clone, Debug)]
pub struct Tileset {
    pub id: TilesetId,
    pub name: String,
    pub tile_width: u32,
    pub tile_height: u32,
    tiles: Vec<Image>,
}

impl Tileset {
    /// Create a new empty tileset.
    pub fn new(name: impl Into<String>, tile_width: u32, tile_height: u32) -> Self {
        let mut ts = Self {
            id: TilesetId::next(),
            name: name.into(),
            tile_width,
            tile_height,
            tiles: Vec::new(),
        };
        // Tile 0 is always empty (transparent)
        ts.tiles.push(Image::new(tile_width, tile_height, ColorMode::Rgba));
        ts
    }

    /// Add a tile image. Returns the tile index.
    pub fn add_tile(&mut self, image: Image) -> usize {
        let idx = self.tiles.len();
        self.tiles.push(image);
        idx
    }

    /// Remove a tile at the given index. Tile 0 (empty) cannot be removed.
    pub fn remove_tile(&mut self, index: usize) {
        if index > 0 && index < self.tiles.len() {
            self.tiles.remove(index);
        }
    }

    /// Get a reference to a tile image.
    pub fn get_tile(&self, index: usize) -> Option<&Image> {
        self.tiles.get(index)
    }

    /// Get a mutable reference to a tile image.
    pub fn get_tile_mut(&mut self, index: usize) -> Option<&mut Image> {
        self.tiles.get_mut(index)
    }

    /// Number of tiles (including the empty tile at index 0).
    pub fn tile_count(&self) -> usize {
        self.tiles.len()
    }

    /// All tiles.
    pub fn tiles(&self) -> &[Image] {
        &self.tiles
    }

    /// Find a tile whose pixel data exactly matches the given bytes.
    /// Returns `Some(tile_index)` if found, `None` otherwise.
    pub fn find_matching_tile(&self, pixel_data: &[u8]) -> Option<usize> {
        self.tiles.iter().enumerate()
            .find(|(_, tile)| tile.data() == pixel_data)
            .map(|(idx, _)| idx)
    }

    /// Find a matching tile or add a new one. Returns the tile index.
    /// All-transparent tiles return index 0 (the built-in empty tile).
    pub fn find_or_add_tile(&mut self, image: Image) -> usize {
        // All-transparent → empty tile
        if image.data().iter().all(|&b| b == 0) {
            return 0;
        }
        // Check for exact pixel match
        if let Some(idx) = self.find_matching_tile(image.data()) {
            return idx;
        }
        // No match — add as new tile
        self.add_tile(image)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_tileset_has_empty_tile() {
        let ts = Tileset::new("Test", 16, 16);
        assert_eq!(ts.tile_count(), 1);
        assert!(ts.get_tile(0).is_some());
    }

    #[test]
    fn add_and_remove_tile() {
        let mut ts = Tileset::new("Test", 8, 8);
        let img = Image::new(8, 8, ColorMode::Rgba);
        let idx = ts.add_tile(img);
        assert_eq!(idx, 1);
        assert_eq!(ts.tile_count(), 2);

        ts.remove_tile(1);
        assert_eq!(ts.tile_count(), 1);

        // Can't remove tile 0
        ts.remove_tile(0);
        assert_eq!(ts.tile_count(), 1);
    }

    #[test]
    fn find_matching_tile_works() {
        let mut ts = Tileset::new("Test", 2, 2);
        let mut img = Image::new(2, 2, ColorMode::Rgba);
        img.set_pixel_rgba(0, 0, crate::color::Rgba { r: 255, g: 0, b: 0, a: 255 });
        let data_copy = img.data().to_vec();
        ts.add_tile(img);

        // Should find the tile we just added
        assert_eq!(ts.find_matching_tile(&data_copy), Some(1));

        // Empty tile (tile 0) matches a blank image
        let blank = Image::new(2, 2, ColorMode::Rgba);
        assert_eq!(ts.find_matching_tile(blank.data()), Some(0));

        // Non-matching data returns None
        let mut other = Image::new(2, 2, ColorMode::Rgba);
        other.set_pixel_rgba(1, 1, crate::color::Rgba { r: 0, g: 255, b: 0, a: 255 });
        assert_eq!(ts.find_matching_tile(other.data()), None);
    }

    #[test]
    fn tile_flip_pack_unpack_roundtrip() {
        let flags = TileFlipFlags { flip_h: true, flip_v: false, flip_d: true };
        let packed = pack_tile(42, flags);
        assert_eq!(tile_index(packed), 42);
        assert_eq!(tile_flags(packed), flags);
    }

    #[test]
    fn tile_flip_no_flags() {
        let packed = pack_tile(100, TileFlipFlags::none());
        assert_eq!(packed, 100);
        assert_eq!(tile_index(packed), 100);
        assert!(!tile_flags(packed).any());
    }

    #[test]
    fn tile_flip_all_flags() {
        let flags = TileFlipFlags { flip_h: true, flip_v: true, flip_d: true };
        let packed = pack_tile(0, flags);
        assert_eq!(packed, FLIP_H_BIT | FLIP_V_BIT | FLIP_D_BIT);
        assert_eq!(tile_index(packed), 0);
        assert_eq!(tile_flags(packed), flags);
    }

    #[test]
    fn tile_index_mask_preserves_max() {
        let packed = pack_tile(8191, TileFlipFlags::none());
        assert_eq!(tile_index(packed), 8191);
    }
}
