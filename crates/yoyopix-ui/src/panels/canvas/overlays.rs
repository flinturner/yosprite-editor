use egui;
use yoyopix_core::{Point, Rgba, Sprite, Selection, TileFlipFlags};
use yoyopix_tools::point_shape::{PointShape, CircleShape, SquareShape};
use crate::panels::toolbar::{ActiveTool, BrushShape, SymmetryMode};
use crate::document::{TransformState, ResizeAnchor};
use super::{CanvasViewState, CurvePhase, DisplayGeometry};
use super::transform::{rotate_point, screen_aabb, transform_box_corners};

/// Data needed to render the tile stamp preview overlay.
pub(super) struct TileStampPreview {
    /// Texture for the selected tile image (None if tile 0 / empty).
    pub tile_texture: Option<egui::TextureHandle>,
    /// Tile dimensions in canvas pixels.
    pub tile_w: u32,
    pub tile_h: u32,
    /// Grid cell currently hovered (for single-tile cursor preview).
    pub hover_cell: Option<(i32, i32)>,
    /// Preview cells during two-point tool drag (grid coords).
    pub preview_cells: Vec<(i32, i32)>,
    /// Grid bounds for clamping.
    pub grid_w: u32,
    pub grid_h: u32,
    /// Current stamp flip flags (for indicator overlay).
    pub stamp_flip: TileFlipFlags,
}

pub(super) fn draw_canvas_overlays(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    sprite: &Sprite,
    view: &CanvasViewState,
    panel_rect: egui::Rect,
    geom: &DisplayGeometry,
    active_tool: ActiveTool,
    symmetry: SymmetryMode,
    selection: Option<&Selection>,
    transform: Option<&TransformState>,
    show_pixel_grid: bool,
    brush_size: u32,
    brush_shape: BrushShape,
    text_state: &mut Option<crate::document::TextToolState>,
    resize_preview: Option<(u32, u32, ResizeAnchor)>,
    stamp_preview: Option<&TileStampPreview>,
    crop_state: Option<&crate::document::CropState>,
    grid_color: egui::Color32,
    grid_stroke_width: f32,
    brush_preview_settings: &crate::app::BrushPreviewSettings,
    fg_color: Rgba,
    shade_ramp: &[Rgba],
) {
    let pixel_size = geom.pixel_size;
    let img_rect = geom.img_rect;

    if let Some((new_w, new_h, anchor)) = resize_preview {
        draw_canvas_resize_preview(ui, img_rect, panel_rect, sprite.width(), sprite.height(), new_w, new_h, anchor, pixel_size);
    }

    if show_pixel_grid && pixel_size >= 4.0 {
        draw_pixel_grid(ui, img_rect, sprite.width(), sprite.height(), pixel_size, grid_color, grid_stroke_width);
    }

    // Tile grid overlay for tilemap layers
    if let Some(active_id) = sprite.active_layer_id() {
        if let Some(yoyopix_core::Layer::Tilemap(tm)) = sprite.get_layer(active_id) {
            if let Some(ts) = sprite.get_tileset(tm.tileset_id) {
                draw_tile_grid(ui, img_rect, ts.tile_width, ts.tile_height,
                              sprite.width(), sprite.height(), pixel_size);
            }
        }
    }

    if symmetry != SymmetryMode::None {
        draw_symmetry_guides(ui, img_rect, symmetry);
    }

    // Crop overlay: shield + grid + handles
    if let Some(cs) = crop_state {
        draw_crop_overlay(ui, view, panel_rect, sprite.width(), sprite.height(), cs, pixel_size);
    }

    if let Some(ts) = transform {
        // During transform, draw marching ants around the transform bounding box
        // so they follow scale + translate (matching the white handles).
        draw_transform_marching_ants(ctx, ui, img_rect, ts, pixel_size);
        draw_transform_handles(ui, img_rect, ts, pixel_size);
        ctx.request_repaint();
    } else if let Some(sel) = selection {
        let ants_offset = if active_tool == ActiveTool::Move {
            view.move_preview_offset.unwrap_or((0, 0))
        } else {
            (0, 0)
        };
        draw_selection_marching_ants(ctx, ui, img_rect, sel, sprite.width(), sprite.height(), pixel_size, ants_offset);
        // Show preview transform handles around the selection bounding box
        // (Aseprite-style: handles visible immediately, become functional on click)
        if matches!(active_tool, ActiveTool::RectSelect | ActiveTool::EllipseSelect | ActiveTool::MagicWand |
            ActiveTool::Lasso | ActiveTool::PolygonalLasso | ActiveTool::MagneticLasso) {
            draw_selection_preview_handles(ui, img_rect, sel, pixel_size);
        }
    }

    // Text tool: draw preview image + boundary box
    if let Some(ref mut ts) = text_state {
        draw_text_overlay(ctx, ui, img_rect, ts, pixel_size);
    }

    // Text layer bounding box (when selected but NOT editing)
    if text_state.is_none() {
        if let Some(active_lid) = sprite.active_layer_id() {
            if let Some(yoyopix_core::Layer::Text(ref tl)) = sprite.get_layer(active_lid) {
                if let Some(ref cached) = tl.cached_image {
                    let mut ox = tl.position_x as f32;
                    let mut oy = tl.position_y as f32;
                    // Apply move preview offset
                    if let Some(offset) = view.move_preview_offset {
                        ox += offset.0 as f32;
                        oy += offset.1 as f32;
                    }
                    let box_x = img_rect.min.x + ox * pixel_size;
                    let box_y = img_rect.min.y + oy * pixel_size;
                    let box_w = cached.width() as f32 * pixel_size;
                    let box_h = cached.height() as f32 * pixel_size;
                    let text_rect = egui::Rect::from_min_size(
                        egui::pos2(box_x, box_y),
                        egui::vec2(box_w, box_h),
                    );
                    // Dashed selection border
                    let border_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(100, 180, 255));
                    ui.painter().rect_stroke(text_rect, 0.0, border_stroke, egui::StrokeKind::Outside);

                    // Draw 4 corner handles + 4 edge midpoint handles
                    let handle_size = 6.0;
                    let handle_fill = egui::Color32::WHITE;
                    let handle_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(60, 130, 220));
                    let corners = [
                        egui::pos2(box_x, box_y),
                        egui::pos2(box_x + box_w, box_y),
                        egui::pos2(box_x + box_w, box_y + box_h),
                        egui::pos2(box_x, box_y + box_h),
                    ];
                    let midpoints = [
                        egui::pos2(box_x + box_w / 2.0, box_y),
                        egui::pos2(box_x + box_w, box_y + box_h / 2.0),
                        egui::pos2(box_x + box_w / 2.0, box_y + box_h),
                        egui::pos2(box_x, box_y + box_h / 2.0),
                    ];
                    for &p in corners.iter().chain(midpoints.iter()) {
                        let handle_rect = egui::Rect::from_center_size(p, egui::vec2(handle_size, handle_size));
                        ui.painter().rect_filled(handle_rect, 0.0, handle_fill);
                        ui.painter().rect_stroke(handle_rect, 0.0, handle_stroke, egui::StrokeKind::Outside);
                    }

                    // Rotation handles: circles outside each corner
                    let rot_offset = 12.0 * pixel_size; // offset from corner in screen pixels
                    let rot_radius = 4.0;
                    let rot_fill = egui::Color32::from_rgba_unmultiplied(100, 180, 255, 180);
                    let rot_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(60, 130, 220));
                    let rot_positions = [
                        egui::pos2(box_x - rot_offset, box_y - rot_offset),
                        egui::pos2(box_x + box_w + rot_offset, box_y - rot_offset),
                        egui::pos2(box_x + box_w + rot_offset, box_y + box_h + rot_offset),
                        egui::pos2(box_x - rot_offset, box_y + box_h + rot_offset),
                    ];
                    for &p in &rot_positions {
                        ui.painter().circle_filled(p, rot_radius, rot_fill);
                        ui.painter().circle_stroke(p, rot_radius, rot_stroke);
                    }
                }
            }
        }
    }

    // Curve tool: draw control point indicators and handle lines
    if active_tool == ActiveTool::Curve && view.curve_phase != CurvePhase::Idle {
        draw_curve_overlay(ui, view, panel_rect, sprite.width(), sprite.height(), img_rect, pixel_size);
    }

    // Lasso tool: draw in-progress path
    draw_lasso_overlay(ctx, ui, view, panel_rect, sprite.width(), sprite.height(), img_rect, pixel_size, active_tool);

    if let Some(start) = view.selection_start {
        if matches!(active_tool, ActiveTool::RectSelect | ActiveTool::EllipseSelect) {
            if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                let current = view.screen_to_canvas(
                    pos, panel_rect, sprite.width(), sprite.height(),
                );
                draw_selection_preview(
                    ui, img_rect, start, current, pixel_size,
                    active_tool == ActiveTool::EllipseSelect,
                );
                ctx.request_repaint();
            }
        }
    }

    if matches!(active_tool, ActiveTool::RectSelect | ActiveTool::EllipseSelect | ActiveTool::MagicWand |
        ActiveTool::Lasso | ActiveTool::PolygonalLasso | ActiveTool::MagneticLasso | ActiveTool::Gradient) {
        if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
            if panel_rect.contains(pos) {
                // Hide the custom crosshair when hovering inside the selection
                // bounding box or transform bounding box (the OS Move cursor
                // is shown there instead).
                let inside_selection_box = if let Some(ts) = transform {
                    // Transform active: hide crosshair inside the transform box
                    let corners = transform_box_corners(ts, img_rect, pixel_size);
                    let box_rect = screen_aabb(&corners);
                    let center = box_rect.center();
                    let angle_rad = -ts.current_transform.angle_deg().to_radians();
                    let local_pos = rotate_point(pos, center, angle_rad);
                    box_rect.contains(local_pos)
                } else {
                    // No transform: hide crosshair inside selection bounds
                    selection.and_then(|sel| sel.bounds()).map_or(false, |(min_x, min_y, max_x, max_y)| {
                        let sel_rect = egui::Rect::from_min_max(
                            egui::pos2(
                                img_rect.min.x + min_x as f32 * pixel_size,
                                img_rect.min.y + min_y as f32 * pixel_size,
                            ),
                            egui::pos2(
                                img_rect.min.x + (max_x + 1) as f32 * pixel_size,
                                img_rect.min.y + (max_y + 1) as f32 * pixel_size,
                            ),
                        );
                        sel_rect.contains(pos)
                    })
                };
                if !inside_selection_box {
                    let canvas_pos = view.screen_to_canvas(
                        pos, panel_rect, sprite.width(), sprite.height(),
                    );
                    draw_selection_cursor(ui, img_rect, canvas_pos, pixel_size);
                }
            }
        }
    }

    // Tile stamp preview (replaces brush preview when stamp mode active)
    if let Some(sp) = stamp_preview {
        draw_tile_stamp_preview(ui, img_rect, pixel_size, sp);
        ctx.request_repaint();
    } else if brush_preview_settings.mode != crate::app::BrushPreviewMode::None {
        let is_drawing_tool = matches!(active_tool,
            ActiveTool::Pencil | ActiveTool::Eraser | ActiveTool::Line | ActiveTool::Curve |
            ActiveTool::Rectangle | ActiveTool::FilledRect | ActiveTool::Ellipse | ActiveTool::FilledEllipse |
            ActiveTool::Spray | ActiveTool::Contour | ActiveTool::Polygon |
            ActiveTool::Blur | ActiveTool::Jumble | ActiveTool::CloneStamp
        );
        if is_drawing_tool {
            if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                if panel_rect.contains(pos) {
                    let canvas_pos = view.screen_to_canvas(
                        pos, panel_rect, sprite.width(), sprite.height(),
                    );
                    draw_brush_preview(
                        ui, img_rect, canvas_pos, sprite.width(), sprite.height(),
                        pixel_size, brush_size, brush_shape, pos,
                        brush_preview_settings, fg_color,
                        shade_ramp, sprite,
                    );
                }
            }
        }
    }
}

