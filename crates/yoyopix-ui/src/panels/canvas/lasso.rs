use egui;
use yoyopix_core::{Point, Sprite, FrameIndex, LayerId};
use crate::panels::toolbar::{SelectionMode};
use super::{CanvasViewState, CanvasAction, CanvasMode, MagneticLassoState, get_active_image};

/// Handle freehand Lasso tool interaction (press-drag-release).
///
/// Drag to draw a freehand path; on release the shape auto-closes
/// and emits a LassoSelect action.
pub(super) fn handle_freehand_lasso_input(
    ui: &mut egui::Ui,
    view: &mut CanvasViewState,
    panel_rect: egui::Rect,
    canvas_w: u32,
    canvas_h: u32,
    selection_mode: &SelectionMode,
    press_started: bool,
    press_held: bool,
    press_released: bool,
) -> Option<CanvasAction> {
    if press_started {
        // Lock selection mode from modifier keys at press-start
        let (shift_held, ctrl_held) = ui.input(|i| (i.modifiers.shift, i.modifiers.ctrl));
        let mode = if ctrl_held && shift_held {
            SelectionMode::Intersect
        } else if shift_held {
            SelectionMode::Add
        } else {
            *selection_mode
        };
        view.selection_mode_override = Some(mode);
        view.mode = CanvasMode::LassoDragging { mode };
        view.lasso_points.clear();

        if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
            let canvas_pos = view.screen_to_canvas(pos, panel_rect, canvas_w, canvas_h);
            view.lasso_points.push(canvas_pos);
        }
    }

    if press_held {
        if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
            let canvas_pos = view.screen_to_canvas(pos, panel_rect, canvas_w, canvas_h);
            // Interpolate with Bresenham to fill gaps from fast mouse movement
            if let Some(&last) = view.lasso_points.last() {
                if canvas_pos.x != last.x || canvas_pos.y != last.y {
                    let line = yoyopix_algo::bresenham_line(last.x, last.y, canvas_pos.x, canvas_pos.y);
                    // Skip first point (already in the list), append rest
                    for &(px, py) in line.iter().skip(1) {
                        view.lasso_points.push(Point::new(px, py));
                    }
                }
            }
        }
    }

    if press_released {
        let mode = view.selection_mode_override.unwrap_or(*selection_mode);
        view.selection_mode_override = None;
        view.mode = CanvasMode::Standby;

        let points = std::mem::take(&mut view.lasso_points);
        if points.len() >= 3 {
            // Close the polygon: line from last point back to first
            let first = points[0];
            let last = *points.last().unwrap();
            let mut vertices: Vec<(i32, i32)> = points.iter().map(|p| (p.x, p.y)).collect();
            if first.x != last.x || first.y != last.y {
                let closing = yoyopix_algo::bresenham_line(last.x, last.y, first.x, first.y);
                for &(px, py) in closing.iter().skip(1) {
                    vertices.push((px, py));
                }
            }
            return Some(CanvasAction::LassoSelect(vertices, mode));
        }
    }

    None
}

/// Handle freehand Lasso right-click drag (Subtract mode).
pub(super) fn handle_freehand_lasso_secondary(
    ui: &mut egui::Ui,
    view: &mut CanvasViewState,
    panel_rect: egui::Rect,
    canvas_w: u32,
    canvas_h: u32,
    secondary_down: bool,
    was_secondary_down: bool,
) -> Option<CanvasAction> {
    let secondary_press_started = secondary_down && !was_secondary_down;
    let secondary_press_held = secondary_down && was_secondary_down;
    let secondary_press_released = !secondary_down && was_secondary_down;

    if secondary_press_started {
        view.selection_mode_override = Some(SelectionMode::Subtract);
        view.mode = CanvasMode::LassoDragging { mode: SelectionMode::Subtract };
        view.lasso_points.clear();
        if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
            let canvas_pos = view.screen_to_canvas(pos, panel_rect, canvas_w, canvas_h);
            view.lasso_points.push(canvas_pos);
        }
    }

    if secondary_press_held {
        if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
            let canvas_pos = view.screen_to_canvas(pos, panel_rect, canvas_w, canvas_h);
            if let Some(&last) = view.lasso_points.last() {
                if canvas_pos.x != last.x || canvas_pos.y != last.y {
                    let line = yoyopix_algo::bresenham_line(last.x, last.y, canvas_pos.x, canvas_pos.y);
                    for &(px, py) in line.iter().skip(1) {
                        view.lasso_points.push(Point::new(px, py));
                    }
                }
            }
        }
    }

    if secondary_press_released {
        view.selection_mode_override = None;
        view.mode = CanvasMode::Standby;

        let points = std::mem::take(&mut view.lasso_points);
        if points.len() >= 3 {
            let first = points[0];
            let last = *points.last().unwrap();
            let mut vertices: Vec<(i32, i32)> = points.iter().map(|p| (p.x, p.y)).collect();
            if first.x != last.x || first.y != last.y {
                let closing = yoyopix_algo::bresenham_line(last.x, last.y, first.x, first.y);
                for &(px, py) in closing.iter().skip(1) {
                    vertices.push((px, py));
                }
            }
            return Some(CanvasAction::LassoSelect(vertices, SelectionMode::Subtract));
        }
    }

    None
}

