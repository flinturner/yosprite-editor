//! Aseprite (.ase / .aseprite) file importer.
//!
//! Implements read-only import of the Aseprite binary format.
//! Reference: <https://github.com/aseprite/aseprite/blob/main/docs/ase-file-specs.md>

use std::collections::HashMap;
use std::io::{Cursor, Read as IoRead};
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;

use flate2::read::ZlibDecoder;
use yoyopix_core::{
    BlendMode, ColorMode, Image, Rgba, Sprite,
    tag::TagDirection,
    types::Point,
};

// ---------------------------------------------------------------------------
// Constants
// ---------------------------------------------------------------------------

const HEADER_SIZE: usize = 128;
const HEADER_MAGIC: u16 = 0xA5E0;
const FRAME_MAGIC: u16 = 0xF1FA;

const CHUNK_LAYER: u16 = 0x2004;
const CHUNK_CEL: u16 = 0x2005;
const CHUNK_PALETTE: u16 = 0x2019;
const CHUNK_TAGS: u16 = 0x2018;
const CHUNK_OLD_PALETTE_1: u16 = 0x0004;
const CHUNK_OLD_PALETTE_2: u16 = 0x0011;

const CEL_RAW: u16 = 0;
const CEL_LINKED: u16 = 1;
const CEL_COMPRESSED: u16 = 2;

const LAYER_TYPE_IMAGE: u16 = 0;
// const LAYER_TYPE_GROUP: u16 = 1;

const LAYER_FLAG_VISIBLE: u16 = 1;
const LAYER_FLAG_EDITABLE: u16 = 2;

// ---------------------------------------------------------------------------
// Tiny little-endian reader
// ---------------------------------------------------------------------------

