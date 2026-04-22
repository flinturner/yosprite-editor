mod context;
mod curve;
mod lasso;
mod overlays;
mod polygon;
mod standby;
pub(crate) mod tile_stamp;
mod transform;

use egui;
use yoyopix_core::{Point, Rgba, Sprite, FrameIndex, Layer, LayerId, BlendMode, Selection, render_transformed, TileFlipFlags, tile_index, tile_flags, LayerStyle};
use yoyopix_core::layer_style_render::{self, RenderedEffect};
use eframe::egui_wgpu;
use yoyopix_render::CrtParams;
use yoyopix_tools::ToolLoop;
use crate::panels::toolbar::{ActiveTool, BrushShape, SymmetryMode, SelectionMode, GradientShape, DitherPattern, paint_eyedropper_icon};
use crate::panels::canvas_callback::CrtPaintCallback;
use crate::document::{TransformState, ResizeAnchor};

static HAND_CURSOR_PNG: &[u8] = include_bytes!("../../../../../assets/icons/hand.png");

/// Load (or retrieve cached) hand cursor texture.
fn hand_cursor_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let id = egui::Id::new("hand_cursor_tex");
    // Check if already cached
    if let Some(tex) = ctx.data_mut(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return Some(tex);
    }
    // Decode and cache
    let image = image::load_from_memory(HAND_CURSOR_PNG).ok()?;
    let rgba = image.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    let pixels = rgba.into_raw();
    let color_image = egui::ColorImage::from_rgba_unmultiplied(size, &pixels);
    let tex = ctx.load_texture("hand_cursor", color_image, egui::TextureOptions::NEAREST);
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    Some(tex)
}

/// Get or create a cached texture for a tile preview image, with optional flip flags.
fn tile_preview_texture(
    ctx: &egui::Context,
    tileset: &yoyopix_core::Tileset,
    idx: usize,
    flags: TileFlipFlags,
) -> Option<egui::TextureHandle> {
    if idx == 0 { return None; }
    let tile_img = tileset.get_tile(idx)?;
    let w = tile_img.width() as usize;
    let h = tile_img.height() as usize;
    if w == 0 || h == 0 { return None; }

    let cache_id = egui::Id::new("tile_preview_tex")
        .with(idx)
        .with(flags.flip_h)
        .with(flags.flip_v)
        .with(flags.flip_d);
    if let Some(tex) = ctx.data_mut(|d| d.get_temp::<egui::TextureHandle>(cache_id)) {
        return Some(tex);
    }

    let (out_w, out_h) = if flags.flip_d && w == h { (h, w) } else { (w, h) };
    let pixels: Vec<egui::Color32> = (0..out_h)
        .flat_map(|y| (0..out_w).map(move |x| {
            let mut sx = x;
            let mut sy = y;
            if flags.flip_d && w == h { std::mem::swap(&mut sx, &mut sy); }
            if flags.flip_h { sx = w - 1 - sx; }
            if flags.flip_v { sy = h - 1 - sy; }
            let c = tile_img.get_pixel_rgba(sx as u32, sy as u32);
            egui::Color32::from_rgba_unmultiplied(c.r, c.g, c.b, c.a)
        }))
        .collect();

    let color_image = egui::ColorImage { size: [out_w, out_h], source_size: egui::vec2(out_w as f32, out_h as f32), pixels };
    let tex = ctx.load_texture(
        format!("tile_preview_{}_{}{}{}", idx,
            if flags.flip_h { "h" } else { "" },
            if flags.flip_v { "v" } else { "" },
            if flags.flip_d { "d" } else { "" }),
        color_image,
        egui::TextureOptions::NEAREST,
    );
    ctx.data_mut(|d| d.insert_temp(cache_id, tex.clone()));
    Some(tex)
}

/// Actions that the canvas panel requests from the app.
pub enum CanvasAction {
    FloodFill(i32, i32),
    Eyedropper(i32, i32),
    /// Gradient from (x1,y1) to (x2,y2)
    Gradient(i32, i32, i32, i32),
    /// Gradient with swapped colors (right-click)
    GradientBg(i32, i32, i32, i32),
    /// Rectangle selection from (x1,y1) to (x2,y2) with mode
    RectSelect(i32, i32, i32, i32, SelectionMode),
    /// Ellipse selection from (x1,y1) to (x2,y2) with mode
    EllipseSelect(i32, i32, i32, i32, SelectionMode),
    /// Magic wand selection at point with mode
    MagicWand(i32, i32, SelectionMode),
    /// Place a tile at canvas position (screen coords will be converted to grid)
    TilePlace(i32, i32, usize),
    /// Right-click flood fill with BG color
    FloodFillBg(i32, i32),
    /// Right-click eyedropper (picks into BG color)
    EyedropperBg(i32, i32),
    /// Move content by (dx, dy) delta
    MoveContent(i32, i32),
    /// Move text layer by (dx, dy) delta (updates position directly)
    MoveTextLayer(i32, i32),
    /// Move the active Reference (live-capture) layer by (dx, dy) delta
    MoveReferenceLayer(i32, i32),
    /// Rotate text layer to absolute angle (degrees)
    RotateTextLayer(f32),
    /// Text tool: click to place or reposition
    TextClick(i32, i32),
    /// Text tool: drag to move text box
    TextDragStart(i32, i32),
    TextDrag(i32, i32),
    TextDragStop,
    /// Auto-confirm transform (e.g. clicking outside the box with a selection tool)
    ConfirmTransform,
    /// Enter transform mode (click inside existing selection)
    EnterTransform,
    /// Batch tile placement: vec of (gx, gy) grid cells + tile index.
    TilePlaceBatch(Vec<(i32, i32)>, usize),
    /// Flood fill on tile grid at (gx, gy) with tile_index.
    TileFloodFill(i32, i32, usize),
    /// Tile eyedropper: pick tile at grid cell (gx, gy) -> set primary_tile.
    TileEyedropper(i32, i32),
    /// Tile eyedropper (right-click): pick tile -> set secondary_tile.
    TileEyedropperSecondary(i32, i32),
    /// Lasso selection from a closed polygon path with mode.
    LassoSelect(Vec<(i32, i32)>, SelectionMode),
    /// Clone Stamp: Alt+Click to set clone source point (canvas coords).
    SetCloneSource(i32, i32),
}

/// Onion skin settings for animation preview.
#[derive(Clone)]
pub struct OnionSkinSettings {
    pub enabled: bool,
    pub frames_back: u32,
    pub frames_forward: u32,
    pub opacity_base: f32,
    pub opacity_falloff: f32,
    pub tint_past: egui::Color32,
    pub tint_future: egui::Color32,
}

impl Default for OnionSkinSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            frames_back: 2,
            frames_forward: 2,
            opacity_base: 0.5,
            opacity_falloff: 0.3,
            tint_past: egui::Color32::from_rgb(255, 100, 100),   // Red tint for past
            tint_future: egui::Color32::from_rgb(100, 100, 255), // Blue tint for future
        }
    }
}

/// View state for the canvas panel (zoom, pan, etc.)
/// Tracks the phase of the Curve tool's multi-click interaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CurvePhase {
    /// Waiting for the user to start drawing.
    #[default]
    Idle,
    /// User is dragging to set start and end points.
    DraggingExtreme,
    /// User released the drag; moving the mouse bends the curve (control point 1).
    SettingCtrl1,
    /// First control point locked; moving the mouse adjusts control point 2.
    SettingCtrl2,
}

/// Tracks the phase of the Polygon tool's multi-click interaction.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum PolygonPhase {
    #[default]
    Idle,
    /// User has placed at least one vertex; collecting more.
    Drawing,
}

/// Explicit canvas interaction mode (state machine).
/// Each variant holds per-mode state that was previously scattered across CanvasViewState fields.
#[derive(Clone, Debug)]
pub enum CanvasMode {
    /// Default: no active interaction, ready for tool input.
    Standby,
    /// Transform handles active (TransformState on Document holds pixel data).
    Transforming,
    /// Drawing a selection rectangle or ellipse.
    Selecting {
        start: Point,
        mode: SelectionMode,
        is_right_click: bool,
    },
    /// Move tool active drag.
    Moving {
        start: Point,
    },
    /// Gradient tool drag with live preview.
    GradientDrag {
        start: Point,
        backup: Vec<u8>,
    },
    /// Brush stroke in progress (ToolLoop is active).
    Drawing {
        shape_drag_start: Option<Point>,
    },
    /// Right-click brush stroke in progress (BG color).
    DrawingBg {
        shape_drag_start: Option<Point>,
    },
    /// Curve tool multi-click FSM.
    CurveFsm {
        phase: CurvePhase,
        start: Point,
        end: Point,
        ctrl1: Point,
    },
    /// Polygon tool multi-click FSM.
    PolygonFsm {
        phase: PolygonPhase,
        vertices: Vec<Point>,
    },
    /// Freehand lasso drag in progress.
    LassoDragging {
        mode: SelectionMode,
    },
    /// Polygonal lasso: collecting vertices via clicks.
    LassoPolygon {
        vertices: Vec<Point>,
        mode: SelectionMode,
    },
    /// Magnetic lasso active.
    LassoMagnetic {
        mode: SelectionMode,
    },
    /// Tile stamp mode active.
    TileStamping,
    /// Text editing active (TextToolState on Document holds data).
    TextEditing,
}

impl Default for CanvasMode {
    fn default() -> Self { Self::Standby }
}

pub struct CanvasViewState {
    pub zoom: f32,
    pub pan_x: f32,
    pub pan_y: f32,
    pub is_panning: bool,
    pub last_pan_pos: Option<egui::Pos2>,
    /// Current interaction mode (state machine).
    pub mode: CanvasMode,
    /// Preview offset during move tool drag (dx, dy in canvas pixels).
    /// Kept here because the rendering pipeline reads it.
    pub move_preview_offset: Option<(i32, i32)>,
    /// Selection mode override locked at press-start (from modifier keys).
    /// Kept here because overlay drawing reads it.
    pub selection_mode_override: Option<SelectionMode>,
    // ── Legacy per-tool fields (will be removed as handlers are extracted) ──
    /// Start point for gradient drag
    pub gradient_start: Option<Point>,
    /// Backup of image data for gradient live preview (restored on release)
    pub gradient_backup: Option<Vec<u8>>,
    /// Color mask for gradient preview (only set when tolerance > 0)
    pub gradient_mask: Option<Vec<bool>>,
    /// Start point for selection drag
    pub selection_start: Option<Point>,
    /// Start point for move tool drag
    pub move_start: Option<Point>,
    /// Start point (in canvas/image coords) for shape tools (rect, ellipse, line)
    pub shape_drag_start: Option<Point>,
    /// Mirrored start points for shape tools (one per mirror tool loop, in img coords).
    pub mirror_drag_starts: Vec<Point>,
    /// Same as shape_drag_start but for right-click (secondary button) drawing.
    pub bg_shape_drag_start: Option<Point>,
    /// Mirrored start points for BG shape tools.
    pub bg_mirror_drag_starts: Vec<Point>,
    // ── Curve tool FSM state ──
    pub curve_phase: CurvePhase,
    pub curve_start: Point,
    pub curve_end: Point,
    pub curve_ctrl1: Point,
    // ── Polygon tool FSM state ──
    pub polygon_phase: PolygonPhase,
    pub polygon_vertices: Vec<Point>,
    /// Crop tool hover hit test result (set each frame by standby.rs, read by cursor logic).
    pub crop_hover: Option<crate::document::CropDragKind>,
    // ── Lasso tool state ──
    /// Accumulated lasso path points (canvas coords) during freehand drag.
    pub lasso_points: Vec<Point>,
    /// State for the magnetic lasso tool.
    pub magnetic_lasso: Option<MagneticLassoState>,
    /// Magnetic lasso: search radius setting (persists across uses).
    pub magnetic_search_radius: u32,
    /// Magnetic lasso: auto-anchor frequency setting (persists across uses).
    pub magnetic_frequency: u32,
    /// Clone Stamp: canvas position of the first click of the current stroke.
    /// Set by standby.rs on press_started, read by app.rs for aligned mode offset tracking.
    pub clone_stamp_first_click: Option<Point>,
    /// Text layer rotation drag: start angle (radians), original rotation_deg.
    pub text_rotate_drag: Option<(f32, f32)>,
    /// Text layer rotation preview (degrees, during drag).
    pub text_rotate_preview: Option<f32>,
    /// Last canvas-space cursor position (for preview window brush overlay).
    pub last_canvas_cursor: Option<(i32, i32)>,
    /// When true, scroll-wheel zoom targets the mouse pointer; when false, targets canvas center.
    pub zoom_to_cursor: bool,
}