fn draw_text_overlay(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    img_rect: egui::Rect,
    ts: &mut crate::document::TextToolState,
    pixel_size: f32,
) {
    let box_x = img_rect.min.x + ts.position_x as f32 * pixel_size;
    let box_y = img_rect.min.y + ts.position_y as f32 * pixel_size;

    // Draw the rasterized text preview if available
    if let Some(ref preview) = ts.preview_image {
        let pw = preview.width();
        let ph = preview.height();

        if pw > 0 && ph > 0 {
            // Update the cached texture only when the preview image has changed
            if ts.preview_dirty || ts.preview_texture.is_none() {
                let pixels: Vec<egui::Color32> = (0..ph)
                    .flat_map(|y| (0..pw).map(move |x| {
                        let rgba = preview.get_pixel_rgba(x, y);
                        egui::Color32::from_rgba_unmultiplied(rgba.r, rgba.g, rgba.b, rgba.a)
                    }))
                    .collect();

                let color_image = egui::ColorImage {
                    size: [pw as usize, ph as usize],
                    source_size: egui::vec2(pw as f32, ph as f32),
                    pixels,
                };

                let texture_options = egui::TextureOptions {
                    magnification: egui::TextureFilter::Nearest,
                    minification: egui::TextureFilter::Nearest,
                    ..Default::default()
                };

                ts.preview_texture = Some(ctx.load_texture("text_preview", color_image, texture_options));
                ts.preview_dirty = false;
            }

            if let Some(ref tex) = ts.preview_texture {
                let display_w = pw as f32 * pixel_size;
                let display_h = ph as f32 * pixel_size;
                let text_rect = egui::Rect::from_min_size(
                    egui::pos2(box_x, box_y),
                    egui::vec2(display_w, display_h),
                );

                ui.painter().image(
                    tex.id(),
                    text_rect,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    egui::Color32::WHITE,
                );

                // Boundary box
                let border_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(100, 180, 255));
                ui.painter().rect_stroke(text_rect, 0.0, border_stroke, egui::StrokeKind::Outside);
            }
        }
    } else {
        // No text yet — show a small cursor indicator at placement point
        let min_w = 2.0 * pixel_size;
        let min_h = 16.0 * pixel_size;
        let text_rect = egui::Rect::from_min_size(
            egui::pos2(box_x, box_y),
            egui::vec2(min_w, min_h),
        );
        let border_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(100, 180, 255));
        ui.painter().rect_stroke(text_rect, 0.0, border_stroke, egui::StrokeKind::Outside);
    }

    // Blinking cursor line (positioned using cached layout coords)
    let blink_visible = (ctx.input(|i| i.time) * 2.0) as u64 % 2 == 0;
    if blink_visible {
        let cursor_x = box_x + ts.cursor_render_x * pixel_size;
        let cursor_y_top = box_y + ts.cursor_render_y_top * pixel_size;
        let cursor_y_bottom = box_y + ts.cursor_render_y_bottom * pixel_size;
        let cursor_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(255, 255, 255));
        ui.painter().line_segment(
            [egui::pos2(cursor_x, cursor_y_top), egui::pos2(cursor_x, cursor_y_bottom)],
            cursor_stroke,
        );
    }

    ctx.request_repaint(); // Keep blinking
}


/// Draw pixel grid lines over the canvas
fn draw_pixel_grid(ui: &mut egui::Ui, img_rect: egui::Rect, canvas_w: u32, canvas_h: u32, pixel_size: f32, grid_color: egui::Color32, grid_stroke_width: f32) {
    let painter = ui.painter();
    let stroke = egui::Stroke::new(grid_stroke_width, grid_color);

    for x in 0..=canvas_w {
        let screen_x = img_rect.left() + x as f32 * pixel_size;
        if screen_x >= img_rect.left() && screen_x <= img_rect.right() {
            painter.line_segment(
                [egui::pos2(screen_x, img_rect.top()), egui::pos2(screen_x, img_rect.bottom())],
                stroke,
            );
        }
    }

    for y in 0..=canvas_h {
        let screen_y = img_rect.top() + y as f32 * pixel_size;
        if screen_y >= img_rect.top() && screen_y <= img_rect.bottom() {
            painter.line_segment(
                [egui::pos2(img_rect.left(), screen_y), egui::pos2(img_rect.right(), screen_y)],
                stroke,
            );
        }
    }
}

/// Draw tile grid lines over the canvas for tilemap layers.
fn draw_tile_grid(
    ui: &mut egui::Ui,
    img_rect: egui::Rect,
    tile_w: u32, tile_h: u32,
    canvas_w: u32, canvas_h: u32,
    pixel_size: f32,
) {
    let painter = ui.painter();
    let grid_color = egui::Color32::from_rgba_unmultiplied(200, 200, 100, 80);
    let stroke = egui::Stroke::new(1.5, grid_color);

    let cols = canvas_w / tile_w;
    for gx in 0..=cols {
        let screen_x = img_rect.left() + (gx * tile_w) as f32 * pixel_size;
        if screen_x >= img_rect.left() && screen_x <= img_rect.right() {
            painter.line_segment(
                [egui::pos2(screen_x, img_rect.top()), egui::pos2(screen_x, img_rect.bottom())],
                stroke,
            );
        }
    }

    let rows = canvas_h / tile_h;
    for gy in 0..=rows {
        let screen_y = img_rect.top() + (gy * tile_h) as f32 * pixel_size;
        if screen_y >= img_rect.top() && screen_y <= img_rect.bottom() {
            painter.line_segment(
                [egui::pos2(img_rect.left(), screen_y), egui::pos2(img_rect.right(), screen_y)],
                stroke,
            );
        }
    }
}

