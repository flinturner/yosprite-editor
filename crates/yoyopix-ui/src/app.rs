#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;
use eframe;
use egui;
use yoyopix_core::{ColorMode, Layer, LayerId, Rgba, Sprite, Image, tile_index, tile_flags};
use yoyopix_tools::{ToolLoop, TracePolicy};

use yoyopix_tools::controller::{FreehandController, TwoPointsController, PathController};
use yoyopix_tools::intertwine::{AsLines, AsRectangle, AsFilledRect, AsEllipse, AsFilledEllipse, AsPixels, AsBezierCurve, AsFilledContour};
use yoyopix_tools::point_shape::{PixelShape, CircleShape, SquareShape, SprayShape, CustomBrushPattern, CustomBrushShape};
use yoyopix_tools::ink::{PaintInk, EraseInk, AlphaBlendInk, ReplaceInk, LockAlphaInk, ShadingInk, ShadeRampInk, TintInk, BlurInk, JumbleInk, CloneStampInk};
use crate::document::{Document, DocId, ResizeAnchor, LoopMode};
use crate::font_manager::{FontManager, TextToolSettings};
use crate::icons::{IconCache, IconId, icon_selectable_value};
use crate::panels::canvas::{canvas_panel, CanvasAction};
use crate::panels::canvas_callback::CanvasGpuResources;
use crate::panels::toolbar::{ActiveTool, BrushShape, SymmetryMode, InkType, GradientShape, DitherPattern, MarqueeMode, SelectionMode, LassoMode, DrawMode, FillMode, FillSettings, PixelConnectivity, LineMode, ShapeMode, ContourMode, BlurMode, toolbar_panel};
use crate::panels::tool_options::{tool_options_bar, ToolOptionsAction};
use crate::panels::color_bar::{ColorBarState, color_bar_panel, show_color_picker_dialog, show_preset_panel, PaletteAction, TileSwatchInfo};
use crate::panels::layer_panel::{layer_panel, layer_action_toolbar, show_group_from_layers_dialog, LayerPanelState, LayerAction};
use crate::panels::timeline::{timeline_panel, show_tag_dialog, SelectionSource};
use crate::panels::tileset_panel::{tileset_panel, TilesetAction, TilesetPanelState};
use crate::panels::home::{home_panel, HomeAction, RecentFiles, RecentFilesState};
use crate::panels::debug::{DebugWindows, show_debug_windows};

/// Which tab is currently active.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TabSelection {
    Home,
    Document(DocId),
}

/// Workspace layout preset (like Blender workspaces).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Workspace {
    Draw,
    Animation,
}

impl Workspace {
    fn fixed_presets() -> &'static [Workspace] {
        &[Workspace::Draw, Workspace::Animation]
    }
}

/// Background color for new sprites.
#[derive(Clone, Copy, PartialEq)]
enum NewSpriteBackground {
    Transparent,
    White,
    Black,
    Custom,
}

/// State for the floating Preview window (F8).
struct PreviewWindowState {
    open: bool,
    /// Independent playback (can play while main timeline is stopped).
    playing: bool,
    preview_frame: u32,
    last_frame_time: Option<f64>,
    /// Fit the preview image to the window (true) or show at 1:1 (false).
    fit_to_window: bool,
    /// Cached texture for the preview image (separate from canvas texture).
    texture: Option<egui::TextureHandle>,
    /// Set true when the preview needs re-compositing.
    needs_update: bool,
    /// Hide non-active layers in the preview.
    hide_other_layers: bool,
    /// Show brush outline on the canvas.
    brush_preview: bool,
    /// Zoom level for the preview image (1.0 = 1:1 pixel mapping).
    zoom: f32,
    /// Pan offset in screen pixels.
    pan_x: f32,
    pan_y: f32,
    /// Last pointer position for middle-mouse-drag panning.
    last_pan_pos: Option<egui::Pos2>,
}

impl Default for PreviewWindowState {
    fn default() -> Self {
        Self {
            open: false,
            playing: false,
            preview_frame: 0,
            last_frame_time: None,
            fit_to_window: true,
            texture: None,
            needs_update: true,
            hide_other_layers: false,
            brush_preview: false,
            zoom: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
            last_pan_pos: None,
        }
    }
}

/// State for the "New Sprite" dialog.
struct NewSpriteDialogState {
    open: bool,
    width: u32,
    height: u32,
    color_mode: ColorMode,
    background: NewSpriteBackground,
    custom_bg_color: [f32; 4],
}

impl Default for NewSpriteDialogState {
    fn default() -> Self {
        Self {
            open: false,
            width: 32,
            height: 32,
            color_mode: ColorMode::Rgba,
            background: NewSpriteBackground::Transparent,
            custom_bg_color: [0.5, 0.5, 0.5, 1.0],
        }
    }
}

/// State for the "New Tilemap Layer" dialog.
struct NewTilemapDialogState {
    open: bool,
    name: String,
    tile_width: u32,
    tile_height: u32,
}

impl Default for NewTilemapDialogState {
    fn default() -> Self {
        Self {
            open: false,
            name: "Tilemap 1".to_string(),
            tile_width: 16,
            tile_height: 16,
        }
    }
}

/// State for the "Convert to Tilemap" dialog.
struct ConvertToTilemapDialogState {
    open: bool,
    source_layer_id: LayerId,
    tile_width: u32,
    tile_height: u32,
}

impl Default for ConvertToTilemapDialogState {
    fn default() -> Self {
        Self {
            open: false,
            source_layer_id: LayerId(0),
            tile_width: 16,
            tile_height: 16,
        }
    }
}

/// What to do after the user answers the save warning dialog.
#[derive(Clone)]
enum SaveWarningIntent {
    /// Close a single tab.
    CloseTab,
    /// Quit the application.
    QuitApp,
}

/// Deep-clone a Sprite so each cel gets its own `Arc<RwLock<Image>>`.
/// Normal `Sprite::clone()` shares the same Arc (refcount bump), so mutating
/// through one clone's Arc corrupts the other. This function breaks that sharing.
fn deep_clone_sprite(sprite: &yoyopix_core::Sprite) -> yoyopix_core::Sprite {
    let mut clone = sprite.clone();
    for lid in clone.layer_order() {
        if let Some(yoyopix_core::Layer::Image(img_layer)) = clone.get_layer_mut(lid) {
            for (_, cel) in img_layer.cels.iter_mut() {
                let img_copy = cel.image.read().unwrap().clone();
                cel.image = std::sync::Arc::new(std::sync::RwLock::new(img_copy));
            }
        }
    }
    clone
}

/// If a visible Reference layer's on-canvas rect contains (canvas_x, canvas_y),
/// return the cached capture-frame pixel at that position (mapped through the
/// layer's crop + display dimensions and flip flags). Opacity is ignored —
/// callers want the *true* sampled color, not the blended one.
///
/// Layers are scanned top-down (front-most wins), matching eyedropper intuition.
/// Returns None when no layer is hit, when the layer is Disconnected, or when
/// no capture frame is cached yet.
#[cfg(target_arch = "wasm32")]
fn sample_reference_pixel(
    sprite: Option<&yoyopix_core::Sprite>,
    canvas_x: i32,
    canvas_y: i32,
) -> Option<yoyopix_core::Rgba> {
    use yoyopix_core::Layer;
    let sprite = sprite?;
    // Iterate top-down (last in layer_order draws on top).
    let order = sprite.layer_order();
    for &lid in order.iter().rev() {
        let layer = sprite.get_layer(lid)?;
        if !layer.is_visible() {
            continue;
        }
        let Layer::Reference(r) = layer else { continue };
        // Allow sampling when frozen regardless of live connection state.
        if r.frozen_frame.is_none() && r.state != yoyopix_core::ReferenceState::Streaming {
            continue;
        }
        // Hit-test in canvas space.
        let rx = canvas_x - r.pos_x;
        let ry = canvas_y - r.pos_y;
        if rx < 0 || ry < 0
            || (rx as u32) >= r.display_w || (ry as u32) >= r.display_h
            || r.display_w == 0 || r.display_h == 0
        {
            continue;
        }
        let (rx_u, ry_u) = (rx as u32, ry as u32);
        // Apply flip in display space, then map to source space.
        let dx = if r.flip_h { r.display_w - 1 - rx_u } else { rx_u };
        let dy = if r.flip_v { r.display_h - 1 - ry_u } else { ry_u };

        // Frozen frame wins over live: what you see is what you pick.
        if let Some(frozen) = &r.frozen_frame {
            let sw = frozen.width();
            let sh = frozen.height();
            if sw == 0 || sh == 0 { continue; }
            let cx = ((dx as u64 * sw as u64) / r.display_w as u64) as u32;
            let cy = ((dy as u64 * sh as u64) / r.display_h as u64) as u32;
            return Some(frozen.get_pixel_rgba(cx.min(sw - 1), cy.min(sh - 1)));
        }

        // Map display → crop (cached frame is already cropped to crop_w × crop_h).
        if r.crop_w == 0 || r.crop_h == 0 {
            continue;
        }
        let cx = ((dx as u64 * r.crop_w as u64) / r.display_w as u64) as u32;
        let cy = ((dy as u64 * r.crop_h as u64) / r.display_h as u64) as u32;
        if let Some([rr, gg, bb, aa]) = crate::web_capture::sample_cached_pixel(cx, cy) {
            return Some(yoyopix_core::Rgba::new(rr, gg, bb, aa));
        }
    }
    None
}

/// Non-wasm stub — reference layers are WASM-only.
#[cfg(not(target_arch = "wasm32"))]
fn sample_reference_pixel(
    _sprite: Option<&yoyopix_core::Sprite>,
    _canvas_x: i32,
    _canvas_y: i32,
) -> Option<yoyopix_core::Rgba> {
    None
}

/// Snapshot the current visible pixels of a Reference layer into a new
/// image layer. Uses the frozen frame if present, otherwise the live
/// capture cache. Scales + flips the source into a `display_w × display_h`
/// RGBA image and places a cel at the reference layer's canvas position.
///
/// No-op if the layer isn't a Reference, has zero display dims, or has
/// no pixel source available.
#[cfg(target_arch = "wasm32")]
fn snapshot_reference_to_image_layer(doc: &mut Document, lid: yoyopix_core::LayerId) {
    use yoyopix_core::{Cel, Image, Layer, Point};

    // Phase 1: read everything we need with an immutable borrow, then drop it.
    let (pos_x, pos_y, display_w, display_h, flip_h, flip_v, src_rgba, src_w, src_h) = {
        let Some(Layer::Reference(r)) = doc.sprite.get_layer(lid) else { return };
        if r.display_w == 0 || r.display_h == 0 { return }

        // Pick pixel source: frozen frame wins over live (matches eyedropper).
        let (rgba, sw, sh) = if let Some(frozen) = &r.frozen_frame {
            if frozen.width() == 0 || frozen.height() == 0 { return }
            (frozen.data().to_vec(), frozen.width(), frozen.height())
        } else {
            // Pull a fresh live frame (cropped to the layer's crop rect).
            let _ = crate::web_capture::tick(r.crop_x, r.crop_y, r.crop_w, r.crop_h);
            let Some((cw, ch)) = crate::web_capture::cached_dims() else { return };
            let Some(rgba) = crate::web_capture::cached_rgba() else { return };
            if rgba.len() < (cw as usize) * (ch as usize) * 4 { return }
            (rgba, cw, ch)
        };

        (r.pos_x, r.pos_y, r.display_w, r.display_h,
         r.flip_h, r.flip_v, rgba, sw, sh)
    };

    // Phase 2: build a display-sized RGBA buffer (nearest-neighbor scale + flip).
    let mut dst = vec![0u8; (display_w as usize) * (display_h as usize) * 4];
    for dy in 0..display_h {
        let sy_base = (dy as u64 * src_h as u64 / display_h as u64) as u32;
        let sy = if flip_v { src_h - 1 - sy_base.min(src_h - 1) } else { sy_base.min(src_h - 1) };
        for dx in 0..display_w {
            let sx_base = (dx as u64 * src_w as u64 / display_w as u64) as u32;
            let sx = if flip_h { src_w - 1 - sx_base.min(src_w - 1) } else { sx_base.min(src_w - 1) };
            let s = ((sy * src_w + sx) * 4) as usize;
            let d = ((dy * display_w + dx) * 4) as usize;
            dst[d]     = src_rgba[s];
            dst[d + 1] = src_rgba[s + 1];
            dst[d + 2] = src_rgba[s + 2];
            dst[d + 3] = src_rgba[s + 3];
        }
    }

    // Phase 3: create a new image layer and place a cel at (pos_x, pos_y).
    let new_id = doc.sprite.add_image_layer("Reference Snapshot");
    let img = Image::from_rgba_data(display_w, display_h, dst);
    let active_frame = doc.active_frame();
    let mut cel = Cel::new(active_frame, img);
    cel.position = Point { x: pos_x, y: pos_y };
    doc.sprite.set_cel(new_id, active_frame, cel);
}

/// Non-wasm stub.
#[cfg(not(target_arch = "wasm32"))]
fn snapshot_reference_to_image_layer(_doc: &mut Document, _lid: yoyopix_core::LayerId) {}

/// State for the live-preview Scale/Resize dialog.
struct ScalePreviewState {
    backup_sprite: yoyopix_core::Sprite,
    orig_width: u32,
    orig_height: u32,
    target_width: u32,
    target_height: u32,
    lock_ratio: bool,
    /// Last-applied dimensions — skip re-scale if unchanged.
    applied_width: u32,
    applied_height: u32,
}

/// State for the "Save changes before closing?" warning dialog.
struct SaveWarningState {
    open: bool,
    /// Which document is being asked about.
    doc_id: DocId,
    /// Human-readable name shown in the dialog.
    doc_name: String,
    /// What triggered the warning.
    intent: SaveWarningIntent,
    /// When quitting, remaining dirty doc IDs still to ask about.
    remaining_dirty: Vec<DocId>,
}

impl Default for SaveWarningState {
    fn default() -> Self {
        Self {
            open: false,
            doc_id: DocId(0),
            doc_name: String::new(),
            intent: SaveWarningIntent::CloseTab,
            remaining_dirty: Vec::new(),
        }
    }
}

/// State for the "Import Settings" dialog shown when pasting from browser clipboard.
struct PasteImportState {
    open: bool,
    bytes: Vec<u8>,
    canvas_width: u32,
    canvas_height: u32,
}

impl Default for PasteImportState {
    fn default() -> Self {
        Self {
            open: false,
            bytes: Vec::new(),
            canvas_width: 64,
            canvas_height: 64,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum ExportFormat {
    Png,
    Gif,
    Jpeg,
    Webp,
    Bmp,
    Tga,
    Ico,
    Svg,
    Css,
}

impl ExportFormat {
    fn extension(&self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Gif => "gif",
            Self::Jpeg => "jpg",
            Self::Webp => "webp",
            Self::Bmp => "bmp",
            Self::Tga => "tga",
            Self::Ico => "ico",
            Self::Svg => "svg",
            Self::Css => "css",
        }
    }

    fn label(&self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Gif => "GIF",
            Self::Jpeg => "JPEG",
            Self::Webp => "WebP",
            Self::Bmp => "BMP",
            Self::Tga => "TGA",
            Self::Ico => "ICO",
            Self::Svg => "SVG",
            Self::Css => "CSS",
        }
    }

    fn accept_label(&self) -> &'static str {
        match self {
            Self::Png => "PNG Image",
            Self::Gif => "GIF Animation",
            Self::Jpeg => "JPEG Image",
            Self::Webp => "WebP Image",
            Self::Bmp => "BMP Image",
            Self::Tga => "TGA Image",
            Self::Ico => "ICO Icon",
            Self::Svg => "SVG Image",
            Self::Css => "CSS File",
        }
    }

    fn is_animated(&self) -> bool {
        matches!(self, Self::Gif)
    }

    const ALL: &'static [ExportFormat] = &[
        Self::Png, Self::Gif, Self::Jpeg, Self::Webp,
        Self::Bmp, Self::Tga, Self::Ico, Self::Svg, Self::Css,
    ];
}

#[derive(Clone, Copy, PartialEq)]
enum ExportScope {
    Canvas,
    Selection,
}

#[derive(Clone, Copy, PartialEq)]
enum ExportFrames {
    AllFrames,
    SelectedFrames,
}

#[derive(Clone, Copy, PartialEq)]
enum AnimationDirection {
    Forward,
    Reverse,
    PingPong,
    PingPongReverse,
}

struct ExportDialogState {
    open: bool,
    filename: String,
    format: ExportFormat,
    resize_percent: f32,
    scope: ExportScope,
    frames: ExportFrames,
    direction: AnimationDirection,
    jpeg_quality: u8,
    apply_shader: bool,
    /// Export overlay active (animation plays while export processes asynchronously).
    export_pending: bool,
    /// Timestamp (egui time) when export_pending was set.
    export_pending_since: f64,
    /// Set true once the async export has been spawned (prevents double-spawn).
    export_spawned: bool,
    #[cfg(target_arch = "wasm32")]
    save_handle: Option<wasm_bindgen::JsValue>,
}

impl Default for ExportDialogState {
    fn default() -> Self {
        Self {
            open: false,
            filename: String::new(),
            format: ExportFormat::Png,
            resize_percent: 100.0,
            scope: ExportScope::Canvas,
            frames: ExportFrames::AllFrames,
            direction: AnimationDirection::Forward,
            jpeg_quality: 90,
            apply_shader: false,
            export_pending: false,
            export_pending_since: 0.0,
            export_spawned: false,
            #[cfg(target_arch = "wasm32")]
            save_handle: None,
        }
    }
}

// ── Sprite sheet export dialog state ─────────────────────────────────

struct SpriteSheetDialogState {
    open: bool,
    sheet_type: yoyopix_io::SheetType,
    constraint_mode: u8, // 0=None, 1=FixedColumns, 2=FixedWidth
    fixed_columns_value: u32,
    fixed_width_value: u32,
    merge_duplicates: bool,
    ignore_empty: bool,
    source: yoyopix_io::SheetSource,
    layer_selection_idx: usize, // 0=Visible, 1=Selected, 2+=specific layer
    split_layers: bool,
    frame_selection: yoyopix_io::SheetFrameSelection,
    split_tags: bool,
    border_padding: u32,
    spacing: u32,
    inner_padding: u32,
    trim_sprite: bool,
    trim_cels: bool,
    extrude: bool,
    output_filename: String,
    json_data: bool,
    open_sprite_sheet: bool,
    preview: bool,
    #[cfg(target_arch = "wasm32")]
    save_handle: Option<wasm_bindgen::JsValue>,
}

impl Default for SpriteSheetDialogState {
    fn default() -> Self {
        Self {
            open: false,
            sheet_type: yoyopix_io::SheetType::HorizontalStrip,
            constraint_mode: 0,
            fixed_columns_value: 4,
            fixed_width_value: 256,
            merge_duplicates: false,
            ignore_empty: false,
            source: yoyopix_io::SheetSource::Sprite,
            layer_selection_idx: 0,
            split_layers: false,
            frame_selection: yoyopix_io::SheetFrameSelection::AllFrames,
            split_tags: false,
            border_padding: 0,
            spacing: 0,
            inner_padding: 0,
            trim_sprite: false,
            trim_cels: false,
            extrude: false,
            output_filename: String::new(),
            json_data: false,
            open_sprite_sheet: false,
            preview: false,
            #[cfg(target_arch = "wasm32")]
            save_handle: None,
        }
    }
}

// ── Sprite sheet slicer (import) dialog state ───────────────────────

#[derive(Clone, Copy, PartialEq, Eq)]
enum SliceGridMode {
    ByCellCount,
    ByCellSize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SliceFrameOrder {
    AsSelected,
    // By Row
    LeftToRightTopToBottom,
    LeftToRightBottomToTop,
    RightToLeftTopToBottom,
    RightToLeftBottomToTop,
    // By Column
    TopToBottomLeftToRight,
    TopToBottomRightToLeft,
    BottomToTopLeftToRight,
    BottomToTopRightToLeft,
}

impl SliceFrameOrder {
    fn label(self) -> &'static str {
        match self {
            Self::AsSelected => "As Selected",
            Self::LeftToRightTopToBottom => "Left to Right, Top to Bottom",
            Self::LeftToRightBottomToTop => "Left to Right, Bottom to Top",
            Self::RightToLeftTopToBottom => "Right to Left, Top to Bottom",
            Self::RightToLeftBottomToTop => "Right to Left, Bottom to Top",
            Self::TopToBottomLeftToRight => "Top to Bottom, Left to Right",
            Self::TopToBottomRightToLeft => "Top to Bottom, Right to Left",
            Self::BottomToTopLeftToRight => "Bottom to Top, Left to Right",
            Self::BottomToTopRightToLeft => "Bottom to Top, Right to Left",
        }
    }
}

struct SpriteSheetSlicerState {
    open: bool,
    /// Source image decoded RGBA pixels.
    source_rgba: Vec<u8>,
    source_width: u32,
    source_height: u32,
    source_name: String,
    /// Preview texture for egui rendering.
    preview_texture: Option<egui::TextureHandle>,
    // Grid settings
    grid_mode: SliceGridMode,
    cols: u32,
    rows: u32,
    cell_width: u32,
    cell_height: u32,
    spacing_x: u32,
    spacing_y: u32,
    offset_x: u32,
    offset_y: u32,
    // Selection: (col, row) in click order
    selected_cells: Vec<(u32, u32)>,
    frame_order: SliceFrameOrder,
    // Preview pan/zoom
    zoom: f32,
    pan: egui::Vec2,
    // Drag state for pan
    panning: bool,
    pan_start: egui::Pos2,
    pan_start_offset: egui::Vec2,
    // Drag-select state
    drag_selecting: bool,
    drag_start_cell: Option<(u32, u32)>,
    // Frame duration
    frame_duration_ms: u32,
    // Create tag from filename
    create_tag: bool,
}

impl Default for SpriteSheetSlicerState {
    fn default() -> Self {
        Self {
            open: false,
            source_rgba: Vec::new(),
            source_width: 0,
            source_height: 0,
            source_name: String::new(),
            preview_texture: None,
            grid_mode: SliceGridMode::ByCellCount,
            cols: 4,
            rows: 1,
            cell_width: 32,
            cell_height: 32,
            spacing_x: 0,
            spacing_y: 0,
            offset_x: 0,
            offset_y: 0,
            selected_cells: Vec::new(),
            frame_order: SliceFrameOrder::AsSelected,
            zoom: 1.0,
            pan: egui::Vec2::ZERO,
            panning: false,
            pan_start: egui::Pos2::ZERO,
            pan_start_offset: egui::Vec2::ZERO,
            drag_selecting: false,
            drag_start_cell: None,
            frame_duration_ms: 100,
            create_tag: false,
        }
    }
}

impl SpriteSheetSlicerState {
    /// Recompute cols/rows from cell_width/cell_height or vice versa.
    fn sync_grid(&mut self) {
        if self.source_width == 0 || self.source_height == 0 { return; }
        match self.grid_mode {
            SliceGridMode::ByCellCount => {
                self.cols = self.cols.max(1);
                self.rows = self.rows.max(1);
                let avail_w = self.source_width.saturating_sub(self.offset_x);
                let avail_h = self.source_height.saturating_sub(self.offset_y);
                self.cell_width = if self.cols > 1 {
                    (avail_w + self.spacing_x) / self.cols - self.spacing_x
                } else {
                    avail_w
                }.max(1);
                self.cell_height = if self.rows > 1 {
                    (avail_h + self.spacing_y) / self.rows - self.spacing_y
                } else {
                    avail_h
                }.max(1);
            }
            SliceGridMode::ByCellSize => {
                self.cell_width = self.cell_width.max(1);
                self.cell_height = self.cell_height.max(1);
                let avail_w = self.source_width.saturating_sub(self.offset_x);
                let avail_h = self.source_height.saturating_sub(self.offset_y);
                self.cols = ((avail_w + self.spacing_x) / (self.cell_width + self.spacing_x)).max(1);
                self.rows = ((avail_h + self.spacing_y) / (self.cell_height + self.spacing_y)).max(1);
            }
        }
    }

    /// Get the pixel rect of a cell in source image coordinates.
    fn cell_rect(&self, col: u32, row: u32) -> (u32, u32, u32, u32) {
        let x = self.offset_x + col * (self.cell_width + self.spacing_x);
        let y = self.offset_y + row * (self.cell_height + self.spacing_y);
        (x, y, self.cell_width, self.cell_height)
    }

    /// Hit-test a canvas coordinate to find which cell it falls in, if any.
    fn hit_test_cell(&self, canvas_x: f32, canvas_y: f32) -> Option<(u32, u32)> {
        if canvas_x < self.offset_x as f32 || canvas_y < self.offset_y as f32 { return None; }
        let rel_x = canvas_x - self.offset_x as f32;
        let rel_y = canvas_y - self.offset_y as f32;
        let step_x = (self.cell_width + self.spacing_x) as f32;
        let step_y = (self.cell_height + self.spacing_y) as f32;
        if step_x <= 0.0 || step_y <= 0.0 { return None; }
        let col = (rel_x / step_x) as u32;
        let row = (rel_y / step_y) as u32;
        if col >= self.cols || row >= self.rows { return None; }
        // Verify we're inside the cell, not in spacing
        let local_x = rel_x - col as f32 * step_x;
        let local_y = rel_y - row as f32 * step_y;
        if local_x > self.cell_width as f32 || local_y > self.cell_height as f32 { return None; }
        Some((col, row))
    }

    /// Resolve the final frame order from selected_cells.
    fn resolve_order(&self) -> Vec<(u32, u32)> {
        let mut ordered = self.selected_cells.clone();
        let max_c = self.cols.saturating_sub(1) as i64;
        let max_r = self.rows.saturating_sub(1) as i64;
        match self.frame_order {
            SliceFrameOrder::AsSelected => {} // keep click order
            // By Row variants: primary = row direction, secondary = column direction
            SliceFrameOrder::LeftToRightTopToBottom => {
                ordered.sort_by_key(|&(c, r)| (r as i64, c as i64));
            }
            SliceFrameOrder::LeftToRightBottomToTop => {
                ordered.sort_by_key(|&(c, r)| (max_r - r as i64, c as i64));
            }
            SliceFrameOrder::RightToLeftTopToBottom => {
                ordered.sort_by_key(|&(c, r)| (r as i64, max_c - c as i64));
            }
            SliceFrameOrder::RightToLeftBottomToTop => {
                ordered.sort_by_key(|&(c, r)| (max_r - r as i64, max_c - c as i64));
            }
            // By Column variants: primary = column direction, secondary = row direction
            SliceFrameOrder::TopToBottomLeftToRight => {
                ordered.sort_by_key(|&(c, r)| (c as i64, r as i64));
            }
            SliceFrameOrder::TopToBottomRightToLeft => {
                ordered.sort_by_key(|&(c, r)| (max_c - c as i64, r as i64));
            }
            SliceFrameOrder::BottomToTopLeftToRight => {
                ordered.sort_by_key(|&(c, r)| (c as i64, max_r - r as i64));
            }
            SliceFrameOrder::BottomToTopRightToLeft => {
                ordered.sort_by_key(|&(c, r)| (max_c - c as i64, max_r - r as i64));
            }
        }
        ordered
    }

    /// Auto-slice: find transparent row/column gaps to determine grid.
    fn auto_slice(&mut self) {
        if self.source_width == 0 || self.source_height == 0 { return; }
        let w = self.source_width as usize;
        let h = self.source_height as usize;
        let data = &self.source_rgba;

        // Find non-transparent columns
        let mut col_opaque = vec![false; w];
        for x in 0..w {
            for y in 0..h {
                let idx = (y * w + x) * 4 + 3; // alpha channel
                if idx < data.len() && data[idx] > 0 {
                    col_opaque[x] = true;
                    break;
                }
            }
        }
        // Find non-transparent rows
        let mut row_opaque = vec![false; h];
        for y in 0..h {
            for x in 0..w {
                let idx = (y * w + x) * 4 + 3;
                if idx < data.len() && data[idx] > 0 {
                    row_opaque[y] = true;
                    break;
                }
            }
        }

        // Group consecutive opaque columns into ranges
        let col_ranges = Self::find_ranges(&col_opaque);
        let row_ranges = Self::find_ranges(&row_opaque);

        if col_ranges.is_empty() || row_ranges.is_empty() { return; }

        // Use the first range to determine offset, and the mode of sizes for cell dimensions
        self.offset_x = col_ranges[0].0 as u32;
        self.offset_y = row_ranges[0].0 as u32;

        let col_widths: Vec<u32> = col_ranges.iter().map(|&(s, e)| (e - s + 1) as u32).collect();
        let row_heights: Vec<u32> = row_ranges.iter().map(|&(s, e)| (e - s + 1) as u32).collect();

        self.cell_width = Self::mode_value(&col_widths).max(1);
        self.cell_height = Self::mode_value(&row_heights).max(1);

        // Determine spacing from gaps between ranges
        if col_ranges.len() > 1 {
            let gaps: Vec<u32> = col_ranges.windows(2).map(|w| (w[1].0 - w[0].1 - 1) as u32).collect();
            self.spacing_x = Self::mode_value(&gaps);
        } else {
            self.spacing_x = 0;
        }
        if row_ranges.len() > 1 {
            let gaps: Vec<u32> = row_ranges.windows(2).map(|w| (w[1].0 - w[0].1 - 1) as u32).collect();
            self.spacing_y = Self::mode_value(&gaps);
        } else {
            self.spacing_y = 0;
        }

        self.cols = col_ranges.len() as u32;
        self.rows = row_ranges.len() as u32;
        self.grid_mode = SliceGridMode::ByCellSize;

        // Auto-select all cells that have at least one opaque pixel
        self.selected_cells.clear();
        let source_w = self.source_width;
        for row in 0..self.rows {
            for col in 0..self.cols {
                let (cx, cy, cw, ch) = self.cell_rect(col, row);
                let mut has_opaque = false;
                'outer: for py in cy..(cy + ch).min(self.source_height) {
                    for px in cx..(cx + cw).min(source_w) {
                        let idx = ((py as usize) * (source_w as usize) + px as usize) * 4 + 3;
                        if idx < data.len() && data[idx] > 0 {
                            has_opaque = true;
                            break 'outer;
                        }
                    }
                }
                if has_opaque {
                    self.selected_cells.push((col, row));
                }
            }
        }
    }

    fn find_ranges(opaque: &[bool]) -> Vec<(usize, usize)> {
        let mut ranges = Vec::new();
        let mut i = 0;
        while i < opaque.len() {
            if opaque[i] {
                let start = i;
                while i < opaque.len() && opaque[i] { i += 1; }
                ranges.push((start, i - 1));
            } else {
                i += 1;
            }
        }
        ranges
    }

    fn mode_value(values: &[u32]) -> u32 {
        if values.is_empty() { return 1; }
        let mut counts = std::collections::HashMap::new();
        for &v in values {
            *counts.entry(v).or_insert(0u32) += 1;
        }
        counts.into_iter().max_by_key(|&(_, c)| c).map(|(v, _)| v).unwrap_or(1)
    }
}

// ── Godot scene export dialog state ──────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq)]
enum GodotOutputMode {
    Zip,
    SeparateFiles,
}

struct GodotExportDialogState {
    open: bool,
    scene_name: String,
    resource_path: String,
    output_mode: GodotOutputMode,
    // ZIP mode
    zip_filename: String,
    #[cfg(target_arch = "wasm32")]
    zip_handle: Option<wasm_bindgen::JsValue>,
    // Separate files mode
    asset_filename: String,
    scene_filename: String,
    #[cfg(target_arch = "wasm32")]
    asset_dir_handle: Option<wasm_bindgen::JsValue>,
    #[cfg(target_arch = "wasm32")]
    scene_handle: Option<wasm_bindgen::JsValue>,
    // Godot config
    scene_type: yoyopix_io::GodotSceneType,
    collision_shape: yoyopix_io::GodotCollisionShape,
}

impl Default for GodotExportDialogState {
    fn default() -> Self {
        Self {
            open: false,
            scene_name: String::new(),
            resource_path: "res://".to_string(),
            output_mode: GodotOutputMode::Zip,
            zip_filename: String::new(),
            #[cfg(target_arch = "wasm32")]
            zip_handle: None,
            asset_filename: String::new(),
            scene_filename: String::new(),
            #[cfg(target_arch = "wasm32")]
            asset_dir_handle: None,
            #[cfg(target_arch = "wasm32")]
            scene_handle: None,
            scene_type: yoyopix_io::GodotSceneType::Character,
            collision_shape: yoyopix_io::GodotCollisionShape::Rectangle,
        }
    }
}

/// Messages from async WASM file I/O operations.
#[cfg(target_arch = "wasm32")]
pub(crate) enum WebIoMessage {
    /// Save/Save-As completed successfully.
    Saved { doc_id: DocId, handle: wasm_bindgen::JsValue, file_name: String },
    /// Open completed successfully.
    Opened { sprite: Sprite, file_name: String, handle: wasm_bindgen::JsValue },
    /// A palette was loaded from file.
    PaletteLoaded(yoyopix_core::Palette),
    /// An image was read from the browser clipboard.
    ClipboardImage { bytes: Vec<u8> },
    /// Clipboard image dimensions (for pre-populating New Sprite dialog).
    ClipboardImageSize { width: u32, height: u32 },
    /// Export dialog browse button picked a save handle.
    ExportHandlePicked { handle: wasm_bindgen::JsValue, file_name: String },
    /// Sprite sheet dialog browse button picked a save handle.
    SpriteSheetHandlePicked { handle: wasm_bindgen::JsValue, file_name: String },
    /// Godot export: ZIP browse handle.
    GodotZipHandlePicked { handle: wasm_bindgen::JsValue, file_name: String },
    /// Godot export: asset (PNG) directory browse handle.
    GodotAssetDirPicked { dir_handle: wasm_bindgen::JsValue, dir_name: String },
    /// Godot export: scene (.tscn) browse handle.
    GodotSceneHandlePicked { handle: wasm_bindgen::JsValue, file_name: String },
    /// Godot plugin panel: asset directory browse handle.
    GodotPanelAssetDirPicked { doc_id: DocId, dir_handle: wasm_bindgen::JsValue, dir_name: String },
    /// Godot plugin panel: scene (.tscn) browse handle.
    GodotPanelSceneHandlePicked { doc_id: DocId, handle: wasm_bindgen::JsValue, file_name: String },
    /// Godot plugin panel: script (.gd) browse handle.
    GodotPanelScriptHandlePicked { doc_id: DocId, handle: wasm_bindgen::JsValue, file_name: String },
    /// A font file was loaded via the file picker.
    FontLoaded { data: Vec<u8>, file_name: String },
    /// An auth API call completed (signup/login/redeem).
    AuthResult { jwt: Option<String>, error: Option<String> },
    /// Google OAuth completed.
    GoogleAuthResult { jwt: Option<String>, error: Option<String> },
    /// Forgot-password request completed.
    ForgotPasswordResult { ok: bool, error: Option<String> },
    /// Session auto-saved to IndexedDB.
    SessionSaved,
    /// Session check result (for Recover button visibility).
    SessionExists(bool),
    /// Session data loaded from IndexedDB for recovery.
    SessionLoaded { docs: Vec<crate::web_idb::SessionDocEntry> },
    /// Recent files metadata loaded from IndexedDB.
    RecentFilesLoaded { entries: Vec<crate::panels::home::RecentFileMeta> },
    /// A recent file's full data loaded for opening.
    RecentFileOpened { name: String, yoyo_bytes: Vec<u8> },
    /// A recent file was saved to IndexedDB.
    RecentFileSaved,
    /// Cloud storage: file list loaded.
    #[cfg(target_arch = "wasm32")]
    CloudFileList { provider: crate::cloud_storage::CloudProvider, files: Vec<crate::cloud_storage::CloudFileEntry> },
    /// Cloud storage: file saved successfully.
    #[cfg(target_arch = "wasm32")]
    CloudSaved { file_name: String, provider: crate::cloud_storage::CloudProvider },
    /// Cloud storage: file downloaded (raw bytes, needs import).
    #[cfg(target_arch = "wasm32")]
    CloudDownloaded { bytes: Vec<u8>, file_name: String, provider: crate::cloud_storage::CloudProvider },
    /// Cloud storage: an operation failed.
    #[cfg(target_arch = "wasm32")]
    CloudError { message: String },
    /// Cloud storage: folder created — re-list current folder.
    #[cfg(target_arch = "wasm32")]
    CloudFolderCreated { provider: crate::cloud_storage::CloudProvider },
    /// Cloud storage: entry deleted — re-list current folder.
    #[cfg(target_arch = "wasm32")]
    CloudFolderDeleted { provider: crate::cloud_storage::CloudProvider },
    /// Cloud storage: entry renamed — re-list current folder.
    #[cfg(target_arch = "wasm32")]
    CloudFolderRenamed { provider: crate::cloud_storage::CloudProvider },
    /// Stripe Checkout URL received — redirect browser.
    #[cfg(target_arch = "wasm32")]
    CheckoutUrl(String),
    /// Stripe checkout endpoint returned an error.
    #[cfg(target_arch = "wasm32")]
    CheckoutError(String),
    /// /api/auth/me response with refreshed tier.
    #[cfg(target_arch = "wasm32")]
    MeResult { tier: Option<String> },
    /// Sprite sheet slicer: image loaded for slicing.
    SlicerOpened { rgba_data: Vec<u8>, width: u32, height: u32, file_name: String },
    /// An I/O operation failed.
    Error(String),
}

/// Which section is selected in the Preferences dialog.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum PreferencesSection {
    General,
    Themes,
    Background,
    Grid,
    Cursor,
    Undo,
}

/// Brush preview rendering mode for the canvas overlay.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BrushPreviewMode {
    /// No brush preview overlay.
    None,
    /// Black outline of the brush shape only.
    EdgesOnly,
    /// Filled preview with configurable color/transparency.
    FullPreview,
}

impl BrushPreviewMode {
    pub fn as_u8(self) -> u8 {
        match self {
            Self::None => 0,
            Self::EdgesOnly => 1,
            Self::FullPreview => 2,
        }
    }
    pub fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::None,
            1 => Self::EdgesOnly,
            _ => Self::FullPreview,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::EdgesOnly => "Edges Only",
            Self::FullPreview => "Full Preview",
        }
    }
}

/// Settings controlling how the brush preview overlay renders.
#[derive(Clone, Copy)]
pub struct BrushPreviewSettings {
    pub mode: BrushPreviewMode,
    pub color: bool,
    pub transparency: bool,
}

/// Persisted user preferences.
#[derive(Clone)]
pub(crate) struct PreferencesSettings {
    // General
    pub dark_mode: bool,

    // Background (checker pattern)
    pub checker_size: usize,
    pub checker_light: u8,
    pub checker_dark: u8,

    // Grid
    pub grid_color: [u8; 3],
    pub grid_opacity: u8,
    pub grid_stroke_width: f32,

    // Cursor / Brush Preview
    pub brush_preview_mode: BrushPreviewMode,
    pub brush_preview_color: bool,
    pub brush_preview_transparency: bool,

    // Undo
    pub undo_memory_limit_mb: usize,
}

impl Default for PreferencesSettings {
    fn default() -> Self {
        Self {
            dark_mode: true,
            checker_size: 16,
            checker_light: 204,
            checker_dark: 170,
            grid_color: [128, 128, 128],
            grid_opacity: 40,
            grid_stroke_width: 0.5,
            brush_preview_mode: BrushPreviewMode::FullPreview,
            brush_preview_color: true,
            brush_preview_transparency: false,
            undo_memory_limit_mb: 64,
        }
    }
}

impl PreferencesSettings {
    /// Reset all settings to defaults (preserving current theme).
    pub fn reset(&mut self) {
        let dark = self.dark_mode;
        *self = Self::default();
        self.dark_mode = dark;
    }

    /// Serialize to pipe-delimited string for localStorage.
    pub fn to_storage_string(&self) -> String {
        format!(
            "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
            self.checker_size,
            self.checker_light,
            self.checker_dark,
            self.grid_color[0],
            self.grid_color[1],
            self.grid_color[2],
            self.grid_opacity,
            self.grid_stroke_width,
            self.undo_memory_limit_mb,
            self.brush_preview_mode.as_u8(),
            self.brush_preview_color as u8,
            self.brush_preview_transparency as u8,
        )
    }

    /// Deserialize from pipe-delimited string.
    pub fn from_storage_string(s: &str) -> Option<Self> {
        let parts: Vec<&str> = s.split('|').collect();
        if parts.len() < 9 { return None; }
        let mut result = Self {
            dark_mode: true, // theme loaded separately
            checker_size: parts[0].parse().ok()?,
            checker_light: parts[1].parse().ok()?,
            checker_dark: parts[2].parse().ok()?,
            grid_color: [
                parts[3].parse().ok()?,
                parts[4].parse().ok()?,
                parts[5].parse().ok()?,
            ],
            grid_opacity: parts[6].parse().ok()?,
            grid_stroke_width: parts[7].parse().ok()?,
            undo_memory_limit_mb: parts[8].parse().ok()?,
            ..Self::default()
        };
        // Backward-compatible: brush preview fields (positions 9-11)
        if parts.len() >= 12 {
            result.brush_preview_mode = BrushPreviewMode::from_u8(parts[9].parse().unwrap_or(2));
            result.brush_preview_color = parts[10].parse::<u8>().unwrap_or(1) != 0;
            result.brush_preview_transparency = parts[11].parse::<u8>().unwrap_or(0) != 0;
        } else if parts.len() >= 13 {
            // Legacy format with grey field at position 10 (skip it)
            result.brush_preview_mode = BrushPreviewMode::from_u8(parts[9].parse().unwrap_or(2));
            result.brush_preview_color = parts[11].parse::<u8>().unwrap_or(1) != 0;
            result.brush_preview_transparency = parts[12].parse::<u8>().unwrap_or(0) != 0;
        }
        Some(result)
    }

    /// Build a BrushPreviewSettings from the current preferences.
    pub fn brush_preview_settings(&self) -> BrushPreviewSettings {
        BrushPreviewSettings {
            mode: self.brush_preview_mode,
            color: self.brush_preview_color,
            transparency: self.brush_preview_transparency,
        }
    }

    /// Undo memory limit in bytes.
    pub fn undo_memory_limit_bytes(&self) -> usize {
        self.undo_memory_limit_mb * 1024 * 1024
    }
}

/// Canvas display settings derived from preferences (passed to canvas rendering).
#[derive(Clone, Copy)]
pub struct CanvasDisplaySettings {
    pub checker_size: usize,
    pub checker_light: u8,
    pub checker_dark: u8,
    pub grid_color: egui::Color32,
    pub grid_stroke_width: f32,
}

impl CanvasDisplaySettings {
    pub(crate) fn from_preferences(prefs: &PreferencesSettings) -> Self {
        Self {
            checker_size: prefs.checker_size,
            checker_light: prefs.checker_light,
            checker_dark: prefs.checker_dark,
            grid_color: egui::Color32::from_rgba_unmultiplied(
                prefs.grid_color[0],
                prefs.grid_color[1],
                prefs.grid_color[2],
                prefs.grid_opacity,
            ),
            grid_stroke_width: prefs.grid_stroke_width,
        }
    }
}

/// State for the Preferences dialog.
pub(crate) struct PreferencesDialogState {
    pub open: bool,
    pub selected_section: PreferencesSection,
    /// Set to true when the user clicks "Import Theme..." — handled next frame.
    pub import_pending: bool,
    /// Staging value for pixels-per-point while the user is dragging the slider.
    /// Applied only when the drag ends, so the window doesn't jump mid-drag.
    pub pending_ppp: Option<f32>,
}

impl Default for PreferencesDialogState {
    fn default() -> Self {
        Self {
            open: false,
            selected_section: PreferencesSection::General,
            import_pending: false,
            pending_ppp: None,
        }
    }
}

/// State for the Keyboard Shortcuts dialog.
struct KeyboardShortcutsDialogState {
    open: bool,
}

impl Default for KeyboardShortcutsDialogState {
    fn default() -> Self {
        Self { open: false }
    }
}

/// Main application state
pub struct YoYoPixApp {
    // Multi-document
    documents: Vec<Document>,
    active_tab: TabSelection,
    next_doc_id: u64,
    next_sprite_number: u32,

    // Workspaces
    workspace_tabs: Vec<Workspace>,
    active_workspace: usize,

    /// Full-panel iframe for the React mood board app (embedded in Home tab bottom half).
    #[cfg(target_arch = "wasm32")]
    moodboard_iframe: crate::web_iframe::FullPanelIframe,
    /// Stored height of the moodboard bottom panel (persisted across frames).
    moodboard_height: f32,
    /// Whether the moodboard divider is currently being dragged.
    moodboard_dragging: bool,

    // Global tool state (shared across documents)
    active_tool: ActiveTool,
    brush_size: u32,
    brush_shape: BrushShape,
    show_brush_preview: bool,
    pixel_perfect: bool,
    symmetry: SymmetryMode,
    ink_type: InkType,
    ink_same_in_all_tools: bool,
    per_tool_ink: std::collections::HashMap<ActiveTool, InkType>,
    shade_ramp: Vec<yoyopix_core::Rgba>,
    /// Anchor point used by the Reference inspector for Scale % and Fit.
    reference_anchor: crate::panels::reference_inspector::Anchor,
    gradient_shape: GradientShape,
    dither_pattern: DitherPattern,
    fill_settings: FillSettings,
    spray_density: u32,
    custom_brush: Option<CustomBrushPattern>,
    marquee_mode: MarqueeMode,
    selection_mode: SelectionMode,
    lasso_mode: LassoMode,
    draw_mode: DrawMode,
    fill_mode: FillMode,
    line_mode: LineMode,
    shape_mode: ShapeMode,
    contour_mode: ContourMode,
    blur_mode: BlurMode,
    blur_strength: f32,
    jumble_intensity: u32,
    /// Clone Stamp: source point in canvas coordinates (set by Alt+Click)
    clone_source: Option<yoyopix_core::Point>,
    /// Clone Stamp: whether offset persists across strokes (true) or resets each stroke (false)
    clone_aligned: bool,
    /// Clone Stamp: the canvas position where the current/last stroke started
    clone_first_dest: Option<yoyopix_core::Point>,
    color_bar: ColorBarState,
    prev_tool: Option<ActiveTool>,

    // Dialogs
    new_sprite_dialog: NewSpriteDialogState,
    new_tilemap_dialog: NewTilemapDialogState,
    convert_tilemap_dialog: ConvertToTilemapDialogState,
    show_about: bool,
    show_crt_window: bool,
    shader_editor: crate::panels::shader_editor::ShaderEditorState,
    /// Shared channel for passing pending shader sources to the GPU callback.
    shader_pending: std::sync::Arc<std::sync::Mutex<Option<(String, String, String)>>>,
    /// Shared channel for reading back shader compilation results from the GPU callback.
    shader_compile_result: std::sync::Arc<std::sync::Mutex<Option<Result<(), yoyopix_render::ShaderCompileError>>>>,
    show_character_panel: bool,
    show_pixelate_window: bool,
    preview_window: PreviewWindowState,
    pixelate_state: Option<crate::panels::pixelate_dialog::PixelateState>,
    scale_preview: Option<ScalePreviewState>,
    debug_windows: DebugWindows,
    save_warning: SaveWarningState,
    paste_import: PasteImportState,
    export_dialog: ExportDialogState,
    /// Decoded frames from loading-sprite.gif (texture + duration in seconds).
    loading_frames: Option<Vec<(egui::TextureHandle, f32)>>,
    /// Shared flag: async export task sets this to true on completion.
    export_done: std::rc::Rc<std::cell::Cell<bool>>,
    sprite_sheet_dialog: SpriteSheetDialogState,
    godot_export_dialog: GodotExportDialogState,
    preferences_dialog: PreferencesDialogState,
    preferences: PreferencesSettings,
    keyboard_shortcuts_dialog: KeyboardShortcutsDialogState,
    slicer_dialog: SpriteSheetSlicerState,

    // Layers panel state
    layer_panel_state: LayerPanelState,
    // Tileset panel state (texture cache, multi-selection)
    tileset_panel_state: TilesetPanelState,
    /// Clipboard for layer copy/paste (separate from pixel clipboard)
    layer_clipboard: Vec<yoyopix_core::LayerId>,
    /// Global pixel clipboard — shared across all documents (copy in doc A, paste in doc B)
    pixel_clipboard: Option<crate::document::Clipboard>,

    // Panel sizing
    right_panel_width: f32,
    godot_panel_width: f32,
    layers_panel_height: f32,
    /// Whether to show tileset panel in right sidebar (vs. color palette).
    /// Drives input mode: true = tile stamp, false = pixel draw.
    show_tileset_sidebar: bool,
    /// Tracks Space key held state for tile flip chord shortcuts (Space+B/N/M).
    space_held: bool,

    // Plugin panel state
    godot_plugin_enabled: bool,
    show_plugin_panel: bool,

    // Text tool / font management
    font_manager: FontManager,
    text_settings: TextToolSettings,

    // Infrastructure
    icon_cache: IconCache,
    recent_files: RecentFiles,

    // Auth & tier management
    auth: crate::auth::AuthState,

    // Cloud storage dialog
    #[cfg(target_arch = "wasm32")]
    cloud_dialog: crate::cloud_storage::CloudDialog,

    // Async I/O channel for WASM
    #[cfg(target_arch = "wasm32")]
    pending_io: std::sync::Arc<std::sync::Mutex<Vec<WebIoMessage>>>,
    #[cfg(target_arch = "wasm32")]
    egui_ctx: Option<egui::Context>,

    // Session recovery & recent files (WASM)
    #[cfg(target_arch = "wasm32")]
    session_recovery_available: bool,
    #[cfg(target_arch = "wasm32")]
    last_auto_save: f64,
    #[cfg(target_arch = "wasm32")]
    auto_save_pending: bool,
    #[cfg(target_arch = "wasm32")]
    idb_startup_done: bool,
    #[cfg(target_arch = "wasm32")]
    payment_return_checked: bool,
    #[cfg(target_arch = "wasm32")]
    unload_handler_registered: bool,
    #[cfg(target_arch = "wasm32")]
    recent_files_state: RecentFilesState,
}

impl YoYoPixApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        // Shared Arcs for shader editor ↔ GPU callback communication
        let shader_pending: std::sync::Arc<std::sync::Mutex<Option<(String, String, String)>>> =
            std::sync::Arc::new(std::sync::Mutex::new(None));
        let shader_compile_result: std::sync::Arc<std::sync::Mutex<Option<Result<(), yoyopix_render::ShaderCompileError>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(None));

        // Initialize CRT GPU resources in callback_resources
        if let Some(render_state) = cc.wgpu_render_state.as_ref() {
            // On WebGL2 backends, wgpu treats validation errors as fatal panics by
            // default.  Some transient texture-lifecycle errors (e.g. egui freeing a
            // managed texture one frame before the GPU is done with it) are harmless
            // on WebGPU but fatal on WebGL2.  Switch to a log-only handler so the
            // app can recover instead of crashing.
            render_state.device.on_uncaptured_error(std::sync::Arc::new(|error| {
                log::error!("wgpu device error (non-fatal): {}", error);
            }));

            let mut resources = CanvasGpuResources::new(render_state.target_format);
            resources.pending_shaders = shader_pending.clone();
            resources.compile_result = shader_compile_result.clone();

            let mut renderer = render_state.renderer.write();
            renderer.callback_resources.insert(resources);
        }

        // Load preferences from localStorage
        let mut preferences = crate::web_storage::load_preferences()
            .and_then(|s| PreferencesSettings::from_storage_string(&s))
            .unwrap_or_default();

        // Restore saved theme preference (dark mode is the default)
        if let Some(dark_mode) = crate::web_storage::load_theme() {
            preferences.dark_mode = dark_mode;
            if dark_mode {
                cc.egui_ctx.set_visuals(egui::Visuals::dark());
            } else {
                cc.egui_ctx.set_visuals(egui::Visuals::light());
            }
        } else {
            // First visit — force dark mode regardless of OS preference
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
        }

        // Restore saved pixels-per-point (UI scale)
        if let Some(ppp) = crate::web_storage::load_pixels_per_point() {
            cc.egui_ctx.set_pixels_per_point(ppp);
        }

        // Restore saved egui style (overrides theme visuals with full customization)
        let has_saved_style = if let Some(json) = crate::web_storage::load_style() {
            if let Ok(saved_style) = serde_json::from_str::<egui::Style>(&json) {
                cc.egui_ctx.set_global_style(saved_style);
                true
            } else {
                false
            }
        } else {
            false
        };

        // Load user shader presets from localStorage
        let user_shader_presets = crate::web_storage::load_shader_presets();

        // Ensure resize grab radius is comfortable regardless of saved style.
        // For first-time users (no saved style) also apply our custom defaults:
        //   • Monospace font override (instead of Proportional)
        //   • Slightly lighter extreme_bg_color for the canvas area
        let mut style = (*cc.egui_ctx.global_style()).clone();
        style.interaction.resize_grab_radius_side = 10.0;
        style.interaction.resize_grab_radius_corner = 20.0;
        if !has_saved_style {
            style.override_font_id = Some(egui::FontId::monospace(12.0));
            style.visuals.extreme_bg_color = egui::Color32::from_rgb(42, 42, 42);
            style.wrap_mode = Some(egui::TextWrapMode::Truncate);
            // Persist so Preferences → Themes reflects these values immediately.
            if let Ok(json) = serde_json::to_string(&style) {
                crate::web_storage::save_style(&json);
            }
        }
        cc.egui_ctx.set_global_style(style);

        let workspace_tabs = vec![Workspace::Draw, Workspace::Animation];

        Self {
            documents: Vec::new(),
            active_tab: TabSelection::Home,
            next_doc_id: 1,
            next_sprite_number: 1,

            workspace_tabs,
            active_workspace: 0,

            #[cfg(target_arch = "wasm32")]
            moodboard_iframe: crate::web_iframe::FullPanelIframe::new(),
            moodboard_height: 0.0, // 0 = not initialized yet, will be set on first frame
            moodboard_dragging: false,

            active_tool: ActiveTool::Pencil,
            brush_size: 1,
            brush_shape: BrushShape::Circle,
            show_brush_preview: true,
            pixel_perfect: true,
            symmetry: SymmetryMode::default(),
            ink_type: InkType::default(),
            ink_same_in_all_tools: true,
            per_tool_ink: std::collections::HashMap::new(),
            shade_ramp: Vec::new(),
            reference_anchor: crate::panels::reference_inspector::Anchor::Center,
            gradient_shape: GradientShape::default(),
            dither_pattern: DitherPattern::default(),
            fill_settings: FillSettings::default(),
            spray_density: 30,
            custom_brush: None,
            marquee_mode: MarqueeMode::default(),
            selection_mode: SelectionMode::default(),
            lasso_mode: LassoMode::default(),
            draw_mode: DrawMode::default(),
            fill_mode: FillMode::default(),
            line_mode: LineMode::default(),
            shape_mode: ShapeMode::default(),
            contour_mode: ContourMode::default(),
            blur_mode: BlurMode::default(),
            blur_strength: 0.5,
            jumble_intensity: 3,
            clone_source: None,
            clone_aligned: true,
            clone_first_dest: None,
            color_bar: ColorBarState::default(),
            prev_tool: None,

            new_sprite_dialog: NewSpriteDialogState::default(),
            new_tilemap_dialog: NewTilemapDialogState::default(),
            convert_tilemap_dialog: ConvertToTilemapDialogState::default(),
            show_about: false,
            show_crt_window: false,
            shader_editor: {
                let mut se = crate::panels::shader_editor::ShaderEditorState::default();
                se.user_presets = user_shader_presets;
                se
            },
            shader_pending,
            shader_compile_result,
            show_character_panel: false,
            show_pixelate_window: false,
            preview_window: PreviewWindowState::default(),
            pixelate_state: None,
            scale_preview: None,
            debug_windows: DebugWindows::default(),
            save_warning: SaveWarningState::default(),
            paste_import: PasteImportState::default(),
            export_dialog: ExportDialogState::default(),
            loading_frames: None,
            export_done: std::rc::Rc::new(std::cell::Cell::new(false)),
            sprite_sheet_dialog: SpriteSheetDialogState::default(),
            godot_export_dialog: GodotExportDialogState::default(),
            preferences_dialog: PreferencesDialogState::default(),
            preferences,
            keyboard_shortcuts_dialog: KeyboardShortcutsDialogState::default(),
            slicer_dialog: SpriteSheetSlicerState::default(),

            layer_panel_state: LayerPanelState::default(),
            tileset_panel_state: TilesetPanelState::default(),
            layer_clipboard: Vec::new(),
            pixel_clipboard: None,

            right_panel_width: 220.0,
            godot_panel_width: 240.0,
            layers_panel_height: 200.0,
            show_tileset_sidebar: false,
            space_held: false,

            godot_plugin_enabled: crate::web_storage::load_godot_plugin_enabled(),
            show_plugin_panel: false,

            font_manager: FontManager::new(),
            text_settings: TextToolSettings::default(),

            icon_cache: IconCache::new(),
            recent_files: RecentFiles::new(),

            auth: crate::auth::AuthState::new(),

            #[cfg(target_arch = "wasm32")]
            cloud_dialog: crate::cloud_storage::CloudDialog::default(),

            #[cfg(target_arch = "wasm32")]
            pending_io: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
            #[cfg(target_arch = "wasm32")]
            egui_ctx: None,

            #[cfg(target_arch = "wasm32")]
            session_recovery_available: false,
            #[cfg(target_arch = "wasm32")]
            last_auto_save: 0.0,
            #[cfg(target_arch = "wasm32")]
            auto_save_pending: false,
            #[cfg(target_arch = "wasm32")]
            idb_startup_done: false,
            #[cfg(target_arch = "wasm32")]
            payment_return_checked: false,
            #[cfg(target_arch = "wasm32")]
            unload_handler_registered: false,
            #[cfg(target_arch = "wasm32")]
            recent_files_state: RecentFilesState::new(),
        }
    }

    fn next_doc_id(&mut self) -> DocId {
        let id = DocId(self.next_doc_id);
        self.next_doc_id += 1;
        id
    }

    fn active_doc(&self) -> Option<&Document> {
        match self.active_tab {
            TabSelection::Document(id) => self.documents.iter().find(|d| d.id == id),
            _ => None,
        }
    }

    fn active_doc_mut(&mut self) -> Option<&mut Document> {
        match self.active_tab {
            TabSelection::Document(id) => self.documents.iter_mut().find(|d| d.id == id),
            _ => None,
        }
    }

    fn add_document(&mut self, mut doc: Document) {
        doc.undo_memory_limit = self.preferences.undo_memory_limit_bytes();
        let id = doc.id;
        self.documents.push(doc);
        self.active_tab = TabSelection::Document(id);
    }

    fn workspace_label(&self, ws: &Workspace) -> String {
        match ws {
            Workspace::Draw => "Draw".to_string(),
            Workspace::Animation => "Animation".to_string(),
        }
    }

    /// Force-close a document without any save prompt.
    fn close_document_force(&mut self, id: DocId) {
        let idx = self.documents.iter().position(|d| d.id == id);
        if let Some(idx) = idx {
            self.documents.remove(idx);
            // Switch to adjacent tab or home
            if self.active_tab == TabSelection::Document(id) {
                if !self.documents.is_empty() {
                    let new_idx = idx.min(self.documents.len() - 1);
                    self.active_tab = TabSelection::Document(self.documents[new_idx].id);
                } else {
                    self.active_tab = TabSelection::Home;
                }
            }
        }
    }

    /// Request to close a tab. If dirty, shows a save warning dialog first.
    fn request_close_tab(&mut self, id: DocId) {
        if let Some(doc) = self.documents.iter().find(|d| d.id == id) {
            if doc.dirty {
                self.save_warning = SaveWarningState {
                    open: true,
                    doc_id: id,
                    doc_name: doc.display_name(),
                    intent: SaveWarningIntent::CloseTab,
                    remaining_dirty: Vec::new(),
                };
            } else {
                self.close_document_force(id);
            }
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn is_browser_fullscreen() -> bool {
        let doc = web_sys::window()
            .and_then(|w| w.document());
        if let Some(doc) = doc {
            doc.fullscreen_element().is_some()
        } else {
            false
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn is_browser_fullscreen() -> bool { false }

    #[cfg(target_arch = "wasm32")]
    fn toggle_browser_fullscreen(enter: bool) {
        let Some(window) = web_sys::window() else { return };
        let Some(doc) = window.document() else { return };
        if enter {
            if let Some(el) = doc.document_element() {
                let _ = el.request_fullscreen();
            }
        } else {
            doc.exit_fullscreen();
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn toggle_browser_fullscreen(_enter: bool) {}

    /// Request to quit the app. Checks all dirty docs, prompts one at a time.
    fn request_quit(&mut self, ctx: &egui::Context) {
        let dirty_ids: Vec<DocId> = self.documents.iter()
            .filter(|d| d.dirty)
            .map(|d| d.id)
            .collect();

        if dirty_ids.is_empty() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            #[cfg(target_arch = "wasm32")]
            crate::pwa::close_window();
        } else {
            // Start asking about the first dirty doc
            let first_id = dirty_ids[0];
            let remaining: Vec<DocId> = dirty_ids[1..].to_vec();
            if let Some(doc) = self.documents.iter().find(|d| d.id == first_id) {
                self.save_warning = SaveWarningState {
                    open: true,
                    doc_id: first_id,
                    doc_name: doc.display_name(),
                    intent: SaveWarningIntent::QuitApp,
                    remaining_dirty: remaining,
                };
            }
        }
    }

    fn next_sprite_name(&mut self) -> String {
        let name = format!("Sprite-{:04}", self.next_sprite_number);
        self.next_sprite_number += 1;
        name
    }

    fn create_new_sprite(&mut self, width: u32, height: u32, color_mode: ColorMode, background: NewSpriteBackground, custom_color: [f32; 4]) {
        let sprite = Sprite::new(width, height, color_mode);
        let id = self.next_doc_id();
        let name = self.next_sprite_name();
        let mut doc = Document::new(id, name, sprite);

        let bg_layer_id = doc.sprite.active_layer_id().unwrap();

        match background {
            NewSpriteBackground::Transparent => {
                // Single layer: rename to "Layer 1", unlock, fill transparent
                if let Some(layer) = doc.sprite.get_layer_mut(bg_layer_id) {
                    let common = layer.common_mut();
                    common.name = "Layer 1".to_string();
                    common.editable = true;
                }
                if let Some(cel) = doc.sprite.get_cel(bg_layer_id, 0) {
                    let img_ref = cel.image.clone();
                    let mut img = img_ref.write().unwrap();
                    for y in 0..img.height() {
                        for x in 0..img.width() {
                            img.set_pixel_rgba(x, y, Rgba::TRANSPARENT);
                        }
                    }
                }
            }
            _ => {
                // Two layers: locked "Background" + unlocked "Layer 2"
                // Mark the bottom layer as a background layer (locked)
                if let Some(Layer::Image(img_layer)) = doc.sprite.get_layer_mut(bg_layer_id) {
                    img_layer.is_background = true;
                    img_layer.common.editable = false;
                }
                // Fill background with chosen color
                let fill_color = match background {
                    NewSpriteBackground::White => None, // already white
                    NewSpriteBackground::Black => Some(Rgba::new(0, 0, 0, 255)),
                    NewSpriteBackground::Custom => Some(Rgba::new(
                        (custom_color[0] * 255.0) as u8,
                        (custom_color[1] * 255.0) as u8,
                        (custom_color[2] * 255.0) as u8,
                        (custom_color[3] * 255.0) as u8,
                    )),
                    _ => unreachable!(),
                };
                if let Some(color) = fill_color {
                    if let Some(cel) = doc.sprite.get_cel(bg_layer_id, 0) {
                        let img_ref = cel.image.clone();
                        let mut img = img_ref.write().unwrap();
                        for y in 0..img.height() {
                            for x in 0..img.width() {
                                img.set_pixel_rgba(x, y, color);
                            }
                        }
                    }
                }
                // Add "Layer 2" above background (unlocked, transparent, active)
                doc.sprite.add_image_layer("Layer 2");

            }
        }

        // Reset pencil color: white for black background, black for everything else
        if matches!(background, NewSpriteBackground::Black) {
            self.color_bar.fg_color = [1.0, 1.0, 1.0, 1.0];
            self.color_bar.fg_hsv = [0.0, 0.0, 1.0];
        } else {
            self.color_bar.fg_color = [0.0, 0.0, 0.0, 1.0];
            self.color_bar.fg_hsv = [0.0, 0.0, 0.0];
        }

        self.add_document(doc);
    }

    fn create_tool_loop_with_color(&self, color: Rgba, source_image: Option<&Image>, shade_forward: bool) -> ToolLoop {
        let (controller, intertwine, trace_policy): (
            Box<dyn yoyopix_tools::Controller>,
            Box<dyn yoyopix_tools::Intertwine>,
            TracePolicy,
        ) = match self.active_tool {
            ActiveTool::Pencil | ActiveTool::Eraser => {
                // Pixel-perfect filtering is handled by ToolLoop's streaming filter,
                // so always use AsLines here for Bresenham interpolation.
                (Box::new(FreehandController::new()), Box::new(AsLines), TracePolicy::Accumulate)
            },
            ActiveTool::Line => (
                Box::new(TwoPointsController::new()), Box::new(AsLines), TracePolicy::Preview,
            ),
            ActiveTool::Curve => (
                Box::new(TwoPointsController::new()), Box::new(AsBezierCurve), TracePolicy::Preview,
            ),
            ActiveTool::Rectangle => (
                Box::new(TwoPointsController::new()), Box::new(AsRectangle), TracePolicy::Preview,
            ),
            ActiveTool::FilledRect => (
                Box::new(TwoPointsController::new()), Box::new(AsFilledRect), TracePolicy::Preview,
            ),
            ActiveTool::Ellipse => (
                Box::new(TwoPointsController::new()), Box::new(AsEllipse), TracePolicy::Preview,
            ),
            ActiveTool::FilledEllipse => (
                Box::new(TwoPointsController::new()), Box::new(AsFilledEllipse), TracePolicy::Preview,
            ),
            ActiveTool::Spray | ActiveTool::Blur | ActiveTool::Jumble | ActiveTool::CloneStamp => {
                (Box::new(FreehandController::new()), Box::new(AsLines), TracePolicy::Accumulate)
            },
            ActiveTool::Contour => (
                Box::new(PathController::new()), Box::new(AsFilledContour), TracePolicy::Preview,
            ),
            ActiveTool::Polygon => (
                Box::new(TwoPointsController::new()), Box::new(AsFilledContour), TracePolicy::Preview,
            ),
            ActiveTool::Move | ActiveTool::Crop | ActiveTool::FloodFill | ActiveTool::Eyedropper | ActiveTool::Gradient |
            ActiveTool::RectSelect | ActiveTool::EllipseSelect | ActiveTool::MagicWand |
            ActiveTool::Lasso | ActiveTool::PolygonalLasso | ActiveTool::MagneticLasso |
            ActiveTool::Text => (
                Box::new(FreehandController::new()), Box::new(AsPixels), TracePolicy::Accumulate,
            ),
        };

        let point_shape: Box<dyn yoyopix_tools::PointShape> = if self.active_tool == ActiveTool::Spray {
            Box::new(SprayShape::new(self.spray_density))
        } else if self.brush_shape == BrushShape::Custom {
            if let Some(ref pattern) = self.custom_brush {
                Box::new(CustomBrushShape::new(pattern.clone()))
            } else {
                Box::new(PixelShape)
            }
        } else if self.brush_size <= 1 {
            Box::new(PixelShape)
        } else {
            match self.brush_shape {
                BrushShape::Circle => Box::new(CircleShape),
                BrushShape::Square => Box::new(SquareShape),
                BrushShape::Custom => Box::new(PixelShape),
            }
        };

        let ink: Box<dyn yoyopix_tools::Ink> = match self.active_tool {
            ActiveTool::Eraser => Box::new(EraseInk),
            ActiveTool::Blur => {
                if let Some(src) = source_image {
                    Box::new(BlurInk::new(src, self.blur_strength))
                } else {
                    Box::new(PaintInk) // fallback if no source
                }
            },
            ActiveTool::Jumble => {
                if let Some(src) = source_image {
                    Box::new(JumbleInk::new(src, self.jumble_intensity))
                } else {
                    Box::new(PaintInk) // fallback if no source
                }
            },
            ActiveTool::CloneStamp => {
                if let (Some(src), Some(clone_src)) = (source_image, self.clone_source) {
                    if self.clone_aligned {
                        if let Some(first_dest) = self.clone_first_dest {
                            // Aligned mode with established offset — reuse it
                            let off_x = clone_src.x - first_dest.x;
                            let off_y = clone_src.y - first_dest.y;
                            Box::new(CloneStampInk::new_with_offset(src, off_x, off_y))
                        } else {
                            // Aligned mode, first stroke — compute offset lazily
                            Box::new(CloneStampInk::new_lazy(src, clone_src.x, clone_src.y))
                        }
                    } else {
                        // Non-aligned: always compute offset lazily per stroke
                        Box::new(CloneStampInk::new_lazy(src, clone_src.x, clone_src.y))
                    }
                } else {
                    Box::new(PaintInk) // fallback: no source set
                }
            },
            _ => match self.ink_type {
                InkType::Simple => Box::new(PaintInk),
                InkType::AlphaBlend => Box::new(AlphaBlendInk),
                InkType::Replace => Box::new(ReplaceInk),
                InkType::LockAlpha => Box::new(LockAlphaInk),
                InkType::ShadingDarken => Box::new(ShadingInk::darken(32)),
                InkType::ShadingLighten => Box::new(ShadingInk::lighten(32)),
                InkType::Shading => {
                    if shade_forward {
                        Box::new(ShadeRampInk::forward(self.shade_ramp.clone()))
                    } else {
                        Box::new(ShadeRampInk::backward(self.shade_ramp.clone()))
                    }
                },
                InkType::Tint => Box::new(TintInk::new(0.5)),
            },
        };

        let actual_color = match self.active_tool {
            ActiveTool::Eraser => Rgba::TRANSPARENT,
            _ => color,
        };

        ToolLoop::new(controller, intertwine, point_shape, ink, self.brush_size, actual_color, trace_policy, self.pixel_perfect)
    }

    fn create_tool_loop(&self, source_image: Option<&Image>) -> ToolLoop {
        self.create_tool_loop_with_color(self.color_bar.fg_rgba(), source_image, true)
    }

    fn create_bg_tool_loop(&self, source_image: Option<&Image>) -> ToolLoop {
        self.create_tool_loop_with_color(self.color_bar.bg_rgba(), source_image, false)
    }

    fn mirror_count(&self) -> usize {
        match self.symmetry {
            SymmetryMode::None => 0,
            SymmetryMode::Horizontal | SymmetryMode::Vertical => 1,
            SymmetryMode::Both => 3,
        }
    }

    fn update_mirror_tool_loops(&self, doc: &mut Document, source_image: Option<&Image>) {
        let needed = self.mirror_count();
        let sel_mask = doc.selection.clone();
        if doc.tool_loops_mirror.len() != needed {
            doc.tool_loops_mirror.clear();
            for _ in 0..needed {
                let mut tl = self.create_tool_loop(source_image);
                tl.set_selection_mask(sel_mask.clone());
                tl.set_manages_backup(false);
                doc.tool_loops_mirror.push(tl);
            }
        } else {
            let needs_refresh = doc.tool_loops_mirror.iter().any(|tl| !tl.is_active())
                && doc.tool_loop.as_ref().map_or(true, |tl| !tl.is_active());
            if needs_refresh {
                doc.tool_loops_mirror.clear();
                for _ in 0..needed {
                    let mut tl = self.create_tool_loop(source_image);
                    tl.set_selection_mask(sel_mask.clone());
                    tl.set_manages_backup(false);
                    doc.tool_loops_mirror.push(tl);
                }
            }
        }
    }

    fn update_bg_mirror_tool_loops(&self, doc: &mut Document, source_image: Option<&Image>) {
        let needed = self.mirror_count();
        let sel_mask = doc.selection.clone();
        if doc.bg_tool_loops_mirror.len() != needed {
            doc.bg_tool_loops_mirror.clear();
            for _ in 0..needed {
                let mut tl = self.create_bg_tool_loop(source_image);
                tl.set_selection_mask(sel_mask.clone());
                tl.set_manages_backup(false);
                doc.bg_tool_loops_mirror.push(tl);
            }
        } else {
            let needs_refresh = doc.bg_tool_loops_mirror.iter().any(|tl| !tl.is_active())
                && doc.bg_tool_loop.as_ref().map_or(true, |tl| !tl.is_active());
            if needs_refresh {
                doc.bg_tool_loops_mirror.clear();
                for _ in 0..needed {
                    let mut tl = self.create_bg_tool_loop(source_image);
                    tl.set_selection_mask(sel_mask.clone());
                    tl.set_manages_backup(false);
                    doc.bg_tool_loops_mirror.push(tl);
                }
            }
        }
    }

    fn do_eyedropper(&mut self, x: i32, y: i32) {
        // Read pixel color from document, then update global state.
        // Reference layers take precedence: if the click lands inside a visible
        // reference layer's on-canvas rect, sample from the cached capture frame
        // instead of the sprite data underneath.
        let color = sample_reference_pixel(self.active_doc().map(|d| &d.sprite), x, y)
            .or_else(|| {
                let doc = self.active_doc()?;
                let layer_id = doc.active_layer_id()?;
                let frame = doc.active_frame();
                let palette = doc.sprite.palette().clone();
                let cel = doc.sprite.get_cel(layer_id, frame)?;
                let img = cel.image.read().unwrap();
                if x >= 0 && y >= 0 && (x as u32) < img.width() && (y as u32) < img.height() {
                    Some(img.get_pixel_rgba_with_palette(x as u32, y as u32, &palette))
                } else {
                    None
                }
            });
        if let Some(color) = color {
            self.color_bar.fg_color = [
                color.r as f32 / 255.0, color.g as f32 / 255.0,
                color.b as f32 / 255.0, color.a as f32 / 255.0,
            ];
            self.color_bar.sync_fg_hsv_from_rgb();
            if let Some(prev) = self.prev_tool.take() {
                if !self.ink_same_in_all_tools && prev != self.active_tool {
                    self.per_tool_ink.insert(self.active_tool, self.ink_type);
                    if let Some(&saved) = self.per_tool_ink.get(&prev) {
                        self.ink_type = saved;
                    }
                }
                self.active_tool = prev;
            }
        }
    }

    fn do_eyedropper_bg(&mut self, x: i32, y: i32) {
        // Same reference-priority sampling as primary eyedropper, but writes BG.
        let color = sample_reference_pixel(self.active_doc().map(|d| &d.sprite), x, y)
            .or_else(|| {
                let doc = self.active_doc()?;
                let layer_id = doc.active_layer_id()?;
                let frame = doc.active_frame();
                let palette = doc.sprite.palette().clone();
                let cel = doc.sprite.get_cel(layer_id, frame)?;
                let img = cel.image.read().unwrap();
                if x >= 0 && y >= 0 && (x as u32) < img.width() && (y as u32) < img.height() {
                    Some(img.get_pixel_rgba_with_palette(x as u32, y as u32, &palette))
                } else {
                    None
                }
            });
        if let Some(color) = color {
            self.color_bar.bg_color = [
                color.r as f32 / 255.0, color.g as f32 / 255.0,
                color.b as f32 / 255.0, color.a as f32 / 255.0,
            ];
            self.color_bar.sync_bg_hsv_from_rgb();
        }
    }

    fn grab_brush_from_layer(&mut self) {
        // Read brush data from document, then update global state
        let pattern = {
            let doc = match self.active_doc() {
                Some(d) => d,
                None => return,
            };
            let layer_id = match doc.active_layer_id() { Some(id) => id, None => return };
            let frame = doc.active_frame();
            let cel = match doc.sprite.get_cel(layer_id, frame) { Some(c) => c, None => return };
            let img = cel.image.read().unwrap();
            let w = img.width();
            let h = img.height();
            let data = img.data();
            CustomBrushPattern::from_image(data, w, h)
        };
        if !pattern.is_empty() {
            self.custom_brush = Some(pattern);
            self.brush_shape = BrushShape::Custom;
        }
    }

    fn clear_custom_brush(&mut self) {
        self.custom_brush = None;
        if self.brush_shape == BrushShape::Custom {
            self.brush_shape = BrushShape::Circle;
        }
    }

    fn process_palette_actions(&mut self, actions: Vec<PaletteAction>) {
        for action in actions {
            match action {
                PaletteAction::SetForeground(_idx) => {}
                PaletteAction::SetBackground(_idx) => {}
                PaletteAction::EditColor(idx, color) => {
                    if let Some(doc) = self.active_doc_mut() {
                        doc.sprite.palette_mut().set_color(idx, color);
                        doc.dirty = true;
                    }
                }
                PaletteAction::AddColor(color) => {
                    if let Some(doc) = self.active_doc_mut() {
                        let current_len = doc.sprite.palette().len();
                        if current_len < 256 {
                            // Grow palette by one and set the new slot
                            let new_idx = current_len as u8;
                            doc.sprite.palette_mut().resize(current_len + 1);
                            doc.sprite.palette_mut().set_color(new_idx, color);
                            doc.dirty = true;
                        }
                    }
                }
                PaletteAction::RemoveColor(idx) => {
                    if let Some(doc) = self.active_doc_mut() {
                        doc.sprite.palette_mut().remove(idx);
                        doc.dirty = true;
                    }
                    // Clear selection if the removed index is now out of bounds
                    let new_len = self.active_doc().map(|d| d.sprite.palette().len()).unwrap_or(0);
                    if let Some(sel) = self.color_bar.selected_palette_index {
                        if sel as usize >= new_len {
                            self.color_bar.selected_palette_index = if new_len > 0 {
                                Some((new_len - 1) as u8)
                            } else {
                                None
                            };
                        }
                    }
                }
                PaletteAction::Resize(new_size) => {
                    if let Some(doc) = self.active_doc_mut() {
                        doc.sprite.palette_mut().resize(new_size);
                        doc.dirty = true;
                    }
                }
                PaletteAction::SortPalette(order) => {
                    if let Some(doc) = self.active_doc_mut() {
                        doc.sprite.palette_mut().sort_by_order(order);
                        doc.dirty = true;
                    }
                }
                PaletteAction::ReversePalette => {
                    if let Some(doc) = self.active_doc_mut() {
                        doc.sprite.palette_mut().reverse();
                        doc.dirty = true;
                    }
                }
                PaletteAction::LoadPalette(pal) => {
                    if let Some(doc) = self.active_doc_mut() {
                        *doc.sprite.palette_mut() = pal;
                        doc.dirty = true;
                    }
                }
                PaletteAction::LoadPaletteFromFile => {
                    #[cfg(target_arch = "wasm32")]
                    {
                        let queue = self.pending_io.clone();
                        let ctx = self.egui_ctx.clone();
                        wasm_bindgen_futures::spawn_local(async move {
                            match crate::web_fs::pick_and_open_filtered("GIMP Palette", &[".gpl"]).await {
                                Ok((bytes, _name)) => {
                                    match yoyopix_io::import_gpl_from_bytes(&bytes) {
                                        Ok((pal, _pal_name)) => {
                                            queue.lock().unwrap().push(WebIoMessage::PaletteLoaded(pal));
                                        }
                                        Err(e) => {
                                            queue.lock().unwrap().push(WebIoMessage::Error(
                                                format!("Failed to parse GPL: {}", e),
                                            ));
                                        }
                                    }
                                }
                                Err(e) => {
                                    if !e.contains("AbortError") && !e.contains("user aborted") {
                                        queue.lock().unwrap().push(WebIoMessage::Error(
                                            format!("Open palette failed: {}", e),
                                        ));
                                    }
                                }
                            }
                            if let Some(ctx) = ctx {
                                ctx.request_repaint();
                            }
                        });
                    }
                }
                PaletteAction::LoadDefaultPalette => {
                    // Try loading from localStorage first, fall back to default
                    #[cfg(target_arch = "wasm32")]
                    {
                        if let Some(bytes) = crate::web_storage::load_default_palette() {
                            if let Ok((pal, _name)) = yoyopix_io::import_gpl_from_bytes(&bytes) {
                                if let Some(doc) = self.active_doc_mut() {
                                    *doc.sprite.palette_mut() = pal;
                                    doc.dirty = true;
                                }
                                continue;
                            }
                        }
                    }
                    if let Some(doc) = self.active_doc_mut() {
                        *doc.sprite.palette_mut() = yoyopix_core::Palette::default_256();
                        doc.dirty = true;
                    }
                }
                PaletteAction::SavePalette => {
                    #[cfg(target_arch = "wasm32")]
                    {
                        if let Some(doc) = self.active_doc() {
                            let bytes = yoyopix_io::export_gpl_to_bytes(
                                doc.sprite.palette(),
                                &doc.display_name(),
                            );
                            let ctx = self.egui_ctx.clone();
                            wasm_bindgen_futures::spawn_local(async move {
                                match crate::web_fs::pick_and_save("palette.gpl", "GIMP Palette", ".gpl", &bytes).await {
                                    Ok(_) => { log::info!("Palette saved"); }
                                    Err(e) => {
                                        if !e.contains("AbortError") && !e.contains("user aborted") {
                                            log::error!("Save palette failed: {}", e);
                                        }
                                    }
                                }
                                if let Some(ctx) = ctx {
                                    ctx.request_repaint();
                                }
                            });
                        }
                    }
                }
                PaletteAction::SavePaletteAsPreset => {
                    #[cfg(target_arch = "wasm32")]
                    {
                        if let Some(doc) = self.active_doc() {
                            let name = doc.display_name();
                            let bytes = yoyopix_io::export_gpl_to_bytes(
                                doc.sprite.palette(),
                                &name,
                            );
                            crate::web_storage::save_user_preset(&name, &bytes);
                            // Refresh presets
                            self.color_bar.preset_panel.presets_loaded = false;
                        }
                    }
                }
                PaletteAction::SavePaletteAsDefault => {
                    #[cfg(target_arch = "wasm32")]
                    {
                        if let Some(doc) = self.active_doc() {
                            let bytes = yoyopix_io::export_gpl_to_bytes(
                                doc.sprite.palette(),
                                "Default",
                            );
                            crate::web_storage::save_default_palette(&bytes);
                        }
                    }
                }
                PaletteAction::QuantizeCanvas(max_colors) => {
                    if let Some(doc) = self.active_doc_mut() {
                        let frame = doc.sprite.active_frame();
                        let composited = yoyopix_render::composite_frame_for_export(&doc.sprite, frame);
                        let mut palette = yoyopix_core::Palette::from_image_quantized(&composited, max_colors);
                        palette.sort_by_order(yoyopix_core::PaletteSortOrder::Luminance);
                        *doc.sprite.palette_mut() = palette;
                        doc.dirty = true;
                    }
                }
            }
        }
    }

    fn file_open(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let file = rfd::FileDialog::new()
                .add_filter("YoSprite Project", &["yoyo"])
                .add_filter("Images", &["png", "gif", "ase", "aseprite"])
                .add_filter("PNG", &["png"])
                .add_filter("GIF", &["gif"])
                .add_filter("Aseprite", &["ase", "aseprite"])
                .add_filter("All Files", &["*"])
                .pick_file();

            if let Some(path) = file {
                self.open_file(path);
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let queue = self.pending_io.clone();
            let ctx = self.egui_ctx.clone();
            wasm_bindgen_futures::spawn_local(async move {
                match crate::web_fs::pick_and_open().await {
                    Ok((bytes, file_name, handle)) => {
                        let ext = file_name.rsplit('.').next()
                            .unwrap_or("").to_lowercase();
                        let result = match ext.as_str() {
                            "yoyo" => yoyopix_io::import_yoyo_from_bytes(&bytes),
                            "gif" => yoyopix_io::import_gif_from_bytes(&bytes),
                            "ase" | "aseprite" => yoyopix_io::import_ase_from_bytes(&bytes),
                            _ => yoyopix_io::import_png_from_bytes(&bytes),
                        };
                        match result {
                            Ok(sprite) => {
                                queue.lock().unwrap().push(WebIoMessage::Opened {
                                    sprite, file_name, handle,
                                });
                            }
                            Err(e) => {
                                queue.lock().unwrap().push(WebIoMessage::Error(
                                    format!("Failed to open file: {}", e),
                                ));
                            }
                        }
                    }
                    Err(e) => {
                        if !e.contains("AbortError") && !e.contains("user aborted") {
                            queue.lock().unwrap().push(WebIoMessage::Error(
                                format!("Open failed: {}", e),
                            ));
                        }
                    }
                }
                if let Some(ctx) = ctx { ctx.request_repaint(); }
            });
        }
    }

    /// Open a file picker to select a sprite sheet image for the slicer dialog.
    fn file_import_sprite_sheet(&mut self) {
        #[cfg(target_arch = "wasm32")]
        {
            let queue = self.pending_io.clone();
            let ctx = self.egui_ctx.clone();
            wasm_bindgen_futures::spawn_local(async move {
                match crate::web_fs::pick_and_open().await {
                    Ok((bytes, file_name, _handle)) => {
                        match image::load_from_memory(&bytes) {
                            Ok(img) => {
                                let rgba = img.to_rgba8();
                                let width = rgba.width();
                                let height = rgba.height();
                                let data = rgba.into_raw();
                                queue.lock().unwrap().push(WebIoMessage::SlicerOpened {
                                    rgba_data: data, width, height, file_name,
                                });
                            }
                            Err(e) => {
                                queue.lock().unwrap().push(WebIoMessage::Error(
                                    format!("Failed to decode image: {}", e),
                                ));
                            }
                        }
                    }
                    Err(e) => {
                        if !e.contains("AbortError") && !e.contains("user aborted") {
                            queue.lock().unwrap().push(WebIoMessage::Error(
                                format!("Open failed: {}", e),
                            ));
                        }
                    }
                }
                if let Some(ctx) = ctx { ctx.request_repaint(); }
            });
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn open_file(&mut self, path: PathBuf) {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
        let result = match ext.as_str() {
            "yoyo" => yoyopix_io::import_yoyo(&path),
            "gif" => yoyopix_io::import_gif(&path),
            "ase" | "aseprite" => yoyopix_io::import_ase(&path),
            _ => yoyopix_io::import_png(&path),
        };
        match result {
            Ok(sprite) => {
                let id = self.next_doc_id();
                let file_name = path.file_stem()
                    .and_then(|n| n.to_str())
                    .unwrap_or("Untitled")
                    .to_string();
                let mut doc = Document::new(id, file_name, sprite);
                doc.file_path = Some(path.clone());
                self.add_document(doc);
                self.recent_files.add(path);
            }
            Err(e) => { log::error!("Failed to open file: {}", e); }
        }
    }

    /// Handle files dropped onto the window (drag-and-drop import).
    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        if self.auth.requires_login() { return; }
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if dropped.is_empty() { return; }

        for file in dropped {
            let name = file.name.clone();

            // Get bytes: on web from file.bytes, on desktop from file.path
            let bytes = if let Some(bytes) = &file.bytes {
                bytes.to_vec()
            } else {
                #[cfg(not(target_arch = "wasm32"))]
                {
                    if let Some(ref path) = file.path {
                        match std::fs::read(path) {
                            Ok(b) => b,
                            Err(e) => {
                                log::error!("Failed to read dropped file '{}': {}", name, e);
                                continue;
                            }
                        }
                    } else {
                        log::error!("Dropped file '{}' has no bytes or path", name);
                        continue;
                    }
                }
                #[cfg(target_arch = "wasm32")]
                {
                    log::error!("Dropped file '{}' has no bytes", name);
                    continue;
                }
            };

            let ext = name.rsplit('.').next().unwrap_or("").to_lowercase();

            let result = match ext.as_str() {
                "yoyo" => yoyopix_io::import_yoyo_from_bytes(&bytes),
                "gif" => yoyopix_io::import_gif_from_bytes(&bytes),
                "ase" | "aseprite" => yoyopix_io::import_ase_from_bytes(&bytes),
                _ => yoyopix_io::import_png_from_bytes(&bytes),
            };

            match result {
                Ok(sprite) => {
                    let id = self.next_doc_id();
                    let stem = name.rsplit_once('.')
                        .map(|(s, _)| s.to_string())
                        .unwrap_or_else(|| name.clone());
                    let doc = Document::new(id, stem, sprite);
                    self.add_document(doc);
                    // No file_path/file_handle set — user must "Save As"
                }
                Err(e) => {
                    log::error!("Failed to import dropped file '{}': {}", name, e);
                }
            }
        }
    }

    /// Show a dark overlay with "Drop image to open" when files are hovering.
    fn show_drop_overlay(&self, ctx: &egui::Context) {
        let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
        if !hovering { return; }

        let screen = ctx.screen_rect();
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("drop_overlay"),
        ));

        // Semi-transparent dark background
        painter.rect_filled(screen, 0.0, egui::Color32::from_black_alpha(160));

        // Dashed border inset 16px
        let inset = screen.shrink(16.0);
        let dash_len = 10.0;
        let gap_len = 6.0;
        let stroke = egui::Stroke::new(2.0, egui::Color32::WHITE);

        // Draw dashed rectangle (top, bottom, left, right)
        for (start, end) in [
            (inset.left_top(), inset.right_top()),
            (inset.left_bottom(), inset.right_bottom()),
            (inset.left_top(), inset.left_bottom()),
            (inset.right_top(), inset.right_bottom()),
        ] {
            let dir = (end - start).normalized();
            let total = start.distance(end);
            let mut pos = 0.0;
            while pos < total {
                let seg_end = (pos + dash_len).min(total);
                painter.line_segment(
                    [start + dir * pos, start + dir * seg_end],
                    stroke,
                );
                pos = seg_end + gap_len;
            }
        }

        // Centered text
        let center = screen.center();
        painter.text(
            center + egui::vec2(0.0, -12.0),
            egui::Align2::CENTER_CENTER,
            "Drop image to open",
            egui::FontId::proportional(24.0),
            egui::Color32::WHITE,
        );
        painter.text(
            center + egui::vec2(0.0, 16.0),
            egui::Align2::CENTER_CENTER,
            "A new tab will be created for each file",
            egui::FontId::proportional(14.0),
            egui::Color32::from_white_alpha(160),
        );
    }

    fn file_save(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            // Clone path to avoid borrow conflict
            let path = self.active_doc().and_then(|d| d.file_path.clone());
            if let Some(path) = path {
                self.save_to(path);
            } else {
                self.file_save_as();
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let doc = match self.active_doc() {
                Some(d) => d,
                None => return,
            };
            // If we already have a handle, write directly (no dialog)
            if let Some(ref handle) = doc.file_handle {
                let data = match yoyopix_io::export_yoyo_to_bytes(&doc.sprite) {
                    Ok(d) => d,
                    Err(e) => { log::error!("Failed to serialize: {}", e); return; }
                };
                let handle = handle.clone();
                let doc_id = doc.id;
                let file_name = doc.display_name();
                let queue = self.pending_io.clone();
                let ctx = self.egui_ctx.clone();
                wasm_bindgen_futures::spawn_local(async move {
                    match crate::web_fs::write_to_handle(&handle, &data, &file_name).await {
                        Ok(()) => {
                            queue.lock().unwrap().push(WebIoMessage::Saved {
                                doc_id, handle, file_name,
                            });
                        }
                        Err(e) => {
                            queue.lock().unwrap().push(WebIoMessage::Error(
                                format!("Save failed: {}", e),
                            ));
                        }
                    }
                    if let Some(ctx) = ctx { ctx.request_repaint(); }
                });
            } else {
                self.file_save_as();
            }
        }
    }

    fn file_save_as(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let default_name = self.active_doc()
                .map(|d| format!("{}.yoyo", d.display_name()))
                .unwrap_or_else(|| "sprite.yoyo".to_string());
            let file = rfd::FileDialog::new()
                .set_file_name(&default_name)
                .add_filter("YoSprite Project", &["yoyo"])
                .add_filter("PNG", &["png"])
                .save_file();
            if let Some(path) = file { self.save_to(path); }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let doc = match self.active_doc() {
                Some(d) => d,
                None => return,
            };
            let suggested = format!("{}.yoyo", doc.display_name());
            let data = match yoyopix_io::export_yoyo_to_bytes(&doc.sprite) {
                Ok(d) => d,
                Err(e) => { log::error!("Failed to serialize: {}", e); return; }
            };
            let doc_id = doc.id;
            let queue = self.pending_io.clone();
            let ctx = self.egui_ctx.clone();
            wasm_bindgen_futures::spawn_local(async move {
                match crate::web_fs::pick_and_save(&suggested, "YoSprite Project", ".yoyo", &data).await {
                    Ok((handle, file_name)) => {
                        queue.lock().unwrap().push(WebIoMessage::Saved {
                            doc_id, handle, file_name,
                        });
                    }
                    Err(e) => {
                        // User cancellation shows as an AbortError — don't log as error
                        if !e.contains("AbortError") && !e.contains("user aborted") {
                            queue.lock().unwrap().push(WebIoMessage::Error(
                                format!("Save As failed: {}", e),
                            ));
                        }
                    }
                }
                if let Some(ctx) = ctx { ctx.request_repaint(); }
            });
        }
    }

    /// Open the cloud file browser dialog in "Open" mode, trigger file listing.
    #[cfg(target_arch = "wasm32")]
    fn cloud_open(&mut self, provider: crate::cloud_storage::CloudProvider, ctx: &egui::Context) {
        self.cloud_dialog.open = true;
        self.cloud_dialog.mode = crate::cloud_storage::CloudDialogMode::Open;
        self.cloud_dialog.provider = provider;
        self.cloud_dialog.files.clear();
        self.cloud_dialog.selected_index = None;
        self.cloud_dialog.error = None;
        self.cloud_dialog.loading = true;
        self.cloud_dialog.breadcrumb.clear();
        self.cloud_dialog.creating_folder = false;
        self.cloud_dialog.new_folder_name.clear();
        self.cloud_dialog.renaming_index = None;
        self.cloud_dialog.rename_text.clear();
        self.cloud_dialog.confirm_delete_index = None;

        crate::cloud_storage::cloud_list_files(
            provider,
            String::new(), // root
            self.pending_io.clone(),
            Some(ctx.clone()),
        );
    }

    /// Save the active document to cloud storage.
    #[cfg(target_arch = "wasm32")]
    fn cloud_save(&mut self, provider: crate::cloud_storage::CloudProvider, ctx: &egui::Context) {
        self.cloud_dialog.open = true;
        self.cloud_dialog.mode = crate::cloud_storage::CloudDialogMode::Save;
        self.cloud_dialog.provider = provider;
        self.cloud_dialog.files.clear();
        self.cloud_dialog.selected_index = None;
        self.cloud_dialog.error = None;
        self.cloud_dialog.loading = true;
        self.cloud_dialog.breadcrumb.clear();
        self.cloud_dialog.creating_folder = false;
        self.cloud_dialog.new_folder_name.clear();
        self.cloud_dialog.renaming_index = None;
        self.cloud_dialog.rename_text.clear();
        self.cloud_dialog.confirm_delete_index = None;

        // Pre-fill filename from document
        if let Some(doc) = self.active_doc() {
            self.cloud_dialog.save_filename = format!("{}.yoyo", doc.display_name());
        }

        crate::cloud_storage::cloud_list_files(
            provider,
            String::new(), // root
            self.pending_io.clone(),
            Some(ctx.clone()),
        );
    }

    /// Execute a cloud save (serialize and upload).
    #[cfg(target_arch = "wasm32")]
    fn cloud_do_save(&mut self, provider: crate::cloud_storage::CloudProvider, filename: String, ctx: &egui::Context) {
        let doc = match self.active_doc() {
            Some(d) => d,
            None => return,
        };
        let data = match yoyopix_io::export_yoyo_to_bytes(&doc.sprite) {
            Ok(d) => d,
            Err(e) => { log::error!("Failed to serialize for cloud: {}", e); return; }
        };

        let folder_path = self.cloud_dialog.current_folder_path().to_string();
        crate::cloud_storage::cloud_upload(
            provider,
            data,
            folder_path,
            filename,
            self.pending_io.clone(),
            Some(ctx.clone()),
        );
    }

    /// Execute a cloud open (download and import).
    #[cfg(target_arch = "wasm32")]
    fn cloud_do_open(&mut self, provider: crate::cloud_storage::CloudProvider, path: String, filename: String, ctx: &egui::Context) {
        crate::cloud_storage::cloud_download(
            provider,
            path,
            filename,
            self.pending_io.clone(),
            Some(ctx.clone()),
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn save_to(&mut self, path: PathBuf) {
        let doc = match self.active_doc() {
            Some(d) => d,
            None => return,
        };
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
        let result = match ext.as_str() {
            "yoyo" => yoyopix_io::export_yoyo(&doc.sprite, &path),
            _ => yoyopix_io::export_png(&doc.sprite, doc.active_frame(), &path),
        };
        match result {
            Ok(()) => {
                if let Some(doc) = self.active_doc_mut() {
                    doc.file_path = Some(path.clone());
                    doc.dirty = false;
                }
                self.recent_files.add(path);
            }
            Err(e) => { log::error!("Failed to save file: {}", e); }
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn drain_pending_io(&mut self) {
        let messages: Vec<WebIoMessage> = {
            let mut queue = self.pending_io.lock().unwrap();
            std::mem::take(&mut *queue)
        };
        for msg in messages {
            match msg {
                WebIoMessage::Saved { doc_id, handle, file_name } => {
                    // Save to recent files in IndexedDB
                    if let Some(doc) = self.documents.iter().find(|d| d.id == doc_id) {
                        if let Ok(yoyo_bytes) = yoyopix_io::export_yoyo_to_bytes(&doc.sprite) {
                            let name = file_name.clone();
                            let queue2 = self.pending_io.clone();
                            let ctx2 = self.egui_ctx.clone();
                            wasm_bindgen_futures::spawn_local(async move {
                                match crate::web_idb::add_recent_file(name, yoyo_bytes).await {
                                    Ok(()) => {
                                        queue2.lock().unwrap().push(WebIoMessage::RecentFileSaved);
                                    }
                                    Err(e) => log::warn!("Failed to save recent file: {}", e),
                                }
                                if let Some(ctx) = ctx2 { ctx.request_repaint(); }
                            });
                        }
                    }
                    if let Some(doc) = self.documents.iter_mut().find(|d| d.id == doc_id) {
                        doc.file_handle = Some(handle);
                        doc.file_name = Some(file_name);
                        doc.dirty = false;
                    }
                }
                WebIoMessage::Opened { sprite, file_name, handle } => {
                    let id = self.next_doc_id();
                    let stem = file_name.rsplit('.').last()
                        .unwrap_or(&file_name).to_string();
                    let mut doc = Document::new(id, stem, sprite);
                    doc.file_handle = Some(handle);
                    doc.file_name = Some(file_name);
                    self.add_document(doc);
                }
                WebIoMessage::PaletteLoaded(pal) => {
                    if let Some(doc) = self.active_doc_mut() {
                        *doc.sprite.palette_mut() = pal;
                        doc.dirty = true;
                    }
                }
                WebIoMessage::FontLoaded { data, file_name } => {
                    self.font_manager.add_user_font(&file_name, data);
                    self.rerasterize_text_preview();
                }
                WebIoMessage::ClipboardImage { bytes } => {
                    match self.active_tab {
                        TabSelection::Home => {
                            // On Home tab, open directly as a new document
                            match yoyopix_io::import_png_from_bytes(&bytes) {
                                Ok(sprite) => {
                                    let id = self.next_doc_id();
                                    let name = self.next_sprite_name();
                                    let doc = Document::new(id, name, sprite);
                                    self.add_document(doc);
                                }
                                Err(e) => log::error!("Failed to decode clipboard image: {}", e),
                            }
                        }
                        TabSelection::Document(_) => {
                            // On Document tab, show import dialog
                            let (cw, ch) = self.active_doc()
                                .map(|d| (d.sprite.width(), d.sprite.height()))
                                .unwrap_or((64, 64));
                            self.paste_import = PasteImportState {
                                open: true,
                                bytes,
                                canvas_width: cw,
                                canvas_height: ch,
                            };
                        }
                    }
                }
                WebIoMessage::ClipboardImageSize { width, height } => {
                    if self.new_sprite_dialog.open {
                        self.new_sprite_dialog.width = width;
                        self.new_sprite_dialog.height = height;
                    }
                }
                WebIoMessage::ExportHandlePicked { handle, file_name } => {
                    self.export_dialog.save_handle = Some(handle);
                    self.export_dialog.filename = file_name;
                }
                WebIoMessage::SpriteSheetHandlePicked { handle, file_name } => {
                    self.sprite_sheet_dialog.save_handle = Some(handle);
                    self.sprite_sheet_dialog.output_filename = file_name;
                }
                WebIoMessage::GodotZipHandlePicked { handle, file_name } => {
                    self.godot_export_dialog.zip_handle = Some(handle);
                    self.godot_export_dialog.zip_filename = file_name;
                }
                WebIoMessage::GodotAssetDirPicked { dir_handle, dir_name } => {
                    self.godot_export_dialog.asset_dir_handle = Some(dir_handle);
                    // Auto-populate Godot Asset Path from selected directory name
                    self.godot_export_dialog.resource_path = format!("res://{}/", dir_name);
                }
                WebIoMessage::GodotSceneHandlePicked { handle, file_name } => {
                    self.godot_export_dialog.scene_handle = Some(handle);
                    self.godot_export_dialog.scene_filename = file_name;
                }
                WebIoMessage::GodotPanelAssetDirPicked { doc_id, dir_handle, dir_name } => {
                    if let Some(doc) = self.documents.iter_mut().find(|d| d.id == doc_id) {
                        doc.godot_panel.asset_dir_handle = Some(dir_handle);
                        doc.godot_panel.asset_dir_name = dir_name.clone();
                        doc.godot_panel.resource_path = format!("res://{}/", dir_name);
                    }
                }
                WebIoMessage::GodotPanelSceneHandlePicked { doc_id, handle, file_name } => {
                    if let Some(doc) = self.documents.iter_mut().find(|d| d.id == doc_id) {
                        doc.godot_panel.scene_handle = Some(handle);
                        doc.godot_panel.scene_filename = file_name;
                        // Try to get parent directory name from the handle
                        // (File System Access API only gives us the file name, not path)
                        // We mark it as "picked" so the user knows a location was chosen
                        doc.godot_panel.scene_dir_name = "picked".to_string();
                    }
                }
                WebIoMessage::GodotPanelScriptHandlePicked { doc_id, handle, file_name } => {
                    if let Some(doc) = self.documents.iter_mut().find(|d| d.id == doc_id) {
                        doc.godot_panel.script_handle = Some(handle);
                        doc.godot_panel.script_filename = file_name;
                        doc.godot_panel.script_dir_name = "picked".to_string();
                    }
                }
                WebIoMessage::AuthResult { jwt, error } => {
                    if let Some(jwt) = jwt {
                        self.auth.login_with_jwt(jwt);
                    } else if let Some(error) = error {
                        self.auth.set_auth_error(error);
                    }
                }
                WebIoMessage::GoogleAuthResult { jwt, error } => {
                    if let Some(jwt) = jwt {
                        self.auth.login_with_jwt_provider(jwt, crate::auth::AuthProvider::Google);
                    } else if let Some(error) = error {
                        self.auth.set_auth_error(error);
                    }
                }
                WebIoMessage::ForgotPasswordResult { ok, error } => {
                    if ok {
                        if let crate::auth::AuthView::ForgotPassword { sent, loading, .. } = &mut self.auth.auth_view {
                            *sent = true;
                            *loading = false;
                        }
                    } else if let Some(error) = error {
                        self.auth.set_auth_error(error);
                    }
                }
                WebIoMessage::SessionSaved => {
                    self.auto_save_pending = false;
                }
                WebIoMessage::SessionExists(exists) => {
                    self.session_recovery_available = exists;
                    // DB is now open and cached — register unload handler
                    if !self.unload_handler_registered {
                        self.unload_handler_registered = true;
                        crate::web_idb::register_unload_handler();
                    }
                }
                WebIoMessage::SessionLoaded { docs } => {
                    for entry in docs {
                        log::info!(
                            "Recovering '{}': {} bytes",
                            entry.name,
                            entry.yoyo_bytes.len()
                        );
                        // Safety: validate minimum size before parsing
                        if entry.yoyo_bytes.len() < 8 {
                            log::error!(
                                "Skipping '{}': only {} bytes (corrupted)",
                                entry.name,
                                entry.yoyo_bytes.len()
                            );
                            continue;
                        }
                        match yoyopix_io::import_yoyo_from_bytes(&entry.yoyo_bytes) {
                            Ok(sprite) => {
                                let id = self.next_doc_id();
                                let mut doc = Document::new(id, entry.name, sprite);
                                doc.dirty = true;
                                self.add_document(doc);
                            }
                            Err(e) => log::warn!("Failed to recover document: {}", e),
                        }
                    }
                    self.session_recovery_available = false;
                    // Clear the session from IDB now that we've recovered
                    let ctx = self.egui_ctx.clone();
                    wasm_bindgen_futures::spawn_local(async move {
                        if let Err(e) = crate::web_idb::clear_session().await {
                            log::warn!("Failed to clear session: {}", e);
                        }
                        if let Some(ctx) = ctx { ctx.request_repaint(); }
                    });
                }
                WebIoMessage::RecentFilesLoaded { entries } => {
                    self.recent_files_state.entries = entries;
                    self.recent_files_state.loaded = true;
                }
                WebIoMessage::RecentFileOpened { name, yoyo_bytes } => {
                    log::info!("Opening recent file '{}': {} bytes", name, yoyo_bytes.len());
                    if yoyo_bytes.len() < 8 {
                        log::error!("Recent file '{}' has only {} bytes — corrupted", name, yoyo_bytes.len());
                    } else {
                    match yoyopix_io::import_yoyo_from_bytes(&yoyo_bytes) {
                        Ok(sprite) => {
                            let id = self.next_doc_id();
                            let doc = Document::new(id, name, sprite);
                            self.add_document(doc);
                        }
                        Err(e) => log::error!("Failed to open recent file: {}", e),
                    }
                    } // else (length check)
                }
                WebIoMessage::RecentFileSaved => {
                    // Refresh the recent files list from IDB
                    let queue = self.pending_io.clone();
                    let ctx = self.egui_ctx.clone();
                    wasm_bindgen_futures::spawn_local(async move {
                        match crate::web_idb::load_recent_files_meta(20).await {
                            Ok(entries) => {
                                queue.lock().unwrap().push(WebIoMessage::RecentFilesLoaded { entries });
                            }
                            Err(e) => log::warn!("Failed to reload recent files: {}", e),
                        }
                        if let Some(ctx) = ctx { ctx.request_repaint(); }
                    });
                }
                // ── Cloud storage messages ──
                #[cfg(target_arch = "wasm32")]
                WebIoMessage::CloudFileList { provider, files } => {
                    if self.cloud_dialog.provider == provider {
                        self.cloud_dialog.files = files;
                        self.cloud_dialog.loading = false;
                        self.cloud_dialog.error = None;
                    }
                }
                #[cfg(target_arch = "wasm32")]
                WebIoMessage::CloudSaved { file_name, provider } => {
                    self.cloud_dialog.open = false;
                    self.cloud_dialog.loading = false;
                    log::info!("Saved to {}: {}", provider.label(), file_name);
                }
                #[cfg(target_arch = "wasm32")]
                WebIoMessage::CloudDownloaded { bytes, file_name, provider } => {
                    self.cloud_dialog.open = false;
                    self.cloud_dialog.loading = false;
                    // Import the downloaded bytes (same logic as file_open)
                    let ext = file_name.rsplit('.').next()
                        .unwrap_or("").to_lowercase();
                    let result = match ext.as_str() {
                        "yoyo" => yoyopix_io::import_yoyo_from_bytes(&bytes),
                        "gif" => yoyopix_io::import_gif_from_bytes(&bytes),
                        "ase" | "aseprite" => yoyopix_io::import_ase_from_bytes(&bytes),
                        _ => yoyopix_io::import_png_from_bytes(&bytes),
                    };
                    match result {
                        Ok(sprite) => {
                            let stem = file_name.rsplit('.').last()
                                .unwrap_or(&file_name).to_string();
                            let id = self.next_doc_id();
                            let doc = Document::new(id, stem, sprite);
                            self.add_document(doc);
                            log::info!("Opened from {}: {}", provider.label(), file_name);
                        }
                        Err(e) => {
                            log::error!("Failed to import cloud file {}: {}", file_name, e);
                        }
                    }
                }
                #[cfg(target_arch = "wasm32")]
                WebIoMessage::CloudError { message } => {
                    log::error!("Cloud storage: {}", message);
                    self.cloud_dialog.loading = false;
                    self.cloud_dialog.error = Some(message);
                }
                #[cfg(target_arch = "wasm32")]
                WebIoMessage::CloudFolderCreated { provider }
                | WebIoMessage::CloudFolderDeleted { provider }
                | WebIoMessage::CloudFolderRenamed { provider } => {
                    if self.cloud_dialog.provider == provider && self.cloud_dialog.open {
                        self.cloud_dialog.loading = true;
                        self.cloud_dialog.creating_folder = false;
                        self.cloud_dialog.renaming_index = None;
                        self.cloud_dialog.confirm_delete_index = None;
                        self.cloud_dialog.selected_index = None;
                        let folder = self.cloud_dialog.current_folder_path().to_string();
                        crate::cloud_storage::cloud_list_files(
                            provider,
                            folder,
                            self.pending_io.clone(),
                            None,
                        );
                    }
                }
                #[cfg(target_arch = "wasm32")]
                WebIoMessage::CheckoutUrl(url) => {
                    // Redirect browser to Stripe Checkout
                    if let Some(window) = web_sys::window() {
                        let _ = window.location().set_href(&url);
                    }
                }
                #[cfg(target_arch = "wasm32")]
                WebIoMessage::CheckoutError(error) => {
                    log::error!("Checkout error: {}", error);
                    self.auth.status_message = Some(error);
                }
                #[cfg(target_arch = "wasm32")]
                WebIoMessage::MeResult { tier } => {
                    if let Some(tier_str) = tier {
                        let new_tier = crate::auth::Tier::from_str(&tier_str);
                        if let Some(session) = &mut self.auth.session {
                            if new_tier > session.tier {
                                session.tier = new_tier;
                                crate::web_storage::save_session(
                                    &session.jwt,
                                    &session.email,
                                    new_tier.as_str(),
                                    session.expires_at,
                                    session.auth_provider.as_str(),
                                );
                                self.auth.status_message = Some(
                                    "Payment successful! Full access unlocked.".to_string(),
                                );
                            }
                        }
                    }
                }
                WebIoMessage::SlicerOpened { rgba_data, width, height, file_name } => {
                    // Defer texture creation to show_slicer_dialog (needs egui::Context)
                    let stem = file_name.rsplit('.').last()
                        .unwrap_or(&file_name).to_string();
                    self.slicer_dialog = SpriteSheetSlicerState {
                        open: true,
                        source_rgba: rgba_data,
                        source_width: width,
                        source_height: height,
                        source_name: stem,
                        preview_texture: None, // created lazily in show_slicer_dialog
                        grid_mode: SliceGridMode::ByCellCount,
                        cols: (width / 32).max(1),
                        rows: (height / 32).max(1),
                        cell_width: 32.min(width),
                        cell_height: 32.min(height),
                        zoom: 1.0,
                        ..SpriteSheetSlicerState::default()
                    };
                    self.slicer_dialog.sync_grid();
                }
                WebIoMessage::Error(e) => {
                    log::error!("{}", e);
                }
            }
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn fire_idb_startup(&self) {
        // Run migration (clears stale data if yoyo format changed), then check session + recent files
        let queue = self.pending_io.clone();
        let ctx = self.egui_ctx.clone();
        wasm_bindgen_futures::spawn_local(async move {
            // Migrate first — purges old v2 data if needed
            if let Err(e) = crate::web_idb::maybe_migrate_idb().await {
                log::warn!("IDB migration failed: {}", e);
            }

            // Check for saved session
            match crate::web_idb::has_session().await {
                Ok(exists) => {
                    queue.lock().unwrap().push(WebIoMessage::SessionExists(exists));
                }
                Err(e) => log::warn!("Session check failed: {}", e),
            }

            // Load recent files metadata
            match crate::web_idb::load_recent_files_meta(20).await {
                Ok(entries) => {
                    queue.lock().unwrap().push(WebIoMessage::RecentFilesLoaded { entries });
                }
                Err(e) => log::warn!("Failed to load recent files: {}", e),
            }

            if let Some(ctx) = ctx { ctx.request_repaint(); }
        });
    }

    #[cfg(target_arch = "wasm32")]
    fn maybe_auto_save(&mut self) {
        if self.auto_save_pending || self.documents.is_empty() {
            return;
        }
        let now = js_sys::Date::now();
        if now - self.last_auto_save < 10_000.0 {
            return;
        }
        let has_dirty = self.documents.iter().any(|d| d.dirty);
        if !has_dirty {
            return;
        }

        // Serialize all open documents
        let mut entries = Vec::new();
        for doc in &self.documents {
            match yoyopix_io::export_yoyo_to_bytes(&doc.sprite) {
                Ok(yoyo_bytes) => {
                    entries.push(crate::web_idb::SessionDocEntry {
                        name: doc.display_name(),
                        yoyo_bytes,
                    });
                }
                Err(e) => log::warn!("Auto-save serialize failed for {}: {}", doc.display_name(), e),
            }
        }

        if entries.is_empty() {
            return;
        }

        // Cache the session JS immediately for beforeunload fire-and-forget
        if let Ok(session_js) = crate::web_idb::build_session_js(&entries) {
            crate::web_idb::cache_session_for_unload(&session_js);
        }

        self.auto_save_pending = true;
        self.last_auto_save = now;

        let queue = self.pending_io.clone();
        let ctx = self.egui_ctx.clone();
        wasm_bindgen_futures::spawn_local(async move {
            match crate::web_idb::save_session(entries).await {
                Ok(()) => {
                    queue.lock().unwrap().push(WebIoMessage::SessionSaved);
                }
                Err(e) => {
                    log::warn!("Auto-save failed: {}", e);
                    queue.lock().unwrap().push(WebIoMessage::SessionSaved); // reset flag
                }
            }
            if let Some(ctx) = ctx { ctx.request_repaint(); }
        });
    }

    #[cfg(target_arch = "wasm32")]
    fn try_read_browser_clipboard(&self) {
        let queue = self.pending_io.clone();
        let egui_ctx = self.egui_ctx.clone();
        wasm_bindgen_futures::spawn_local(async move {
            match crate::web_clipboard::read_clipboard_image().await {
                Ok(Some(bytes)) => {
                    queue.lock().unwrap().push(WebIoMessage::ClipboardImage { bytes });
                    if let Some(ctx) = egui_ctx {
                        ctx.request_repaint();
                    }
                }
                Ok(None) => {
                    log::info!("No image found in clipboard");
                }
                Err(e) => {
                    log::warn!("Clipboard read failed: {}", e);
                }
            }
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn try_read_browser_clipboard(&self) {
        // Browser clipboard not available on native builds
    }

    /// Probe the clipboard for an image and send its dimensions back via pending_io.
    /// Used to pre-populate the New Sprite dialog width/height fields.
    #[cfg(target_arch = "wasm32")]
    fn probe_clipboard_image_size(&self) {
        let queue = self.pending_io.clone();
        let egui_ctx = self.egui_ctx.clone();
        wasm_bindgen_futures::spawn_local(async move {
            match crate::web_clipboard::read_clipboard_image().await {
                Ok(Some(bytes)) => {
                    // Decode just the header to get dimensions
                    if let Ok(reader) = image::ImageReader::new(std::io::Cursor::new(&bytes))
                        .with_guessed_format()
                    {
                        if let Ok((width, height)) = reader.into_dimensions() {
                            queue.lock().unwrap().push(WebIoMessage::ClipboardImageSize { width, height });
                            if let Some(ctx) = egui_ctx {
                                ctx.request_repaint();
                            }
                        }
                    }
                }
                _ => {}
            }
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn probe_clipboard_image_size(&self) {
        // Browser clipboard not available on native builds
    }

    /// Write the given clipboard image to the browser system clipboard (fire-and-forget).
    #[cfg(target_arch = "wasm32")]
    fn write_to_system_clipboard(clipboard: &crate::document::Clipboard) {
        let img = &clipboard.image;
        let w = img.width();
        let h = img.height();
        let data = img.data().to_vec();
        wasm_bindgen_futures::spawn_local(async move {
            if let Err(e) = crate::web_clipboard::write_clipboard_image(&data, w, h).await {
                log::warn!("System clipboard write failed: {}", e);
            }
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn write_to_system_clipboard(_clipboard: &crate::document::Clipboard) {
        // System clipboard not available on native builds
    }

    fn show_paste_import_dialog(&mut self, ctx: &egui::Context) {
        if !self.paste_import.open { return; }

        let mut close = false;
        let mut import_original = false;
        let mut import_scaled = false;

        let cw = self.paste_import.canvas_width;
        let ch = self.paste_import.canvas_height;

        egui::Window::new("Import Settings")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label("An image was found in the clipboard.");
                ui.add_space(8.0);
                if ui.button("Import original size").clicked() {
                    import_original = true;
                }
                if ui.button(format!("Import to canvas size ({}x{})", cw, ch)).clicked() {
                    import_scaled = true;
                }
                ui.add_space(4.0);
                if ui.button("Cancel").clicked() {
                    close = true;
                }
            });

        if import_original {
            let bytes = std::mem::take(&mut self.paste_import.bytes);
            match yoyopix_io::import_png_from_bytes(&bytes) {
                Ok(sprite) => {
                    let id = self.next_doc_id();
                    let name = self.next_sprite_name();
                    let doc = Document::new(id, name, sprite);
                    self.add_document(doc);
                }
                Err(e) => log::error!("Failed to decode clipboard image: {}", e),
            }
            close = true;
        }

        if import_scaled {
            let bytes = std::mem::take(&mut self.paste_import.bytes);
            match yoyopix_io::import_png_from_bytes(&bytes) {
                Ok(sprite) => {
                    let layer_id = sprite.first_image_layer_id().unwrap();
                    if let Some(cel) = sprite.get_cel(layer_id, 0) {
                        let img = cel.image.read().unwrap();
                        let scaled = img.scale_nearest(cw, ch);
                        drop(img);

                        let new_sprite = Sprite::new(cw, ch, ColorMode::Rgba);
                        let new_layer_id = new_sprite.first_image_layer_id().unwrap();
                        if let Some(new_cel) = new_sprite.get_cel(new_layer_id, 0) {
                            let mut new_img = new_cel.image.write().unwrap();
                            new_img.data_mut().copy_from_slice(scaled.data());
                        }

                        let id = self.next_doc_id();
                        let name = self.next_sprite_name();
                        let doc = Document::new(id, name, new_sprite);
                        self.add_document(doc);
                    }
                }
                Err(e) => log::error!("Failed to decode clipboard image: {}", e),
            }
            close = true;
        }

        if close {
            self.paste_import = PasteImportState::default();
        }
    }

    fn show_export_dialog(&mut self, ctx: &egui::Context) {
        if !self.export_dialog.open { return; }

        let mut do_export = false;
        let mut do_close = false;

        egui::Window::new("Export File")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_min_width(360.0);

                // Output File row
                ui.horizontal(|ui| {
                    ui.label("Output File:");
                    ui.add(egui::TextEdit::singleline(&mut self.export_dialog.filename)
                        .desired_width(220.0));
                    #[cfg(target_arch = "wasm32")]
                    if ui.button("[...]").clicked() {
                        let filename = self.export_dialog.filename.clone();
                        let fmt = self.export_dialog.format;
                        let accept_label = fmt.accept_label();
                        let accept_ext_owned = format!(".{}", fmt.extension());
                        let queue = self.pending_io.clone();
                        let egui_ctx = self.egui_ctx.clone();
                        wasm_bindgen_futures::spawn_local(async move {
                            match crate::web_fs::pick_save_handle(&filename, accept_label, &accept_ext_owned).await {
                                Ok((handle, file_name)) => {
                                    queue.lock().unwrap().push(WebIoMessage::ExportHandlePicked { handle, file_name });
                                    if let Some(ctx) = egui_ctx { ctx.request_repaint(); }
                                }
                                Err(e) => {
                                    if !e.contains("AbortError") && !e.contains("user aborted") {
                                        log::error!("Browse failed: {}", e);
                                    }
                                }
                            }
                        });
                    }
                });

                ui.add_space(4.0);

                // Format row
                ui.horizontal(|ui| {
                    ui.label("Format:");
                    let prev_format = self.export_dialog.format;
                    egui::ComboBox::from_id_salt("export_format")
                        .width(80.0)
                        .selected_text(self.export_dialog.format.label())
                        .show_ui(ui, |ui| {
                            for &fmt in ExportFormat::ALL {
                                ui.selectable_value(&mut self.export_dialog.format, fmt, fmt.label());
                            }
                        });
                    // Update filename extension when format changes
                    if self.export_dialog.format != prev_format {
                        let name = self.export_dialog.filename.rsplit_once('.')
                            .map(|(base, _)| base.to_string())
                            .unwrap_or_else(|| self.export_dialog.filename.clone());
                        self.export_dialog.filename = format!("{}.{}", name, self.export_dialog.format.extension());
                    }
                });

                // JPEG quality (only for JPEG)
                if self.export_dialog.format == ExportFormat::Jpeg {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label("Quality:");
                        let mut q = self.export_dialog.jpeg_quality as i32;
                        ui.add(egui::DragValue::new(&mut q).range(1..=100).speed(1));
                        self.export_dialog.jpeg_quality = q.clamp(1, 100) as u8;
                    });
                }

                ui.add_space(4.0);

                // Resize + Scope row
                ui.horizontal(|ui| {
                    ui.label("Resize:");
                    ui.add(egui::DragValue::new(&mut self.export_dialog.resize_percent)
                        .range(1.0..=1000.0)
                        .speed(1.0)
                        .suffix("%"));

                    let mut preset = self.export_dialog.resize_percent as u32;
                    egui::ComboBox::from_id_salt("resize_preset")
                        .width(60.0)
                        .selected_text(format!("{}%", preset))
                        .show_ui(ui, |ui| {
                            for &p in &[25u32, 50, 100, 200, 400, 800] {
                                if ui.selectable_value(&mut preset, p, format!("{}%", p)).clicked() {
                                    self.export_dialog.resize_percent = p as f32;
                                }
                            }
                        });

                    ui.add_space(16.0);
                    ui.label("Canvas:");
                    egui::ComboBox::from_id_salt("export_scope")
                        .width(80.0)
                        .selected_text(match self.export_dialog.scope {
                            ExportScope::Canvas => "Canvas",
                            ExportScope::Selection => "Selection",
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.export_dialog.scope, ExportScope::Canvas, "Canvas");
                            ui.selectable_value(&mut self.export_dialog.scope, ExportScope::Selection, "Selection");
                        });
                });

                ui.add_space(4.0);

                // Frames row (only for animated formats)
                if self.export_dialog.format.is_animated() {
                    ui.horizontal(|ui| {
                        ui.label("Frames:");
                        egui::ComboBox::from_id_salt("export_frames")
                            .width(120.0)
                            .selected_text(match self.export_dialog.frames {
                                ExportFrames::AllFrames => "All frames",
                                ExportFrames::SelectedFrames => "Selected frames",
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.export_dialog.frames, ExportFrames::AllFrames, "All frames");
                                ui.selectable_value(&mut self.export_dialog.frames, ExportFrames::SelectedFrames, "Selected frames");
                            });
                    });

                    ui.add_space(4.0);

                    // Animation Direction row
                    ui.horizontal(|ui| {
                        ui.label("Direction:");
                        egui::ComboBox::from_id_salt("export_direction")
                            .width(140.0)
                            .selected_text(match self.export_dialog.direction {
                                AnimationDirection::Forward => "Forward",
                                AnimationDirection::Reverse => "Reverse",
                                AnimationDirection::PingPong => "Ping-pong",
                                AnimationDirection::PingPongReverse => "Ping-pong Reverse",
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.export_dialog.direction, AnimationDirection::Forward, "Forward");
                                ui.selectable_value(&mut self.export_dialog.direction, AnimationDirection::Reverse, "Reverse");
                                ui.selectable_value(&mut self.export_dialog.direction, AnimationDirection::PingPong, "Ping-pong");
                                ui.selectable_value(&mut self.export_dialog.direction, AnimationDirection::PingPongReverse, "Ping-pong Reverse");
                            });
                    });

                    ui.add_space(4.0);
                }

                // Shader effects checkbox (when CRT is enabled)
                {
                    let crt_on = match self.active_tab {
                        TabSelection::Document(id) => self.documents.iter()
                            .find(|d| d.id == id)
                            .map(|d| d.crt_enabled)
                            .unwrap_or(false),
                        _ => false,
                    };
                    if crt_on {
                        ui.checkbox(&mut self.export_dialog.apply_shader, "Apply shader effects");
                        ui.add_space(4.0);
                    }
                }

                ui.add_space(8.0);

                // Export button
                ui.horizontal(|ui| {
                    if ui.button("Export").clicked() {
                        do_export = true;
                    }
                    if ui.button("Cancel").clicked() {
                        do_close = true;
                    }
                });
            });

        if do_close {
            self.export_dialog.open = false;
        }

        if do_export {
            self.export_dialog.export_pending = true;
            self.export_dialog.export_pending_since = ctx.input(|i| i.time);
            self.export_dialog.open = false;
        }
    }

    /// Show an animated loading overlay while export is pending.
    /// Lets the animation play for a short delay before running the blocking export.
    fn show_export_overlay(&mut self, ctx: &egui::Context) {
        if !self.export_dialog.export_pending {
            return;
        }

        // Lazily decode all GIF frames
        if self.loading_frames.is_none() {
            const LOADING_GIF: &[u8] = include_bytes!("../../../assets/loading-sprite.gif");
            if let Ok(decoder) = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(LOADING_GIF)) {
                use image::AnimationDecoder;
                let frames: Vec<(egui::TextureHandle, f32)> = decoder
                    .into_frames()
                    .filter_map(|f| f.ok())
                    .enumerate()
                    .map(|(i, frame)| {
                        let (numer, denom) = frame.delay().numer_denom_ms();
                        let duration_s = numer as f32 / denom as f32 / 1000.0;
                        let rgba = frame.into_buffer();
                        let size = [rgba.width() as usize, rgba.height() as usize];
                        let color_image = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                        let tex = ctx.load_texture(
                            format!("loading_frame_{i}"),
                            color_image,
                            egui::TextureOptions::NEAREST,
                        );
                        (tex, duration_s.max(0.016)) // min ~60fps
                    })
                    .collect();
                if !frames.is_empty() {
                    self.loading_frames = Some(frames);
                }
            }
        }

        // Paint the overlay
        let screen = ctx.content_rect();
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("export_overlay"),
        ));
        painter.rect_filled(screen, 0.0, egui::Color32::from_black_alpha(160));

        let center = screen.center();

        // Determine which animation frame to show
        if let Some(ref frames) = self.loading_frames {
            let elapsed = ctx.input(|i| i.time) - self.export_dialog.export_pending_since;
            let total_duration: f32 = frames.iter().map(|(_, d)| *d).sum();
            let loop_time = if total_duration > 0.0 {
                (elapsed as f32) % total_duration
            } else {
                0.0
            };
            let mut accum = 0.0;
            let mut frame_idx = 0;
            for (i, (_, dur)) in frames.iter().enumerate() {
                accum += dur;
                if loop_time < accum {
                    frame_idx = i;
                    break;
                }
            }

            let sprite_size = egui::vec2(96.0, 96.0);
            let sprite_rect = egui::Rect::from_center_size(
                center + egui::vec2(0.0, -20.0),
                sprite_size,
            );
            painter.image(
                frames[frame_idx].0.id(),
                sprite_rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        }

        painter.text(
            center + egui::vec2(0.0, 40.0),
            egui::Align2::CENTER_CENTER,
            "Exporting...",
            egui::FontId::proportional(18.0),
            egui::Color32::WHITE,
        );

        // Check if the async export task has completed
        if self.export_done.get() {
            self.export_done.set(false);
            self.export_dialog.export_pending = false;
            self.export_dialog.export_spawned = false;
            return;
        }

        // After a short delay, spawn the async export (once)
        let elapsed = ctx.input(|i| i.time) - self.export_dialog.export_pending_since;
        if elapsed >= 0.3 && !self.export_dialog.export_spawned {
            self.export_dialog.export_spawned = true;
            self.execute_export();
        }

        // Keep repainting so the animation plays throughout
        ctx.request_repaint();
    }

    fn execute_export(&mut self) {
        if !self.auth.can_export() {
            self.auth.status_message = Some(self.auth.export_status_text());
            log::warn!("Export blocked: {}", self.auth.export_status_text());
            return;
        }

        // Record export usage up-front (before borrowing doc)
        self.auth.record_export();

        let doc = match self.active_doc() {
            Some(d) => d,
            None => return,
        };

        let sprite = &doc.sprite;
        let num_frames = sprite.num_frames();
        let filename = self.export_dialog.filename.clone();
        let format = self.export_dialog.format;
        let jpeg_quality = self.export_dialog.jpeg_quality;

        // Build frame list based on frames setting
        let base_frames: Vec<u32> = if format.is_animated() {
            match self.export_dialog.frames {
                ExportFrames::AllFrames => (0..num_frames).collect(),
                ExportFrames::SelectedFrames => vec![doc.active_frame()],
            }
        } else {
            vec![doc.active_frame()]
        };

        // Apply animation direction (only matters for GIF)
        let frame_list: Vec<u32> = if format.is_animated() {
            match self.export_dialog.direction {
                AnimationDirection::Forward => base_frames,
                AnimationDirection::Reverse => {
                    let mut v = base_frames;
                    v.reverse();
                    v
                }
                AnimationDirection::PingPong => {
                    let mut v = base_frames.clone();
                    if base_frames.len() > 2 {
                        v.extend(base_frames[1..base_frames.len()-1].iter().rev());
                    }
                    v
                }
                AnimationDirection::PingPongReverse => {
                    let mut v = base_frames.clone();
                    v.reverse();
                    if v.len() > 2 {
                        let forward_middle: Vec<u32> = v[1..v.len()-1].iter().rev().copied().collect();
                        v.extend(forward_middle);
                    }
                    v
                }
            }
        } else {
            base_frames
        };

        // Composite each frame (fast for pixel art sizes)
        let mut composited_frames: Vec<yoyopix_core::Image> = Vec::new();
        for &frame_idx in &frame_list {
            let img = yoyopix_render::composite_frame_for_export(sprite, frame_idx);
            composited_frames.push(img);
        }

        // Apply selection scope: crop to selection bounds
        if self.export_dialog.scope == ExportScope::Selection {
            if let Some(ref sel) = doc.selection {
                if let Some((min_x, min_y, max_x, max_y)) = sel.bounds() {
                    let crop_w = max_x - min_x + 1;
                    let crop_h = max_y - min_y + 1;
                    composited_frames = composited_frames.iter().map(|img| {
                        let mut cropped = yoyopix_core::Image::new(crop_w, crop_h, yoyopix_core::ColorMode::Rgba);
                        for y in 0..crop_h {
                            for x in 0..crop_w {
                                let px = img.get_pixel_rgba(min_x + x, min_y + y);
                                cropped.set_pixel_rgba(x, y, px);
                            }
                        }
                        cropped
                    }).collect();
                }
            }
        }

        // Apply resize
        let scale = self.export_dialog.resize_percent / 100.0;
        if (scale - 1.0).abs() > 0.001 {
            composited_frames = composited_frames.iter().map(|img| {
                let new_w = ((img.width() as f32 * scale).round() as u32).max(1);
                let new_h = ((img.height() as f32 * scale).round() as u32).max(1);
                img.scale_nearest(new_w, new_h)
            }).collect();
        }

        // ── Extract all remaining data into owned locals for the async task ──
        let apply_shader = self.export_dialog.apply_shader;
        let crt_params = doc.crt_params;

        // Pre-collect frame durations (need sprite access which won't be available async)
        let frame_durations: Vec<u32> = frame_list.iter().map(|&fi| {
            sprite.frame_data(fi).map(|fd| fd.duration_ms).unwrap_or(100)
        }).collect();

        // Convert Image → (width, height, Vec<u8>) for the async task (Image isn't Send-safe
        // but we only need the raw RGBA bytes from here on)
        let raw_frames: Vec<(u32, u32, Vec<u8>)> = composited_frames.iter().map(|img| {
            (img.width(), img.height(), img.data().to_vec())
        }).collect();

        let done_flag = self.export_done.clone();
        let queue = self.pending_io.clone();
        let egui_ctx = self.egui_ctx.clone();
        let fmt_ext = format.extension().to_string();
        let fmt_label = format.accept_label().to_string();
        #[cfg(target_arch = "wasm32")]
        let save_handle = self.export_dialog.save_handle.take();

        // ── Spawn async task: CRT processing (with yields) + encoding + download ──
        #[cfg(target_arch = "wasm32")]
        {
            wasm_bindgen_futures::spawn_local(async move {
                // Yield helper: gives the browser event loop a chance to repaint
                async fn yield_to_browser() {
                    let promise = js_sys::Promise::new(&mut |resolve, _| {
                        let _ = web_sys::window().unwrap()
                            .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 0);
                    });
                    let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
                }

                let mut frames = raw_frames;

                // Apply CRT shader effects with yields between frames
                if apply_shader {
                    let (w, h, _) = frames[0];
                    let mut crt = yoyopix_render::CrtCpuEffect::new(w, h);
                    let mut processed = Vec::with_capacity(frames.len());
                    for (i, (fw, fh, rgba)) in frames.iter().enumerate() {
                        let mut params = crt_params;
                        params.time = i as f32 * 0.1;
                        params.frame_count = i as f32;
                        let out = crt.process_frame(rgba, &params);
                        processed.push((*fw, *fh, out));
                        // Yield every frame so the loading animation keeps playing
                        yield_to_browser().await;
                    }
                    frames = processed;
                }

                // Encode
                let data: Vec<u8> = match format {
                    ExportFormat::Gif => {
                        let (w, h, _) = frames[0];
                        let mut buf = Vec::new();
                        {
                            let mut encoder = image::codecs::gif::GifEncoder::new(&mut buf);
                            if let Err(e) = encoder.set_repeat(image::codecs::gif::Repeat::Infinite) {
                                log::error!("GIF set_repeat failed: {}", e);
                                done_flag.set(true);
                                if let Some(ctx) = egui_ctx { ctx.request_repaint(); }
                                return;
                            }
                            for (i, (_fw, _fh, ref rgba)) in frames.iter().enumerate() {
                                let frame = image::Frame::from_parts(
                                    image::RgbaImage::from_raw(w, h, rgba.clone()).unwrap(),
                                    0, 0,
                                    image::Delay::from_numer_denom_ms(frame_durations[i], 1),
                                );
                                if let Err(e) = encoder.encode_frame(frame) {
                                    log::error!("GIF encode_frame failed: {}", e);
                                    done_flag.set(true);
                                    if let Some(ctx) = egui_ctx { ctx.request_repaint(); }
                                    return;
                                }
                            }
                        }
                        buf
                    }
                    ExportFormat::Jpeg => {
                        let (w, h, ref rgba) = frames[0];
                        let img_buf = image::RgbaImage::from_raw(w, h, rgba.clone()).unwrap();
                        let mut buf = Vec::new();
                        {
                            let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, jpeg_quality);
                            if let Err(e) = image::ImageEncoder::write_image(
                                encoder, img_buf.as_raw(), w, h,
                                image::ExtendedColorType::Rgba8,
                            ) {
                                log::error!("JPEG encode failed: {}", e);
                                done_flag.set(true);
                                if let Some(ctx) = egui_ctx { ctx.request_repaint(); }
                                return;
                            }
                        }
                        buf
                    }
                    ExportFormat::Svg => {
                        let (w, h, ref rgba) = frames[0];
                        let mut svg = format!(
                            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {} {}\" shape-rendering=\"crispEdges\">\n",
                            w, h
                        );
                        for y in 0..h {
                            for x in 0..w {
                                let idx = ((y * w + x) * 4) as usize;
                                let (r, g, b, a) = (rgba[idx], rgba[idx+1], rgba[idx+2], rgba[idx+3]);
                                if a == 0 { continue; }
                                if a == 255 {
                                    svg.push_str(&format!(
                                        "<rect x=\"{}\" y=\"{}\" width=\"1\" height=\"1\" fill=\"#{:02x}{:02x}{:02x}\"/>\n",
                                        x, y, r, g, b
                                    ));
                                } else {
                                    svg.push_str(&format!(
                                        "<rect x=\"{}\" y=\"{}\" width=\"1\" height=\"1\" fill=\"#{:02x}{:02x}{:02x}\" fill-opacity=\"{:.3}\"/>\n",
                                        x, y, r, g, b, a as f32 / 255.0
                                    ));
                                }
                            }
                        }
                        svg.push_str("</svg>\n");
                        svg.into_bytes()
                    }
                    ExportFormat::Css => {
                        let (w, h, ref rgba) = frames[0];
                        let mut shadows = Vec::new();
                        for y in 0..h {
                            for x in 0..w {
                                let idx = ((y * w + x) * 4) as usize;
                                let (r, g, b, a) = (rgba[idx], rgba[idx+1], rgba[idx+2], rgba[idx+3]);
                                if a == 0 { continue; }
                                if a == 255 {
                                    shadows.push(format!("{}px {}px 0 #{:02x}{:02x}{:02x}", x, y, r, g, b));
                                } else {
                                    shadows.push(format!(
                                        "{}px {}px 0 rgba({},{},{},{:.3})", x, y, r, g, b, a as f32 / 255.0
                                    ));
                                }
                            }
                        }
                        let css = format!(
                            ".pixel-art {{\n  width: 1px;\n  height: 1px;\n  /* {}x{} pixel art */\n  box-shadow:\n    {};\n  /* Scale with: transform: scale(N); transform-origin: top left; */\n}}\n",
                            w, h, shadows.join(",\n    ")
                        );
                        css.into_bytes()
                    }
                    _ => {
                        let (w, h, ref rgba) = frames[0];
                        let img_buf = image::RgbaImage::from_raw(w, h, rgba.clone()).unwrap();
                        let image_format = match format {
                            ExportFormat::Webp => image::ImageFormat::WebP,
                            ExportFormat::Bmp => image::ImageFormat::Bmp,
                            ExportFormat::Tga => image::ImageFormat::Tga,
                            ExportFormat::Ico => image::ImageFormat::Ico,
                            _ => image::ImageFormat::Png,
                        };
                        let mut buf = std::io::Cursor::new(Vec::new());
                        if let Err(e) = img_buf.write_to(&mut buf, image_format) {
                            log::error!("Encode failed: {}", e);
                            done_flag.set(true);
                            if let Some(ctx) = egui_ctx { ctx.request_repaint(); }
                            return;
                        }
                        buf.into_inner()
                    }
                };

                // Save / download
                let ext = format!(".{}", fmt_ext);
                let result = if let Some(h) = save_handle {
                    crate::web_fs::write_to_handle(&h, &data, &filename).await
                } else {
                    crate::web_fs::pick_and_save(&filename, &fmt_label, &ext, &data).await.map(|_| ())
                };
                match result {
                    Ok(()) => { log::info!("Export completed: {}", filename); }
                    Err(e) => {
                        if !e.contains("AbortError") && !e.contains("user aborted") {
                            queue.lock().unwrap().push(WebIoMessage::Error(
                                format!("Export failed: {}", e),
                            ));
                        }
                    }
                }

                done_flag.set(true);
                if let Some(ctx) = egui_ctx { ctx.request_repaint(); }
            });
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            // Desktop: sync CRT + encode (no animation concern)
            let mut frames = raw_frames;
            if apply_shader {
                let (w, h, _) = frames[0];
                let mut crt = yoyopix_render::CrtCpuEffect::new(w, h);
                let mut processed = Vec::with_capacity(frames.len());
                for (i, (_fw, _fh, rgba)) in frames.iter().enumerate() {
                    let mut params = crt_params;
                    params.time = i as f32 * 0.1;
                    params.frame_count = i as f32;
                    let out = crt.process_frame(rgba, &params);
                    processed.push((*_fw, *_fh, out));
                }
                frames = processed;
            }

            // Quick sync encode for desktop
            let data: Vec<u8> = match format {
                ExportFormat::Gif => {
                    let (w, h, _) = frames[0];
                    let mut buf = Vec::new();
                    {
                        let mut encoder = image::codecs::gif::GifEncoder::new(&mut buf);
                        let _ = encoder.set_repeat(image::codecs::gif::Repeat::Infinite);
                        for (i, (_fw, _fh, ref rgba)) in frames.iter().enumerate() {
                            let frame = image::Frame::from_parts(
                                image::RgbaImage::from_raw(w, h, rgba.clone()).unwrap(),
                                0, 0,
                                image::Delay::from_numer_denom_ms(frame_durations[i], 1),
                            );
                            let _ = encoder.encode_frame(frame);
                        }
                    }
                    buf
                }
                _ => {
                    let (w, h, ref rgba) = frames[0];
                    let img_buf = image::RgbaImage::from_raw(w, h, rgba.clone()).unwrap();
                    let mut buf = std::io::Cursor::new(Vec::new());
                    let _ = img_buf.write_to(&mut buf, image::ImageFormat::Png);
                    buf.into_inner()
                }
            };

            let file = rfd::FileDialog::new()
                .set_file_name(&filename)
                .add_filter(format.label(), &[&fmt_ext])
                .save_file();
            if let Some(path) = file {
                if let Err(e) = std::fs::write(&path, &data) {
                    log::error!("Failed to write export: {}", e);
                }
            }
            self.export_done.set(true);
        }

        self.export_dialog.open = false;
        self.export_dialog.resize_percent = 100.0;
        self.export_dialog.scope = ExportScope::Canvas;
        self.export_dialog.frames = ExportFrames::AllFrames;
        self.export_dialog.direction = AnimationDirection::Forward;
        #[cfg(target_arch = "wasm32")]
        { self.export_dialog.save_handle = None; }
    }

    // ── Quick Export PNG (from layer right-click menu) ──────────────────

    fn do_quick_export_png(&mut self) {
        if !self.auth.can_export() {
            self.auth.status_message = Some(self.auth.export_status_text());
            log::warn!("Quick export blocked: {}", self.auth.export_status_text());
            return;
        }

        // Record export usage up-front (before borrowing doc)
        self.auth.record_export();

        let doc = match self.active_doc() {
            Some(d) => d,
            None => return,
        };

        let sprite = &doc.sprite;
        let frame = doc.active_frame();
        let data = match yoyopix_io::export_png_to_bytes(sprite, frame) {
            Ok(d) => d,
            Err(e) => {
                log::error!("Quick export PNG failed: {}", e);
                return;
            }
        };

        let filename = format!("{}.png", doc.display_name().replace('.', "_"));

        #[cfg(target_arch = "wasm32")]
        {
            let queue = self.pending_io.clone();
            let egui_ctx = self.egui_ctx.clone();
            let filename_clone = filename.clone();
            wasm_bindgen_futures::spawn_local(async move {
                match crate::web_fs::pick_and_save(&filename_clone, "PNG Image", ".png", &data).await {
                    Ok(_) => { log::info!("Quick export completed: {}", filename_clone); }
                    Err(e) => {
                        if !e.contains("AbortError") && !e.contains("user aborted") {
                            queue.lock().unwrap().push(WebIoMessage::Error(
                                format!("Quick export failed: {}", e),
                            ));
                        }
                    }
                }
                if let Some(ctx) = egui_ctx { ctx.request_repaint(); }
            });
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            let file = rfd::FileDialog::new()
                .set_file_name(&filename)
                .add_filter("PNG", &["png"])
                .save_file();
            if let Some(path) = file {
                if let Err(e) = std::fs::write(&path, &data) {
                    log::error!("Failed to write quick export: {}", e);
                }
            }
        }
    }

    // ── Sprite sheet slicer (import) dialog ──────────────────────────

    fn show_slicer_dialog(&mut self, ctx: &egui::Context) {
        if !self.slicer_dialog.open { return; }

        // Lazily create the preview texture (needs ctx which isn't available in drain_pending_io)
        if self.slicer_dialog.preview_texture.is_none() && !self.slicer_dialog.source_rgba.is_empty() {
            let size = [self.slicer_dialog.source_width as usize, self.slicer_dialog.source_height as usize];
            let color_image = egui::ColorImage::from_rgba_unmultiplied(size, &self.slicer_dialog.source_rgba);
            self.slicer_dialog.preview_texture = Some(ctx.load_texture(
                "slicer_preview",
                color_image,
                egui::TextureOptions::NEAREST,
            ));
        }

        let mut close = false;
        let mut do_import = false;

        // Semi-transparent overlay to block background interaction
        egui::Area::new(egui::Id::new("slicer_overlay"))
            .fixed_pos(egui::pos2(0.0, 0.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                let screen = ctx.screen_rect();
                ui.painter().rect_filled(screen, 0.0, egui::Color32::from_black_alpha(120));
            });

        let screen = ctx.screen_rect();
        let win_w = (screen.width() * 0.85).min(1100.0).max(600.0);
        let win_h = (screen.height() * 0.85).min(800.0).max(400.0);

        egui::Window::new("Import Sprite Sheet")
            .collapsible(false)
            .resizable(true)
            .default_size([win_w, win_h])
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                // Top bar: Frame Order + info
                ui.horizontal(|ui| {
                    ui.label("Frame Order:");
                    egui::ComboBox::from_id_salt("slicer_frame_order")
                        .selected_text(self.slicer_dialog.frame_order.label())
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.slicer_dialog.frame_order, SliceFrameOrder::AsSelected, SliceFrameOrder::AsSelected.label());
                            // By Row
                            ui.separator();
                            ui.label(egui::RichText::new("By Row").weak().italics());
                            ui.selectable_value(&mut self.slicer_dialog.frame_order, SliceFrameOrder::LeftToRightTopToBottom, SliceFrameOrder::LeftToRightTopToBottom.label());
                            ui.selectable_value(&mut self.slicer_dialog.frame_order, SliceFrameOrder::LeftToRightBottomToTop, SliceFrameOrder::LeftToRightBottomToTop.label());
                            ui.selectable_value(&mut self.slicer_dialog.frame_order, SliceFrameOrder::RightToLeftTopToBottom, SliceFrameOrder::RightToLeftTopToBottom.label());
                            ui.selectable_value(&mut self.slicer_dialog.frame_order, SliceFrameOrder::RightToLeftBottomToTop, SliceFrameOrder::RightToLeftBottomToTop.label());
                            // By Column
                            ui.separator();
                            ui.label(egui::RichText::new("By Column").weak().italics());
                            ui.selectable_value(&mut self.slicer_dialog.frame_order, SliceFrameOrder::TopToBottomLeftToRight, SliceFrameOrder::TopToBottomLeftToRight.label());
                            ui.selectable_value(&mut self.slicer_dialog.frame_order, SliceFrameOrder::TopToBottomRightToLeft, SliceFrameOrder::TopToBottomRightToLeft.label());
                            ui.selectable_value(&mut self.slicer_dialog.frame_order, SliceFrameOrder::BottomToTopLeftToRight, SliceFrameOrder::BottomToTopLeftToRight.label());
                            ui.selectable_value(&mut self.slicer_dialog.frame_order, SliceFrameOrder::BottomToTopRightToLeft, SliceFrameOrder::BottomToTopRightToLeft.label());
                        });

                    ui.separator();

                    if ui.button("Select All").clicked() {
                        self.slicer_dialog.selected_cells.clear();
                        for row in 0..self.slicer_dialog.rows {
                            for col in 0..self.slicer_dialog.cols {
                                self.slicer_dialog.selected_cells.push((col, row));
                            }
                        }
                    }
                    if ui.button("Select None").clicked() {
                        self.slicer_dialog.selected_cells.clear();
                    }
                });

                ui.separator();

                // Main content: canvas (left) + sidebar (right)
                let sidebar_width = 200.0;
                let available = ui.available_size();

                ui.horizontal(|ui| {
                    // ── Left: Canvas preview ──────────────────
                    let canvas_width = (available.x - sidebar_width - 16.0).max(200.0);
                    let canvas_height = (available.y - 50.0).max(200.0);

                    let (canvas_resp, painter) = ui.allocate_painter(
                        egui::vec2(canvas_width, canvas_height),
                        egui::Sense::click_and_drag(),
                    );
                    let canvas_rect = canvas_resp.rect;

                    // Dark background for canvas area
                    painter.rect_filled(canvas_rect, 0.0, egui::Color32::from_gray(40));

                    // Clip to canvas area
                    let clip_rect = canvas_rect;

                    if let Some(tex) = &self.slicer_dialog.preview_texture {
                        let sw = self.slicer_dialog.source_width as f32;
                        let sh = self.slicer_dialog.source_height as f32;
                        let zoom = self.slicer_dialog.zoom;
                        let pan = self.slicer_dialog.pan;

                        // Compute fit-to-canvas base scale
                        let fit_scale = (canvas_rect.width() / sw)
                            .min(canvas_rect.height() / sh);

                        // Image display rect
                        let display_w = sw * fit_scale * zoom;
                        let display_h = sh * fit_scale * zoom;
                        let img_origin = egui::pos2(
                            canvas_rect.center().x - display_w / 2.0 + pan.x,
                            canvas_rect.center().y - display_h / 2.0 + pan.y,
                        );
                        let img_rect = egui::Rect::from_min_size(
                            img_origin,
                            egui::vec2(display_w, display_h),
                        );

                        // Draw the sprite sheet texture
                        painter.with_clip_rect(clip_rect).image(
                            tex.id(),
                            img_rect,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            egui::Color32::WHITE,
                        );

                        let pixel_scale = display_w / sw;
                        let cols = self.slicer_dialog.cols;
                        let rows = self.slicer_dialog.rows;
                        let cw = self.slicer_dialog.cell_width;
                        let ch = self.slicer_dialog.cell_height;
                        let sx = self.slicer_dialog.spacing_x;
                        let sy = self.slicer_dialog.spacing_y;
                        let ox = self.slicer_dialog.offset_x;
                        let oy = self.slicer_dialog.offset_y;

                        // Precompute the resolved frame order so numbering reflects the final timeline order
                        let resolved = self.slicer_dialog.resolve_order();

                        // Draw unselected cell darkening and selected cell highlights
                        for row in 0..rows {
                            for col in 0..cols {
                                let (cx, cy, _, _) = self.slicer_dialog.cell_rect(col, row);
                                let screen_x = img_origin.x + cx as f32 * pixel_scale;
                                let screen_y = img_origin.y + cy as f32 * pixel_scale;
                                let screen_w = cw as f32 * pixel_scale;
                                let screen_h = ch as f32 * pixel_scale;
                                let cell_screen_rect = egui::Rect::from_min_size(
                                    egui::pos2(screen_x, screen_y),
                                    egui::vec2(screen_w, screen_h),
                                );

                                // Look up the frame index in the resolved order (not click order)
                                if let Some(frame_idx) = resolved.iter()
                                    .position(|&(c, r)| c == col && r == row)
                                {
                                    // Selected: blue highlight
                                    painter.with_clip_rect(clip_rect).rect_filled(
                                        cell_screen_rect,
                                        0.0,
                                        egui::Color32::from_rgba_unmultiplied(60, 120, 255, 60),
                                    );
                                    painter.with_clip_rect(clip_rect).rect_stroke(
                                        cell_screen_rect,
                                        0.0,
                                        egui::Stroke::new(2.0, egui::Color32::from_rgb(60, 120, 255)),
                                        egui::StrokeKind::Outside,
                                    );
                                    // Frame index number (shows final timeline position)
                                    let num_text = format!("{}", frame_idx);
                                    let font = egui::FontId::proportional((14.0 * zoom.sqrt()).clamp(10.0, 24.0));
                                    painter.with_clip_rect(clip_rect).text(
                                        cell_screen_rect.center(),
                                        egui::Align2::CENTER_CENTER,
                                        &num_text,
                                        font.clone(),
                                        egui::Color32::WHITE,
                                    );
                                } else {
                                    // Unselected: darken
                                    painter.with_clip_rect(clip_rect).rect_filled(
                                        cell_screen_rect,
                                        0.0,
                                        egui::Color32::from_black_alpha(80),
                                    );
                                }
                            }
                        }

                        // Draw grid lines
                        let grid_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgba_unmultiplied(200, 200, 100, 120));
                        for col in 0..=cols {
                            let cx = ox as f32 + col as f32 * (cw + sx) as f32;
                            let screen_x = img_origin.x + cx * pixel_scale;
                            painter.with_clip_rect(clip_rect).line_segment(
                                [egui::pos2(screen_x, img_rect.top()), egui::pos2(screen_x, img_rect.bottom())],
                                grid_stroke,
                            );
                            // Right edge of cell (if spacing > 0)
                            if sx > 0 && col < cols {
                                let rx = ox as f32 + col as f32 * (cw + sx) as f32 + cw as f32;
                                let srx = img_origin.x + rx * pixel_scale;
                                painter.with_clip_rect(clip_rect).line_segment(
                                    [egui::pos2(srx, img_rect.top()), egui::pos2(srx, img_rect.bottom())],
                                    grid_stroke,
                                );
                            }
                        }
                        for row in 0..=rows {
                            let cy = oy as f32 + row as f32 * (ch + sy) as f32;
                            let screen_y = img_origin.y + cy * pixel_scale;
                            painter.with_clip_rect(clip_rect).line_segment(
                                [egui::pos2(img_rect.left(), screen_y), egui::pos2(img_rect.right(), screen_y)],
                                grid_stroke,
                            );
                            if sy > 0 && row < rows {
                                let by = oy as f32 + row as f32 * (ch + sy) as f32 + ch as f32;
                                let sby = img_origin.y + by * pixel_scale;
                                painter.with_clip_rect(clip_rect).line_segment(
                                    [egui::pos2(img_rect.left(), sby), egui::pos2(img_rect.right(), sby)],
                                    grid_stroke,
                                );
                            }
                        }

                        // ── Input handling ──────────────────

                        // Zoom with scroll
                        if canvas_resp.hovered() {
                            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
                            if scroll != 0.0 {
                                let factor = 1.003_f32.powf(scroll);
                                self.slicer_dialog.zoom = (self.slicer_dialog.zoom * factor).clamp(0.1, 32.0);
                            }
                        }

                        // Pan with middle-mouse drag
                        if canvas_resp.middle_clicked() || (canvas_resp.dragged_by(egui::PointerButton::Middle)) {
                            if let Some(pos) = canvas_resp.interact_pointer_pos() {
                                if !self.slicer_dialog.panning {
                                    self.slicer_dialog.panning = true;
                                    self.slicer_dialog.pan_start = pos;
                                    self.slicer_dialog.pan_start_offset = self.slicer_dialog.pan;
                                }
                                self.slicer_dialog.pan = self.slicer_dialog.pan_start_offset + (pos - self.slicer_dialog.pan_start);
                            }
                        }
                        if !canvas_resp.dragged_by(egui::PointerButton::Middle) {
                            self.slicer_dialog.panning = false;
                        }

                        // Left-click cell selection
                        if canvas_resp.clicked() {
                            if let Some(pos) = canvas_resp.interact_pointer_pos() {
                                let canvas_x = (pos.x - img_origin.x) / pixel_scale;
                                let canvas_y = (pos.y - img_origin.y) / pixel_scale;
                                if let Some((col, row)) = self.slicer_dialog.hit_test_cell(canvas_x, canvas_y) {
                                    if let Some(idx) = self.slicer_dialog.selected_cells.iter()
                                        .position(|&(c, r)| c == col && r == row)
                                    {
                                        self.slicer_dialog.selected_cells.remove(idx);
                                    } else {
                                        self.slicer_dialog.selected_cells.push((col, row));
                                    }
                                }
                            }
                        }

                        // Drag-to-select with left button
                        if canvas_resp.drag_started_by(egui::PointerButton::Primary) {
                            if let Some(pos) = canvas_resp.interact_pointer_pos() {
                                let cx = (pos.x - img_origin.x) / pixel_scale;
                                let cy = (pos.y - img_origin.y) / pixel_scale;
                                if let Some(cell) = self.slicer_dialog.hit_test_cell(cx, cy) {
                                    self.slicer_dialog.drag_selecting = true;
                                    self.slicer_dialog.drag_start_cell = Some(cell);
                                }
                            }
                        }
                        if canvas_resp.drag_stopped_by(egui::PointerButton::Primary) {
                            if self.slicer_dialog.drag_selecting {
                                if let (Some(start), Some(pos)) = (self.slicer_dialog.drag_start_cell, canvas_resp.interact_pointer_pos()) {
                                    let cx = (pos.x - img_origin.x) / pixel_scale;
                                    let cy = (pos.y - img_origin.y) / pixel_scale;
                                    if let Some(end) = self.slicer_dialog.hit_test_cell(cx, cy) {
                                        if start != end { // Only range-select if dragged to different cell
                                            let min_col = start.0.min(end.0);
                                            let max_col = start.0.max(end.0);
                                            let min_row = start.1.min(end.1);
                                            let max_row = start.1.max(end.1);
                                            for r in min_row..=max_row {
                                                for c in min_col..=max_col {
                                                    if !self.slicer_dialog.selected_cells.iter().any(|&(sc, sr)| sc == c && sr == r) {
                                                        self.slicer_dialog.selected_cells.push((c, r));
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                                self.slicer_dialog.drag_selecting = false;
                                self.slicer_dialog.drag_start_cell = None;
                            }
                        }
                    }

                    ui.add_space(8.0);

                    // ── Right: Sidebar controls ──────────────
                    ui.vertical(|ui| {
                        ui.set_width(sidebar_width);

                        ui.heading("Grid");
                        ui.separator();

                        // Grid mode
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut self.slicer_dialog.grid_mode, SliceGridMode::ByCellCount, "By Count");
                            ui.radio_value(&mut self.slicer_dialog.grid_mode, SliceGridMode::ByCellSize, "By Size");
                        });

                        let mut grid_changed = false;

                        match self.slicer_dialog.grid_mode {
                            SliceGridMode::ByCellCount => {
                                ui.horizontal(|ui| {
                                    ui.label("Horizontal:");
                                    if ui.add(egui::DragValue::new(&mut self.slicer_dialog.cols).range(1..=256)).changed() {
                                        grid_changed = true;
                                    }
                                });
                                ui.horizontal(|ui| {
                                    ui.label("Vertical:");
                                    if ui.add(egui::DragValue::new(&mut self.slicer_dialog.rows).range(1..=256)).changed() {
                                        grid_changed = true;
                                    }
                                });
                            }
                            SliceGridMode::ByCellSize => {
                                ui.horizontal(|ui| {
                                    ui.label("Width:");
                                    if ui.add(egui::DragValue::new(&mut self.slicer_dialog.cell_width).range(1..=self.slicer_dialog.source_width).suffix(" px")).changed() {
                                        grid_changed = true;
                                    }
                                });
                                ui.horizontal(|ui| {
                                    ui.label("Height:");
                                    if ui.add(egui::DragValue::new(&mut self.slicer_dialog.cell_height).range(1..=self.slicer_dialog.source_height).suffix(" px")).changed() {
                                        grid_changed = true;
                                    }
                                });
                            }
                        }

                        ui.add_space(8.0);
                        ui.label("Separation");
                        ui.horizontal(|ui| {
                            if ui.add(egui::DragValue::new(&mut self.slicer_dialog.spacing_x).range(0..=128).suffix(" px")).changed() {
                                grid_changed = true;
                            }
                            if ui.add(egui::DragValue::new(&mut self.slicer_dialog.spacing_y).range(0..=128).suffix(" px")).changed() {
                                grid_changed = true;
                            }
                        });

                        ui.label("Offset");
                        ui.horizontal(|ui| {
                            if ui.add(egui::DragValue::new(&mut self.slicer_dialog.offset_x).range(0..=self.slicer_dialog.source_width.saturating_sub(1)).suffix(" px")).changed() {
                                grid_changed = true;
                            }
                            if ui.add(egui::DragValue::new(&mut self.slicer_dialog.offset_y).range(0..=self.slicer_dialog.source_height.saturating_sub(1)).suffix(" px")).changed() {
                                grid_changed = true;
                            }
                        });

                        if grid_changed {
                            self.slicer_dialog.sync_grid();
                            self.slicer_dialog.selected_cells.clear();
                        }

                        ui.add_space(8.0);
                        ui.separator();

                        if ui.button("Auto Slice").clicked() {
                            self.slicer_dialog.auto_slice();
                        }

                        ui.add_space(8.0);
                        ui.separator();
                        ui.heading("Options");

                        ui.horizontal(|ui| {
                            ui.label("Duration:");
                            ui.add(egui::DragValue::new(&mut self.slicer_dialog.frame_duration_ms).range(1..=10000).suffix(" ms"));
                        });

                        ui.checkbox(&mut self.slicer_dialog.create_tag, "Create tag from filename");

                        ui.add_space(8.0);

                        // Info text
                        let n_selected = self.slicer_dialog.selected_cells.len();
                        ui.label(format!(
                            "{}x{} grid, {} selected",
                            self.slicer_dialog.cols,
                            self.slicer_dialog.rows,
                            n_selected,
                        ));
                        if n_selected > 0 {
                            ui.label(format!(
                                "{}x{} px per frame",
                                self.slicer_dialog.cell_width,
                                self.slicer_dialog.cell_height,
                            ));
                        }
                        ui.label(format!(
                            "Source: {}x{}",
                            self.slicer_dialog.source_width,
                            self.slicer_dialog.source_height,
                        ));
                    });
                });

                ui.separator();

                // Bottom bar: Add Frames + Cancel
                ui.horizontal(|ui| {
                    let n = self.slicer_dialog.selected_cells.len();
                    if ui.add_enabled(n > 0, egui::Button::new(format!("Add {} Frame(s)", n))).clicked() {
                        do_import = true;
                    }
                    if ui.button("Cancel").clicked() {
                        close = true;
                    }
                });
            });

        // Handle escape key
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            close = true;
        }

        if close {
            self.slicer_dialog.open = false;
            self.slicer_dialog.source_rgba.clear();
            self.slicer_dialog.preview_texture = None;
        }

        if do_import {
            self.burst_slicer_to_timeline();
        }
    }

    /// Create a new document from the slicer dialog's selected cells.
    fn burst_slicer_to_timeline(&mut self) {
        use yoyopix_core::{Cel, Image, Sprite};

        if self.slicer_dialog.selected_cells.is_empty() || self.slicer_dialog.source_rgba.is_empty() { return; }

        // Extract everything we need from slicer_dialog before borrowing self mutably
        let ordered = self.slicer_dialog.resolve_order();
        let frame_w = self.slicer_dialog.cell_width;
        let frame_h = self.slicer_dialog.cell_height;
        let duration = self.slicer_dialog.frame_duration_ms;
        let create_tag = self.slicer_dialog.create_tag;
        let source_name = self.slicer_dialog.source_name.clone();

        // Collect cell rects
        let cell_rects: Vec<(u32, u32)> = ordered.iter().map(|&(col, row)| {
            let (sx, sy, _, _) = self.slicer_dialog.cell_rect(col, row);
            (sx, sy)
        }).collect();

        let source = Image::from_rgba_data(
            self.slicer_dialog.source_width,
            self.slicer_dialog.source_height,
            self.slicer_dialog.source_rgba.clone(),
        );

        let mut sprite = Sprite::new(frame_w, frame_h, ColorMode::Rgba);
        let layer_id = sprite.first_image_layer_id().unwrap();

        // Unlock background layer and rename
        if let Some(layer) = sprite.get_layer_mut(layer_id) {
            layer.common_mut().name = "Layer 1".to_string();
            layer.common_mut().editable = true;
        }

        for (i, &(src_x, src_y)) in cell_rects.iter().enumerate() {
            let cropped = source.crop(src_x, src_y, frame_w, frame_h);

            let frame_idx = if i == 0 {
                0 // frame 0 already exists from Sprite::new
            } else {
                sprite.add_frame()
            };

            let cel = Cel::new(frame_idx, cropped);
            sprite.set_cel(layer_id, frame_idx, cel);
        }

        // Set frame durations
        for f in 0..sprite.num_frames() {
            if let Some(fd) = sprite.frame_data_mut(f) {
                fd.duration_ms = duration;
            }
        }

        // Optionally create a tag
        if create_tag && sprite.num_frames() > 1 {
            let tag_name = if source_name.is_empty() {
                "Imported".to_string()
            } else {
                source_name.clone()
            };
            sprite.add_tag(
                tag_name,
                0,
                sprite.num_frames() - 1,
            );
        }

        let id = self.next_doc_id();
        let name = if source_name.is_empty() {
            self.next_sprite_name()
        } else {
            source_name
        };
        let doc = Document::new(id, name, sprite);
        self.add_document(doc);

        self.slicer_dialog.open = false;
        self.slicer_dialog.source_rgba.clear();
        self.slicer_dialog.preview_texture = None;
    }

    // ── Sprite sheet export dialog ─────────────────────────────────────

    fn show_sprite_sheet_dialog(&mut self, ctx: &egui::Context) {
        if !self.sprite_sheet_dialog.open { return; }

        let mut do_export = false;
        let mut do_close = false;

        // Build layer list from active document
        let layer_entries: Vec<(yoyopix_core::LayerId, String)> = if let Some(doc) = self.active_doc() {
            doc.sprite.layer_order().iter()
                .filter(|id| matches!(doc.sprite.get_layer(**id), Some(yoyopix_core::Layer::Image(_))))
                .map(|id| (*id, doc.sprite.get_layer(*id).unwrap().common().name.clone()))
                .collect()
        } else {
            Vec::new()
        };

        egui::Window::new("Export Sprite Sheet")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_min_width(440.0);
                let label_width = 100.0;

                // ── Sheet Type ──
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2(label_width, ui.spacing().interact_size.y),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| { ui.label("Sheet Type:"); },
                    );
                    egui::ComboBox::from_id_salt("ss_sheet_type")
                        .width(160.0)
                        .selected_text(self.sprite_sheet_dialog.sheet_type.label())
                        .show_ui(ui, |ui| {
                            use yoyopix_io::SheetType;
                            for &st in &[SheetType::HorizontalStrip, SheetType::VerticalStrip, SheetType::ByRows, SheetType::ByColumns, SheetType::Packed] {
                                ui.selectable_value(&mut self.sprite_sheet_dialog.sheet_type, st, st.label());
                            }
                        });
                });

                // ── Constraints ──
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2(label_width, ui.spacing().interact_size.y),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| { ui.label("Constraints:"); },
                    );
                    let constraint_label = match self.sprite_sheet_dialog.constraint_mode {
                        1 => "Fixed # of Columns",
                        2 => "Fixed Width",
                        _ => "None",
                    };
                    egui::ComboBox::from_id_salt("ss_constraint")
                        .width(140.0)
                        .selected_text(constraint_label)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.sprite_sheet_dialog.constraint_mode, 0, "None");
                            ui.selectable_value(&mut self.sprite_sheet_dialog.constraint_mode, 1, "Fixed # of Columns");
                            ui.selectable_value(&mut self.sprite_sheet_dialog.constraint_mode, 2, "Fixed Width");
                        });
                    match self.sprite_sheet_dialog.constraint_mode {
                        1 => {
                            ui.add(egui::DragValue::new(&mut self.sprite_sheet_dialog.fixed_columns_value)
                                .range(1..=256).speed(1));
                        }
                        2 => {
                            ui.add(egui::DragValue::new(&mut self.sprite_sheet_dialog.fixed_width_value)
                                .range(1..=8192).speed(1).suffix(" px"));
                        }
                        _ => {}
                    }
                });

                ui.horizontal(|ui| {
                    ui.add_space(label_width + 8.0);
                    ui.checkbox(&mut self.sprite_sheet_dialog.merge_duplicates, "Merge Duplicates");
                    ui.checkbox(&mut self.sprite_sheet_dialog.ignore_empty, "Ignore Empty");
                });

                // ── Sprite section ──
                ui.separator();
                ui.colored_label(egui::Color32::from_rgb(100, 160, 255), "Sprite");

                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2(label_width, ui.spacing().interact_size.y),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| { ui.label("Source:"); },
                    );
                    egui::ComboBox::from_id_salt("ss_source")
                        .width(140.0)
                        .selected_text(self.sprite_sheet_dialog.source.label())
                        .show_ui(ui, |ui| {
                            use yoyopix_io::SheetSource;
                            ui.selectable_value(&mut self.sprite_sheet_dialog.source, SheetSource::Sprite, "Sprite");
                            ui.selectable_value(&mut self.sprite_sheet_dialog.source, SheetSource::SpriteGrid, "Sprite Grid");
                            ui.selectable_value(&mut self.sprite_sheet_dialog.source, SheetSource::Tilesets, "Tilesets");
                        });
                });

                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2(label_width, ui.spacing().interact_size.y),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| { ui.label("Layers:"); },
                    );
                    let layer_label = match self.sprite_sheet_dialog.layer_selection_idx {
                        0 => "Visible layers".to_string(),
                        1 => "Selected layers".to_string(),
                        n => {
                            let idx = n - 2;
                            if idx < layer_entries.len() {
                                format!("Layer: {}", layer_entries[idx].1)
                            } else {
                                "Visible layers".to_string()
                            }
                        }
                    };
                    egui::ComboBox::from_id_salt("ss_layers")
                        .width(160.0)
                        .selected_text(&layer_label)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.sprite_sheet_dialog.layer_selection_idx, 0, "Visible layers");
                            ui.selectable_value(&mut self.sprite_sheet_dialog.layer_selection_idx, 1, "Selected layers");
                            for (i, (_id, name)) in layer_entries.iter().enumerate() {
                                ui.selectable_value(
                                    &mut self.sprite_sheet_dialog.layer_selection_idx,
                                    i + 2,
                                    format!("Layer: {}", name),
                                );
                            }
                        });
                    ui.checkbox(&mut self.sprite_sheet_dialog.split_layers, "Split Layers");
                });

                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2(label_width, ui.spacing().interact_size.y),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| { ui.label("Frames:"); },
                    );
                    egui::ComboBox::from_id_salt("ss_frames")
                        .width(140.0)
                        .selected_text(self.sprite_sheet_dialog.frame_selection.label())
                        .show_ui(ui, |ui| {
                            use yoyopix_io::SheetFrameSelection;
                            ui.selectable_value(&mut self.sprite_sheet_dialog.frame_selection, SheetFrameSelection::AllFrames, "All frames");
                            ui.selectable_value(&mut self.sprite_sheet_dialog.frame_selection, SheetFrameSelection::SelectedFrames, "Selected frames");
                        });
                    ui.checkbox(&mut self.sprite_sheet_dialog.split_tags, "Split Tags");
                });

                // ── Borders section ──
                ui.separator();
                ui.colored_label(egui::Color32::from_rgb(100, 160, 255), "Borders");

                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2(label_width, ui.spacing().interact_size.y),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| { ui.label("Border Padding:"); },
                    );
                    ui.add(egui::DragValue::new(&mut self.sprite_sheet_dialog.border_padding).range(0..=64).speed(1));
                    ui.add_space(16.0);
                    ui.checkbox(&mut self.sprite_sheet_dialog.trim_sprite, "Trim Sprite");
                    ui.checkbox(&mut self.sprite_sheet_dialog.extrude, "Extrude");
                });

                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2(label_width, ui.spacing().interact_size.y),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| { ui.label("Spacing:"); },
                    );
                    ui.add(egui::DragValue::new(&mut self.sprite_sheet_dialog.spacing).range(0..=64).speed(1));
                    ui.add_space(16.0);
                    ui.checkbox(&mut self.sprite_sheet_dialog.trim_cels, "Trim Cels");
                });

                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2(label_width, ui.spacing().interact_size.y),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| { ui.label("Inner Padding:"); },
                    );
                    ui.add(egui::DragValue::new(&mut self.sprite_sheet_dialog.inner_padding).range(0..=64).speed(1));
                });

                // ── Output section ──
                ui.separator();
                ui.colored_label(egui::Color32::from_rgb(100, 160, 255), "Output");

                ui.horizontal(|ui| {
                    ui.checkbox(&mut true.clone(), ""); // Output File checkbox (always on for now)
                    ui.label("Output File");
                    ui.add(egui::TextEdit::singleline(&mut self.sprite_sheet_dialog.output_filename)
                        .desired_width(220.0));
                    #[cfg(target_arch = "wasm32")]
                    if ui.button("[...]").clicked() {
                        let filename = self.sprite_sheet_dialog.output_filename.clone();
                        let queue = self.pending_io.clone();
                        let egui_ctx = self.egui_ctx.clone();
                        wasm_bindgen_futures::spawn_local(async move {
                            match crate::web_fs::pick_save_handle(&filename, "PNG Image", ".png").await {
                                Ok((handle, file_name)) => {
                                    queue.lock().unwrap().push(WebIoMessage::SpriteSheetHandlePicked { handle, file_name });
                                    if let Some(ctx) = egui_ctx { ctx.request_repaint(); }
                                }
                                Err(e) => {
                                    if !e.contains("AbortError") && !e.contains("user aborted") {
                                        log::error!("Browse failed: {}", e);
                                    }
                                }
                            }
                        });
                    }
                });

                ui.checkbox(&mut self.sprite_sheet_dialog.json_data, "JSON Data");

                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.sprite_sheet_dialog.open_sprite_sheet, "Open Sprite Sheet");
                    ui.checkbox(&mut self.sprite_sheet_dialog.preview, "Preview");
                });

                ui.add_space(8.0);

                // ── Buttons ──
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Cancel").clicked() {
                            do_close = true;
                        }
                        if ui.button("Export").clicked() {
                            do_export = true;
                        }
                    });
                });
            });

        if do_close {
            self.sprite_sheet_dialog.open = false;
        }

        if do_export {
            self.execute_sprite_sheet_export(&layer_entries);
        }
    }

    fn execute_sprite_sheet_export(&mut self, layer_entries: &[(yoyopix_core::LayerId, String)]) {
        use yoyopix_io::{SheetConstraint, SheetLayerSelection};

        if !self.auth.can_export() {
            self.auth.status_message = Some(self.auth.export_status_text());
            log::warn!("Sprite sheet export blocked: {}", self.auth.export_status_text());
            return;
        }

        // Record export usage (optimistic — before async write)
        self.auth.record_export();

        let doc = match self.active_doc() {
            Some(d) => d,
            None => return,
        };

        // Build layer selection from index
        let layer_selection = match self.sprite_sheet_dialog.layer_selection_idx {
            0 => SheetLayerSelection::VisibleLayers,
            1 => SheetLayerSelection::SelectedLayers,
            n => {
                let idx = n - 2;
                if idx < layer_entries.len() {
                    SheetLayerSelection::SingleLayer(layer_entries[idx].0)
                } else {
                    SheetLayerSelection::VisibleLayers
                }
            }
        };

        // Build constraint from mode
        let constraint = match self.sprite_sheet_dialog.constraint_mode {
            1 => SheetConstraint::FixedColumns(self.sprite_sheet_dialog.fixed_columns_value),
            2 => SheetConstraint::FixedWidth(self.sprite_sheet_dialog.fixed_width_value),
            _ => SheetConstraint::None,
        };

        let config = yoyopix_io::SpriteSheetConfig {
            sheet_type: self.sprite_sheet_dialog.sheet_type,
            constraint,
            merge_duplicates: self.sprite_sheet_dialog.merge_duplicates,
            ignore_empty: self.sprite_sheet_dialog.ignore_empty,
            source: self.sprite_sheet_dialog.source,
            layer_selection,
            split_layers: self.sprite_sheet_dialog.split_layers,
            frame_selection: self.sprite_sheet_dialog.frame_selection,
            split_tags: self.sprite_sheet_dialog.split_tags,
            border_padding: self.sprite_sheet_dialog.border_padding,
            spacing: self.sprite_sheet_dialog.spacing,
            inner_padding: self.sprite_sheet_dialog.inner_padding,
            trim_sprite: self.sprite_sheet_dialog.trim_sprite,
            trim_cels: self.sprite_sheet_dialog.trim_cels,
            extrude: self.sprite_sheet_dialog.extrude,
        };

        let filename = self.sprite_sheet_dialog.output_filename.clone();
        let active_layer = doc.active_layer_id();
        let active_frame = Some(doc.active_frame());

        let result = yoyopix_io::export_sprite_sheet_configured(
            &doc.sprite, &config, &filename, active_layer, active_frame,
        );

        match result {
            Ok((png_bytes, json_string)) => {
                if png_bytes.is_empty() {
                    log::warn!("Sprite sheet export produced no data (no frames?)");
                    self.sprite_sheet_dialog.open = false;
                    return;
                }

                // Open sprite sheet as new document if requested (before async save takes ownership)
                if self.sprite_sheet_dialog.open_sprite_sheet {
                    if let Ok(new_sprite) = yoyopix_io::import_png_from_bytes(&png_bytes) {
                        let id = self.next_doc_id();
                        let mut new_doc = Document::new(id, filename.clone(), new_sprite);
                        new_doc.dirty = false;
                        self.add_document(new_doc);
                    }
                }

                #[cfg(target_arch = "wasm32")]
                {
                    let handle = self.sprite_sheet_dialog.save_handle.take();
                    let save_json = self.sprite_sheet_dialog.json_data;
                    let json_clone = json_string.clone();
                    let filename_clone = filename.clone();
                    let queue = self.pending_io.clone();
                    let egui_ctx = self.egui_ctx.clone();

                    wasm_bindgen_futures::spawn_local(async move {
                        // Save PNG
                        let result = if let Some(h) = handle {
                            crate::web_fs::write_to_handle(&h, &png_bytes, &filename_clone).await
                        } else {
                            crate::web_fs::pick_and_save(
                                &filename_clone, "PNG Image", ".png", &png_bytes
                            ).await.map(|_| ())
                        };
                        if let Err(e) = result {
                            if !e.contains("AbortError") && !e.contains("user aborted") {
                                queue.lock().unwrap().push(WebIoMessage::Error(
                                    format!("Sprite sheet export failed: {}", e)
                                ));
                            }
                        }

                        // Optionally save JSON
                        if save_json {
                            let json_filename = filename_clone.replace(".png", ".json");
                            let _ = crate::web_fs::pick_and_save(
                                &json_filename, "JSON", ".json", json_clone.as_bytes()
                            ).await;
                        }

                        if let Some(ctx) = egui_ctx { ctx.request_repaint(); }
                    });
                }

                #[cfg(not(target_arch = "wasm32"))]
                {
                    use std::path::Path;
                    let path = Path::new(&filename);
                    if let Err(e) = std::fs::write(path, &png_bytes) {
                        log::error!("Failed to write sprite sheet: {}", e);
                    }
                    if self.sprite_sheet_dialog.json_data {
                        let json_path = path.with_extension("json");
                        if let Err(e) = std::fs::write(&json_path, &json_string) {
                            log::error!("Failed to write JSON: {}", e);
                        }
                    }
                }
            }
            Err(e) => {
                log::error!("Sprite sheet export failed: {}", e);
            }
        }

        self.sprite_sheet_dialog.open = false;
        #[cfg(target_arch = "wasm32")]
        { self.sprite_sheet_dialog.save_handle = None; }
    }

    fn show_godot_export_dialog(&mut self, ctx: &egui::Context) {
        if !self.godot_export_dialog.open { return; }

        let mut do_export = false;
        let mut do_close = false;

        egui::Window::new("Export Godot 4 Scene")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_min_width(420.0);

                ui.horizontal(|ui| {
                    ui.label("Scene Name:");
                    ui.text_edit_singleline(&mut self.godot_export_dialog.scene_name);
                });

                // Resource Path — "Resource Path" in ZIP mode (where both files live),
                // "Godot Asset Path" in Separate mode (where the PNG will be in the Godot project)
                ui.horizontal(|ui| {
                    let label = if self.godot_export_dialog.output_mode == GodotOutputMode::SeparateFiles {
                        "Godot Asset Path:"
                    } else {
                        "Resource Path:"
                    };
                    ui.label(label);
                    ui.add(egui::TextEdit::singleline(&mut self.godot_export_dialog.resource_path)
                        .desired_width(220.0));
                });

                // Show a preview of the resolved PNG path that will be written into the .tscn
                {
                    let res = &self.godot_export_dialog.resource_path;
                    let res_normalized = if res.is_empty() {
                        "res://".to_string()
                    } else if !res.ends_with('/') {
                        format!("{}/", res)
                    } else {
                        res.clone()
                    };
                    let png_name = if self.godot_export_dialog.output_mode == GodotOutputMode::SeparateFiles {
                        self.godot_export_dialog.asset_filename.clone()
                    } else {
                        format!("{}.png", self.godot_export_dialog.scene_name)
                    };
                    let full_ref = format!("{}{}", res_normalized, png_name);
                    ui.horizontal(|ui| {
                        ui.label("  .tscn references:");
                        ui.label(egui::RichText::new(&full_ref).weak().italics());
                    });
                }

                ui.add_space(6.0);

                // Scene type dropdown
                ui.horizontal(|ui| {
                    ui.label("Scene Type:");
                    egui::ComboBox::from_id_salt("godot_scene_type")
                        .selected_text(self.godot_export_dialog.scene_type.label())
                        .show_ui(ui, |ui| {
                            for st in yoyopix_io::GodotSceneType::ALL {
                                ui.selectable_value(
                                    &mut self.godot_export_dialog.scene_type,
                                    st,
                                    st.label(),
                                );
                            }
                        });
                });

                // Auto-set collision to None when Decoration is selected
                if self.godot_export_dialog.scene_type == yoyopix_io::GodotSceneType::Decoration {
                    self.godot_export_dialog.collision_shape = yoyopix_io::GodotCollisionShape::None;
                }

                // Collision shape dropdown (disabled for Decoration)
                let is_decoration = self.godot_export_dialog.scene_type == yoyopix_io::GodotSceneType::Decoration;
                ui.horizontal(|ui| {
                    ui.label("Collision:");
                    ui.add_enabled_ui(!is_decoration, |ui| {
                        egui::ComboBox::from_id_salt("godot_collision")
                            .selected_text(self.godot_export_dialog.collision_shape.label())
                            .show_ui(ui, |ui| {
                                for cs in yoyopix_io::GodotCollisionShape::ALL {
                                    ui.selectable_value(
                                        &mut self.godot_export_dialog.collision_shape,
                                        cs,
                                        cs.label(),
                                    );
                                }
                            });
                    });
                });

                ui.add_space(6.0);
                ui.separator();
                ui.add_space(4.0);

                // Output mode toggle
                ui.horizontal(|ui| {
                    ui.label("Output:");
                    ui.selectable_value(&mut self.godot_export_dialog.output_mode,
                        GodotOutputMode::Zip, "ZIP Bundle");
                    ui.selectable_value(&mut self.godot_export_dialog.output_mode,
                        GodotOutputMode::SeparateFiles, "Separate Files");
                });

                ui.add_space(4.0);

                match self.godot_export_dialog.output_mode {
                    GodotOutputMode::Zip => {
                        // Single ZIP output
                        ui.horizontal(|ui| {
                            ui.label("Output File:");
                            ui.add(egui::TextEdit::singleline(&mut self.godot_export_dialog.zip_filename)
                                .desired_width(220.0));
                            #[cfg(target_arch = "wasm32")]
                            if ui.button("[...]").clicked() {
                                let filename = self.godot_export_dialog.zip_filename.clone();
                                let queue = self.pending_io.clone();
                                let egui_ctx = self.egui_ctx.clone();
                                wasm_bindgen_futures::spawn_local(async move {
                                    match crate::web_fs::pick_save_handle(&filename, "ZIP Archive", ".zip").await {
                                        Ok((handle, file_name)) => {
                                            queue.lock().unwrap().push(WebIoMessage::GodotZipHandlePicked { handle, file_name });
                                            if let Some(ctx) = egui_ctx { ctx.request_repaint(); }
                                        }
                                        Err(e) => {
                                            if !e.contains("AbortError") && !e.contains("user aborted") {
                                                log::error!("Browse failed: {}", e);
                                            }
                                        }
                                    }
                                });
                            }
                        });
                    }
                    GodotOutputMode::SeparateFiles => {
                        // Asset (PNG) output — filename field + directory picker
                        ui.horizontal(|ui| {
                            ui.label("Asset Output:");
                            ui.add(egui::TextEdit::singleline(&mut self.godot_export_dialog.asset_filename)
                                .desired_width(200.0));
                            #[cfg(target_arch = "wasm32")]
                            if ui.button("[...]").clicked() {
                                let queue = self.pending_io.clone();
                                let egui_ctx = self.egui_ctx.clone();
                                wasm_bindgen_futures::spawn_local(async move {
                                    match crate::web_fs::pick_directory().await {
                                        Ok((dir_handle, dir_name)) => {
                                            queue.lock().unwrap().push(WebIoMessage::GodotAssetDirPicked { dir_handle, dir_name });
                                            if let Some(ctx) = egui_ctx { ctx.request_repaint(); }
                                        }
                                        Err(e) => {
                                            if !e.contains("AbortError") && !e.contains("user aborted") {
                                                log::error!("Browse failed: {}", e);
                                            }
                                        }
                                    }
                                });
                            }
                        });
                        // Scene (.tscn) output
                        ui.horizontal(|ui| {
                            ui.label("Scene Output:");
                            ui.add(egui::TextEdit::singleline(&mut self.godot_export_dialog.scene_filename)
                                .desired_width(200.0));
                            #[cfg(target_arch = "wasm32")]
                            if ui.button("[...]").clicked() {
                                let filename = self.godot_export_dialog.scene_filename.clone();
                                let queue = self.pending_io.clone();
                                let egui_ctx = self.egui_ctx.clone();
                                wasm_bindgen_futures::spawn_local(async move {
                                    match crate::web_fs::pick_save_handle(&filename, "Godot Scene", ".tscn").await {
                                        Ok((handle, file_name)) => {
                                            queue.lock().unwrap().push(WebIoMessage::GodotSceneHandlePicked { handle, file_name });
                                            if let Some(ctx) = egui_ctx { ctx.request_repaint(); }
                                        }
                                        Err(e) => {
                                            if !e.contains("AbortError") && !e.contains("user aborted") {
                                                log::error!("Browse failed: {}", e);
                                            }
                                        }
                                    }
                                });
                            }
                        });
                    }
                }

                ui.add_space(8.0);

                ui.horizontal(|ui| {
                    if ui.button("Export").clicked() {
                        do_export = true;
                    }
                    if ui.button("Cancel").clicked() {
                        do_close = true;
                    }
                });
            });

        if do_close {
            self.godot_export_dialog.open = false;
        }
        if do_export {
            self.execute_godot_export();
        }
    }

    fn execute_godot_export(&mut self) {
        if !self.auth.can_export() {
            self.auth.status_message = Some(self.auth.export_status_text());
            log::warn!("Godot export blocked: {}", self.auth.export_status_text());
            return;
        }

        self.auth.record_export();

        let doc = match self.active_doc() {
            Some(d) => d,
            None => return,
        };

        let scene_name = self.godot_export_dialog.scene_name.clone();
        let resource_path = self.godot_export_dialog.resource_path.clone();
        let scene_type = self.godot_export_dialog.scene_type;
        let collision_shape = self.godot_export_dialog.collision_shape;
        let output_mode = self.godot_export_dialog.output_mode;

        match output_mode {
            GodotOutputMode::Zip => {
                // Generate ZIP bundle (PNG + .tscn inside)
                let result = yoyopix_io::export_godot_scene(
                    &doc.sprite, &scene_name, &resource_path, scene_type, collision_shape,
                );
                match result {
                    Ok(zip_bytes) => {
                        let zip_filename = self.godot_export_dialog.zip_filename.clone();

                        #[cfg(target_arch = "wasm32")]
                        {
                            let handle = self.godot_export_dialog.zip_handle.take();
                            let queue = self.pending_io.clone();
                            let egui_ctx = self.egui_ctx.clone();

                            wasm_bindgen_futures::spawn_local(async move {
                                let result = if let Some(h) = handle {
                                    crate::web_fs::write_to_handle(&h, &zip_bytes, &zip_filename).await
                                } else {
                                    crate::web_fs::pick_and_save(
                                        &zip_filename, "ZIP Archive", ".zip", &zip_bytes
                                    ).await.map(|_| ())
                                };
                                if let Err(e) = result {
                                    if !e.contains("AbortError") && !e.contains("user aborted") {
                                        queue.lock().unwrap().push(WebIoMessage::Error(
                                            format!("Godot export failed: {}", e)
                                        ));
                                    }
                                }
                                if let Some(ctx) = egui_ctx { ctx.request_repaint(); }
                            });
                        }

                        #[cfg(not(target_arch = "wasm32"))]
                        {
                            if let Err(e) = std::fs::write(&zip_filename, &zip_bytes) {
                                log::error!("Failed to write Godot export ZIP: {}", e);
                            }
                        }
                    }
                    Err(e) => {
                        log::error!("Godot scene export failed: {}", e);
                    }
                }
            }
            GodotOutputMode::SeparateFiles => {
                let asset_filename = self.godot_export_dialog.asset_filename.clone();
                let result = yoyopix_io::export_godot_scene_separate(
                    &doc.sprite, &scene_name, &resource_path, &asset_filename,
                    scene_type, collision_shape,
                );
                let (png_bytes, tscn_text) = match result {
                    Ok(pair) => pair,
                    Err(e) => {
                        log::error!("Godot export failed: {}", e);
                        self.godot_export_dialog.open = false;
                        return;
                    }
                };
                let tscn_bytes = tscn_text.into_bytes();
                let asset_filename = self.godot_export_dialog.asset_filename.clone();
                let scene_filename = self.godot_export_dialog.scene_filename.clone();

                #[cfg(target_arch = "wasm32")]
                {
                    let asset_dir_handle = self.godot_export_dialog.asset_dir_handle.take();
                    let scene_handle = self.godot_export_dialog.scene_handle.take();
                    let queue = self.pending_io.clone();
                    let egui_ctx = self.egui_ctx.clone();

                    wasm_bindgen_futures::spawn_local(async move {
                        // Save PNG — write into the selected directory, or fallback to save dialog
                        let png_result = if let Some(dir) = asset_dir_handle {
                            crate::web_fs::write_to_directory(&dir, &asset_filename, &png_bytes).await
                        } else {
                            crate::web_fs::pick_and_save(
                                &asset_filename, "PNG Image", ".png", &png_bytes
                            ).await.map(|_| ())
                        };
                        if let Err(e) = png_result {
                            if !e.contains("AbortError") && !e.contains("user aborted") {
                                queue.lock().unwrap().push(WebIoMessage::Error(
                                    format!("Godot export (PNG) failed: {}", e)
                                ));
                            }
                        }

                        // Save .tscn
                        let tscn_result = if let Some(h) = scene_handle {
                            crate::web_fs::write_to_handle(&h, &tscn_bytes, &scene_filename).await
                        } else {
                            crate::web_fs::pick_and_save(
                                &scene_filename, "Godot Scene", ".tscn", &tscn_bytes
                            ).await.map(|_| ())
                        };
                        if let Err(e) = tscn_result {
                            if !e.contains("AbortError") && !e.contains("user aborted") {
                                queue.lock().unwrap().push(WebIoMessage::Error(
                                    format!("Godot export (.tscn) failed: {}", e)
                                ));
                            }
                        }

                        if let Some(ctx) = egui_ctx { ctx.request_repaint(); }
                    });
                }

                #[cfg(not(target_arch = "wasm32"))]
                {
                    if let Err(e) = std::fs::write(&asset_filename, &png_bytes) {
                        log::error!("Failed to write PNG: {}", e);
                    }
                    if let Err(e) = std::fs::write(&scene_filename, &tscn_bytes) {
                        log::error!("Failed to write .tscn: {}", e);
                    }
                }
            }
        }

        self.godot_export_dialog.open = false;
        #[cfg(target_arch = "wasm32")]
        {
            self.godot_export_dialog.zip_handle = None;
            self.godot_export_dialog.asset_dir_handle = None;
            self.godot_export_dialog.scene_handle = None;
        }
    }

    /// Execute Godot export from the plugin side panel (always Separate Files mode).
    ///
    /// Exports PNG (asset), .tscn (scene), and .gd (script) files.
    fn execute_godot_panel_export(&mut self) {
        if !self.auth.can_export() {
            self.auth.status_message = Some(self.auth.export_status_text());
            log::warn!("Godot panel export blocked: {}", self.auth.export_status_text());
            return;
        }

        self.auth.record_export();

        let doc = match self.active_doc() {
            Some(d) => d,
            None => return,
        };

        let scene_name = doc.godot_panel.scene_name.clone();
        let resource_path = doc.godot_panel.resource_path.clone();
        let asset_filename = doc.godot_panel.asset_filename.clone();
        let scene_type = doc.godot_panel.scene_type;
        let collision_shape = doc.godot_panel.collision_shape;

        let result = yoyopix_io::export_godot_scene_separate(
            &doc.sprite, &scene_name, &resource_path, &asset_filename,
            scene_type, collision_shape,
        );
        let (png_bytes, tscn_text) = match result {
            Ok(pair) => pair,
            Err(e) => {
                log::error!("Godot panel export failed: {}", e);
                return;
            }
        };
        let tscn_bytes = tscn_text.into_bytes();
        let scene_filename = doc.godot_panel.scene_filename.clone();

        #[cfg(target_arch = "wasm32")]
        {
            let doc = self.active_doc_mut().unwrap();
            // Clone handles so they persist for future exports (don't .take()!)
            let asset_dir_handle = doc.godot_panel.asset_dir_handle.clone();
            let scene_handle = doc.godot_panel.scene_handle.clone();
            let script_handle = doc.godot_panel.script_handle.clone();
            let script_filename = doc.godot_panel.script_filename.clone();
            // Use the GDScript editor text (user-editable, may be from template or custom)
            let gd_bytes = doc.godot_panel.script_editor_text.clone().into_bytes();
            // End mutable doc borrow before borrowing self fields
            let _ = doc;
            let queue = self.pending_io.clone();
            let egui_ctx = self.egui_ctx.clone();

            wasm_bindgen_futures::spawn_local(async move {
                // Save PNG to asset directory
                let png_result = if let Some(ref dir) = asset_dir_handle {
                    crate::web_fs::write_to_directory(dir, &asset_filename, &png_bytes).await
                } else {
                    crate::web_fs::pick_and_save(
                        &asset_filename, "PNG Image", ".png", &png_bytes
                    ).await.map(|_| ())
                };
                match &png_result {
                    Ok(()) => log::info!("Godot panel: PNG saved ({} bytes)", png_bytes.len()),
                    Err(e) => {
                        if !e.contains("AbortError") && !e.contains("user aborted") {
                            queue.lock().unwrap().push(WebIoMessage::Error(
                                format!("Godot panel export (PNG) failed: {}", e)
                            ));
                        }
                    }
                }

                // Save .tscn
                let tscn_result = if let Some(ref h) = scene_handle {
                    crate::web_fs::write_to_handle(h, &tscn_bytes, &scene_filename).await
                } else {
                    crate::web_fs::pick_and_save(
                        &scene_filename, "Godot Scene", ".tscn", &tscn_bytes
                    ).await.map(|_| ())
                };
                match &tscn_result {
                    Ok(()) => log::info!("Godot panel: .tscn saved"),
                    Err(e) => {
                        if !e.contains("AbortError") && !e.contains("user aborted") {
                            queue.lock().unwrap().push(WebIoMessage::Error(
                                format!("Godot panel export (.tscn) failed: {}", e)
                            ));
                        }
                    }
                }

                // Save .gd script
                let gd_result = if let Some(ref h) = script_handle {
                    crate::web_fs::write_to_handle(h, &gd_bytes, &script_filename).await
                } else {
                    crate::web_fs::pick_and_save(
                        &script_filename, "GDScript", ".gd", &gd_bytes
                    ).await.map(|_| ())
                };
                match &gd_result {
                    Ok(()) => log::info!("Godot panel: .gd saved"),
                    Err(e) => {
                        if !e.contains("AbortError") && !e.contains("user aborted") {
                            queue.lock().unwrap().push(WebIoMessage::Error(
                                format!("Godot panel export (.gd) failed: {}", e)
                            ));
                        }
                    }
                }

                if let Some(ctx) = egui_ctx { ctx.request_repaint(); }
            });
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            let script_filename = doc.godot_panel.script_filename.clone();
            let gd_bytes = doc.godot_panel.script_editor_text.as_bytes();
            if let Err(e) = std::fs::write(&asset_filename, &png_bytes) {
                log::error!("Failed to write PNG: {}", e);
            }
            if let Err(e) = std::fs::write(&scene_filename, &tscn_bytes) {
                log::error!("Failed to write .tscn: {}", e);
            }
            if let Err(e) = std::fs::write(&script_filename, gd_bytes) {
                log::error!("Failed to write .gd: {}", e);
            }
        }
    }

    /// Execute Godot project template export (ZIP with project.godot + optional sandbox.tscn).
    fn execute_godot_project_template_export(&mut self) {
        if !self.auth.can_export() {
            return;
        }
        self.auth.record_export();

        let doc = match self.active_tab {
            TabSelection::Document(id) => self.documents.iter().find(|d| d.id == id),
            _ => None,
        };
        let doc = match doc {
            Some(d) => d,
            None => return,
        };

        let pt = &doc.godot_panel.project_template;

        // Resolve resolution
        let presets = yoyopix_io::GodotResolutionPreset::ALL;
        let resolution = presets.get(pt.resolution_preset)
            .copied()
            .unwrap_or(yoyopix_io::GodotResolutionPreset::NHD);

        let scales = yoyopix_io::GodotWindowScale::ALL;
        let window_scale = scales.get(pt.window_scale)
            .copied()
            .unwrap_or(yoyopix_io::GodotWindowScale::X3);

        let stretch_modes = yoyopix_io::GodotStretchMode::ALL;
        let stretch_mode = stretch_modes.get(pt.stretch_mode)
            .copied()
            .unwrap_or(yoyopix_io::GodotStretchMode::Viewport);

        let config = yoyopix_io::GodotProjectConfig {
            project_name: pt.project_name.clone(),
            resolution,
            custom_width: pt.custom_width.parse::<u32>().unwrap_or(320),
            custom_height: pt.custom_height.parse::<u32>().unwrap_or(180),
            window_scale,
            pixel_perfect: pt.pixel_perfect,
            integer_scaling: pt.integer_scaling,
            keep_aspect: pt.keep_aspect,
            stretch_mode,
            clear_color: pt.clear_color,
            generate_sandbox: pt.generate_sandbox,
            include_camera: pt.include_camera,
            include_floor: pt.include_floor,
            sprite_width: doc.sprite.width(),
            sprite_height: doc.sprite.height(),
        };

        match yoyopix_io::export_godot_project_zip(&config) {
            Ok(zip_bytes) => {
                let zip_filename = format!("{}_godot_project.zip", config.project_name);

                #[cfg(target_arch = "wasm32")]
                {
                    let queue = self.pending_io.clone();
                    let egui_ctx = self.egui_ctx.clone();

                    wasm_bindgen_futures::spawn_local(async move {
                        let result = crate::web_fs::pick_and_save(
                            &zip_filename, "ZIP Archive", ".zip", &zip_bytes
                        ).await.map(|_| ());
                        if let Err(e) = result {
                            if !e.contains("AbortError") && !e.contains("user aborted") {
                                queue.lock().unwrap().push(WebIoMessage::Error(
                                    format!("Project template export failed: {}", e)
                                ));
                            }
                        }
                        if let Some(ctx) = egui_ctx { ctx.request_repaint(); }
                    });
                }

                #[cfg(not(target_arch = "wasm32"))]
                {
                    if let Err(e) = std::fs::write(&zip_filename, &zip_bytes) {
                        log::error!("Failed to write project template ZIP: {}", e);
                    }
                }
            }
            Err(e) => {
                log::error!("Project template export failed: {}", e);
            }
        }
    }

    fn execute_godot_project_template_folder_export(&mut self) {
        if !self.auth.can_export() {
            return;
        }
        self.auth.record_export();

        let doc = match self.active_tab {
            TabSelection::Document(id) => self.documents.iter().find(|d| d.id == id),
            _ => None,
        };
        #[cfg(target_arch = "wasm32")]
        let doc = match doc {
            Some(d) => d,
            None => return,
        };
        #[cfg(not(target_arch = "wasm32"))]
        if doc.is_none() { return; }

        #[cfg(target_arch = "wasm32")]
        {
            let pt = &doc.godot_panel.project_template;
            let presets = yoyopix_io::GodotResolutionPreset::ALL;
            let resolution = presets.get(pt.resolution_preset)
                .copied()
                .unwrap_or(yoyopix_io::GodotResolutionPreset::NHD);

            let scales = yoyopix_io::GodotWindowScale::ALL;
            let window_scale = scales.get(pt.window_scale)
                .copied()
                .unwrap_or(yoyopix_io::GodotWindowScale::X3);

            let stretch_modes = yoyopix_io::GodotStretchMode::ALL;
            let stretch_mode = stretch_modes.get(pt.stretch_mode)
                .copied()
                .unwrap_or(yoyopix_io::GodotStretchMode::Viewport);

            let config = yoyopix_io::GodotProjectConfig {
                project_name: pt.project_name.clone(),
                resolution,
                custom_width: pt.custom_width.parse::<u32>().unwrap_or(320),
                custom_height: pt.custom_height.parse::<u32>().unwrap_or(180),
                window_scale,
                pixel_perfect: pt.pixel_perfect,
                integer_scaling: pt.integer_scaling,
                keep_aspect: pt.keep_aspect,
                stretch_mode,
                clear_color: pt.clear_color,
                generate_sandbox: pt.generate_sandbox,
                include_camera: pt.include_camera,
                include_floor: pt.include_floor,
                sprite_width: doc.sprite.width(),
                sprite_height: doc.sprite.height(),
            };
            let files = yoyopix_io::generate_project_files(&config);
            let directories: Vec<String> = yoyopix_io::PROJECT_DIRECTORIES
                .iter()
                .map(|d| d.trim_end_matches('/').to_string())
                .collect();
            let queue = self.pending_io.clone();
            let egui_ctx = self.egui_ctx.clone();

            wasm_bindgen_futures::spawn_local(async move {
                // Let user pick a directory
                let dir_handle = match crate::web_fs::pick_directory().await {
                    Ok((handle, _name)) => handle,
                    Err(e) => {
                        if !e.contains("AbortError") && !e.contains("user aborted") {
                            queue.lock().unwrap().push(WebIoMessage::Error(
                                format!("Failed to pick directory: {}", e)
                            ));
                        }
                        if let Some(ctx) = egui_ctx { ctx.request_repaint(); }
                        return;
                    }
                };

                // Create subdirectories
                for dir_name in &directories {
                    if let Err(e) = crate::web_fs::create_subdirectory(&dir_handle, dir_name).await {
                        queue.lock().unwrap().push(WebIoMessage::Error(
                            format!("Failed to create {}/: {}", dir_name, e)
                        ));
                        if let Some(ctx) = egui_ctx { ctx.request_repaint(); }
                        return;
                    }
                }

                // Write files
                for (path, data) in &files {
                    if let Err(e) = crate::web_fs::write_to_directory_path(&dir_handle, path, data).await {
                        queue.lock().unwrap().push(WebIoMessage::Error(
                            format!("Failed to write {}: {}", path, e)
                        ));
                        if let Some(ctx) = egui_ctx { ctx.request_repaint(); }
                        return;
                    }
                }

                if let Some(ctx) = egui_ctx { ctx.request_repaint(); }
            });
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            log::warn!("Folder export is only supported in the browser (WASM).");
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn show_cloud_dialog(&mut self, ctx: &egui::Context) {
        if !self.cloud_dialog.open { return; }

        let mut do_close = false;
        let mut do_open: Option<(String, String)> = None;  // (path, filename)
        let mut do_save: Option<String> = None;             // filename
        let mut do_navigate_into: Option<usize> = None;     // index into files
        let mut navigate_to_root = false;
        let mut navigate_to_crumb: Option<usize> = None;
        let mut do_create_folder: Option<String> = None;
        let mut do_rename: Option<(usize, String)> = None;  // (index, new_name)
        let mut do_delete: Option<usize> = None;

        let title = match self.cloud_dialog.mode {
            crate::cloud_storage::CloudDialogMode::Open => {
                format!("Open from {}", self.cloud_dialog.provider.label())
            }
            crate::cloud_storage::CloudDialogMode::Save => {
                format!("Save to {}", self.cloud_dialog.provider.label())
            }
        };

        egui::Window::new(title)
            .collapsible(false)
            .resizable(true)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .default_width(450.0)
            .show(ctx, |ui| {
                ui.set_min_width(400.0);
                ui.set_min_height(250.0);

                // Loading state
                if self.cloud_dialog.loading {
                    ui.vertical_centered(|ui| {
                        ui.add_space(40.0);
                        ui.spinner();
                        ui.label("Connecting...");
                        ui.add_space(40.0);
                    });
                    return;
                }

                // Error state
                if let Some(err) = &self.cloud_dialog.error {
                    ui.colored_label(egui::Color32::RED, err);
                    ui.add_space(8.0);
                    if ui.button("Close").clicked() {
                        do_close = true;
                    }
                    return;
                }

                // ── Breadcrumb bar ──
                ui.horizontal(|ui| {
                    if ui.small_button("Root").clicked() {
                        navigate_to_root = true;
                    }
                    for (i, crumb) in self.cloud_dialog.breadcrumb.iter().enumerate() {
                        ui.label(">");
                        if ui.small_button(&crumb.name).clicked() {
                            navigate_to_crumb = Some(i);
                        }
                    }
                });

                // ── Toolbar: New Folder ──
                ui.horizontal(|ui| {
                    if ui.small_button("+ New Folder").clicked() {
                        self.cloud_dialog.creating_folder = true;
                        self.cloud_dialog.new_folder_name.clear();
                    }
                });

                // ── Inline new-folder input ──
                if self.cloud_dialog.creating_folder {
                    ui.horizontal(|ui| {
                        ui.label("New folder:");
                        let resp = ui.text_edit_singleline(&mut self.cloud_dialog.new_folder_name);
                        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            let name = self.cloud_dialog.new_folder_name.trim().to_string();
                            if !name.is_empty() {
                                do_create_folder = Some(name);
                            }
                        }
                        if ui.small_button("Create").clicked() {
                            let name = self.cloud_dialog.new_folder_name.trim().to_string();
                            if !name.is_empty() {
                                do_create_folder = Some(name);
                            }
                        }
                        if ui.small_button("Cancel").clicked() {
                            self.cloud_dialog.creating_folder = false;
                        }
                    });
                    // Request focus on first frame
                    if self.cloud_dialog.new_folder_name.is_empty() {
                        // Focus will happen naturally since it's a new text field
                    }
                }

                // ── Save mode: filename input ──
                if self.cloud_dialog.mode == crate::cloud_storage::CloudDialogMode::Save {
                    ui.horizontal(|ui| {
                        ui.label("Filename:");
                        ui.text_edit_singleline(&mut self.cloud_dialog.save_filename);
                    });
                    ui.add_space(4.0);
                }

                // ── File/folder list ──
                let folder_count = self.cloud_dialog.files.iter().filter(|f| f.is_folder).count();
                let file_count = self.cloud_dialog.files.len() - folder_count;
                if folder_count > 0 && file_count > 0 {
                    ui.label(format!("{} folders, {} files", folder_count, file_count));
                } else if folder_count > 0 {
                    ui.label(format!("{} folders", folder_count));
                } else {
                    ui.label(format!("{} files", file_count));
                }
                ui.separator();

                egui::ScrollArea::vertical()
                    .max_height(280.0)
                    .show(ui, |ui| {
                        for (i, file) in self.cloud_dialog.files.iter().enumerate() {
                            let selected = self.cloud_dialog.selected_index == Some(i);
                            let label = if file.is_folder {
                                format!("\u{1F4C1} {}", file.name)
                            } else {
                                format!("    {}  ({})", file.name, format_file_size(file.size_bytes))
                            };

                            let resp = ui.selectable_label(selected, &label);

                            // Single click: select
                            if resp.clicked() {
                                self.cloud_dialog.selected_index = Some(i);
                                if self.cloud_dialog.mode == crate::cloud_storage::CloudDialogMode::Save && !file.is_folder {
                                    self.cloud_dialog.save_filename = file.name.clone();
                                }
                            }

                            // Double click: navigate into folder or open file
                            if resp.double_clicked() {
                                if file.is_folder {
                                    do_navigate_into = Some(i);
                                } else if self.cloud_dialog.mode == crate::cloud_storage::CloudDialogMode::Open {
                                    do_open = Some((file.path.clone(), file.name.clone()));
                                }
                            }

                            // Right-click context menu
                            resp.context_menu(|ui| {
                                if file.is_folder {
                                    if ui.button("Open Folder").clicked() {
                                        do_navigate_into = Some(i);
                                    }
                                }
                                if ui.button("Rename").clicked() {
                                    self.cloud_dialog.renaming_index = Some(i);
                                    self.cloud_dialog.rename_text = file.name.clone();
                                }
                                if ui.button("Delete").clicked() {
                                    self.cloud_dialog.confirm_delete_index = Some(i);
                                }
                            });
                        }
                        if self.cloud_dialog.files.is_empty() {
                            ui.label("Empty folder.");
                        }
                    });

                // ── Rename bar ──
                if let Some(idx) = self.cloud_dialog.renaming_index {
                    if idx < self.cloud_dialog.files.len() {
                        let entry_name = self.cloud_dialog.files[idx].name.clone();
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.label(format!("Rename '{}':", entry_name));
                            let resp = ui.text_edit_singleline(&mut self.cloud_dialog.rename_text);
                            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                let new_name = self.cloud_dialog.rename_text.trim().to_string();
                                if !new_name.is_empty() && new_name != entry_name {
                                    do_rename = Some((idx, new_name));
                                }
                            }
                            if ui.small_button("OK").clicked() {
                                let new_name = self.cloud_dialog.rename_text.trim().to_string();
                                if !new_name.is_empty() && new_name != entry_name {
                                    do_rename = Some((idx, new_name));
                                }
                            }
                            if ui.small_button("Cancel").clicked() {
                                self.cloud_dialog.renaming_index = None;
                            }
                        });
                    }
                }

                // ── Delete confirmation ──
                if let Some(idx) = self.cloud_dialog.confirm_delete_index {
                    if idx < self.cloud_dialog.files.len() {
                        let entry = &self.cloud_dialog.files[idx];
                        let kind = if entry.is_folder { "folder" } else { "file" };
                        ui.separator();
                        ui.colored_label(
                            egui::Color32::from_rgb(255, 200, 50),
                            format!("Delete {} '{}'?", kind, entry.name),
                        );
                        ui.horizontal(|ui| {
                            if ui.button("Yes, Delete").clicked() {
                                do_delete = Some(idx);
                            }
                            if ui.button("Cancel").clicked() {
                                self.cloud_dialog.confirm_delete_index = None;
                            }
                        });
                    }
                }

                ui.separator();

                // ── Action buttons ──
                ui.horizontal(|ui| {
                    match self.cloud_dialog.mode {
                        crate::cloud_storage::CloudDialogMode::Open => {
                            let has_selection = self.cloud_dialog.selected_index
                                .map(|i| i < self.cloud_dialog.files.len() && !self.cloud_dialog.files[i].is_folder)
                                .unwrap_or(false);
                            if ui.add_enabled(has_selection, egui::Button::new("Open")).clicked() {
                                if let Some(idx) = self.cloud_dialog.selected_index {
                                    let file = &self.cloud_dialog.files[idx];
                                    do_open = Some((file.path.clone(), file.name.clone()));
                                }
                            }
                        }
                        crate::cloud_storage::CloudDialogMode::Save => {
                            let can_save = !self.cloud_dialog.save_filename.trim().is_empty();
                            if ui.add_enabled(can_save, egui::Button::new("Save")).clicked() {
                                do_save = Some(self.cloud_dialog.save_filename.trim().to_string());
                            }
                        }
                    }
                    if ui.button("Cancel").clicked() {
                        do_close = true;
                    }
                });
            });

        // ── Process deferred actions ──

        if do_close {
            self.cloud_dialog.open = false;
        }

        // Navigate to root
        if navigate_to_root {
            self.cloud_dialog.breadcrumb.clear();
            self.cloud_dialog.selected_index = None;
            self.cloud_dialog.loading = true;
            self.cloud_dialog.renaming_index = None;
            self.cloud_dialog.confirm_delete_index = None;
            let provider = self.cloud_dialog.provider;
            crate::cloud_storage::cloud_list_files(
                provider,
                String::new(),
                self.pending_io.clone(),
                Some(ctx.clone()),
            );
        }

        // Navigate to breadcrumb
        if let Some(crumb_idx) = navigate_to_crumb {
            self.cloud_dialog.breadcrumb.truncate(crumb_idx + 1);
            self.cloud_dialog.selected_index = None;
            self.cloud_dialog.loading = true;
            self.cloud_dialog.renaming_index = None;
            self.cloud_dialog.confirm_delete_index = None;
            let folder = self.cloud_dialog.current_folder_path().to_string();
            let provider = self.cloud_dialog.provider;
            crate::cloud_storage::cloud_list_files(
                provider,
                folder,
                self.pending_io.clone(),
                Some(ctx.clone()),
            );
        }

        // Navigate into folder
        if let Some(idx) = do_navigate_into {
            if idx < self.cloud_dialog.files.len() {
                let entry = &self.cloud_dialog.files[idx];
                self.cloud_dialog.breadcrumb.push(crate::cloud_storage::BreadcrumbEntry {
                    name: entry.name.clone(),
                    path: entry.path.clone(),
                });
                self.cloud_dialog.selected_index = None;
                self.cloud_dialog.loading = true;
                self.cloud_dialog.renaming_index = None;
                self.cloud_dialog.confirm_delete_index = None;
                let folder = self.cloud_dialog.current_folder_path().to_string();
                let provider = self.cloud_dialog.provider;
                crate::cloud_storage::cloud_list_files(
                    provider,
                    folder,
                    self.pending_io.clone(),
                    Some(ctx.clone()),
                );
            }
        }

        // Create folder
        if let Some(name) = do_create_folder {
            let provider = self.cloud_dialog.provider;
            let parent = self.cloud_dialog.current_folder_path().to_string();
            self.cloud_dialog.loading = true;
            crate::cloud_storage::cloud_create_folder(
                provider,
                parent,
                name,
                self.pending_io.clone(),
                Some(ctx.clone()),
            );
        }

        // Rename
        if let Some((idx, new_name)) = do_rename {
            if idx < self.cloud_dialog.files.len() {
                let provider = self.cloud_dialog.provider;
                let entry = &self.cloud_dialog.files[idx];
                let path = entry.path.clone();
                self.cloud_dialog.loading = true;
                // For Dropbox: new_name needs to be the new full path
                let rename_arg = match provider {
                    crate::cloud_storage::CloudProvider::Dropbox => {
                        // Replace last segment in path
                        if let Some(parent) = path.rsplit_once('/') {
                            format!("{}/{}", parent.0, new_name)
                        } else {
                            format!("/{}", new_name)
                        }
                    }
                    crate::cloud_storage::CloudProvider::GoogleDrive => {
                        // For GDrive, just pass the new name
                        new_name
                    }
                };
                crate::cloud_storage::cloud_rename_entry(
                    provider,
                    path,
                    rename_arg,
                    self.pending_io.clone(),
                    Some(ctx.clone()),
                );
            }
        }

        // Delete
        if let Some(idx) = do_delete {
            if idx < self.cloud_dialog.files.len() {
                let provider = self.cloud_dialog.provider;
                let path = self.cloud_dialog.files[idx].path.clone();
                self.cloud_dialog.loading = true;
                crate::cloud_storage::cloud_delete_entry(
                    provider,
                    path,
                    self.pending_io.clone(),
                    Some(ctx.clone()),
                );
            }
        }

        // Open file
        if let Some((path, filename)) = do_open {
            let provider = self.cloud_dialog.provider;
            self.cloud_dialog.loading = true;
            self.cloud_do_open(provider, path, filename, ctx);
        }

        // Save file
        if let Some(filename) = do_save {
            let provider = self.cloud_dialog.provider;
            self.cloud_dialog.loading = true;
            self.cloud_do_save(provider, filename, ctx);
        }
    }

    fn show_preferences_and_shortcuts_dialogs(&mut self, ctx: &egui::Context) {
        // Handle deferred theme import (file input triggered previous frame)
        crate::panels::preferences_dialog::handle_theme_import(ctx, &mut self.preferences_dialog);

        // Preferences dialog (two-panel)
        if crate::panels::preferences_dialog::show_preferences_dialog(
            ctx, &mut self.preferences_dialog, &mut self.preferences,
        ) {
            self.apply_preferences();
            crate::web_storage::save_preferences(&self.preferences.to_storage_string());
        }

        // Keyboard Shortcuts placeholder dialog
        if self.keyboard_shortcuts_dialog.open {
            let mut do_close = false;
            egui::Window::new("Keyboard Shortcuts")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label("Keyboard shortcut customization coming soon.");
                    ui.add_space(8.0);
                    if ui.button("Close").clicked() {
                        do_close = true;
                    }
                });
            if do_close {
                self.keyboard_shortcuts_dialog.open = false;
            }
        }
    }

    /// Apply preference changes to live state.
    fn apply_preferences(&mut self) {
        let limit = self.preferences.undo_memory_limit_bytes();
        for doc in &mut self.documents {
            doc.undo_memory_limit = limit;
            doc.needs_recomposite = true;
        }
    }

    /// Returns whether a document is active (for enabling/disabling menu items).
    fn has_active_doc(&self) -> bool {
        matches!(self.active_tab, TabSelection::Document(_)) && self.active_doc().is_some()
    }

    fn show_crt_effect_window(&mut self, ctx: &egui::Context) {
        if !self.show_crt_window { return; }

        let doc_idx = match self.active_tab {
            TabSelection::Document(id) => self.documents.iter().position(|d| d.id == id),
            _ => None,
        };
        let doc_idx = match doc_idx {
            Some(i) => i,
            None => { self.show_crt_window = false; return; }
        };

        let mut open = self.show_crt_window;
        egui::Window::new("CRT Effect")
            .open(&mut open)
            .resizable(false)
            .default_width(280.0)
            .show(ctx, |ui| {
                let doc = &mut self.documents[doc_idx];
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut doc.crt_enabled, "Enable CRT (F5)").changed() {
                        doc.needs_recomposite = true;
                    }
                    if ui.button("Shader Editor (F6)").clicked() {
                        self.shader_editor.open = true;
                    }
                });
                if doc.crt_enabled {
                    if self.shader_editor.has_dynamic_sliders() {
                        // Dynamic sliders from @slider annotations
                        if let Some(ref params) = self.shader_editor.parsed_params {
                            for slider_def in &params.sliders {
                                let key = slider_def.field_name.clone();
                                let val = self.shader_editor.slider_values
                                    .entry(key.clone())
                                    .or_insert(slider_def.default);
                                ui.push_id(&key, |ui| {
                                    ui.add(egui::Slider::new(val, slider_def.min..=slider_def.max)
                                        .text(&slider_def.label));
                                });
                            }
                        }
                    } else {
                        // Default hardcoded sliders (backward compat)
                        ui.add(egui::Slider::new(&mut doc.crt_params.curvature, 0.0..=1.0).text("Curvature"));
                        ui.add(egui::Slider::new(&mut doc.crt_params.vignette, 0.0..=1.0).text("Vignette"));
                        ui.add(egui::Slider::new(&mut doc.crt_params.ghosting, 0.0..=1.0).text("Ghosting"));
                        ui.add(egui::Slider::new(&mut doc.crt_params.acc_modulate, 0.0..=1.0).text("Persistence"));
                        ui.add(egui::Slider::new(&mut doc.crt_params.blur_x, 0.0..=4.0).text("Blur X"));
                        ui.add(egui::Slider::new(&mut doc.crt_params.blur_y, 0.0..=4.0).text("Blur Y"));
                        ui.add(egui::Slider::new(&mut doc.crt_params.scanroll, 0.0..=1.0).text("Scanroll"));
                        ui.add(egui::Slider::new(&mut doc.crt_params.wiggle, 0.0..=1.0).text("Interference"));
                        ui.separator();
                        ui.label("Curves");
                        ui.add(egui::Slider::new(&mut doc.crt_params.gamma, 0.3..=3.0).text("Gamma").logarithmic(true));
                        ui.add(egui::Slider::new(&mut doc.crt_params.contrast, 0.5..=2.0).text("Contrast"));
                        ui.separator();
                        ui.label("RGB Balance");
                        ui.add(egui::Slider::new(&mut doc.crt_params.r_gain, 0.0..=2.0).text("Red"));
                        ui.add(egui::Slider::new(&mut doc.crt_params.g_gain, 0.0..=2.0).text("Green"));
                        ui.add(egui::Slider::new(&mut doc.crt_params.b_gain, 0.0..=2.0).text("Blue"));
                    }
                }
            });
        self.show_crt_window = open;
    }

    fn show_preview_window(&mut self, ctx: &egui::Context) {
        if !self.preview_window.open { return; }

        let doc_idx = match self.active_tab {
            TabSelection::Document(id) => self.documents.iter().position(|d| d.id == id),
            _ => None,
        };
        let doc_idx = match doc_idx {
            Some(i) => i,
            None => { self.preview_window.open = false; return; }
        };

        // --- Tick independent preview playback ---
        let num_frames = self.documents[doc_idx].sprite.num_frames();
        if self.preview_window.playing && num_frames > 1 {
            let now = ctx.input(|i| i.time);
            let frame = self.preview_window.preview_frame.min(num_frames - 1);
            let duration_ms = self.documents[doc_idx].sprite.frame_data(frame)
                .map(|fd| fd.duration_ms)
                .unwrap_or(100);
            let duration_secs = duration_ms as f64 / 1000.0;

            let should_advance = if let Some(last) = self.preview_window.last_frame_time {
                now - last >= duration_secs
            } else {
                true
            };

            if should_advance {
                self.preview_window.last_frame_time = Some(now);
                self.preview_window.preview_frame = if frame + 1 >= num_frames { 0 } else { frame + 1 };
                self.preview_window.needs_update = true;
            }
            ctx.request_repaint();
        } else if !self.preview_window.playing {
            // When not playing independently, mirror the document's active frame
            let doc_frame = self.documents[doc_idx].active_frame();
            if self.preview_window.preview_frame != doc_frame {
                self.preview_window.preview_frame = doc_frame;
                self.preview_window.needs_update = true;
            }
        }

        // --- Always re-composite every frame for real-time preview ---
        // Pixel art sprites are small so this is cheap. This ensures the
        // preview stays in sync with in-progress strokes, tool loops, etc.
        let frame = self.preview_window.preview_frame.min(num_frames.saturating_sub(1));
        {
            let sprite = &self.documents[doc_idx].sprite;
            let img = if self.preview_window.hide_other_layers {
                if let Some(layer_id) = sprite.active_layer_id() {
                    yoyopix_render::composite_frame_layers(sprite, frame, &[layer_id])
                } else {
                    yoyopix_render::composite_frame_for_export(sprite, frame)
                }
            } else {
                yoyopix_render::composite_frame_for_export(sprite, frame)
            };

            let w = img.width() as usize;
            let h = img.height() as usize;
            let pixels: Vec<egui::Color32> = img.data().chunks_exact(4)
                .map(|c| egui::Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]))
                .collect();
            let color_image = egui::ColorImage { size: [w, h], source_size: egui::vec2(w as f32, h as f32), pixels };

            let texture_options = egui::TextureOptions {
                magnification: egui::TextureFilter::Nearest,
                minification: egui::TextureFilter::Nearest,
                ..Default::default()
            };

            match &mut self.preview_window.texture {
                Some(handle) => handle.set(color_image, texture_options),
                None => {
                    self.preview_window.texture = Some(ctx.load_texture(
                        "preview_window",
                        color_image,
                        texture_options,
                    ));
                }
            }
        }

        // --- Draw the window ---
        let mut open = self.preview_window.open;
        let sprite_w = self.documents[doc_idx].sprite.width() as f32;
        let sprite_h = self.documents[doc_idx].sprite.height() as f32;
        let checker_cells = self.preferences.checker_size as f32;
        let checker_light = egui::Color32::from_gray(self.preferences.checker_light);
        let checker_dark = egui::Color32::from_gray(self.preferences.checker_dark);

        egui::Window::new("Preview")
            .open(&mut open)
            .resizable(true)
            .default_size([
                (sprite_w * 2.0).max(200.0).min(400.0),
                (sprite_h * 2.0).max(200.0).min(400.0) + 28.0,
            ])
            .show(ctx, |ui| {
                // --- Toolbar ---
                ui.horizontal(|ui| {
                    let play_label = if self.preview_window.playing { "\u{23F8}" } else { "\u{25B6}" };
                    if ui.button(play_label).on_hover_text(if self.preview_window.playing { "Pause" } else { "Play animation" }).clicked() {
                        self.preview_window.playing = !self.preview_window.playing;
                        if self.preview_window.playing {
                            self.preview_window.last_frame_time = None;
                        }
                    }
                    if ui.button("\u{2316}").on_hover_text("Center & reset zoom").clicked() {
                        self.preview_window.pan_x = 0.0;
                        self.preview_window.pan_y = 0.0;
                        self.preview_window.zoom = 1.0;
                        self.preview_window.fit_to_window = true;
                    }
                    ui.separator();
                    let frame_display = self.preview_window.preview_frame + 1;
                    ui.label(egui::RichText::new(format!("Frame {}/{}", frame_display, num_frames)).small());
                    if self.preview_window.hide_other_layers {
                        ui.separator();
                        ui.label(egui::RichText::new("Solo").small().color(egui::Color32::from_rgb(255, 180, 80)));
                    }
                });
                ui.separator();

                // --- Preview image area ---
                if let Some(handle) = &self.preview_window.texture {
                    let available = ui.available_size();

                    // Allocate the full available area for the preview viewport
                    let (viewport_rect, response) = ui.allocate_exact_size(
                        available,
                        egui::Sense::click_and_drag(),
                    );

                    // --- Scroll wheel zoom ---
                    let scroll_delta = ui.input(|i| i.smooth_scroll_delta.y);
                    if scroll_delta != 0.0 && response.hovered() {
                        // When leaving fit mode, seed zoom from the current fit scale
                        if self.preview_window.fit_to_window {
                            let fit_scale = (available.x / sprite_w).min(available.y / sprite_h).max(1.0);
                            self.preview_window.zoom = fit_scale;
                            self.preview_window.fit_to_window = false;
                        }
                        let zoom_factor = 1.003_f32.powf(scroll_delta);
                        self.preview_window.zoom = (self.preview_window.zoom * zoom_factor).clamp(0.1, 64.0);
                    }

                    // --- Middle mouse pan ---
                    let middle_pressed = ui.input(|i| i.pointer.middle_down());
                    if middle_pressed && response.hovered() {
                        if self.preview_window.fit_to_window {
                            let fit_scale = (available.x / sprite_w).min(available.y / sprite_h).max(1.0);
                            self.preview_window.zoom = fit_scale;
                            self.preview_window.fit_to_window = false;
                        }
                        if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                            if let Some(last) = self.preview_window.last_pan_pos {
                                self.preview_window.pan_x += pos.x - last.x;
                                self.preview_window.pan_y += pos.y - last.y;
                            }
                            self.preview_window.last_pan_pos = Some(pos);
                        }
                    } else {
                        self.preview_window.last_pan_pos = None;
                    }

                    // --- Compute display size and position ---
                    let (display_w, display_h) = if self.preview_window.fit_to_window {
                        let scale = (available.x / sprite_w).min(available.y / sprite_h).max(1.0);
                        (sprite_w * scale, sprite_h * scale)
                    } else {
                        let z = self.preview_window.zoom;
                        (sprite_w * z, sprite_h * z)
                    };

                    let center = viewport_rect.center();
                    let img_rect = egui::Rect::from_center_size(
                        egui::pos2(
                            center.x + self.preview_window.pan_x,
                            center.y + self.preview_window.pan_y,
                        ),
                        egui::vec2(display_w, display_h),
                    );

                    // Clip drawing to the viewport
                    let painter = ui.painter_at(viewport_rect);

                    // --- Draw checkerboard background (matching canvas settings) ---
                    let pixel_scale = display_w / sprite_w;
                    let checker_screen = (checker_cells * pixel_scale).max(2.0);
                    let visible = img_rect.intersect(viewport_rect);
                    if visible.width() > 0.0 && visible.height() > 0.0 {
                        // Only draw checker cells that are visible
                        let start_col = ((visible.min.x - img_rect.min.x) / checker_screen).floor() as i32;
                        let end_col = ((visible.max.x - img_rect.min.x) / checker_screen).ceil() as i32;
                        let start_row = ((visible.min.y - img_rect.min.y) / checker_screen).floor() as i32;
                        let end_row = ((visible.max.y - img_rect.min.y) / checker_screen).ceil() as i32;

                        for row in start_row..end_row {
                            for col in start_col..end_col {
                                let color = if (row + col) % 2 == 0 { checker_light } else { checker_dark };
                                let cell_rect = egui::Rect::from_min_size(
                                    img_rect.min + egui::vec2(col as f32 * checker_screen, row as f32 * checker_screen),
                                    egui::vec2(checker_screen, checker_screen),
                                ).intersect(img_rect).intersect(viewport_rect);
                                painter.rect_filled(cell_rect, 0.0, color);
                            }
                        }
                    }

                    // --- Draw the sprite image on top ---
                    let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                    painter.image(handle.id(), img_rect, uv, egui::Color32::WHITE);

                    // --- Brush preview overlay (projected from canvas cursor) ---
                    if self.preview_window.brush_preview {
                        if let Some((cx, cy)) = self.documents[doc_idx].canvas_view.last_canvas_cursor {
                            let pixel_scale = display_w / sprite_w;
                            let bs = self.brush_size.max(1) as f32;
                            let brush_screen = bs * pixel_scale;
                            // Canvas pixel (cx, cy) → preview screen position
                            let screen_x = img_rect.min.x + (cx as f32 + 0.5) * pixel_scale;
                            let screen_y = img_rect.min.y + (cy as f32 + 0.5) * pixel_scale;
                            let center = egui::pos2(screen_x, screen_y);

                            let stroke = egui::Stroke::new(1.0, egui::Color32::from_gray(200));
                            match self.brush_shape {
                                BrushShape::Circle => {
                                    painter.circle_stroke(center, (brush_screen / 2.0).max(0.5), stroke);
                                }
                                BrushShape::Square | BrushShape::Custom => {
                                    let brush_rect = egui::Rect::from_center_size(
                                        center,
                                        egui::vec2(brush_screen.max(1.0), brush_screen.max(1.0)),
                                    );
                                    painter.rect_stroke(brush_rect, 0.0, stroke, egui::StrokeKind::Outside);
                                }
                            }
                        }
                    }
                }
            });
        self.preview_window.open = open;
    }

    fn open_pixelate_dialog(&mut self) {
        let doc = match self.active_doc() {
            Some(d) => d,
            None => return,
        };
        // Clone the entire sprite as a backup for cancel/re-apply
        let sprite_backup = doc.sprite.clone();

        self.pixelate_state = Some(
            crate::panels::pixelate_dialog::PixelateState::new(sprite_backup),
        );
        self.show_pixelate_window = true;
    }

    fn show_pixelate_window(&mut self, ctx: &egui::Context) {
        if !self.show_pixelate_window {
            return;
        }
        if self.pixelate_state.is_none() {
            self.show_pixelate_window = false;
            return;
        }

        // Re-apply pixelate from backup if params changed
        let needs_update = self.pixelate_state.as_ref().unwrap().params_dirty;
        if needs_update {
            self.apply_pixelate_preview();
        }

        let state = self.pixelate_state.as_mut().unwrap();
        let result = crate::panels::pixelate_dialog::show_pixelate_dialog(ctx, state);

        match result {
            crate::panels::pixelate_dialog::PixelateDialogResult::Open => {}
            crate::panels::pixelate_dialog::PixelateDialogResult::Applied => {
                self.apply_pixelate();
            }
            crate::panels::pixelate_dialog::PixelateDialogResult::Cancelled => {
                self.cancel_pixelate();
            }
        }
    }

    /// Re-process the sprite from backup: restore → scale+dither all layers.
    fn apply_pixelate_preview(&mut self) {
        let state = match self.pixelate_state.as_mut() {
            Some(s) => s,
            None => return,
        };
        state.params_dirty = false;

        let palette = state.build_palette();
        let weights = state.build_weights();
        let pattern = state.pattern;
        let cell_size = state.cell_size;
        let new_w = state.output_width();
        let new_h = state.output_height();

        // Deep-clone from backup so mutating images doesn't corrupt the backup
        let mut new_sprite = deep_clone_sprite(&state.backup_sprite);

        // For each image layer, for each cel: run pixelate (box-filter downscale + dither)
        let image_layer_ids: Vec<yoyopix_core::types::LayerId> =
            new_sprite.layer_order().into_iter().filter(|id| {
                matches!(new_sprite.get_layer(*id), Some(yoyopix_core::Layer::Image(_)))
            }).collect();

        let scale_x = new_w as f32 / new_sprite.width() as f32;
        let scale_y = new_h as f32 / new_sprite.height() as f32;

        for lid in image_layer_ids {
            if let Some(yoyopix_core::Layer::Image(img_layer)) = new_sprite.get_layer_mut(lid) {
                for (_, cel) in img_layer.cels.iter_mut() {
                    let old_img = cel.image.read().unwrap();
                    if old_img.color_mode() == yoyopix_core::ColorMode::Rgba {
                        let result = yoyopix_algo::pixelate::pixelate(
                            &yoyopix_algo::pixelate::PixelateParams {
                                width: old_img.width(),
                                height: old_img.height(),
                                rgba_data: old_img.data(),
                                palette: &palette,
                                weights: &weights,
                                pattern,
                                cell_size,
                            },
                        );
                        drop(old_img);
                        *cel.image.write().unwrap() =
                            yoyopix_core::Image::from_rgba_data(result.width, result.height, result.data);
                    } else {
                        // Non-RGBA: just scale with nearest neighbor
                        let new_img = old_img.scale_nearest(new_w, new_h);
                        drop(old_img);
                        *cel.image.write().unwrap() = new_img;
                    }
                    // Scale cel position proportionally
                    cel.position.x = (cel.position.x as f32 * scale_x).round() as i32;
                    cel.position.y = (cel.position.y as f32 * scale_y).round() as i32;
                }
            }
        }

        // Update sprite dimensions — access private fields via the scale method on a temp
        // Since we can't set width/height directly, we need to use a trick:
        // Set dimensions by calling scale with the target size on an already-processed sprite.
        // But scale() would re-scale the already-scaled images. Instead, we'll use the
        // fact that we've already scaled all images, and just need to update the dimensions.
        // We can do this by temporarily using an unsafe approach... or better, just accept
        // that we need a set_dimensions method. Let's use the public scale() but on a
        // sprite where images are already at the right size — scale_nearest to same size is a no-op.
        // Actually, sprite.scale() will try to scale images that are already small — that's wrong.
        // We need a way to just set the sprite dimensions.
        // The cleanest approach: set the sprite on the document, then use do_scale which
        // handles dimensions. But do_scale calls sprite.scale() internally...
        //
        // Solution: We already have the processed images at the right size. We just need
        // to swap the entire sprite onto the document. The sprite's width/height are still
        // the original size. We can't change them without a public setter.
        // Let's add a set_dimensions method to Sprite, or use scale() on a sprite with
        // already-correct images (which will be a no-op for the pixel data but update dims).
        //
        // Actually — the simplest approach: call new_sprite.scale(new_w, new_h) which will
        // try to scale our already-small images from (new_w, new_h) to (new_w, new_h) — a no-op
        // for the images since src and dst are same size. It WILL update sprite.width/height.
        // Wait, no — the sprite still thinks it's orig_width x orig_height, so scale_nearest
        // will try to scale our new_w images to new_w... but scale_nearest works on the image's
        // actual dimensions, not the sprite dimensions. So it would scale our already-correct
        // images based on the image's own width/height, which ARE new_w x new_h already.
        // scale_nearest(new_w, new_h) on a new_w x new_h image → identity. Then sprite dims update.
        // This should work!
        new_sprite.scale(new_w, new_h);

        // Swap the processed sprite into the document, preserving playback frame
        if let Some(doc) = self.active_doc_mut() {
            let current_frame = doc.sprite.active_frame();
            doc.sprite = new_sprite;
            doc.sprite.set_active_frame(current_frame);
            doc.needs_recomposite = true;
            doc.canvas_texture = None;
            doc.selection = None;
        }
    }

    fn apply_pixelate(&mut self) {
        // The sprite is already in its final state from apply_pixelate_preview.
        // Push undo entry with original sprite so the user can undo.
        let state = match self.pixelate_state.take() {
            Some(s) => s,
            None => return,
        };
        self.show_pixelate_window = false;

        if let Some(doc) = self.active_doc_mut() {
            doc.push_undo(crate::document::UndoEntry::SpriteReplace {
                old_sprite: state.backup_sprite,
                new_sprite: doc.sprite.clone(),
                label: "Pixelate",
            });
            doc.needs_recomposite = true;
            doc.canvas_texture = None;
            doc.selection = None;
            doc.dirty = true;
        }
    }

    fn cancel_pixelate(&mut self) {
        let state = match self.pixelate_state.take() {
            Some(s) => s,
            None => return,
        };
        self.show_pixelate_window = false;

        // Restore the original sprite from backup
        if let Some(doc) = self.active_doc_mut() {
            let current_frame = doc.sprite.active_frame();
            doc.sprite = state.backup_sprite;
            doc.sprite.set_active_frame(current_frame);
            doc.needs_recomposite = true;
            doc.canvas_texture = None;
        }
    }

    fn show_new_sprite_dialog(&mut self, ctx: &egui::Context) {
        if !self.new_sprite_dialog.open { return; }

        let mut close_dialog = false;
        let mut create = false;

        egui::Window::new("New Sprite")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                // Size
                ui.label(egui::RichText::new("Size").strong());
                ui.horizontal(|ui| {
                    ui.label("Width:");
                    ui.add(egui::DragValue::new(&mut self.new_sprite_dialog.width).range(1..=4096));
                    ui.label("Height:");
                    ui.add(egui::DragValue::new(&mut self.new_sprite_dialog.height).range(1..=4096));
                });

                // Preset sizes
                ui.horizontal(|ui| {
                    if ui.small_button("16x16").clicked() {
                        self.new_sprite_dialog.width = 16;
                        self.new_sprite_dialog.height = 16;
                    }
                    if ui.small_button("32x32").clicked() {
                        self.new_sprite_dialog.width = 32;
                        self.new_sprite_dialog.height = 32;
                    }
                    if ui.small_button("64x64").clicked() {
                        self.new_sprite_dialog.width = 64;
                        self.new_sprite_dialog.height = 64;
                    }
                    if ui.small_button("128x128").clicked() {
                        self.new_sprite_dialog.width = 128;
                        self.new_sprite_dialog.height = 128;
                    }
                    if ui.small_button("256x256").clicked() {
                        self.new_sprite_dialog.width = 256;
                        self.new_sprite_dialog.height = 256;
                    }
                });

                ui.separator();

                // Color Mode
                ui.label(egui::RichText::new("Color Mode").strong());
                ui.horizontal(|ui| {
                    icon_selectable_value(ui, &mut self.icon_cache, ctx, &mut self.new_sprite_dialog.color_mode, ColorMode::Rgba, IconId::ColorModeRgba, "RGBA", 16.0);
                    icon_selectable_value(ui, &mut self.icon_cache, ctx, &mut self.new_sprite_dialog.color_mode, ColorMode::Grayscale, IconId::ColorModeGrayscale, "Grayscale", 16.0);
                    icon_selectable_value(ui, &mut self.icon_cache, ctx, &mut self.new_sprite_dialog.color_mode, ColorMode::Indexed, IconId::ColorModeIndexed, "Indexed", 16.0);
                });

                ui.separator();

                // Background
                ui.label(egui::RichText::new("Background").strong());
                ui.horizontal(|ui| {
                    icon_selectable_value(ui, &mut self.icon_cache, ctx, &mut self.new_sprite_dialog.background, NewSpriteBackground::Transparent, IconId::BgTransparent, "Transparent", 16.0);
                    icon_selectable_value(ui, &mut self.icon_cache, ctx, &mut self.new_sprite_dialog.background, NewSpriteBackground::White, IconId::BgWhite, "White", 16.0);
                    icon_selectable_value(ui, &mut self.icon_cache, ctx, &mut self.new_sprite_dialog.background, NewSpriteBackground::Black, IconId::BgBlack, "Black", 16.0);
                    icon_selectable_value(ui, &mut self.icon_cache, ctx, &mut self.new_sprite_dialog.background, NewSpriteBackground::Custom, IconId::BgCustom, "Custom", 16.0);
                });

                if self.new_sprite_dialog.background == NewSpriteBackground::Custom {
                    ui.horizontal(|ui| {
                        ui.label("Color:");
                        ui.color_edit_button_rgba_unmultiplied(&mut self.new_sprite_dialog.custom_bg_color);
                    });
                }

                ui.separator();

                // Buttons
                ui.horizontal(|ui| {
                    let spacing = ui.spacing().item_spacing.x;
                    let half_width = (ui.available_width() - spacing) / 2.0;
                    let btn_size = egui::vec2(half_width, 30.0);
                    if ui.add_sized(btn_size, egui::Button::new("OK")).clicked() {
                        create = true;
                        close_dialog = true;
                    }
                    if ui.add_sized(btn_size, egui::Button::new("Cancel")).clicked() {
                        close_dialog = true;
                    }
                });
            });

        if create {
            let w = self.new_sprite_dialog.width;
            let h = self.new_sprite_dialog.height;
            let mode = self.new_sprite_dialog.color_mode;
            let bg = self.new_sprite_dialog.background;
            let custom = self.new_sprite_dialog.custom_bg_color;
            self.create_new_sprite(w, h, mode, bg, custom);
        }
        if close_dialog {
            self.new_sprite_dialog.open = false;
        }
    }

    fn show_new_tilemap_dialog(&mut self, ctx: &egui::Context) {
        if !self.new_tilemap_dialog.open { return; }

        let mut close_dialog = false;
        let mut create = false;

        egui::Window::new("New Tilemap Layer")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Name:");
                    ui.text_edit_singleline(&mut self.new_tilemap_dialog.name);
                });

                ui.add_space(4.0);
                ui.label(egui::RichText::new("Tile Size").strong());
                ui.horizontal(|ui| {
                    ui.label("Width:");
                    ui.add(egui::DragValue::new(&mut self.new_tilemap_dialog.tile_width).range(4..=256));
                    ui.label("Height:");
                    ui.add(egui::DragValue::new(&mut self.new_tilemap_dialog.tile_height).range(4..=256));
                });

                // Preset sizes
                ui.horizontal(|ui| {
                    for (label, w, h) in [("8x8", 8, 8), ("16x16", 16, 16), ("32x32", 32, 32)] {
                        if ui.small_button(label).clicked() {
                            self.new_tilemap_dialog.tile_width = w;
                            self.new_tilemap_dialog.tile_height = h;
                        }
                    }
                });

                ui.separator();

                ui.horizontal(|ui| {
                    let spacing = ui.spacing().item_spacing.x;
                    let half_width = (ui.available_width() - spacing) / 2.0;
                    let btn_size = egui::vec2(half_width, 30.0);
                    if ui.add_sized(btn_size, egui::Button::new("Create")).clicked() {
                        create = true;
                        close_dialog = true;
                    }
                    if ui.add_sized(btn_size, egui::Button::new("Cancel")).clicked() {
                        close_dialog = true;
                    }
                });
            });

        if create {
            let tw = self.new_tilemap_dialog.tile_width;
            let th = self.new_tilemap_dialog.tile_height;
            let name = self.new_tilemap_dialog.name.clone();
            if let Some(doc) = self.active_doc_mut() {
                let prev_active = doc.sprite.active_layer_id();
                let ts_id = doc.sprite.add_tileset(&name, tw, th);
                let new_id = doc.sprite.add_tilemap_layer(&name, ts_id);
                // Record layer undo
                let parent_id = doc.sprite.find_parent(new_id).unwrap_or(doc.sprite.root_group_id());
                let position = if let Some(yoyopix_core::Layer::Group(g)) = doc.sprite.get_layer(parent_id) {
                    g.children.iter().position(|&c| c == new_id).unwrap_or(0)
                } else { 0 };
                let layer = doc.sprite.get_layer(new_id).unwrap().clone();
                doc.push_undo(crate::document::UndoEntry::Layer {
                    kind: crate::document::LayerUndoKind::Added {
                        layer_id: new_id, layer, parent_id, position, prev_active,
                    },
                });
                doc.needs_recomposite = true;
                doc.dirty = true;
            }
        }
        if close_dialog {
            self.new_tilemap_dialog.open = false;
        }
    }

    fn show_convert_tilemap_dialog(&mut self, ctx: &egui::Context) {
        if !self.convert_tilemap_dialog.open { return; }

        let mut close_dialog = false;
        let mut convert = false;

        egui::Window::new("Convert to Tilemap")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.add_space(4.0);
                ui.label(egui::RichText::new("Tile Size").strong());
                ui.horizontal(|ui| {
                    ui.label("Width:");
                    ui.add(egui::DragValue::new(&mut self.convert_tilemap_dialog.tile_width).range(4..=256));
                    ui.label("Height:");
                    ui.add(egui::DragValue::new(&mut self.convert_tilemap_dialog.tile_height).range(4..=256));
                });

                // Preset sizes
                ui.horizontal(|ui| {
                    for (label, w, h) in [("8x8", 8, 8), ("16x16", 16, 16), ("32x32", 32, 32)] {
                        if ui.small_button(label).clicked() {
                            self.convert_tilemap_dialog.tile_width = w;
                            self.convert_tilemap_dialog.tile_height = h;
                        }
                    }
                });

                ui.separator();

                ui.horizontal(|ui| {
                    if ui.button("Convert").clicked() {
                        convert = true;
                        close_dialog = true;
                    }
                    if ui.button("Cancel").clicked() {
                        close_dialog = true;
                    }
                });
            });

        if convert {
            let tw = self.convert_tilemap_dialog.tile_width;
            let th = self.convert_tilemap_dialog.tile_height;
            let layer_id = self.convert_tilemap_dialog.source_layer_id;
            if let Some(doc) = self.active_doc_mut() {
                if doc.sprite.convert_image_to_tilemap(layer_id, tw, th).is_some() {
                    doc.undo_stack.clear();
                    doc.redo_stack.clear();
                    doc.undo_memory = 0;
                    doc.needs_recomposite = true;
                    doc.dirty = true;
                }
            }
        }
        if close_dialog {
            self.convert_tilemap_dialog.open = false;
        }
    }

    fn show_save_warning_dialog(&mut self, ctx: &egui::Context) {
        if !self.save_warning.open { return; }

        let mut do_save = false;
        let mut do_dont_save = false;
        let mut do_cancel = false;

        let doc_name = self.save_warning.doc_name.clone();

        // Semi-transparent overlay to block interaction with the rest of the UI
        egui::Area::new(egui::Id::new("save_warning_overlay"))
            .fixed_pos(egui::Pos2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                let screen = ui.ctx().screen_rect();
                ui.allocate_rect(screen, egui::Sense::click());
                ui.painter().rect_filled(screen, 0.0, egui::Color32::from_black_alpha(120));
            });

        egui::Window::new("Save Changes")
            .collapsible(false)
            .resizable(false)
            .order(egui::Order::Tooltip)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.add_space(8.0);
                ui.label(format!("Save changes to sprite \"{}\" before closing?", doc_name));
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        do_save = true;
                    }
                    if ui.button("Don't Save").clicked() {
                        do_dont_save = true;
                    }
                    if ui.button("Cancel").clicked() {
                        do_cancel = true;
                    }
                });
                ui.add_space(4.0);
            });

        if do_cancel {
            self.save_warning.open = false;
            return;
        }

        if do_save {
            // Save the document, then proceed with close/quit
            let doc_id = self.save_warning.doc_id;

            // Temporarily switch active tab so file_save operates on the right doc
            let prev_tab = self.active_tab;
            self.active_tab = TabSelection::Document(doc_id);
            self.file_save();
            self.active_tab = prev_tab;

            // On WASM, saving is async — the dirty flag won't be cleared yet.
            // Close the warning and proceed; the user will see the save complete
            // asynchronously via drain_pending_io.
            #[cfg(target_arch = "wasm32")]
            {
                self.save_warning.open = false;
                self.proceed_after_save_warning(ctx, doc_id);
                return;
            }

            // Check if save succeeded (dirty flag cleared)
            #[cfg(not(target_arch = "wasm32"))]
            {
                let still_dirty = self.documents.iter()
                    .find(|d| d.id == doc_id)
                    .map_or(false, |d| d.dirty);

                if still_dirty {
                    // Save was cancelled (e.g. user cancelled file dialog) — stay on warning
                    return;
                }

                // Save succeeded, proceed with intent
                self.save_warning.open = false;
                self.proceed_after_save_warning(ctx, doc_id);
                return;
            }
        }

        if do_dont_save {
            let doc_id = self.save_warning.doc_id;
            self.save_warning.open = false;
            self.proceed_after_save_warning(ctx, doc_id);
        }
    }

    /// After the user chose Save (succeeded) or Don't Save, carry out the original intent.
    fn proceed_after_save_warning(&mut self, ctx: &egui::Context, doc_id: DocId) {
        let intent = self.save_warning.intent.clone();
        match intent {
            SaveWarningIntent::CloseTab => {
                self.close_document_force(doc_id);
            }
            SaveWarningIntent::QuitApp => {
                self.close_document_force(doc_id);

                // Check if there are more dirty docs to ask about
                let remaining = std::mem::take(&mut self.save_warning.remaining_dirty);
                // Filter out docs that no longer exist
                let still_existing: Vec<DocId> = remaining.into_iter()
                    .filter(|id| self.documents.iter().any(|d| d.id == *id && d.dirty))
                    .collect();

                if still_existing.is_empty() {
                    // All dirty docs handled, now quit
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    #[cfg(target_arch = "wasm32")]
                    crate::pwa::close_window();
                } else {
                    // Ask about the next dirty doc
                    let next_id = still_existing[0];
                    let rest = still_existing[1..].to_vec();
                    if let Some(doc) = self.documents.iter().find(|d| d.id == next_id) {
                        self.save_warning = SaveWarningState {
                            open: true,
                            doc_id: next_id,
                            doc_name: doc.display_name(),
                            intent: SaveWarningIntent::QuitApp,
                            remaining_dirty: rest,
                        };
                    }
                }
            }
        }
    }
}

/// Format a byte count as a human-readable size string.
#[allow(dead_code)]
fn format_file_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{} B", bytes)
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

impl eframe::App for YoYoPixApp {
    fn ui(&mut self, _ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // All UI is driven from update() for now; will migrate to ui() in a future PR.
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Store egui context for async tasks to request repaint
        #[cfg(target_arch = "wasm32")]
        {
            self.egui_ctx = Some(ctx.clone());
        }

        // Drain async I/O results from WASM file operations
        #[cfg(target_arch = "wasm32")]
        self.drain_pending_io();

        // ── Live Capture Reference: consume pending-attach + detect stream-end ──
        #[cfg(target_arch = "wasm32")]
        {
            if let Some((src_w, src_h)) = crate::web_capture::take_queued_attach() {
                if let Some(doc) = self.active_doc_mut() {
                    // If a reference layer already exists (Reconnect / Change source
                    // flow), re-attach the stream to it instead of creating a new one.
                    let target_id = doc
                        .sprite
                        .find_reference_layer()
                        .unwrap_or_else(|| doc.sprite.add_reference_layer("Reference"));
                    if let Some(yoyopix_core::Layer::Reference(rl)) =
                        doc.sprite.get_layer_mut(target_id)
                    {
                        rl.attach_source(src_w, src_h);
                    }
                    doc.needs_recomposite = true;
                }
            }
            // If the browser stream ended (source window closed, user clicked
            // Chrome's "Stop sharing" bar), flip any reference layer to Disconnected.
            if crate::web_capture::is_ended() {
                for doc in self.documents.iter_mut() {
                    if let Some(ref_id) = doc.sprite.find_reference_layer() {
                        if let Some(yoyopix_core::Layer::Reference(rl)) =
                            doc.sprite.get_layer_mut(ref_id)
                        {
                            if rl.state == yoyopix_core::ReferenceState::Streaming {
                                rl.state = yoyopix_core::ReferenceState::Disconnected;
                            }
                        }
                    }
                }
                // Tear down the browser-side state so a fresh pick can start clean.
                crate::web_capture::stop();
            }
            // Reconciliation: if the stream is alive but no doc holds a reference
            // layer (user deleted it, closed all tabs with refs, etc.) stop the
            // stream so the browser indicator goes away.
            else if crate::web_capture::is_streaming() {
                let any_ref = self
                    .documents
                    .iter()
                    .any(|d| d.sprite.find_reference_layer().is_some());
                if !any_ref {
                    crate::web_capture::stop();
                }
            }
        }

        // One-time startup: check IndexedDB for saved session & recent files
        #[cfg(target_arch = "wasm32")]
        if !self.idb_startup_done {
            self.idb_startup_done = true;
            self.fire_idb_startup();
        }

        // One-time: detect ?payment=success/cancelled in URL after Stripe redirect
        #[cfg(target_arch = "wasm32")]
        if !self.payment_return_checked {
            self.payment_return_checked = true;
            if let Some(window) = web_sys::window() {
                if let Ok(search) = window.location().search() {
                    if search.contains("payment=success") {
                        if let Some(session) = &self.auth.session {
                            crate::web_api::api_me(
                                session.jwt.clone(),
                                self.pending_io.clone(),
                                Some(ctx.clone()),
                            );
                            self.auth.status_message = Some("Verifying payment...".to_string());
                        }
                        // Clear query string to avoid re-triggering
                        let _ = js_sys::eval("history.replaceState(null, '', '/')");
                    } else if search.contains("payment=cancelled") {
                        self.auth.status_message = Some("Payment cancelled.".to_string());
                        let _ = js_sys::eval("history.replaceState(null, '', '/')");
                    }
                }
            }
        }

        // Periodic auto-save of open documents to IndexedDB
        #[cfg(target_arch = "wasm32")]
        self.maybe_auto_save();

        // Handle drag-and-drop file imports
        self.handle_dropped_files(ctx);

        // Intercept the OS window close button (X) — show save warning if dirty docs exist
        if ctx.input(|i| i.viewport().close_requested()) {
            let has_dirty = self.documents.iter().any(|d| d.dirty);
            if has_dirty && !self.save_warning.open {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.request_quit(ctx);
            }
        }

        // Tick playback on active document
        if let Some(doc) = self.active_doc_mut() {
            doc.tick_playback(ctx);

            if doc.crt_enabled {
                doc.crt_params.time = ctx.input(|i| i.time as f32);
                doc.crt_params.frame_count += 1.0;
                ctx.request_repaint();
            }
        }

        let has_doc = self.has_active_doc();
        let logged_in = !self.auth.requires_login();
        let has_internal_clipboard = self.pixel_clipboard.is_some();
        let is_move_tool = self.active_tool == ActiveTool::Move;
        let is_transforming = self.active_doc().map_or(false, |d| d.transform.is_some());
        let is_cropping = self.active_doc().map_or(false, |d| d.crop_state.is_some());
        let is_text_tool_editing = self.active_tool == ActiveTool::Text
            && self.active_doc().map_or(false, |d| d.text_state.is_some());
        let has_widget_focus = ctx.memory(|m| m.focused().is_some());
        let is_text_editing = is_text_tool_editing || has_widget_focus;

        // Text input interception: when the TEXT TOOL is actively editing on canvas,
        // consume text events. Skip this when an egui widget (e.g. shader editor) has
        // focus — let egui handle those events natively.
        if is_text_tool_editing {
            let events = ctx.input(|i| i.events.clone());
            let mut text_changed = false;
            let mut cursor_moved = false;
            for event in &events {
                match event {
                    egui::Event::Text(text) => {
                        if let Some(doc) = self.active_doc_mut() {
                            if let Some(ref mut ts) = doc.text_state {
                                ts.text.insert_str(ts.cursor_pos, text);
                                ts.cursor_pos += text.len();
                                text_changed = true;
                            }
                        }
                    }
                    egui::Event::Key { key: egui::Key::Backspace, pressed: true, .. } => {
                        if let Some(doc) = self.active_doc_mut() {
                            if let Some(ref mut ts) = doc.text_state {
                                if ts.cursor_pos > 0 {
                                    let prev = ts.text[..ts.cursor_pos]
                                        .char_indices()
                                        .last()
                                        .map(|(i, _)| i)
                                        .unwrap_or(0);
                                    ts.text.drain(prev..ts.cursor_pos);
                                    ts.cursor_pos = prev;
                                    text_changed = true;
                                }
                            }
                        }
                    }
                    egui::Event::Key { key: egui::Key::Delete, pressed: true, .. } => {
                        if let Some(doc) = self.active_doc_mut() {
                            if let Some(ref mut ts) = doc.text_state {
                                if ts.cursor_pos < ts.text.len() {
                                    let next = ts.text[ts.cursor_pos..]
                                        .char_indices()
                                        .nth(1)
                                        .map(|(i, _)| ts.cursor_pos + i)
                                        .unwrap_or(ts.text.len());
                                    ts.text.drain(ts.cursor_pos..next);
                                    text_changed = true;
                                }
                            }
                        }
                    }
                    egui::Event::Key { key: egui::Key::Enter, pressed: true, .. } => {
                        // Enter always inserts a newline.
                        // Commit via the Commit button or clicking outside the text box.
                        if let Some(doc) = self.active_doc_mut() {
                            if let Some(ref mut ts) = doc.text_state {
                                ts.text.insert(ts.cursor_pos, '\n');
                                ts.cursor_pos += 1;
                                text_changed = true;
                            }
                        }
                    }
                    egui::Event::Key { key: egui::Key::Escape, pressed: true, .. } => {
                        if let Some(doc) = self.active_doc_mut() {
                            doc.cancel_text();
                        }
                    }
                    egui::Event::Key { key: egui::Key::ArrowLeft, pressed: true, .. } => {
                        if let Some(doc) = self.active_doc_mut() {
                            if let Some(ref mut ts) = doc.text_state {
                                if ts.cursor_pos > 0 {
                                    let prev = ts.text[..ts.cursor_pos]
                                        .char_indices()
                                        .last()
                                        .map(|(i, _)| i)
                                        .unwrap_or(0);
                                    ts.cursor_pos = prev;
                                    cursor_moved = true;
                                }
                            }
                        }
                    }
                    egui::Event::Key { key: egui::Key::ArrowRight, pressed: true, .. } => {
                        if let Some(doc) = self.active_doc_mut() {
                            if let Some(ref mut ts) = doc.text_state {
                                if ts.cursor_pos < ts.text.len() {
                                    let next = ts.text[ts.cursor_pos..]
                                        .char_indices()
                                        .nth(1)
                                        .map(|(i, _)| ts.cursor_pos + i)
                                        .unwrap_or(ts.text.len());
                                    ts.cursor_pos = next;
                                    cursor_moved = true;
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            if text_changed {
                self.rerasterize_text_preview();
            } else if cursor_moved {
                self.update_text_cursor_position();
            }
        }

        // Track Space key held state for tile flip chord shortcuts
        {
            let events = ctx.input(|i| i.events.clone());
            for event in &events {
                if let egui::Event::Key { key: egui::Key::Space, pressed, .. } = event {
                    self.space_held = *pressed;
                }
            }
        }

        // Keyboard shortcuts
        // Skip most shortcuts when an egui widget (TextEdit, etc.) has focus,
        // so the widget receives keyboard events natively (typing, Ctrl+C/V/X, etc.)
        let space_held = self.space_held;
        let mut action: Option<AppAction> = None;
        if !has_widget_focus {
        ctx.input(|i| {
            let ctrl = i.modifiers.ctrl;
            // Transform-specific shortcuts (highest priority when transform is active)
            if is_transforming && i.key_pressed(egui::Key::Enter) && !ctrl {
                action = Some(AppAction::ConfirmTransform);
            } else if is_transforming && i.key_pressed(egui::Key::Backspace) && !ctrl {
                action = Some(AppAction::CancelTransformAndDeselect);
            } else if is_transforming && ctrl && i.key_pressed(egui::Key::D) {
                action = Some(AppAction::CancelTransformAndDeselect);
            } else if is_transforming && i.key_pressed(egui::Key::Delete) {
                action = Some(AppAction::DiscardTransform);
            } else if is_transforming && i.modifiers.shift && i.key_pressed(egui::Key::H) && !ctrl {
                action = Some(AppAction::TransformFlipH);
            } else if is_transforming && i.modifiers.shift && i.key_pressed(egui::Key::V) && !ctrl {
                action = Some(AppAction::TransformFlipV);
            } else if is_transforming && !ctrl && i.key_pressed(egui::Key::ArrowUp) {
                action = Some(AppAction::NudgeTransform(0.0, -1.0));
            } else if is_transforming && !ctrl && i.key_pressed(egui::Key::ArrowDown) {
                action = Some(AppAction::NudgeTransform(0.0, 1.0));
            } else if is_transforming && !ctrl && i.key_pressed(egui::Key::ArrowLeft) {
                action = Some(AppAction::NudgeTransform(-1.0, 0.0));
            } else if is_transforming && !ctrl && i.key_pressed(egui::Key::ArrowRight) {
                action = Some(AppAction::NudgeTransform(1.0, 0.0));
            // Crop-specific shortcuts
            } else if is_cropping && i.key_pressed(egui::Key::Enter) && !ctrl {
                action = Some(AppAction::ConfirmCrop);
            } else if is_cropping && i.key_pressed(egui::Key::Backspace) {
                action = Some(AppAction::CancelCrop);
            // Ctrl+T to enter transform
            } else if ctrl && i.key_pressed(egui::Key::T) && has_doc && !is_transforming {
                action = Some(AppAction::EnterTransform);
            // Delete key (no transform active)
            } else if i.key_pressed(egui::Key::Delete) && has_doc && !is_transforming {
                action = Some(AppAction::DeleteSelection);
            // General shortcuts
            } else if ctrl && i.key_pressed(egui::Key::Z) && has_doc {
                action = Some(AppAction::Undo);
            } else if ctrl && i.key_pressed(egui::Key::Y) && has_doc {
                action = Some(AppAction::Redo);
            } else if ctrl && i.key_pressed(egui::Key::N) && logged_in {
                action = Some(AppAction::FileNew);
            } else if ctrl && i.key_pressed(egui::Key::O) && logged_in {
                action = Some(AppAction::FileOpen);
            } else if ctrl && i.modifiers.alt && i.modifiers.shift && i.key_pressed(egui::Key::S) && has_doc {
                action = Some(AppAction::ExportAs);
            } else if ctrl && i.key_pressed(egui::Key::S) && has_doc {
                if i.modifiers.shift {
                    action = Some(AppAction::FileSaveAs);
                } else {
                    action = Some(AppAction::FileSave);
                }
            } else if ctrl && i.key_pressed(egui::Key::W) {
                action = Some(AppAction::CloseTab);
            } else if ctrl && i.key_pressed(egui::Key::E) && has_doc {
                action = Some(AppAction::ExportSpriteSheet);
            } else if ctrl && i.modifiers.alt && i.modifiers.shift && i.key_pressed(egui::Key::K) {
                action = Some(AppAction::OpenKeyboardShortcuts);
            } else if ctrl && i.key_pressed(egui::Key::K) {
                action = Some(AppAction::OpenPreferences);
            } else if !is_text_editing && i.key_pressed(egui::Key::V) && !ctrl {
                action = Some(AppAction::SelectTool(ActiveTool::Move));
            } else if !is_text_editing && i.key_pressed(egui::Key::C) && !ctrl {
                action = Some(AppAction::SelectTool(ActiveTool::Crop));
            // Tile stamp flip shortcuts (Space+B/N/M) — must precede tool shortcuts
            } else if !is_text_editing && !ctrl && space_held && i.key_pressed(egui::Key::B) {
                action = Some(AppAction::TileFlipH);
            } else if !is_text_editing && !ctrl && space_held && i.key_pressed(egui::Key::N) {
                action = Some(AppAction::TileFlipV);
            } else if !is_text_editing && !ctrl && space_held && i.key_pressed(egui::Key::M) {
                action = Some(AppAction::TileFlipD);
            // Plugin panel toggle (N without modifiers)
            } else if !is_text_editing && !ctrl && !space_held && i.key_pressed(egui::Key::N) && self.godot_plugin_enabled {
                self.show_plugin_panel = !self.show_plugin_panel;
            } else if !is_text_editing && i.key_pressed(egui::Key::B) && !ctrl && !i.modifiers.shift && !space_held {
                action = Some(AppAction::SelectTool(ActiveTool::Pencil));
            } else if !is_text_editing && i.key_pressed(egui::Key::B) && !ctrl && i.modifiers.shift && !space_held {
                action = Some(AppAction::SelectTool(ActiveTool::Spray));
            } else if !is_text_editing && i.key_pressed(egui::Key::E) && !ctrl {
                action = Some(AppAction::SelectTool(ActiveTool::Eraser));
            } else if !is_text_editing && i.key_pressed(egui::Key::L) && !ctrl && !i.modifiers.shift {
                action = Some(AppAction::SelectTool(ActiveTool::Line));
            } else if !is_text_editing && i.key_pressed(egui::Key::L) && !ctrl && i.modifiers.shift {
                action = Some(AppAction::SelectTool(ActiveTool::Curve));
            } else if !is_text_editing && i.key_pressed(egui::Key::U) && !ctrl && !i.modifiers.shift {
                action = Some(AppAction::SelectTool(ActiveTool::Rectangle));
            } else if !is_text_editing && i.key_pressed(egui::Key::U) && !ctrl && i.modifiers.shift {
                action = Some(AppAction::SelectTool(ActiveTool::FilledRect));
            } else if !is_text_editing && i.key_pressed(egui::Key::O) && !ctrl && !i.modifiers.shift {
                action = Some(AppAction::SelectTool(ActiveTool::Ellipse));
            } else if !is_text_editing && i.key_pressed(egui::Key::O) && !ctrl && i.modifiers.shift {
                action = Some(AppAction::SelectTool(ActiveTool::FilledEllipse));
            } else if !is_text_editing && i.key_pressed(egui::Key::K) && !ctrl {
                action = Some(AppAction::SelectTool(ActiveTool::FloodFill));
            } else if !is_text_editing && i.key_pressed(egui::Key::G) && !ctrl {
                action = Some(AppAction::SelectTool(ActiveTool::Gradient));
            } else if !is_text_editing && i.key_pressed(egui::Key::D) && !ctrl && !i.modifiers.shift {
                action = Some(AppAction::SelectTool(ActiveTool::Contour));
            } else if !is_text_editing && i.key_pressed(egui::Key::D) && !ctrl && i.modifiers.shift {
                action = Some(AppAction::SelectTool(ActiveTool::Polygon));
            } else if !is_text_editing && i.key_pressed(egui::Key::M) && !ctrl && i.modifiers.shift && !space_held {
                action = Some(AppAction::ToggleMarqueeMode);
            } else if !is_text_editing && i.key_pressed(egui::Key::M) && !ctrl && !i.modifiers.shift && !space_held {
                action = Some(AppAction::SelectMarquee);
            } else if !is_text_editing && i.key_pressed(egui::Key::W) && !ctrl {
                action = Some(AppAction::SelectTool(ActiveTool::MagicWand));
            } else if !is_text_editing && i.key_pressed(egui::Key::I) && !ctrl && !space_held {
                action = Some(AppAction::SelectTool(ActiveTool::Eyedropper));
            } else if !is_text_editing && i.key_pressed(egui::Key::T) && !ctrl {
                action = Some(AppAction::SelectTool(ActiveTool::Text));
            } else if !is_text_editing && i.key_pressed(egui::Key::S) && !ctrl {
                action = Some(AppAction::SelectTool(ActiveTool::CloneStamp));
            } else if !is_text_editing && i.key_pressed(egui::Key::R) && !ctrl && !i.modifiers.shift {
                action = Some(AppAction::SelectTool(ActiveTool::Blur));
            } else if !is_text_editing && i.key_pressed(egui::Key::R) && !ctrl && i.modifiers.shift {
                action = Some(AppAction::SelectTool(ActiveTool::Jumble));
            } else if !is_text_editing && i.key_pressed(egui::Key::J) && !ctrl {
                action = Some(AppAction::SelectTool(ActiveTool::Lasso));
            } else if !is_text_editing && i.key_pressed(egui::Key::X) && !ctrl {
                action = Some(AppAction::SwapColors);
            } else if !is_text_editing && i.key_pressed(egui::Key::Enter) && !ctrl && has_doc {
                action = Some(AppAction::TogglePlayback);
            } else if i.key_pressed(egui::Key::F3) && !ctrl && has_doc {
                action = Some(AppAction::ToggleOnionSkin);
            } else if i.key_pressed(egui::Key::F4) && !ctrl && has_doc {
                action = Some(AppAction::ToggleTiledMode);
            } else if i.key_pressed(egui::Key::F5) && !ctrl && has_doc {
                action = Some(AppAction::ToggleCrt);
            } else if i.key_pressed(egui::Key::F6) && !ctrl && has_doc {
                action = Some(AppAction::ToggleShaderEditor);
            } else if i.key_pressed(egui::Key::F8) && !ctrl && !i.modifiers.shift && has_doc {
                action = Some(AppAction::TogglePreviewWindow);
            } else if i.key_pressed(egui::Key::F8) && !ctrl && i.modifiers.shift && has_doc {
                action = Some(AppAction::ToggleHideOtherLayers);
            } else if ctrl && i.key_pressed(egui::Key::Quote) && has_doc {
                action = Some(AppAction::TogglePixelGrid);
            } else if ctrl && i.key_pressed(egui::Key::A) && has_doc {
                action = Some(AppAction::SelectAll);
            } else if ctrl && i.modifiers.shift && i.key_pressed(egui::Key::D) && has_doc {
                action = Some(AppAction::Reselect);
            } else if ctrl && i.key_pressed(egui::Key::D) && has_doc {
                action = Some(AppAction::Deselect);
            } else if !is_text_editing && !ctrl && space_held && i.key_pressed(egui::Key::I) && has_doc {
                action = Some(AppAction::InvertSelection);
            } else if ctrl && i.key_pressed(egui::Key::C) && has_doc && !is_text_editing {
                action = Some(AppAction::Copy);
            } else if ctrl && i.key_pressed(egui::Key::X) && has_doc && !is_text_editing {
                action = Some(AppAction::Cut);
            } else if ctrl && i.key_pressed(egui::Key::V) && has_doc && has_internal_clipboard && !is_text_editing {
                action = Some(AppAction::Paste);
            } else if ctrl && i.key_pressed(egui::Key::V) && !has_internal_clipboard && !is_text_editing {
                action = Some(AppAction::PasteFromClipboard);
            } else if !ctrl && i.key_pressed(egui::Key::ArrowUp) && has_doc && is_move_tool {
                action = Some(AppAction::NudgeMove(0, -1));
            } else if !ctrl && i.key_pressed(egui::Key::ArrowDown) && has_doc && is_move_tool {
                action = Some(AppAction::NudgeMove(0, 1));
            } else if !ctrl && i.key_pressed(egui::Key::ArrowLeft) && has_doc && is_move_tool {
                action = Some(AppAction::NudgeMove(-1, 0));
            } else if !ctrl && i.key_pressed(egui::Key::ArrowRight) && has_doc && is_move_tool {
                action = Some(AppAction::NudgeMove(1, 0));
            // Brush size shortcuts
            } else if !is_text_editing && i.key_pressed(egui::Key::OpenBracket) && !ctrl {
                action = Some(AppAction::BrushSizeDecrease);
            } else if !is_text_editing && i.key_pressed(egui::Key::CloseBracket) && !ctrl {
                action = Some(AppAction::BrushSizeIncrease);
            // Workspace navigation
            } else if ctrl && i.key_pressed(egui::Key::PageUp) {
                action = Some(AppAction::PrevWorkspace);
            } else if ctrl && i.key_pressed(egui::Key::PageDown) {
                action = Some(AppAction::NextWorkspace);
            }
        });
        } // end if !has_widget_focus

        match action {
            Some(AppAction::Undo) => { if let Some(doc) = self.active_doc_mut() { doc.do_undo(); } }
            Some(AppAction::Redo) => { if let Some(doc) = self.active_doc_mut() { doc.do_redo(); } }
            Some(AppAction::FileNew) => { self.new_sprite_dialog.open = true; self.probe_clipboard_image_size(); }
            Some(AppAction::FileOpen) => self.file_open(),
            Some(AppAction::FileSave) => self.file_save(),
            Some(AppAction::FileSaveAs) => self.file_save_as(),
            Some(AppAction::CloseTab) => {
                if let TabSelection::Document(id) = self.active_tab {
                    self.request_close_tab(id);
                }
            }
            Some(AppAction::SelectTool(tool)) => {
                // Auto-cancel crop when switching away from Crop tool
                if self.active_tool == ActiveTool::Crop && tool != ActiveTool::Crop {
                    if let Some(doc) = self.active_doc_mut() {
                        doc.cancel_crop();
                    }
                }
                // Auto-commit active text when switching away from Text tool
                if self.active_tool == ActiveTool::Text && tool != ActiveTool::Text {
                    let fg = self.color_bar.fg_rgba();
                    if let Some(doc) = self.active_doc_mut() {
                        if doc.text_state.is_some() {
                            doc.commit_text(fg);
                        }
                    }
                }
                if tool == ActiveTool::Eyedropper && self.active_tool != ActiveTool::Eyedropper {
                    self.prev_tool = Some(self.active_tool);
                }
                // Per-tool ink: save current, load new
                if !self.ink_same_in_all_tools && tool != self.active_tool {
                    self.per_tool_ink.insert(self.active_tool, self.ink_type);
                    if let Some(&saved) = self.per_tool_ink.get(&tool) {
                        self.ink_type = saved;
                    }
                }
                self.active_tool = tool;
                // Sync group mode enums so toolbar icon matches
                match tool {
                    ActiveTool::Blur => self.blur_mode = BlurMode::Blur,
                    ActiveTool::Jumble => self.blur_mode = BlurMode::Jumble,
                    ActiveTool::Pencil => self.draw_mode = DrawMode::Pencil,
                    ActiveTool::Spray => self.draw_mode = DrawMode::Spray,
                    ActiveTool::FloodFill => self.fill_mode = FillMode::PaintBucket,
                    ActiveTool::Gradient => self.fill_mode = FillMode::Gradient,
                    ActiveTool::Line => self.line_mode = LineMode::Line,
                    ActiveTool::Curve => self.line_mode = LineMode::Curve,
                    ActiveTool::Contour => self.contour_mode = ContourMode::Contour,
                    ActiveTool::Polygon => self.contour_mode = ContourMode::Polygon,
                    ActiveTool::Rectangle => self.shape_mode = ShapeMode::Rectangle,
                    ActiveTool::FilledRect => self.shape_mode = ShapeMode::FilledRect,
                    ActiveTool::Ellipse => self.shape_mode = ShapeMode::Ellipse,
                    ActiveTool::FilledEllipse => self.shape_mode = ShapeMode::FilledEllipse,
                    _ => {}
                }
            }
            Some(AppAction::SelectMarquee) => {
                let tool = match self.marquee_mode {
                    MarqueeMode::Rectangular => ActiveTool::RectSelect,
                    MarqueeMode::Elliptical => ActiveTool::EllipseSelect,
                };
                if !self.ink_same_in_all_tools && tool != self.active_tool {
                    self.per_tool_ink.insert(self.active_tool, self.ink_type);
                    if let Some(&saved) = self.per_tool_ink.get(&tool) {
                        self.ink_type = saved;
                    }
                }
                self.active_tool = tool;
            }
            Some(AppAction::ToggleMarqueeMode) => {
                self.marquee_mode = match self.marquee_mode {
                    MarqueeMode::Rectangular => MarqueeMode::Elliptical,
                    MarqueeMode::Elliptical => MarqueeMode::Rectangular,
                };
                let tool = match self.marquee_mode {
                    MarqueeMode::Rectangular => ActiveTool::RectSelect,
                    MarqueeMode::Elliptical => ActiveTool::EllipseSelect,
                };
                if !self.ink_same_in_all_tools && tool != self.active_tool {
                    self.per_tool_ink.insert(self.active_tool, self.ink_type);
                    if let Some(&saved) = self.per_tool_ink.get(&tool) {
                        self.ink_type = saved;
                    }
                }
                self.active_tool = tool;
            }
            Some(AppAction::SwapColors) => self.color_bar.swap_colors(),
            Some(AppAction::TogglePlayback) => {
                if let Some(doc) = self.active_doc_mut() { doc.toggle_playback(); }
            }
            Some(AppAction::ToggleOnionSkin) => {
                if let Some(doc) = self.active_doc_mut() {
                    doc.onion_skin.enabled = !doc.onion_skin.enabled;
                    doc.needs_recomposite = true;
                }
            }
            Some(AppAction::ToggleTiledMode) => {
                if let Some(doc) = self.active_doc_mut() {
                    doc.tiled_mode = !doc.tiled_mode;
                    doc.needs_recomposite = true;
                }
            }
            Some(AppAction::ToggleCrt) => {
                if let Some(doc) = self.active_doc_mut() {
                    doc.crt_enabled = !doc.crt_enabled;
                    doc.needs_recomposite = true;
                }
            }
            Some(AppAction::ToggleShaderEditor) => {
                self.shader_editor.open = !self.shader_editor.open;
            }
            Some(AppAction::TogglePreviewWindow) => {
                self.preview_window.open = !self.preview_window.open;
                if self.preview_window.open {
                    self.preview_window.needs_update = true;
                }
            }
            Some(AppAction::ToggleHideOtherLayers) => {
                self.preview_window.hide_other_layers = !self.preview_window.hide_other_layers;
                self.preview_window.needs_update = true;
            }
            Some(AppAction::TogglePixelGrid) => {
                if let Some(doc) = self.active_doc_mut() {
                    doc.show_pixel_grid = !doc.show_pixel_grid;
                }
            }
            Some(AppAction::SelectAll) => { if let Some(doc) = self.active_doc_mut() { doc.confirm_transform(); doc.select_all(); } }
            Some(AppAction::Deselect) => { if let Some(doc) = self.active_doc_mut() { doc.confirm_transform(); doc.deselect_all(); } }
            Some(AppAction::Reselect) => { if let Some(doc) = self.active_doc_mut() { doc.confirm_transform(); doc.reselect(); } }
            Some(AppAction::InvertSelection) => { if let Some(doc) = self.active_doc_mut() { doc.confirm_transform(); doc.invert_selection(); } }
            Some(AppAction::Copy) => {
                let is_animation = self.workspace_tabs.get(self.active_workspace) == Some(&Workspace::Animation);
                let has_cel_selection = self.active_doc()
                    .map(|d| !d.timeline_state.cel_selection.selected.is_empty())
                    .unwrap_or(false);

                if is_animation && has_cel_selection {
                    // Copy timeline cels
                    if let Some(doc) = self.active_doc_mut() { doc.copy_timeline_cels(); }
                } else if self.layer_panel_state.selected_layers.len() > 1 {
                    // Copy layers
                    self.layer_clipboard = self.layer_panel_state.selected_layers.clone();
                } else {
                    // Copy pixels (global clipboard — shared across documents)
                    if let Some(doc) = self.active_doc_mut() {
                        if let Some(cb) = doc.do_copy() {
                            Self::write_to_system_clipboard(&cb);
                            self.pixel_clipboard = Some(cb);
                        }
                    }
                }
            }
            Some(AppAction::Cut) => {
                let is_animation = self.workspace_tabs.get(self.active_workspace) == Some(&Workspace::Animation);
                let has_cel_selection = self.active_doc()
                    .map(|d| !d.timeline_state.cel_selection.selected.is_empty())
                    .unwrap_or(false);

                if is_animation && has_cel_selection {
                    // Cut timeline cels (copy + delete)
                    if let Some(doc) = self.active_doc_mut() { doc.cut_timeline_cels(); }
                } else {
                    if let Some(doc) = self.active_doc_mut() {
                        if let Some(cb) = doc.do_cut() {
                            Self::write_to_system_clipboard(&cb);
                            self.pixel_clipboard = Some(cb);
                        }
                    }
                }
            }
            Some(AppAction::Paste) => {
                let is_animation = self.workspace_tabs.get(self.active_workspace) == Some(&Workspace::Animation);
                let has_cel_clipboard = self.active_doc()
                    .map(|d| d.cel_clipboard.is_some())
                    .unwrap_or(false);

                if is_animation && has_cel_clipboard {
                    // Paste timeline cels + clear visual feedback
                    if let Some(doc) = self.active_doc_mut() {
                        doc.paste_timeline_cels();
                        doc.timeline_state.copied_cel_coords.clear();
                    }
                } else if !self.layer_clipboard.is_empty() {
                    // Paste layers
                    let ids = self.layer_clipboard.clone();
                    let mut active_tool = self.active_tool;
                    if let Some(doc) = self.active_doc_mut() {
                        doc.process_layer_actions(vec![LayerAction::DuplicateMultiple(ids)], &mut active_tool);
                    }
                    self.active_tool = active_tool;
                } else if let Some(cb) = self.pixel_clipboard.clone() {
                    // Paste pixels (from global clipboard)
                    if let Some(doc) = self.active_doc_mut() { doc.do_paste(&cb); }
                }
            }
            Some(AppAction::PasteFromClipboard) => { self.try_read_browser_clipboard(); }
            Some(AppAction::NudgeMove(dx, dy)) => {
                if let Some(doc) = self.active_doc_mut() { doc.do_move_content(dx, dy); }
            }
            Some(AppAction::EnterTransform) => {
                if let Some(doc) = self.active_doc_mut() { doc.enter_transform(); }
            }
            Some(AppAction::ConfirmTransform) => {
                if let Some(doc) = self.active_doc_mut() { doc.confirm_transform(); }
            }
            Some(AppAction::CancelTransformAndDeselect) => {
                if let Some(doc) = self.active_doc_mut() {
                    doc.cancel_transform();
                    doc.deselect_all();
                }
            }
            Some(AppAction::DiscardTransform) => {
                if let Some(doc) = self.active_doc_mut() { doc.discard_transform(); }
            }
            Some(AppAction::TransformFlipH) => {
                if let Some(doc) = self.active_doc_mut() { doc.transform_flip_h(); }
            }
            Some(AppAction::TransformFlipV) => {
                if let Some(doc) = self.active_doc_mut() { doc.transform_flip_v(); }
            }
            Some(AppAction::ConfirmCrop) => {
                if let Some(doc) = self.active_doc_mut() { doc.confirm_crop(); }
                self.active_tool = ActiveTool::Move;
            }
            Some(AppAction::CancelCrop) => {
                if let Some(doc) = self.active_doc_mut() { doc.cancel_crop(); }
                self.active_tool = ActiveTool::Move;
            }
            Some(AppAction::DeleteSelection) => {
                // Priority: timeline frame-header selection (remove frames) >
                //           timeline cel selection (clear cels) >
                //           pixel selection > layer selection.
                let is_animation = self.workspace_tabs.get(self.active_workspace) == Some(&Workspace::Animation);
                let has_cel_selection = self.active_doc()
                    .map(|d| !d.timeline_state.cel_selection.is_empty())
                    .unwrap_or(false);
                let selection_source = self.active_doc()
                    .map(|d| d.timeline_state.selection_source)
                    .unwrap_or(SelectionSource::Cels);
                let has_pixel_selection = self.active_doc().map_or(false, |d| d.selection.is_some());

                if is_animation && has_cel_selection && selection_source == SelectionSource::FrameHeaders {
                    // Frame headers selected → remove entire frames.
                    if let Some(doc) = self.active_doc_mut() {
                        let frames: Vec<yoyopix_core::FrameIndex> = doc.timeline_state.cel_selection.selected
                            .iter()
                            .map(|c| c.frame)
                            .collect::<std::collections::HashSet<_>>()
                            .into_iter()
                            .collect();
                        doc.process_timeline_actions(vec![
                            crate::panels::timeline::TimelineAction::RemoveFrames(frames)
                        ]);
                    }
                } else if is_animation && has_cel_selection {
                    // Cel grid or layer names selected → clear cels to transparent.
                    if let Some(doc) = self.active_doc_mut() { doc.delete_timeline_cels(); }
                } else if has_pixel_selection {
                    if let Some(doc) = self.active_doc_mut() { doc.delete_selection(); }
                } else {
                    // Filter out locked layers before deleting
                    let deletable: Vec<yoyopix_core::LayerId> = self.layer_panel_state.selected_layers.iter()
                        .filter(|id| {
                            self.active_doc().and_then(|d| d.sprite.get_layer(**id))
                                .map_or(false, |l| l.common().editable)
                        })
                        .copied().collect();
                    if !deletable.is_empty() {
                        let remove_action = if deletable.len() > 1 {
                            LayerAction::RemoveMultiple(deletable)
                        } else {
                            LayerAction::Remove(deletable[0])
                        };
                        let mut active_tool = self.active_tool;
                        if let Some(doc) = self.active_doc_mut() {
                            doc.process_layer_actions(vec![remove_action], &mut active_tool);
                        }
                        self.active_tool = active_tool;
                        self.layer_panel_state.selected_layers.clear();
                    }
                }
            }
            Some(AppAction::NudgeTransform(dx, dy)) => {
                if let Some(doc) = self.active_doc_mut() {
                    if let Some(ref mut ts) = doc.transform {
                        ts.current_transform.translate(dx, dy);
                    }
                    doc.needs_recomposite = true;
                }
            }
            Some(AppAction::ExportAs) => {
                if let Some(doc) = self.active_doc() {
                    let name = doc.display_name();
                    let fmt = if doc.sprite.num_frames() > 1 { ExportFormat::Gif } else { ExportFormat::Png };
                    self.export_dialog.format = fmt;
                    self.export_dialog.filename = format!("{}.{}", name, fmt.extension());
                    self.export_dialog.open = true;
                }
            }
            Some(AppAction::ExportSpriteSheet) => {
                if let Some(doc) = self.active_doc() {
                    let name = doc.display_name();
                    self.sprite_sheet_dialog.output_filename = format!("{}-sheet.png", name);
                    self.sprite_sheet_dialog.open = true;
                }
            }
            Some(AppAction::OpenPreferences) => {
                self.preferences_dialog.open = true;
            }
            Some(AppAction::OpenKeyboardShortcuts) => {
                self.keyboard_shortcuts_dialog.open = true;
            }
            Some(AppAction::PrevWorkspace) => {
                if self.active_workspace > 0 {
                    let target = self.active_workspace - 1;
                    // Skip Animation workspace if not Tester
                    if self.workspace_tabs.get(target) == Some(&Workspace::Animation) && !self.auth.can_use_animator() {
                        if target > 0 { self.active_workspace = target - 1; }
                    } else {
                        self.active_workspace = target;
                    }
                }
            }
            Some(AppAction::NextWorkspace) => {
                if self.active_workspace + 1 < self.workspace_tabs.len() {
                    let target = self.active_workspace + 1;
                    // Skip Animation workspace if not Tester
                    if self.workspace_tabs.get(target) == Some(&Workspace::Animation) && !self.auth.can_use_animator() {
                        if target + 1 < self.workspace_tabs.len() { self.active_workspace = target + 1; }
                    } else {
                        self.active_workspace = target;
                    }
                }
            }
            Some(AppAction::BrushSizeDecrease) => {
                if self.brush_size > 1 { self.brush_size -= 1; }
            }
            Some(AppAction::BrushSizeIncrease) => {
                if self.brush_size < 64 { self.brush_size += 1; }
            }
            Some(AppAction::TileFlipH) => {
                if self.show_tileset_sidebar {
                    if let Some(doc) = self.active_doc_mut() {
                        let idx = doc.primary_tile;
                        doc.tile_flips.entry(idx).or_default().flip_h ^= true;
                    }
                }
            }
            Some(AppAction::TileFlipV) => {
                if self.show_tileset_sidebar {
                    if let Some(doc) = self.active_doc_mut() {
                        let idx = doc.primary_tile;
                        doc.tile_flips.entry(idx).or_default().flip_v ^= true;
                    }
                }
            }
            Some(AppAction::TileFlipD) => {
                if self.show_tileset_sidebar {
                    if let Some(doc) = self.active_doc_mut() {
                        // Only allow diagonal flip for square tiles
                        let is_square = doc.active_layer_id()
                            .and_then(|lid| doc.sprite.get_layer(lid))
                            .and_then(|l| match l {
                                Layer::Tilemap(tm) => doc.sprite.get_tileset(tm.tileset_id),
                                _ => None,
                            })
                            .map_or(false, |ts| ts.tile_width == ts.tile_height);
                        if is_square {
                            let idx = doc.primary_tile;
                            doc.tile_flips.entry(idx).or_default().flip_d ^= true;
                        }
                    }
                }
            }
            None => {}
        }

        // Ensure active layer has a cel at the current frame
        if let Some(doc) = self.active_doc_mut() {
            if let Some(layer_id) = doc.active_layer_id() {
                let frame = doc.active_frame();
                doc.sprite.ensure_cel(layer_id, frame);
            }
        }

        // Commit stroke if just finished (MUST run before tool loop recreation
        // so that the tool loop's recorded changes aren't discarded)
        {
            let active_tool = self.active_tool;
            if let Some(doc) = self.active_doc_mut() {
                if doc.stroke_finished {
                    if doc.tilemap_scratch.is_some() {
                        // Tilemap pixel-draw mode: diff scratch and apply to tiles
                        // Discard tool loop changes (they wrote to scratch, not cel)
                        doc.tool_loop.take();
                        doc.tool_loops_mirror.clear();
                        doc.pre_stroke_snapshot = None;
                        doc.finish_tilemap_stroke();
                    } else {
                        doc.commit_stroke(active_tool);
                    }
                    doc.stroke_finished = false;
                }
                if doc.bg_stroke_finished {
                    if doc.tilemap_scratch.is_some() {
                        doc.bg_tool_loop.take();
                        doc.bg_tool_loops_mirror.clear();
                        doc.pre_stroke_snapshot = None;
                        doc.finish_tilemap_stroke();
                    } else {
                        doc.commit_bg_stroke(active_tool);
                    }
                    doc.bg_stroke_finished = false;
                }
            }
            // Clone Stamp: after stroke finishes, record first click for aligned mode
            if active_tool == ActiveTool::CloneStamp && self.clone_aligned && self.clone_first_dest.is_none() {
                if let Some(doc) = self.active_doc_mut() {
                    if let Some(first_click) = doc.canvas_view.clone_stamp_first_click.take() {
                        self.clone_first_dest = Some(first_click);
                    }
                }
            }
        }

        // Recreate tool loop when not mid-stroke
        {
            // For Blur/Jumble, capture the active layer image as snapshot source
            let source_img: Option<Image> = if matches!(self.active_tool, ActiveTool::Blur | ActiveTool::Jumble | ActiveTool::CloneStamp) {
                self.active_doc().and_then(|doc| {
                    if let Some(scratch) = &doc.tilemap_scratch {
                        Some(scratch.clone())
                    } else {
                        let layer_id = doc.active_layer_id()?;
                        let frame = doc.active_frame();
                        let cel = doc.sprite.get_cel(layer_id, frame)?;
                        let guard = cel.image.read().unwrap();
                        Some(guard.clone())
                    }
                })
            } else {
                None
            };
            let src_ref = source_img.as_ref();
            let sel_mask = self.active_doc().and_then(|doc| doc.selection.clone());
            let mut new_tl = self.create_tool_loop(src_ref);
            new_tl.set_selection_mask(sel_mask.clone());
            let mut new_bg_tl = self.create_bg_tool_loop(src_ref);
            new_bg_tl.set_selection_mask(sel_mask);
            if let Some(doc) = self.active_doc_mut() {
                if doc.tool_loop.is_none() || !doc.tool_loop.as_ref().map_or(false, |tl| tl.is_active()) {
                    doc.tool_loop = Some(new_tl);
                }
                if doc.bg_tool_loop.is_none() || !doc.bg_tool_loop.as_ref().map_or(false, |tl| tl.is_active()) {
                    doc.bg_tool_loop = Some(new_bg_tl);
                }
            }
        }
        // Update mirror loops (needs split borrow)
        {
            let needed = self.mirror_count();
            if let Some(doc) = self.active_doc_mut() {
                if doc.tool_loops_mirror.len() != needed {
                    doc.tool_loops_mirror.clear();
                }
                if doc.bg_tool_loops_mirror.len() != needed {
                    doc.bg_tool_loops_mirror.clear();
                }
            }
            // Now do the full mirror update
            if let TabSelection::Document(id) = self.active_tab {
                // Temporarily take the doc out to avoid borrow issues
                if let Some(idx) = self.documents.iter().position(|d| d.id == id) {
                    let mut doc = std::mem::replace(&mut self.documents[idx],
                        Document::new(DocId(0), String::new(), Sprite::new(1, 1, ColorMode::Rgba)));
                    // Get source image for blur/jumble mirror loops
                    let mirror_src: Option<Image> = if matches!(self.active_tool, ActiveTool::Blur | ActiveTool::Jumble) {
                        if let Some(scratch) = &doc.tilemap_scratch {
                            Some(scratch.clone())
                        } else {
                            doc.active_layer_id().and_then(|lid| {
                                let frame = doc.active_frame();
                                let cel = doc.sprite.get_cel(lid, frame)?;
                                let guard = cel.image.read().unwrap();
                                Some(guard.clone())
                            })
                        }
                    } else {
                        None
                    };
                    let mirror_src_ref = mirror_src.as_ref();
                    self.update_mirror_tool_loops(&mut doc, mirror_src_ref);
                    self.update_bg_mirror_tool_loops(&mut doc, mirror_src_ref);
                    self.documents[idx] = doc;
                }
            }
        }

        // About window
        // Debug / Backend windows
        show_debug_windows(ctx, &mut self.debug_windows);

        if self.show_about {
            egui::Window::new("About YoSprite")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.heading("YoSprite");
                        ui.label("Version 0.8.0-beta");
                        ui.add_space(8.0);
                        ui.label("A pixel art editor");
                        ui.add_space(8.0);
                        ui.separator();
                        ui.add_space(8.0);
                        ui.label(egui::RichText::new("License").strong());
                        ui.add_space(4.0);
                        ui.label("Copyright \u{00A9} 2025-2026 Flin Turner.");
                        ui.label("All Rights Reserved.");
                        ui.add_space(8.0);
                        ui.label("Built with Rust + egui");
                        ui.add_space(12.0);
                        if ui.button("Close").clicked() {
                            self.show_about = false;
                        }
                    });
                });
        }

        // CRT Effect floating window
        self.show_crt_effect_window(ctx);

        // Shader Editor floating window
        crate::panels::shader_editor::show_shader_editor(ctx, &mut self.shader_editor);

        // Shader editor: push pending sources to GPU callback and read back results
        if let Some(sources) = self.shader_editor.take_pending() {
            *self.shader_pending.lock().unwrap() = Some(sources);
        }
        if let Some(result) = self.shader_compile_result.lock().unwrap().take() {
            match result {
                Ok(()) => {
                    self.shader_editor.compile_error = None;
                    self.shader_editor.parse_all_params();
                    log::info!("Custom shader compiled successfully");
                }
                Err(e) => {
                    log::warn!("Shader compile error: {}", e);
                    self.shader_editor.compile_error = Some(e);
                }
            }
        }

        // Preview floating window (F8)
        self.show_preview_window(ctx);

        // Character panel (floating, for Text tool)
        if self.show_character_panel && self.active_tool == ActiveTool::Text {
            // Get mutable rotation reference if active layer is a TextLayer
            let active_text_layer_id = self.active_doc()
                .and_then(|d| d.sprite.active_layer_id())
                .filter(|lid| {
                    self.active_doc()
                        .and_then(|d| d.sprite.get_layer(*lid))
                        .map_or(false, |l| matches!(l, Layer::Text(_)))
                });

            let mut rotation_val = active_text_layer_id.and_then(|lid| {
                self.active_doc().and_then(|d| {
                    if let Some(Layer::Text(tl)) = d.sprite.get_layer(lid) {
                        Some(tl.rotation_deg)
                    } else { None }
                })
            }).unwrap_or(0.0);

            let (settings_changed, rotation_changed) = crate::panels::character_panel::show_character_panel(
                ctx,
                &mut self.show_character_panel,
                &mut self.text_settings,
                if active_text_layer_id.is_some() { Some(&mut rotation_val) } else { None },
            );
            if settings_changed {
                self.rerasterize_text_preview();
            }
            if rotation_changed {
                if let Some(lid) = active_text_layer_id {
                    if let Some(doc) = self.active_doc_mut() {
                        if let Some(Layer::Text(ref mut tl)) = doc.sprite.get_layer_mut(lid) {
                            tl.rotation_deg = rotation_val;
                            tl.invalidate_cache();
                        }
                        doc.needs_recomposite = true;
                    }
                }
            }
        }

        // Pixelate filter window
        self.show_pixelate_window(ctx);

        // New Sprite dialog
        self.show_new_sprite_dialog(ctx);

        // New Tilemap Layer dialog
        self.show_new_tilemap_dialog(ctx);

        // Convert to Tilemap dialog
        self.show_convert_tilemap_dialog(ctx);

        // Color picker dialog
        show_color_picker_dialog(ctx, &mut self.color_bar);

        // Preset panel window
        let preset_actions = show_preset_panel(ctx, &mut self.color_bar);
        self.process_palette_actions(preset_actions);

        // Save warning dialog
        self.show_save_warning_dialog(ctx);

        // Paste import dialog
        self.show_paste_import_dialog(ctx);

        // Per-doc dialogs (canvas resize, scale)
        self.show_doc_dialogs(ctx);

        // Export dialog
        self.show_export_dialog(ctx);
        self.show_export_overlay(ctx);

        // Sprite sheet export dialog
        self.show_sprite_sheet_dialog(ctx);

        // Sprite sheet slicer (import) dialog
        self.show_slicer_dialog(ctx);

        // Godot scene export dialog
        self.show_godot_export_dialog(ctx);

        // Cloud storage file browser dialog
        #[cfg(target_arch = "wasm32")]
        self.show_cloud_dialog(ctx);

        // Preferences and Keyboard Shortcuts dialogs
        self.show_preferences_and_shortcuts_dialogs(ctx);

        // Top menu bar
        self.show_menu_bar(ctx);

        // Tab bar
        self.show_tab_bar(ctx);

        // Auto-update: seamlessly reload when on the Home tab with no open
        // documents.  When the user IS working, show a thin banner instead.
        #[cfg(target_arch = "wasm32")]
        {
            if crate::pwa::has_update_available() {
                if self.active_tab == TabSelection::Home && self.documents.is_empty() {
                    // Nothing to lose — reload silently
                    crate::pwa::apply_update();
                } else {
                    // Show a non-intrusive banner below the tab bar
                    egui::TopBottomPanel::top("update_banner")
                        .frame(
                            egui::Frame::none()
                                .fill(egui::Color32::from_rgb(38, 50, 38))
                                .inner_margin(egui::Margin::symmetric(8, 3)),
                        )
                        .show(ctx, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(
                                        "\u{2191} A new version of YoSprite is ready",
                                    )
                                    .size(12.0)
                                    .color(egui::Color32::from_rgb(130, 210, 130)),
                                );
                                if ui.small_button("Reload now").clicked() {
                                    crate::pwa::apply_update();
                                }
                            });
                        });
                }
            }
        }

        // Hide moodboard iframe whenever we're NOT on the Home tab or a modal is open
        #[cfg(target_arch = "wasm32")]
        {
            if self.active_tab != TabSelection::Home || self.slicer_dialog.open {
                self.moodboard_iframe.hide();
            }
        }

        match self.active_tab {
            TabSelection::Home => {
                // Home tab: compact dashboard on top, embedded moodboard iframe on bottom
                let mut home_action = None;

                // Moodboard bottom panel with manual drag divider.
                // egui's built-in resizable() doesn't work well with an iframe overlay,
                // so we track height + drag state ourselves.
                let screen_h = ctx.screen_rect().height();
                let mb_min = 100.0_f32;
                let mb_max = (screen_h - 160.0).max(mb_min);

                // Initialize on first frame
                if self.moodboard_height < 1.0 {
                    self.moodboard_height = (screen_h * 0.50).clamp(mb_min, mb_max);
                }

                // Hide moodboard entirely (iframe + divider + panel) when any modal dialog is open
                let any_modal_open = {
                    let base = self.slicer_dialog.open
                        || self.new_sprite_dialog.open
                        || self.save_warning.open
                        || self.export_dialog.open
                        || self.sprite_sheet_dialog.open
                        || self.godot_export_dialog.open
                        || self.paste_import.open
                        || self.preferences_dialog.open;
                    #[cfg(target_arch = "wasm32")]
                    { base || self.cloud_dialog.open }
                    #[cfg(not(target_arch = "wasm32"))]
                    { base }
                };

                // Handle drag interaction on the divider bar.
                // The divider bar sits at the top of the bottom panel.
                let bar_h = 6.0_f32;

                if !any_modal_open {
                    let divider_y = screen_h - self.moodboard_height;
                    let divider_rect = egui::Rect::from_min_size(
                        egui::pos2(0.0, divider_y - bar_h * 0.5),
                        egui::vec2(ctx.screen_rect().width(), bar_h),
                    );

                    // Paint divider + handle drag via an Area so it's always on top of CentralPanel
                    let drag_resp = egui::Area::new(egui::Id::new("mb_divider"))
                        .order(egui::Order::Foreground)
                        .fixed_pos(divider_rect.min)
                        .show(ctx, |ui| {
                            let (resp, painter) = ui.allocate_painter(
                                divider_rect.size(),
                                egui::Sense::drag(),
                            );
                            let color = if resp.hovered() || resp.dragged() {
                                egui::Color32::from_rgb(100, 100, 110)
                            } else {
                                egui::Color32::from_rgb(60, 60, 68)
                            };
                            painter.rect_filled(resp.rect, 0.0, color);
                            // Draw small grip dots in center
                            let cx = resp.rect.center().x;
                            let cy = resp.rect.center().y;
                            let dot_col = egui::Color32::from_rgb(140, 140, 150);
                            for dx in [-12.0_f32, -4.0, 4.0, 12.0] {
                                painter.circle_filled(egui::pos2(cx + dx, cy), 1.5, dot_col);
                            }
                            resp
                        });

                    if drag_resp.inner.drag_started() {
                        self.moodboard_dragging = true;
                    }
                    if self.moodboard_dragging {
                        if let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) {
                            // Mouse Y → new moodboard height = screen_h - mouse_y
                            self.moodboard_height = (screen_h - pos.y).clamp(mb_min, mb_max);
                        }
                        if ctx.input(|i| !i.pointer.any_down()) {
                            self.moodboard_dragging = false;
                        }
                    }

                    // Change cursor when hovering divider
                    if drag_resp.inner.hovered() || self.moodboard_dragging {
                        ctx.set_cursor_icon(egui::CursorIcon::ResizeVertical);
                    }
                }

                // Bottom panel with exact (manually-tracked) height — NOT resizable
                #[cfg(target_arch = "wasm32")]
                {
                    if any_modal_open {
                        self.moodboard_iframe.hide();
                    } else {
                        egui::TopBottomPanel::bottom("home_moodboard")
                            .exact_height(self.moodboard_height)
                            .frame(egui::Frame::none().fill(egui::Color32::from_rgb(30, 30, 34)))
                            .show(ctx, |ui| {
                                let full = ui.available_rect_before_wrap();
                                // Offset iframe below the divider bar area
                                let iframe_rect = egui::Rect::from_min_max(
                                    egui::pos2(full.min.x, full.min.y + bar_h),
                                    full.max,
                                );
                                self.moodboard_iframe.show("/moodboard/", iframe_rect);
                            });

                        // Disable iframe pointer events when popups open or divider is being dragged
                        let has_popup = ctx.memory(|m| m.any_popup_open());
                        self.moodboard_iframe.set_behind(has_popup || self.moodboard_dragging);
                    }
                }
                #[cfg(not(target_arch = "wasm32"))]
                {
                    egui::TopBottomPanel::bottom("home_moodboard")
                        .exact_height(self.moodboard_height)
                        .show(ctx, |ui| {
                            ui.centered_and_justified(|ui| {
                                ui.label("Mood board is only available in the web version.");
                            });
                        });
                }

                // Dashboard fills remaining space above the moodboard
                egui::CentralPanel::default().show(ctx, |ui| {
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            #[cfg(target_arch = "wasm32")]
                            {
                                home_action = home_panel(
                                    ui,
                                    &mut self.icon_cache,
                                    ctx,
                                    &self.recent_files,
                                    &mut self.recent_files_state,
                                    &mut self.auth,
                                    self.session_recovery_available,
                                );
                            }
                            #[cfg(not(target_arch = "wasm32"))]
                            {
                                let mut dummy_rfs = RecentFilesState::new();
                                home_action = home_panel(
                                    ui,
                                    &mut self.icon_cache,
                                    ctx,
                                    &self.recent_files,
                                    &mut dummy_rfs,
                                    &mut self.auth,
                                    false,
                                );
                            }
                        });
                    });

                match home_action {
                    Some(HomeAction::CreateNew) => {
                        self.new_sprite_dialog.open = true;
                        self.probe_clipboard_image_size();
                    }
                    Some(HomeAction::OpenFile) => {
                        self.file_open();
                    }
                    Some(HomeAction::OpenRecent(_path)) => {
                        #[cfg(not(target_arch = "wasm32"))]
                        self.open_file(_path);
                    }
                    Some(HomeAction::RecoverSession) => {
                        #[cfg(target_arch = "wasm32")]
                        {
                            let queue = self.pending_io.clone();
                            let ctx = self.egui_ctx.clone();
                            wasm_bindgen_futures::spawn_local(async move {
                                match crate::web_idb::load_session().await {
                                    Ok(Some(docs)) => {
                                        queue.lock().unwrap().push(WebIoMessage::SessionLoaded { docs });
                                    }
                                    Ok(None) => {
                                        log::info!("No session to recover");
                                    }
                                    Err(e) => log::error!("Session recovery failed: {}", e),
                                }
                                if let Some(ctx) = ctx { ctx.request_repaint(); }
                            });
                        }
                    }
                    Some(HomeAction::OpenRecentIdb(id)) => {
                        let _ = id; // used only on WASM
                        #[cfg(target_arch = "wasm32")]
                        {
                            let queue = self.pending_io.clone();
                            let ctx = self.egui_ctx.clone();
                            wasm_bindgen_futures::spawn_local(async move {
                                match crate::web_idb::load_recent_file_bytes(id).await {
                                    Ok((name, yoyo_bytes)) => {
                                        queue.lock().unwrap().push(WebIoMessage::RecentFileOpened { name, yoyo_bytes });
                                    }
                                    Err(e) => log::error!("Failed to open recent file: {}", e),
                                }
                                if let Some(ctx) = ctx { ctx.request_repaint(); }
                            });
                        }
                    }
                    Some(HomeAction::DoSignUp { email, password, marketing_opt_in }) => {
                        // Set loading state on the form
                        if let crate::auth::AuthView::SignUp { loading, .. } = &mut self.auth.auth_view {
                            *loading = true;
                        }
                        #[cfg(target_arch = "wasm32")]
                        {
                            crate::web_api::api_signup(
                                email,
                                password,
                                marketing_opt_in,
                                self.pending_io.clone(),
                                self.egui_ctx.clone(),
                            );
                        }
                        #[cfg(not(target_arch = "wasm32"))]
                        {
                            let _ = (password, marketing_opt_in);
                            let mock_jwt = create_mock_jwt(&email, "free");
                            self.auth.login_with_jwt(mock_jwt);
                        }
                    }
                    Some(HomeAction::DoLogIn { email, password }) => {
                        if let crate::auth::AuthView::LogIn { loading, .. } = &mut self.auth.auth_view {
                            *loading = true;
                        }
                        #[cfg(target_arch = "wasm32")]
                        {
                            crate::web_api::api_login(
                                email,
                                password,
                                self.pending_io.clone(),
                                self.egui_ctx.clone(),
                            );
                        }
                        #[cfg(not(target_arch = "wasm32"))]
                        {
                            let _ = password;
                            let mock_jwt = create_mock_jwt(&email, "free");
                            self.auth.login_with_jwt(mock_jwt);
                        }
                    }
                    Some(HomeAction::DoRedeem { code }) => {
                        if let crate::auth::AuthView::RedeemCode { loading, .. } = &mut self.auth.auth_view {
                            *loading = true;
                        }
                        #[cfg(target_arch = "wasm32")]
                        {
                            if let Some(jwt) = self.auth.session.as_ref().map(|s| s.jwt.clone()) {
                                crate::web_api::api_redeem(
                                    code,
                                    jwt,
                                    self.pending_io.clone(),
                                    self.egui_ctx.clone(),
                                );
                            } else {
                                self.auth.set_auth_error("You must be logged in to redeem a code".to_string());
                            }
                        }
                        #[cfg(not(target_arch = "wasm32"))]
                        {
                            if !code.is_empty() {
                                if let Some(email) = self.auth.email().map(|s| s.to_string()) {
                                    let mock_jwt = create_mock_jwt(&email, "tester");
                                    self.auth.login_with_jwt(mock_jwt);
                                    self.auth.status_message = Some("Code redeemed! Tester tier activated.".to_string());
                                }
                            } else {
                                self.auth.set_auth_error("Please enter a code".to_string());
                            }
                        }
                    }
                    Some(HomeAction::DoForgotPassword { email }) => {
                        if let crate::auth::AuthView::ForgotPassword { loading, .. } = &mut self.auth.auth_view {
                            *loading = true;
                        }
                        #[cfg(target_arch = "wasm32")]
                        {
                            crate::web_api::api_forgot_password(
                                email,
                                self.pending_io.clone(),
                                self.egui_ctx.clone(),
                            );
                        }
                        #[cfg(not(target_arch = "wasm32"))]
                        {
                            let _ = email;
                            self.auth.status_message = Some("Reset email sent (mock)".to_string());
                        }
                    }
                    Some(HomeAction::DoGoogleLogin) => {
                        #[cfg(target_arch = "wasm32")]
                        {
                            self.auth.status_message = Some("Opening Google sign-in...".to_string());
                            crate::web_api::api_google_login(
                                self.pending_io.clone(),
                                self.egui_ctx.clone(),
                            );
                        }
                        #[cfg(not(target_arch = "wasm32"))]
                        {
                            let mock_jwt = create_mock_jwt("google@example.com", "free");
                            self.auth.login_with_jwt_provider(mock_jwt, crate::auth::AuthProvider::Google);
                        }
                    }
                    Some(HomeAction::DoLogOut) => {
                        self.auth.logout();
                    }
                    Some(HomeAction::DoUpgrade) => {
                        #[cfg(target_arch = "wasm32")]
                        if let Some(session) = &self.auth.session {
                            let jwt = session.jwt.clone();
                            crate::web_api::api_checkout(
                                jwt,
                                self.pending_io.clone(),
                                Some(ctx.clone()),
                            );
                            self.auth.status_message = Some("Redirecting to payment...".to_string());
                        }
                    }
                    Some(HomeAction::OpenMoodBoardNewTab) => {
                        #[cfg(target_arch = "wasm32")]
                        {
                            let _ = web_sys::window()
                                .and_then(|w| w.open_with_url_and_target("/moodboard/", "_blank").ok());
                        }
                    }
                    None => {}
                }
            }
            TabSelection::Document(_) => {
                self.show_document_panels(ctx);
            }
        }

        // Drop overlay (shown when files are hovering over window)
        self.show_drop_overlay(ctx);

        if ctx.input(|i| i.pointer.any_down()) {
            ctx.request_repaint();
        }
    }
}

impl YoYoPixApp {
    fn show_doc_dialogs(&mut self, ctx: &egui::Context) {
        // We need to check if the active doc has open dialogs
        let has_resize_dialog = self.active_doc().map_or(false, |d| d.show_resize_canvas_dialog);
        let has_scale_dialog = self.active_doc().map_or(false, |d| d.show_scale_dialog);

        if has_resize_dialog {
            let mut close_dialog = false;
            let mut apply_resize = false;
            let mut resize_w = 0u32;
            let mut resize_h = 0u32;
            let mut resize_anchor = ResizeAnchor::default();

            if let Some(doc) = self.active_doc_mut() {
                let sprite_w = doc.sprite.width();
                let sprite_h = doc.sprite.height();

                egui::Window::new("Canvas Size")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                    .show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            ui.label("Current:");
                            ui.label(format!("{}x{}", sprite_w, sprite_h));
                        });

                        ui.separator();

                        ui.horizontal(|ui| {
                            ui.label("Width:");
                            ui.add(egui::DragValue::new(&mut doc.resize_canvas_width).range(1..=4096));
                            ui.label("Height:");
                            ui.add(egui::DragValue::new(&mut doc.resize_canvas_height).range(1..=4096));
                        });

                        ui.separator();
                        ui.label("Anchor:");

                        let anchors = [
                            [ResizeAnchor::TopLeft, ResizeAnchor::Top, ResizeAnchor::TopRight],
                            [ResizeAnchor::Left, ResizeAnchor::Center, ResizeAnchor::Right],
                            [ResizeAnchor::BottomLeft, ResizeAnchor::Bottom, ResizeAnchor::BottomRight],
                        ];
                        let labels = [
                            ["↖", "↑", "↗"],
                            ["←", "●", "→"],
                            ["↙", "↓", "↘"],
                        ];

                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                for row in 0..3 {
                                    ui.horizontal(|ui| {
                                        for col in 0..3 {
                                            let anchor = anchors[row][col];
                                            let label = labels[row][col];
                                            let selected = doc.resize_canvas_anchor == anchor;
                                            if ui.selectable_label(selected, label).clicked() {
                                                doc.resize_canvas_anchor = anchor;
                                            }
                                        }
                                    });
                                }
                            });
                        });

                        ui.separator();

                        ui.horizontal(|ui| {
                            if ui.button("Cancel").clicked() {
                                close_dialog = true;
                            }
                            if ui.button("OK").clicked() {
                                apply_resize = true;
                                close_dialog = true;
                            }
                        });
                    });

                resize_w = doc.resize_canvas_width;
                resize_h = doc.resize_canvas_height;
                resize_anchor = doc.resize_canvas_anchor;

                if close_dialog {
                    doc.show_resize_canvas_dialog = false;
                }
            }

            if apply_resize {
                if let Some(doc) = self.active_doc_mut() {
                    doc.do_resize_canvas(resize_w, resize_h, resize_anchor);
                }
            }
        }

        if has_scale_dialog {
            // Lazy-init backup sprite on first frame the dialog is open
            if self.scale_preview.is_none() {
                if let Some(doc) = self.active_doc() {
                    let w = doc.sprite.width();
                    let h = doc.sprite.height();
                    self.scale_preview = Some(ScalePreviewState {
                        backup_sprite: doc.sprite.clone(),
                        orig_width: w,
                        orig_height: h,
                        target_width: w,
                        target_height: h,
                        lock_ratio: true,
                        applied_width: w,
                        applied_height: h,
                    });
                }
            }

            let mut cancel = false;
            let mut apply = false;

            // Draw the dialog UI
            if let Some(sp) = self.scale_preview.as_mut() {
                let mut open = true;

                egui::Window::new("Scale/Resize Sprite")
                    .open(&mut open)
                    .collapsible(false)
                    .resizable(false)
                    .default_width(260.0)
                    .show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            ui.label("Original:");
                            ui.label(format!("{}x{}", sp.orig_width, sp.orig_height));
                        });

                        ui.separator();

                        // Lock ratio checkbox
                        ui.checkbox(&mut sp.lock_ratio, "Lock aspect ratio");

                        let prev_w = sp.target_width;
                        let prev_h = sp.target_height;

                        ui.horizontal(|ui| {
                            ui.label("Width:");
                            ui.add(egui::DragValue::new(&mut sp.target_width).range(1..=8192).speed(1));
                            ui.label("Height:");
                            ui.add(egui::DragValue::new(&mut sp.target_height).range(1..=8192).speed(1));
                        });

                        // Enforce locked aspect ratio
                        if sp.lock_ratio {
                            if sp.target_width != prev_w && sp.target_width > 0 {
                                let ratio = sp.orig_height as f64 / sp.orig_width as f64;
                                sp.target_height = (sp.target_width as f64 * ratio).round().max(1.0) as u32;
                            } else if sp.target_height != prev_h && sp.target_height > 0 {
                                let ratio = sp.orig_width as f64 / sp.orig_height as f64;
                                sp.target_width = (sp.target_height as f64 * ratio).round().max(1.0) as u32;
                            }
                        }

                        // Preset buttons
                        ui.horizontal(|ui| {
                            for (label, factor) in [("50%", 0.5f64), ("100%", 1.0), ("200%", 2.0), ("400%", 4.0)] {
                                if ui.button(label).clicked() {
                                    sp.target_width = (sp.orig_width as f64 * factor).round().max(1.0) as u32;
                                    sp.target_height = (sp.orig_height as f64 * factor).round().max(1.0) as u32;
                                }
                            }
                        });

                        ui.separator();
                        ui.label("Method: Nearest Neighbor");
                        ui.label("(Best for pixel art)");

                        ui.separator();

                        ui.horizontal(|ui| {
                            if ui.button("Cancel").clicked() {
                                cancel = true;
                            }
                            if ui
                                .add(egui::Button::new("Apply").fill(egui::Color32::from_rgb(80, 127, 255)))
                                .clicked()
                            {
                                apply = true;
                            }
                        });
                    });

                if !open {
                    cancel = true;
                }
            }

            // Apply live preview: always restore from backup first, then scale to target
            if !cancel && !apply {
                if let Some(sp) = self.scale_preview.as_mut() {
                    let tw = sp.target_width;
                    let th = sp.target_height;
                    if tw != sp.applied_width || th != sp.applied_height {
                        sp.applied_width = tw;
                        sp.applied_height = th;
                        // Always clone fresh from the original backup
                        let mut fresh = deep_clone_sprite(&sp.backup_sprite);
                        fresh.scale(tw, th);
                        if let Some(doc) = self.active_doc_mut() {
                            let current_frame = doc.sprite.active_frame();
                            doc.sprite = fresh;
                            doc.sprite.set_active_frame(current_frame);
                            doc.needs_recomposite = true;
                            doc.canvas_texture = None;
                            doc.selection = None;
                        }
                    }
                }
            }

            if apply {
                // Push undo entry with original sprite, keep the scaled version
                if let Some(sp) = self.scale_preview.take() {
                    if let Some(doc) = self.active_doc_mut() {
                        doc.show_scale_dialog = false;
                        doc.push_undo(crate::document::UndoEntry::SpriteReplace {
                            old_sprite: sp.backup_sprite,
                            new_sprite: doc.sprite.clone(),
                            label: "Scale/Resize",
                        });
                        doc.needs_recomposite = true;
                        doc.canvas_texture = None;
                        doc.selection = None;
                        doc.dirty = true;
                    }
                }
            } else if cancel {
                // Restore original sprite from backup
                if let Some(sp) = self.scale_preview.take() {
                    if let Some(doc) = self.active_doc_mut() {
                        let current_frame = doc.sprite.active_frame();
                        doc.sprite = sp.backup_sprite;
                        doc.sprite.set_active_frame(current_frame);
                        doc.show_scale_dialog = false;
                        doc.needs_recomposite = true;
                        doc.canvas_texture = None;
                    }
                }
            }
        } else if self.scale_preview.is_some() {
            // Dialog closed externally (e.g., document tab closed) — restore backup
            if let Some(sp) = self.scale_preview.take() {
                if let Some(doc) = self.active_doc_mut() {
                    let current_frame = doc.sprite.active_frame();
                    doc.sprite = sp.backup_sprite;
                    doc.sprite.set_active_frame(current_frame);
                    doc.needs_recomposite = true;
                    doc.canvas_texture = None;
                }
            }
        }

        // ── Layer Style dialog ──
        let has_style_dialog = self.active_doc().map_or(false, |d| d.show_layer_style_dialog);
        if has_style_dialog {
            if let Some(doc) = self.active_doc_mut() {
                let result = crate::panels::layer_style_dialog::show_layer_style_dialog(ctx, doc);
                match result {
                    crate::panels::layer_style_dialog::LayerStyleDialogResult::Open => {}
                    crate::panels::layer_style_dialog::LayerStyleDialogResult::Confirmed => {
                        // Push undo and close dialog
                        doc.confirm_layer_style();
                    }
                    crate::panels::layer_style_dialog::LayerStyleDialogResult::Cancelled => {
                        // Revert to original style and close dialog
                        doc.cancel_layer_style();
                    }
                }
            }
        }
    }

    fn show_menu_bar(&mut self, ctx: &egui::Context) {
        let has_doc = self.has_active_doc();
        let logged_in = !self.auth.requires_login();
        #[cfg(target_arch = "wasm32")]
        let can_cloud = self.auth.can_use_cloud_storage();
        // Build title string before borrowing self mutably in the panel closure.
        let title_text = if let Some(doc) = self.active_doc() {
            format!("{} - YoSprite", doc.title())
        } else {
            String::new()
        };

        egui::TopBottomPanel::top("menu_bar").show(ctx, |ui| {
            egui::menu::bar(ui, |ui| {
                ui.menu_button("File", |ui| {
                    if ui.add_enabled(logged_in, egui::Button::new("New (Ctrl+N)")).on_disabled_hover_text("Sign up to create sprites").clicked() {
                        self.new_sprite_dialog.open = true;
                        self.probe_clipboard_image_size();
                    }
                    if ui.add_enabled(logged_in, egui::Button::new("Open (Ctrl+O)")).on_disabled_hover_text("Sign up to open files").clicked() {
                        self.file_open();
                    }
                    if ui.add_enabled(logged_in, egui::Button::new("Import Sprite Sheet...")).on_disabled_hover_text("Sign up to import").clicked() {
                        self.file_import_sprite_sheet();
                    }
                    ui.separator();
                    if ui.add_enabled(has_doc, egui::Button::new("Save (Ctrl+S)")).clicked() {
                        self.file_save();
                    }
                    if ui.add_enabled(has_doc, egui::Button::new("Save As (Ctrl+Shift+S)")).clicked() {
                        self.file_save_as();
                    }
                    ui.separator();
                    #[cfg(target_arch = "wasm32")]
                    {
                        ui.menu_button("Cloud Storage", |ui| {
                            let disabled_text = "Upgrade to Tester to use Cloud Storage";
                            // ── Dropbox ──
                            if ui.add_enabled(can_cloud, egui::Button::new("Open from Dropbox"))
                                .on_disabled_hover_text(disabled_text).clicked()
                            {
                                self.cloud_open(crate::cloud_storage::CloudProvider::Dropbox, ctx);
                            }
                            if ui.add_enabled(can_cloud && has_doc, egui::Button::new("Save to Dropbox"))
                                .on_disabled_hover_text(disabled_text).clicked()
                            {
                                self.cloud_save(crate::cloud_storage::CloudProvider::Dropbox, ctx);
                            }
                            ui.separator();
                            // ── Google Drive ──
                            if ui.add_enabled(can_cloud, egui::Button::new("Open from Google Drive"))
                                .on_disabled_hover_text(disabled_text).clicked()
                            {
                                self.cloud_open(crate::cloud_storage::CloudProvider::GoogleDrive, ctx);
                            }
                            if ui.add_enabled(can_cloud && has_doc, egui::Button::new("Save to Google Drive"))
                                .on_disabled_hover_text(disabled_text).clicked()
                            {
                                self.cloud_save(crate::cloud_storage::CloudProvider::GoogleDrive, ctx);
                            }
                        });
                        ui.separator();
                    }
                    ui.menu_button("Export", |ui| {
                        if ui.add_enabled(has_doc, egui::Button::new("Export As... (Ctrl+Alt+Shift+S)")).clicked() {
                            if let Some(doc) = self.active_doc() {
                                let name = doc.display_name();
                                let fmt = if doc.sprite.num_frames() > 1 { ExportFormat::Gif } else { ExportFormat::Png };
                                self.export_dialog.format = fmt;
                                self.export_dialog.filename = format!("{}.{}", name, fmt.extension());
                                self.export_dialog.open = true;
                            }
                        }
                        if ui.add_enabled(has_doc, egui::Button::new("Export Sprite Sheet (Ctrl+E)")).clicked() {
                            if let Some(doc) = self.active_doc() {
                                let name = doc.display_name();
                                self.sprite_sheet_dialog.output_filename = format!("{}-sheet.png", name);
                                self.sprite_sheet_dialog.open = true;
                            }
                        }
                        ui.separator();
                        if ui.add_enabled(false, egui::Button::new("Export Tileset")).clicked() {}
                        ui.separator();
                        if ui.add_enabled(false, egui::Button::new("Repeat Last Export (Ctrl+Shift+X)")).clicked() {}
                    });
                    // ── Live Capture Reference Layer (WASM only) ──
                    #[cfg(target_arch = "wasm32")]
                    if has_doc {
                        ui.separator();
                        let already_has_ref = self
                            .active_doc()
                            .map(|d| d.sprite.find_reference_layer().is_some())
                            .unwrap_or(false);
                        let btn = egui::Button::new("New Reference Layer… (Live Capture)");
                        let resp = ui.add_enabled(!already_has_ref, btn);
                        let resp = if already_has_ref {
                            resp.on_disabled_hover_text("Only one reference layer at a time (v1)")
                        } else {
                            resp.on_hover_text("Capture a screen or window as a live tracing reference")
                        };
                        if resp.clicked() {
                            // Kick off the picker; on success, add a Reference layer to the
                            // active doc and attach the source dims. Runs async because
                            // getDisplayMedia is a Promise.
                            let ctx_clone = ctx.clone();
                            wasm_bindgen_futures::spawn_local(async move {
                                match crate::web_capture::pick_source().await {
                                    Ok(info) => {
                                        // Enqueue a deferred action that the app will apply on
                                        // the next update tick (we can't touch `self` from here).
                                        crate::web_capture::queue_attach(info.width, info.height);
                                        ctx_clone.request_repaint();
                                    }
                                    Err(e) if e == "cancelled" => {
                                        web_sys::console::log_1(&"[capture] picker cancelled".into());
                                    }
                                    Err(e) => {
                                        web_sys::console::error_1(
                                            &format!("[capture] pick_source error: {}", e).into(),
                                        );
                                    }
                                }
                            });
                            ui.close_menu();
                        }
                    }
                    // Quit button — only shown in installed PWA (standalone) mode
                    #[cfg(target_arch = "wasm32")]
                    if crate::pwa::is_pwa() {
                        ui.separator();
                        if ui.button("Quit").clicked() {
                            self.request_quit(ctx);
                        }
                    }
                });
                let mut edit_action: Option<EditMenuAction> = None;
                ui.menu_button("Edit", |ui| {
                    if has_doc {
                        let doc = self.active_doc_mut().unwrap();

                        let can_undo = doc.can_undo();
                        let undo_desc = doc.undo_description().map(|s| s.to_string());
                        let undo_label = if let Some(desc) = undo_desc {
                            format!("Undo {} (Ctrl+Z)", desc)
                        } else { "Undo (Ctrl+Z)".to_string() };
                        if ui.add_enabled(can_undo, egui::Button::new(undo_label)).clicked() {
                            doc.do_undo();
                        }

                        let can_redo = doc.can_redo();
                        let redo_desc = doc.redo_description().map(|s| s.to_string());
                        let redo_label = if let Some(desc) = redo_desc {
                            format!("Redo {} (Ctrl+Y)", desc)
                        } else { "Redo (Ctrl+Y)".to_string() };
                        if ui.add_enabled(can_redo, egui::Button::new(redo_label)).clicked() {
                            doc.do_redo();
                        }

                        ui.separator();
                        ui.label("Clipboard");
                        if ui.button("Copy (Ctrl+C)").clicked() {
                            edit_action = Some(EditMenuAction::CopyPixels);
                        }
                        if ui.button("Cut (Ctrl+X)").clicked() {
                            edit_action = Some(EditMenuAction::CutPixels);
                        }
                        if self.pixel_clipboard.is_some() {
                            if ui.button("Paste (Ctrl+V)").clicked() {
                                edit_action = Some(EditMenuAction::PastePixels);
                            }
                        } else if ui.button("Paste from Clipboard (Ctrl+V)").clicked() {
                            edit_action = Some(EditMenuAction::PasteFromBrowserClipboard);
                        }
                        ui.separator();
                        ui.label("Custom Brush");
                        if ui.button("Grab Brush from Layer").on_hover_text("Capture current layer content as a brush").clicked() {
                            edit_action = Some(EditMenuAction::GrabBrush);
                        }
                        let has_custom = self.custom_brush.is_some();
                        if ui.add_enabled(has_custom, egui::Button::new("Clear Custom Brush")).clicked() {
                            edit_action = Some(EditMenuAction::ClearBrush);
                        }
                        ui.separator();
                    }
                    if ui.button("\u{2699} Preferences... (Ctrl+K)").clicked() {
                        self.preferences_dialog.open = true;
                    }
                    if ui.button("Keyboard Shortcuts... (Ctrl+Alt+Shift+K)").clicked() {
                        self.keyboard_shortcuts_dialog.open = true;
                    }
                });
                match edit_action {
                    Some(EditMenuAction::CopyPixels) => {
                        if let Some(doc) = self.active_doc_mut() {
                            if let Some(cb) = doc.do_copy() {
                                Self::write_to_system_clipboard(&cb);
                                self.pixel_clipboard = Some(cb);
                            }
                        }
                    }
                    Some(EditMenuAction::CutPixels) => {
                        if let Some(doc) = self.active_doc_mut() {
                            if let Some(cb) = doc.do_cut() {
                                Self::write_to_system_clipboard(&cb);
                                self.pixel_clipboard = Some(cb);
                            }
                        }
                    }
                    Some(EditMenuAction::PastePixels) => {
                        if let Some(cb) = self.pixel_clipboard.clone() {
                            if let Some(doc) = self.active_doc_mut() { doc.do_paste(&cb); }
                        }
                    }
                    Some(EditMenuAction::GrabBrush) => self.grab_brush_from_layer(),
                    Some(EditMenuAction::ClearBrush) => self.clear_custom_brush(),
                    Some(EditMenuAction::PasteFromBrowserClipboard) => self.try_read_browser_clipboard(),
                    None => {}
                }
                ui.menu_button("Select", |ui| {
                    if !has_doc {
                        ui.label("(No document open)");
                        return;
                    }
                    let doc = self.active_doc_mut().unwrap();
                    if ui.button("All (Ctrl+A)").clicked() {
                        doc.select_all();
                    }
                    let has_selection = doc.selection.is_some();
                    if ui.add_enabled(has_selection, egui::Button::new("Deselect (Ctrl+D)")).clicked() {
                        doc.deselect_all();
                    }
                    let has_last = doc.last_selection.is_some();
                    if ui.add_enabled(has_last, egui::Button::new("Reselect (Ctrl+Shift+D)")).clicked() {
                        doc.reselect();
                    }
                    if ui.button("Inverse (Space+I)").clicked() {
                        doc.invert_selection();
                    }
                });
                ui.menu_button("Image", |ui| {
                    if !has_doc {
                        ui.label("(No document open)");
                        return;
                    }
                    let doc = self.active_doc_mut().unwrap();

                    ui.label("Canvas");
                    if ui.button("Canvas Size...").clicked() {
                        doc.resize_canvas_width = doc.sprite.width();
                        doc.resize_canvas_height = doc.sprite.height();
                        doc.resize_canvas_anchor = ResizeAnchor::Center;
                        doc.show_resize_canvas_dialog = true;
                    }
                    if ui.button("Scale/Resize...").clicked() {
                        let w = doc.sprite.width();
                        let h = doc.sprite.height();
                        doc.scale_width = w;
                        doc.scale_height = h;
                        doc.show_scale_dialog = true;
                    }
                    let has_selection = doc.selection.as_ref().map(|s| !s.is_empty()).unwrap_or(false);
                    if ui.add_enabled(has_selection, egui::Button::new("Crop to Selection")).clicked() {
                        doc.do_crop_to_selection();
                    }
                    ui.separator();
                    ui.label("Flip");
                    if ui.button("Flip Horizontal").clicked() {
                        doc.transform_flip_horizontal();
                    }
                    if ui.button("Flip Vertical").clicked() {
                        doc.transform_flip_vertical();
                    }
                    ui.separator();
                    ui.label("Rotate");
                    if ui.button("Rotate 90° CW").clicked() {
                        doc.transform_rotate_90_cw();
                    }
                    if ui.button("Rotate 90° CCW").clicked() {
                        doc.transform_rotate_90_ccw();
                    }
                    if ui.button("Rotate 180°").clicked() {
                        doc.transform_rotate_180();
                    }
                    ui.separator();
                    ui.label("Color Mode");
                    let current_mode = doc.sprite.color_mode();
                    if ui.selectable_label(current_mode == ColorMode::Rgba, "RGBA (32-bit)").clicked() {
                        if current_mode != ColorMode::Rgba {
                            doc.sprite.convert_color_mode(ColorMode::Rgba);
                            doc.needs_recomposite = true;
                            doc.dirty = true;
                        }
                    }
                    if ui.selectable_label(current_mode == ColorMode::Grayscale, "Grayscale (16-bit)").clicked() {
                        if current_mode != ColorMode::Grayscale {
                            doc.sprite.convert_color_mode(ColorMode::Grayscale);
                            doc.needs_recomposite = true;
                            doc.dirty = true;
                        }
                    }
                    if ui.selectable_label(current_mode == ColorMode::Indexed, "Indexed (8-bit)").clicked() {
                        if current_mode != ColorMode::Indexed {
                            doc.sprite.convert_color_mode(ColorMode::Indexed);
                            doc.needs_recomposite = true;
                            doc.dirty = true;
                        }
                    }
                });
                ui.menu_button("View", |ui| {
                    if !has_doc {
                        ui.label("(No document open)");
                        return;
                    }
                    // Index into documents directly to allow split borrows
                    // (preview_window is a separate field from documents).
                    let doc_idx = match self.active_tab {
                        TabSelection::Document(id) => self.documents.iter().position(|d| d.id == id).unwrap(),
                        _ => unreachable!(),
                    };
                    let doc = &mut self.documents[doc_idx];

                    if ui.button("Zoom In (+)").clicked() {
                        doc.canvas_view.zoom = (doc.canvas_view.zoom * 1.5).min(64.0);
                        doc.needs_recomposite = true;
                    }
                    if ui.button("Zoom Out (-)").clicked() {
                        doc.canvas_view.zoom = (doc.canvas_view.zoom / 1.5).max(0.1);
                        doc.needs_recomposite = true;
                    }
                    if ui.button("Reset Zoom").clicked() {
                        doc.canvas_view.zoom = 1.0;
                        doc.canvas_view.pan_x = 0.0;
                        doc.canvas_view.pan_y = 0.0;
                        doc.needs_recomposite = true;
                    }
                    ui.separator();
                    ui.menu_button("Show", |ui| {
                        if ui.checkbox(&mut doc.show_pixel_grid, "Pixel Grid  (Ctrl+')").changed() {
                            // no recomposite needed, grid is drawn as an overlay
                        }
                        ui.checkbox(&mut self.show_brush_preview, "Brush Preview");
                    });
                    ui.separator();
                    let mut os_enabled = doc.onion_skin.enabled;
                    if ui.checkbox(&mut os_enabled, "Onion Skin (F3)").changed() {
                        doc.onion_skin.enabled = os_enabled;
                        doc.needs_recomposite = true;
                    }
                    ui.separator();
                    if ui.checkbox(&mut doc.tiled_mode, "Tiled Mode (F4)").on_hover_text("Preview seamless tiling").changed() {
                        doc.needs_recomposite = true;
                    }
                    if ui.checkbox(&mut doc.crt_enabled, "CRT Effect (F5)").on_hover_text("CRT post-processing shader").changed() {
                        doc.needs_recomposite = true;
                    }
                    ui.separator();
                    ui.menu_button("Preview", |ui| {
                        if ui.checkbox(&mut self.preview_window.open, "Preview  (F8)").on_hover_text("Floating preview window").changed() {
                            self.preview_window.needs_update = true;
                        }
                        if ui.checkbox(&mut self.preview_window.hide_other_layers, "Hide Other Layers  (Shift+F8)").changed() {
                            self.preview_window.needs_update = true;
                        }
                        ui.checkbox(&mut self.preview_window.brush_preview, "Brush Preview");
                    });
                });
                ui.menu_button("Frame", |ui| {
                    if !has_doc {
                        ui.label("(No document open)");
                        return;
                    }
                    let doc = self.active_doc_mut().unwrap();

                    let current_frame = doc.active_frame();
                    let num_frames = doc.sprite.num_frames();

                    if ui.button("New Frame").clicked() {
                        let new_frame = doc.sprite.add_frame();
                        doc.sprite.set_active_frame(new_frame);
                        doc.needs_recomposite = true;
                        doc.dirty = true;
                    }
                    if ui.button("Duplicate Frame").clicked() {
                        if let Some(new_frame) = doc.sprite.duplicate_frame(current_frame) {
                            doc.sprite.set_active_frame(new_frame);
                            doc.needs_recomposite = true;
                            doc.dirty = true;
                        }
                    }
                    let can_delete = num_frames > 1;
                    if ui.add_enabled(can_delete, egui::Button::new("Delete Frame")).clicked() {
                        doc.sprite.remove_frame(current_frame);
                        doc.needs_recomposite = true;
                        doc.dirty = true;
                    }
                    ui.separator();
                    if ui.button("New Tag...").clicked() {
                        let tag_count = doc.sprite.tags().len();
                        doc.timeline_state.tag_dialog = Some(crate::panels::timeline::TagDialogState {
                            tag_id: None,
                            name: format!("Tag {}", tag_count + 1),
                            from_frame: current_frame + 1,
                            to_frame: current_frame + 1,
                            direction: yoyopix_core::TagDirection::default(),
                            color: yoyopix_core::TagColor::default(),
                        });
                    }
                });
                ui.menu_button("Filter", |ui| {
                    if !has_doc {
                        ui.label("(No document open)");
                        return;
                    }
                    if ui.button("CRT Effect...").clicked() {
                        self.show_crt_window = true;
                    }
                    if ui.button("Pixelate...").clicked() {
                        self.open_pixelate_dialog();
                    }
                });
                ui.menu_button("Plugins", |ui| {
                    let mut enabled = self.godot_plugin_enabled;
                    if ui.checkbox(&mut enabled, "Godot Output").changed() {
                        self.godot_plugin_enabled = enabled;
                        if !enabled { self.show_plugin_panel = false; }
                        crate::web_storage::save_godot_plugin_enabled(enabled);
                    }
                });
                ui.menu_button("Help", |ui| {
                    if ui.button("About").clicked() {
                        self.show_about = true;
                    }
                });
                ui.menu_button("Debug", |ui| {
                    if ui.checkbox(&mut self.debug_windows.show_backend, "Backend").clicked() {
                    }
                    if ui.checkbox(&mut self.debug_windows.show_inspection, "Inspection").clicked() {
                    }
                    if ui.checkbox(&mut self.debug_windows.show_settings, "Settings").clicked() {
                    }
                    if ui.checkbox(&mut self.debug_windows.show_memory, "Memory").clicked() {
                    }
                });

                // --- Workspace tabs ---
                ui.separator();
                {
                    let mut switch_to: Option<usize> = None;
                    let mut duplicate_idx: Option<usize> = None;
                    let mut close_idx: Option<usize> = None;
                    let mut delete_others_of: Option<usize> = None;
                    let mut nav_prev = false;
                    let mut nav_next = false;

                    // Pre-compute labels to avoid borrow issues
                    let ws_labels: Vec<String> = self.workspace_tabs.iter()
                        .map(|ws| self.workspace_label(ws))
                        .collect();
                    let ws_copies: Vec<Workspace> = self.workspace_tabs.clone();
                    let can_use_animator = self.auth.can_use_animator();
                    let num_tabs = self.workspace_tabs.len();

                    for (i, ws) in ws_copies.iter().enumerate() {
                        let is_active = i == self.active_workspace;
                        let label = &ws_labels[i];

                        // Gate Animation workspace behind Tester tier
                        if *ws == Workspace::Animation && !can_use_animator {
                            ui.add_enabled_ui(false, |ui| {
                                ui.selectable_label(false, format!("{} \u{1f512}", label))
                                    .on_disabled_hover_text("Upgrade to Tester tier to unlock the Animator");
                            });
                            continue;
                        }

                        let resp = ui.selectable_label(is_active, label.as_str());
                        if resp.clicked() {
                            switch_to = Some(i);
                        }
                        if resp.secondary_clicked() {
                            switch_to = Some(i);
                        }
                        // Right-click context menu
                        resp.context_menu(|ui| {
                            ui.set_min_width(220.0);
                            ui.label(egui::RichText::new(label.as_str()).strong());
                            ui.separator();
                            if ui.button("\u{29C9}  Duplicate").clicked() {
                                duplicate_idx = Some(i);
                            }
                            let can_delete = num_tabs > 1;
                            if ui.add_enabled(can_delete, egui::Button::new("\u{2212}  Delete")).clicked() {
                                close_idx = Some(i);
                            }
                            ui.separator();
                            if ui.button("Previous Workspace  Ctrl+PgUp").clicked() {
                                nav_prev = true;
                            }
                            if ui.button("Next Workspace  Ctrl+PgDn").clicked() {
                                nav_next = true;
                            }
                            ui.separator();
                            let can_delete_others = num_tabs > 1;
                            if ui.add_enabled(can_delete_others, egui::Button::new("Delete Other Workspaces")).clicked() {
                                delete_others_of = Some(i);
                            }
                        });
                    }

                    // "+" button with dropdown to add a workspace
                    ui.menu_button("+", |ui| {
                        for ws in Workspace::fixed_presets() {
                            // Gate Animation workspace behind Tester tier
                            if *ws == Workspace::Animation && !can_use_animator {
                                let resp = ui.add_enabled(false, egui::Button::new(format!("Animation \u{1f512}")));
                                resp.on_disabled_hover_text("Upgrade to Tester tier to unlock the Animator");
                                continue;
                            }
                            let label = match ws {
                                Workspace::Draw => "Draw",
                                Workspace::Animation => "Animation",
                            };
                            if ui.button(label).clicked() {
                                self.workspace_tabs.push(*ws);
                                self.active_workspace = self.workspace_tabs.len() - 1;
                            }
                        }
                    });

                    // Process deferred actions
                    if let Some(idx) = switch_to {
                        self.active_workspace = idx;
                    }
                    if let Some(idx) = duplicate_idx {
                        let ws = self.workspace_tabs[idx];
                        self.workspace_tabs.insert(idx + 1, ws);
                        self.active_workspace = idx + 1;
                    }
                    if let Some(idx) = delete_others_of {
                        let ws = self.workspace_tabs[idx];
                        self.workspace_tabs = vec![ws];
                        self.active_workspace = 0;
                    }
                    if let Some(idx) = close_idx {
                        self.workspace_tabs.remove(idx);
                        if self.active_workspace >= self.workspace_tabs.len() {
                            self.active_workspace = self.workspace_tabs.len() - 1;
                        }
                    }
                    if nav_prev && self.active_workspace > 0 {
                        self.active_workspace -= 1;
                    }
                    if nav_next && self.active_workspace + 1 < self.workspace_tabs.len() {
                        self.active_workspace += 1;
                    }
                }

                // --- Center: document title ---
                if !title_text.is_empty() {
                    let available = ui.available_width();
                    let title_galley = ui.painter().layout_no_wrap(
                        title_text.clone(),
                        egui::FontId::proportional(14.0),
                        ui.visuals().text_color(),
                    );
                    let title_w = title_galley.size().x;
                    // Centre within the remaining space
                    let pad = ((available - title_w) / 2.0).max(8.0);
                    ui.add_space(pad);
                    ui.label(egui::RichText::new(&title_text).size(14.0));
                }

                // --- Right: fullscreen toggle ---
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let is_fullscreen = Self::is_browser_fullscreen();
                    let mut want_fullscreen = is_fullscreen;
                    ui.checkbox(&mut want_fullscreen, "");
                    ui.label(egui::RichText::new("Fullscreen").italics());
                    if want_fullscreen != is_fullscreen {
                        Self::toggle_browser_fullscreen(want_fullscreen);
                    }
                });
            });
        });

    }

    fn show_tab_bar(&mut self, ctx: &egui::Context) {
        let mut switch_to: Option<TabSelection> = None;
        let mut close_doc: Option<DocId> = None;
        let mut open_new = false;

        egui::TopBottomPanel::top("tab_bar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                // Home tab
                let home_selected = self.active_tab == TabSelection::Home;
                if ui.selectable_label(home_selected, "Home").clicked() {
                    switch_to = Some(TabSelection::Home);
                }

                ui.separator();

                // Document tabs
                for doc in &self.documents {
                    let is_selected = self.active_tab == TabSelection::Document(doc.id);
                    let title = doc.title();

                    ui.horizontal(|ui| {
                        if ui.selectable_label(is_selected, &title).clicked() {
                            switch_to = Some(TabSelection::Document(doc.id));
                        }
                        if ui.small_button("x").on_hover_text("Close tab").clicked() {
                            close_doc = Some(doc.id);
                        }
                    });
                }

                ui.separator();

                // "+" button to create new sprite (disabled if not logged in)
                let can_create = !self.auth.requires_login();
                if ui.add_enabled(can_create, egui::Button::new("+"))
                    .on_hover_text("New Sprite (Ctrl+N)")
                    .on_disabled_hover_text("Sign up to create sprites")
                    .clicked()
                {
                    open_new = true;
                }
            });
        });

        if let Some(tab) = switch_to {
            self.active_tab = tab;
        }
        if let Some(id) = close_doc {
            self.request_close_tab(id);
        }
        if open_new {
            self.new_sprite_dialog.open = true;
            self.probe_clipboard_image_size();
        }
    }

    fn show_document_panels(&mut self, ctx: &egui::Context) {
        // Bottom panel: Timeline with playback controls
        let mut timeline_actions = Vec::new();
        let mut toggle_play = false;
        let mut set_loop_mode: Option<LoopMode> = None;
        let mut set_frame_duration: Option<u32> = None;

        let show_timeline = self.workspace_tabs.get(self.active_workspace) == Some(&Workspace::Animation);

        // ── Status bar — always visible at very bottom ──
        // Use index-based access to allow split borrows (preview_window vs documents)
        let status_doc_idx = match self.active_tab {
            TabSelection::Document(id) => self.documents.iter().position(|d| d.id == id),
            _ => None,
        };
        if let Some(sdi) = status_doc_idx {
            egui::TopBottomPanel::bottom("status_bar")
                .exact_height(22.0)
                .show(ctx, |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let doc = &mut self.documents[sdi];

                        // Zoom controls
                        if ui.small_button("\u{2212}").on_hover_text("Zoom out").clicked() {
                            doc.canvas_view.zoom = (doc.canvas_view.zoom / 1.5).max(0.1);
                            doc.needs_recomposite = true;
                        }
                        let zoom_pct = (doc.canvas_view.zoom * 100.0).round() as u32;
                        ui.label(egui::RichText::new(format!("{}%", zoom_pct)).small());
                        if ui.small_button("+").on_hover_text("Zoom in").clicked() {
                            doc.canvas_view.zoom = (doc.canvas_view.zoom * 1.5).min(64.0);
                            doc.needs_recomposite = true;
                        }

                        ui.separator();

                        // Canvas size
                        ui.label(
                            egui::RichText::new(format!(
                                "Canvas: {}×{}",
                                doc.sprite.width(),
                                doc.sprite.height()
                            ))
                            .small(),
                        );

                        ui.separator();

                        // Tool name
                        ui.label(egui::RichText::new(format!("Tool: {}", self.active_tool.label())).small());

                        ui.separator();

                        // Layer name
                        let layer_name = doc.active_layer_id()
                            .and_then(|id| doc.sprite.get_layer(id))
                            .map(|l| l.common().name.clone())
                            .unwrap_or_else(|| "None".to_string());
                        ui.label(egui::RichText::new(format!("Layer: {}", layer_name)).small());

                        ui.separator();

                        // Frame info
                        let num_layers = doc.sprite.root_children().len();
                        if show_timeline {
                            let frame = doc.active_frame();
                            let num_frames = doc.sprite.num_frames();
                            ui.label(
                                egui::RichText::new(format!(
                                    "Frame: {}/{}",
                                    frame + 1,
                                    num_frames,
                                ))
                                .small(),
                            );
                            ui.separator();
                            ui.label(egui::RichText::new(format!("{} layers", num_layers)).small());
                        } else {
                            ui.label(
                                egui::RichText::new(format!("{} layers", num_layers))
                                    .small(),
                            );
                        }

                        ui.separator();

                        // Preview toggle
                        if ui.small_button("\u{25CE}").on_hover_text("Toggle Preview (F8)").clicked() {
                            self.preview_window.open = !self.preview_window.open;
                            self.preview_window.needs_update = true;
                        }

                        if ui.small_button("\u{2316}").on_hover_text("Center & reset zoom").clicked() {
                            doc.canvas_view.zoom = 1.0;
                            doc.canvas_view.pan_x = 0.0;
                            doc.canvas_view.pan_y = 0.0;
                            doc.needs_recomposite = true;
                        }

                        ui.separator();

                        // Zoom-to-cursor toggle
                        let ztc = &mut doc.canvas_view.zoom_to_cursor;
                        ui.checkbox(ztc, egui::RichText::new("Cursor Zoom").small())
                            .on_hover_text("Zoom towards mouse pointer (on) or canvas center (off)");

                        // Cursor position — after Cursor Zoom so it doesn't shift stable items
                        ui.separator();
                        if let Some((cx, cy)) = doc.canvas_view.last_canvas_cursor {
                            ui.label(egui::RichText::new(format!("Pos: ({}, {})", cx, cy)).small());
                        } else {
                            ui.label(egui::RichText::new("Pos: -").small());
                        }

                        // Version label — right-aligned
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let version_text = format!(
                                "v0.8.0-beta  build {}  ({})",
                                env!("GIT_COMMIT_COUNT"),
                                env!("GIT_SHORT_HASH"),
                            );
                            let tooltip = format!(
                                "Git commit date: {}\nClick to copy the version information.",
                                env!("GIT_COMMIT_DATE"),
                            );
                            let resp = ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&version_text)
                                        .small()
                                        .color(egui::Color32::from_rgb(180, 180, 180)),
                                )
                                .sense(egui::Sense::click()),
                            )
                            .on_hover_text(&tooltip);
                            if resp.clicked() {
                                ui.ctx().copy_text(version_text);
                            }
                        });
                    });
                });
        }

        // Godot plugin panel (slide-out, right side, outermost)
        let mut godot_panel_export_requested = false;
        let mut godot_project_template_export_requested = false;
        let mut godot_project_template_folder_export_requested = false;
        if self.godot_plugin_enabled {
            if self.show_plugin_panel {
                // Find active doc index for split borrows
                let gp_doc_idx = match self.active_tab {
                    TabSelection::Document(id) => self.documents.iter().position(|d| d.id == id),
                    _ => None,
                };
                if let Some(idx) = gp_doc_idx {
                    let (_before, after) = self.documents.split_at_mut(idx);
                    let (doc, _rest) = after.split_first_mut().unwrap();
                    let mut close_panel = false;

                    #[cfg(target_arch = "wasm32")]
                    let pending_io = &self.pending_io;
                    #[cfg(target_arch = "wasm32")]
                    let egui_ctx_ref = &self.egui_ctx;

                    let gp_panel_id = egui::Id::new("godot_plugin_panel");
                    let gp_frame = egui::Frame::side_top_panel(&*ctx.style())
                        // Reduce the left margin (the side facing right_panel) to shrink the gap.
                        .inner_margin(egui::Margin { left: 4, right: 8, top: 2, bottom: 2 });
                    egui::SidePanel::right("godot_plugin_panel")
                        .default_width(self.godot_panel_width)
                        .width_range(200.0..=320.0)
                        .frame(gp_frame)
                        .show(ctx, |ui| {
                            ui.horizontal(|ui| {
                                ui.strong("Godot Output");
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.small_button("\u{25B6}").on_hover_text("Close (N)").clicked() {
                                        close_panel = true;
                                    }
                                });
                            });
                            ui.separator();
                            ui.add_space(4.0);

                            let label_width = 90.0;

                            // Scene Name
                            ui.horizontal(|ui| {
                                ui.allocate_ui_with_layout(
                                    egui::vec2(label_width, ui.spacing().interact_size.y),
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| { ui.label("Scene Name:"); },
                                );
                                ui.text_edit_singleline(&mut doc.godot_panel.scene_name);
                            });

                            // Scene Type
                            ui.horizontal(|ui| {
                                ui.allocate_ui_with_layout(
                                    egui::vec2(label_width, ui.spacing().interact_size.y),
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| { ui.label("Scene Type:"); },
                                );
                                egui::ComboBox::from_id_salt("gp_scene_type")
                                    .selected_text(doc.godot_panel.scene_type.label())
                                    .show_ui(ui, |ui| {
                                        for st in yoyopix_io::GodotSceneType::ALL {
                                            ui.selectable_value(
                                                &mut doc.godot_panel.scene_type,
                                                st,
                                                st.label(),
                                            );
                                        }
                                    });
                            });

                            // Auto-set collision to None when Decoration is selected
                            if doc.godot_panel.scene_type == yoyopix_io::GodotSceneType::Decoration {
                                doc.godot_panel.collision_shape = yoyopix_io::GodotCollisionShape::None;
                            }

                            // Collision
                            let is_decoration = doc.godot_panel.scene_type == yoyopix_io::GodotSceneType::Decoration;
                            ui.horizontal(|ui| {
                                ui.allocate_ui_with_layout(
                                    egui::vec2(label_width, ui.spacing().interact_size.y),
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| { ui.label("Collision:"); },
                                );
                                ui.add_enabled_ui(!is_decoration, |ui| {
                                    egui::ComboBox::from_id_salt("gp_collision")
                                        .selected_text(doc.godot_panel.collision_shape.label())
                                        .show_ui(ui, |ui| {
                                            for cs in yoyopix_io::GodotCollisionShape::ALL {
                                                ui.selectable_value(
                                                    &mut doc.godot_panel.collision_shape,
                                                    cs,
                                                    cs.label(),
                                                );
                                            }
                                        });
                                });
                            });

                            ui.add_space(6.0);
                            ui.separator();
                            ui.add_space(4.0);

                            // Asset Output
                            ui.horizontal(|ui| {
                                ui.allocate_ui_with_layout(
                                    egui::vec2(label_width, ui.spacing().interact_size.y),
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| { ui.label("Asset Output:"); },
                                );
                                ui.add(egui::TextEdit::singleline(&mut doc.godot_panel.asset_filename)
                                    .desired_width(100.0));
                                #[cfg(target_arch = "wasm32")]
                                {
                                    let doc_id = doc.id;
                                    if ui.button("[...]").clicked() {
                                        let queue = pending_io.clone();
                                        let egui_ctx = egui_ctx_ref.clone();
                                        wasm_bindgen_futures::spawn_local(async move {
                                            match crate::web_fs::pick_directory().await {
                                                Ok((dir_handle, dir_name)) => {
                                                    queue.lock().unwrap().push(WebIoMessage::GodotPanelAssetDirPicked { doc_id, dir_handle, dir_name });
                                                    if let Some(ctx) = egui_ctx { ctx.request_repaint(); }
                                                }
                                                Err(e) => {
                                                    if !e.contains("AbortError") && !e.contains("user aborted") {
                                                        log::error!("Browse failed: {}", e);
                                                    }
                                                }
                                            }
                                        });
                                    }
                                }
                            });
                            // Show resolved asset path
                            if !doc.godot_panel.asset_dir_name.is_empty() {
                                let path = format!("{}/{}", doc.godot_panel.asset_dir_name, doc.godot_panel.asset_filename);
                                ui.horizontal(|ui| {
                                    ui.add_space(label_width + 4.0);
                                    ui.label(egui::RichText::new(path).weak().small());
                                });
                            }

                            // Scene Output
                            ui.horizontal(|ui| {
                                ui.allocate_ui_with_layout(
                                    egui::vec2(label_width, ui.spacing().interact_size.y),
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| { ui.label("Scene Output:"); },
                                );
                                ui.add(egui::TextEdit::singleline(&mut doc.godot_panel.scene_filename)
                                    .desired_width(100.0));
                                #[cfg(target_arch = "wasm32")]
                                {
                                    let doc_id = doc.id;
                                    let filename = doc.godot_panel.scene_filename.clone();
                                    if ui.button("[...]").clicked() {
                                        let queue = pending_io.clone();
                                        let egui_ctx = egui_ctx_ref.clone();
                                        wasm_bindgen_futures::spawn_local(async move {
                                            match crate::web_fs::pick_save_handle(&filename, "Godot Scene", ".tscn").await {
                                                Ok((handle, file_name)) => {
                                                    queue.lock().unwrap().push(WebIoMessage::GodotPanelSceneHandlePicked { doc_id, handle, file_name });
                                                    if let Some(ctx) = egui_ctx { ctx.request_repaint(); }
                                                }
                                                Err(e) => {
                                                    if !e.contains("AbortError") && !e.contains("user aborted") {
                                                        log::error!("Browse failed: {}", e);
                                                    }
                                                }
                                            }
                                        });
                                    }
                                }
                            });
                            // Show scene destination status
                            if !doc.godot_panel.scene_dir_name.is_empty() {
                                ui.horizontal(|ui| {
                                    ui.add_space(label_width + 4.0);
                                    ui.label(egui::RichText::new(format!("{} (destination set)", doc.godot_panel.scene_filename)).weak().small());
                                });
                            }

                            // Script Output
                            ui.horizontal(|ui| {
                                ui.allocate_ui_with_layout(
                                    egui::vec2(label_width, ui.spacing().interact_size.y),
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| { ui.label("Script Output:"); },
                                );
                                ui.add(egui::TextEdit::singleline(&mut doc.godot_panel.script_filename)
                                    .desired_width(100.0));
                                #[cfg(target_arch = "wasm32")]
                                {
                                    let doc_id = doc.id;
                                    let filename = doc.godot_panel.script_filename.clone();
                                    if ui.button("[...]").clicked() {
                                        let queue = pending_io.clone();
                                        let egui_ctx = egui_ctx_ref.clone();
                                        wasm_bindgen_futures::spawn_local(async move {
                                            match crate::web_fs::pick_save_handle(&filename, "GDScript", ".gd").await {
                                                Ok((handle, file_name)) => {
                                                    queue.lock().unwrap().push(WebIoMessage::GodotPanelScriptHandlePicked { doc_id, handle, file_name });
                                                    if let Some(ctx) = egui_ctx { ctx.request_repaint(); }
                                                }
                                                Err(e) => {
                                                    if !e.contains("AbortError") && !e.contains("user aborted") {
                                                        log::error!("Browse failed: {}", e);
                                                    }
                                                }
                                            }
                                        });
                                    }
                                }
                            });
                            // Show script destination status
                            if !doc.godot_panel.script_dir_name.is_empty() {
                                ui.horizontal(|ui| {
                                    ui.add_space(label_width + 4.0);
                                    ui.label(egui::RichText::new(format!("{} (destination set)", doc.godot_panel.script_filename)).weak().small());
                                });
                            }

                            ui.add_space(8.0);

                            // .tscn references preview
                            {
                                let res = &doc.godot_panel.resource_path;
                                let res_normalized = if res.is_empty() {
                                    "res://".to_string()
                                } else if !res.ends_with('/') {
                                    format!("{}/", res)
                                } else {
                                    res.clone()
                                };
                                let full_ref = format!("{}{}", res_normalized, doc.godot_panel.asset_filename);
                                ui.horizontal(|ui| {
                                    ui.label(egui::RichText::new(format!(".tscn refs: {}", full_ref)).weak().small());
                                });
                            }

                            ui.add_space(4.0);

                            if ui.button("Export").clicked() {
                                godot_panel_export_requested = true;
                            }

                            ui.add_space(8.0);
                            ui.separator();
                            ui.add_space(4.0);

                            // ── Project Template Section ──
                            let pt = &mut doc.godot_panel.project_template;
                            egui::CollapsingHeader::new("Project Template")
                                .default_open(false)
                                .show(ui, |ui| {
                                    let label_width = 90.0;

                                    // Project Name
                                    ui.horizontal(|ui| {
                                        ui.allocate_ui_with_layout(
                                            egui::vec2(label_width, ui.spacing().interact_size.y),
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| { ui.label("Project Name:"); },
                                        );
                                        ui.text_edit_singleline(&mut pt.project_name);
                                    });

                                    // Resolution preset
                                    let presets = yoyopix_io::GodotResolutionPreset::ALL;
                                    let res_idx = pt.resolution_preset.min(presets.len() - 1);
                                    ui.horizontal(|ui| {
                                        ui.allocate_ui_with_layout(
                                            egui::vec2(label_width, ui.spacing().interact_size.y),
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| { ui.label("Resolution:"); },
                                        );
                                        egui::ComboBox::from_id_salt("gp_pt_resolution")
                                            .selected_text(presets[res_idx].label())
                                            .show_ui(ui, |ui| {
                                                for (i, preset) in presets.iter().enumerate() {
                                                    ui.selectable_value(
                                                        &mut pt.resolution_preset,
                                                        i,
                                                        preset.label(),
                                                    );
                                                }
                                            });
                                    });

                                    // Custom width/height fields (only if Custom selected)
                                    if pt.resolution_preset == 4 {
                                        ui.horizontal(|ui| {
                                            ui.add_space(label_width + 4.0);
                                            ui.label("W:");
                                            ui.add(egui::TextEdit::singleline(&mut pt.custom_width).desired_width(50.0));
                                            ui.label("H:");
                                            ui.add(egui::TextEdit::singleline(&mut pt.custom_height).desired_width(50.0));
                                        });
                                    }

                                    // Compute effective base resolution for scale label
                                    let (base_w, base_h) = if pt.resolution_preset == 4 {
                                        (
                                            pt.custom_width.parse::<u32>().unwrap_or(320),
                                            pt.custom_height.parse::<u32>().unwrap_or(180),
                                        )
                                    } else {
                                        presets[res_idx].dimensions()
                                    };

                                    // Window Scale
                                    let scales = yoyopix_io::GodotWindowScale::ALL;
                                    let scale_idx = pt.window_scale.min(scales.len() - 1);
                                    ui.horizontal(|ui| {
                                        ui.allocate_ui_with_layout(
                                            egui::vec2(label_width, ui.spacing().interact_size.y),
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| { ui.label("Window Scale:"); },
                                        );
                                        egui::ComboBox::from_id_salt("gp_pt_scale")
                                            .selected_text(scales[scale_idx].label_with_dims(base_w, base_h))
                                            .show_ui(ui, |ui| {
                                                for (i, s) in scales.iter().enumerate() {
                                                    ui.selectable_value(
                                                        &mut pt.window_scale,
                                                        i,
                                                        s.label_with_dims(base_w, base_h),
                                                    );
                                                }
                                            });
                                    });

                                    ui.add_space(4.0);

                                    // Pixel-Perfect checkbox
                                    ui.checkbox(&mut pt.pixel_perfect, "Pixel-Perfect Rendering");
                                    if pt.pixel_perfect {
                                        ui.horizontal(|ui| {
                                            ui.add_space(16.0);
                                            ui.label(egui::RichText::new("(Nearest filter + 2D snapping)").weak().small());
                                        });
                                    }

                                    // Integer Scaling (greyed out if pixel_perfect is off)
                                    ui.add_enabled_ui(pt.pixel_perfect, |ui| {
                                        ui.checkbox(&mut pt.integer_scaling, "Integer Scaling");
                                    });

                                    // Keep Aspect
                                    ui.checkbox(&mut pt.keep_aspect, "Keep Aspect Ratio (Letterbox)");

                                    // Stretch Mode
                                    let stretch_modes = yoyopix_io::GodotStretchMode::ALL;
                                    let stretch_idx = pt.stretch_mode.min(stretch_modes.len() - 1);
                                    ui.horizontal(|ui| {
                                        ui.allocate_ui_with_layout(
                                            egui::vec2(label_width, ui.spacing().interact_size.y),
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| { ui.label("Stretch:"); },
                                        );
                                        egui::ComboBox::from_id_salt("gp_pt_stretch")
                                            .selected_text(stretch_modes[stretch_idx].label())
                                            .show_ui(ui, |ui| {
                                                for (i, sm) in stretch_modes.iter().enumerate() {
                                                    ui.selectable_value(
                                                        &mut pt.stretch_mode,
                                                        i,
                                                        sm.label(),
                                                    );
                                                }
                                            });
                                    });

                                    // Clear Color
                                    ui.horizontal(|ui| {
                                        ui.allocate_ui_with_layout(
                                            egui::vec2(label_width, ui.spacing().interact_size.y),
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| { ui.label("Clear Color:"); },
                                        );
                                        let mut color_f32 = [
                                            pt.clear_color[0] as f32 / 255.0,
                                            pt.clear_color[1] as f32 / 255.0,
                                            pt.clear_color[2] as f32 / 255.0,
                                        ];
                                        if ui.color_edit_button_rgb(&mut color_f32).changed() {
                                            pt.clear_color = [
                                                (color_f32[0] * 255.0).round() as u8,
                                                (color_f32[1] * 255.0).round() as u8,
                                                (color_f32[2] * 255.0).round() as u8,
                                            ];
                                        }
                                    });

                                    ui.add_space(6.0);
                                    ui.separator();
                                    ui.add_space(4.0);

                                    // Scene Builder
                                    ui.checkbox(&mut pt.generate_sandbox, "Generate Sandbox Scene");
                                    ui.add_enabled_ui(pt.generate_sandbox, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.add_space(16.0);
                                            ui.checkbox(&mut pt.include_camera, "Include Camera2D");
                                        });
                                        ui.horizontal(|ui| {
                                            ui.add_space(16.0);
                                            ui.checkbox(&mut pt.include_floor, "Include Floor Boundary");
                                        });
                                    });

                                    ui.add_space(8.0);

                                    if ui.button("Export Project Template (.zip)").clicked() {
                                        godot_project_template_export_requested = true;
                                    }
                                    if ui.button("Export Project Template (Folder)").clicked() {
                                        godot_project_template_folder_export_requested = true;
                                    }
                                });

                            ui.add_space(8.0);
                            ui.separator();
                            ui.add_space(4.0);

                            // ── GDScript Editor Section ──
                            egui::CollapsingHeader::new("GDScript Editor")
                                .default_open(false)
                                .show(ui, |ui| {
                                    let templates = yoyopix_io::GdScriptTemplate::ALL;
                                    let tmpl_idx = doc.godot_panel.script_template.min(templates.len() - 1);

                                    // Template dropdown + Reset button
                                    ui.horizontal(|ui| {
                                        ui.label("Template:");
                                        let prev_idx = tmpl_idx;
                                        egui::ComboBox::from_id_salt("gp_gdscript_template")
                                            .width(180.0)
                                            .selected_text(templates[tmpl_idx].label())
                                            .show_ui(ui, |ui| {
                                                let mut current_cat = "";
                                                for (i, t) in templates.iter().enumerate() {
                                                    let cat = t.category();
                                                    if cat != current_cat {
                                                        if !current_cat.is_empty() {
                                                            ui.separator();
                                                        }
                                                        ui.label(egui::RichText::new(cat).strong().small());
                                                        current_cat = cat;
                                                    }
                                                    ui.selectable_value(
                                                        &mut doc.godot_panel.script_template,
                                                        i,
                                                        t.label(),
                                                    ).on_hover_text(t.description());
                                                }
                                            });

                                        // Detect template change → regenerate editor text
                                        if doc.godot_panel.script_template != prev_idx {
                                            let cn = doc.godot_panel.scene_name
                                                .split('_')
                                                .map(|w| {
                                                    let mut c = w.chars();
                                                    match c.next() {
                                                        None => String::new(),
                                                        Some(f) => f.to_uppercase().to_string() + c.as_str(),
                                                    }
                                                })
                                                .collect::<String>();
                                            let new_idx = doc.godot_panel.script_template;
                                            doc.godot_panel.script_editor_text =
                                                yoyopix_io::generate_gdscript_template(templates[new_idx], &cn);
                                        }

                                        if ui.button("Reset").on_hover_text("Re-generate from selected template").clicked() {
                                            let cn = doc.godot_panel.scene_name
                                                .split('_')
                                                .map(|w| {
                                                    let mut c = w.chars();
                                                    match c.next() {
                                                        None => String::new(),
                                                        Some(f) => f.to_uppercase().to_string() + c.as_str(),
                                                    }
                                                })
                                                .collect::<String>();
                                            let idx = doc.godot_panel.script_template;
                                            doc.godot_panel.script_editor_text =
                                                yoyopix_io::generate_gdscript_template(templates[idx], &cn);
                                        }
                                    });

                                    // Description tooltip
                                    ui.horizontal(|ui| {
                                        ui.add_space(4.0);
                                        ui.label(egui::RichText::new(templates[doc.godot_panel.script_template.min(templates.len() - 1)].description()).weak().small().italics());
                                    });

                                    ui.add_space(4.0);

                                    // Multi-line text editor with line numbers (monospace, scrollable)
                                    let gd_source = &mut doc.godot_panel.script_editor_text;
                                    let gd_line_count = gd_source.lines().count().max(1);
                                    egui::ScrollArea::both()
                                        .id_salt("gdscript_editor_scroll")
                                        .max_height(300.0)
                                        .show(ui, |ui| {
                                            ui.horizontal_top(|ui| {
                                                // Line number gutter
                                                let digits = format!("{}", gd_line_count).len().max(2);
                                                let gutter_width = digits as f32 * 8.0 + 12.0;
                                                ui.vertical(|ui| {
                                                    ui.set_min_width(gutter_width);
                                                    ui.set_max_width(gutter_width);
                                                    let mut line_nums = String::new();
                                                    for i in 1..=gd_line_count {
                                                        if i > 1 { line_nums.push('\n'); }
                                                        line_nums.push_str(&format!("{:>width$}", i, width = digits));
                                                    }
                                                    ui.add(
                                                        egui::Label::new(
                                                            egui::RichText::new(&line_nums)
                                                                .monospace()
                                                                .color(egui::Color32::from_rgb(100, 100, 120))
                                                        ).wrap_mode(egui::TextWrapMode::Extend)
                                                    );
                                                });

                                                // Code editor
                                                let output = egui::TextEdit::multiline(gd_source)
                                                    .id(ui.id().with("gdscript_code_edit"))
                                                    .font(egui::TextStyle::Monospace)
                                                    .desired_width(f32::INFINITY)
                                                    .desired_rows(15)
                                                    .code_editor()
                                                    .show(ui);

                                                // Clipboard handling for WASM
                                                if output.response.has_focus() {
                                                    if let Some(cursor_range) = output.cursor_range {
                                                        let start = cursor_range.primary.index.min(cursor_range.secondary.index);
                                                        let end = cursor_range.primary.index.max(cursor_range.secondary.index);
                                                        let has_selection = start != end;
                                                        let ctrl = ui.input(|i| i.modifiers.ctrl || i.modifiers.command);

                                                        if ctrl && ui.input(|i| i.key_pressed(egui::Key::C)) && has_selection {
                                                            let selected = gd_source.get(start..end).unwrap_or("").to_string();
                                                            ui.output_mut(|o| o.commands.push(egui::OutputCommand::CopyText(selected)));
                                                        }
                                                        if ctrl && ui.input(|i| i.key_pressed(egui::Key::X)) && has_selection {
                                                            let selected = gd_source.get(start..end).unwrap_or("").to_string();
                                                            ui.output_mut(|o| o.commands.push(egui::OutputCommand::CopyText(selected)));
                                                            gd_source.drain(start..end);
                                                        }

                                                        let pasted = ui.input(|i| i.events.iter().find_map(|e| {
                                                            if let egui::Event::Paste(text) = e { Some(text.clone()) } else { None }
                                                        }));
                                                        let async_pasted = self.shader_editor.pending_paste.lock().unwrap().take();
                                                        let pasted = pasted.or(async_pasted);
                                                        if let Some(ref text) = pasted {
                                                            if has_selection {
                                                                gd_source.replace_range(start..end, text);
                                                            } else {
                                                                gd_source.insert_str(start, text);
                                                            }
                                                        }

                                                        // Async clipboard fallback for paste
                                                        #[cfg(target_arch = "wasm32")]
                                                        if ctrl && ui.input(|i| i.key_pressed(egui::Key::V)) && pasted.is_none() {
                                                            let pending = self.shader_editor.pending_paste.clone();
                                                            let ctx_clone = ui.ctx().clone();
                                                            wasm_bindgen_futures::spawn_local(async move {
                                                                match crate::web_clipboard::read_clipboard_text().await {
                                                                    Ok(Some(text)) => {
                                                                        *pending.lock().unwrap() = Some(text);
                                                                        ctx_clone.request_repaint();
                                                                    }
                                                                    Ok(None) => {}
                                                                    Err(e) => log::warn!("Clipboard read failed: {}", e),
                                                                }
                                                            });
                                                        }
                                                    }
                                                }
                                            });
                                        });
                                });
                        });

                    if close_panel {
                        self.show_plugin_panel = false;
                    }

                    // Pin godot panel width to prevent content-driven expansion
                    // (monospace font makes text wider and can push the panel out).
                    let gp_resize_id = gp_panel_id.with("__resize");
                    if let Some(state) = egui::containers::panel::PanelState::load(ctx, gp_panel_id) {
                        let current_w = state.rect.width();
                        if ctx.is_being_dragged(gp_resize_id) {
                            self.godot_panel_width = current_w;
                        } else if (current_w - self.godot_panel_width).abs() > 0.5 {
                            let mut rect = state.rect;
                            rect.min.x = rect.max.x - self.godot_panel_width;
                            ctx.data_mut(|d| d.insert_persisted(gp_panel_id,
                                egui::containers::panel::PanelState { rect }));
                        }
                    }
                }
            } else {
                // Small toggle arrow tab when panel is closed but plugin is enabled
                let has_doc = matches!(self.active_tab, TabSelection::Document(_));
                if has_doc {
                    egui::SidePanel::right("godot_toggle_tab")
                        .exact_width(16.0)
                        .resizable(false)
                        .frame(egui::Frame::none().inner_margin(egui::Margin::ZERO))
                        .show(ctx, |ui| {
                            let rect = ui.available_rect_before_wrap();
                            let response = ui.allocate_rect(rect, egui::Sense::click());
                            if response.clicked() {
                                self.show_plugin_panel = true;
                            }
                            let center = rect.center();
                            ui.painter().text(
                                center,
                                egui::Align2::CENTER_CENTER,
                                "\u{25C0}",
                                egui::FontId::proportional(12.0),
                                if response.hovered() {
                                    ui.visuals().strong_text_color()
                                } else {
                                    ui.visuals().weak_text_color()
                                },
                            );
                            if response.hovered() {
                                response.on_hover_text("Godot Output (N)");
                            }
                        });
                }
            }
        }

        // Right side panel: Color bar + Layers + CRT settings
        let mut layer_actions = Vec::new();
        let mut palette_actions = Vec::new();
        let mut tileset_action: Option<TilesetAction> = None;

        // Right panel needs split borrows: color_bar (global) + doc fields
        // We use a doc_idx approach to split the borrow
        let doc_idx = match self.active_tab {
            TabSelection::Document(id) => self.documents.iter().position(|d| d.id == id),
            _ => None,
        };
        if let Some(idx) = doc_idx {
            let (_docs_before, docs_after) = self.documents.split_at_mut(idx);
            let (doc, _docs_rest) = docs_after.split_first_mut().unwrap();
            let color_bar = &mut self.color_bar;
            let lps = &mut self.layer_panel_state;
            let tps = &mut self.tileset_panel_state;

            let right_panel_width = &mut self.right_panel_width;
            let layers_panel_height = &mut self.layers_panel_height;
            let show_tileset_sidebar = &mut self.show_tileset_sidebar;
            let panel_id = egui::Id::new("right_panel");

            let active_layer_id = doc.sprite.active_layer_id();
            let active_is_tilemap = active_layer_id
                .and_then(|id| doc.sprite.get_layer(id))
                .map_or(false, |l| matches!(l, yoyopix_core::Layer::Tilemap(_)));
            // Disable stamp mode when switching away from tilemap layers
            if !active_is_tilemap {
                *show_tileset_sidebar = false;
            }

            // Pre-extract tileset ref for tile swatch info (avoids borrow conflicts inside closure)
            let tileset_id_for_swatch = if *show_tileset_sidebar && active_is_tilemap {
                active_layer_id
                    .and_then(|id| doc.sprite.get_layer(id))
                    .and_then(|l| match l {
                        yoyopix_core::Layer::Tilemap(tm) => Some(tm.tileset_id),
                        _ => None,
                    })
            } else {
                None
            };

            let rp_frame = egui::Frame::side_top_panel(&*ctx.style())
                // Reduce the right margin (the side facing godot_plugin_panel) to shrink the gap.
                .inner_margin(egui::Margin { left: 8, right: 4, top: 2, bottom: 2 });
            egui::SidePanel::right("right_panel")
                .default_width(*right_panel_width)
                .width_range(150.0..=400.0)
                .frame(rp_frame)
                .show(ctx, |ui: &mut egui::Ui| {
                    // ── Bottom: layer toolbar buttons (anchored, fixed) ──
                    egui::TopBottomPanel::bottom("layer_action_bar")
                        .frame(egui::Frame::none())
                        .show_inside(ui, |ui| {
                            let mut toolbar_actions = layer_action_toolbar(ui, &doc.sprite, lps);
                            layer_actions.append(&mut toolbar_actions);
                        });

                    // ── Bottom: layers panel with custom drag handle at top ──
                    // Clamp every frame: layers panel must leave room for the Colors section
                    // AND at least 3 palette swatch rows. The color wheel is square and fills
                    // the panel width, so its height drives the Colors section minimum.
                    let color_wheel_h = (*right_panel_width - 16.0).clamp(100.0, 300.0);
                    let colors_section_min = color_wheel_h + 130.0; // wheel + FG/BG + alpha bar + controls
                    let palette_min = 22.0 + 3.0 * 24.0 + 7.0 + 25.0 + 10.0; // heading + 3 rows + drag handle + edit row + spacing
                    let min_central_h = colors_section_min + palette_min;
                    let max_layers_h = (ui.available_height() - min_central_h).max(80.0);
                    *layers_panel_height = layers_panel_height.min(max_layers_h);
                    egui::TopBottomPanel::bottom("layers_inner")
                        .exact_height(*layers_panel_height)
                        .show_inside(ui, |ui| {
                            // Drag handle strip — hover over this line to resize
                            let avail_w = ui.available_width();
                            let handle_h = 7.0;
                            let (handle_rect, handle_resp) = ui.allocate_exact_size(
                                egui::vec2(avail_w, handle_h),
                                egui::Sense::drag(),
                            );
                            let is_active = handle_resp.hovered() || handle_resp.dragged();
                            ui.painter().rect_filled(
                                handle_rect,
                                0.0,
                                if is_active { egui::Color32::from_gray(65) } else { egui::Color32::from_gray(42) },
                            );
                            // Five dots centered as grip indicator
                            let cy = handle_rect.center().y;
                            let cx = handle_rect.center().x;
                            let dot_color = if is_active { egui::Color32::from_gray(170) } else { egui::Color32::from_gray(100) };
                            for dx in [-8.0_f32, -4.0, 0.0, 4.0, 8.0] {
                                ui.painter().circle_filled(egui::pos2(cx + dx, cy), 1.3, dot_color);
                            }
                            if is_active {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
                            }
                            if handle_resp.dragged() {
                                // Dragging up (negative dy) makes the layers panel taller
                                *layers_panel_height -= handle_resp.drag_delta().y;
                                *layers_panel_height = layers_panel_height.clamp(80.0, 600.0);
                            }
                            layer_actions.append(&mut layer_panel(ui, &doc.sprite, lps));
                        });

                    // ── Bottom: tileset (only when tilemap layer active) ──
                    if active_is_tilemap {
                        egui::TopBottomPanel::bottom("tileset_inner")
                            .resizable(false)
                            .show_inside(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.strong("Tileset");
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        let label = if *show_tileset_sidebar { "\u{1f4cc} Stamp" } else { "Stamp" };
                                        if ui.selectable_label(*show_tileset_sidebar, label).clicked() {
                                            *show_tileset_sidebar = !*show_tileset_sidebar;
                                        }
                                    });
                                });
                                tileset_action = tileset_panel(ctx, ui, &doc.sprite, &mut doc.primary_tile, &mut doc.secondary_tile, tps);

                                // Auto-enter stamp mode when selecting a tile > 0 from the tileset
                                if let Some(TilesetAction::SelectTilePrimary(idx)) = &tileset_action {
                                    if *idx > 0 {
                                        *show_tileset_sidebar = true;
                                    }
                                }
                            });
                    }

                    // ── Colors + Palette (colors section is its own resizable top panel inside) ──
                    let tile_swatch_info = tileset_id_for_swatch.and_then(|ts_id| {
                        doc.sprite.get_tileset(ts_id).map(|ts| TileSwatchInfo {
                            primary_tile: doc.primary_tile,
                            secondary_tile: doc.secondary_tile,
                            tileset: ts,
                            tile_textures: &tps.tile_textures,
                        })
                    });
                    let mut tile_swap_requested = false;
                    palette_actions = color_bar_panel(ui, color_bar, doc.sprite.palette(), tile_swatch_info, &mut tile_swap_requested, &mut self.shade_ramp);
                    if tile_swap_requested {
                        std::mem::swap(&mut doc.primary_tile, &mut doc.secondary_tile);
                    }
                });

            // Prevent content-driven panel width growth.
            // egui stores Frame's response rect as panel width, which can exceed
            // the allocated width if content overflows. Pin it back to our tracked
            // width unless the user is actively dragging the resize handle.
            let resize_id = panel_id.with("__resize");
            if let Some(state) = egui::containers::panel::PanelState::load(ctx, panel_id) {
                let current_w = state.rect.width();
                if ctx.is_being_dragged(resize_id) {
                    // User is dragging the resize handle — accept the new width
                    *right_panel_width = current_w;
                } else if (current_w - *right_panel_width).abs() > 0.5 {
                    // Mouse is up and width drifted — pin it back
                    let mut rect = state.rect;
                    rect.min.x = rect.max.x - *right_panel_width;
                    ctx.data_mut(|d| d.insert_persisted(panel_id,
                        egui::containers::panel::PanelState { rect }));
                }
            }
        }

        if show_timeline {
        if let Some(doc) = self.active_doc_mut() {
            egui::TopBottomPanel::bottom("timeline")
                .default_height(160.0)
                .resizable(true)
                .show(ctx, |ui| {
                    // ── Playback controls bar (top) ──
                    ui.horizontal(|ui| {
                        let play_label = if doc.playback.playing { "⏸ Pause" } else { "▶ Play" };
                        if ui.button(play_label).on_hover_text("Enter").clicked() {
                            toggle_play = true;
                        }
                        if ui.button("⏹ Stop").clicked() {
                            doc.stop_playback();
                        }

                        ui.separator();

                        // Show which tag is constraining playback (if any).
                        if let Some(tag_id) = doc.playback.active_tag {
                            if let Some(tag) = doc.sprite.tags().iter().find(|t| t.id == tag_id) {
                                let label = format!("🏷 {}", tag.name);
                                ui.label(egui::RichText::new(label)
                                    .color(egui::Color32::from_rgb(192, 192, 100)));
                                ui.separator();
                            }
                        }

                        ui.label("Loop:");
                        let current_mode = doc.playback.loop_mode;
                        if ui.selectable_label(current_mode == LoopMode::Forward, "→").clicked() {
                            set_loop_mode = Some(LoopMode::Forward);
                        }
                        if ui.selectable_label(current_mode == LoopMode::Reverse, "←").clicked() {
                            set_loop_mode = Some(LoopMode::Reverse);
                        }
                        if ui.selectable_label(current_mode == LoopMode::PingPong, "↔").clicked() {
                            set_loop_mode = Some(LoopMode::PingPong);
                        }

                        ui.separator();

                        let frame = doc.active_frame();
                        let mut duration = doc.sprite.frame_data(frame)
                            .map(|fd| fd.duration_ms)
                            .unwrap_or(100);
                        ui.label("Duration:");
                        if ui.add(egui::DragValue::new(&mut duration)
                            .range(10..=10000)
                            .suffix("ms")
                            .speed(5)).changed()
                        {
                            set_frame_duration = Some(duration);
                        }

                        ui.separator();

                        let mut os = doc.onion_skin.enabled;
                        if ui.checkbox(&mut os, "Onion").on_hover_text("F3").changed() {
                            doc.onion_skin.enabled = os;
                            doc.needs_recomposite = true;
                        }
                        if doc.onion_skin.enabled {
                            let mut frames_back = doc.onion_skin.frames_back as i32;
                            ui.label("Back:");
                            if ui.add(egui::DragValue::new(&mut frames_back).range(0..=8).speed(0.1)).changed() {
                                doc.onion_skin.frames_back = frames_back.max(0) as u32;
                                doc.needs_recomposite = true;
                            }
                            let mut frames_forward = doc.onion_skin.frames_forward as i32;
                            ui.label("Fwd:");
                            if ui.add(egui::DragValue::new(&mut frames_forward).range(0..=8).speed(0.1)).changed() {
                                doc.onion_skin.frames_forward = frames_forward.max(0) as u32;
                                doc.needs_recomposite = true;
                            }
                        }
                    });

                    ui.separator();

                    // ── Timeline grid (fills remaining space) ──
                    doc.timeline_state.has_cel_clipboard = doc.cel_clipboard.is_some();
                    timeline_actions = timeline_panel(ui, &doc.sprite, &mut doc.timeline_state);
                });
        }

        if toggle_play {
            if let Some(doc) = self.active_doc_mut() { doc.toggle_playback(); }
        }
        if let Some(mode) = set_loop_mode {
            if let Some(doc) = self.active_doc_mut() { doc.playback.loop_mode = mode; }
        }
        if let Some(dur) = set_frame_duration {
            if let Some(doc) = self.active_doc_mut() {
                let frame = doc.active_frame();
                if let Some(fd) = doc.sprite.frame_data_mut(frame) { fd.duration_ms = dur; }
            }
        }
        // Show tag dialog (may be open from frame header or tag bar interaction)
        if let Some(doc) = self.active_doc_mut() {
            let num_frames = doc.sprite.num_frames();
            let tag_actions = show_tag_dialog(ctx, &mut doc.timeline_state, num_frames);
            timeline_actions.extend(tag_actions);
        }
        if let Some(doc) = self.active_doc_mut() {
            doc.process_timeline_actions(timeline_actions);
        }
        } // end if show_timeline

        // Tool options bar (thin horizontal strip below tab bar)
        let mut tool_options_action: Option<ToolOptionsAction> = None;
        let mut reference_action: Option<crate::panels::reference_inspector::ReferenceAction> = None;
        {
            let active_tool = self.active_tool;
            let doc_idx_for_bar = match self.active_tab {
                TabSelection::Document(id) => self.documents.iter().position(|d| d.id == id),
                _ => None,
            };
            let text_editing_active = doc_idx_for_bar
                .map_or(false, |idx| self.documents[idx].text_state.is_some());
            // If the active layer is a live-capture Reference layer, the tool
            // options bar area is taken over by the Reference Inspector instead.
            let show_reference_inspector = doc_idx_for_bar.map_or(false, |idx| {
                let doc = &self.documents[idx];
                doc.active_layer_id()
                    .and_then(|lid| doc.sprite.get_layer(lid))
                    .map_or(false, |l| l.is_reference())
            });
            if show_reference_inspector {
                // Gather canvas dims + mutably borrow the reference layer; render inspector.
                if let Some(idx) = doc_idx_for_bar {
                    let doc = &mut self.documents[idx];
                    let canvas_w = doc.sprite.width();
                    let canvas_h = doc.sprite.height();
                    if let Some(lid) = doc.active_layer_id() {
                        if let Some(yoyopix_core::Layer::Reference(r)) = doc.sprite.get_layer_mut(lid) {
                            egui::TopBottomPanel::top("tool_options")
                                .exact_height(28.0)
                                .show(ctx, |ui| {
                                    reference_action =
                                        crate::panels::reference_inspector::reference_inspector_bar(
                                            ui, r, canvas_w, canvas_h,
                                            &mut self.reference_anchor,
                                        );
                                });
                        }
                    }
                }
            } else {
            // Compute transform_state, tile_edit_mode, and stamp_flip from the active document
            let (transform_state, tile_edit_mode_ref, stamp_flip_ref, crop_state_ref) = if let Some(idx) = doc_idx_for_bar {
                let doc = &mut self.documents[idx];
                // Compute read-only values before taking any mutable borrows
                let is_tilemap_layer = doc.active_layer_id()
                    .and_then(|lid| doc.sprite.get_layer(lid))
                    .map_or(false, |l| matches!(l, yoyopix_core::Layer::Tilemap(_)));
                let is_square_tile = doc.active_layer_id()
                    .and_then(|lid| doc.sprite.get_layer(lid))
                    .and_then(|l| match l {
                        Layer::Tilemap(tm) => doc.sprite.get_tileset(tm.tileset_id),
                        _ => None,
                    })
                    .map_or(false, |tset| tset.tile_width == tset.tile_height);
                let is_tilemap_pixel_mode = !self.show_tileset_sidebar && is_tilemap_layer;
                let is_tilemap_stamp_mode = self.show_tileset_sidebar && is_tilemap_layer;
                // Auto-init crop state when crop tool is first selected
                if active_tool == ActiveTool::Crop && doc.crop_state.is_none() {
                    doc.enter_crop();
                }
                // Now take mutable borrows
                let ts = doc.transform.as_mut();
                let tem = if is_tilemap_pixel_mode { Some(&mut doc.tile_edit_mode) } else { None };
                let sf = if is_tilemap_stamp_mode {
                    let primary = doc.primary_tile;
                    Some((doc.tile_flips.entry(primary).or_default(), is_square_tile))
                } else {
                    None
                };
                let cs = doc.crop_state.as_mut();
                (ts, tem, sf, cs)
            } else {
                (None, None, None, None)
            };

            egui::TopBottomPanel::top("tool_options")
                .exact_height(28.0)
                .show(ctx, |ui| {
                    tool_options_action = tool_options_bar(
                        ui, active_tool,
                        &mut self.brush_size, &mut self.brush_shape,
                        &mut self.pixel_perfect, &mut self.ink_type,
                        &mut self.ink_same_in_all_tools,
                        &mut self.gradient_shape, &mut self.dither_pattern,
                        &mut self.fill_settings,
                        &mut self.spray_density, &mut self.marquee_mode,
                        &mut self.symmetry,
                        transform_state,
                        &mut self.font_manager, &mut self.text_settings,
                        &mut self.selection_mode,
                        tile_edit_mode_ref,
                        stamp_flip_ref,
                        &mut self.blur_strength, &mut self.jumble_intensity,
                        crop_state_ref,
                        &mut self.clone_aligned, self.clone_source,
                        &mut self.show_character_panel,
                        text_editing_active,
                        &mut self.shade_ramp,
                    );
                    // When "Same in all Tools" is re-enabled, discard per-tool overrides
                    if self.ink_same_in_all_tools {
                        self.per_tool_ink.clear();
                    }
                });
            } // end else (normal tool options branch)
        }

        // Process reference inspector actions
        if let Some(ra) = reference_action {
            let anchor = self.reference_anchor;
            if let Some(doc) = self.active_doc_mut() {
                let canvas_w = doc.sprite.width();
                let canvas_h = doc.sprite.height();
                use crate::panels::reference_inspector::{
                    apply_fit_to_canvas, ReferenceAction,
                };
                if let Some(lid) = doc.active_layer_id() {
                    match ra {
                        ReferenceAction::Changed => {}
                        ReferenceAction::FitToCanvas => {
                            if let Some(yoyopix_core::Layer::Reference(r)) =
                                doc.sprite.get_layer_mut(lid)
                            {
                                apply_fit_to_canvas(r, canvas_w, canvas_h, anchor);
                            }
                        }
                        ReferenceAction::Freeze => {
                            // Grab the freshest live frame (if any), otherwise
                            // use whatever is already cached.
                            #[cfg(target_arch = "wasm32")]
                            let frozen_img: Option<yoyopix_core::Image> = {
                                let (crop_x, crop_y, crop_w, crop_h) =
                                    if let Some(yoyopix_core::Layer::Reference(r)) =
                                        doc.sprite.get_layer(lid)
                                    {
                                        (r.crop_x, r.crop_y, r.crop_w, r.crop_h)
                                    } else {
                                        (0, 0, 0, 0)
                                    };
                                let _ = crate::web_capture::tick(crop_x, crop_y, crop_w, crop_h);
                                match (crate::web_capture::cached_dims(), crate::web_capture::cached_rgba()) {
                                    (Some((w, h)), Some(rgba))
                                        if rgba.len() >= (w as usize) * (h as usize) * 4 =>
                                    {
                                        Some(yoyopix_core::Image::from_rgba_data(w, h, rgba))
                                    }
                                    _ => None,
                                }
                            };
                            #[cfg(not(target_arch = "wasm32"))]
                            let frozen_img: Option<yoyopix_core::Image> = None;

                            if let Some(yoyopix_core::Layer::Reference(r)) =
                                doc.sprite.get_layer_mut(lid)
                            {
                                if let Some(img) = frozen_img {
                                    r.frozen_frame = Some(img);
                                }
                            }
                        }
                        ReferenceAction::Unfreeze => {
                            if let Some(yoyopix_core::Layer::Reference(r)) =
                                doc.sprite.get_layer_mut(lid)
                            {
                                r.frozen_frame = None;
                            }
                        }
                        ReferenceAction::Snapshot => {
                            snapshot_reference_to_image_layer(doc, lid);
                        }
                    }
                }
                doc.needs_recomposite = true;
            }
        }

        // Process tool options actions
        if let Some(toa) = tool_options_action {
            match toa {
                ToolOptionsAction::ConfirmTransform => {
                    if let Some(doc) = self.active_doc_mut() { doc.confirm_transform(); }
                }
                ToolOptionsAction::CancelTransform => {
                    if let Some(doc) = self.active_doc_mut() { doc.cancel_transform(); }
                }
                ToolOptionsAction::FlipHorizontal => {
                    if let Some(doc) = self.active_doc_mut() { doc.transform_flip_h(); }
                }
                ToolOptionsAction::FlipVertical => {
                    if let Some(doc) = self.active_doc_mut() { doc.transform_flip_v(); }
                }
                ToolOptionsAction::NudgeTransform(dx, dy) => {
                    if let Some(doc) = self.active_doc_mut() {
                        if let Some(ref mut ts) = doc.transform {
                            ts.current_transform.translate(dx, dy);
                        }
                        doc.needs_recomposite = true;
                    }
                }
                ToolOptionsAction::TransformChanged => {
                    if let Some(doc) = self.active_doc_mut() {
                        doc.needs_recomposite = true;
                    }
                }
                ToolOptionsAction::TextSettingsChanged => {
                    // Re-rasterize the active text preview with new settings
                    self.rerasterize_text_preview();
                }
                ToolOptionsAction::ConfirmText => {
                    let fg = self.color_bar.fg_rgba();
                    if let Some(doc) = self.active_doc_mut() {
                        doc.commit_text(fg);
                    }
                }
                ToolOptionsAction::CancelText => {
                    if let Some(doc) = self.active_doc_mut() {
                        doc.cancel_text();
                    }
                }
                ToolOptionsAction::ConfirmCrop => {
                    if let Some(doc) = self.active_doc_mut() { doc.confirm_crop(); }
                    self.active_tool = ActiveTool::Move;
                }
                ToolOptionsAction::CancelCrop => {
                    if let Some(doc) = self.active_doc_mut() { doc.cancel_crop(); }
                    self.active_tool = ActiveTool::Move;
                }
                ToolOptionsAction::LoadExternalFont => {
                    #[cfg(target_arch = "wasm32")]
                    {
                        let queue = self.pending_io.clone();
                        let ctx_clone = ctx.clone();
                        wasm_bindgen_futures::spawn_local(async move {
                            match crate::web_fs::pick_and_open_filtered(
                                "Font files",
                                &[".ttf", ".otf"],
                            )
                            .await
                            {
                                Ok((bytes, file_name)) => {
                                    queue.lock().unwrap().push(WebIoMessage::FontLoaded {
                                        data: bytes,
                                        file_name,
                                    });
                                    ctx_clone.request_repaint();
                                }
                                Err(_) => {}
                            }
                        });
                    }
                }
            }
        }

        // Left side panel: Toolbar
        let tool_before_toolbar = self.active_tool;
        egui::SidePanel::left("toolbar")
            .default_width(48.0)
            .show(ctx, |ui| {
                toolbar_panel(
                    ui,
                    &mut self.active_tool,
                    &mut self.marquee_mode,
                    &mut self.lasso_mode,
                    &mut self.draw_mode,
                    &mut self.fill_mode,
                    &mut self.line_mode,
                    &mut self.shape_mode,
                    &mut self.contour_mode,
                    &mut self.blur_mode,
                );
            });
        // Auto-commit/cancel text when switching away from Text tool via toolbar click
        // Auto-cancel crop when toolbar changes away from Crop
        if tool_before_toolbar == ActiveTool::Crop && self.active_tool != ActiveTool::Crop {
            if let Some(doc) = self.active_doc_mut() {
                doc.cancel_crop();
            }
        }
        if tool_before_toolbar == ActiveTool::Text && self.active_tool != ActiveTool::Text {
            let fg = self.color_bar.fg_rgba();
            if let Some(doc) = self.active_doc_mut() {
                if doc.text_state.is_some() {
                    doc.commit_text(fg);
                }
            }
        }

        // Handle Godot plugin panel export request
        if godot_panel_export_requested {
            self.execute_godot_panel_export();
        }

        // Handle Godot project template export request
        if godot_project_template_export_requested {
            self.execute_godot_project_template_export();
        }
        if godot_project_template_folder_export_requested {
            self.execute_godot_project_template_folder_export();
        }

        // Show the group-from-layers dialog (if open)
        layer_actions.append(&mut show_group_from_layers_dialog(ctx, &mut self.layer_panel_state));

        // Extract app-level layer actions before passing to document
        let mut trigger_quick_export = false;
        let mut trigger_export_as = false;
        layer_actions.retain(|action| {
            match action {
                LayerAction::QuickExportPng => { trigger_quick_export = true; false }
                LayerAction::ExportAs => { trigger_export_as = true; false }
                LayerAction::CopyLayers(_) | LayerAction::PasteLayers => false, // handled below
                LayerAction::AddTilemap => {
                    // Count existing tilemap layers to generate name
                    if let Some(doc) = self.active_doc() {
                        let tm_count = doc.sprite.layer_order().iter()
                            .filter(|id| matches!(doc.sprite.get_layer(**id), Some(yoyopix_core::Layer::Tilemap(_))))
                            .count();
                        self.new_tilemap_dialog.name = format!("Tilemap {}", tm_count + 1);
                    }
                    self.new_tilemap_dialog.open = true;
                    false
                }
                LayerAction::ConvertToTilemap(id) => {
                    self.convert_tilemap_dialog.source_layer_id = *id;
                    self.convert_tilemap_dialog.open = true;
                    false
                }
                _ => true,
            }
        });

        // Handle text layer editing actions before passing to document
        {
            let mut remaining_actions = Vec::new();
            for action in layer_actions {
                match action {
                    crate::panels::layer_panel::LayerAction::EditTextLayer(lid) => {
                        if let Some(doc) = self.active_doc_mut() {
                            doc.start_text_layer_edit(lid);
                        }
                        self.sync_text_settings_from_active_layer();
                        self.rerasterize_text_preview();
                        self.active_tool = ActiveTool::Text;
                    }
                    crate::panels::layer_panel::LayerAction::ConvertReferenceToImage(lid) => {
                        #[cfg(target_arch = "wasm32")]
                        if let Some(doc) = self.active_doc_mut() {
                            snapshot_reference_to_image_layer(doc, lid);
                            doc.sprite.remove_layer(lid);
                            doc.needs_recomposite = true;
                            doc.dirty = true;
                        }
                        #[cfg(not(target_arch = "wasm32"))]
                        let _ = lid;
                    }
                    crate::panels::layer_panel::LayerAction::ReconnectReferenceLayer(_lid) => {
                        // Re-open the OS picker; the existing layer will be re-attached
                        // to the new stream when `take_queued_attach` fires on the next
                        // update tick. (take_queued_attach prefers existing ref layers.)
                        // We don't stop() here — if the user cancels the picker, the
                        // previous stream (if any) should keep running.
                        #[cfg(target_arch = "wasm32")]
                        {
                            let ctx_clone = ctx.clone();
                            wasm_bindgen_futures::spawn_local(async move {
                                match crate::web_capture::pick_source().await {
                                    Ok(info) => {
                                        crate::web_capture::queue_attach(info.width, info.height);
                                        ctx_clone.request_repaint();
                                    }
                                    Err(e) if e == "cancelled" => {
                                        web_sys::console::log_1(
                                            &"[capture] reconnect cancelled".into(),
                                        );
                                    }
                                    Err(e) => {
                                        web_sys::console::error_1(
                                            &format!("[capture] reconnect error: {}", e).into(),
                                        );
                                    }
                                }
                            });
                        }
                    }
                    other => remaining_actions.push(other),
                }
            }
            let mut active_tool = self.active_tool;
            if let Some(doc) = self.active_doc_mut() {
                doc.process_layer_actions(remaining_actions, &mut active_tool);
            }
            self.active_tool = active_tool;
        }
        // Sync layer panel selection with the sprite's active layer
        if let Some(doc) = self.active_doc() {
            if let Some(active_id) = doc.sprite.active_layer_id() {
                if !self.layer_panel_state.selected_layers.contains(&active_id) {
                    self.layer_panel_state.selected_layers = vec![active_id];
                }
            }
        }

        // Handle app-level layer actions
        if trigger_quick_export {
            self.do_quick_export_png();
        }
        if trigger_export_as {
            self.export_dialog.open = true;
        }
        self.process_palette_actions(palette_actions);

        // Handle tileset actions
        if let Some(ta) = tileset_action {
            if let Some(doc) = self.active_doc_mut() {
                match ta {
                    TilesetAction::SelectTilePrimary(idx) => {
                        doc.primary_tile = idx;
                    }
                    TilesetAction::SelectTileSecondary(idx) => {
                        doc.secondary_tile = idx;
                    }
                    TilesetAction::AddTile => {
                        let color_mode = doc.sprite.color_mode();
                        if let Some(layer_id) = doc.sprite.active_layer_id() {
                            if let Some(yoyopix_core::Layer::Tilemap(tm)) = doc.sprite.get_layer(layer_id) {
                                let ts_id = tm.tileset_id;
                                if let Some(ts) = doc.sprite.get_tileset_mut(ts_id) {
                                    let tw = ts.tile_width;
                                    let th = ts.tile_height;
                                    let tile_img = Image::new(tw, th, color_mode);
                                    ts.add_tile(tile_img);
                                    doc.dirty = true;
                                }
                            }
                        }
                    }
                    TilesetAction::RemoveTile(idx) => {
                        if let Some(layer_id) = doc.sprite.active_layer_id() {
                            if let Some(yoyopix_core::Layer::Tilemap(tm)) = doc.sprite.get_layer(layer_id) {
                                let ts_id = tm.tileset_id;
                                if let Some(ts) = doc.sprite.get_tileset_mut(ts_id) {
                                    ts.remove_tile(idx);
                                    let count = ts.tile_count();
                                    if doc.primary_tile >= count && count > 0 {
                                        doc.primary_tile = count - 1;
                                    }
                                    if doc.secondary_tile >= count && count > 0 {
                                        doc.secondary_tile = count - 1;
                                    }
                                    doc.dirty = true;
                                }
                            }
                        }
                    }
                    TilesetAction::RemoveMultipleTiles(indices) => {
                        if let Some(layer_id) = doc.sprite.active_layer_id() {
                            if let Some(yoyopix_core::Layer::Tilemap(tm)) = doc.sprite.get_layer(layer_id) {
                                let ts_id = tm.tileset_id;
                                if let Some(ts) = doc.sprite.get_tileset_mut(ts_id) {
                                    // Remove in reverse order to preserve indices
                                    for &idx in indices.iter().rev() {
                                        ts.remove_tile(idx);
                                    }
                                    let count = ts.tile_count();
                                    if doc.primary_tile >= count && count > 0 {
                                        doc.primary_tile = count - 1;
                                    }
                                    if doc.secondary_tile >= count && count > 0 {
                                        doc.secondary_tile = count - 1;
                                    }
                                    doc.dirty = true;
                                }
                            }
                        }
                    }
                }
            }
        }

        // Populate text layer raster caches before rendering
        {
            let doc = match self.active_tab {
                TabSelection::Document(id) => self.documents.iter_mut().find(|d| d.id == id),
                _ => None,
            };
            if let Some(doc) = doc {
                if doc.needs_recomposite {
                    doc.populate_text_layer_caches(&self.font_manager);
                }
            }
        }

        // Central panel: Canvas
        // We need to gather data then call canvas_panel
        let active_tool = self.active_tool;
        let fg_color = self.color_bar.fg_rgba();
        let gradient_shape = self.gradient_shape;
        let dither_pattern = self.dither_pattern;
        let bg_color = self.color_bar.bg_rgba();
        let symmetry = self.symmetry;
        let brush_size = self.brush_size;
        let brush_shape = self.brush_shape;
        let mut sel_mode = self.selection_mode;
        let show_tileset_sidebar = self.show_tileset_sidebar;

        let mut canvas_action: Option<CanvasAction> = None;
        let display_settings = CanvasDisplaySettings::from_preferences(&self.preferences);
        let clone_source_copy = self.clone_source;
        let clone_first_dest_copy = self.clone_first_dest;
        let fill_tolerance = self.fill_settings.tolerance;
        let fill_contiguous = self.fill_settings.contiguous;
        let fill_four_connected = self.fill_settings.connectivity == PixelConnectivity::FourConnected;

        let bp_settings = if self.show_brush_preview {
            self.preferences.brush_preview_settings()
        } else {
            BrushPreviewSettings { mode: BrushPreviewMode::None, color: false, transparency: false }
        };
        let shade_ramp_snapshot = self.shade_ramp.clone();

        // Build custom uniform data before borrowing doc mutably
        let custom_uniforms = {
            let doc_ref = match self.active_tab {
                TabSelection::Document(id) => self.documents.iter().find(|d| d.id == id),
                _ => None,
            };
            if let Some(d) = doc_ref {
                if self.shader_editor.custom_uniforms_active && d.crt_enabled {
                    let time = d.crt_params.time;
                    let fc = d.crt_params.frame_count;
                    let res = [d.sprite.width() as f32, d.sprite.height() as f32];
                    let accum = self.shader_editor.build_uniform_data(
                        crate::panels::shader_editor::ShaderTab::Accumulate, time, fc, res,
                    );
                    let blur = self.shader_editor.build_uniform_data(
                        crate::panels::shader_editor::ShaderTab::Blur, time, fc, res,
                    );
                    let final_p = self.shader_editor.build_uniform_data(
                        crate::panels::shader_editor::ShaderTab::Final, time, fc, res,
                    );
                    match (accum, blur, final_p) {
                        (Some(a), Some(b), Some(f)) => {
                            let b2 = b.clone();
                            Some(crate::panels::canvas_callback::CustomUniformData {
                                accum: a, blur_h: b, blur_v: b2, final_pass: f,
                            })
                        }
                        _ => None,
                    }
                } else { None }
            } else { None }
        };

        if let Some(doc) = self.active_doc_mut() {
            let current_frame = doc.active_frame();
            let active_layer = doc.active_layer_id();
            let onion_skin = doc.onion_skin.clone();
            let tiled_mode = doc.tiled_mode;
            let crt_enabled = doc.crt_enabled;
            let crt_params = doc.crt_params;
            // Ensure tilemap scratch surface exists when in tilemap pixel-draw mode
            // (palette sidebar active on a tilemap layer)
            let is_tilemap_pixel_mode = !show_tileset_sidebar && active_layer.and_then(|lid| doc.sprite.get_layer(lid))
                .map_or(false, |l| matches!(l, yoyopix_core::Layer::Tilemap(_)));
            if is_tilemap_pixel_mode && doc.tilemap_scratch.is_none() {
                doc.create_tilemap_scratch();
            } else if !is_tilemap_pixel_mode && doc.tilemap_scratch.is_some() {
                // Left tilemap pixel mode — discard scratch without applying
                doc.tilemap_scratch = None;
                doc.tilemap_scratch_original = None;
            }

            let selection_ref = doc.selection.as_ref();
            let primary_tile = doc.primary_tile;
            let secondary_tile = doc.secondary_tile;
            let primary_flip = doc.tile_flip(primary_tile);
            let secondary_flip = doc.tile_flip(secondary_tile);
            let show_pixel_grid = doc.show_pixel_grid;
            let resize_preview = if doc.show_resize_canvas_dialog {
                Some((doc.resize_canvas_width, doc.resize_canvas_height, doc.resize_canvas_anchor))
            } else {
                None
            };

            egui::CentralPanel::default().show(ctx, |ui| {
                canvas_action = canvas_panel(
                    ctx, ui, &doc.sprite, &mut doc.canvas_view, &mut doc.tool_loop,
                    &mut doc.tool_loops_mirror, &mut doc.bg_tool_loop,
                    &mut doc.bg_tool_loops_mirror, current_frame, fg_color, bg_color,
                    &mut doc.needs_recomposite, &mut doc.canvas_texture, active_tool,
                    &mut doc.stroke_finished, &mut doc.bg_stroke_finished,
                    active_layer, &onion_skin, symmetry, tiled_mode,
                    selection_ref, crt_enabled, &crt_params, primary_tile, secondary_tile, primary_flip, secondary_flip, show_pixel_grid,
                    show_tileset_sidebar, brush_size, brush_shape,
                    &mut doc.transform,
                    &mut doc.text_state,
                    resize_preview,
                    &mut sel_mode,
                    &mut doc.tilemap_scratch,
                    gradient_shape, dither_pattern,
                    fill_tolerance, fill_contiguous, fill_four_connected,
                    &mut doc.crop_state,
                    &display_settings,
                    clone_source_copy,
                    clone_first_dest_copy,
                    &bp_settings,
                    custom_uniforms,
                    &shade_ramp_snapshot,
                    &mut doc.pre_stroke_snapshot,
                );
            });
        }
        self.selection_mode = sel_mode;

        let had_canvas_action = canvas_action.is_some();
        if let Some(ca) = canvas_action {
            // Auto-commit any active text editing when a non-text canvas action fires
            let is_text_action = matches!(ca,
                CanvasAction::TextClick(_, _) | CanvasAction::TextDragStart(_, _) |
                CanvasAction::TextDrag(_, _) | CanvasAction::TextDragStop
            );
            if !is_text_action {
                let fg = self.color_bar.fg_rgba();
                if let Some(doc) = self.active_doc_mut() {
                    if doc.text_state.is_some() {
                        doc.commit_text(fg);
                    }
                }
            }
            match ca {
                CanvasAction::FloodFill(x, y) => {
                    let fg = self.color_bar.fg_rgba();
                    let tol = self.fill_settings.tolerance;
                    let contiguous = self.fill_settings.contiguous;
                    let four_c = self.fill_settings.connectivity == PixelConnectivity::FourConnected;
                    let grid = if self.fill_settings.stop_at_grid {
                        self.active_doc().map(|d| (d.grid_cell_width, d.grid_cell_height))
                    } else { None };
                    let refer_vis = self.fill_settings.refer_visible;
                    if let Some(doc) = self.active_doc_mut() {
                        doc.do_flood_fill(x, y, fg, tol, contiguous, four_c, grid, refer_vis);
                    }
                }
                CanvasAction::Eyedropper(x, y) => self.do_eyedropper(x, y),
                CanvasAction::Gradient(x1, y1, x2, y2) => {
                    let tol = self.fill_settings.tolerance;
                    let contiguous = self.fill_settings.contiguous;
                    let four_c = self.fill_settings.connectivity == PixelConnectivity::FourConnected;
                    let grid = if self.fill_settings.stop_at_grid {
                        self.active_doc().map(|d| (d.grid_cell_width, d.grid_cell_height))
                    } else { None };
                    let refer_vis = self.fill_settings.refer_visible;
                    if let Some(doc) = self.active_doc_mut() {
                        doc.do_gradient(x1, y1, x2, y2, fg_color, bg_color, gradient_shape, dither_pattern, tol, contiguous, four_c, grid, refer_vis);
                    }
                }
                CanvasAction::GradientBg(x1, y1, x2, y2) => {
                    let tol = self.fill_settings.tolerance;
                    let contiguous = self.fill_settings.contiguous;
                    let four_c = self.fill_settings.connectivity == PixelConnectivity::FourConnected;
                    let grid = if self.fill_settings.stop_at_grid {
                        self.active_doc().map(|d| (d.grid_cell_width, d.grid_cell_height))
                    } else { None };
                    let refer_vis = self.fill_settings.refer_visible;
                    if let Some(doc) = self.active_doc_mut() {
                        // Swapped: bg as primary color, fg as secondary
                        doc.do_gradient(x1, y1, x2, y2, bg_color, fg_color, gradient_shape, dither_pattern, tol, contiguous, four_c, grid, refer_vis);
                    }
                }
                CanvasAction::RectSelect(x1, y1, x2, y2, mode) => {
                    if let Some(doc) = self.active_doc_mut() {
                        if x1 == x2 && y1 == y2 && mode == SelectionMode::Replace {
                            // Single-pixel click in Replace mode: deselect
                            doc.selection = None;
                            doc.needs_recomposite = true;
                        } else {
                            doc.do_rect_select(x1, y1, x2, y2, mode);
                        }
                    }
                }
                CanvasAction::EllipseSelect(x1, y1, x2, y2, mode) => {
                    if let Some(doc) = self.active_doc_mut() {
                        if x1 == x2 && y1 == y2 && mode == SelectionMode::Replace {
                            doc.selection = None;
                            doc.needs_recomposite = true;
                        } else {
                            doc.do_ellipse_select(x1, y1, x2, y2, mode);
                        }
                    }
                }
                CanvasAction::MagicWand(x, y, mode) => {
                    let tol = self.fill_settings.tolerance;
                    let contiguous = self.fill_settings.contiguous;
                    let four_c = self.fill_settings.connectivity == PixelConnectivity::FourConnected;
                    let grid = if self.fill_settings.stop_at_grid {
                        self.active_doc().map(|d| (d.grid_cell_width, d.grid_cell_height))
                    } else { None };
                    let refer_vis = self.fill_settings.refer_visible;
                    if let Some(doc) = self.active_doc_mut() {
                        doc.do_magic_wand(x, y, mode, tol, contiguous, four_c, grid, refer_vis);
                    }
                }
                CanvasAction::LassoSelect(vertices, mode) => {
                    if let Some(doc) = self.active_doc_mut() {
                        doc.do_lasso_select(&vertices, mode);
                    }
                }
                CanvasAction::TilePlace(x, y, tile) => {
                    if let Some(doc) = self.active_doc_mut() { doc.do_tile_place(x, y, tile); }
                }
                CanvasAction::TilePlaceBatch(cells, tile) => {
                    if let Some(doc) = self.active_doc_mut() { doc.do_tile_place_batch(&cells, tile); }
                }
                CanvasAction::TileFloodFill(gx, gy, tile) => {
                    if let Some(doc) = self.active_doc_mut() { doc.do_tile_flood_fill(gx, gy, tile); }
                }
                CanvasAction::TileEyedropper(gx, gy) => {
                    if let Some(doc) = self.active_doc_mut() {
                        if let Some(raw) = doc.tile_at_grid_raw(gx, gy) {
                            let idx = tile_index(raw);
                            doc.primary_tile = idx;
                            doc.tile_flips.insert(idx, tile_flags(raw));
                        }
                    }
                }
                CanvasAction::TileEyedropperSecondary(gx, gy) => {
                    if let Some(doc) = self.active_doc_mut() {
                        if let Some(raw) = doc.tile_at_grid_raw(gx, gy) {
                            let idx = tile_index(raw);
                            doc.secondary_tile = idx;
                            doc.tile_flips.insert(idx, tile_flags(raw));
                        }
                    }
                }
                CanvasAction::FloodFillBg(x, y) => {
                    let bg = self.color_bar.bg_rgba();
                    let tol = self.fill_settings.tolerance;
                    let contiguous = self.fill_settings.contiguous;
                    let four_c = self.fill_settings.connectivity == PixelConnectivity::FourConnected;
                    let grid = if self.fill_settings.stop_at_grid {
                        self.active_doc().map(|d| (d.grid_cell_width, d.grid_cell_height))
                    } else { None };
                    let refer_vis = self.fill_settings.refer_visible;
                    if let Some(doc) = self.active_doc_mut() {
                        doc.do_flood_fill(x, y, bg, tol, contiguous, four_c, grid, refer_vis);
                    }
                }
                CanvasAction::EyedropperBg(x, y) => self.do_eyedropper_bg(x, y),
                CanvasAction::SetCloneSource(x, y) => {
                    self.clone_source = Some(yoyopix_core::Point::new(x, y));
                    self.clone_first_dest = None; // reset for next stroke
                }
                CanvasAction::MoveContent(dx, dy) => {
                    if let Some(doc) = self.active_doc_mut() {
                        doc.canvas_view.move_preview_offset = None;
                        doc.do_move_content(dx, dy);
                    }
                }
                CanvasAction::RotateTextLayer(new_rot) => {
                    if let Some(doc) = self.active_doc_mut() {
                        if let Some(lid) = doc.active_layer_id() {
                            let old_layer = doc.sprite.get_layer(lid).cloned();
                            if let Some(Layer::Text(ref mut tl)) = doc.sprite.get_layer_mut(lid) {
                                tl.rotation_deg = new_rot;
                                tl.invalidate_cache();
                            }
                            if let (Some(old), Some(new)) = (old_layer, doc.sprite.get_layer(lid).cloned()) {
                                doc.push_undo(crate::document::UndoEntry::TextEdit {
                                    layer_id: lid,
                                    old_layer: old,
                                    new_layer: new,
                                });
                            }
                            doc.needs_recomposite = true;
                            doc.dirty = true;
                        }
                    }
                }
                CanvasAction::MoveTextLayer(dx, dy) => {
                    if let Some(doc) = self.active_doc_mut() {
                        doc.canvas_view.move_preview_offset = None;
                        if let Some(lid) = doc.active_layer_id() {
                            // Snapshot for undo
                            let old_layer = doc.sprite.get_layer(lid).cloned();
                            if let Some(Layer::Text(ref mut tl)) = doc.sprite.get_layer_mut(lid) {
                                tl.position_x += dx;
                                tl.position_y += dy;
                                tl.invalidate_cache();
                            }
                            // Record undo
                            if let (Some(old), Some(new)) = (old_layer, doc.sprite.get_layer(lid).cloned()) {
                                doc.push_undo(crate::document::UndoEntry::TextEdit {
                                    layer_id: lid,
                                    old_layer: old,
                                    new_layer: new,
                                });
                            }
                            doc.needs_recomposite = true;
                            doc.dirty = true;
                        }
                    }
                }
                CanvasAction::MoveReferenceLayer(dx, dy) => {
                    if let Some(doc) = self.active_doc_mut() {
                        doc.canvas_view.move_preview_offset = None;
                        if let Some(lid) = doc.active_layer_id() {
                            if let Some(Layer::Reference(ref mut r)) =
                                doc.sprite.get_layer_mut(lid)
                            {
                                r.pos_x += dx;
                                r.pos_y += dy;
                            }
                            doc.needs_recomposite = true;
                            // Reference layers never participate in undo or in the
                            // dirty flag — they're transient overlays.
                        }
                    }
                }
                CanvasAction::TextClick(x, y) => {
                    let fg = self.color_bar.fg_rgba();
                    let font_name = self.font_manager.selected_font_name().to_string();
                    let font_data = self.font_manager.selected_font_data().map(|d| d.to_vec());
                    let font_size = self.text_settings.font_size;
                    let bold = self.text_settings.bold;
                    let italic = self.text_settings.italic;
                    let fill_mode = self.text_settings.fill_mode;
                    let stroke_width = self.text_settings.stroke_width;
                    let alignment = self.text_settings.alignment;
                    let letter_spacing = self.text_settings.letter_spacing;
                    let line_height_multiplier = self.text_settings.line_height_multiplier;
                    let anti_aliasing = self.text_settings.anti_aliasing;
                    let box_width = self.text_settings.box_width;
                    let vertical_align = self.text_settings.vertical_align;
                    let settings = TextToolSettings {
                        font_size, bold, italic, fill_mode, stroke_width,
                        alignment, letter_spacing, line_height_multiplier, anti_aliasing,
                        box_width, vertical_align,
                    };
                    if let Some(doc) = self.active_doc_mut() {
                        // Check if click is inside existing text box (cursor repositioning)
                        let mut handled_as_cursor_reposition = false;
                        if let Some(ref mut ts) = doc.text_state {
                            if let Some(ref preview) = ts.preview_image {
                                let pw = preview.width() as i32;
                                let ph = preview.height() as i32;
                                if x >= ts.position_x && x < ts.position_x + pw
                                    && y >= ts.position_y && y < ts.position_y + ph
                                {
                                    // Click is inside text box — reposition cursor
                                    let click_local_x = (x - ts.position_x) as f32;
                                    let click_local_y = (y - ts.position_y) as f32;
                                    if let Some(ref data) = font_data {
                                        if let Some(layout) = crate::font_manager::compute_text_layout(
                                            data, &ts.text, font_size, letter_spacing,
                                            line_height_multiplier, alignment, fill_mode, stroke_width,
                                            box_width, vertical_align,
                                        ) {
                                            ts.cursor_pos = crate::font_manager::hit_test_text(
                                                &layout, &ts.text, click_local_x, click_local_y,
                                            );
                                            let (cx, cy_top, cy_bottom) = crate::font_manager::cursor_position_in_layout(
                                                &layout, &ts.text, ts.cursor_pos,
                                            );
                                            ts.cursor_render_x = cx;
                                            ts.cursor_render_y_top = cy_top;
                                            ts.cursor_render_y_bottom = cy_bottom;
                                            handled_as_cursor_reposition = true;
                                        }
                                    }
                                }
                            }
                        }
                        if !handled_as_cursor_reposition {
                            // Commit any active text editing first
                            if doc.text_state.is_some() {
                                doc.commit_text(fg);
                            }

                            // Hit-test existing text layers
                            let mut hit_layer: Option<LayerId> = None;
                            for &lid in doc.sprite.layer_order().iter().rev() {
                                if let Some(Layer::Text(tl)) = doc.sprite.get_layer(lid) {
                                    if !tl.common.visible { continue; }
                                    if let Some(ref img) = tl.cached_image {
                                        if x >= tl.position_x && x < tl.position_x + img.width() as i32
                                            && y >= tl.position_y && y < tl.position_y + img.height() as i32
                                        {
                                            hit_layer = Some(lid);
                                            break;
                                        }
                                    }
                                }
                            }

                            if let Some(hit_lid) = hit_layer {
                                // Edit the existing text layer
                                doc.start_text_layer_edit(hit_lid);
                                self.sync_text_settings_from_active_layer();
                                self.rerasterize_text_preview();
                                self.active_tool = ActiveTool::Text;
                            } else {
                                // Create a new text layer editing session
                                doc.start_text(x, y, &font_name, &settings);
                            }
                        }
                    }
                }
                CanvasAction::TextDragStart(x, y) => {
                    if let Some(doc) = self.active_doc_mut() {
                        if let Some(ref mut ts) = doc.text_state {
                            ts.dragging = true;
                            ts.drag_start_position = Some((ts.position_x, ts.position_y));
                            // Store the canvas position where drag started
                            ts.drag_start_screen = None;
                            // Use canvas coords for simpler math
                            let _ = (x, y);
                            // We'll compute delta from successive TextDrag events
                            ts.drag_start_position = Some((x, y));
                        }
                    }
                }
                CanvasAction::TextDrag(x, y) => {
                    if let Some(doc) = self.active_doc_mut() {
                        if let Some(ref mut ts) = doc.text_state {
                            if ts.dragging {
                                if let Some((start_x, start_y)) = ts.drag_start_position {
                                    let dx = x - start_x;
                                    let dy = y - start_y;
                                    ts.position_x += dx;
                                    ts.position_y += dy;
                                    ts.drag_start_position = Some((x, y));
                                    doc.needs_recomposite = true;
                                }
                            }
                        }
                    }
                }
                CanvasAction::TextDragStop => {
                    if let Some(doc) = self.active_doc_mut() {
                        if let Some(ref mut ts) = doc.text_state {
                            ts.dragging = false;
                            ts.drag_start_position = None;
                            ts.drag_start_screen = None;
                        }
                    }
                }
                CanvasAction::ConfirmTransform => {
                    if let Some(doc) = self.active_doc_mut() {
                        doc.confirm_transform();
                    }
                }
                CanvasAction::EnterTransform => {
                    if let Some(doc) = self.active_doc_mut() {
                        doc.enter_transform();
                    }
                }
            }
        }

        // Close color picker dialog on canvas interaction
        if had_canvas_action && self.color_bar.picker_dialog.is_some() {
            self.color_bar.confirm_dialog();
        }
    }

    /// Sync global text_settings and font_manager selection from the active text layer's stored values.
    /// Called when entering edit mode on an existing TextLayer.
    fn sync_text_settings_from_active_layer(&mut self) {
        let ts_data = self.active_doc().and_then(|doc| {
            doc.text_state.as_ref().map(|ts| {
                (ts.font_name.clone(), ts.font_size, ts.bold, ts.italic,
                 ts.fill_mode, ts.stroke_width, ts.alignment, ts.letter_spacing,
                 ts.line_height_multiplier, ts.anti_aliasing, ts.box_width, ts.vertical_align)
            })
        });
        if let Some((font_name, font_size, bold, italic, fill_mode, stroke_width,
                      alignment, letter_spacing, lh_mult, aa, box_w, v_align)) = ts_data {
            self.text_settings.font_size = font_size;
            self.text_settings.bold = bold;
            self.text_settings.italic = italic;
            self.text_settings.fill_mode = fill_mode;
            self.text_settings.stroke_width = stroke_width;
            self.text_settings.alignment = alignment;
            self.text_settings.letter_spacing = letter_spacing;
            self.text_settings.line_height_multiplier = lh_mult;
            self.text_settings.anti_aliasing = aa;
            self.text_settings.box_width = box_w;
            self.text_settings.vertical_align = v_align;
            // Select the matching font in font_manager
            if let Some(idx) = self.font_manager.fonts.iter().position(|f| f.name == font_name) {
                self.font_manager.selected_font_idx = idx;
            }
        }
    }

    /// Re-rasterize the active text preview (e.g., after typing or changing font settings).
    fn rerasterize_text_preview(&mut self) {
        let fg = self.color_bar.fg_rgba();
        let font_data = self.font_manager.selected_font_data().map(|d| d.to_vec());
        let font_size = self.text_settings.font_size;
        let fill_mode = self.text_settings.fill_mode;
        let stroke_width = self.text_settings.stroke_width;
        let bold = self.text_settings.bold;
        let italic = self.text_settings.italic;
        let alignment = self.text_settings.alignment;
        let letter_spacing = self.text_settings.letter_spacing;
        let line_height_multiplier = self.text_settings.line_height_multiplier;
        let anti_aliasing = self.text_settings.anti_aliasing;
        let box_width = self.text_settings.box_width;
        let vertical_align = self.text_settings.vertical_align;
        if let Some(doc) = self.active_doc_mut() {
            if let Some(ref mut ts) = doc.text_state {
                if let Some(ref data) = font_data {
                    ts.preview_image = crate::font_manager::rasterize_text(
                        data,
                        &ts.text,
                        font_size,
                        fg,
                        fill_mode,
                        stroke_width,
                        bold,
                        italic,
                        alignment,
                        letter_spacing,
                        line_height_multiplier,
                        anti_aliasing,
                        box_width,
                        vertical_align,
                    );
                    // Update cached cursor render position
                    if let Some(layout) = crate::font_manager::compute_text_layout(
                        data, &ts.text, font_size, letter_spacing,
                        line_height_multiplier, alignment, fill_mode, stroke_width,
                        box_width, vertical_align,
                    ) {
                        let (cx, cy_top, cy_bottom) = crate::font_manager::cursor_position_in_layout(
                            &layout, &ts.text, ts.cursor_pos,
                        );
                        ts.cursor_render_x = cx;
                        ts.cursor_render_y_top = cy_top;
                        ts.cursor_render_y_bottom = cy_bottom;
                    }
                } else {
                    ts.preview_image = None;
                }
                ts.preview_dirty = true;
                doc.needs_recomposite = true;
            }
        }
    }

    /// Update just the cursor render position (without re-rasterizing text).
    fn update_text_cursor_position(&mut self) {
        let font_data = self.font_manager.selected_font_data().map(|d| d.to_vec());
        let font_size = self.text_settings.font_size;
        let letter_spacing = self.text_settings.letter_spacing;
        let line_height_multiplier = self.text_settings.line_height_multiplier;
        let alignment = self.text_settings.alignment;
        let fill_mode = self.text_settings.fill_mode;
        let stroke_width = self.text_settings.stroke_width;
        let box_width = self.text_settings.box_width;
        let vertical_align = self.text_settings.vertical_align;
        if let Some(doc) = self.active_doc_mut() {
            if let Some(ref mut ts) = doc.text_state {
                if let Some(ref data) = font_data {
                    if let Some(layout) = crate::font_manager::compute_text_layout(
                        data, &ts.text, font_size, letter_spacing,
                        line_height_multiplier, alignment, fill_mode, stroke_width,
                        box_width, vertical_align,
                    ) {
                        let (cx, cy_top, cy_bottom) = crate::font_manager::cursor_position_in_layout(
                            &layout, &ts.text, ts.cursor_pos,
                        );
                        ts.cursor_render_x = cx;
                        ts.cursor_render_y_top = cy_top;
                        ts.cursor_render_y_bottom = cy_bottom;
                    }
                }
            }
        }
    }
}

enum EditMenuAction {
    CopyPixels,
    CutPixels,
    PastePixels,
    GrabBrush,
    ClearBrush,
    PasteFromBrowserClipboard,
}

enum AppAction {
    Undo,
    Redo,
    FileNew,
    FileOpen,
    FileSave,
    FileSaveAs,
    CloseTab,
    SelectTool(ActiveTool),
    SelectMarquee,
    ToggleMarqueeMode,
    SwapColors,
    TogglePlayback,
    ToggleOnionSkin,
    ToggleTiledMode,
    ToggleCrt,
    ToggleShaderEditor,
    TogglePreviewWindow,
    ToggleHideOtherLayers,
    TogglePixelGrid,
    SelectAll,
    Deselect,
    Reselect,
    InvertSelection,
    Copy,
    Cut,
    Paste,
    PasteFromClipboard,
    NudgeMove(i32, i32),
    EnterTransform,
    ConfirmTransform,
    CancelTransformAndDeselect,
    DiscardTransform,
    TransformFlipH,
    TransformFlipV,
    DeleteSelection,
    NudgeTransform(f32, f32),
    ExportAs,
    ExportSpriteSheet,
    OpenPreferences,
    OpenKeyboardShortcuts,
    PrevWorkspace,
    NextWorkspace,
    BrushSizeDecrease,
    BrushSizeIncrease,
    TileFlipH,
    TileFlipV,
    TileFlipD,
    ConfirmCrop,
    CancelCrop,
}

// ── Godot GDScript stub generator ─────────────────────────────────────

// ── Mock JWT for testing (desktop only, before backend exists) ────────

/// Create a fake JWT for local testing.  The payload is real JSON but the
/// signature is bogus — this is only used in mock mode on non-WASM targets.
/// On WASM, real API calls are made via `web_api.rs` instead.
#[cfg(not(target_arch = "wasm32"))]
fn create_mock_jwt(email: &str, tier: &str) -> String {
    // Header: {"alg":"HS256","typ":"JWT"}
    let header = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9";

    // Payload: {"sub":"<email>","tier":"<tier>","exp":<now + 30 days>}
    #[cfg(target_arch = "wasm32")]
    let exp = (js_sys::Date::now() / 1000.0) as u64 + 30 * 24 * 60 * 60;
    #[cfg(not(target_arch = "wasm32"))]
    let exp: u64 = 9999999999;

    let payload_json = format!(
        r#"{{"sub":"{}","tier":"{}","exp":{}}}"#,
        email, tier, exp
    );
    let payload = base64url_encode(payload_json.as_bytes());

    // Fake signature
    let sig = "mock_signature";

    format!("{}.{}.{}", header, payload, sig)
}

/// Base64url encode (URL-safe, no padding).
#[cfg(not(target_arch = "wasm32"))]
fn base64url_encode(data: &[u8]) -> String {
    const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut result = String::with_capacity((data.len() + 2) / 3 * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        result.push(CHARS[((triple >> 18) & 0x3F) as usize] as char);
        result.push(CHARS[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            result.push(CHARS[((triple >> 6) & 0x3F) as usize] as char);
        }
        if chunk.len() > 2 {
            result.push(CHARS[(triple & 0x3F) as usize] as char);
        }
    }
    // Convert to URL-safe and strip padding
    result.replace('+', "-").replace('/', "_").trim_end_matches('=').to_string()
}
