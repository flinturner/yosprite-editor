use egui;
use yoyopix_core::{Sprite, Layer, LayerId, TileFlipFlags, pack_tile};
use crate::panels::toolbar::ActiveTool;
use super::CanvasAction;
use super::CanvasViewState;

// ── Tool-to-stamp mapping ──

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TileStampMode {
    /// Freehand: accumulate stamps along drag path (Pencil, Eraser).
    Freehand,
    /// Two-point preview: show shape preview during drag, commit on release.
    TwoPoint(TwoPointShape),
    /// Single-click action (FloodFill, Eyedropper).
    SingleClick(SingleClickAction),
    /// Tool not supported in stamp mode — fall through to normal behavior.
    Unsupported,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TwoPointShape {
    Line,
    RectOutline,
    RectFilled,
    EllipseOutline,
    EllipseFilled,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SingleClickAction {
    FloodFill,
    Eyedropper,
}

pub fn tool_to_stamp_mode(tool: ActiveTool) -> TileStampMode {
    match tool {
        ActiveTool::Pencil => TileStampMode::Freehand,
        ActiveTool::Eraser => TileStampMode::Freehand,
        ActiveTool::Line => TileStampMode::TwoPoint(TwoPointShape::Line),
        ActiveTool::Rectangle => TileStampMode::TwoPoint(TwoPointShape::RectOutline),
        ActiveTool::FilledRect => TileStampMode::TwoPoint(TwoPointShape::RectFilled),
        ActiveTool::Ellipse => TileStampMode::TwoPoint(TwoPointShape::EllipseOutline),
        ActiveTool::FilledEllipse => TileStampMode::TwoPoint(TwoPointShape::EllipseFilled),
        ActiveTool::FloodFill => TileStampMode::SingleClick(SingleClickAction::FloodFill),
        ActiveTool::Eyedropper => TileStampMode::SingleClick(SingleClickAction::Eyedropper),
        _ => TileStampMode::Unsupported,
    }
}

// ── Grid rasterization (delegate to yoyopix_algo at grid resolution) ──

fn rasterize_two_point(shape: TwoPointShape, gx0: i32, gy0: i32, gx1: i32, gy1: i32) -> Vec<(i32, i32)> {
    match shape {
        TwoPointShape::Line => yoyopix_algo::bresenham_line(gx0, gy0, gx1, gy1),
        TwoPointShape::RectOutline => yoyopix_algo::rect_outline(gx0, gy0, gx1, gy1),
        TwoPointShape::RectFilled => yoyopix_algo::rect_filled(gx0, gy0, gx1, gy1),
        TwoPointShape::EllipseOutline => yoyopix_algo::ellipse_outline(gx0, gy0, gx1, gy1),
        TwoPointShape::EllipseFilled => yoyopix_algo::ellipse_filled(gx0, gy0, gx1, gy1),
    }
}

// ── Pixel-to-grid conversion ──

pub fn pixel_to_grid(canvas_x: i32, canvas_y: i32, tile_w: u32, tile_h: u32) -> (i32, i32) {
    let tw = tile_w as i32;
    let th = tile_h as i32;
    let gx = if canvas_x >= 0 { canvas_x / tw } else { (canvas_x - tw + 1) / tw };
    let gy = if canvas_y >= 0 { canvas_y / th } else { (canvas_y - th + 1) / th };
    (gx, gy)
}

// ── Stamp state (persisted in egui temp memory across frames) ──

#[derive(Clone, Debug, Default)]
struct FreehandState {
    active: bool,
    is_secondary: bool,
    last_cell: (i32, i32),
    stroke_changes: Vec<(u32, u32, u16, u16)>,
}

#[derive(Clone, Debug, Default)]
struct TwoPointState {
    active: bool,
    is_secondary: bool,
    drag_start: (i32, i32),
}

const FREEHAND_STATE_ID: &str = "tile_stamp_freehand";
const TWOPOINT_STATE_ID: &str = "tile_stamp_twopoint";

// ── Main input handler ──

/// Handle tile stamp input. Returns (optional action, preview cells for overlay).
/// Called from canvas_panel() when stamp_mode is active and tool is supported.
pub fn handle_tile_stamp_input(
    ui: &mut egui::Ui,
    response: &egui::Response,
    view: &CanvasViewState,
    panel_rect: egui::Rect,
    sprite: &Sprite,
    active_tool: ActiveTool,
    active_layer_id: Option<LayerId>,
    primary_tile: usize,
    secondary_tile: usize,
    alt_held: bool,
    primary_flip: TileFlipFlags,
    secondary_flip: TileFlipFlags,
) -> (Option<CanvasAction>, Vec<(i32, i32)>) {
    let (tile_w, tile_h, grid_w, grid_h) = match get_tile_dims(sprite, active_layer_id) {
        Some(v) => v,
        None => return (None, vec![]),
    };

    // Current mouse position in grid coords
    let hover_grid = ui.input(|i| i.pointer.latest_pos()).and_then(|pos| {
        let cp = view.screen_to_canvas(pos, panel_rect, sprite.width(), sprite.height());
        Some(pixel_to_grid(cp.x, cp.y, tile_w, tile_h))
    });

    // Alt-held: tile eyedropper override
    if alt_held {
        return handle_alt_eyedropper(ui, response, hover_grid);
    }

    let mode = tool_to_stamp_mode(active_tool);
    match mode {
        TileStampMode::Freehand => {
            handle_freehand(ui, response, hover_grid, tile_w, tile_h, grid_w, grid_h,
                active_tool, primary_tile, secondary_tile, sprite, active_layer_id, primary_flip, secondary_flip)
        }
        TileStampMode::TwoPoint(shape) => {
            handle_two_point(ui, response, hover_grid, grid_w, grid_h,
                shape, primary_tile, secondary_tile, primary_flip, secondary_flip)
        }
        TileStampMode::SingleClick(action) => {
            handle_single_click(ui, response, hover_grid, action, primary_tile, secondary_tile, primary_flip, secondary_flip)
        }
        TileStampMode::Unsupported => (None, vec![]),
    }
}

// ── Alt-eyedropper ──

fn handle_alt_eyedropper(
    ui: &mut egui::Ui,
    response: &egui::Response,
    hover_grid: Option<(i32, i32)>,
) -> (Option<CanvasAction>, Vec<(i32, i32)>) {
    let primary_down = ui.input(|i| i.pointer.primary_down());
    let secondary_down = ui.input(|i| i.pointer.secondary_down());

    if response.hovered() {
        if let Some((gx, gy)) = hover_grid {
            if primary_down {
                return (Some(CanvasAction::TileEyedropper(gx, gy)), vec![]);
            }
            if secondary_down {
                return (Some(CanvasAction::TileEyedropperSecondary(gx, gy)), vec![]);
            }
        }
    }
    (None, vec![])
}

// ── Freehand (Pencil / Eraser) ──

fn handle_freehand(
    ui: &mut egui::Ui,
    response: &egui::Response,
    hover_grid: Option<(i32, i32)>,
    tile_w: u32, tile_h: u32,
    grid_w: u32, grid_h: u32,
    active_tool: ActiveTool,
    primary_tile: usize,
    secondary_tile: usize,
    sprite: &Sprite,
    active_layer_id: Option<LayerId>,
    primary_flip: TileFlipFlags,
    secondary_flip: TileFlipFlags,
) -> (Option<CanvasAction>, Vec<(i32, i32)>) {
    let id = egui::Id::new(FREEHAND_STATE_ID);
    let mut state: FreehandState = ui.memory_mut(|m| m.data.get_temp(id).unwrap_or_default());

    let primary_down = ui.input(|i| i.pointer.primary_down());
    let secondary_down = ui.input(|i| i.pointer.secondary_down());

    let mut action: Option<CanvasAction> = None;

    // Detect press start
    let primary_press = primary_down && !state.active && response.hovered();
    let secondary_press = secondary_down && !state.active && response.hovered();

    if primary_press || secondary_press {
        let is_secondary = secondary_press && !primary_press;
        if let Some((gx, gy)) = hover_grid {
            state.active = true;
            state.is_secondary = is_secondary;
            state.last_cell = (gx, gy);
            state.stroke_changes.clear();

            // Stamp the first cell (pack per-tile flip flags into value)
            let tile_idx = if active_tool == ActiveTool::Eraser {
                0
            } else {
                let (base, flip) = if is_secondary { (secondary_tile, secondary_flip) } else { (primary_tile, primary_flip) };
                pack_tile(base, flip) as usize
            };
            stamp_cell(&mut state.stroke_changes, sprite, active_layer_id,
                gx, gy, grid_w, grid_h, tile_idx);
            action = Some(CanvasAction::TilePlace(
                gx * tile_w as i32, gy * tile_h as i32, tile_idx,
            ));
        }
    }

    // Continue drag
    let button_held = if state.active {
        if state.is_secondary { secondary_down } else { primary_down }
    } else {
        false
    };

    if state.active && button_held && !primary_press && !secondary_press {
        if let Some((gx, gy)) = hover_grid {
            if (gx, gy) != state.last_cell {
                let tile_idx = if active_tool == ActiveTool::Eraser {
                    0
                } else {
                    let (base, flip) = if state.is_secondary { (secondary_tile, secondary_flip) } else { (primary_tile, primary_flip) };
                    pack_tile(base, flip) as usize
                };

                // Bresenham from last cell to current to catch fast moves
                let cells = yoyopix_algo::bresenham_line(
                    state.last_cell.0, state.last_cell.1, gx, gy,
                );
                for &(cx, cy) in &cells[1..] { // skip first (already placed)
                    stamp_cell(&mut state.stroke_changes, sprite, active_layer_id,
                        cx, cy, grid_w, grid_h, tile_idx);
                }
                state.last_cell = (gx, gy);

                // Emit batch for all new cells
                let batch_cells: Vec<(i32, i32)> = cells[1..].to_vec();
                if !batch_cells.is_empty() {
                    action = Some(CanvasAction::TilePlaceBatch(batch_cells, tile_idx));
                }
            }
        }
    }

    // Release
    let button_released = if state.active {
        if state.is_secondary { !secondary_down } else { !primary_down }
    } else {
        false
    };

    if state.active && button_released {
        state.active = false;
        state.stroke_changes.clear();
    }

    ui.memory_mut(|m| m.data.insert_temp(id, state));
    (action, vec![])
}

/// Record a cell change for tracking (used by freehand to avoid re-stamping).
fn stamp_cell(
    changes: &mut Vec<(u32, u32, u16, u16)>,
    sprite: &Sprite,
    active_layer_id: Option<LayerId>,
    gx: i32, gy: i32,
    grid_w: u32, grid_h: u32,
    tile_idx: usize,
) {
    if gx < 0 || gy < 0 || gx as u32 >= grid_w || gy as u32 >= grid_h {
        return;
    }
    let gx_u = gx as u32;
    let gy_u = gy as u32;
    let old = active_layer_id
        .and_then(|id| sprite.get_layer(id))
        .and_then(|l| match l {
            Layer::Tilemap(tm) => Some(tm.get_tile(gx_u, gy_u)),
            _ => None,
        })
        .unwrap_or(0);
    let new = tile_idx as u16;
    if old != new {
        changes.push((gx_u, gy_u, old, new));
    }
}

// ── Two-point shapes (Line / Rect / Ellipse) ──

fn handle_two_point(
    ui: &mut egui::Ui,
    response: &egui::Response,
    hover_grid: Option<(i32, i32)>,
    grid_w: u32, grid_h: u32,
    shape: TwoPointShape,
    primary_tile: usize,
    secondary_tile: usize,
    primary_flip: TileFlipFlags,
    secondary_flip: TileFlipFlags,
) -> (Option<CanvasAction>, Vec<(i32, i32)>) {
    let id = egui::Id::new(TWOPOINT_STATE_ID);
    let mut state: TwoPointState = ui.memory_mut(|m| m.data.get_temp(id).unwrap_or_default());

    let primary_down = ui.input(|i| i.pointer.primary_down());
    let secondary_down = ui.input(|i| i.pointer.secondary_down());

    let mut action: Option<CanvasAction> = None;
    let mut preview_cells: Vec<(i32, i32)> = vec![];

    // Detect press start
    let primary_press = primary_down && !state.active && response.hovered();
    let secondary_press = secondary_down && !state.active && response.hovered();

    if primary_press || secondary_press {
        let is_secondary = secondary_press && !primary_press;
        if let Some((gx, gy)) = hover_grid {
            state.active = true;
            state.is_secondary = is_secondary;
            state.drag_start = (gx, gy);
        }
    }

    // Drag: compute preview
    let button_held = if state.active {
        if state.is_secondary { secondary_down } else { primary_down }
    } else {
        false
    };

    if state.active && button_held {
        if let Some((gx, gy)) = hover_grid {
            let cells = rasterize_two_point(shape,
                state.drag_start.0, state.drag_start.1, gx, gy);
            // Clamp to grid bounds for preview
            preview_cells = cells.into_iter()
                .filter(|&(cx, cy)| cx >= 0 && cy >= 0 && (cx as u32) < grid_w && (cy as u32) < grid_h)
                .collect();
        }
    }

    // Release: commit
    let button_released = if state.active {
        if state.is_secondary { !secondary_down } else { !primary_down }
    } else {
        false
    };

    if state.active && button_released {
        if let Some((gx, gy)) = hover_grid {
            let cells = rasterize_two_point(shape,
                state.drag_start.0, state.drag_start.1, gx, gy);
            let clamped: Vec<(i32, i32)> = cells.into_iter()
                .filter(|&(cx, cy)| cx >= 0 && cy >= 0 && (cx as u32) < grid_w && (cy as u32) < grid_h)
                .collect();
            let (base, flip) = if state.is_secondary { (secondary_tile, secondary_flip) } else { (primary_tile, primary_flip) };
            let tile_idx = pack_tile(base, flip) as usize;
            if !clamped.is_empty() {
                action = Some(CanvasAction::TilePlaceBatch(clamped, tile_idx));
            }
        }
        state.active = false;
        preview_cells.clear();
    }

    ui.memory_mut(|m| m.data.insert_temp(id, state));
    (action, preview_cells)
}

// ── Single-click actions (FloodFill / Eyedropper) ──

fn handle_single_click(
    _ui: &mut egui::Ui,
    response: &egui::Response,
    hover_grid: Option<(i32, i32)>,
    click_action: SingleClickAction,
    primary_tile: usize,
    secondary_tile: usize,
    primary_flip: TileFlipFlags,
    secondary_flip: TileFlipFlags,
) -> (Option<CanvasAction>, Vec<(i32, i32)>) {
    if !response.hovered() {
        return (None, vec![]);
    }

    let primary_clicked = response.clicked();
    let secondary_clicked = response.secondary_clicked();

    if let Some((gx, gy)) = hover_grid {
        match click_action {
            SingleClickAction::FloodFill => {
                if primary_clicked {
                    let packed = pack_tile(primary_tile, primary_flip) as usize;
                    return (Some(CanvasAction::TileFloodFill(gx, gy, packed)), vec![]);
                }
                if secondary_clicked {
                    let packed = pack_tile(secondary_tile, secondary_flip) as usize;
                    return (Some(CanvasAction::TileFloodFill(gx, gy, packed)), vec![]);
                }
            }
            SingleClickAction::Eyedropper => {
                if primary_clicked {
                    return (Some(CanvasAction::TileEyedropper(gx, gy)), vec![]);
                }
                if secondary_clicked {
                    return (Some(CanvasAction::TileEyedropperSecondary(gx, gy)), vec![]);
                }
            }
        }
    }
    (None, vec![])
}

// ── Helpers ──

/// Get tile dimensions and grid size for the active tilemap layer.
fn get_tile_dims(sprite: &Sprite, active_layer_id: Option<LayerId>) -> Option<(u32, u32, u32, u32)> {
    let lid = active_layer_id?;
    let layer = sprite.get_layer(lid)?;
    let tilemap = match layer {
        Layer::Tilemap(tm) => tm,
        _ => return None,
    };
    let ts = sprite.get_tileset(tilemap.tileset_id)?;
    Some((ts.tile_width, ts.tile_height, tilemap.grid_width, tilemap.grid_height))
}