/// State for the Magnetic Lasso tool interaction.
#[derive(Clone)]
pub struct MagneticLassoState {
    /// Cached gradient map (Sobel) for the current frame's active cel.
    pub gradient_cache: Vec<f32>,
    /// Gradient cache dimensions (to invalidate if frame/layer changes).
    pub gradient_w: u32,
    pub gradient_h: u32,
    /// Fastening points (auto-placed + manually placed anchors).
    pub anchors: Vec<Point>,
    /// Path segments between consecutive anchors (computed via edge_snap_path).
    pub segments: Vec<Vec<(i32, i32)>>,
    /// Search radius for edge snapping (pixels).
    pub search_radius: u32,
    /// Distance between auto-placed anchors (pixels).
    pub frequency: u32,
    /// Selection mode locked at start.
    pub locked_mode: SelectionMode,
}

impl Default for CanvasViewState {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
            is_panning: false,
            last_pan_pos: None,
            mode: CanvasMode::default(),
            move_preview_offset: None,
            selection_mode_override: None,
            gradient_start: None,
            gradient_backup: None,
            gradient_mask: None,
            selection_start: None,
            move_start: None,
            shape_drag_start: None,
            mirror_drag_starts: Vec::new(),
            bg_shape_drag_start: None,
            bg_mirror_drag_starts: Vec::new(),
            curve_phase: CurvePhase::Idle,
            curve_start: Point::new(0, 0),
            curve_end: Point::new(0, 0),
            curve_ctrl1: Point::new(0, 0),
            polygon_phase: PolygonPhase::Idle,
            polygon_vertices: Vec::new(),
            crop_hover: None,
            lasso_points: Vec::new(),
            magnetic_lasso: None,
            magnetic_search_radius: 10,
            magnetic_frequency: 15,
            clone_stamp_first_click: None,
            text_rotate_drag: None,
            text_rotate_preview: None,
            last_canvas_cursor: None,
            zoom_to_cursor: true,
        }
    }
}

impl CanvasViewState {
    /// Convert screen position to canvas pixel coordinates.
    pub fn screen_to_canvas(
        &self,
        screen_pos: egui::Pos2,
        panel_rect: egui::Rect,
        canvas_width: u32,
        canvas_height: u32,
    ) -> Point {
        let panel_center_x = panel_rect.center().x;
        let panel_center_y = panel_rect.center().y;

        let rel_x = screen_pos.x - panel_center_x - self.pan_x;
        let rel_y = screen_pos.y - panel_center_y - self.pan_y;

        let base_scale = (panel_rect.width() / canvas_width as f32)
            .min(panel_rect.height() / canvas_height as f32);
        let pixel_size = base_scale * self.zoom;

        let canvas_x = (rel_x / pixel_size + canvas_width as f32 / 2.0).floor() as i32;
        let canvas_y = (rel_y / pixel_size + canvas_height as f32 / 2.0).floor() as i32;

        Point::new(canvas_x, canvas_y)
    }

    /// Convert canvas pixel coordinates to screen position.
    pub fn canvas_to_screen(
        &self,
        cx: f32,
        cy: f32,
        panel_rect: egui::Rect,
        canvas_width: u32,
        canvas_height: u32,
    ) -> egui::Pos2 {
        let ps = self.pixel_size(panel_rect, canvas_width, canvas_height);
        let panel_center_x = panel_rect.center().x;
        let panel_center_y = panel_rect.center().y;
        let sx = panel_center_x + self.pan_x + (cx - canvas_width as f32 / 2.0) * ps;
        let sy = panel_center_y + self.pan_y + (cy - canvas_height as f32 / 2.0) * ps;
        egui::pos2(sx, sy)
    }

    /// Compute pixel size (screen pixels per canvas pixel).
    pub fn pixel_size(&self, panel_rect: egui::Rect, canvas_width: u32, canvas_height: u32) -> f32 {
        let base_scale = (panel_rect.width() / canvas_width as f32)
            .min(panel_rect.height() / canvas_height as f32);
        base_scale * self.zoom
    }
}

/// Screen-space geometry for the canvas, computed once per frame.
pub(crate) struct DisplayGeometry {
    pub(crate) pixel_size: f32,
    pub(crate) display_w: f32,
    pub(crate) display_h: f32,
    pub(crate) img_rect: egui::Rect,
}

impl DisplayGeometry {
    fn compute(view: &CanvasViewState, panel_rect: egui::Rect, sprite: &Sprite) -> Self {
        let canvas_w_f = sprite.width() as f32;
        let canvas_h_f = sprite.height() as f32;
        let base_scale = (panel_rect.width() / canvas_w_f)
            .min(panel_rect.height() / canvas_h_f);
        let pixel_size = base_scale * view.zoom;
        let display_w = canvas_w_f * pixel_size;
        let display_h = canvas_h_f * pixel_size;
        let img_x = panel_rect.center().x - display_w / 2.0 + view.pan_x;
        let img_y = panel_rect.center().y - display_h / 2.0 + view.pan_y;
        Self {
            pixel_size,
            display_w,
            display_h,
            img_rect: egui::Rect::from_min_size(
                egui::pos2(img_x, img_y),
                egui::vec2(display_w, display_h),
            ),
        }
    }
}

/// Render a single onion skin frame with tinting onto the buffer.
fn render_onion_frame(
    sprite: &Sprite,
    frame: FrameIndex,
    buf: &mut [u8],
    w: usize,
    h: usize,
    opacity: f32,
    tint: egui::Color32,
) {
    // Safety checks
    if frame >= sprite.num_frames() || buf.is_empty() || w == 0 || h == 0 {
        return;
    }
    if opacity <= 0.0 || !opacity.is_finite() {
        return;
    }
    let expected_buf_size = w * h * 4;
    if buf.len() < expected_buf_size {
        return;
    }

    let palette = sprite.palette();
    let layer_order = sprite.visible_layer_order();
    let tint_r = tint.r() as u16;
    let tint_g = tint.g() as u16;
    let tint_b = tint.b() as u16;

    for &layer_id in &layer_order {
        let layer = match sprite.get_layer(layer_id) {
            Some(l) => l,
            None => continue,
        };

        if !layer.is_visible() {
            continue;
        }

        match layer {
            Layer::Image(_) => {
                let cel = match sprite.get_cel(layer_id, frame) {
                    Some(c) => c,
                    None => continue,
                };

                let layer_opacity = layer.common().opacity as u16;
                let cel_opacity = cel.opacity as u16;
                let base_opacity = layer_opacity * cel_opacity / 255;
                let combined_opacity = ((base_opacity as f32) * opacity) as u16;
                if combined_opacity == 0 {
                    continue;
                }

                let img = cel.image.read().unwrap();
                let raw = img.data();
                let cel_w = img.width() as usize;
                let cel_h = img.height() as usize;
                let bpp = img.bytes_per_pixel();
                let color_mode = img.color_mode();
                let ox = cel.position.x;
                let oy = cel.position.y;

                if raw.is_empty() || cel_w == 0 || cel_h == 0 {
                    continue;
                }

                let expected_raw_size = cel_w * cel_h * bpp;
                if raw.len() < expected_raw_size {
                    continue;
                }

                for sy in 0..cel_h {
                    let dy = oy + sy as i32;
                    if dy < 0 || dy >= h as i32 { continue; }
                    let dy = dy as usize;

                    for sx in 0..cel_w {
                        let dx = ox + sx as i32;
                        if dx < 0 || dx >= w as i32 { continue; }
                        let dx = dx as usize;

                        let src_off = (sy * cel_w + sx) * bpp;
                        if src_off + bpp > raw.len() { continue; }

                        let (sr, sg, sb, sa) = match color_mode {
                            yoyopix_core::ColorMode::Rgba => {
                                (raw[src_off] as u16, raw[src_off + 1] as u16,
                                 raw[src_off + 2] as u16, raw[src_off + 3] as u16)
                            }
                            yoyopix_core::ColorMode::Grayscale => {
                                let v = raw[src_off] as u16;
                                let a = raw[src_off + 1] as u16;
                                (v, v, v, a)
                            }
                            yoyopix_core::ColorMode::Indexed => {
                                let idx = raw[src_off];
                                if palette.is_transparent(idx) {
                                    (0u16, 0, 0, 0)
                                } else {
                                    let c = palette.get_color(idx);
                                    (c.r as u16, c.g as u16, c.b as u16, c.a as u16)
                                }
                            }
                        };

                        if sa == 0 { continue; }

                        let effective_a = sa * combined_opacity / 255;
                        if effective_a == 0 { continue; }

                        let dst_off = (dy * w + dx) * 4;
                        if dst_off + 4 > buf.len() { continue; }

                        // Mix source with tint (50% blend for subtle coloring)
                        let tr = (sr + tint_r) / 2;
                        let tg = (sg + tint_g) / 2;
                        let tb = (sb + tint_b) / 2;

                        let dr = buf[dst_off] as u32;
                        let dg = buf[dst_off + 1] as u32;
                        let db = buf[dst_off + 2] as u32;
                        let da = buf[dst_off + 3] as u32;
                        let tr = tr as u32;
                        let tg = tg as u32;
                        let tb = tb as u32;
                        let effective_a = effective_a as u32;

                        let inv = 255 - effective_a;
                        let out_a = effective_a + da * inv / 255;
                        if out_a == 0 { continue; }

                        buf[dst_off] = ((tr * effective_a + dr * da * inv / 255) / out_a).min(255) as u8;
                        buf[dst_off + 1] = ((tg * effective_a + dg * da * inv / 255) / out_a).min(255) as u8;
                        buf[dst_off + 2] = ((tb * effective_a + db * da * inv / 255) / out_a).min(255) as u8;
                        buf[dst_off + 3] = out_a.min(255) as u8;
                    }
                }
            }
            Layer::Text(text_layer) => {
                if let Some(ref cached) = text_layer.cached_image {
                    let layer_opacity = layer.common().opacity as u16;
                    if layer_opacity == 0 { continue; }
                    let combined_opacity = ((layer_opacity as f32) * opacity) as u16;
                    let rw = cached.width() as usize;
                    let rh = cached.height() as usize;
                    let raw = cached.data();
                    let ox = text_layer.position_x;
                    let oy = text_layer.position_y;
                    for sy in 0..rh {
                        let cy = oy + sy as i32;
                        if cy < 0 || cy as usize >= h { continue; }
                        for sx in 0..rw {
                            let cx = ox + sx as i32;
                            if cx < 0 || cx as usize >= w { continue; }
                            let src_off = (sy * rw + sx) * 4;
                            let sa = raw[src_off + 3] as u16;
                            if sa == 0 { continue; }
                            let sr = raw[src_off] as u16;
                            let sg = raw[src_off + 1] as u16;
                            let sb = raw[src_off + 2] as u16;
                            let effective_a = sa * combined_opacity / 255;
                            if effective_a == 0 { continue; }
                            let dst_off = (cy as usize * w + cx as usize) * 4;
                            let dr = buf[dst_off] as u16;
                            let dg = buf[dst_off + 1] as u16;
                            let db = buf[dst_off + 2] as u16;
                            let da = buf[dst_off + 3] as u16;
                            let inv = 255 - effective_a;
                            let out_a = effective_a + da * inv / 255;
                            if out_a == 0 { continue; }
                            buf[dst_off] = ((sr * effective_a + dr * da * inv / 255) / out_a).min(255) as u8;
                            buf[dst_off + 1] = ((sg * effective_a + dg * da * inv / 255) / out_a).min(255) as u8;
                            buf[dst_off + 2] = ((sb * effective_a + db * da * inv / 255) / out_a).min(255) as u8;
                            buf[dst_off + 3] = out_a.min(255) as u8;
                        }
                    }
                }
            }
            Layer::Group(_) | Layer::Tilemap(_) => {}
            Layer::Reference(_) => {} // live-capture overlay painted separately by canvas panel
        }
    }
}

/// Geometry-only snapshot of the reference bake — the RGBA buffer is held
/// alongside as a separate `Vec<u8>` so borrowing stays simple in the caller.
#[cfg(target_arch = "wasm32")]
struct RefBakeMeta {
    pos_x: i32,
    pos_y: i32,
    display_w: u32,
    display_h: u32,
    crop_w: u32,
    crop_h: u32,
    flip_h: bool,
    flip_v: bool,
    opacity: u8,
}