/// Draw brush preview overlay and crosshair at the cursor position on the canvas.
fn draw_brush_preview(
    ui: &mut egui::Ui,
    img_rect: egui::Rect,
    canvas_pos: Point,
    canvas_w: u32,
    canvas_h: u32,
    pixel_size: f32,
    brush_size: u32,
    brush_shape: BrushShape,
    screen_pos: egui::Pos2,
    settings: &crate::app::BrushPreviewSettings,
    fg_color: Rgba,
    shade_ramp: &[Rgba],
    sprite: &Sprite,
) {
    use crate::app::BrushPreviewMode;

    let painter = ui.painter();

    // Compute brush pixels using the actual PointShape implementations
    let pixels: Vec<Point> = match brush_shape {
        BrushShape::Circle => CircleShape.expand(canvas_pos, brush_size),
        BrushShape::Square | BrushShape::Custom => SquareShape.expand(canvas_pos, brush_size),
    };

    // Shading preview: show next ramp color per-pixel instead of normal preview
    if !shade_ramp.is_empty() {
        // Get the active cel image to read current pixel colors
        if let Some((img_guard, cel_ox, cel_oy)) = sprite.active_layer_id()
            .and_then(|lid| sprite.get_cel(lid, sprite.active_frame()))
            .map(|cel| {
                let img = cel.image.read().unwrap();
                (img, cel.position.x, cel.position.y)
            })
        {
            for p in &pixels {
                if p.x < 0 || p.y < 0 || (p.x as u32) >= canvas_w || (p.y as u32) >= canvas_h {
                    continue;
                }
                // Convert canvas coords to cel-local coords
                let ix = p.x - cel_ox;
                let iy = p.y - cel_oy;
                if ix < 0 || iy < 0 || (ix as u32) >= img_guard.width() || (iy as u32) >= img_guard.height() {
                    continue;
                }
                let old = img_guard.get_pixel_rgba(ix as u32, iy as u32);
                // Skip transparent pixels
                if old.a == 0 {
                    continue;
                }
                // Compute next color
                let next = if let Some(idx) = shade_ramp.iter().position(|c| *c == old) {
                    let new_idx = (idx + 1).min(shade_ramp.len() - 1);
                    shade_ramp[new_idx]
                } else {
                    // Pixel visible but not in ramp — would get ramp[0]
                    shade_ramp[0]
                };
                // Skip if no change (already at ramp end)
                if next == old {
                    continue;
                }
                let sx = img_rect.left() + p.x as f32 * pixel_size;
                let sy = img_rect.top() + p.y as f32 * pixel_size;
                let rect = egui::Rect::from_min_size(
                    egui::pos2(sx, sy),
                    egui::vec2(pixel_size, pixel_size),
                );
                let c = egui::Color32::from_rgba_unmultiplied(next.r, next.g, next.b, next.a);
                painter.rect_filled(rect, 0.0, c);
            }
        }
        // Draw crosshair only (skip normal preview)
        draw_crosshair(painter, screen_pos);
        return;
    }

    // Determine whether to draw edges outline
    let use_edges = match settings.mode {
        BrushPreviewMode::None => false,
        BrushPreviewMode::EdgesOnly => true,
        BrushPreviewMode::FullPreview => {
            // Compute effective alpha — if it would be 0 (invisible), fall back to edges
            let alpha = if settings.transparency {
                80u8
            } else if settings.color {
                fg_color.a
            } else {
                255u8
            };

            if alpha == 0 {
                true // FG is fully transparent — show outline instead
            } else {
                // Determine fill color: FG color when Color checked, grey otherwise
                let (r, g, b) = if settings.color {
                    (fg_color.r, fg_color.g, fg_color.b)
                } else {
                    (255u8, 255u8, 255u8)
                };
                let preview_color = egui::Color32::from_rgba_unmultiplied(r, g, b, alpha);

                for p in &pixels {
                    if p.x >= 0 && p.y >= 0 && (p.x as u32) < canvas_w && (p.y as u32) < canvas_h {
                        let sx = img_rect.left() + p.x as f32 * pixel_size;
                        let sy = img_rect.top() + p.y as f32 * pixel_size;
                        let rect = egui::Rect::from_min_size(
                            egui::pos2(sx, sy),
                            egui::vec2(pixel_size, pixel_size),
                        );
                        painter.rect_filled(rect, 0.0, preview_color);
                    }
                }
                false
            }
        }
    };

    if use_edges {
        let pixel_set: std::collections::HashSet<(i32, i32)> = pixels.iter()
            .filter(|p| p.x >= 0 && p.y >= 0 && (p.x as u32) < canvas_w && (p.y as u32) < canvas_h)
            .map(|p| (p.x, p.y))
            .collect();

        let edge_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgba_unmultiplied(0, 0, 0, 200));

        for &(px, py) in &pixel_set {
            let sx = img_rect.left() + px as f32 * pixel_size;
            let sy = img_rect.top() + py as f32 * pixel_size;

            if !pixel_set.contains(&(px, py - 1)) {
                painter.line_segment([egui::pos2(sx, sy), egui::pos2(sx + pixel_size, sy)], edge_stroke);
            }
            if !pixel_set.contains(&(px, py + 1)) {
                painter.line_segment([egui::pos2(sx, sy + pixel_size), egui::pos2(sx + pixel_size, sy + pixel_size)], edge_stroke);
            }
            if !pixel_set.contains(&(px - 1, py)) {
                painter.line_segment([egui::pos2(sx, sy), egui::pos2(sx, sy + pixel_size)], edge_stroke);
            }
            if !pixel_set.contains(&(px + 1, py)) {
                painter.line_segment([egui::pos2(sx + pixel_size, sy), egui::pos2(sx + pixel_size, sy + pixel_size)], edge_stroke);
            }
        }
    }

    draw_crosshair(painter, screen_pos);
}

/// Draw a crosshair cursor at the given screen position.
fn draw_crosshair(painter: &egui::Painter, screen_pos: egui::Pos2) {
    let crosshair_color = egui::Color32::from_rgba_unmultiplied(255, 255, 255, 200);
    let crosshair_shadow = egui::Color32::from_rgba_unmultiplied(0, 0, 0, 160);
    let arm_len = 8.0;
    let gap = 3.0;

    let shadow_stroke = egui::Stroke::new(1.0, crosshair_shadow);
    painter.line_segment(
        [egui::pos2(screen_pos.x - arm_len, screen_pos.y + 0.5), egui::pos2(screen_pos.x - gap, screen_pos.y + 0.5)],
        shadow_stroke,
    );
    painter.line_segment(
        [egui::pos2(screen_pos.x + gap, screen_pos.y + 0.5), egui::pos2(screen_pos.x + arm_len, screen_pos.y + 0.5)],
        shadow_stroke,
    );
    painter.line_segment(
        [egui::pos2(screen_pos.x + 0.5, screen_pos.y - arm_len), egui::pos2(screen_pos.x + 0.5, screen_pos.y - gap)],
        shadow_stroke,
    );
    painter.line_segment(
        [egui::pos2(screen_pos.x + 0.5, screen_pos.y + gap), egui::pos2(screen_pos.x + 0.5, screen_pos.y + arm_len)],
        shadow_stroke,
    );

    let cross_stroke = egui::Stroke::new(1.0, crosshair_color);
    painter.line_segment(
        [egui::pos2(screen_pos.x - arm_len, screen_pos.y), egui::pos2(screen_pos.x - gap, screen_pos.y)],
        cross_stroke,
    );
    painter.line_segment(
        [egui::pos2(screen_pos.x + gap, screen_pos.y), egui::pos2(screen_pos.x + arm_len, screen_pos.y)],
        cross_stroke,
    );
    painter.line_segment(
        [egui::pos2(screen_pos.x, screen_pos.y - arm_len), egui::pos2(screen_pos.x, screen_pos.y - gap)],
        cross_stroke,
    );
    painter.line_segment(
        [egui::pos2(screen_pos.x, screen_pos.y + gap), egui::pos2(screen_pos.x, screen_pos.y + arm_len)],
        cross_stroke,
    );
}

