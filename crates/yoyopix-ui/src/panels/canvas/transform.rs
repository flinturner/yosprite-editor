use egui;
use yoyopix_core::{Affine2, PointF};
use crate::document::{TransformState, TransformDragMode};
use super::DisplayGeometry;

/// Handle transform drag interaction (scale, rotate, skew, move handles).
///
/// Uses a `TransformCage` that does all hit-testing in local (source image) space
/// by inverse-transforming the mouse position through the combined
/// canvas→screen and local→canvas affine matrices. This gives pixel-perfect
/// hit detection regardless of rotation, scale, or shear.
pub(super) fn handle_transform_input(
    ctx: &egui::Context,
    response: &egui::Response,
    transform: &mut Option<TransformState>,
    geom: &DisplayGeometry,
    needs_recomposite: &mut bool,
) {
    let Some(ref mut ts) = transform else { return; };

    let cage = TransformCage::from_state(ts, geom);

    if response.drag_started() {
        if let Some(pos) = response.interact_pointer_pos() {
            let hit = cage.hit_test(pos);
            ts.drag_mode = hit;
            ts.drag_catch = Some(pos);
            ts.drag_start_transform = Some(ts.current_transform.clone());
        }
    }

    if response.dragged() {
        // Auto-start Move if we missed drag_started (frame-timing issue when
        // entering transform from click-inside-selection).
        if ts.drag_mode.is_none() {
            if let Some(pos) = response.interact_pointer_pos() {
                ts.drag_mode = Some(TransformDragMode::Move);
                ts.drag_catch = Some(pos);
                ts.drag_start_transform = Some(ts.current_transform.clone());
            }
        }

        if let Some(drag_mode) = ts.drag_mode {
            if let Some(pos) = response.interact_pointer_pos() {
                if let (Some(catch), Some(ref start_xform)) = (ts.drag_catch, &ts.drag_start_transform) {
                    // Start from the snapshot taken at drag start
                    ts.current_transform = start_xform.clone();

                    let shift_held = ctx.input(|i| i.modifiers.shift);

                    apply_drag(
                        &mut ts.current_transform,
                        drag_mode,
                        catch,
                        pos,
                        start_xform,
                        geom,
                        shift_held,
                    );

                    *needs_recomposite = true;
                }
            }
        }
    }

    if response.drag_stopped() {
        ts.drag_mode = None;
        ts.drag_catch = None;
        ts.drag_start_transform = None;
    }

    // Cursor feedback
    if response.hovered() {
        if let Some(pos) = ctx.input(|i| i.pointer.latest_pos()) {
            if let Some(mode) = cage.hit_test(pos) {
                let rot_deg = ts.current_transform.angle_deg();
                let cursor = cursor_for_mode(mode, rot_deg);
                ctx.set_cursor_icon(cursor);
            }
        }
    }
}

/// Apply a drag operation to the transform.
fn apply_drag(
    xform: &mut yoyopix_core::Transformation,
    mode: TransformDragMode,
    catch: egui::Pos2,
    pos: egui::Pos2,
    start_xform: &yoyopix_core::Transformation,
    geom: &DisplayGeometry,
    shift_held: bool,
) {
    let pixel_size = geom.pixel_size;

    match mode {
        TransformDragMode::Move => {
            // Delta in canvas pixels, rounded to whole pixels
            let dx = ((pos.x - catch.x) / pixel_size).round();
            let dy = ((pos.y - catch.y) / pixel_size).round();

            if shift_held {
                // Constrain to dominant axis
                if dx.abs() >= dy.abs() {
                    xform.translate(dx, 0.0);
                } else {
                    xform.translate(0.0, dy);
                }
            } else {
                xform.translate(dx, dy);
            }
        }

        // Scale handles: compute new position in local space, derive scale ratio
        TransformDragMode::ScaleRight
        | TransformDragMode::ScaleLeft
        | TransformDragMode::ScaleTop
        | TransformDragMode::ScaleBottom
        | TransformDragMode::ScaleTopLeft
        | TransformDragMode::ScaleTopRight
        | TransformDragMode::ScaleBottomLeft
        | TransformDragMode::ScaleBottomRight => {
            apply_scale_drag(xform, mode, catch, pos, start_xform, geom, shift_held);
        }

        TransformDragMode::Rotate => {
            let pivot = start_xform.pivot();
            let pivot_screen = canvas_to_screen_pos(pivot.x, pivot.y, geom);
            let angle_start = (catch.y - pivot_screen.y).atan2(catch.x - pivot_screen.x);
            let angle_now = (pos.y - pivot_screen.y).atan2(pos.x - pivot_screen.x);
            let mut delta_angle = angle_now - angle_start;

            if shift_held {
                // Snap to 15-degree increments
                let snap = std::f32::consts::PI / 12.0; // 15 degrees
                let total = start_xform.angle_deg().to_radians() + delta_angle;
                let snapped = (total / snap).round() * snap;
                delta_angle = snapped - start_xform.angle_deg().to_radians();
            }

            xform.rotate_around(delta_angle, pivot);
        }

        TransformDragMode::SkewTop | TransformDragMode::SkewBottom => {
            let pivot = start_xform.pivot();
            let delta_x = (pos.x - catch.x) / pixel_size;
            let lb = start_xform.local_bounds;
            let h = lb.h;
            if h > 0.0 {
                let sign = if mode == TransformDragMode::SkewTop { -1.0 } else { 1.0 };
                let shear = sign * delta_x / h;
                xform.shear_x_around(shear, pivot);
            }
        }

        TransformDragMode::SkewLeft | TransformDragMode::SkewRight => {
            let pivot = start_xform.pivot();
            let delta_y = (pos.y - catch.y) / pixel_size;
            let lb = start_xform.local_bounds;
            let w = lb.w;
            if w > 0.0 {
                let sign = if mode == TransformDragMode::SkewLeft { -1.0 } else { 1.0 };
                let shear = sign * delta_y / w;
                xform.shear_y_around(shear, pivot);
            }
        }
    }
}