/// Pump the capture and collect bake inputs if the scene's reference layer
/// wants `on_top == false`. Returns `(Some(rgba), Some(meta))` only when the
/// layer is visible, streaming, and has a fresh cropped frame available.
#[cfg(target_arch = "wasm32")]
fn extract_ref_bake(
    sprite: &Sprite,
    view: &CanvasViewState,
    active_tool: ActiveTool,
    active_layer_id: Option<LayerId>,
) -> (Option<Vec<u8>>, Option<RefBakeMeta>) {
    let Some(ref_id) = sprite.find_reference_layer() else { return (None, None) };
    let Some(layer) = sprite.get_layer(ref_id) else { return (None, None) };
    if !layer.is_visible() { return (None, None); }
    let Layer::Reference(rl) = layer else { return (None, None) };
    if rl.on_top { return (None, None); }

    // Frozen display wins over live — same pixels every frame until Unfreeze.
    // When live, we require the layer to be Streaming and ask web_capture for
    // the latest frame.
    let (rgba, cw, ch) = if let Some(frozen) = &rl.frozen_frame {
        (frozen.data().to_vec(), frozen.width(), frozen.height())
    } else {
        if rl.state != yoyopix_core::ReferenceState::Streaming { return (None, None); }
        // Pump the capture so the latest cached frame is up to date.
        let _ = crate::web_capture::tick(rl.crop_x, rl.crop_y, rl.crop_w, rl.crop_h);
        let Some((cw, ch)) = crate::web_capture::cached_dims() else { return (None, None) };
        let Some(rgba) = crate::web_capture::cached_rgba() else { return (None, None) };
        if rgba.len() < (cw as usize) * (ch as usize) * 4 { return (None, None); }
        (rgba, cw, ch)
    };

    let (off_x, off_y) = if active_tool == ActiveTool::Move
        && active_layer_id.map_or(false, |lid| lid == ref_id)
    {
        view.move_preview_offset.unwrap_or((0, 0))
    } else {
        (0, 0)
    };

    let meta = RefBakeMeta {
        pos_x: rl.pos_x + off_x,
        pos_y: rl.pos_y + off_y,
        display_w: rl.display_w,
        display_h: rl.display_h,
        crop_w: cw,
        crop_h: ch,
        flip_h: rl.flip_h,
        flip_v: rl.flip_v,
        opacity: layer.common().opacity,
    };
    (Some(rgba), Some(meta))
}

/// Source pixels + geometry for a Reference layer that should be baked into
/// the canvas composite (underneath drawing layers) instead of painted as an
/// overlay on top. Used when the layer's `on_top == false`.
///
/// `rgba` is the cached cropped frame from `web_capture` — dims `(crop_w, crop_h)`.
/// The caller still carries the raw `crop_x` / `crop_y` / `source_w` / `source_h`
/// for completeness, but the bake only reads `rgba` since it's already cropped.
pub struct RefBakeData<'a> {
    pub pos_x: i32,
    pub pos_y: i32,
    pub display_w: u32,
    pub display_h: u32,
    pub crop_w: u32,
    pub crop_h: u32,
    pub flip_h: bool,
    pub flip_v: bool,
    pub opacity: u8,
    pub rgba: &'a [u8],
}

/// Nearest-neighbor scaled + flipped blit of `ref_bake.rgba` into `buf`
/// at the reference layer's canvas position. Alpha is premultiplied by
/// `ref_bake.opacity` and composited via Porter-Duff `src-over`.
fn bake_reference_into_buffer(buf: &mut [u8], canvas_w: usize, canvas_h: usize, rb: &RefBakeData<'_>) {
    if rb.display_w == 0 || rb.display_h == 0 || rb.crop_w == 0 || rb.crop_h == 0 {
        return;
    }
    let expected = (rb.crop_w as usize) * (rb.crop_h as usize) * 4;
    if rb.rgba.len() < expected {
        return;
    }
    let layer_alpha = rb.opacity as u32;
    for dy in 0..rb.display_h {
        let cy = rb.pos_y + dy as i32;
        if cy < 0 || (cy as usize) >= canvas_h { continue; }
        // Map display-Y → crop-Y with optional vertical flip.
        let src_y = (dy as u64 * rb.crop_h as u64 / rb.display_h.max(1) as u64) as u32;
        let src_y = if rb.flip_v { rb.crop_h - 1 - src_y.min(rb.crop_h - 1) } else { src_y.min(rb.crop_h - 1) };
        for dx in 0..rb.display_w {
            let cx = rb.pos_x + dx as i32;
            if cx < 0 || (cx as usize) >= canvas_w { continue; }
            let src_x = (dx as u64 * rb.crop_w as u64 / rb.display_w.max(1) as u64) as u32;
            let src_x = if rb.flip_h { rb.crop_w - 1 - src_x.min(rb.crop_w - 1) } else { src_x.min(rb.crop_w - 1) };

            let s_off = ((src_y * rb.crop_w + src_x) * 4) as usize;
            let sr = rb.rgba[s_off] as u32;
            let sg = rb.rgba[s_off + 1] as u32;
            let sb = rb.rgba[s_off + 2] as u32;
            let sa = rb.rgba[s_off + 3] as u32 * layer_alpha / 255;

            let d_off = ((cy as usize) * canvas_w + cx as usize) * 4;
            let dr = buf[d_off] as u32;
            let dg = buf[d_off + 1] as u32;
            let db = buf[d_off + 2] as u32;
            // Destination alpha is 255 (checker is opaque), keep it so.
            let inv = 255 - sa;
            buf[d_off] = ((sr * sa + dr * inv) / 255) as u8;
            buf[d_off + 1] = ((sg * sa + dg * inv) / 255) as u8;
            buf[d_off + 2] = ((sb * sa + db * inv) / 255) as u8;
            buf[d_off + 3] = 255;
        }
    }
}