/// Draw an adaptive selection crosshair that snaps to the canvas pixel grid
/// and scales with zoom (like Aseprite). The crosshair highlights the target
/// pixel and extends arms outward from its edges.
fn draw_selection_cursor(
    ui: &mut egui::Ui,
    img_rect: egui::Rect,
    canvas_pos: Point,
    pixel_size: f32,
) {
    let painter = ui.painter();

    // Snap: compute the screen-space rect of the target pixel
    let px_left = img_rect.left() + canvas_pos.x as f32 * pixel_size;
    let px_top = img_rect.top() + canvas_pos.y as f32 * pixel_size;
    let cx = px_left + pixel_size / 2.0;
    let cy = px_top + pixel_size / 2.0;
    let half = pixel_size / 2.0;

    // Arm length and padding scale with pixel size, with minimums for visibility
    let pad = (pixel_size * 0.15).max(1.0);
    let arm = (pixel_size * 0.7).max(4.0);
    let stroke_w = if pixel_size >= 8.0 { 1.5 } else { 1.0 };

    let shadow = egui::Color32::from_rgba_unmultiplied(0, 0, 0, 180);
    let white = egui::Color32::from_rgba_unmultiplied(255, 255, 255, 220);

    // Pixel highlight (subtle overlay on the target pixel)
    let highlight = egui::Color32::from_rgba_unmultiplied(255, 255, 255, 50);
    let pixel_rect = egui::Rect::from_min_size(
        egui::pos2(px_left, px_top),
        egui::vec2(pixel_size, pixel_size),
    );
    painter.rect_filled(pixel_rect, 0.0, highlight);

    // Four crosshair arms extending outward from pixel edges
    let edge = half + pad; // start of arm (just outside pixel)
    let tip = edge + arm;  // end of arm
    let segments: [(egui::Pos2, egui::Pos2); 4] = [
        // Left arm
        (egui::pos2(cx - tip, cy), egui::pos2(cx - edge, cy)),
        // Right arm
        (egui::pos2(cx + edge, cy), egui::pos2(cx + tip, cy)),
        // Top arm
        (egui::pos2(cx, cy - tip), egui::pos2(cx, cy - edge)),
        // Bottom arm
        (egui::pos2(cx, cy + edge), egui::pos2(cx, cy + tip)),
    ];

    // Shadow layer
    let shadow_stroke = egui::Stroke::new(stroke_w, shadow);
    for (a, b) in &segments {
        painter.line_segment(
            [egui::pos2(a.x + 0.5, a.y + 0.5), egui::pos2(b.x + 0.5, b.y + 0.5)],
            shadow_stroke,
        );
    }

    // White layer
    let white_stroke = egui::Stroke::new(stroke_w, white);
    for (a, b) in &segments {
        painter.line_segment([*a, *b], white_stroke);
    }

    // Pixel border (thin outline around the target pixel for extra clarity at high zoom)
    if pixel_size >= 6.0 {
        let border_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgba_unmultiplied(255, 255, 255, 100));
        painter.rect_stroke(pixel_rect, 0.0, border_stroke, egui::StrokeKind::Outside);
    }
}

/// Draw a rubber band selection preview using the same 1px pixel-thick outline
/// as the Rectangle/Ellipse drawing tools (scales with zoom).
fn draw_selection_preview(
    ui: &mut egui::Ui,
    img_rect: egui::Rect,
    start: Point,
    current: Point,
    pixel_size: f32,
    is_ellipse: bool,
) {
    let painter = ui.painter();

    // Compute outline pixels using the same algorithms as the drawing tools
    let outline_pixels = if is_ellipse {
        yoyopix_algo::ellipse_outline(start.x, start.y, current.x, current.y)
    } else {
        yoyopix_algo::rect_outline(start.x, start.y, current.x, current.y)
    };

    let preview_color = egui::Color32::from_rgba_unmultiplied(255, 255, 255, 180);
    let shadow_color = egui::Color32::from_rgba_unmultiplied(0, 0, 0, 120);

    // Draw each outline pixel as a filled square (same size as canvas pixels)
    for &(px, py) in &outline_pixels {
        let sx = img_rect.left() + px as f32 * pixel_size;
        let sy = img_rect.top() + py as f32 * pixel_size;
        let rect = egui::Rect::from_min_size(
            egui::pos2(sx, sy),
            egui::vec2(pixel_size, pixel_size),
        );
        // Shadow layer (slightly expanded)
        painter.rect_filled(rect, 0.0, shadow_color);
        // White inset for contrast
        let inset = (pixel_size * 0.15).max(0.5).min(2.0);
        let inner = rect.shrink(inset);
        painter.rect_filled(inner, 0.0, preview_color);
    }
}

/// Draw selection marching ants animation
fn draw_selection_marching_ants(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    img_rect: egui::Rect,
    selection: &Selection,
    canvas_w: u32,
    canvas_h: u32,
    pixel_size: f32,
    offset: (i32, i32),
) {
    if selection.is_empty() {
        return;
    }

    let painter = ui.painter();

    // Animate the dash pattern offset for marching ants effect
    let time = ctx.input(|i| i.time);
    let dash_offset = ((time * 8.0) % 8.0) as f32;

    // Get edge pixels for the selection
    let edge_pixels = selection.edge_pixels();

    // Draw marching ants on edge pixels
    for (x, y) in edge_pixels {
        if x >= canvas_w || y >= canvas_h {
            continue;
        }

        let screen_x = img_rect.left() + (x as i32 + offset.0) as f32 * pixel_size;
        let screen_y = img_rect.top() + (y as i32 + offset.1) as f32 * pixel_size;

        // Check which edges of this pixel need marching ants
        // (edges adjacent to unselected pixels or canvas boundary)
        let left_edge = x == 0 || !selection.is_selected(x - 1, y);
        let right_edge = x + 1 >= canvas_w || !selection.is_selected(x + 1, y);
        let top_edge = y == 0 || !selection.is_selected(x, y - 1);
        let bottom_edge = y + 1 >= canvas_h || !selection.is_selected(x, y + 1);

        // Draw edges with animated dash pattern
        let dash_len = 4.0;

        if left_edge {
            draw_marching_ant_line(painter,
                egui::pos2(screen_x, screen_y),
                egui::pos2(screen_x, screen_y + pixel_size),
                dash_offset, dash_len);
        }
        if right_edge {
            draw_marching_ant_line(painter,
                egui::pos2(screen_x + pixel_size, screen_y),
                egui::pos2(screen_x + pixel_size, screen_y + pixel_size),
                dash_offset, dash_len);
        }
        if top_edge {
            draw_marching_ant_line(painter,
                egui::pos2(screen_x, screen_y),
                egui::pos2(screen_x + pixel_size, screen_y),
                dash_offset, dash_len);
        }
        if bottom_edge {
            draw_marching_ant_line(painter,
                egui::pos2(screen_x, screen_y + pixel_size),
                egui::pos2(screen_x + pixel_size, screen_y + pixel_size),
                dash_offset, dash_len);
        }
    }

    // Request repaint for animation
    ctx.request_repaint();
}

/// Draw a single marching ant line segment with animated dashes
fn draw_marching_ant_line(
    painter: &egui::Painter,
    start: egui::Pos2,
    end: egui::Pos2,
    offset: f32,
    dash_len: f32,
) {
    let dir = (end - start).normalized();
    let total_len = (end - start).length();
    let mut pos = 0.0 - offset;

    while pos < total_len {
        let seg_start = (pos.max(0.0)).min(total_len);
        let seg_end = (pos + dash_len).min(total_len);

        if seg_end > seg_start && pos + dash_len > 0.0 {
            let p1 = start + dir * seg_start;
            let p2 = start + dir * seg_end;
            painter.line_segment([p1, p2], egui::Stroke::new(1.0, egui::Color32::BLACK));
        }

        pos += dash_len * 2.0;
    }

    // Draw white dashes in between (offset by dash_len)
    pos = dash_len - offset;
    while pos < total_len {
        let seg_start = (pos.max(0.0)).min(total_len);
        let seg_end = (pos + dash_len).min(total_len);

        if seg_end > seg_start && pos + dash_len > 0.0 {
            let p1 = start + dir * seg_start;
            let p2 = start + dir * seg_end;
            painter.line_segment([p1, p2], egui::Stroke::new(1.0, egui::Color32::WHITE));
        }

        pos += dash_len * 2.0;
    }
}

/// Draw marching ants around the transform bounding box (follows scale + skew + rotation).
fn draw_transform_marching_ants(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    img_rect: egui::Rect,
    ts: &TransformState,
    pixel_size: f32,
) {
    let [tl, tr, br, bl] = transform_box_corners(ts, img_rect, pixel_size);

    let painter = ui.painter();
    let time = ctx.input(|i| i.time);
    let dash_offset = ((time * 8.0) % 8.0) as f32;
    let dash_len = 4.0;

    draw_marching_ant_line(painter, tl, tr, dash_offset, dash_len);
    draw_marching_ant_line(painter, tr, br, dash_offset, dash_len);
    draw_marching_ant_line(painter, br, bl, dash_offset, dash_len);
    draw_marching_ant_line(painter, bl, tl, dash_offset, dash_len);

    ctx.request_repaint();
}

