//! YoYoPix native file format (.yoyo)
//!
//! Binary format that preserves all sprite data including layers, frames, tags,
//! palette, tilesets, and tilemap data. Uses zlib compression for image data.
//!
//! Version history:
//! - v1: Original format (RGBA only, no palette/tileset serialization)
//! - v2: Adds palette, tileset, tilemap grid, and variable bpp support
//!        (bug: wrote variable-length palette, reader expected 256)
//! - v3: Fixes palette serialization (always 256 entries + palette_size field)

use std::io::{Read, Write};
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use yoyopix_core::{Sprite, ColorMode, BlendMode, LayerId, Image, Layer, Rgba};
use yoyopix_core::tag::{TagDirection, TagColor};
use crate::{IoResult, IoError};

/// Magic bytes identifying a .yoyo file
const MAGIC: &[u8; 4] = b"YOYO";

/// Current format version
/// v3: Fixed palette serialization (always writes 256 entries + palette_size field)
const VERSION: u32 = 3;

// ---------------------------------------------------------------------------
// Low-level I/O helpers
// ---------------------------------------------------------------------------

fn write_u8(w: &mut impl Write, v: u8) -> std::io::Result<()> { w.write_all(&[v]) }
fn write_u16(w: &mut impl Write, v: u16) -> std::io::Result<()> { w.write_all(&v.to_le_bytes()) }
fn write_u32(w: &mut impl Write, v: u32) -> std::io::Result<()> { w.write_all(&v.to_le_bytes()) }
fn write_i32(w: &mut impl Write, v: i32) -> std::io::Result<()> { w.write_all(&v.to_le_bytes()) }
fn write_u64(w: &mut impl Write, v: u64) -> std::io::Result<()> { w.write_all(&v.to_le_bytes()) }
fn write_f32(w: &mut impl Write, v: f32) -> std::io::Result<()> { w.write_all(&v.to_le_bytes()) }

fn write_string(w: &mut impl Write, s: &str) -> std::io::Result<()> {
    let bytes = s.as_bytes();
    write_u32(w, bytes.len() as u32)?;
    w.write_all(bytes)
}

fn read_u8(r: &mut impl Read) -> std::io::Result<u8> {
    let mut buf = [0u8; 1]; r.read_exact(&mut buf)?; Ok(buf[0])
}
fn read_u16(r: &mut impl Read) -> std::io::Result<u16> {
    let mut buf = [0u8; 2]; r.read_exact(&mut buf)?; Ok(u16::from_le_bytes(buf))
}
fn read_u32(r: &mut impl Read) -> std::io::Result<u32> {
    let mut buf = [0u8; 4]; r.read_exact(&mut buf)?; Ok(u32::from_le_bytes(buf))
}
fn read_i32(r: &mut impl Read) -> std::io::Result<i32> {
    let mut buf = [0u8; 4]; r.read_exact(&mut buf)?; Ok(i32::from_le_bytes(buf))
}
fn read_u64(r: &mut impl Read) -> std::io::Result<u64> {
    let mut buf = [0u8; 8]; r.read_exact(&mut buf)?; Ok(u64::from_le_bytes(buf))
}
fn read_f32(r: &mut impl Read) -> std::io::Result<f32> {
    let mut buf = [0u8; 4]; r.read_exact(&mut buf)?; Ok(f32::from_le_bytes(buf))
}

fn read_string(r: &mut impl Read) -> std::io::Result<String> {
    let len = read_u32(r)? as usize;
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf)?;
    String::from_utf8(buf).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

fn compress_image(data: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(data)?;
    encoder.finish()
}

fn decompress_image(data: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut decoder = ZlibDecoder::new(data);
    let mut result = Vec::new();
    decoder.read_to_end(&mut result)?;
    Ok(result)
}

// ---------------------------------------------------------------------------
// Enum conversion helpers
// ---------------------------------------------------------------------------

fn color_mode_to_u8(mode: ColorMode) -> u8 {
    match mode { ColorMode::Rgba => 0, ColorMode::Grayscale => 1, ColorMode::Indexed => 2 }
}