/// Build a raw RGBA Vec<u8> buffer by compositing all visible layers onto a checkerboard.
/// This is the core compositing logic used by both the normal and CRT rendering paths.
///
/// `ref_bake` — if `Some`, bakes a Reference layer's current frame between the
/// checkerboard and all drawing content, so that subsequently-drawn pixels land
/// on top of the reference ("trace under" mode). `None` leaves the buffer
/// untouched; the overlay path paints the reference on top instead.
pub fn build_raw_canvas_buffer(sprite: &Sprite, frame: FrameIndex, onion_skin: &OnionSkinSettings, move_preview: Option<(LayerId, i32, i32)>, transform: Option<&TransformState>, tilemap_scratch: Option<(&yoyopix_core::Image, LayerId)>, checker_size: usize, checker_light: u8, checker_dark: u8, ref_bake: Option<&RefBakeData<'_>>) -> Vec<u8> {
    let w = sprite.width() as usize;
    let h = sprite.height() as usize;
    let total = w * h;

    let check = checker_size.max(1);
    let light = checker_light;
    let dark = checker_dark;

    // Start with checkerboard in an RGBA buffer (r, g, b, a=255)
    let mut buf = vec![0u8; total * 4];
    for y in 0..h {
        let checker_row = (y / check) & 1;
        for x in 0..w {
            let is_dark_cell = ((x / check) & 1) ^ checker_row;
            let v = if is_dark_cell != 0 { dark } else { light };
            let off = (y * w + x) * 4;
            buf[off] = v;
            buf[off + 1] = v;
            buf[off + 2] = v;
            buf[off + 3] = 255;
        }
    }

    // Reference bake (on_top == false): composite the live-capture frame
    // between the checker and all drawing content. Sits below onion skin
    // (see plan: "Reference sits below onion skinning").
    if let Some(rb) = ref_bake {
        bake_reference_into_buffer(&mut buf, w, h, rb);
    }

    // Onion skin: render past and future frames with tinting
    if onion_skin.enabled && sprite.num_frames() > 1 {
        let num_frames = sprite.num_frames();
        let falloff_base = (1.0 - onion_skin.opacity_falloff).max(0.01);

        // Render past frames (red tint)
        for i in 1..=onion_skin.frames_back {
            if frame >= i {
                let past_frame = frame - i;
                let distance = i as f32;
                let opacity = onion_skin.opacity_base * falloff_base.powf(distance - 1.0);
                let opacity = if opacity.is_finite() { opacity.clamp(0.05, 1.0) } else { 0.3 };
                render_onion_frame(sprite, past_frame, &mut buf, w, h, opacity, onion_skin.tint_past);
            }
        }

        // Render future frames (blue tint)
        for i in 1..=onion_skin.frames_forward {
            let future_frame = frame + i;
            if future_frame < num_frames {
                let distance = i as f32;
                let opacity = onion_skin.opacity_base * falloff_base.powf(distance - 1.0);
                let opacity = if opacity.is_finite() { opacity.clamp(0.05, 1.0) } else { 0.3 };
                render_onion_frame(sprite, future_frame, &mut buf, w, h, opacity, onion_skin.tint_future);
            }
        }
    }

    // Composite each visible layer bottom-to-top (current frame)
    let palette = sprite.palette();
    let layer_order = sprite.visible_layer_order();
    for &layer_id in &layer_order {
        let layer = match sprite.get_layer(layer_id) {
            Some(l) => l,
            None => continue,
        };

        if !layer.is_visible() {
            continue;
        }

        match layer {
            Layer::Image(_) => {
                let cel = match sprite.get_cel(layer_id, frame) {
                    Some(c) => c,
                    None => continue,
                };

                let layer_opacity = layer.common().opacity as u16;
                let cel_opacity = cel.opacity as u16;
                let combined_opacity = layer_opacity * cel_opacity / 255;
                if combined_opacity == 0 {
                    continue;
                }

                let blend_mode = layer.common().blend_mode;
                let img = cel.image.read().unwrap();
                let raw = img.data();
                let cel_w = img.width() as usize;
                let cel_h = img.height() as usize;
                let bpp = img.bytes_per_pixel();
                let color_mode = img.color_mode();
                let mut ox = cel.position.x;
                let mut oy = cel.position.y;

                // Apply move preview offset for the target layer
                if let Some((preview_lid, pdx, pdy)) = move_preview {
                    if layer_id == preview_lid {
                        ox += pdx;
                        oy += pdy;
                    }
                }

                // Skip if data is empty or dimensions are zero
                if raw.is_empty() || cel_w == 0 || cel_h == 0 {
                    continue;
                }

                // ── Layer Style effects: render "below" effects before layer pixels ──
                let style = &layer.common().style;
                let above_effects = if style.has_any_enabled() {
                    let alpha_mask = yoyopix_core::imgproc::extract_alpha_mask(
                        raw, cel_w as u32, cel_h as u32, bpp, color_mode, palette,
                    );
                    let (below, above) = render_layer_style_effects(
                        style, &alpha_mask,
                        ox, oy, cel_w as u32, cel_h as u32,
                        w as u32, h as u32,
                    );
                    for (eff, bm) in &below {
                        composite_effect_to_buffer(&mut buf, w, h, eff, *bm);
                    }
                    above
                } else {
                    Vec::new()
                };

                // ── Composite layer pixels ──
                for sy in 0..cel_h {
                    let dy = oy + sy as i32;
                    if dy < 0 || dy >= h as i32 { continue; }
                    let dy = dy as usize;

                    for sx in 0..cel_w {
                        let dx = ox + sx as i32;
                        if dx < 0 || dx >= w as i32 { continue; }
                        let dx = dx as usize;

                        // Read pixel based on color mode
                        let src_off = (sy * cel_w + sx) * bpp;
                        if src_off + bpp > raw.len() { continue; }

                        let (sr, sg, sb, sa) = match color_mode {
                            yoyopix_core::ColorMode::Rgba => {
                                (raw[src_off] as u16, raw[src_off + 1] as u16,
                                 raw[src_off + 2] as u16, raw[src_off + 3] as u16)
                            }
                            yoyopix_core::ColorMode::Grayscale => {
                                let v = raw[src_off] as u16;
                                let a = raw[src_off + 1] as u16;
                                (v, v, v, a)
                            }
                            yoyopix_core::ColorMode::Indexed => {
                                let idx = raw[src_off];
                                if palette.is_transparent(idx) {
                                    (0u16, 0, 0, 0)
                                } else {
                                    let c = palette.get_color(idx);
                                    (c.r as u16, c.g as u16, c.b as u16, c.a as u16)
                                }
                            }
                        };

                        if sa == 0 { continue; }

                        let effective_a = sa * combined_opacity / 255;
                        if effective_a == 0 { continue; }

                        let dst_off = (dy * w + dx) * 4;

                        let dr = buf[dst_off] as u16;
                        let dg = buf[dst_off + 1] as u16;
                        let db = buf[dst_off + 2] as u16;

                        let (br, bg, bb) = apply_blend_mode(blend_mode, sr, sg, sb, dr, dg, db);

                        if effective_a == 255 {
                            buf[dst_off] = br.min(255) as u8;
                            buf[dst_off + 1] = bg.min(255) as u8;
                            buf[dst_off + 2] = bb.min(255) as u8;
                            buf[dst_off + 3] = 255;
                        } else {
                            let da = buf[dst_off + 3] as u32;
                            let effective_a = effective_a as u32;
                            let br = br as u32;
                            let bg = bg as u32;
                            let bb = bb as u32;
                            let dr = dr as u32;
                            let dg = dg as u32;
                            let db = db as u32;
                            let inv = 255 - effective_a;

                            let out_a = effective_a + da * inv / 255;
                            if out_a == 0 { continue; }

                            buf[dst_off] = ((br * effective_a + dr * da * inv / 255) / out_a).min(255) as u8;
                            buf[dst_off + 1] = ((bg * effective_a + dg * da * inv / 255) / out_a).min(255) as u8;
                            buf[dst_off + 2] = ((bb * effective_a + db * da * inv / 255) / out_a).min(255) as u8;
                            buf[dst_off + 3] = out_a.min(255) as u8;
                        }
                    }
                }

                // ── Layer Style effects: render "above" effects after layer pixels ──
                for (eff, bm) in &above_effects {
                    composite_effect_to_buffer(&mut buf, w, h, eff, *bm);
                }
            }
            Layer::Tilemap(tilemap) => {
                let layer_opacity = layer.common().opacity as u32;
                if layer_opacity == 0 { continue; }

                // If we have a scratch surface for this tilemap layer, render that instead
                if let Some((scratch_img, scratch_lid)) = &tilemap_scratch {
                    if layer_id == *scratch_lid {
                        let scratch_data = scratch_img.data();
                        let sw = scratch_img.width() as usize;
                        let sh = scratch_img.height() as usize;
                        for sy in 0..sh.min(h) {
                            for sx in 0..sw.min(w) {
                                let src_off = (sy * sw + sx) * 4;
                                if src_off + 4 > scratch_data.len() { continue; }
                                let sr = scratch_data[src_off] as u32;
                                let sg = scratch_data[src_off + 1] as u32;
                                let sb = scratch_data[src_off + 2] as u32;
                                let sa = scratch_data[src_off + 3] as u32;
                                if sa == 0 { continue; }
                                let effective_a = sa * layer_opacity / 255;
                                if effective_a == 0 { continue; }
                                let dst_off = (sy * w + sx) * 4;
                                if effective_a == 255 {
                                    buf[dst_off] = sr as u8;
                                    buf[dst_off + 1] = sg as u8;
                                    buf[dst_off + 2] = sb as u8;
                                    buf[dst_off + 3] = 255;
                                } else {
                                    let dr = buf[dst_off] as u32;
                                    let dg = buf[dst_off + 1] as u32;
                                    let db = buf[dst_off + 2] as u32;
                                    let da = buf[dst_off + 3] as u32;
                                    let inv = 255 - effective_a;
                                    let out_a = effective_a + da * inv / 255;
                                    if out_a == 0 { continue; }
                                    buf[dst_off] = ((sr * effective_a + dr * da * inv / 255) / out_a).min(255) as u8;
                                    buf[dst_off + 1] = ((sg * effective_a + dg * da * inv / 255) / out_a).min(255) as u8;
                                    buf[dst_off + 2] = ((sb * effective_a + db * da * inv / 255) / out_a).min(255) as u8;
                                    buf[dst_off + 3] = out_a.min(255) as u8;
                                }
                            }
                        }
                        continue;
                    }
                }

                // Normal tilemap compositing
                let ts = match sprite.get_tileset(tilemap.tileset_id) {
                    Some(t) => t,
                    None => continue,
                };
                let tw = ts.tile_width;
                let th = ts.tile_height;
                for gy in 0..tilemap.grid_height {
                    for gx in 0..tilemap.grid_width {
                        let packed = tilemap.get_tile(gx, gy);
                        let idx = tile_index(packed);
                        if idx == 0 { continue; }
                        let flags = tile_flags(packed);
                        let tile_img = match ts.get_tile(idx) {
                            Some(t) => t,
                            None => continue,
                        };
                        let tile_ox = (gx * tw) as i32;
                        let tile_oy = (gy * th) as i32;
                        let tile_data = tile_img.data();
                        let t_w = tile_img.width() as usize;
                        let t_h = tile_img.height() as usize;
                        for ty in 0..t_h {
                            let dy = tile_oy + ty as i32;
                            if dy < 0 || dy >= h as i32 { continue; }
                            let dy = dy as usize;
                            for tx in 0..t_w {
                                let dx = tile_ox + tx as i32;
                                if dx < 0 || dx >= w as i32 { continue; }
                                let dx = dx as usize;
                                // Apply flip flags to source coordinates
                                let mut sx = tx;
                                let mut sy = ty;
                                if flags.flip_d && t_w == t_h {
                                    std::mem::swap(&mut sx, &mut sy);
                                }
                                if flags.flip_h { sx = t_w - 1 - sx; }
                                if flags.flip_v { sy = t_h - 1 - sy; }
                                let src_off = (sy * t_w + sx) * 4;
                                if src_off + 4 > tile_data.len() { continue; }
                                let sr = tile_data[src_off] as u32;
                                let sg = tile_data[src_off + 1] as u32;
                                let sb = tile_data[src_off + 2] as u32;
                                let sa = tile_data[src_off + 3] as u32;
                                if sa == 0 { continue; }
                                let effective_a = sa * layer_opacity / 255;
                                if effective_a == 0 { continue; }
                                let dst_off = (dy * w + dx) * 4;
                                if effective_a == 255 {
                                    buf[dst_off] = sr as u8;
                                    buf[dst_off + 1] = sg as u8;
                                    buf[dst_off + 2] = sb as u8;
                                    buf[dst_off + 3] = 255;
                                } else {
                                    let dr = buf[dst_off] as u32;
                                    let dg = buf[dst_off + 1] as u32;
                                    let db = buf[dst_off + 2] as u32;
                                    let da = buf[dst_off + 3] as u32;
                                    let inv = 255 - effective_a;
                                    let out_a = effective_a + da * inv / 255;
                                    if out_a == 0 { continue; }
                                    buf[dst_off] = ((sr * effective_a + dr * da * inv / 255) / out_a).min(255) as u8;
                                    buf[dst_off + 1] = ((sg * effective_a + dg * da * inv / 255) / out_a).min(255) as u8;
                                    buf[dst_off + 2] = ((sb * effective_a + db * da * inv / 255) / out_a).min(255) as u8;
                                    buf[dst_off + 3] = out_a.min(255) as u8;
                                }
                            }
                        }
                    }
                }
            }
            Layer::Text(text_layer) => {
                if let Some(ref cached) = text_layer.cached_image {
                    let layer_opacity = layer.common().opacity as u32;
                    if layer_opacity == 0 { continue; }
                    let rw = cached.width() as usize;
                    let rh = cached.height() as usize;
                    let raw = cached.data();
                    let mut ox = text_layer.position_x;
                    let mut oy = text_layer.position_y;
                    // Apply move preview offset for this text layer
                    if let Some((preview_lid, pdx, pdy)) = move_preview {
                        if layer_id == preview_lid {
                            ox += pdx;
                            oy += pdy;
                        }
                    }
                    for sy in 0..rh {
                        let cy = oy + sy as i32;
                        if cy < 0 || cy as usize >= h { continue; }
                        for sx in 0..rw {
                            let cx = ox + sx as i32;
                            if cx < 0 || cx as usize >= w { continue; }
                            let src_off = (sy * rw + sx) * 4;
                            let sa = raw[src_off + 3] as u32;
                            if sa == 0 { continue; }
                            let sr = raw[src_off] as u32;
                            let sg = raw[src_off + 1] as u32;
                            let sb = raw[src_off + 2] as u32;
                            let effective_a = sa * layer_opacity / 255;
                            if effective_a == 0 { continue; }
                            let dst_off = (cy as usize * w + cx as usize) * 4;
                            let dr = buf[dst_off] as u32;
                            let dg = buf[dst_off + 1] as u32;
                            let db = buf[dst_off + 2] as u32;
                            let da = buf[dst_off + 3] as u32;
                            let inv = 255 - effective_a;
                            let out_a = effective_a + da * inv / 255;
                            if out_a == 0 { continue; }
                            buf[dst_off] = ((sr * effective_a + dr * da * inv / 255) / out_a).min(255) as u8;
                            buf[dst_off + 1] = ((sg * effective_a + dg * da * inv / 255) / out_a).min(255) as u8;
                            buf[dst_off + 2] = ((sb * effective_a + db * da * inv / 255) / out_a).min(255) as u8;
                            buf[dst_off + 3] = out_a.min(255) as u8;
                        }
                    }
                }
            }
            Layer::Group(_) => {
                // Groups handled by layer_order traversal
            }
            Layer::Reference(_) => {
                // Live-capture reference layers are painted as an overlay by the canvas panel
                // (see render_reference_overlay); they never contribute to the pixel buffer.
            }
        }
    }

    // Composite floating transform pixels on top (via ExtraCel)
    if let Some(ts) = transform {
        if let Some(extra) = render_transformed(
            &ts.floating_image, &ts.floating_mask, &ts.current_transform,
            w as u32, h as u32, ts.use_rotsprite,
        ) {
            let ex = extra.x;
            let ey = extra.y;
            let ew = extra.image.width() as usize;
            let eh = extra.image.height() as usize;
            let edata = extra.image.data();

            for oy in 0..eh {
                let dy = ey as usize + oy;
                if dy >= h { break; }
                for ox in 0..ew {
                    let dx = ex as usize + ox;
                    if dx >= w { break; }

                    let src_off = (oy * ew + ox) * 4;
                    let sa = edata[src_off + 3] as u16;
                    if sa == 0 { continue; }

                    let sr = edata[src_off] as u16;
                    let sg = edata[src_off + 1] as u16;
                    let sb = edata[src_off + 2] as u16;

                    let dst_off = (dy * w + dx) * 4;
                    if sa == 255 {
                        buf[dst_off] = sr as u8;
                        buf[dst_off + 1] = sg as u8;
                        buf[dst_off + 2] = sb as u8;
                        buf[dst_off + 3] = 255;
                    } else {
                        let dr = buf[dst_off] as u16;
                        let dg = buf[dst_off + 1] as u16;
                        let db = buf[dst_off + 2] as u16;
                        let inv = 255 - sa;
                        buf[dst_off] = ((sr * sa + dr * inv) / 255).min(255) as u8;
                        buf[dst_off + 1] = ((sg * sa + dg * inv) / 255).min(255) as u8;
                        buf[dst_off + 2] = ((sb * sa + db * inv) / 255).min(255) as u8;
                        buf[dst_off + 3] = 255;
                    }
                }
            }
        }
    }

    buf
}

/// Build an egui::ColorImage by compositing all visible layers onto a checkerboard.
/// Thin wrapper around build_raw_canvas_buffer that converts to egui::ColorImage.
fn build_color_image_fast(sprite: &Sprite, frame: FrameIndex, onion_skin: &OnionSkinSettings, move_preview: Option<(LayerId, i32, i32)>, transform: Option<&TransformState>, tilemap_scratch: Option<(&yoyopix_core::Image, LayerId)>, checker_size: usize, checker_light: u8, checker_dark: u8, ref_bake: Option<&RefBakeData<'_>>) -> egui::ColorImage {
    let w = sprite.width() as usize;
    let h = sprite.height() as usize;
    let buf = build_raw_canvas_buffer(sprite, frame, onion_skin, move_preview, transform, tilemap_scratch, checker_size, checker_light, checker_dark, ref_bake);

    // Convert to egui::ColorImage
    let pixels: Vec<egui::Color32> = buf.chunks_exact(4)
        .map(|c| egui::Color32::from_rgb(c[0], c[1], c[2]))
        .collect();

    egui::ColorImage { size: [w, h], source_size: egui::vec2(w as f32, h as f32), pixels }
}

/// Generate mirrored points based on symmetry mode.
/// Returns a vec of all points to draw (including the original).
pub(super) fn get_symmetry_points(point: Point, canvas_w: u32, canvas_h: u32, symmetry: SymmetryMode, brush_size: u32) -> Vec<Point> {
    // For odd brush sizes the brush center sits exactly on one pixel,
    // so mirror_x = canvas_w - x - 1 (standard pixel mirror).
    // For even brush sizes the center sits between two pixels and the
    // expand offset is -(size/2), shifting the footprint left/up by one
    // extra pixel.  The correct mirror compensates: mirror_x = canvas_w - x.
    let parity = (brush_size % 2) as i32; // 1 for odd, 0 for even

    match symmetry {
        SymmetryMode::None => vec![point],
        SymmetryMode::Horizontal => {
            let mirror_x = canvas_w as i32 - point.x - parity;
            vec![point, Point::new(mirror_x, point.y)]
        }
        SymmetryMode::Vertical => {
            let mirror_y = canvas_h as i32 - point.y - parity;
            vec![point, Point::new(point.x, mirror_y)]
        }
        SymmetryMode::Both => {
            let mirror_x = canvas_w as i32 - point.x - parity;
            let mirror_y = canvas_h as i32 - point.y - parity;
            vec![
                point,
                Point::new(mirror_x, point.y),
                Point::new(point.x, mirror_y),
                Point::new(mirror_x, mirror_y),
            ]
        }
    }
}