/// Apply a scale drag operation.
fn apply_scale_drag(
    xform: &mut yoyopix_core::Transformation,
    mode: TransformDragMode,
    catch: egui::Pos2,
    pos: egui::Pos2,
    start_xform: &yoyopix_core::Transformation,
    geom: &DisplayGeometry,
    shift_held: bool,
) {
    let lb = start_xform.local_bounds;

    // Determine which edges are being dragged
    let (drag_left, drag_right, drag_top, drag_bottom) = match mode {
        TransformDragMode::ScaleLeft       => (true, false, false, false),
        TransformDragMode::ScaleRight      => (false, true, false, false),
        TransformDragMode::ScaleTop        => (false, false, true, false),
        TransformDragMode::ScaleBottom     => (false, false, false, true),
        TransformDragMode::ScaleTopLeft    => (true, false, true, false),
        TransformDragMode::ScaleTopRight   => (false, true, true, false),
        TransformDragMode::ScaleBottomLeft => (true, false, false, true),
        TransformDragMode::ScaleBottomRight=> (false, true, false, true),
        _ => return,
    };

    // Convert mouse delta to canvas space
    let delta_x = (pos.x - catch.x) / geom.pixel_size;
    let delta_y = (pos.y - catch.y) / geom.pixel_size;

    // Project delta into the transform's local coordinate system direction
    // to handle rotation correctly
    let inv = start_xform.transform.inverse();
    let (ldx, ldy) = inv.transform_vector(delta_x, delta_y);

    // Compute new local bounds edges
    let mut new_left = lb.x;
    let mut new_right = lb.x + lb.w;
    let mut new_top = lb.y;
    let mut new_bottom = lb.y + lb.h;

    if drag_left   { new_left   += ldx; }
    if drag_right  { new_right  += ldx; }
    if drag_top    { new_top    += ldy; }
    if drag_bottom { new_bottom += ldy; }

    // Ensure minimum size of 1 pixel
    if new_right - new_left < 1.0 {
        if drag_left { new_left = new_right - 1.0; } else { new_right = new_left + 1.0; }
    }
    if new_bottom - new_top < 1.0 {
        if drag_top { new_top = new_bottom - 1.0; } else { new_bottom = new_top + 1.0; }
    }

    let new_w = new_right - new_left;
    let new_h = new_bottom - new_top;

    let mut sx = new_w / lb.w;
    let mut sy = new_h / lb.h;

    // Proportional scaling (Shift held)
    if shift_held && (drag_left || drag_right) && (drag_top || drag_bottom) {
        // Corner handle: pick the larger scale factor
        let max_s = sx.abs().max(sy.abs());
        sx = max_s * sx.signum();
        sy = max_s * sy.signum();
    }

    // Determine the pivot (opposite corner/edge in canvas space)
    let pivot_lx = if drag_left { lb.x + lb.w } else { lb.x };
    let pivot_ly = if drag_top  { lb.y + lb.h } else { lb.y };
    let pivot_canvas = start_xform.transform_point(PointF::new(pivot_lx, pivot_ly));

    xform.scale_around(sx, sy, pivot_canvas);
}

// ─────────────────────────────────────────────────────────────────────────────
// TransformCage: local-space hit testing (inspired by Graphite's BoundingBoxManager)
// ─────────────────────────────────────────────────────────────────────────────