/// Draw the Aseprite-style canvas resize preview overlay.
/// Shows the new canvas bounding box as blue guide lines, darkens areas
/// of the original canvas that will be cropped, and extends guide lines
/// to the panel edges.
fn draw_canvas_resize_preview(
    ui: &mut egui::Ui,
    img_rect: egui::Rect,
    panel_rect: egui::Rect,
    old_w: u32,
    old_h: u32,
    new_w: u32,
    new_h: u32,
    anchor: ResizeAnchor,
    pixel_size: f32,
) {
    let painter = ui.painter();

    // offset() returns where old content lands in the new canvas.
    // So the new canvas origin, in old-canvas pixel coords, is (-ox, -oy).
    let (ox, oy) = anchor.offset(old_w, old_h, new_w, new_h);

    // New canvas rect in screen coordinates
    let new_left   = img_rect.left() + (-ox as f32) * pixel_size;
    let new_top    = img_rect.top()  + (-oy as f32) * pixel_size;
    let new_right  = new_left + new_w as f32 * pixel_size;
    let new_bottom = new_top  + new_h as f32 * pixel_size;

    let new_rect = egui::Rect::from_min_max(
        egui::pos2(new_left, new_top),
        egui::pos2(new_right, new_bottom),
    );

    // -- Dark overlay on cropped regions --
    // Darken parts of the original canvas that fall outside the new canvas bounds.
    let dark = egui::Color32::from_rgba_unmultiplied(0, 0, 0, 120);

    // Clamp the new rect edges to the old rect for splitting
    let clip_top    = new_rect.top().max(img_rect.top()).min(img_rect.bottom());
    let clip_bottom = new_rect.bottom().max(img_rect.top()).min(img_rect.bottom());
    let clip_left   = new_rect.left().max(img_rect.left()).min(img_rect.right());
    let clip_right  = new_rect.right().max(img_rect.left()).min(img_rect.right());

    // Top strip (full width)
    if clip_top > img_rect.top() {
        painter.rect_filled(
            egui::Rect::from_min_max(img_rect.left_top(), egui::pos2(img_rect.right(), clip_top)),
            0.0, dark,
        );
    }
    // Bottom strip (full width)
    if clip_bottom < img_rect.bottom() {
        painter.rect_filled(
            egui::Rect::from_min_max(egui::pos2(img_rect.left(), clip_bottom), img_rect.right_bottom()),
            0.0, dark,
        );
    }
    // Left strip (between top/bottom clips)
    if clip_left > img_rect.left() && clip_bottom > clip_top {
        painter.rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(img_rect.left(), clip_top),
                egui::pos2(clip_left, clip_bottom),
            ),
            0.0, dark,
        );
    }
    // Right strip (between top/bottom clips)
    if clip_right < img_rect.right() && clip_bottom > clip_top {
        painter.rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(clip_right, clip_top),
                egui::pos2(img_rect.right(), clip_bottom),
            ),
            0.0, dark,
        );
    }

    // -- Blue guide lines (extending to panel edges) --
    let blue = egui::Color32::from_rgb(60, 140, 255);
    let stroke = egui::Stroke::new(1.0, blue);

    // Horizontal guides at new top and bottom edges
    painter.line_segment(
        [egui::pos2(panel_rect.left(), new_top), egui::pos2(panel_rect.right(), new_top)],
        stroke,
    );
    painter.line_segment(
        [egui::pos2(panel_rect.left(), new_bottom), egui::pos2(panel_rect.right(), new_bottom)],
        stroke,
    );
    // Vertical guides at new left and right edges
    painter.line_segment(
        [egui::pos2(new_left, panel_rect.top()), egui::pos2(new_left, panel_rect.bottom())],
        stroke,
    );
    painter.line_segment(
        [egui::pos2(new_right, panel_rect.top()), egui::pos2(new_right, panel_rect.bottom())],
        stroke,
    );
}

/// Draw symmetry guide lines on the canvas
fn draw_symmetry_guides(ui: &mut egui::Ui, img_rect: egui::Rect, symmetry: SymmetryMode) {
    let painter = ui.painter();
    let guide_color = egui::Color32::from_rgba_unmultiplied(255, 100, 200, 180);
    let stroke = egui::Stroke::new(1.5, guide_color);

    let center_x = img_rect.center().x;
    let center_y = img_rect.center().y;

    match symmetry {
        SymmetryMode::None => {}
        SymmetryMode::Horizontal => {
            // Vertical line at center (for left-right mirroring)
            painter.line_segment(
                [egui::pos2(center_x, img_rect.top()), egui::pos2(center_x, img_rect.bottom())],
                stroke,
            );
        }
        SymmetryMode::Vertical => {
            // Horizontal line at center (for top-bottom mirroring)
            painter.line_segment(
                [egui::pos2(img_rect.left(), center_y), egui::pos2(img_rect.right(), center_y)],
                stroke,
            );
        }
        SymmetryMode::Both => {
            // Both vertical and horizontal lines
            painter.line_segment(
                [egui::pos2(center_x, img_rect.top()), egui::pos2(center_x, img_rect.bottom())],
                stroke,
            );
            painter.line_segment(
                [egui::pos2(img_rect.left(), center_y), egui::pos2(img_rect.right(), center_y)],
                stroke,
            );
        }
    }
}

/// Draw transform 8 handles (accounting for scale, skew, and rotation).
fn draw_transform_handles(
    ui: &mut egui::Ui,
    img_rect: egui::Rect,
    ts: &TransformState,
    pixel_size: f32,
) {
    let [tl, tr, br, bl] = transform_box_corners(ts, img_rect, pixel_size);

    // Edge midpoints
    let mid = |a: egui::Pos2, b: egui::Pos2| egui::pos2((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
    let mt = mid(tl, tr);
    let mr = mid(tr, br);
    let mb = mid(bl, br);
    let ml = mid(tl, bl);

    let handle_size = 6.0;
    let fill = egui::Color32::WHITE;
    let handle_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(60, 130, 220));

    // 4 corners + 4 edge midpoints = 8 handles
    for pos in [tl, tr, br, bl, mt, mr, mb, ml] {
        let handle_rect = egui::Rect::from_center_size(pos, egui::vec2(handle_size, handle_size));
        ui.painter().rect(handle_rect, 0.0, fill, handle_stroke, egui::StrokeKind::Inside);
    }
}

/// Draw preview transform handles around a selection's bounding box.
/// These are purely visual (not interactive) -- shown immediately after a
/// marquee selection so the user knows they can click inside to transform.
fn draw_selection_preview_handles(
    ui: &mut egui::Ui,
    img_rect: egui::Rect,
    selection: &Selection,
    pixel_size: f32,
) {
    let bounds = match selection.bounds() {
        Some(b) => b,
        None => return,
    };
    let (min_x, min_y, max_x, max_y) = bounds;

    let box_x = img_rect.min.x + min_x as f32 * pixel_size;
    let box_y = img_rect.min.y + min_y as f32 * pixel_size;
    let box_w = (max_x - min_x + 1) as f32 * pixel_size;
    let box_h = (max_y - min_y + 1) as f32 * pixel_size;

    let handle_size = 6.0;
    let half = handle_size / 2.0;

    let raw_handles = [
        egui::pos2(box_x, box_y),                              // top-left
        egui::pos2(box_x + box_w / 2.0, box_y),               // top-center
        egui::pos2(box_x + box_w, box_y),                      // top-right
        egui::pos2(box_x + box_w, box_y + box_h / 2.0),       // right-center
        egui::pos2(box_x + box_w, box_y + box_h),              // bottom-right
        egui::pos2(box_x + box_w / 2.0, box_y + box_h),       // bottom-center
        egui::pos2(box_x, box_y + box_h),                      // bottom-left
        egui::pos2(box_x, box_y + box_h / 2.0),               // left-center
    ];

    let fill = egui::Color32::WHITE;
    let handle_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(60, 130, 220));

    for pos in &raw_handles {
        let handle_rect = egui::Rect::from_center_size(*pos, egui::vec2(handle_size, handle_size));
        ui.painter().rect(handle_rect, 0.0, fill, handle_stroke, egui::StrokeKind::Inside);
    }

    // Rotation indicator above top-center
    let rot_pos = egui::pos2(box_x + box_w / 2.0, box_y - 12.0 - half);
    let rot_rect = egui::Rect::from_center_size(rot_pos, egui::vec2(handle_size, handle_size));
    ui.painter().rect(rot_rect, handle_size / 2.0, egui::Color32::from_rgb(100, 180, 255), handle_stroke, egui::StrokeKind::Inside);
}