/// Draws the canvas panel in the center.
/// Returns an optional CanvasAction for flood fill / eyedropper / selection.
pub fn canvas_panel(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    sprite: &Sprite,
    view: &mut CanvasViewState,
    tool_loop: &mut Option<ToolLoop>,
    tool_loops_mirror: &mut Vec<ToolLoop>,
    bg_tool_loop: &mut Option<ToolLoop>,
    bg_tool_loops_mirror: &mut Vec<ToolLoop>,
    current_frame: FrameIndex,
    fg_color: Rgba,
    bg_color: Rgba,
    needs_recomposite: &mut bool,
    canvas_texture_handle: &mut Option<egui::TextureHandle>,
    active_tool: ActiveTool,
    stroke_finished: &mut bool,
    bg_stroke_finished: &mut bool,
    active_layer_id: Option<LayerId>,
    onion_skin: &OnionSkinSettings,
    symmetry: SymmetryMode,
    tiled_mode: bool,
    selection: Option<&Selection>,
    crt_enabled: bool,
    crt_params: &CrtParams,
    primary_tile: usize,
    secondary_tile: usize,
    primary_flip: TileFlipFlags,
    secondary_flip: TileFlipFlags,
    show_pixel_grid: bool,
    show_tileset_sidebar: bool,
    brush_size: u32,
    brush_shape: BrushShape,
    transform: &mut Option<TransformState>,
    text_state: &mut Option<crate::document::TextToolState>,
    resize_preview: Option<(u32, u32, ResizeAnchor)>,
    selection_mode: &mut SelectionMode,
    tilemap_scratch: &mut Option<yoyopix_core::Image>,
    gradient_shape: GradientShape,
    dither_pattern: DitherPattern,
    fill_tolerance: u8,
    fill_contiguous: bool,
    fill_four_connected: bool,
    crop_state: &mut Option<crate::document::CropState>,
    display_settings: &crate::app::CanvasDisplaySettings,
    clone_source: Option<yoyopix_core::Point>,
    clone_first_dest: Option<yoyopix_core::Point>,
    brush_preview_settings: &crate::app::BrushPreviewSettings,
    custom_uniforms: Option<crate::panels::canvas_callback::CustomUniformData>,
    shade_ramp: &[yoyopix_core::Rgba],
    pre_stroke_snapshot: &mut Option<Vec<u8>>,
) -> Option<CanvasAction> {
    let panel_rect = ui.available_rect_before_wrap();
    let mut canvas_action: Option<CanvasAction> = None;
    let mut stamp_preview_cells: Vec<(i32, i32)> = vec![];

    // ── 1. Allocate interaction rect ──
    let response = ui.allocate_rect(panel_rect, egui::Sense::click_and_drag());

    // Alt-hold eyedropper override
    let alt_eyedropper = ui.input(|i| i.modifiers.alt)
        && active_tool != ActiveTool::Eyedropper
        && active_tool != ActiveTool::CloneStamp;

    // Clear crop hover each frame (standby.rs will set it when crop tool is active)
    view.crop_hover = None;

    // Set cursor icon based on active tool (or Alt-eyedropper override)
    if response.hovered() {
        if alt_eyedropper {
            ctx.set_cursor_icon(egui::CursorIcon::None); // custom eyedropper cursor drawn in overlays
        } else {
            match active_tool {
                ActiveTool::Move => {
                    let movable = active_layer_id
                        .and_then(|lid| sprite.get_layer(lid))
                        .map_or(false, |layer| layer.common().editable && layer.is_visible());
                    if movable {
                        ctx.set_cursor_icon(egui::CursorIcon::Move);
                    } else {
                        ctx.set_cursor_icon(egui::CursorIcon::NotAllowed);
                    }
                }
                ActiveTool::Eyedropper => ctx.set_cursor_icon(egui::CursorIcon::None),
                ActiveTool::FloodFill => ctx.set_cursor_icon(egui::CursorIcon::Crosshair),
                ActiveTool::Crop => {
                    use crate::document::CropDragKind;
                    let hit = if let Some(ref cs) = crop_state {
                        if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                            Some(standby::crop_hit_test(view, panel_rect, sprite.width(), sprite.height(), cs, pos))
                        } else { None }
                    } else { None };
                    match hit {
                        Some(CropDragKind::TopLeft) | Some(CropDragKind::BottomRight) =>
                            ctx.set_cursor_icon(egui::CursorIcon::ResizeNwSe),
                        Some(CropDragKind::TopRight) | Some(CropDragKind::BottomLeft) =>
                            ctx.set_cursor_icon(egui::CursorIcon::ResizeNeSw),
                        Some(CropDragKind::Top) | Some(CropDragKind::Bottom) =>
                            ctx.set_cursor_icon(egui::CursorIcon::ResizeVertical),
                        Some(CropDragKind::Left) | Some(CropDragKind::Right) =>
                            ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal),
                        Some(CropDragKind::MoveAll) =>
                            ctx.set_cursor_icon(egui::CursorIcon::Move),
                        Some(CropDragKind::DrawNew) | None =>
                            ctx.set_cursor_icon(egui::CursorIcon::Crosshair),
                    }
                }
                ActiveTool::RectSelect | ActiveTool::EllipseSelect | ActiveTool::MagicWand => {
                    ctx.set_cursor_icon(egui::CursorIcon::None);
                }
                ActiveTool::Pencil | ActiveTool::Eraser | ActiveTool::Line | ActiveTool::Curve |
                ActiveTool::Rectangle | ActiveTool::FilledRect | ActiveTool::Ellipse | ActiveTool::FilledEllipse |
                ActiveTool::Gradient | ActiveTool::Spray | ActiveTool::Contour | ActiveTool::Polygon |
                ActiveTool::Blur | ActiveTool::Jumble | ActiveTool::CloneStamp => {
                    ctx.set_cursor_icon(egui::CursorIcon::None);
                }
                ActiveTool::Text => {
                    ctx.set_cursor_icon(egui::CursorIcon::Text);
                }
                ActiveTool::Lasso | ActiveTool::PolygonalLasso | ActiveTool::MagneticLasso => {
                    ctx.set_cursor_icon(egui::CursorIcon::None);
                }
            }
        }
    }

    // ── 2. Navigation: zoom + pan ──
    let was_panning = handle_navigation(ctx, ui, view, &response, needs_recomposite, panel_rect);

    // ── 3. Compute display geometry (must be after zoom/pan update) ──
    let geom = DisplayGeometry::compute(view, panel_rect, sprite);

    // ── 4. Input dispatch: transform handles or tool input ──
    let transform_active = transform.is_some();
    let is_selection_tool = matches!(active_tool,
        ActiveTool::RectSelect | ActiveTool::EllipseSelect | ActiveTool::MagicWand |
        ActiveTool::Lasso | ActiveTool::PolygonalLasso | ActiveTool::MagneticLasso
    );

    // Aseprite-style: with a selection tool active, the transform only intercepts
    // clicks when the toolbar mode is Replace. In any other mode (Add/Subtract/Intersect),
    // or on right-click (subtract shortcut), the transform is auto-confirmed first.
    // In Replace mode, clicking outside the box also confirms.
    if transform_active && is_selection_tool && !view.is_panning && !was_panning {
        let primary_pressed = ui.input(|i| i.pointer.primary_pressed());
        let secondary_pressed = ui.input(|i| i.pointer.secondary_pressed());
        let toolbar_mode = *selection_mode;

        // Helper: test if a screen position is near the transform bounding box.
        // Generous margin so rotate zones (outside the box) are reachable.
        let point_inside_transform = |ts: &TransformState, pos: egui::Pos2| -> bool {
            let corners = transform::transform_box_corners(ts, geom.img_rect, geom.pixel_size);
            let box_rect = transform::screen_aabb(&corners);
            // Use a large margin: at least 60px or 25% of the box size
            let margin = 60.0_f32.max(box_rect.width() * 0.25).max(box_rect.height() * 0.25);
            let expanded = box_rect.expand(margin);
            expanded.contains(pos)
        };

        // Also check if Shift is held (transient Add) or Ctrl+Shift (transient Intersect)
        let (shift_held, ctrl_held) = ui.input(|i| (i.modifiers.shift, i.modifiers.ctrl));
        let effective_mode = if ctrl_held && shift_held {
            SelectionMode::Intersect
        } else if shift_held {
            SelectionMode::Add
        } else {
            toolbar_mode
        };

        if secondary_pressed && response.hovered() {
            // Right-click = subtract shortcut: confirm transform first
            canvas_action = Some(CanvasAction::ConfirmTransform);
        } else if primary_pressed && response.hovered() && effective_mode != SelectionMode::Replace {
            // Non-Replace mode (Add/Subtract/Intersect via toolbar or modifier):
            // confirm transform so the selection tool can act
            canvas_action = Some(CanvasAction::ConfirmTransform);
        } else if primary_pressed && response.hovered() {
            // Replace mode: only interact with transform if click is inside the box
            let inside = if let Some(ref ts) = *transform {
                ui.input(|i| i.pointer.latest_pos())
                    .map_or(true, |pos| point_inside_transform(ts, pos))
            } else {
                true
            };
            if inside {
                transform::handle_transform_input(ctx, &response, transform, &geom, needs_recomposite);
            } else {
                canvas_action = Some(CanvasAction::ConfirmTransform);
            }
        } else {
            // No new press — let transform handle ongoing drags, cursor, etc.
            transform::handle_transform_input(ctx, &response, transform, &geom, needs_recomposite);
        }
    } else if transform_active && !view.is_panning && !was_panning {
        transform::handle_transform_input(ctx, &response, transform, &geom, needs_recomposite);
    } else if !view.is_panning && !was_panning {
        // Aseprite-style: clicking inside an existing selection enters transform mode
        // instead of starting a new selection. Only in Replace mode with no modifiers.
        let mut intercepted = false;
        if is_selection_tool && selection.is_some() && !alt_eyedropper {
            let primary_pressed = ui.input(|i| i.pointer.primary_pressed());
            if primary_pressed && response.hovered() {
                let (shift_held, ctrl_held) = ui.input(|i| (i.modifiers.shift, i.modifiers.ctrl));
                let effective_mode = if ctrl_held && shift_held {
                    SelectionMode::Intersect
                } else if shift_held {
                    SelectionMode::Add
                } else {
                    *selection_mode
                };
                if effective_mode == SelectionMode::Replace {
                    if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                        let canvas_pos = view.screen_to_canvas(
                            pos, panel_rect, sprite.width(), sprite.height(),
                        );
                        let cx = canvas_pos.x;
                        let cy = canvas_pos.y;
                        if cx >= 0 && cy >= 0 {
                            if let Some(sel) = selection {
                                if sel.is_selected(cx as u32, cy as u32) {
                                    canvas_action = Some(CanvasAction::EnterTransform);
                                    intercepted = true;
                                }
                            }
                        }
                    }
                }
            }
        }

        // Tile stamp mode: intercept primary/secondary input when tileset sidebar is active on a tilemap layer
        let stamp_mode = show_tileset_sidebar && active_layer_id
            .and_then(|id| sprite.get_layer(id))
            .map_or(false, |l| matches!(l, yoyopix_core::Layer::Tilemap(_)));

        // Determine if the current tool is handled by tile stamp
        let stamp_tool_supported = stamp_mode
            && tile_stamp::tool_to_stamp_mode(active_tool) != tile_stamp::TileStampMode::Unsupported;

        if stamp_tool_supported && !intercepted {
            let (action, preview) = tile_stamp::handle_tile_stamp_input(
                ui, &response, view, panel_rect, sprite,
                active_tool, active_layer_id,
                primary_tile, secondary_tile, alt_eyedropper,
                primary_flip, secondary_flip,
            );
            stamp_preview_cells = preview;
            if action.is_some() {
                canvas_action = action;
            }
            intercepted = true;
        }

        if !intercepted && !stamp_tool_supported {
            canvas_action = standby::handle_primary_tool_input(
                ui, sprite, view, &response, panel_rect,
                active_tool, active_layer_id, current_frame, symmetry,
                tool_loop, tool_loops_mirror,
                needs_recomposite, stroke_finished,
                selection_mode, alt_eyedropper,
                tilemap_scratch,
                fg_color, bg_color, gradient_shape, dither_pattern,
                crop_state,
                brush_size,
                fill_tolerance,
                fill_contiguous,
                fill_four_connected,
                pre_stroke_snapshot,
            );
        }

        if !stamp_tool_supported {
            let bg_action = standby::handle_secondary_tool_input(
                ui, sprite, view, &response, panel_rect,
                active_tool, active_layer_id, current_frame, symmetry,
                bg_tool_loop, bg_tool_loops_mirror,
                needs_recomposite, bg_stroke_finished,
                alt_eyedropper,
                tilemap_scratch,
                brush_size,
                fg_color, bg_color, gradient_shape, dither_pattern,
                fill_tolerance, fill_contiguous, fill_four_connected,
                pre_stroke_snapshot,
            );
            if canvas_action.is_none() {
                canvas_action = bg_action;
            }
        }
    }

    // ── 4b. Selection preview cursor: show Move icon when hovering inside selection bounding box ──
    if !transform_active && is_selection_tool && response.hovered() {
        if let Some(sel) = selection {
            if let Some(bounds) = sel.bounds() {
                if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                    let (min_x, min_y, max_x, max_y) = bounds;
                    let box_rect = egui::Rect::from_min_max(
                        egui::pos2(
                            geom.img_rect.min.x + min_x as f32 * geom.pixel_size,
                            geom.img_rect.min.y + min_y as f32 * geom.pixel_size,
                        ),
                        egui::pos2(
                            geom.img_rect.min.x + (max_x + 1) as f32 * geom.pixel_size,
                            geom.img_rect.min.y + (max_y + 1) as f32 * geom.pixel_size,
                        ),
                    );
                    if box_rect.contains(pos) {
                        ctx.set_cursor_icon(egui::CursorIcon::Move);
                    }
                }
            }
        }
    }

    // ── 5. Background fill ──
    // Uses "Extreme" from Visuals > Background colors (repurposed as canvas background).
    // This keeps the canvas background independent from panel_fill (toolbar, layers, etc.).
    ui.painter().rect_filled(panel_rect, 0.0, ui.visuals().extreme_bg_color);

    // ── 6. Render canvas image ──
    let move_preview = view.move_preview_offset.and_then(|(dx, dy)| {
        active_layer_id.map(|lid| (lid, dx, dy))
    });
    let scratch_for_render = tilemap_scratch.as_ref().and_then(|s| {
        active_layer_id.map(|lid| (s as &yoyopix_core::Image, lid))
    });

    // ── 6a. Reference bake (on_top == false) ──
    // When the active (or only) reference layer opts to sit BELOW the drawing
    // layers, bake its current frame into the raw canvas buffer instead of
    // painting an overlay. This gives "trace under" behaviour — brush strokes
    // on other layers land on top of the live footage.
    #[cfg(target_arch = "wasm32")]
    let (ref_bake_rgba, ref_bake_meta) = extract_ref_bake(
        sprite, &*view, active_tool, active_layer_id,
    );
    #[cfg(target_arch = "wasm32")]
    if ref_bake_meta.is_some() {
        *needs_recomposite = true;
    }
    #[cfg(target_arch = "wasm32")]
    let ref_bake_owned: Option<RefBakeData<'_>> = match (&ref_bake_rgba, ref_bake_meta) {
        (Some(rgba), Some(meta)) => Some(RefBakeData {
            pos_x: meta.pos_x,
            pos_y: meta.pos_y,
            display_w: meta.display_w,
            display_h: meta.display_h,
            crop_w: meta.crop_w,
            crop_h: meta.crop_h,
            flip_h: meta.flip_h,
            flip_v: meta.flip_v,
            opacity: meta.opacity,
            rgba: rgba.as_slice(),
        }),
        _ => None,
    };
    #[cfg(not(target_arch = "wasm32"))]
    let ref_bake_owned: Option<RefBakeData<'_>> = None;

    render_canvas(
        ctx, ui, sprite, &geom, panel_rect, current_frame, onion_skin,
        move_preview, transform.as_ref(),
        crt_enabled, crt_params,
        canvas_texture_handle, needs_recomposite, tiled_mode,
        scratch_for_render,
        display_settings,
        custom_uniforms,
        ref_bake_owned.as_ref(),
    );

    // ── 6b. Live Capture Reference overlay ──
    // Paints above the canvas texture (above onion skin for now); see function doc.
    #[cfg(target_arch = "wasm32")]
    {
        // Live drag preview for Move tool on a reference layer: the committed
        // pos_x/pos_y only change on release, but we want the overlay to track
        // the cursor during the drag.
        let preview_offset = if active_tool == ActiveTool::Move {
            let active_is_ref = active_layer_id
                .and_then(|lid| sprite.get_layer(lid))
                .map_or(false, |l| l.is_reference());
            if active_is_ref {
                view.move_preview_offset
            } else {
                None
            }
        } else {
            None
        };
        let active_is_ref_for_outline = active_layer_id
            .and_then(|lid| sprite.get_layer(lid))
            .map_or(false, |l| l.is_reference());
        render_reference_overlay(ctx, ui, sprite, &geom, preview_offset, active_is_ref_for_outline);
    }

    // ── 7. Draw overlays ──
    // Build tile stamp preview if in stamp mode with a supported tool
    let stamp_preview_data = if show_tileset_sidebar
        && tile_stamp::tool_to_stamp_mode(active_tool) != tile_stamp::TileStampMode::Unsupported
    {
        // Get tilemap info for preview
        active_layer_id
            .and_then(|id| sprite.get_layer(id))
            .and_then(|l| match l {
                yoyopix_core::Layer::Tilemap(tm) => {
                    let ts = sprite.get_tileset(tm.tileset_id)?;
                    // Compute hover grid cell
                    let hover_cell = ui.input(|i| i.pointer.latest_pos()).and_then(|pos| {
                        if panel_rect.contains(pos) {
                            let cp = view.screen_to_canvas(pos, panel_rect, sprite.width(), sprite.height());
                            Some(tile_stamp::pixel_to_grid(cp.x, cp.y, ts.tile_width, ts.tile_height))
                        } else {
                            None
                        }
                    });
                    // Get or create tile preview texture (with flip flags baked in)
                    let tile_idx = primary_tile;
                    let tile_texture = if tile_idx > 0 {
                        tile_preview_texture(ctx, ts, tile_idx, primary_flip)
                    } else {
                        None
                    };
                    Some(overlays::TileStampPreview {
                        tile_texture,
                        tile_w: ts.tile_width,
                        tile_h: ts.tile_height,
                        hover_cell,
                        preview_cells: stamp_preview_cells,
                        grid_w: tm.grid_width,
                        grid_h: tm.grid_height,
                        stamp_flip: primary_flip,
                    })
                }
                _ => None,
            })
    } else {
        None
    };

    overlays::draw_canvas_overlays(
        ctx, ui, sprite, view, panel_rect, &geom,
        active_tool, symmetry, selection, transform.as_ref(),
        show_pixel_grid, brush_size, brush_shape,
        text_state, resize_preview,
        stamp_preview_data.as_ref(),
        crop_state.as_ref(),
        display_settings.grid_color, display_settings.grid_stroke_width,
        brush_preview_settings, fg_color,
        shade_ramp,
    );

    // ── Update last canvas cursor for preview window brush overlay ──
    if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
        if panel_rect.contains(pos) {
            let cp = view.screen_to_canvas(pos, panel_rect, sprite.width(), sprite.height());
            view.last_canvas_cursor = Some((cp.x, cp.y));
        } else {
            view.last_canvas_cursor = None;
        }
    } else {
        view.last_canvas_cursor = None;
    }

    // ── 8. Eyedropper cursor (drawn for Alt-hold override or Eyedropper tool) ──
    if (alt_eyedropper || active_tool == ActiveTool::Eyedropper) && response.hovered() {
        if let Some(mouse_pos) = ui.input(|i| i.pointer.latest_pos()) {
            let icon_size = 22.0;
            // Position icon so the tip (lower-left of the rotated dropper) is at cursor
            let icon_rect = egui::Rect::from_min_size(
                egui::pos2(mouse_pos.x - 2.0, mouse_pos.y - icon_size + 2.0),
                egui::vec2(icon_size, icon_size),
            );
            let cursor_color = egui::Color32::WHITE;
            paint_eyedropper_icon(ui.painter(), icon_rect, cursor_color);
        }
    }

    // ── 8b. Clone Stamp source crosshair ──
    // Shows where the clone tool is sampling from. Moves dynamically during painting:
    // - Before painting: static at clone_source
    // - During painting: moves in lockstep with the brush (source + mouse_delta)
    // Note: clone_source and clone_first_dest are in image-local coordinates (cel offset subtracted).
    if active_tool == ActiveTool::CloneStamp {
        if let Some(src) = clone_source {
            let geom = DisplayGeometry::compute(view, panel_rect, sprite);
            let pixel_size = geom.pixel_size;
            let img_rect = geom.img_rect;

            // Get cel offset to convert image coords → canvas coords for display
            let cel_off = get_cel_offset(sprite, active_layer_id, current_frame);

            // Compute dynamic crosshair position (in image-local coords).
            // Use clone_first_dest (aligned, persisted) or clone_stamp_first_click (current stroke).
            let effective_first_dest = clone_first_dest.or(view.clone_stamp_first_click);
            let crosshair_img = if let Some(first_dest) = effective_first_dest {
                // Painting active (or aligned offset established): move with mouse
                if let Some(mouse_pos) = ui.input(|i| i.pointer.latest_pos()) {
                    let mouse_canvas = view.screen_to_canvas(
                        mouse_pos, panel_rect, sprite.width(), sprite.height(),
                    );
                    // Convert mouse to image-local coords
                    let mouse_img_x = mouse_canvas.x - cel_off.x;
                    let mouse_img_y = mouse_canvas.y - cel_off.y;
                    // crosshair = mouse_img + offset, where offset = src - first_dest
                    let offset_x = src.x - first_dest.x;
                    let offset_y = src.y - first_dest.y;
                    yoyopix_core::Point::new(mouse_img_x + offset_x, mouse_img_y + offset_y)
                } else {
                    src
                }
            } else {
                // No painting yet — static at source position
                src
            };

            // Convert image-local coords → canvas coords → screen coords for display
            let canvas_x = crosshair_img.x + cel_off.x;
            let canvas_y = crosshair_img.y + cel_off.y;
            let sx = img_rect.left() + (canvas_x as f32 + 0.5) * pixel_size;
            let sy = img_rect.top() + (canvas_y as f32 + 0.5) * pixel_size;
            let center = egui::pos2(sx, sy);
            let painter = ui.painter();
            let cross_color = egui::Color32::from_rgb(0, 255, 255); // cyan
            let arm = 8.0_f32.max(pixel_size * 2.0);
            let stroke = egui::Stroke::new(1.5, cross_color);
            // Draw crosshair
            painter.line_segment([egui::pos2(center.x - arm, center.y), egui::pos2(center.x + arm, center.y)], stroke);
            painter.line_segment([egui::pos2(center.x, center.y - arm), egui::pos2(center.x, center.y + arm)], stroke);
            // Draw circle around center
            painter.circle_stroke(center, arm * 0.6, stroke);
            ctx.request_repaint(); // Keep updating while hovering
        }
    }

    canvas_action
}