fn u8_to_color_mode(v: u8) -> ColorMode {
    match v { 1 => ColorMode::Grayscale, 2 => ColorMode::Indexed, _ => ColorMode::Rgba }
}

fn blend_mode_to_u8(mode: BlendMode) -> u8 {
    match mode {
        BlendMode::Normal => 0, BlendMode::Multiply => 1, BlendMode::Screen => 2,
        BlendMode::Overlay => 3, BlendMode::Darken => 4, BlendMode::Lighten => 5,
        BlendMode::ColorDodge => 6, BlendMode::ColorBurn => 7, BlendMode::HardLight => 8,
        BlendMode::SoftLight => 9, BlendMode::Difference => 10, BlendMode::Exclusion => 11,
        BlendMode::HslHue => 12, BlendMode::HslSaturation => 13, BlendMode::HslColor => 14,
        BlendMode::HslLuminosity => 15, BlendMode::Addition => 16, BlendMode::Subtract => 17,
        BlendMode::Divide => 18,
    }
}

fn u8_to_blend_mode(v: u8) -> BlendMode {
    match v {
        1 => BlendMode::Multiply, 2 => BlendMode::Screen, 3 => BlendMode::Overlay,
        4 => BlendMode::Darken, 5 => BlendMode::Lighten, 6 => BlendMode::ColorDodge,
        7 => BlendMode::ColorBurn, 8 => BlendMode::HardLight, 9 => BlendMode::SoftLight,
        10 => BlendMode::Difference, 11 => BlendMode::Exclusion, 12 => BlendMode::HslHue,
        13 => BlendMode::HslSaturation, 14 => BlendMode::HslColor, 15 => BlendMode::HslLuminosity,
        16 => BlendMode::Addition, 17 => BlendMode::Subtract, 18 => BlendMode::Divide,
        _ => BlendMode::Normal,
    }
}

fn tag_direction_to_u8(dir: TagDirection) -> u8 {
    match dir { TagDirection::Forward => 0, TagDirection::Reverse => 1, TagDirection::PingPong => 2 }
}

fn u8_to_tag_direction(v: u8) -> TagDirection {
    match v { 1 => TagDirection::Reverse, 2 => TagDirection::PingPong, _ => TagDirection::Forward }
}

fn tag_color_to_u8(color: TagColor) -> u8 {
    match color {
        TagColor::Gray => 0, TagColor::Red => 1, TagColor::Orange => 2,
        TagColor::Yellow => 3, TagColor::Green => 4, TagColor::Blue => 5, TagColor::Purple => 6,
    }
}

fn u8_to_tag_color(v: u8) -> TagColor {
    match v {
        1 => TagColor::Red, 2 => TagColor::Orange, 3 => TagColor::Yellow,
        4 => TagColor::Green, 5 => TagColor::Blue, 6 => TagColor::Purple, _ => TagColor::Gray,
    }
}

// ---------------------------------------------------------------------------
// Export (always writes current version)
// ---------------------------------------------------------------------------

/// Export a sprite to a .yoyo file (v2 format).
#[cfg(not(target_arch = "wasm32"))]
pub fn export_yoyo(sprite: &Sprite, path: &Path) -> IoResult<()> {
    let bytes = export_yoyo_to_bytes(sprite)?;
    std::fs::write(path, bytes)?;
    Ok(())
}