/// Hit-testing and handle management for the transform bounding box.
/// All hit tests are performed in local (source image) space by inverse-
/// transforming the screen-space cursor through the combined affine chain.
struct TransformCage {
    /// Local-space bounds of the floating image.
    local_bounds: yoyopix_core::RectF,
    /// Inverse of combined local→screen transform: screen → local.
    screen_to_local: Affine2,
}

impl TransformCage {
    fn from_state(ts: &TransformState, geom: &DisplayGeometry) -> Self {
        let canvas_to_screen = Affine2::from_cols(
            [geom.pixel_size, 0.0],
            [0.0, geom.pixel_size],
            [geom.img_rect.min.x, geom.img_rect.min.y],
        );
        let local_to_screen = canvas_to_screen * ts.current_transform.transform;
        Self {
            local_bounds: ts.current_transform.local_bounds,
            screen_to_local: local_to_screen.inverse(),
        }
    }

    /// Convert a viewport-space pixel threshold into approximate local-space units.
    fn local_threshold(&self, screen_px: f32) -> (f32, f32) {
        // Transform a screen-space vector into local space to get threshold in local units
        let (dx, dy) = self.screen_to_local.transform_vector(screen_px, 0.0);
        let tx = (dx * dx + dy * dy).sqrt();
        let (dx2, dy2) = self.screen_to_local.transform_vector(0.0, screen_px);
        let ty = (dx2 * dx2 + dy2 * dy2).sqrt();
        (tx.max(0.5), ty.max(0.5))
    }

    /// Hit-test a screen-space position against transform handles.
    fn hit_test(&self, screen_pos: egui::Pos2) -> Option<TransformDragMode> {
        let (lx, ly) = self.screen_to_local.transform_point(screen_pos.x, screen_pos.y);
        let lb = self.local_bounds;

        let handle_screen = 8.0;
        let edge_screen = 6.0;

        let (htx, hty) = self.local_threshold(handle_screen);
        let (etx, ety) = self.local_threshold(edge_screen);

        let left = lb.x;
        let right = lb.x + lb.w;
        let top = lb.y;
        let bottom = lb.y + lb.h;
        let cx = lb.x + lb.w / 2.0;
        let cy = lb.y + lb.h / 2.0;

        // Helper: is point within threshold of a handle position
        let near = |px: f32, py: f32, hx: f32, hy: f32| -> bool {
            (px - hx).abs() < htx && (py - hy).abs() < hty
        };

        // -- 1. Corner handles (highest priority) --
        if near(lx, ly, left, top)     { return Some(TransformDragMode::ScaleTopLeft); }
        if near(lx, ly, right, top)    { return Some(TransformDragMode::ScaleTopRight); }
        if near(lx, ly, right, bottom) { return Some(TransformDragMode::ScaleBottomRight); }
        if near(lx, ly, left, bottom)  { return Some(TransformDragMode::ScaleBottomLeft); }

        // -- 2. Edge midpoint handles --
        if near(lx, ly, cx, top)    { return Some(TransformDragMode::ScaleTop); }
        if near(lx, ly, right, cy)  { return Some(TransformDragMode::ScaleRight); }
        if near(lx, ly, cx, bottom) { return Some(TransformDragMode::ScaleBottom); }
        if near(lx, ly, left, cy)   { return Some(TransformDragMode::ScaleLeft); }

        // -- 3. Rotate: anywhere outside the box --
        // If we're outside the local bounds rectangle, it's a rotate zone.
        // No distance limit — the canvas input gating already constrains the
        // interactive area, and Aseprite/Graphite both use unlimited rotate zones.
        let outside = lx < left - 0.5 || lx > right + 0.5
            || ly < top - 0.5 || ly > bottom + 0.5;
        if outside {
            return Some(TransformDragMode::Rotate);
        }

        // -- 4. Skew zones (on edge between handles, not near midpoint or corner) --
        let on_edge_h = |y_edge: f32| -> bool {
            (ly - y_edge).abs() < ety
                && lx > left + htx && lx < right - htx
                && (lx - cx).abs() > htx
        };
        let on_edge_v = |x_edge: f32| -> bool {
            (lx - x_edge).abs() < etx
                && ly > top + hty && ly < bottom - hty
                && (ly - cy).abs() > hty
        };

        if on_edge_h(top)    { return Some(TransformDragMode::SkewTop); }
        if on_edge_h(bottom) { return Some(TransformDragMode::SkewBottom); }
        if on_edge_v(left)   { return Some(TransformDragMode::SkewLeft); }
        if on_edge_v(right)  { return Some(TransformDragMode::SkewRight); }

        // -- 5. On any edge line → Move --
        let near_edge =
            ((ly - top).abs() < ety && lx >= left && lx <= right) ||
            ((ly - bottom).abs() < ety && lx >= left && lx <= right) ||
            ((lx - left).abs() < etx && ly >= top && ly <= bottom) ||
            ((lx - right).abs() < etx && ly >= top && ly <= bottom);
        if near_edge { return Some(TransformDragMode::Move); }

        // -- 6. Inside box → Move --
        if lx >= left && lx <= right && ly >= top && ly <= bottom {
            return Some(TransformDragMode::Move);
        }

        None
    }
}