// ── Extracted sub-functions ─────────────────────────────────────────────────

fn handle_navigation(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    view: &mut CanvasViewState,
    response: &egui::Response,
    needs_recomposite: &mut bool,
    panel_rect: egui::Rect,
) -> bool {
    // Zoom with scroll wheel (smooth_scroll_delta is spread over frames, so scale proportionally)
    let scroll_delta = ui.input(|i| i.smooth_scroll_delta.y);
    if scroll_delta != 0.0 && response.hovered() {
        let zoom_factor = 1.003_f32.powf(scroll_delta);
        let new_zoom = (view.zoom * zoom_factor).clamp(0.1, 64.0);
        let actual_factor = new_zoom / view.zoom;

        // Adjust pan so the point under the cursor stays fixed
        if view.zoom_to_cursor {
            if let Some(mouse) = ui.input(|i| i.pointer.latest_pos()) {
                let cx = panel_rect.center().x;
                let cy = panel_rect.center().y;
                // rel = mouse offset from panel center, minus current pan
                // After zoom, pan must shift so that same canvas point stays under cursor
                view.pan_x = (mouse.x - cx) - (mouse.x - cx - view.pan_x) * actual_factor;
                view.pan_y = (mouse.y - cy) - (mouse.y - cy - view.pan_y) * actual_factor;
            }
        }

        view.zoom = new_zoom;
        *needs_recomposite = true;
    }

    // Pan with middle mouse button
    let middle_pressed = ui.input(|i| i.pointer.middle_down());
    if middle_pressed {
        ctx.set_cursor_icon(egui::CursorIcon::None);
        if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
            if let Some(tex) = hand_cursor_texture(ctx) {
                let cursor_size = 16.0;
                let cursor_rect = egui::Rect::from_min_size(
                    egui::pos2(pos.x - cursor_size / 2.0, pos.y - cursor_size / 2.0),
                    egui::vec2(cursor_size, cursor_size),
                );
                let foreground = ctx.layer_painter(egui::LayerId::new(
                    egui::Order::Foreground,
                    egui::Id::new("hand_cursor"),
                ));
                foreground.image(
                    tex.id(),
                    cursor_rect,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    egui::Color32::WHITE,
                );
            }
        }
    }
    let was_panning = view.is_panning;
    if middle_pressed && response.hovered() {
        if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
            if let Some(last) = view.last_pan_pos {
                view.pan_x += pos.x - last.x;
                view.pan_y += pos.y - last.y;
                *needs_recomposite = true;
            }
            view.last_pan_pos = Some(pos);
            view.is_panning = true;
        }
    } else {
        view.last_pan_pos = None;
        view.is_panning = false;
    }

    was_panning
}