/// Export a sprite to .yoyo bytes (v3 format).
pub fn export_yoyo_to_bytes(sprite: &Sprite) -> IoResult<Vec<u8>> {
    let mut w = std::io::Cursor::new(Vec::new());

    // -- Magic and version --
    w.write_all(MAGIC)?;
    write_u32(&mut w, VERSION)?;

    // -- Sprite header --
    write_u32(&mut w, sprite.width())?;
    write_u32(&mut w, sprite.height())?;
    write_u8(&mut w, color_mode_to_u8(sprite.color_mode()))?;

    // Reference (live-capture) layers never persist — filter them out before
    // writing the layer count and iterating.
    let layer_order: Vec<LayerId> = sprite
        .layer_order()
        .into_iter()
        .filter(|id| {
            sprite
                .get_layer(*id)
                .map(|l| !matches!(l, Layer::Reference(_)))
                .unwrap_or(false)
        })
        .collect();
    let num_layers = layer_order.len() as u32;
    let num_frames = sprite.num_frames();
    let tags = sprite.tags();
    let num_tags = tags.len() as u32;

    write_u32(&mut w, num_layers)?;
    write_u32(&mut w, num_frames)?;
    write_u32(&mut w, num_tags)?;
    write_u32(&mut w, sprite.active_frame())?;

    // -- v2: Palette --
    let palette = sprite.palette();
    let transparent_idx = palette.transparent_index().unwrap_or(255);
    let palette_size = palette.len() as u16;
    write_u8(&mut w, transparent_idx)?;
    write_u16(&mut w, palette_size)?;
    // Always write exactly 256 entries (pad with transparent black)
    for i in 0..256u16 {
        let c = palette.get_color(i as u8);
        w.write_all(&[c.r, c.g, c.b, c.a])?;
    }

    // -- v2: Tilesets --
    let tilesets = sprite.tilesets();
    write_u32(&mut w, tilesets.len() as u32)?;
    for ts in tilesets {
        write_string(&mut w, &ts.name)?;
        write_u32(&mut w, ts.tile_width)?;
        write_u32(&mut w, ts.tile_height)?;
        let tile_count = ts.tile_count() as u32;
        write_u32(&mut w, tile_count)?;
        // Write each tile's image data (compressed)
        for i in 0..ts.tile_count() {
            if let Some(tile_img) = ts.get_tile(i) {
                let compressed = compress_image(tile_img.data())?;
                write_u32(&mut w, compressed.len() as u32)?;
                w.write_all(&compressed)?;
            } else {
                write_u32(&mut w, 0)?;
            }
        }
    }

    // -- Frame durations --
    for frame in 0..num_frames {
        let duration = sprite.frame_data(frame).map(|fd| fd.duration_ms).unwrap_or(100);
        write_u32(&mut w, duration)?;
    }

    // -- Layer data --
    for &layer_id in &layer_order {
        if let Some(layer) = sprite.get_layer(layer_id) {
            let common = layer.common();

            let layer_type = match layer {
                Layer::Image(_) => 0u8,
                Layer::Group(_) => 1u8,
                Layer::Tilemap(_) => 2u8,
                Layer::Text(_) => 3u8,
                // Reference layers are filtered out of `layer_order` above.
                Layer::Reference(_) => continue,
            };
            write_u8(&mut w, layer_type)?;
            write_u64(&mut w, layer_id.0)?;
            write_string(&mut w, &common.name)?;
            write_u8(&mut w, if common.visible { 1 } else { 0 })?;
            write_u8(&mut w, if common.editable { 1 } else { 0 })?;
            write_u8(&mut w, common.opacity)?;
            write_u8(&mut w, blend_mode_to_u8(common.blend_mode))?;

            // v2: Tilemap-specific fields
            if let Layer::Tilemap(tm) = layer {
                // Find tileset index in the tilesets array
                let ts_index = tilesets.iter().position(|ts| ts.id == tm.tileset_id).unwrap_or(0) as u32;
                write_u32(&mut w, ts_index)?;
                write_u32(&mut w, tm.grid_width)?;
                write_u32(&mut w, tm.grid_height)?;
                // Write grid data
                for &tile_idx in &tm.tiles {
                    write_u16(&mut w, tile_idx)?;
                }
            }

            // Text layer fields
            if let Layer::Text(tl) = layer {
                write_string(&mut w, &tl.text)?;
                write_i32(&mut w, tl.position_x)?;
                write_i32(&mut w, tl.position_y)?;
                write_string(&mut w, &tl.font_name)?;
                // Embedded font data (0 length = no embedded data)
                match &tl.font_data {
                    Some(data) => {
                        write_u32(&mut w, data.len() as u32)?;
                        w.write_all(data)?;
                    }
                    None => write_u32(&mut w, 0)?,
                }
                write_f32(&mut w, tl.font_size)?;
                write_u8(&mut w, tl.color.r)?;
                write_u8(&mut w, tl.color.g)?;
                write_u8(&mut w, tl.color.b)?;
                write_u8(&mut w, tl.color.a)?;
                write_u8(&mut w, if tl.bold { 1 } else { 0 })?;
                write_u8(&mut w, if tl.italic { 1 } else { 0 })?;
                write_u8(&mut w, if tl.fill_mode { 1 } else { 0 })?;
                write_u32(&mut w, tl.stroke_width)?;
                write_u8(&mut w, tl.alignment as u8)?;
                write_i32(&mut w, tl.letter_spacing)?;
                write_f32(&mut w, tl.line_height_multiplier)?;
                write_u8(&mut w, if tl.anti_aliasing { 1 } else { 0 })?;
                write_u32(&mut w, tl.box_width.unwrap_or(0))?;
                write_u8(&mut w, tl.vertical_align as u8)?;
                write_f32(&mut w, tl.rotation_deg)?;
            }
        }
    }

    // -- Cel data --
    let mut cel_count = 0u32;
    for &layer_id in &layer_order {
        for frame in 0..num_frames {
            if sprite.get_cel(layer_id, frame).is_some() {
                cel_count += 1;
            }
        }
    }
    write_u32(&mut w, cel_count)?;

    for (layer_idx, &layer_id) in layer_order.iter().enumerate() {
        for frame in 0..num_frames {
            if let Some(cel) = sprite.get_cel(layer_id, frame) {
                write_u32(&mut w, layer_idx as u32)?;
                write_u32(&mut w, frame)?;
                write_i32(&mut w, cel.position.x)?;
                write_i32(&mut w, cel.position.y)?;
                write_u8(&mut w, cel.opacity)?;

                let img = cel.image.read().unwrap();
                write_u32(&mut w, img.width())?;
                write_u32(&mut w, img.height())?;

                let compressed = compress_image(img.data())?;
                write_u32(&mut w, compressed.len() as u32)?;
                w.write_all(&compressed)?;
            }
        }
    }

    // -- Tag data --
    for tag in tags {
        write_u64(&mut w, tag.id.0)?;
        write_string(&mut w, &tag.name)?;
        write_u32(&mut w, tag.from_frame)?;
        write_u32(&mut w, tag.to_frame)?;
        write_u8(&mut w, tag_direction_to_u8(tag.direction))?;
        write_u8(&mut w, tag_color_to_u8(tag.color))?;
    }

    w.flush()?;
    Ok(w.into_inner())
}