/// Handle Polygonal Lasso tool interaction (multi-click vertex placement).
///
/// Click to place vertices, double-click or click near start to close.
/// Backspace removes last vertex, Esc cancels, Enter closes if 3+ vertices.
/// Shift constrains angle to 45-degree increments.
pub(super) fn handle_polygonal_lasso_input(
    ui: &mut egui::Ui,
    view: &mut CanvasViewState,
    panel_rect: egui::Rect,
    canvas_w: u32,
    canvas_h: u32,
    selection_mode: &SelectionMode,
    press_started: bool,
) -> Option<CanvasAction> {
    let esc_pressed = ui.input(|i| i.key_pressed(egui::Key::Escape));
    let enter_pressed = ui.input(|i| i.key_pressed(egui::Key::Enter));
    let backspace_pressed = ui.input(|i| i.key_pressed(egui::Key::Backspace));
    let right_clicked = ui.input(|i| i.pointer.secondary_clicked());
    let double_clicked = ui.input(|i| i.pointer.button_double_clicked(egui::PointerButton::Primary));

    // Cancel in progress
    if let CanvasMode::LassoPolygon { .. } = &view.mode {
        if esc_pressed || right_clicked {
            cancel_lasso(view);
            return None;
        }
    }

    match &view.mode {
        CanvasMode::LassoPolygon { vertices, mode } => {
            let mode = *mode;
            let mut vertices = vertices.clone();

            // Backspace: remove last vertex
            if backspace_pressed && vertices.len() > 1 {
                vertices.pop();
                view.mode = CanvasMode::LassoPolygon { vertices, mode };
                return None;
            }

            // Enter: close if 3+ vertices
            if enter_pressed && vertices.len() >= 3 {
                let verts: Vec<(i32, i32)> = vertices.iter().map(|p| (p.x, p.y)).collect();
                cancel_lasso(view);
                return Some(CanvasAction::LassoSelect(verts, mode));
            }

            // Click to add vertex or close
            if press_started {
                if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                    let mut canvas_pos = view.screen_to_canvas(pos, panel_rect, canvas_w, canvas_h);

                    // Shift: constrain angle to 45-degree increments from last vertex
                    let shift_held = ui.input(|i| i.modifiers.shift);
                    if shift_held && !vertices.is_empty() {
                        let last = *vertices.last().unwrap();
                        canvas_pos = constrain_angle_45(last, canvas_pos);
                    }

                    // Check for closure: near first vertex or double-click
                    let snap_radius = 3;
                    let near_start = if !vertices.is_empty() {
                        let first = vertices[0];
                        let dx = (canvas_pos.x - first.x).abs();
                        let dy = (canvas_pos.y - first.y).abs();
                        dx <= snap_radius && dy <= snap_radius
                    } else {
                        false
                    };

                    if (near_start || double_clicked) && vertices.len() >= 3 {
                        // Close the polygon
                        let verts: Vec<(i32, i32)> = vertices.iter().map(|p| (p.x, p.y)).collect();
                        cancel_lasso(view);
                        return Some(CanvasAction::LassoSelect(verts, mode));
                    } else if !near_start {
                        // Add new vertex
                        vertices.push(canvas_pos);
                        view.mode = CanvasMode::LassoPolygon { vertices, mode };
                    }
                }
            }
        }
        _ => {
            // Start new polygonal lasso
            if press_started {
                let (shift_held, ctrl_held) = ui.input(|i| (i.modifiers.shift, i.modifiers.ctrl));
                let mode = if ctrl_held && shift_held {
                    SelectionMode::Intersect
                } else if shift_held {
                    SelectionMode::Add
                } else {
                    *selection_mode
                };
                view.selection_mode_override = Some(mode);

                if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                    let canvas_pos = view.screen_to_canvas(pos, panel_rect, canvas_w, canvas_h);
                    view.mode = CanvasMode::LassoPolygon {
                        vertices: vec![canvas_pos],
                        mode,
                    };
                }
            }
        }
    }

    None
}