fn render_canvas(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    sprite: &Sprite,
    geom: &DisplayGeometry,
    panel_rect: egui::Rect,
    current_frame: FrameIndex,
    onion_skin: &OnionSkinSettings,
    move_preview: Option<(LayerId, i32, i32)>,
    transform: Option<&TransformState>,
    crt_enabled: bool,
    crt_params: &CrtParams,
    canvas_texture_handle: &mut Option<egui::TextureHandle>,
    needs_recomposite: &mut bool,
    tiled_mode: bool,
    tilemap_scratch: Option<(&yoyopix_core::Image, LayerId)>,
    display: &crate::app::CanvasDisplaySettings,
    custom_uniforms: Option<crate::panels::canvas_callback::CustomUniformData>,
    ref_bake: Option<&RefBakeData<'_>>,
) {
    if crt_enabled {
        let raw_buf = build_raw_canvas_buffer(sprite, current_frame, onion_skin, move_preview, transform, tilemap_scratch, display.checker_size, display.checker_light, display.checker_dark, ref_bake);
        let callback = CrtPaintCallback {
            rgba_buffer: raw_buf,
            canvas_width: sprite.width(),
            canvas_height: sprite.height(),
            params: *crt_params,
            custom_uniforms,
        };
        let cb = egui_wgpu::Callback::new_paint_callback(geom.img_rect, callback);
        ui.painter().add(cb);
    } else {
        if *needs_recomposite || canvas_texture_handle.is_none() {
            let color_image = build_color_image_fast(sprite, current_frame, onion_skin, move_preview, transform, tilemap_scratch, display.checker_size, display.checker_light, display.checker_dark, ref_bake);

            let texture_options = egui::TextureOptions {
                magnification: egui::TextureFilter::Nearest,
                minification: egui::TextureFilter::Nearest,
                ..Default::default()
            };

            match canvas_texture_handle {
                Some(handle) => {
                    handle.set(color_image, texture_options);
                }
                None => {
                    *canvas_texture_handle = Some(ctx.load_texture(
                        "canvas",
                        color_image,
                        texture_options,
                    ));
                }
            }

            *needs_recomposite = false;
        }

        if let Some(handle) = canvas_texture_handle {
            if tiled_mode {
                let tint_dim = egui::Color32::from_rgba_unmultiplied(180, 180, 180, 200);
                let img_x = geom.img_rect.min.x;
                let img_y = geom.img_rect.min.y;
                for ty in -1..=1_i32 {
                    for tx in -1..=1_i32 {
                        let offset_x = tx as f32 * geom.display_w;
                        let offset_y = ty as f32 * geom.display_h;
                        let tile_rect = egui::Rect::from_min_size(
                            egui::pos2(img_x + offset_x, img_y + offset_y),
                            egui::vec2(geom.display_w, geom.display_h),
                        );

                        if tile_rect.intersects(panel_rect) {
                            let tint = if tx == 0 && ty == 0 {
                                egui::Color32::WHITE
                            } else {
                                tint_dim
                            };

                            ui.painter().image(
                                handle.id(),
                                tile_rect,
                                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                tint,
                            );
                        }
                    }
                }

                let main_stroke = egui::Stroke::new(2.0, egui::Color32::from_rgb(100, 200, 100));
                ui.painter().rect_stroke(geom.img_rect, 0.0, main_stroke, egui::StrokeKind::Outside);
            } else {
                ui.painter().image(
                    handle.id(),
                    geom.img_rect,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    egui::Color32::WHITE,
                );
            }
        }
    }
}

/// Paint the active Live Capture Reference layer (if any) as an overlay on top
/// of the canvas texture.
///
/// B1 limitations:
/// - Paints above the canvas texture (so above onion skin, since onion is baked
///   into that texture). User controls visibility with the layer opacity slider.
///   True "below onion skin" z-order needs frame-buffer-level compositing; TODO.
/// - One reference layer at a time (first one found wins).
/// - No flip / crop / pixel-snap handling yet (those are Phase C / B2).
#[cfg(target_arch = "wasm32")]
fn render_reference_overlay(
    ctx: &egui::Context,
    ui: &egui::Ui,
    sprite: &Sprite,
    geom: &DisplayGeometry,
    drag_preview: Option<(i32, i32)>,
    is_active: bool,
) {
    use yoyopix_core::ReferenceState;

    let ref_layer_id = match sprite.find_reference_layer() {
        Some(id) => id,
        None => return,
    };
    let layer = match sprite.get_layer(ref_layer_id) {
        Some(l) => l,
        None => return,
    };
    if !layer.is_visible() {
        return;
    }
    let rl = match layer {
        Layer::Reference(r) => r,
        _ => return, // find_reference_layer guarantees this but be safe
    };

    // Request frequent repaints while a capture is active so web_capture::tick
    // runs at ~30 fps regardless of user activity.
    ctx.request_repaint_after(std::time::Duration::from_millis(33));

    // Apply live drag preview offset (Move tool held over the reference layer).
    let (off_x, off_y) = drag_preview.unwrap_or((0, 0));

    // Selection outline when this layer is the active layer — gives the user
    // a visible extent to click/drag against even if the reference is highly
    // transparent or (in "Behind" mode) baked under opaque drawings.
    if is_active {
        let rect = egui::Rect::from_min_size(
            geom.img_rect.min
                + egui::vec2(
                    (rl.pos_x + off_x) as f32 * geom.pixel_size,
                    (rl.pos_y + off_y) as f32 * geom.pixel_size,
                ),
            egui::vec2(
                (rl.display_w.max(1) as f32) * geom.pixel_size,
                (rl.display_h.max(1) as f32) * geom.pixel_size,
            ),
        );
        ui.painter().rect_stroke(
            rect,
            0.0,
            egui::Stroke::new(1.0, egui::Color32::from_rgb(120, 180, 255)),
            egui::StrokeKind::Outside,
        );
    }

    // Disconnected path: draw a grey placeholder at the layer's rect. Skip if
    // we have a frozen frame — that still renders even without a live source.
    if rl.state == ReferenceState::Disconnected && rl.frozen_frame.is_none() {
        let rect = egui::Rect::from_min_size(
            geom.img_rect.min
                + egui::vec2(
                    (rl.pos_x + off_x) as f32 * geom.pixel_size,
                    (rl.pos_y + off_y) as f32 * geom.pixel_size,
                ),
            egui::vec2(
                (rl.display_w.max(32) as f32) * geom.pixel_size,
                (rl.display_h.max(32) as f32) * geom.pixel_size,
            ),
        );
        let painter = ui.painter();
        painter.rect_filled(rect, 0.0, egui::Color32::from_rgba_unmultiplied(40, 40, 50, 180));
        painter.rect_stroke(
            rect,
            0.0,
            egui::Stroke::new(1.0, egui::Color32::from_rgb(120, 120, 140)),
            egui::StrokeKind::Inside,
        );
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "Reference disconnected",
            egui::FontId::proportional(13.0),
            egui::Color32::from_rgb(200, 200, 210),
        );
        return;
    }

    // When the user asked for the reference to sit BEHIND drawings, the frame
    // is composited into the raw canvas buffer — skip the overlay paint.
    if !rl.on_top {
        return;
    }

    // Choose the source of pixels: frozen snapshot wins over live capture.
    // `counter` is a monotonic cache key — `u64::MAX` for the static frozen
    // image, the live frame counter for streaming. Using a distinct cache slot
    // for frozen vs live avoids re-uploading on every Freeze/Unfreeze toggle.
    let options = egui::TextureOptions {
        magnification: egui::TextureFilter::Linear,
        minification: egui::TextureFilter::Linear,
        ..Default::default()
    };
    let tex_id = egui::Id::new(("reference_tex", ref_layer_id.0));
    let counter_id = egui::Id::new(("reference_tex_counter", ref_layer_id.0));
    let last_counter: u64 = ctx
        .data_mut(|d| d.get_temp::<u64>(counter_id))
        .unwrap_or(0);
    let mut tex: Option<egui::TextureHandle> =
        ctx.data_mut(|d| d.get_temp::<egui::TextureHandle>(tex_id));

    let (pixels, w, h, counter): (Option<Vec<u8>>, u32, u32, u64) = if let Some(frozen) = &rl.frozen_frame {
        // Use frozen; cache keyed on u64::MAX so we don't re-upload each tick.
        (Some(frozen.data().to_vec()), frozen.width(), frozen.height(), u64::MAX)
    } else {
        let _ = crate::web_capture::tick(rl.crop_x, rl.crop_y, rl.crop_w, rl.crop_h);
        let c = crate::web_capture::frame_counter();
        if c == 0 { return; }
        let Some((cw, ch)) = crate::web_capture::cached_dims() else { return };
        let Some(rgba) = crate::web_capture::cached_rgba() else { return };
        let expected = (cw as usize) * (ch as usize) * 4;
        if rgba.len() < expected { return; }
        (Some(rgba), cw, ch, c)
    };

    if (last_counter != counter || tex.is_none()) && pixels.is_some() {
        let rgba = pixels.unwrap();
        let expected = (w as usize) * (h as usize) * 4;
        if rgba.len() >= expected {
            let color_image = egui::ColorImage::from_rgba_unmultiplied(
                [w as usize, h as usize],
                &rgba[..expected],
            );
            match &mut tex {
                Some(handle) => handle.set(color_image, options),
                None => {
                    tex = Some(ctx.load_texture("reference_overlay", color_image, options));
                }
            }
            if let Some(ref handle) = tex {
                ctx.data_mut(|d| {
                    d.insert_temp(tex_id, handle.clone());
                    d.insert_temp(counter_id, counter);
                });
            }
        }
    }

    let handle = match tex {
        Some(h) => h,
        None => return,
    };

    // Paint at the layer's canvas-space rect (plus any drag preview offset).
    let rect = egui::Rect::from_min_size(
        geom.img_rect.min
            + egui::vec2(
                (rl.pos_x + off_x) as f32 * geom.pixel_size,
                (rl.pos_y + off_y) as f32 * geom.pixel_size,
            ),
        egui::vec2(
            (rl.display_w as f32) * geom.pixel_size,
            (rl.display_h as f32) * geom.pixel_size,
        ),
    );
    // Opacity from common.opacity (u8, 0..=255).
    let alpha = layer.common().opacity;
    let tint = egui::Color32::from_rgba_unmultiplied(255, 255, 255, alpha);

    // Per-vertex UVs so flip_h / flip_v actually take effect. `painter.image()`
    // with a normalized Rect won't do the mirror, so we build the mesh ourselves.
    let (u0, u1) = if rl.flip_h { (1.0_f32, 0.0) } else { (0.0, 1.0) };
    let (v0, v1) = if rl.flip_v { (1.0_f32, 0.0) } else { (0.0, 1.0) };
    let mut mesh = egui::epaint::Mesh::with_texture(handle.id().into());
    let idx = mesh.vertices.len() as u32;
    mesh.vertices.push(egui::epaint::Vertex {
        pos: rect.left_top(),
        uv: egui::pos2(u0, v0),
        color: tint,
    });
    mesh.vertices.push(egui::epaint::Vertex {
        pos: rect.right_top(),
        uv: egui::pos2(u1, v0),
        color: tint,
    });
    mesh.vertices.push(egui::epaint::Vertex {
        pos: rect.right_bottom(),
        uv: egui::pos2(u1, v1),
        color: tint,
    });
    mesh.vertices.push(egui::epaint::Vertex {
        pos: rect.left_bottom(),
        uv: egui::pos2(u0, v1),
        color: tint,
    });
    mesh.add_triangle(idx, idx + 1, idx + 2);
    mesh.add_triangle(idx + 2, idx + 3, idx);
    ui.painter().add(egui::epaint::Shape::mesh(mesh));
}