/// Draw lasso path overlay (freehand drag + polygonal vertices + rubber-band).
fn draw_lasso_overlay(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    view: &CanvasViewState,
    panel_rect: egui::Rect,
    canvas_w: u32,
    canvas_h: u32,
    img_rect: egui::Rect,
    pixel_size: f32,
    _active_tool: ActiveTool,
) {
    let painter = ui.painter_at(panel_rect);
    let shadow = egui::Color32::from_rgba_premultiplied(0, 0, 0, 180);
    let white = egui::Color32::WHITE;

    // Helper: canvas pixel center to screen pos
    let to_screen = |cx: i32, cy: i32| -> egui::Pos2 {
        egui::pos2(
            img_rect.min.x + (cx as f32 + 0.5) * pixel_size,
            img_rect.min.y + (cy as f32 + 0.5) * pixel_size,
        )
    };

    match &view.mode {
        super::CanvasMode::LassoDragging { .. } => {
            // Draw freehand path
            let points = &view.lasso_points;
            if points.len() >= 2 {
                // Draw path segments (thinned: every Nth point at low zoom, all at high zoom)
                let step = if pixel_size < 2.0 { 3 } else { 1 };
                let screen_points: Vec<egui::Pos2> = points.iter()
                    .step_by(step)
                    .map(|p| to_screen(p.x, p.y))
                    .collect();

                // Shadow stroke
                for pair in screen_points.windows(2) {
                    painter.line_segment([pair[0], pair[1]], egui::Stroke::new(2.0, shadow));
                }
                // White stroke
                for pair in screen_points.windows(2) {
                    painter.line_segment([pair[0], pair[1]], egui::Stroke::new(1.0, white));
                }

                // Dashed closing line from last to first
                if let (Some(first), Some(last)) = (points.first(), points.last()) {
                    let p0 = to_screen(first.x, first.y);
                    let p1 = to_screen(last.x, last.y);
                    draw_dashed_line(&painter, p0, p1, shadow, 1.5, 4.0, 4.0);
                    draw_dashed_line(&painter, p0, p1, white, 1.0, 4.0, 4.0);
                }
                ctx.request_repaint();
            }
        }
        super::CanvasMode::LassoPolygon { vertices, .. } => {
            if !vertices.is_empty() {
                // Draw placed segments (solid)
                for pair in vertices.windows(2) {
                    let p0 = to_screen(pair[0].x, pair[0].y);
                    let p1 = to_screen(pair[1].x, pair[1].y);
                    painter.line_segment([p0, p1], egui::Stroke::new(2.0, shadow));
                    painter.line_segment([p0, p1], egui::Stroke::new(1.0, white));
                }

                // Draw vertex markers
                for v in vertices.iter() {
                    let sp = to_screen(v.x, v.y);
                    painter.rect_filled(
                        egui::Rect::from_center_size(sp, egui::vec2(5.0, 5.0)),
                        0.0,
                        white,
                    );
                    painter.rect_stroke(
                        egui::Rect::from_center_size(sp, egui::vec2(5.0, 5.0)),
                        0.0,
                        egui::Stroke::new(1.0, shadow),
                        egui::StrokeKind::Outside,
                    );
                }

                // Rubber-band line from last vertex to cursor
                if let Some(cursor_pos) = ui.input(|i| i.pointer.latest_pos()) {
                    let last = vertices.last().unwrap();
                    let mut canvas_cursor = view.screen_to_canvas(cursor_pos, panel_rect, canvas_w, canvas_h);

                    // Shift constraint
                    if ui.input(|i| i.modifiers.shift) {
                        let dx = (canvas_cursor.x - last.x) as f64;
                        let dy = (canvas_cursor.y - last.y) as f64;
                        let dist = (dx * dx + dy * dy).sqrt();
                        if dist > 0.5 {
                            let angle = dy.atan2(dx);
                            let pi_4 = std::f64::consts::FRAC_PI_4;
                            let snapped = (angle / pi_4).round() * pi_4;
                            canvas_cursor = yoyopix_core::Point::new(
                                last.x + (dist * snapped.cos()).round() as i32,
                                last.y + (dist * snapped.sin()).round() as i32,
                            );
                        }
                    }

                    let p_last = to_screen(last.x, last.y);
                    let p_cursor = to_screen(canvas_cursor.x, canvas_cursor.y);
                    draw_dashed_line(&painter, p_last, p_cursor, shadow, 1.5, 6.0, 4.0);
                    draw_dashed_line(&painter, p_last, p_cursor, white, 1.0, 6.0, 4.0);

                    // Closing line preview (dashed, from cursor to first)
                    if vertices.len() >= 2 {
                        let first = vertices[0];
                        let p_first = to_screen(first.x, first.y);
                        let close_color = egui::Color32::from_rgba_premultiplied(255, 255, 255, 100);
                        draw_dashed_line(&painter, p_cursor, p_first, close_color, 1.0, 4.0, 4.0);
                    }

                    // Highlight first vertex when cursor is near (close-snap indicator)
                    let first = vertices[0];
                    let p_first = to_screen(first.x, first.y);
                    let snap_screen_dist = 3.0 * pixel_size.max(3.0);
                    if (p_cursor.x - p_first.x).abs() < snap_screen_dist
                        && (p_cursor.y - p_first.y).abs() < snap_screen_dist
                        && vertices.len() >= 3
                    {
                        painter.circle_stroke(p_first, 6.0, egui::Stroke::new(2.0, egui::Color32::from_rgb(100, 200, 255)));
                    }
                }

                ctx.request_repaint();
            }
        }
        super::CanvasMode::LassoMagnetic { .. } => {
            if let Some(ref ms) = view.magnetic_lasso {
                let anchor_color = egui::Color32::from_rgb(100, 200, 255);

                // Draw computed path segments
                for seg in &ms.segments {
                    if seg.len() >= 2 {
                        for pair in seg.windows(2) {
                            let p0 = to_screen(pair[0].0, pair[0].1);
                            let p1 = to_screen(pair[1].0, pair[1].1);
                            painter.line_segment([p0, p1], egui::Stroke::new(2.0, shadow));
                            painter.line_segment([p0, p1], egui::Stroke::new(1.0, white));
                        }
                    }
                }

                // Draw anchor points
                for anchor in &ms.anchors {
                    let sp = to_screen(anchor.x, anchor.y);
                    painter.circle_filled(sp, 3.0, anchor_color);
                    painter.circle_stroke(sp, 3.0, egui::Stroke::new(1.0, shadow));
                }

                // Live tentative segment from last anchor to cursor
                if let Some(cursor_pos) = ui.input(|i| i.pointer.latest_pos()) {
                    if let Some(last) = ms.anchors.last() {
                        let raw_cursor = view.screen_to_canvas(cursor_pos, panel_rect, canvas_w, canvas_h);
                        // Clamp cursor to canvas to avoid capacity overflow in edge_snap_path
                        let cx = raw_cursor.x.max(0).min(canvas_w as i32 - 1);
                        let cy = raw_cursor.y.max(0).min(canvas_h as i32 - 1);
                        // Compute tentative edge-snapped path
                        let tentative = yoyopix_algo::edge_snap_path(
                            (last.x, last.y), (cx, cy),
                            ms.gradient_w, ms.gradient_h, &ms.gradient_cache,
                            ms.search_radius,
                        );
                        if tentative.len() >= 2 {
                            for pair in tentative.windows(2) {
                                let p0 = to_screen(pair[0].0, pair[0].1);
                                let p1 = to_screen(pair[1].0, pair[1].1);
                                painter.line_segment([p0, p1], egui::Stroke::new(1.5, shadow));
                                painter.line_segment([p0, p1], egui::Stroke::new(1.0, anchor_color));
                            }
                        }

                        // Highlight first anchor when near (close-snap indicator)
                        if ms.anchors.len() >= 3 {
                            let first = ms.anchors[0];
                            let p_first = to_screen(first.x, first.y);
                            let p_cursor = to_screen(cx, cy);
                            let snap_screen_dist = 3.0 * pixel_size.max(3.0);
                            if (p_cursor.x - p_first.x).abs() < snap_screen_dist
                                && (p_cursor.y - p_first.y).abs() < snap_screen_dist
                            {
                                painter.circle_stroke(p_first, 6.0, egui::Stroke::new(2.0, egui::Color32::from_rgb(255, 200, 100)));
                            }
                        }
                    }
                }

                ctx.request_repaint();
            }
        }
        _ => {}
    }
}