struct LeReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> LeReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    fn skip(&mut self, n: usize) {
        self.pos = (self.pos + n).min(self.data.len());
    }

    fn read_bytes(&mut self, n: usize) -> crate::IoResult<&'a [u8]> {
        if self.pos + n > self.data.len() {
            return Err(crate::IoError::UnsupportedFormat(
                "Unexpected end of ASE data".into(),
            ));
        }
        let slice = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(slice)
    }

    fn u8(&mut self) -> crate::IoResult<u8> {
        Ok(self.read_bytes(1)?[0])
    }

    fn u16(&mut self) -> crate::IoResult<u16> {
        let b = self.read_bytes(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn i16(&mut self) -> crate::IoResult<i16> {
        let b = self.read_bytes(2)?;
        Ok(i16::from_le_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> crate::IoResult<u32> {
        let b = self.read_bytes(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// Read an ASE string: u16 length then UTF-8 bytes.
    fn string(&mut self) -> crate::IoResult<String> {
        let len = self.u16()? as usize;
        let bytes = self.read_bytes(len)?;
        Ok(String::from_utf8_lossy(bytes).into_owned())
    }
}

// ---------------------------------------------------------------------------
// Intermediate types collected during parsing
// ---------------------------------------------------------------------------

struct AseLayerInfo {
    name: String,
    flags: u16,
    layer_type: u16,
    blend_mode: u16,
    opacity: u8,
}

struct AseCelInfo {
    layer_index: u16,
    x: i16,
    y: i16,
    opacity: u8,
    width: u32,
    height: u32,
    pixels: Vec<u8>, // raw pixel data in file's color depth
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/// Import an Aseprite `.ase` / `.aseprite` file and return a `Sprite`.
#[cfg(not(target_arch = "wasm32"))]
pub fn import_ase(path: &Path) -> crate::IoResult<Sprite> {
    let data = std::fs::read(path)?;
    import_ase_from_bytes(&data)
}

/// Parse from an in-memory buffer.
pub fn import_ase_from_bytes(data: &[u8]) -> crate::IoResult<Sprite> {
    if data.len() < HEADER_SIZE {
        return Err(crate::IoError::UnsupportedFormat(
            "File too small for ASE header".into(),
        ));
    }

    // -- Header ---------------------------------------------------------------
    let mut r = LeReader::new(data);

    let _file_size = r.u32()?;
    let magic = r.u16()?;
    if magic != HEADER_MAGIC {
        return Err(crate::IoError::UnsupportedFormat(format!(
            "Bad ASE magic: 0x{magic:04X}"
        )));
    }

    let num_frames = r.u16()? as u32;
    let width = r.u16()? as u32;
    let height = r.u16()? as u32;
    let color_depth = r.u16()?;
    let _flags = r.u32()?;
    let _speed = r.u16()?;

    // bytes 22..28 are reserved / zero
    r.skip(6);

    let transparent_index = r.u8()?; // offset 28

    // skip to offset 32
    r.skip(3);

    let num_colors_raw = r.u16()?; // offset 32
    let _num_colors = if num_colors_raw == 0 { 256u16 } else { num_colors_raw };

    // skip rest of header (offset 34 -> 128)
    r.skip(HEADER_SIZE - 34);

    let (color_mode, bpp) = match color_depth {
        32 => (ColorMode::Rgba, 4usize),
        16 => (ColorMode::Grayscale, 2usize),
        8 => (ColorMode::Indexed, 1usize),
        other => {
            return Err(crate::IoError::UnsupportedFormat(format!(
                "Unsupported ASE color depth: {other}"
            )));
        }
    };

    // -- Create sprite --------------------------------------------------------
    let mut sprite = Sprite::new(width, height, ColorMode::Rgba);
    // The sprite starts with 1 frame and 1 "Background" layer.
    // We'll set the real color mode after building.
    sprite.set_color_mode_raw(color_mode);

    // Set transparent index for indexed mode
    if color_mode == ColorMode::Indexed {
        sprite.palette_mut().set_transparent_index(Some(transparent_index));
    }

    // Collect layer info across all frames.
    let mut ase_layers: Vec<AseLayerInfo> = Vec::new();

    // Per-frame, per-layer cels: frame_index -> Vec<AseCelInfo>
    // We process frame by frame, but need to collect cels to apply after layers are known.
    let mut frame_cels: Vec<Vec<AseCelInfo>> = Vec::new();
    let mut frame_durations: Vec<u32> = Vec::new();

    // Tags are collected from the first TAGS chunk we encounter.
    let mut tags: Vec<(String, u16, u16, u8)> = Vec::new(); // (name, from, to, direction)

    // -- Parse frames ---------------------------------------------------------
    for _frame_idx in 0..num_frames {
        if r.remaining() < 16 {
            break;
        }

        let frame_bytes = r.u32()? as usize;
        let frame_start = r.pos - 4; // inclusive of the frame_bytes field itself
        let frame_end = frame_start + frame_bytes;

        let frame_magic = r.u16()?;
        if frame_magic != FRAME_MAGIC {
            // Skip corrupted frame
            r.pos = frame_end.min(data.len());
            frame_cels.push(Vec::new());
            frame_durations.push(100);
            continue;
        }

        let old_num_chunks = r.u16()?;
        let frame_duration = r.u16()? as u32;
        r.skip(2); // reserved
        let new_num_chunks = r.u32()?;
        let num_chunks = if new_num_chunks != 0 {
            new_num_chunks
        } else {
            old_num_chunks as u32
        };

        frame_durations.push(frame_duration);
        let mut cels: Vec<AseCelInfo> = Vec::new();

        // -- Parse chunks -----------------------------------------------------
        for _chunk_idx in 0..num_chunks {
            if r.pos + 6 > frame_end.min(data.len()) {
                break;
            }
            let chunk_size = r.u32()? as usize;
            let chunk_type = r.u16()?;
            let chunk_data_start = r.pos;
            let chunk_data_end = (chunk_data_start + chunk_size.saturating_sub(6)).min(data.len());

            match chunk_type {
                CHUNK_LAYER => {
                    if let Err(_) = parse_layer_chunk(&mut r, &mut ase_layers) {
                        // skip on error
                    }
                }
                CHUNK_CEL => {
                    match parse_cel_chunk(&mut r, chunk_data_end, bpp, width, height) {
                        Ok(Some(cel)) => cels.push(cel),
                        _ => {} // skip
                    }
                }
                CHUNK_PALETTE => {
                    if let Err(_) = parse_palette_chunk(&mut r, &mut sprite) {
                        // skip on error
                    }
                }
                CHUNK_TAGS => {
                    if tags.is_empty() {
                        if let Err(_) = parse_tags_chunk(&mut r, &mut tags) {
                            // skip on error
                        }
                    }
                }
                CHUNK_OLD_PALETTE_1 | CHUNK_OLD_PALETTE_2 => {
                    // Legacy palette chunks - skip
                }
                _ => {
                    // Unknown chunk type - skip
                }
            }

            // Advance to end of chunk regardless of how much we read
            r.pos = chunk_data_end;
        }

        frame_cels.push(cels);

        // Ensure we're at the frame boundary
        r.pos = frame_end.min(data.len());
    }

    // -- Build layers in sprite -----------------------------------------------
    // The default sprite has 1 layer ("Background") and 1 frame.
    // We need to remove that default layer and add the ASE layers instead.

    // First, add the required number of frames (sprite starts with 1)
    for _ in 1..num_frames {
        sprite.add_frame();
    }

    // Set frame durations
    for (i, &dur) in frame_durations.iter().enumerate() {
        if let Some(fd) = sprite.frame_data_mut(i as u32) {
            fd.duration_ms = dur;
        }
    }

    // Remove default layer(s) and add ASE layers
    // First, collect only image layers from the ASE file
    let image_layer_indices: Vec<usize> = ase_layers
        .iter()
        .enumerate()
        .filter(|(_, l)| l.layer_type == LAYER_TYPE_IMAGE)
        .map(|(i, _)| i)
        .collect();

    // Add ASE image layers (we add them in order; they go bottom-to-top in ASE)
    let mut layer_index_to_id: HashMap<usize, yoyopix_core::types::LayerId> = HashMap::new();

    for &idx in &image_layer_indices {
        let info = &ase_layers[idx];
        let layer_id = sprite.add_image_layer(&info.name);
        layer_index_to_id.insert(idx, layer_id);

        // Set layer properties
        if let Some(layer) = sprite.get_layer_mut(layer_id) {
            let common = layer.common_mut();
            common.visible = (info.flags & LAYER_FLAG_VISIBLE) != 0;
            common.editable = (info.flags & LAYER_FLAG_EDITABLE) != 0;
            common.opacity = info.opacity;
            common.blend_mode = ase_blend_mode(info.blend_mode);
        }
    }

    // Remove the original default "Background" layer
    let original_layers = sprite.layer_order();
    if let Some(&first_id) = original_layers.first() {
        // Only remove if we actually added ASE layers
        if !image_layer_indices.is_empty() {
            // Check it's not one of our imported layers
            if !layer_index_to_id.values().any(|&id| id == first_id) {
                sprite.remove_layer(first_id);
            }
        }
    }

    // Set active layer to the first imported layer
    if let Some(&first_idx) = image_layer_indices.first() {
        if let Some(&id) = layer_index_to_id.get(&first_idx) {
            sprite.set_active_layer(id);
        }
    }
    sprite.set_active_frame(0);

    // -- Place cels -----------------------------------------------------------
    for (frame_idx, cels) in frame_cels.iter().enumerate() {
        let frame = frame_idx as u32;
        for cel in cels {
            let layer_idx = cel.layer_index as usize;
            let Some(&layer_id) = layer_index_to_id.get(&layer_idx) else {
                continue; // cel references a non-image layer (group, etc.) — skip
            };

            // Ensure cel exists (creates transparent image at sprite dimensions)
            sprite.ensure_cel(layer_id, frame);

            if let Some(sprite_cel) = sprite.get_cel_mut(layer_id, frame) {
                sprite_cel.position = Point {
                    x: cel.x as i32,
                    y: cel.y as i32,
                };
                sprite_cel.opacity = cel.opacity;

                // Write pixel data into the cel's image
                let cel_image = Image::new(cel.width, cel.height, color_mode);
                {
                    let mut img_guard = sprite_cel.image.write().unwrap();
                    // Replace with correctly-sized image, then copy data
                    *img_guard = cel_image;
                    let dest = img_guard.data_mut();
                    let src = &cel.pixels;
                    let copy_len = dest.len().min(src.len());
                    dest[..copy_len].copy_from_slice(&src[..copy_len]);
                }
            }
        }
    }

    // -- Apply tags -----------------------------------------------------------
    for (name, from, to, direction) in &tags {
        let tag_id = sprite.add_tag(name, *from as u32, *to as u32);
        if let Some(tag) = sprite.get_tag_mut(tag_id) {
            tag.direction = match direction {
                1 => TagDirection::Reverse,
                2 => TagDirection::PingPong,
                _ => TagDirection::Forward,
            };
        }
    }

    Ok(sprite)
}

// ---------------------------------------------------------------------------
// Chunk parsers
// ---------------------------------------------------------------------------

fn parse_layer_chunk(r: &mut LeReader, layers: &mut Vec<AseLayerInfo>) -> crate::IoResult<()> {
    let flags = r.u16()?;
    let layer_type = r.u16()?;
    let _child_level = r.u16()?;
    let _default_w = r.u16()?;
    let _default_h = r.u16()?;
    let blend_mode = r.u16()?;
    let opacity = r.u8()?;
    r.skip(3); // reserved
    let name = r.string()?;

    layers.push(AseLayerInfo {
        name,
        flags,
        layer_type,
        blend_mode,
        opacity,
    });

    Ok(())
}

fn parse_cel_chunk(
    r: &mut LeReader,
    chunk_end: usize,
    bpp: usize,
    _sprite_w: u32,
    _sprite_h: u32,
) -> crate::IoResult<Option<AseCelInfo>> {
    let layer_index = r.u16()?;
    let x = r.i16()?;
    let y = r.i16()?;
    let opacity = r.u8()?;
    let cel_type = r.u16()?;
    r.skip(7); // reserved

    match cel_type {
        CEL_RAW => {
            let w = r.u16()? as u32;
            let h = r.u16()? as u32;
            let pixel_count = (w as usize) * (h as usize) * bpp;
            let pixels = r.read_bytes(pixel_count)?.to_vec();
            Ok(Some(AseCelInfo {
                layer_index,
                x,
                y,
                opacity,
                width: w,
                height: h,
                pixels,
            }))
        }
        CEL_LINKED => {
            // Linked cel references a previous frame's cel.
            // For simplicity, skip these — the cel slot stays transparent.
            let _linked_frame = r.u16()?;
            Ok(None)
        }
        CEL_COMPRESSED => {
            let w = r.u16()? as u32;
            let h = r.u16()? as u32;
            let compressed_len = chunk_end.saturating_sub(r.pos);
            let compressed = r.read_bytes(compressed_len)?;

            let expected = (w as usize) * (h as usize) * bpp;
            let mut pixels = Vec::with_capacity(expected);
            let mut decoder = ZlibDecoder::new(Cursor::new(compressed));
            decoder.read_to_end(&mut pixels).map_err(|e| {
                crate::IoError::UnsupportedFormat(format!("Zlib decompression failed: {e}"))
            })?;

            // Truncate or zero-pad to exact expected size
            pixels.resize(expected, 0);

            Ok(Some(AseCelInfo {
                layer_index,
                x,
                y,
                opacity,
                width: w,
                height: h,
                pixels,
            }))
        }
        _ => {
            // Unknown cel type — skip
            Ok(None)
        }
    }
}

fn parse_palette_chunk(r: &mut LeReader, sprite: &mut Sprite) -> crate::IoResult<()> {
    let num_entries = r.u32()?;
    let first_index = r.u32()?;
    let _last_index = r.u32()?;
    r.skip(8); // reserved

    let palette = sprite.palette_mut();

    for i in 0..num_entries {
        let entry_flags = r.u16()?;
        let red = r.u8()?;
        let green = r.u8()?;
        let blue = r.u8()?;
        let alpha = r.u8()?;

        let idx = first_index + i;
        if idx < 256 {
            palette.set_color(
                idx as u8,
                Rgba {
                    r: red,
                    g: green,
                    b: blue,
                    a: alpha,
                },
            );
        }

        // If the entry has a name string, skip it
        if (entry_flags & 1) != 0 {
            let _name = r.string()?;
        }
    }

    Ok(())
}

fn parse_tags_chunk(
    r: &mut LeReader,
    tags: &mut Vec<(String, u16, u16, u8)>,
) -> crate::IoResult<()> {
    let num_tags = r.u16()?;
    r.skip(8); // reserved

    for _ in 0..num_tags {
        let from = r.u16()?;
        let to = r.u16()?;
        let direction = r.u8()?;
        let repeat = r.u8()?;
        let _ = repeat; // we don't use repeat count
        r.skip(6); // reserved
        let _tag_color_r = r.u8()?; // deprecated tag color
        r.skip(3); // rest of deprecated color + extra
        let name = r.string()?;

        tags.push((name, from, to, direction));
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Blend mode mapping
// ---------------------------------------------------------------------------

/// Map Aseprite blend mode index to our `BlendMode`.
fn ase_blend_mode(mode: u16) -> BlendMode {
    match mode {
        0 => BlendMode::Normal,
        1 => BlendMode::Multiply,
        2 => BlendMode::Screen,
        3 => BlendMode::Overlay,
        4 => BlendMode::Darken,
        5 => BlendMode::Lighten,
        6 => BlendMode::ColorDodge,
        7 => BlendMode::ColorBurn,
        8 => BlendMode::HardLight,
        9 => BlendMode::SoftLight,
        10 => BlendMode::Difference,
        11 => BlendMode::Exclusion,
        12 => BlendMode::HslHue,
        13 => BlendMode::HslSaturation,
        14 => BlendMode::HslColor,
        15 => BlendMode::HslLuminosity,
        16 => BlendMode::Addition,
        17 => BlendMode::Subtract,
        18 => BlendMode::Divide,
        _ => BlendMode::Normal,
    }
}