/// Apply a blend mode to source and destination RGB values (all 0-255 range).
/// Returns the blended (r, g, b) as u16 values in 0-255 range.
#[inline]
fn apply_blend_mode(mode: BlendMode, sr: u16, sg: u16, sb: u16, dr: u16, dg: u16, db: u16) -> (u16, u16, u16) {
    match mode {
        BlendMode::Normal => (sr, sg, sb),
        BlendMode::Multiply => (
            sr * dr / 255,
            sg * dg / 255,
            sb * db / 255,
        ),
        BlendMode::Screen => (
            sr + dr - sr * dr / 255,
            sg + dg - sg * dg / 255,
            sb + db - sb * db / 255,
        ),
        BlendMode::Overlay => (
            blend_overlay_ch(dr, sr),
            blend_overlay_ch(dg, sg),
            blend_overlay_ch(db, sb),
        ),
        BlendMode::Darken => (
            sr.min(dr),
            sg.min(dg),
            sb.min(db),
        ),
        BlendMode::Lighten => (
            sr.max(dr),
            sg.max(dg),
            sb.max(db),
        ),
        BlendMode::ColorDodge => (
            blend_dodge_ch(dr, sr),
            blend_dodge_ch(dg, sg),
            blend_dodge_ch(db, sb),
        ),
        BlendMode::ColorBurn => (
            blend_burn_ch(dr, sr),
            blend_burn_ch(dg, sg),
            blend_burn_ch(db, sb),
        ),
        BlendMode::HardLight => (
            blend_overlay_ch(sr, dr),
            blend_overlay_ch(sg, dg),
            blend_overlay_ch(sb, db),
        ),
        BlendMode::SoftLight => (
            blend_soft_light_ch(dr, sr),
            blend_soft_light_ch(dg, sg),
            blend_soft_light_ch(db, sb),
        ),
        BlendMode::Difference => (
            if sr > dr { sr - dr } else { dr - sr },
            if sg > dg { sg - dg } else { dg - sg },
            if sb > db { sb - db } else { db - sb },
        ),
        BlendMode::Exclusion => (
            sr + dr - 2 * sr * dr / 255,
            sg + dg - 2 * sg * dg / 255,
            sb + db - 2 * sb * db / 255,
        ),
        BlendMode::Addition => (
            (sr + dr).min(255),
            (sg + dg).min(255),
            (sb + db).min(255),
        ),
        BlendMode::Subtract => (
            if dr > sr { dr - sr } else { 0 },
            if dg > sg { dg - sg } else { 0 },
            if db > sb { db - sb } else { 0 },
        ),
        BlendMode::Divide => (
            if sr > 0 { (dr * 255 / sr).min(255) } else { 255 },
            if sg > 0 { (dg * 255 / sg).min(255) } else { 255 },
            if sb > 0 { (db * 255 / sb).min(255) } else { 255 },
        ),
        // HSL blend modes: simplified implementations
        BlendMode::HslHue | BlendMode::HslSaturation |
        BlendMode::HslColor | BlendMode::HslLuminosity => {
            blend_hsl(mode, sr, sg, sb, dr, dg, db)
        }
    }
}

#[inline]
fn blend_overlay_ch(base: u16, blend: u16) -> u16 {
    if base < 128 {
        2 * base * blend / 255
    } else {
        255 - 2 * (255 - base) * (255 - blend) / 255
    }
}

#[inline]
fn blend_dodge_ch(base: u16, blend: u16) -> u16 {
    if blend >= 255 { 255 }
    else { (base * 255 / (255 - blend)).min(255) }
}

#[inline]
fn blend_burn_ch(base: u16, blend: u16) -> u16 {
    if blend == 0 { 0 }
    else { 255u16.saturating_sub((255 - base) * 255 / blend) }
}

#[inline]
fn blend_soft_light_ch(base: u16, blend: u16) -> u16 {
    // Use f32 to avoid overflow
    let b = base as f32 / 255.0;
    let s = blend as f32 / 255.0;

    let result = if s <= 0.5 {
        b - (1.0 - 2.0 * s) * b * (1.0 - b)
    } else {
        let d = if b <= 0.25 {
            ((16.0 * b - 12.0) * b + 4.0) * b
        } else {
            b.sqrt()
        };
        b + (2.0 * s - 1.0) * (d - b)
    };

    (result.clamp(0.0, 1.0) * 255.0).round() as u16
}

/// HSL blend modes: convert to HSL, blend, convert back.
fn blend_hsl(mode: BlendMode, sr: u16, sg: u16, sb: u16, dr: u16, dg: u16, db: u16) -> (u16, u16, u16) {
    let (sh, ss, sl) = rgb_to_hsl(sr, sg, sb);
    let (dh, ds, dl) = rgb_to_hsl(dr, dg, db);

    match mode {
        BlendMode::HslHue => hsl_to_rgb(sh, ds, dl),
        BlendMode::HslSaturation => hsl_to_rgb(dh, ss, dl),
        BlendMode::HslColor => hsl_to_rgb(sh, ss, dl),
        BlendMode::HslLuminosity => hsl_to_rgb(dh, ds, sl),
        _ => (sr, sg, sb),
    }
}

fn rgb_to_hsl(r: u16, g: u16, b: u16) -> (f32, f32, f32) {
    let rf = r as f32 / 255.0;
    let gf = g as f32 / 255.0;
    let bf = b as f32 / 255.0;

    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let l = (max + min) / 2.0;

    if (max - min).abs() < 1e-6 {
        return (0.0, 0.0, l);
    }

    let d = max - min;
    let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };

    let h = if (max - rf).abs() < 1e-6 {
        ((gf - bf) / d) % 6.0
    } else if (max - gf).abs() < 1e-6 {
        (bf - rf) / d + 2.0
    } else {
        (rf - gf) / d + 4.0
    };

    let h = (h * 60.0 + 360.0) % 360.0;
    (h, s, l)
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> (u16, u16, u16) {
    if s.abs() < 1e-6 {
        let v = (l * 255.0).round() as u16;
        return (v, v, v);
    }

    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;

    let h_norm = h / 360.0;

    let r = hue_to_rgb(p, q, h_norm + 1.0 / 3.0);
    let g = hue_to_rgb(p, q, h_norm);
    let b = hue_to_rgb(p, q, h_norm - 1.0 / 3.0);

    ((r * 255.0).round() as u16, (g * 255.0).round() as u16, (b * 255.0).round() as u16)
}

fn hue_to_rgb(p: f32, q: f32, mut t: f32) -> f32 {
    if t < 0.0 { t += 1.0; }
    if t > 1.0 { t -= 1.0; }

    if t < 1.0 / 6.0 {
        p + (q - p) * 6.0 * t
    } else if t < 1.0 / 2.0 {
        q
    } else if t < 2.0 / 3.0 {
        p + (q - p) * (2.0 / 3.0 - t) * 6.0
    } else {
        p
    }
}

/// Constrain `end` so the bounding box from `start` to `end` is square,
/// matching Aseprite's Shift behaviour for rect/ellipse tools.
/// The larger of |dx|, |dy| wins; signs are preserved.
pub(super) fn constrain_to_square(start: Point, end: Point) -> Point {
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    let size = dx.abs().max(dy.abs());
    Point::new(
        start.x + size * dx.signum(),
        start.y + size * dy.signum(),
    )
}

/// Given a center point and a current mouse position, compute the two
/// opposite corners for center-expand (Ctrl) mode:
///   p0 = center - delta,  p1 = center + delta
pub(super) fn center_expand_corners(center: Point, cur: Point) -> (Point, Point) {
    let dx = cur.x - center.x;
    let dy = cur.y - center.y;
    (
        Point::new(center.x - dx, center.y - dy),
        Point::new(center.x + dx, center.y + dy),
    )
}

/// Returns true for tools where Shift should lock to a square bounding box.
pub(super) fn tool_uses_shift_constrain(tool: ActiveTool) -> bool {
    matches!(
        tool,
        ActiveTool::Rectangle
            | ActiveTool::FilledRect
            | ActiveTool::Ellipse
            | ActiveTool::FilledEllipse
            | ActiveTool::Line
    )
}

/// Returns true for tools where Ctrl draws from the center outward.
pub(super) fn tool_uses_center_expand(tool: ActiveTool) -> bool {
    matches!(
        tool,
        ActiveTool::Rectangle
            | ActiveTool::FilledRect
            | ActiveTool::Ellipse
            | ActiveTool::FilledEllipse
    )
}

/// Helper: get the cel position offset for the active layer at the given frame.
pub(super) fn get_cel_offset(sprite: &Sprite, active_layer_id: Option<LayerId>, frame: FrameIndex) -> Point {
    let layer_id = match active_layer_id.or_else(|| sprite.first_image_layer_id()) {
        Some(id) => id,
        None => return Point::new(0, 0),
    };
    match sprite.get_cel(layer_id, frame) {
        Some(cel) => cel.position,
        None => Point::new(0, 0),
    }
}

/// Helper: get the image reference for the active layer at the given frame.
pub(super) fn get_active_image(sprite: &Sprite, active_layer_id: Option<LayerId>, frame: FrameIndex) -> Option<yoyopix_core::cel::ImageRef> {
    let layer_id = active_layer_id.or_else(|| sprite.first_image_layer_id())?;
    let cel = sprite.get_cel(layer_id, frame)?;
    Some(cel.image.clone())
}

/// Composite a rendered layer-style effect onto the output buffer.
fn composite_effect_to_buffer(
    buf: &mut [u8],
    canvas_w: usize,
    canvas_h: usize,
    effect: &RenderedEffect,
    blend_mode: BlendMode,
) {
    let ew = effect.w as usize;
    let eh = effect.h as usize;
    for ey in 0..eh {
        let dy = effect.y + ey as i32;
        if dy < 0 || dy >= canvas_h as i32 { continue; }
        let dy = dy as usize;
        for ex in 0..ew {
            let dxv = effect.x + ex as i32;
            if dxv < 0 || dxv >= canvas_w as i32 { continue; }
            let dx = dxv as usize;

            let src_off = (ey * ew + ex) * 4;
            let sa = effect.data[src_off + 3] as u16;
            if sa == 0 { continue; }

            let sr = effect.data[src_off] as u16;
            let sg = effect.data[src_off + 1] as u16;
            let sb = effect.data[src_off + 2] as u16;

            let dst_off = (dy * canvas_w + dx) * 4;
            let dr = buf[dst_off] as u16;
            let dg = buf[dst_off + 1] as u16;
            let db = buf[dst_off + 2] as u16;
            let da = buf[dst_off + 3] as u16;

            let (br, bg, bb) = apply_blend_mode(blend_mode, sr, sg, sb, dr, dg, db);

            if sa == 255 {
                buf[dst_off] = br.min(255) as u8;
                buf[dst_off + 1] = bg.min(255) as u8;
                buf[dst_off + 2] = bb.min(255) as u8;
                buf[dst_off + 3] = 255;
            } else {
                let sa32 = sa as u32;
                let da32 = da as u32;
                let br32 = br as u32;
                let bg32 = bg as u32;
                let bb32 = bb as u32;
                let dr32 = dr as u32;
                let dg32 = dg as u32;
                let db32 = db as u32;
                let inv = 255 - sa32;
                let out_a = sa32 + da32 * inv / 255;
                if out_a == 0 { continue; }
                buf[dst_off] = ((br32 * sa32 + dr32 * da32 * inv / 255) / out_a).min(255) as u8;
                buf[dst_off + 1] = ((bg32 * sa32 + dg32 * da32 * inv / 255) / out_a).min(255) as u8;
                buf[dst_off + 2] = ((bb32 * sa32 + db32 * da32 * inv / 255) / out_a).min(255) as u8;
                buf[dst_off + 3] = out_a.min(255) as u8;
            }
        }
    }
}

/// Render all layer-style effects for a layer (both "below" and "above" effects).
/// Returns (below_effects, above_effects) to composite before/after the layer pixels.
fn render_layer_style_effects(
    style: &LayerStyle,
    alpha_mask: &[u8],
    cel_x: i32,
    cel_y: i32,
    cel_w: u32,
    cel_h: u32,
    canvas_w: u32,
    canvas_h: u32,
) -> (Vec<(RenderedEffect, BlendMode)>, Vec<(RenderedEffect, BlendMode)>) {
    let mut below = Vec::new();
    let mut above = Vec::new();

    // Below effects: Drop Shadow, Outer Glow
    if let Some(ref ds) = style.drop_shadow {
        if ds.enabled {
            if let Some(eff) = layer_style_render::render_drop_shadow(
                alpha_mask, cel_x, cel_y, cel_w, cel_h, canvas_w, canvas_h, ds,
            ) {
                below.push((eff, ds.blend_mode));
            }
        }
    }
    if let Some(ref og) = style.outer_glow {
        if og.enabled {
            if let Some(eff) = layer_style_render::render_outer_glow(
                alpha_mask, cel_x, cel_y, cel_w, cel_h, canvas_w, canvas_h, og,
            ) {
                below.push((eff, og.blend_mode));
            }
        }
    }

    // Above effects: Inner Shadow, Inner Glow, Stroke
    if let Some(ref is) = style.inner_shadow {
        if is.enabled {
            if let Some(eff) = layer_style_render::render_inner_shadow(
                alpha_mask, cel_x, cel_y, cel_w, cel_h, canvas_w, canvas_h, is,
            ) {
                above.push((eff, is.blend_mode));
            }
        }
    }
    if let Some(ref ig) = style.inner_glow {
        if ig.enabled {
            if let Some(eff) = layer_style_render::render_inner_glow(
                alpha_mask, cel_x, cel_y, cel_w, cel_h, canvas_w, canvas_h, ig,
            ) {
                above.push((eff, ig.blend_mode));
            }
        }
    }
    if let Some(ref st) = style.stroke {
        if st.enabled {
            if let Some(eff) = layer_style_render::render_stroke(
                alpha_mask, cel_x, cel_y, cel_w, cel_h, canvas_w, canvas_h, st,
            ) {
                // Stroke position determines if it goes below or above
                match st.position {
                    yoyopix_core::StrokePosition::Outside => below.push((eff, st.blend_mode)),
                    _ => above.push((eff, st.blend_mode)),
                }
            }
        }
    }

    (below, above)
}