/// Handle Magnetic Lasso tool interaction.
///
/// Click to start on object edge, move along edge to auto-snap.
/// Click to force anchor, double-click or click near start to close.
/// Backspace removes last anchor, Esc cancels.
pub(super) fn handle_magnetic_lasso_input(
    ui: &mut egui::Ui,
    view: &mut CanvasViewState,
    panel_rect: egui::Rect,
    sprite: &Sprite,
    active_layer_id: Option<LayerId>,
    current_frame: FrameIndex,
    selection_mode: &SelectionMode,
    press_started: bool,
    magnetic_search_radius: u32,
    magnetic_frequency: u32,
) -> Option<CanvasAction> {
    let canvas_w = sprite.width();
    let canvas_h = sprite.height();
    let esc_pressed = ui.input(|i| i.key_pressed(egui::Key::Escape));
    let backspace_pressed = ui.input(|i| i.key_pressed(egui::Key::Backspace));
    let right_clicked = ui.input(|i| i.pointer.secondary_clicked());
    let double_clicked = ui.input(|i| i.pointer.button_double_clicked(egui::PointerButton::Primary));

    // Cancel
    if let CanvasMode::LassoMagnetic { .. } = &view.mode {
        if esc_pressed || right_clicked {
            cancel_lasso(view);
            return None;
        }
    }

    // Pre-compute cursor position before taking mutable borrow on magnetic_lasso
    // Clamp to canvas bounds to prevent capacity overflow in edge_snap_path
    let cursor_canvas_opt = if matches!(view.mode, CanvasMode::LassoMagnetic { .. }) {
        ui.input(|i| i.pointer.latest_pos())
            .map(|pos| {
                let p = view.screen_to_canvas(pos, panel_rect, canvas_w, canvas_h);
                Point::new(
                    p.x.max(0).min(canvas_w as i32 - 1),
                    p.y.max(0).min(canvas_h as i32 - 1),
                )
            })
    } else {
        None
    };

    match &view.mode {
        CanvasMode::LassoMagnetic { mode } => {
            let mode = *mode;

            // Backspace: remove last anchor + segment
            if backspace_pressed {
                if let Some(ref mut ms) = view.magnetic_lasso {
                    if ms.anchors.len() > 1 {
                        ms.anchors.pop();
                        ms.segments.pop();
                        return None;
                    }
                }
            }

            let cursor_canvas = match cursor_canvas_opt {
                Some(c) => c,
                None => return None,
            };

            let ms = view.magnetic_lasso.as_mut().unwrap();

            // Check for closure
            let snap_radius = 3;
            let near_start = if !ms.anchors.is_empty() {
                let first = ms.anchors[0];
                let dx = (cursor_canvas.x - first.x).abs();
                let dy = (cursor_canvas.y - first.y).abs();
                dx <= snap_radius && dy <= snap_radius
            } else {
                false
            };

            if press_started && (near_start || double_clicked) && ms.anchors.len() >= 3 {
                // Close: compute final segment back to start, then emit
                let last = *ms.anchors.last().unwrap();
                let first = ms.anchors[0];
                let closing_segment = yoyopix_algo::edge_snap_path(
                    (last.x, last.y), (first.x, first.y),
                    ms.gradient_w, ms.gradient_h, &ms.gradient_cache,
                    ms.search_radius,
                );

                // Flatten all segments into one vertex list
                let mut vertices: Vec<(i32, i32)> = Vec::new();
                for seg in &ms.segments {
                    for &pt in seg {
                        if vertices.last() != Some(&pt) {
                            vertices.push(pt);
                        }
                    }
                }
                for &pt in &closing_segment {
                    if vertices.last() != Some(&pt) {
                        vertices.push(pt);
                    }
                }

                cancel_lasso(view);
                if vertices.len() >= 3 {
                    return Some(CanvasAction::LassoSelect(vertices, mode));
                }
                return None;
            }

            if press_started {
                // Force-place manual anchor at cursor
                let last = *ms.anchors.last().unwrap();
                let segment = yoyopix_algo::edge_snap_path(
                    (last.x, last.y), (cursor_canvas.x, cursor_canvas.y),
                    ms.gradient_w, ms.gradient_h, &ms.gradient_cache,
                    ms.search_radius,
                );
                ms.segments.push(segment);
                ms.anchors.push(cursor_canvas);
                return None;
            }

            // Auto-anchor: check distance from last anchor
            let last = *ms.anchors.last().unwrap();
            let dx = (cursor_canvas.x - last.x) as f64;
            let dy = (cursor_canvas.y - last.y) as f64;
            let dist = (dx * dx + dy * dy).sqrt();
            let freq = ms.frequency as f64;

            if dist >= freq {
                // Auto-place anchor
                let segment = yoyopix_algo::edge_snap_path(
                    (last.x, last.y), (cursor_canvas.x, cursor_canvas.y),
                    ms.gradient_w, ms.gradient_h, &ms.gradient_cache,
                    ms.search_radius,
                );
                ms.segments.push(segment);
                ms.anchors.push(cursor_canvas);
            }
        }
        _ => {
            // Start new magnetic lasso
            if press_started {
                let (shift_held, ctrl_held) = ui.input(|i| (i.modifiers.shift, i.modifiers.ctrl));
                let mode = if ctrl_held && shift_held {
                    SelectionMode::Intersect
                } else if shift_held {
                    SelectionMode::Add
                } else {
                    *selection_mode
                };
                view.selection_mode_override = Some(mode);

                if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                    let canvas_pos = view.screen_to_canvas(pos, panel_rect, canvas_w, canvas_h);

                    // Compute Sobel gradient from active cel
                    let gradient = compute_gradient_cache(sprite, active_layer_id, current_frame, canvas_w, canvas_h);

                    view.magnetic_lasso = Some(MagneticLassoState {
                        gradient_cache: gradient,
                        gradient_w: canvas_w,
                        gradient_h: canvas_h,
                        anchors: vec![canvas_pos],
                        segments: Vec::new(),
                        search_radius: magnetic_search_radius,
                        frequency: magnetic_frequency,
                        locked_mode: mode,
                    });
                    view.mode = CanvasMode::LassoMagnetic { mode };
                }
            }
        }
    }

    None
}