/// Draw a dashed line segment between two screen-space points.
fn draw_dashed_line(
    painter: &egui::Painter,
    from: egui::Pos2,
    to: egui::Pos2,
    color: egui::Color32,
    width: f32,
    dash_len: f32,
    gap_len: f32,
) {
    let dx = to.x - from.x;
    let dy = to.y - from.y;
    let total_len = (dx * dx + dy * dy).sqrt();
    if total_len < 0.5 { return; }
    let dir_x = dx / total_len;
    let dir_y = dy / total_len;
    let cycle = dash_len + gap_len;
    let mut t = 0.0f32;
    while t < total_len {
        let seg_start = t;
        let seg_end = (t + dash_len).min(total_len);
        let p0 = egui::pos2(from.x + dir_x * seg_start, from.y + dir_y * seg_start);
        let p1 = egui::pos2(from.x + dir_x * seg_end, from.y + dir_y * seg_end);
        painter.line_segment([p0, p1], egui::Stroke::new(width, color));
        t += cycle;
    }
}

/// Draw overlay indicators for the Curve tool's control points and handles.
fn draw_curve_overlay(
    ui: &mut egui::Ui,
    view: &CanvasViewState,
    panel_rect: egui::Rect,
    canvas_w: u32,
    canvas_h: u32,
    img_rect: egui::Rect,
    pixel_size: f32,
) {
    let painter = ui.painter();

    // Convert image-space point to screen-space center of the pixel
    let to_screen = |p: Point| -> egui::Pos2 {
        egui::pos2(
            img_rect.left() + (p.x as f32 + 0.5) * pixel_size,
            img_rect.top() + (p.y as f32 + 0.5) * pixel_size,
        )
    };

    let start_screen = to_screen(view.curve_start);
    let end_screen = to_screen(view.curve_end);

    let dot_radius = 3.5_f32;
    let line_color = egui::Color32::from_rgba_unmultiplied(255, 255, 255, 180);
    let dot_color_endpoint = egui::Color32::from_rgb(100, 180, 255);
    let dot_color_ctrl = egui::Color32::from_rgb(255, 120, 60);
    let handle_color = egui::Color32::from_rgba_unmultiplied(255, 120, 60, 140);

    // Always draw start and end dots
    painter.circle_filled(start_screen, dot_radius, dot_color_endpoint);
    painter.circle_filled(end_screen, dot_radius, dot_color_endpoint);

    match view.curve_phase {
        CurvePhase::DraggingExtreme => {
            // Just show the two endpoints connected by a thin line
            painter.line_segment([start_screen, end_screen], egui::Stroke::new(1.0, line_color));
        }
        CurvePhase::SettingCtrl1 => {
            // Show cursor as ctrl1 candidate -- draw handle lines
            if let Some(mouse_pos) = ui.input(|i| i.pointer.latest_pos()) {
                let ctrl = view.screen_to_canvas(mouse_pos, panel_rect, canvas_w, canvas_h);
                let ctrl_screen = to_screen(ctrl);
                // Handle lines: start->ctrl, ctrl->end
                painter.line_segment([start_screen, ctrl_screen], egui::Stroke::new(1.0, handle_color));
                painter.line_segment([ctrl_screen, end_screen], egui::Stroke::new(1.0, handle_color));
                painter.circle_filled(ctrl_screen, dot_radius, dot_color_ctrl);
            }
        }
        CurvePhase::SettingCtrl2 => {
            // ctrl1 is locked, cursor is ctrl2 candidate
            let ctrl1_screen = to_screen(view.curve_ctrl1);
            // Handle line: start->ctrl1
            painter.line_segment([start_screen, ctrl1_screen], egui::Stroke::new(1.0, handle_color));
            painter.circle_filled(ctrl1_screen, dot_radius, dot_color_ctrl);

            if let Some(mouse_pos) = ui.input(|i| i.pointer.latest_pos()) {
                let ctrl2 = view.screen_to_canvas(mouse_pos, panel_rect, canvas_w, canvas_h);
                let ctrl2_screen = to_screen(ctrl2);
                // Handle line: ctrl2->end
                painter.line_segment([ctrl2_screen, end_screen], egui::Stroke::new(1.0, handle_color));
                painter.circle_filled(ctrl2_screen, dot_radius, dot_color_ctrl);
            }
        }
        CurvePhase::Idle => {}
    }
}

/// Draw tile stamp preview: hover tile at cursor + shape preview cells during drag.
fn draw_tile_stamp_preview(
    ui: &mut egui::Ui,
    img_rect: egui::Rect,
    pixel_size: f32,
    preview: &TileStampPreview,
) {
    let painter = ui.painter();
    let tw = preview.tile_w as f32 * pixel_size;
    let th = preview.tile_h as f32 * pixel_size;

    let cell_to_rect = |gx: i32, gy: i32| -> egui::Rect {
        let sx = img_rect.left() + gx as f32 * tw;
        let sy = img_rect.top() + gy as f32 * th;
        egui::Rect::from_min_size(egui::pos2(sx, sy), egui::vec2(tw, th))
    };

    // 1. Shape preview cells (during two-point tool drag)
    if !preview.preview_cells.is_empty() {
        let highlight = egui::Color32::from_rgba_unmultiplied(100, 200, 255, 60);
        for &(gx, gy) in &preview.preview_cells {
            if gx < 0 || gy < 0 || gx as u32 >= preview.grid_w || gy as u32 >= preview.grid_h {
                continue;
            }
            let cell_rect = cell_to_rect(gx, gy);
            // Draw tile image if available
            if let Some(ref tex) = preview.tile_texture {
                painter.image(
                    tex.id(),
                    cell_rect,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    egui::Color32::from_rgba_unmultiplied(255, 255, 255, 140),
                );
            }
            painter.rect_filled(cell_rect, 0.0, highlight);
        }
    }

    // 2. Hover cursor preview at single grid cell
    if let Some((gx, gy)) = preview.hover_cell {
        if gx >= 0 && gy >= 0 && (gx as u32) < preview.grid_w && (gy as u32) < preview.grid_h {
            let cell_rect = cell_to_rect(gx, gy);

            if let Some(ref tex) = preview.tile_texture {
                painter.image(
                    tex.id(),
                    cell_rect,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    egui::Color32::from_rgba_unmultiplied(255, 255, 255, 140),
                );
            }

            // White border highlight
            let border_color = egui::Color32::from_rgba_unmultiplied(255, 255, 255, 180);
            painter.rect_stroke(cell_rect, 0.0, egui::Stroke::new(2.0, border_color), egui::StrokeKind::Outside);

            // Flip indicator labels (bottom-right corner of hovered cell)
            if preview.stamp_flip.any() {
                let mut label = String::new();
                if preview.stamp_flip.flip_h { label.push('H'); }
                if preview.stamp_flip.flip_v { label.push('V'); }
                if preview.stamp_flip.flip_d { label.push('D'); }
                let font = egui::FontId::monospace(10.0);
                painter.text(
                    cell_rect.right_bottom() - egui::vec2(2.0, 2.0),
                    egui::Align2::RIGHT_BOTTOM,
                    &label,
                    font,
                    egui::Color32::from_rgba_unmultiplied(255, 200, 100, 220),
                );
            }
        }
    }
}

// ──────────────────────────────────────────────────────────────────────────────
// Crop overlay
// ──────────────────────────────────────────────────────────────────────────────