/// Compute the 4 screen-space corners of the transform bounding box.
pub(super) fn transform_box_corners(
    ts: &TransformState,
    img_rect: egui::Rect,
    pixel_size: f32,
) -> [egui::Pos2; 4] {
    let corners = ts.current_transform.corners();
    corners.map(|c| egui::pos2(
        img_rect.min.x + c.x * pixel_size,
        img_rect.min.y + c.y * pixel_size,
    ))
}

/// Convert canvas coordinates to screen position.
fn canvas_to_screen_pos(cx: f32, cy: f32, geom: &DisplayGeometry) -> egui::Pos2 {
    egui::pos2(
        geom.img_rect.min.x + cx * geom.pixel_size,
        geom.img_rect.min.y + cy * geom.pixel_size,
    )
}

/// Pick a resize cursor that accounts for the transform's rotation.
fn rotation_aware_resize_cursor(rotation_deg: f32, base_angle_deg: f32) -> egui::CursorIcon {
    let angle = (base_angle_deg + rotation_deg).rem_euclid(360.0);
    if angle < 22.5 || angle >= 337.5 {
        egui::CursorIcon::ResizeHorizontal
    } else if angle < 67.5 {
        egui::CursorIcon::ResizeNeSw
    } else if angle < 112.5 {
        egui::CursorIcon::ResizeVertical
    } else if angle < 157.5 {
        egui::CursorIcon::ResizeNwSe
    } else if angle < 202.5 {
        egui::CursorIcon::ResizeHorizontal
    } else if angle < 247.5 {
        egui::CursorIcon::ResizeNeSw
    } else if angle < 292.5 {
        egui::CursorIcon::ResizeVertical
    } else {
        egui::CursorIcon::ResizeNwSe
    }
}

fn cursor_for_mode(mode: TransformDragMode, rot_deg: f32) -> egui::CursorIcon {
    match mode {
        TransformDragMode::Move => egui::CursorIcon::Move,
        TransformDragMode::ScaleTopLeft => rotation_aware_resize_cursor(rot_deg, -135.0),
        TransformDragMode::ScaleTopRight => rotation_aware_resize_cursor(rot_deg, -45.0),
        TransformDragMode::ScaleBottomRight => rotation_aware_resize_cursor(rot_deg, 45.0),
        TransformDragMode::ScaleBottomLeft => rotation_aware_resize_cursor(rot_deg, 135.0),
        TransformDragMode::ScaleTop => rotation_aware_resize_cursor(rot_deg, -90.0),
        TransformDragMode::ScaleBottom => rotation_aware_resize_cursor(rot_deg, 90.0),
        TransformDragMode::ScaleLeft => rotation_aware_resize_cursor(rot_deg, 180.0),
        TransformDragMode::ScaleRight => rotation_aware_resize_cursor(rot_deg, 0.0),
        TransformDragMode::Rotate => egui::CursorIcon::Alias,
        TransformDragMode::SkewTop | TransformDragMode::SkewBottom => {
            rotation_aware_resize_cursor(rot_deg, 0.0)
        }
        TransformDragMode::SkewLeft | TransformDragMode::SkewRight => {
            rotation_aware_resize_cursor(rot_deg, 90.0)
        }
    }
}

/// Rotate a point around a center by the given angle (radians).
/// Used by overlays for drawing rotated handles.
pub(super) fn rotate_point(p: egui::Pos2, center: egui::Pos2, angle_rad: f32) -> egui::Pos2 {
    let dx = p.x - center.x;
    let dy = p.y - center.y;
    let cos = angle_rad.cos();
    let sin = angle_rad.sin();
    egui::pos2(
        center.x + dx * cos - dy * sin,
        center.y + dx * sin + dy * cos,
    )
}

/// Compute the axis-aligned bounding box of 4 screen-space corner points.
pub(super) fn screen_aabb(corners: &[egui::Pos2; 4]) -> egui::Rect {
    let mut min_x = f32::MAX;
    let mut min_y = f32::MAX;
    let mut max_x = f32::MIN;
    let mut max_y = f32::MIN;
    for c in corners {
        min_x = min_x.min(c.x);
        min_y = min_y.min(c.y);
        max_x = max_x.max(c.x);
        max_y = max_y.max(c.y);
    }
    egui::Rect::from_min_max(egui::pos2(min_x, min_y), egui::pos2(max_x, max_y))
}
