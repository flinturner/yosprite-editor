use yoyopix_core::{Image, Layer, LayerId, Sprite};
use yoyopix_render::{composite_frame_for_export, composite_frame_layers};
use crate::IoResult;

// ── Legacy type (kept for backward compat) ──────────────────────────

/// Sprite sheet layout options (legacy API).
pub enum SheetLayout {
    HorizontalStrip,
    Grid { columns: u32 },
}

// ── New config enums ────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SheetType {
    HorizontalStrip,
    VerticalStrip,
    ByRows,
    ByColumns,
    Packed,
}

impl SheetType {
    pub fn label(&self) -> &'static str {
        match self {
            SheetType::HorizontalStrip => "Horizontal Strip",
            SheetType::VerticalStrip => "Vertical Strip",
            SheetType::ByRows => "By Rows",
            SheetType::ByColumns => "By Columns",
            SheetType::Packed => "Packed",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SheetConstraint {
    None,
    FixedColumns(u32),
    FixedWidth(u32),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SheetSource {
    Sprite,
    SpriteGrid,
    Tilesets,
}

impl SheetSource {
    pub fn label(&self) -> &'static str {
        match self {
            SheetSource::Sprite => "Sprite",
            SheetSource::SpriteGrid => "Sprite Grid",
            SheetSource::Tilesets => "Tilesets",
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum SheetLayerSelection {
    VisibleLayers,
    SelectedLayers,
    SingleLayer(LayerId),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SheetFrameSelection {
    AllFrames,
    SelectedFrames,
}

impl SheetFrameSelection {
    pub fn label(&self) -> &'static str {
        match self {
            SheetFrameSelection::AllFrames => "All frames",
            SheetFrameSelection::SelectedFrames => "Selected frames",
        }
    }
}

/// Full configuration for sprite sheet export.
#[derive(Clone, Debug)]
pub struct SpriteSheetConfig {
    pub sheet_type: SheetType,
    pub constraint: SheetConstraint,
    pub merge_duplicates: bool,
    pub ignore_empty: bool,
    pub source: SheetSource,
    pub layer_selection: SheetLayerSelection,
    pub split_layers: bool,
    pub frame_selection: SheetFrameSelection,
    pub split_tags: bool,
    pub border_padding: u32,
    pub spacing: u32,
    pub inner_padding: u32,
    pub trim_sprite: bool,
    pub trim_cels: bool,
    pub extrude: bool,
}

impl Default for SpriteSheetConfig {
    fn default() -> Self {
        Self {
            sheet_type: SheetType::HorizontalStrip,
            constraint: SheetConstraint::None,
            merge_duplicates: false,
            ignore_empty: false,
            source: SheetSource::Sprite,
            layer_selection: SheetLayerSelection::VisibleLayers,
            split_layers: false,
            frame_selection: SheetFrameSelection::AllFrames,
            split_tags: false,
            border_padding: 0,
            spacing: 0,
            inner_padding: 0,
            trim_sprite: false,
            trim_cels: false,
            extrude: false,
        }
    }
}

// ── JSON metadata structs (Aseprite-compatible) ─────────────────────

#[derive(serde::Serialize)]
struct SheetMeta {
    frames: Vec<FrameMeta>,
    meta: MetaInfo,
}

#[derive(serde::Serialize)]
struct FrameMeta {
    filename: String,
    frame: RectMeta,
    rotated: bool,
    trimmed: bool,
    #[serde(rename = "spriteSourceSize")]
    sprite_source_size: RectMeta,
    #[serde(rename = "sourceSize")]
    source_size: SizeMeta,
    duration: u32,
}

#[derive(serde::Serialize)]
struct RectMeta {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
}

#[derive(serde::Serialize)]
struct SizeMeta {
    w: u32,
    h: u32,
}

#[derive(serde::Serialize)]
struct MetaInfo {
    app: String,
    version: String,
    image: String,
    size: SizeMeta,
    scale: String,
}

// ── Internal cell representation ────────────────────────────────────

struct Cell {
    image: Image,
    frame_idx: u32,
    // Trim offsets (position of trimmed region within original cell)
    trim_x: u32,
    trim_y: u32,
    original_w: u32,
    original_h: u32,
    trimmed: bool,
    duration: u32,
}

// ── Legacy export function (backward compat) ────────────────────────

/// Export a sprite sheet as PNG bytes + JSON string (legacy API).
pub fn export_sprite_sheet_to_bytes(
    sprite: &Sprite,
    layout: SheetLayout,
    image_filename: &str,
) -> IoResult<(Vec<u8>, String)> {
    let config = match layout {
        SheetLayout::HorizontalStrip => SpriteSheetConfig {
            sheet_type: SheetType::HorizontalStrip,
            ..Default::default()
        },
        SheetLayout::Grid { columns } => SpriteSheetConfig {
            sheet_type: SheetType::ByRows,
            constraint: SheetConstraint::FixedColumns(columns),
            ..Default::default()
        },
    };
    export_sprite_sheet_configured(sprite, &config, image_filename, None, None)
}

/// Export a sprite as a sprite sheet PNG + JSON metadata files.
#[cfg(not(target_arch = "wasm32"))]
pub fn export_sprite_sheet(
    sprite: &Sprite,
    path: &std::path::Path,
    layout: SheetLayout,
) -> IoResult<()> {
    let image_filename = path.file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "sheet.png".to_string());

    let (png_bytes, json) = export_sprite_sheet_to_bytes(sprite, layout, &image_filename)?;

    if png_bytes.is_empty() {
        return Ok(());
    }

    std::fs::write(path, png_bytes)?;
    let json_path = path.with_extension("json");
    std::fs::write(&json_path, json)?;

    Ok(())
}

// ── New configurable export ─────────────────────────────────────────

/// Export a sprite sheet with full configuration. Returns (PNG bytes, JSON string).
pub fn export_sprite_sheet_configured(
    sprite: &Sprite,
    config: &SpriteSheetConfig,
    image_filename: &str,
    active_layer_id: Option<LayerId>,
    active_frame: Option<u32>,
) -> IoResult<(Vec<u8>, String)> {
    let fw = sprite.width();
    let fh = sprite.height();
    let num_frames = sprite.num_frames();

    if num_frames == 0 {
        return Ok((Vec::new(), String::new()));
    }

    // 1. Collect frame indices
    let frame_indices: Vec<u32> = match config.frame_selection {
        SheetFrameSelection::AllFrames => (0..num_frames).collect(),
        SheetFrameSelection::SelectedFrames => {
            vec![active_frame.unwrap_or(0)]
        }
    };

    // 2. Collect layer IDs for filtering
    let layer_ids: Vec<LayerId> = match &config.layer_selection {
        SheetLayerSelection::VisibleLayers => {
            sprite.layer_order().into_iter().filter(|id| {
                if let Some(layer) = sprite.get_layer(*id) {
                    layer.is_visible() && matches!(layer, Layer::Image(_) | Layer::Tilemap(_))
                } else {
                    false
                }
            }).collect()
        }
        SheetLayerSelection::SelectedLayers => {
            if let Some(id) = active_layer_id {
                vec![id]
            } else {
                sprite.layer_order().into_iter().filter(|id| {
                    matches!(sprite.get_layer(*id), Some(Layer::Image(_)))
                }).collect()
            }
        }
        SheetLayerSelection::SingleLayer(id) => vec![*id],
    };

    let use_all_visible = matches!(config.layer_selection, SheetLayerSelection::VisibleLayers);

    // 3. Build cells
    let mut cells: Vec<Cell> = Vec::new();

    if config.split_layers {
        // One cell per (layer, frame) pair
        for &lid in &layer_ids {
            for &fi in &frame_indices {
                let img = composite_frame_layers(sprite, fi, &[lid]);
                let duration = sprite.frame_data(fi).map(|fd| fd.duration_ms).unwrap_or(100);
                cells.push(Cell {
                    image: img, frame_idx: fi,
                    trim_x: 0, trim_y: 0, original_w: fw, original_h: fh,
                    trimmed: false, duration,
                });
            }
        }
    } else {
        // One cell per frame
        for &fi in &frame_indices {
            let img = if use_all_visible {
                composite_frame_for_export(sprite, fi)
            } else {
                composite_frame_layers(sprite, fi, &layer_ids)
            };
            let duration = sprite.frame_data(fi).map(|fd| fd.duration_ms).unwrap_or(100);
            cells.push(Cell {
                image: img, frame_idx: fi,
                trim_x: 0, trim_y: 0, original_w: fw, original_h: fh,
                trimmed: false, duration,
            });
        }
    }

    // 4. Trim cels
    if config.trim_cels {
        for cell in &mut cells {
            if let Some((min_x, min_y, max_x, max_y)) = cell.image.opaque_bounds() {
                let cw = max_x - min_x + 1;
                let ch = max_y - min_y + 1;
                cell.image = cell.image.crop(min_x, min_y, cw, ch);
                cell.trim_x = min_x;
                cell.trim_y = min_y;
                cell.trimmed = true;
            }
        }
    }

    // 5. Ignore empty
    if config.ignore_empty {
        cells.retain(|cell| cell.image.opaque_bounds().is_some());
    }

    // 6. Merge duplicates
    if config.merge_duplicates {
        let mut unique_indices: Vec<usize> = Vec::new();
        for i in 0..cells.len() {
            let is_dup = unique_indices.iter().any(|&j| cells[i].image.data() == cells[j].image.data());
            if !is_dup {
                unique_indices.push(i);
            }
        }
        let mut new_cells = Vec::new();
        for idx in unique_indices {
            new_cells.push(std::mem::replace(&mut cells[idx], Cell {
                image: Image::new(1, 1, yoyopix_core::ColorMode::Rgba),
                frame_idx: 0, trim_x: 0, trim_y: 0,
                original_w: 0, original_h: 0, trimmed: false, duration: 0,
            }));
        }
        cells = new_cells;
    }

    let num_cells = cells.len() as u32;
    if num_cells == 0 {
        return Ok((Vec::new(), String::new()));
    }

    // 7. Compute cell size (max across all cells + inner padding)
    let max_cell_w = cells.iter().map(|c| c.image.width()).max().unwrap_or(fw);
    let max_cell_h = cells.iter().map(|c| c.image.height()).max().unwrap_or(fh);
    let cell_w = max_cell_w + config.inner_padding * 2;
    let cell_h = max_cell_h + config.inner_padding * 2;

    // 8. Compute layout (cols, rows)
    let (cols, rows) = compute_layout(config, num_cells, cell_w);

    // 9. Compute sheet dimensions
    let extrude_px = if config.extrude { 2 } else { 0 }; // 1px on each side
    let eff_cell_w = cell_w + extrude_px;
    let eff_cell_h = cell_h + extrude_px;

    let sheet_w = config.border_padding * 2
        + cols * eff_cell_w
        + if cols > 1 { (cols - 1) * config.spacing } else { 0 };
    let sheet_h = config.border_padding * 2
        + rows * eff_cell_h
        + if rows > 1 { (rows - 1) * config.spacing } else { 0 };

    // 10. Blit cells onto sheet
    let mut sheet_data = vec![0u8; (sheet_w * sheet_h * 4) as usize];
    let mut frame_metas = Vec::with_capacity(cells.len());

    for (i, cell) in cells.iter().enumerate() {
        let i = i as u32;
        let col = i % cols;
        let row = i / cols;

        let cell_ox = config.border_padding + col * (eff_cell_w + config.spacing);
        let cell_oy = config.border_padding + row * (eff_cell_h + config.spacing);

        // Position of the image within the cell (centered in inner padding)
        let img_ox = cell_ox + config.inner_padding + if config.extrude { 1 } else { 0 };
        let img_oy = cell_oy + config.inner_padding + if config.extrude { 1 } else { 0 };

        let raw = cell.image.data();
        let iw = cell.image.width();
        let ih = cell.image.height();

        for y in 0..ih {
            let src_start = (y * iw * 4) as usize;
            let src_end = src_start + (iw * 4) as usize;
            let dy = img_oy + y;
            let dx = img_ox;
            let dst_start = ((dy * sheet_w + dx) * 4) as usize;
            let dst_end = dst_start + (iw * 4) as usize;

            if src_end <= raw.len() && dst_end <= sheet_data.len() {
                sheet_data[dst_start..dst_end].copy_from_slice(&raw[src_start..src_end]);
            }
        }

        // 11. Extrude: duplicate edge pixels 1px outward
        if config.extrude && iw > 0 && ih > 0 {
            extrude_edges(&mut sheet_data, sheet_w, img_ox, img_oy, iw, ih);
        }

        let duration = cell.duration;
        let filename = format!("frame_{}.png", cell.frame_idx);
        frame_metas.push(FrameMeta {
            filename,
            frame: RectMeta {
                x: cell_ox, y: cell_oy,
                w: eff_cell_w, h: eff_cell_h,
            },
            rotated: false,
            trimmed: cell.trimmed,
            sprite_source_size: RectMeta {
                x: cell.trim_x, y: cell.trim_y,
                w: cell.image.width(), h: cell.image.height(),
            },
            source_size: SizeMeta { w: cell.original_w, h: cell.original_h },
            duration,
        });
    }

    // 12. Trim sheet
    let (final_data, final_w, final_h) = if config.trim_sprite {
        let temp = Image::from_rgba_data(sheet_w, sheet_h, sheet_data);
        if let Some((min_x, min_y, max_x, max_y)) = temp.opaque_bounds() {
            let tw = max_x - min_x + 1;
            let th = max_y - min_y + 1;
            let cropped = temp.crop(min_x, min_y, tw, th);
            (cropped.data().to_vec(), tw, th)
        } else {
            (temp.data().to_vec(), sheet_w, sheet_h)
        }
    } else {
        (sheet_data, sheet_w, sheet_h)
    };

    // 13. Encode PNG
    let img_buf = image::RgbaImage::from_raw(final_w, final_h, final_data).unwrap();
    let mut png_buf = std::io::Cursor::new(Vec::new());
    img_buf.write_to(&mut png_buf, image::ImageFormat::Png)?;

    // 14. Build JSON metadata
    let meta = SheetMeta {
        frames: frame_metas,
        meta: MetaInfo {
            app: "YoSprite".to_string(),
            version: "0.1.0".to_string(),
            image: image_filename.to_string(),
            size: SizeMeta { w: final_w, h: final_h },
            scale: "1".to_string(),
        },
    };

    let json = serde_json::to_string_pretty(&meta)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;

    Ok((png_buf.into_inner(), json))
}

// ── Helpers ─────────────────────────────────────────────────────────

fn compute_layout(config: &SpriteSheetConfig, num_cells: u32, cell_w: u32) -> (u32, u32) {
    match config.sheet_type {
        SheetType::HorizontalStrip => (num_cells, 1),
        SheetType::VerticalStrip => (1, num_cells),
        SheetType::ByRows | SheetType::Packed => {
            // Apply constraint or auto-compute
            let cols = match config.constraint {
                SheetConstraint::FixedColumns(c) => c.max(1),
                SheetConstraint::FixedWidth(w) => {
                    let effective_cell = cell_w + if config.extrude { 2 } else { 0 };
                    if effective_cell == 0 { 1 } else {
                        // w = border*2 + cols*eff + (cols-1)*spacing
                        // solve: cols = (w - border*2 + spacing) / (eff + spacing)
                        let usable = w.saturating_sub(config.border_padding * 2) + config.spacing;
                        let per_cell = effective_cell + config.spacing;
                        (usable / per_cell).max(1)
                    }
                }
                SheetConstraint::None => {
                    // Auto: use sqrt heuristic for a roughly square sheet
                    let sq = (num_cells as f64).sqrt().ceil() as u32;
                    sq.max(1)
                }
            };
            let rows = (num_cells + cols - 1) / cols;
            (cols, rows)
        }
        SheetType::ByColumns => {
            let rows = match config.constraint {
                SheetConstraint::FixedColumns(c) => {
                    // "Fixed columns" in ByColumns mode means fixed rows
                    c.max(1)
                }
                SheetConstraint::FixedWidth(w) => {
                    let effective_cell = cell_w + if config.extrude { 2 } else { 0 };
                    if effective_cell == 0 { 1 } else {
                        let usable = w.saturating_sub(config.border_padding * 2) + config.spacing;
                        let per_cell = effective_cell + config.spacing;
                        (usable / per_cell).max(1)
                    }
                }
                SheetConstraint::None => {
                    let sq = (num_cells as f64).sqrt().ceil() as u32;
                    sq.max(1)
                }
            };
            let cols = (num_cells + rows - 1) / rows;
            (cols, rows)
        }
    }
}

/// Duplicate edge pixels 1px outward for texture bleeding prevention.
fn extrude_edges(
    sheet_data: &mut [u8],
    sheet_w: u32,
    img_x: u32, img_y: u32,
    img_w: u32, img_h: u32,
) {
    let copy_pixel = |data: &mut [u8], sw: u32, from_x: u32, from_y: u32, to_x: u32, to_y: u32| {
        let src = ((from_y * sw + from_x) * 4) as usize;
        let dst = ((to_y * sw + to_x) * 4) as usize;
        if src + 3 < data.len() && dst + 3 < data.len() {
            let [r, g, b, a] = [data[src], data[src + 1], data[src + 2], data[src + 3]];
            data[dst] = r;
            data[dst + 1] = g;
            data[dst + 2] = b;
            data[dst + 3] = a;
        }
    };

    // Top and bottom edges
    for x in 0..img_w {
        let sx = img_x + x;
        if img_y > 0 {
            copy_pixel(sheet_data, sheet_w, sx, img_y, sx, img_y - 1);
        }
        copy_pixel(sheet_data, sheet_w, sx, img_y + img_h - 1, sx, img_y + img_h);
    }
    // Left and right edges
    for y in 0..img_h {
        let sy = img_y + y;
        if img_x > 0 {
            copy_pixel(sheet_data, sheet_w, img_x, sy, img_x - 1, sy);
        }
        copy_pixel(sheet_data, sheet_w, img_x + img_w - 1, sy, img_x + img_w, sy);
    }
    // Corners
    if img_x > 0 && img_y > 0 {
        copy_pixel(sheet_data, sheet_w, img_x, img_y, img_x - 1, img_y - 1);
    }
    if img_y > 0 {
        copy_pixel(sheet_data, sheet_w, img_x + img_w - 1, img_y, img_x + img_w, img_y - 1);
    }
    if img_x > 0 {
        copy_pixel(sheet_data, sheet_w, img_x, img_y + img_h - 1, img_x - 1, img_y + img_h);
    }
    copy_pixel(sheet_data, sheet_w, img_x + img_w - 1, img_y + img_h - 1, img_x + img_w, img_y + img_h);
}

#[cfg(test)]
mod tests {
    use super::*;
    use yoyopix_core::{ColorMode, Sprite};

    #[test]
    fn horizontal_strip_layout() {
        let config = SpriteSheetConfig {
            sheet_type: SheetType::HorizontalStrip,
            ..Default::default()
        };
        assert_eq!(compute_layout(&config, 5, 32), (5, 1));
    }

    #[test]
    fn vertical_strip_layout() {
        let config = SpriteSheetConfig {
            sheet_type: SheetType::VerticalStrip,
            ..Default::default()
        };
        assert_eq!(compute_layout(&config, 5, 32), (1, 5));
    }

    #[test]
    fn fixed_columns_layout() {
        let config = SpriteSheetConfig {
            sheet_type: SheetType::ByRows,
            constraint: SheetConstraint::FixedColumns(3),
            ..Default::default()
        };
        assert_eq!(compute_layout(&config, 7, 32), (3, 3)); // ceil(7/3)=3
    }

    #[test]
    fn export_single_frame() {
        let sprite = Sprite::new(8, 8, ColorMode::Rgba);
        let config = SpriteSheetConfig::default();
        let result = export_sprite_sheet_configured(&sprite, &config, "test.png", None, Some(0));
        assert!(result.is_ok());
        let (png, json) = result.unwrap();
        assert!(!png.is_empty());
        assert!(json.contains("frame_0.png"));
    }

    #[test]
    fn export_with_padding() {
        let sprite = Sprite::new(4, 4, ColorMode::Rgba);
        let config = SpriteSheetConfig {
            border_padding: 2,
            spacing: 1,
            ..Default::default()
        };
        let result = export_sprite_sheet_configured(&sprite, &config, "test.png", None, Some(0));
        assert!(result.is_ok());
    }
}