fn draw_crop_overlay(
    ui: &mut egui::Ui,
    view: &CanvasViewState,
    panel_rect: egui::Rect,
    canvas_w: u32,
    canvas_h: u32,
    cs: &crate::document::CropState,
    _pixel_size: f32,
) {
    use crate::document::CropOverlay;

    let painter = ui.painter_at(panel_rect);

    // Convert crop rect to screen coordinates
    let tl = view.canvas_to_screen(cs.x as f32, cs.y as f32, panel_rect, canvas_w, canvas_h);
    let br = view.canvas_to_screen(
        cs.x as f32 + cs.w as f32,
        cs.y as f32 + cs.h as f32,
        panel_rect, canvas_w, canvas_h,
    );
    let crop_rect = egui::Rect::from_min_max(
        egui::pos2(tl.x.min(br.x), tl.y.min(br.y)),
        egui::pos2(tl.x.max(br.x), tl.y.max(br.y)),
    );

    // Canvas bounds in screen space
    let canvas_tl = view.canvas_to_screen(0.0, 0.0, panel_rect, canvas_w, canvas_h);
    let canvas_br = view.canvas_to_screen(canvas_w as f32, canvas_h as f32, panel_rect, canvas_w, canvas_h);
    let canvas_rect = egui::Rect::from_min_max(
        egui::pos2(canvas_tl.x.min(canvas_br.x), canvas_tl.y.min(canvas_br.y)),
        egui::pos2(canvas_tl.x.max(canvas_br.x), canvas_tl.y.max(canvas_br.y)),
    );

    // ── Shield: darken outside crop rect ──
    let shield = egui::Color32::from_rgba_unmultiplied(0, 0, 0, 128);

    // Top strip
    if crop_rect.min.y > canvas_rect.min.y {
        painter.rect_filled(
            egui::Rect::from_min_max(canvas_rect.min, egui::pos2(canvas_rect.max.x, crop_rect.min.y)),
            0.0, shield,
        );
    }
    // Bottom strip
    if crop_rect.max.y < canvas_rect.max.y {
        painter.rect_filled(
            egui::Rect::from_min_max(egui::pos2(canvas_rect.min.x, crop_rect.max.y), canvas_rect.max),
            0.0, shield,
        );
    }
    // Left strip (between top/bottom strips)
    if crop_rect.min.x > canvas_rect.min.x {
        painter.rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(canvas_rect.min.x, crop_rect.min.y),
                egui::pos2(crop_rect.min.x, crop_rect.max.y),
            ),
            0.0, shield,
        );
    }
    // Right strip (between top/bottom strips)
    if crop_rect.max.x < canvas_rect.max.x {
        painter.rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(crop_rect.max.x, crop_rect.min.y),
                egui::pos2(canvas_rect.max.x, crop_rect.max.y),
            ),
            0.0, shield,
        );
    }

    // ── Crop box border ──
    painter.rect_stroke(crop_rect, 0.0, egui::Stroke::new(1.0, egui::Color32::WHITE), egui::StrokeKind::Outside);

    // ── Overlay grid ──
    let grid_color = egui::Color32::from_rgba_unmultiplied(255, 255, 255, 100);
    let grid_stroke = egui::Stroke::new(0.5, grid_color);
    let cw = crop_rect.width();
    let ch = crop_rect.height();

    match cs.overlay {
        CropOverlay::RuleOfThirds => {
            for i in 1..=2 {
                let fx = crop_rect.min.x + cw * i as f32 / 3.0;
                let fy = crop_rect.min.y + ch * i as f32 / 3.0;
                painter.line_segment([egui::pos2(fx, crop_rect.min.y), egui::pos2(fx, crop_rect.max.y)], grid_stroke);
                painter.line_segment([egui::pos2(crop_rect.min.x, fy), egui::pos2(crop_rect.max.x, fy)], grid_stroke);
            }
        }
        CropOverlay::Grid => {
            // 3x3 grid (same positions as thirds)
            for i in 1..=2 {
                let fx = crop_rect.min.x + cw * i as f32 / 3.0;
                let fy = crop_rect.min.y + ch * i as f32 / 3.0;
                painter.line_segment([egui::pos2(fx, crop_rect.min.y), egui::pos2(fx, crop_rect.max.y)], grid_stroke);
                painter.line_segment([egui::pos2(crop_rect.min.x, fy), egui::pos2(crop_rect.max.x, fy)], grid_stroke);
            }
            // Plus additional subdivisions for a 6x6 grid
            for i in 1..=5 {
                if i % 2 == 1 { // skip the ones already drawn (thirds)
                    let fx = crop_rect.min.x + cw * i as f32 / 6.0;
                    let fy = crop_rect.min.y + ch * i as f32 / 6.0;
                    let faint = egui::Stroke::new(0.3, egui::Color32::from_rgba_unmultiplied(255, 255, 255, 50));
                    painter.line_segment([egui::pos2(fx, crop_rect.min.y), egui::pos2(fx, crop_rect.max.y)], faint);
                    painter.line_segment([egui::pos2(crop_rect.min.x, fy), egui::pos2(crop_rect.max.x, fy)], faint);
                }
            }
        }
        CropOverlay::Diagonal => {
            painter.line_segment([crop_rect.left_top(), crop_rect.right_bottom()], grid_stroke);
            painter.line_segment([crop_rect.right_top(), crop_rect.left_bottom()], grid_stroke);
        }
        CropOverlay::Triangle => {
            // Main diagonal
            painter.line_segment([crop_rect.left_top(), crop_rect.right_bottom()], grid_stroke);
            // Perpendicular from top-right to diagonal
            painter.line_segment([crop_rect.right_top(), crop_rect.center_bottom()], grid_stroke);
            // Perpendicular from bottom-left to diagonal
            painter.line_segment([crop_rect.left_bottom(), crop_rect.center_top()], grid_stroke);
        }
        CropOverlay::GoldenRatio => {
            let phi = 0.381966; // 1 - 1/phi
            for &f in &[phi, 1.0 - phi] {
                let fx = crop_rect.min.x + cw * f;
                let fy = crop_rect.min.y + ch * f;
                painter.line_segment([egui::pos2(fx, crop_rect.min.y), egui::pos2(fx, crop_rect.max.y)], grid_stroke);
                painter.line_segment([egui::pos2(crop_rect.min.x, fy), egui::pos2(crop_rect.max.x, fy)], grid_stroke);
            }
        }
        CropOverlay::GoldenSpiral => {
            // Draw golden ratio lines as base
            let phi = 0.381966;
            for &f in &[phi, 1.0 - phi] {
                let fx = crop_rect.min.x + cw * f;
                let fy = crop_rect.min.y + ch * f;
                let faint = egui::Stroke::new(0.3, egui::Color32::from_rgba_unmultiplied(255, 255, 255, 40));
                painter.line_segment([egui::pos2(fx, crop_rect.min.y), egui::pos2(fx, crop_rect.max.y)], faint);
                painter.line_segment([egui::pos2(crop_rect.min.x, fy), egui::pos2(crop_rect.max.x, fy)], faint);
            }
            // Approximate golden spiral with quarter arcs
            draw_golden_spiral(&painter, crop_rect, grid_stroke);
        }
    }

    // ── Handles ──
    let handle_size = 5.0;
    let handle_color = egui::Color32::WHITE;
    let handle_stroke = egui::Stroke::new(1.0, egui::Color32::from_gray(40));
    let mid_x = (crop_rect.min.x + crop_rect.max.x) * 0.5;
    let mid_y = (crop_rect.min.y + crop_rect.max.y) * 0.5;

    let handle_positions = [
        egui::pos2(crop_rect.min.x, crop_rect.min.y), // TL
        egui::pos2(mid_x, crop_rect.min.y),            // T
        egui::pos2(crop_rect.max.x, crop_rect.min.y), // TR
        egui::pos2(crop_rect.min.x, mid_y),            // L
        egui::pos2(crop_rect.max.x, mid_y),            // R
        egui::pos2(crop_rect.min.x, crop_rect.max.y), // BL
        egui::pos2(mid_x, crop_rect.max.y),            // B
        egui::pos2(crop_rect.max.x, crop_rect.max.y), // BR
    ];

    for pos in &handle_positions {
        let r = egui::Rect::from_center_size(*pos, egui::vec2(handle_size * 2.0, handle_size * 2.0));
        painter.rect_filled(r, 0.0, handle_color);
        painter.rect_stroke(r, 0.0, handle_stroke, egui::StrokeKind::Outside);
    }
}

/// Draw a golden spiral approximation using quarter-circle arcs.
fn draw_golden_spiral(painter: &egui::Painter, rect: egui::Rect, stroke: egui::Stroke) {
    let phi: f32 = 1.618033988;
    let mut x = rect.min.x;
    let mut y = rect.min.y;
    let mut w = rect.width();
    let mut h = rect.height();

    // Iterate a few subdivisions, drawing quarter arcs
    for i in 0..6 {
        let r = if w > h { h } else { w };
        // Draw quarter arc
        let segments = 16;
        let (cx, cy, start_angle): (f32, f32, f32) = match i % 4 {
            0 => (x + r, y + r, std::f32::consts::PI),           // bottom-right of square
            1 => (x + w - r, y + r, std::f32::consts::PI * 1.5), // bottom-left
            2 => (x + w - r, y + h - r, 0.0),                    // top-left
            3 => (x + r, y + h - r, std::f32::consts::FRAC_PI_2), // top-right
            _ => unreachable!(),
        };
        let mut points = Vec::with_capacity(segments + 1);
        for s in 0..=segments {
            let angle = start_angle + std::f32::consts::FRAC_PI_2 * s as f32 / segments as f32;
            points.push(egui::pos2(cx + r * angle.cos(), cy + r * angle.sin()));
        }
        for pair in points.windows(2) {
            painter.line_segment([pair[0], pair[1]], stroke);
        }

        // Subdivide: remove the square and continue with the remainder
        match i % 4 {
            0 => { x += r; w -= r; }
            1 => { y += r; h -= r; }
            2 => { w -= r; }
            3 => { h -= r; }
            _ => {}
        }

        if w < 2.0 || h < 2.0 { break; }
        // Scale down by phi for golden ratio subdivision
        let _ = phi; // phi used conceptually; actual subdivision is geometric
    }
}
