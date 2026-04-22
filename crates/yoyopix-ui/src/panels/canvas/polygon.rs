use egui;
use yoyopix_core::{Point, Sprite, FrameIndex, LayerId};
use yoyopix_tools::{ToolLoop, InputEvent};
use super::{CanvasViewState, PolygonPhase, get_active_image, get_cel_offset};

/// Handle Polygon tool interaction (multi-click vertex placement FSM).
///
/// Click to place vertices, double-click or click near origin to close.
/// Enter key finalizes if 3+ vertices. Esc/right-click cancels.
pub(super) fn handle_polygon_input(
    ui: &mut egui::Ui,
    sprite: &Sprite,
    view: &mut CanvasViewState,
    panel_rect: egui::Rect,
    active_layer_id: Option<LayerId>,
    current_frame: FrameIndex,
    tool_loop: &mut Option<ToolLoop>,
    needs_recomposite: &mut bool,
    stroke_finished: &mut bool,
    tilemap_scratch: &mut Option<yoyopix_core::Image>,
    press_started: bool,
) {
    let canvas_w = sprite.width();
    let canvas_h = sprite.height();
    let use_scratch = tilemap_scratch.is_some();
    let cel_off = if use_scratch { Point::new(0, 0) } else { get_cel_offset(sprite, active_layer_id, current_frame) };

    macro_rules! with_target_image {
        ($scratch:expr, $sprite:expr, $layer_id:expr, $frame:expr, |$img:ident| $body:block) => {
            if let Some(scratch_img) = $scratch.as_mut() {
                let $img: &mut yoyopix_core::Image = scratch_img;
                $body
            } else if let Some(img_ref) = get_active_image($sprite, $layer_id, $frame) {
                let mut guard = img_ref.write().unwrap();
                let $img: &mut yoyopix_core::Image = &mut guard;
                $body
            }
        };
    }

    let esc_pressed = ui.input(|i| i.key_pressed(egui::Key::Escape));
    let enter_pressed = ui.input(|i| i.key_pressed(egui::Key::Enter));
    let right_clicked = ui.input(|i| i.pointer.secondary_clicked());

    // Cancel polygon in progress
    if (esc_pressed || right_clicked) && view.polygon_phase != PolygonPhase::Idle {
        with_target_image!(tilemap_scratch, sprite, active_layer_id, current_frame, |img| {
            if let Some(tl) = tool_loop.take() {
                tl.cancel(img);
            }
        });
        view.polygon_phase = PolygonPhase::Idle;
        view.polygon_vertices.clear();
        *needs_recomposite = true;
        ui.ctx().request_repaint();
    }

    match view.polygon_phase.clone() {
        PolygonPhase::Idle => {
            if press_started {
                if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                    let canvas_pos = view.screen_to_canvas(pos, panel_rect, canvas_w, canvas_h);
                    let img_pos = Point::new(canvas_pos.x - cel_off.x, canvas_pos.y - cel_off.y);

                    view.polygon_vertices.clear();
                    view.polygon_vertices.push(img_pos);
                    view.polygon_phase = PolygonPhase::Drawing;

                    // Start ToolLoop (creates backup)
                    with_target_image!(tilemap_scratch, sprite, active_layer_id, current_frame, |img| {
                        if let Some(tl) = tool_loop.as_mut() {
                            tl.process_event(InputEvent::Press(img_pos), img);
                        }
                    });
                    *needs_recomposite = true;
                }
            }
        }
        PolygonPhase::Drawing => {
            if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                let canvas_pos = view.screen_to_canvas(pos, panel_rect, canvas_w, canvas_h);
                let img_pos = Point::new(canvas_pos.x - cel_off.x, canvas_pos.y - cel_off.y);

                // Build preview: all placed vertices + cursor
                let mut preview = view.polygon_vertices.clone();
                preview.push(img_pos);

                with_target_image!(tilemap_scratch, sprite, active_layer_id, current_frame, |img| {
                    if let Some(tl) = tool_loop.as_mut() {
                        tl.process_event(InputEvent::MultiPoints(preview), img);
                    }
                });
                *needs_recomposite = true;
                ui.ctx().request_repaint();

                // Check close condition: click near first vertex (within 3px)
                let close_snap_dist = 3;
                let near_origin = if view.polygon_vertices.len() >= 3 {
                    let origin = view.polygon_vertices[0];
                    (img_pos.x - origin.x).abs() <= close_snap_dist &&
                    (img_pos.y - origin.y).abs() <= close_snap_dist
                } else {
                    false
                };

                let double_clicked = ui.input(|i|
                    i.pointer.button_double_clicked(egui::PointerButton::Primary)
                );

                if press_started {
                    if near_origin || double_clicked {
                        // Finalize: close polygon and commit
                        let final_verts = view.polygon_vertices.clone();
                        with_target_image!(tilemap_scratch, sprite, active_layer_id, current_frame, |img| {
                            if let Some(tl) = tool_loop.as_mut() {
                                tl.process_event(InputEvent::MultiPointsRelease(final_verts), img);
                            }
                        });
                        view.polygon_phase = PolygonPhase::Idle;
                        view.polygon_vertices.clear();
                        *needs_recomposite = true;
                        *stroke_finished = true;
                    } else {
                        // Add vertex
                        view.polygon_vertices.push(img_pos);
                    }
                }

                // Enter key finalizes if we have 3+ vertices
                if enter_pressed && view.polygon_vertices.len() >= 3 {
                    let final_verts = view.polygon_vertices.clone();
                    with_target_image!(tilemap_scratch, sprite, active_layer_id, current_frame, |img| {
                        if let Some(tl) = tool_loop.as_mut() {
                            tl.process_event(InputEvent::MultiPointsRelease(final_verts), img);
                        }
                    });
                    view.polygon_phase = PolygonPhase::Idle;
                    view.polygon_vertices.clear();
                    *needs_recomposite = true;
                    *stroke_finished = true;
                }
            }
        }
    }
}

/// Cancel an in-progress polygon (called when user switches away from Polygon tool).
pub(super) fn cancel_polygon(
    sprite: &Sprite,
    view: &mut CanvasViewState,
    active_layer_id: Option<LayerId>,
    current_frame: FrameIndex,
    tool_loop: &mut Option<ToolLoop>,
    needs_recomposite: &mut bool,
    tilemap_scratch: &mut Option<yoyopix_core::Image>,
) {
    if view.polygon_phase == PolygonPhase::Idle {
        return;
    }
    if let Some(scratch_img) = tilemap_scratch.as_mut() {
        if let Some(tl) = tool_loop.take() {
            tl.cancel(scratch_img);
        }
    } else if let Some(img_ref) = get_active_image(sprite, active_layer_id, current_frame) {
        let mut guard = img_ref.write().unwrap();
        if let Some(tl) = tool_loop.take() {
            tl.cancel(&mut guard);
        }
    }
    view.polygon_phase = PolygonPhase::Idle;
    view.polygon_vertices.clear();
    *needs_recomposite = true;
}