/// Compute Sobel gradient cache from the active cel's image data.
fn compute_gradient_cache(
    sprite: &Sprite,
    active_layer_id: Option<LayerId>,
    current_frame: FrameIndex,
    canvas_w: u32,
    canvas_h: u32,
) -> Vec<f32> {
    if let Some(img_ref) = get_active_image(sprite, active_layer_id, current_frame) {
        let img = img_ref.read().unwrap();
        let data = img.data();
        let iw = img.width();
        let ih = img.height();

        // Build a full-canvas luminance getter that accounts for cel position
        // For simplicity, read from the image directly (pixel coords = image coords)
        yoyopix_algo::sobel_gradient(iw, ih, |x, y| {
            let off = ((y as usize) * (iw as usize) + (x as usize)) * 4;
            if off + 3 < data.len() {
                yoyopix_algo::rgba_to_luminance(data[off], data[off + 1], data[off + 2])
            } else {
                0.0
            }
        })
    } else {
        vec![0.0f32; (canvas_w * canvas_h) as usize]
    }
}

/// Cancel any in-progress lasso interaction.
pub(super) fn cancel_lasso(view: &mut CanvasViewState) {
    match &view.mode {
        CanvasMode::LassoDragging { .. } |
        CanvasMode::LassoPolygon { .. } |
        CanvasMode::LassoMagnetic { .. } => {
            view.mode = CanvasMode::Standby;
            // Only clear the override when actually cancelling an active lasso
            view.selection_mode_override = None;
        }
        _ => {}
    }
    view.lasso_points.clear();
    view.magnetic_lasso = None;
}

/// Constrain a point's angle from `origin` to the nearest 45-degree increment.
fn constrain_angle_45(origin: Point, target: Point) -> Point {
    let dx = (target.x - origin.x) as f64;
    let dy = (target.y - origin.y) as f64;
    let dist = (dx * dx + dy * dy).sqrt();
    if dist < 0.5 {
        return origin;
    }
    let angle = dy.atan2(dx);
    let pi_4 = std::f64::consts::FRAC_PI_4;
    let snapped = (angle / pi_4).round() * pi_4;
    let new_x = origin.x + (dist * snapped.cos()).round() as i32;
    let new_y = origin.y + (dist * snapped.sin()).round() as i32;
    Point::new(new_x, new_y)
}