// ---------------------------------------------------------------------------
// Import (handles v1 and v2)
// ---------------------------------------------------------------------------

/// Import a sprite from a .yoyo file (v1 or v2).
#[cfg(not(target_arch = "wasm32"))]
pub fn import_yoyo(path: &Path) -> IoResult<Sprite> {
    let data = std::fs::read(path)?;
    import_yoyo_from_bytes(&data)
}

/// Import a sprite from .yoyo bytes (v1, v2, or v3).
pub fn import_yoyo_from_bytes(data: &[u8]) -> IoResult<Sprite> {
    let mut r = std::io::Cursor::new(data);

    // Verify magic
    let mut magic = [0u8; 4];
    r.read_exact(&mut magic)?;
    if &magic != MAGIC {
        return Err(IoError::UnsupportedFormat("Not a valid .yoyo file".to_string()));
    }

    let version = read_u32(&mut r)?;
    if version > VERSION {
        return Err(IoError::UnsupportedFormat(format!(
            "File version {} is newer than supported version {}", version, VERSION
        )));
    }

    // -- Header --
    let width = read_u32(&mut r)?;
    let height = read_u32(&mut r)?;
    let color_mode = u8_to_color_mode(read_u8(&mut r)?);
    let num_layers = read_u32(&mut r)?;
    let num_frames = read_u32(&mut r)?;
    let num_tags = read_u32(&mut r)?;
    let active_frame = read_u32(&mut r)?;

    let mut sprite = Sprite::new(width, height, color_mode);

    // -- v2: Palette --
    // Track tileset IDs from file so we can map them when loading tilemap layers
    let mut loaded_tileset_ids: Vec<yoyopix_core::TilesetId> = Vec::new();

    if version >= 2 {
        let transparent_idx = read_u8(&mut r)?;

        let palette = sprite.palette_mut();
        if transparent_idx != 255 {
            palette.set_transparent_index(Some(transparent_idx));
        } else {
            palette.set_transparent_index(None);
        }

        // v3 added palette_size field before the 256 entries
        let palette_size = if version >= 3 {
            read_u16(&mut r)? as usize
        } else {
            256 // v2 assumed 256 but had a bug writing fewer
        };

        // Always read exactly 256 entries (both v2 and v3 write 256 on export)
        palette.resize(256);
        for i in 0..256u16 {
            let mut rgba = [0u8; 4];
            r.read_exact(&mut rgba)?;
            palette.set_color(i as u8, Rgba::new(rgba[0], rgba[1], rgba[2], rgba[3]));
        }

        // v3: trim palette to the stored size
        if version >= 3 {
            palette.resize(palette_size);
        }

        // -- v2: Tilesets --
        let num_tilesets = read_u32(&mut r)?;
        for _ in 0..num_tilesets {
            let ts_name = read_string(&mut r)?;
            let tile_w = read_u32(&mut r)?;
            let tile_h = read_u32(&mut r)?;
            let tile_count = read_u32(&mut r)?;

            let ts_id = sprite.add_tileset(&ts_name, tile_w, tile_h);
            loaded_tileset_ids.push(ts_id);

            // Read tile images (tile 0 is already created by add_tileset as empty)
            // Skip tile 0 from file, just read it to advance the reader
            for t in 0..tile_count {
                let comp_len = read_u32(&mut r)? as usize;
                if comp_len > 0 {
                    let mut compressed = vec![0u8; comp_len];
                    r.read_exact(&mut compressed)?;
                    let decompressed = decompress_image(&compressed)?;

                    if t == 0 {
                        // Tile 0 already exists (empty); overwrite if data differs
                        if let Some(ts) = sprite.get_tileset_mut(ts_id) {
                            if let Some(tile_img) = ts.get_tile_mut(0) {
                                let dst = tile_img.data_mut();
                                let copy_len = dst.len().min(decompressed.len());
                                dst[..copy_len].copy_from_slice(&decompressed[..copy_len]);
                            }
                        }
                    } else {
                        // Add new tile
                        let mut tile_img = Image::new(tile_w, tile_h, color_mode);
                        let dst = tile_img.data_mut();
                        let copy_len = dst.len().min(decompressed.len());
                        dst[..copy_len].copy_from_slice(&decompressed[..copy_len]);
                        if let Some(ts) = sprite.get_tileset_mut(ts_id) {
                            ts.add_tile(tile_img);
                        }
                    }
                } else if t > 0 {
                    // Empty compressed data for non-zero tile — add blank tile
                    let tile_img = Image::new(tile_w, tile_h, color_mode);
                    if let Some(ts) = sprite.get_tileset_mut(ts_id) {
                        ts.add_tile(tile_img);
                    }
                }
            }
        }
    }

    // -- Frame durations --
    let mut frame_durations = Vec::with_capacity(num_frames as usize);
    for _ in 0..num_frames {
        frame_durations.push(read_u32(&mut r)?);
    }

    for _ in 1..num_frames {
        sprite.add_frame();
    }

    for (frame, duration) in frame_durations.iter().enumerate() {
        if let Some(fd) = sprite.frame_data_mut(frame as u32) {
            fd.duration_ms = *duration;
        }
    }

    // -- Layer data --
    let mut layer_ids = Vec::with_capacity(num_layers as usize);

    // Remove the default layer first (use remove_layer_raw to bypass locked-layer check,
    // since Sprite::new() creates a locked "Background" layer that remove_layer() refuses to delete)
    let default_layers: Vec<_> = sprite.layer_order().clone();
    for lid in default_layers {
        sprite.remove_layer_raw(lid);
    }

    for _ in 0..num_layers {
        let layer_type = read_u8(&mut r)?;
        let layer_id_raw = read_u64(&mut r)?;
        let name = read_string(&mut r)?;
        let visible = read_u8(&mut r)? != 0;
        let editable = read_u8(&mut r)? != 0;
        let opacity = read_u8(&mut r)?;
        let blend_mode = u8_to_blend_mode(read_u8(&mut r)?);

        let layer_id = if layer_type == 2 && version >= 2 {
            // Tilemap layer
            let ts_index = read_u32(&mut r)? as usize;
            let grid_width = read_u32(&mut r)?;
            let grid_height = read_u32(&mut r)?;

            // Read grid data
            let grid_size = (grid_width as usize) * (grid_height as usize);
            let mut tiles = Vec::with_capacity(grid_size);
            for _ in 0..grid_size {
                tiles.push(read_u16(&mut r)?);
            }

            // Get the tileset ID
            let ts_id = if ts_index < loaded_tileset_ids.len() {
                loaded_tileset_ids[ts_index]
            } else {
                // Tileset not found — create a dummy one
                sprite.add_tileset("Unknown", 16, 16)
            };

            let lid = sprite.add_tilemap_layer(&name, ts_id);

            // Set the grid data
            if let Some(layer) = sprite.get_layer_mut(lid) {
                if let Layer::Tilemap(ref mut tm) = layer {
                    tm.grid_width = grid_width;
                    tm.grid_height = grid_height;
                    tm.tiles = tiles;
                }
            }

            lid
        } else if layer_type == 3 {
            // Text layer
            let text = read_string(&mut r)?;
            let pos_x = read_i32(&mut r)?;
            let pos_y = read_i32(&mut r)?;
            let font_name = read_string(&mut r)?;
            let font_data_len = read_u32(&mut r)? as usize;
            let font_data = if font_data_len > 0 {
                let mut fd = vec![0u8; font_data_len];
                r.read_exact(&mut fd)?;
                Some(fd)
            } else {
                None
            };
            let font_size = read_f32(&mut r)?;
            let color_r = read_u8(&mut r)?;
            let color_g = read_u8(&mut r)?;
            let color_b = read_u8(&mut r)?;
            let color_a = read_u8(&mut r)?;
            let bold = read_u8(&mut r)? != 0;
            let italic = read_u8(&mut r)? != 0;
            let fill_mode = read_u8(&mut r)? != 0;
            let stroke_width = read_u32(&mut r)?;
            let alignment_u8 = read_u8(&mut r)?;
            let letter_spacing = read_i32(&mut r)?;
            let line_height_multiplier = read_f32(&mut r)?;
            let anti_aliasing = read_u8(&mut r)? != 0;
            let box_width_raw = read_u32(&mut r)?;
            let box_width = if box_width_raw > 0 { Some(box_width_raw) } else { None };
            let vertical_align_u8 = read_u8(&mut r)?;
            let rotation_deg = read_f32(&mut r)?;

            let lid = sprite.add_text_layer(&name, pos_x, pos_y);
            if let Some(Layer::Text(ref mut tl)) = sprite.get_layer_mut(lid) {
                tl.text = text;
                tl.font_name = font_name;
                tl.font_data = font_data;
                tl.font_size = font_size;
                tl.color = yoyopix_core::Rgba::new(color_r, color_g, color_b, color_a);
                tl.bold = bold;
                tl.italic = italic;
                tl.fill_mode = fill_mode;
                tl.stroke_width = stroke_width;
                tl.alignment = match alignment_u8 {
                    1 => yoyopix_core::TextAlignment::Center,
                    2 => yoyopix_core::TextAlignment::Right,
                    _ => yoyopix_core::TextAlignment::Left,
                };
                tl.letter_spacing = letter_spacing;
                tl.line_height_multiplier = line_height_multiplier;
                tl.anti_aliasing = anti_aliasing;
                tl.box_width = box_width;
                tl.vertical_align = match vertical_align_u8 {
                    1 => yoyopix_core::VerticalAlign::Middle,
                    2 => yoyopix_core::VerticalAlign::Bottom,
                    _ => yoyopix_core::VerticalAlign::Top,
                };
                tl.rotation_deg = rotation_deg;
            }
            lid
        } else {
            // Image layer (or group loaded as image for compatibility)
            sprite.add_image_layer(name.clone())
        };

        // Set layer properties
        if let Some(layer) = sprite.get_layer_mut(layer_id) {
            let common = layer.common_mut();
            common.visible = visible;
            common.editable = editable;
            common.opacity = opacity;
            common.blend_mode = blend_mode;
        }

        layer_ids.push((LayerId(layer_id_raw), layer_id));
    }

    // -- Cel data --
    let cel_count = read_u32(&mut r)?;
    for _ in 0..cel_count {
        let layer_idx = read_u32(&mut r)? as usize;
        let frame = read_u32(&mut r)?;
        let pos_x = read_i32(&mut r)?;
        let pos_y = read_i32(&mut r)?;
        let cel_opacity = read_u8(&mut r)?;
        let img_width = read_u32(&mut r)?;
        let img_height = read_u32(&mut r)?;
        let compressed_len = read_u32(&mut r)? as usize;

        let mut compressed = vec![0u8; compressed_len];
        r.read_exact(&mut compressed)?;

        let image_data = decompress_image(&compressed)?;

        if layer_idx < layer_ids.len() {
            let (_, actual_layer_id) = layer_ids[layer_idx];

            let mut image = Image::new(img_width, img_height, color_mode);
            let data = image.data_mut();
            let copy_len = data.len().min(image_data.len());
            data[..copy_len].copy_from_slice(&image_data[..copy_len]);

            sprite.ensure_cel(actual_layer_id, frame);
            if let Some(cel) = sprite.get_cel_mut(actual_layer_id, frame) {
                cel.position.x = pos_x;
                cel.position.y = pos_y;
                cel.opacity = cel_opacity;
                *cel.image.write().unwrap() = image;
            }
        }
    }

    // -- Tag data --
    for _ in 0..num_tags {
        let _tag_id_raw = read_u64(&mut r)?;
        let name = read_string(&mut r)?;
        let from_frame = read_u32(&mut r)?;
        let to_frame = read_u32(&mut r)?;
        let direction = u8_to_tag_direction(read_u8(&mut r)?);
        let color = u8_to_tag_color(read_u8(&mut r)?);

        let tag_id = sprite.add_tag(name, from_frame, to_frame);
        if let Some(tag) = sprite.get_tag_mut(tag_id) {
            tag.direction = direction;
            tag.color = color;
        }
    }

    // Set active frame
    sprite.set_active_frame(active_frame.min(num_frames.saturating_sub(1)));

    // Set active layer to first layer if available
    if let Some((_, lid)) = layer_ids.first() {
        sprite.set_active_layer(*lid);
    }

    Ok(sprite)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yoyo_roundtrip_default_sprite() {
        // Default sprite has a 16-entry palette — this was the root cause of
        // the v2 export/import mismatch. Verify the round-trip works.
        let sprite = Sprite::new(32, 32, ColorMode::Rgba);
        let bytes = export_yoyo_to_bytes(&sprite).expect("export failed");
        assert!(bytes.len() > 1000, "exported file should be >1000 bytes (got {})", bytes.len());
        let imported = import_yoyo_from_bytes(&bytes).expect("import failed");
        assert_eq!(imported.width(), 32);
        assert_eq!(imported.height(), 32);
        assert_eq!(imported.palette().len(), sprite.palette().len());
    }

    #[test]
    fn yoyo_roundtrip_small_palette() {
        // Palette with just 2 entries should still round-trip correctly.
        let mut sprite = Sprite::new(16, 16, ColorMode::Rgba);
        sprite.palette_mut().resize(2);
        sprite.palette_mut().set_color(0, Rgba::BLACK);
        sprite.palette_mut().set_color(1, Rgba::WHITE);

        let bytes = export_yoyo_to_bytes(&sprite).expect("export failed");
        let imported = import_yoyo_from_bytes(&bytes).expect("import failed");
        assert_eq!(imported.palette().len(), 2);
        assert_eq!(imported.palette().get_color(0), Rgba::BLACK);
        assert_eq!(imported.palette().get_color(1), Rgba::WHITE);
    }
}
