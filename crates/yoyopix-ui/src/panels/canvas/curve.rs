use egui;
use yoyopix_core::{Point, Sprite, FrameIndex, LayerId};
use yoyopix_tools::{ToolLoop, InputEvent};
use super::{CanvasViewState, CurvePhase, get_active_image, get_cel_offset};

/// Handle Curve tool interaction (multi-phase Bézier FSM).
///
/// Phase 1: drag to set start+end (shows line preview)
/// Phase 2: move mouse to bend curve, click to set ctrl1
/// Phase 3: move mouse to bend curve, click to set ctrl2 (commits)
/// Cancel: Esc or right-click restores backup and resets.
pub(super) fn handle_curve_input(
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
    press_held: bool,
    press_released: bool,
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

    // Check for Esc cancel in any active phase
    let esc_pressed = ui.input(|i| i.key_pressed(egui::Key::Escape));
    let right_clicked = ui.input(|i| i.pointer.secondary_clicked());
    if (esc_pressed || right_clicked) && view.curve_phase != CurvePhase::Idle {
        // Cancel: restore backup via ToolLoop and reset
        with_target_image!(tilemap_scratch, sprite, active_layer_id, current_frame, |img| {
            if let Some(tl) = tool_loop.take() {
                tl.cancel(img);
            }
        });
        view.curve_phase = CurvePhase::Idle;
        *needs_recomposite = true;
        ui.ctx().request_repaint();
    }

    match view.curve_phase {
        CurvePhase::Idle => {
            // Wait for press to start dragging the line
            if press_started {
                if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                    let canvas_pos = view.screen_to_canvas(
                        pos, panel_rect, canvas_w, canvas_h,
                    );
                    let img_pos = Point::new(canvas_pos.x - cel_off.x, canvas_pos.y - cel_off.y);
                    view.curve_start = img_pos;
                    view.curve_end = img_pos;
                    view.curve_phase = CurvePhase::DraggingExtreme;

                    // Start the ToolLoop (creates backup)
                    with_target_image!(tilemap_scratch, sprite, active_layer_id, current_frame, |img| {
                        if let Some(tl) = tool_loop.as_mut() {
                            tl.process_event(InputEvent::Press(img_pos), img);
                        }
                    });
                    *needs_recomposite = true;
                }
            }
        }
        CurvePhase::DraggingExtreme => {
            // Update end point as user drags
            if press_held {
                if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                    let canvas_pos = view.screen_to_canvas(
                        pos, panel_rect, canvas_w, canvas_h,
                    );
                    let img_pos = Point::new(canvas_pos.x - cel_off.x, canvas_pos.y - cel_off.y);
                    view.curve_end = img_pos;

                    // Preview: straight line from start to end
                    with_target_image!(tilemap_scratch, sprite, active_layer_id, current_frame, |img| {
                        if let Some(tl) = tool_loop.as_mut() {
                            tl.process_event(
                                InputEvent::TwoPoints(view.curve_start, img_pos),
                                img,
                            );
                        }
                    });
                    *needs_recomposite = true;
                }
            }
            // On release, lock start+end and transition to SettingCtrl1
            if press_released {
                if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                    let canvas_pos = view.screen_to_canvas(
                        pos, panel_rect, canvas_w, canvas_h,
                    );
                    let img_pos = Point::new(canvas_pos.x - cel_off.x, canvas_pos.y - cel_off.y);
                    view.curve_end = img_pos;
                }
                // Do NOT send Release to ToolLoop — keep it active with backup alive
                view.curve_phase = CurvePhase::SettingCtrl1;
                ui.ctx().request_repaint();
            }
        }
        CurvePhase::SettingCtrl1 => {
            // Mouse is free-moving; bend the curve toward cursor
            if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                let canvas_pos = view.screen_to_canvas(
                    pos, panel_rect, canvas_w, canvas_h,
                );
                let img_pos = Point::new(canvas_pos.x - cel_off.x, canvas_pos.y - cel_off.y);

                // Preview: quadratic-like (both CPs at cursor)
                with_target_image!(tilemap_scratch, sprite, active_layer_id, current_frame, |img| {
                    if let Some(tl) = tool_loop.as_mut() {
                        tl.process_event(
                            InputEvent::FourPoints(
                                view.curve_start, img_pos, img_pos, view.curve_end,
                            ),
                            img,
                        );
                    }
                });
                *needs_recomposite = true;
                ui.ctx().request_repaint();

                // Click to lock ctrl1
                let double_clicked = ui.input(|i|
                    i.pointer.button_double_clicked(egui::PointerButton::Primary)
                );
                if press_started {
                    view.curve_ctrl1 = img_pos;
                    if double_clicked {
                        // Double-click shortcut: set both CPs to same point, finalize
                        with_target_image!(tilemap_scratch, sprite, active_layer_id, current_frame, |img| {
                            if let Some(tl) = tool_loop.as_mut() {
                                tl.process_event(
                                    InputEvent::FourPointsRelease(
                                        view.curve_start, img_pos, img_pos, view.curve_end,
                                    ),
                                    img,
                                );
                            }
                        });
                        view.curve_phase = CurvePhase::Idle;
                        *needs_recomposite = true;
                        *stroke_finished = true;
                    } else {
                        view.curve_phase = CurvePhase::SettingCtrl2;
                    }
                }
            }
        }
        CurvePhase::SettingCtrl2 => {
            // Mouse is free-moving; ctrl1 is locked, cursor adjusts ctrl2
            if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                let canvas_pos = view.screen_to_canvas(
                    pos, panel_rect, canvas_w, canvas_h,
                );
                let img_pos = Point::new(canvas_pos.x - cel_off.x, canvas_pos.y - cel_off.y);

                // Preview: full cubic bezier
                with_target_image!(tilemap_scratch, sprite, active_layer_id, current_frame, |img| {
                    if let Some(tl) = tool_loop.as_mut() {
                        tl.process_event(
                            InputEvent::FourPoints(
                                view.curve_start, view.curve_ctrl1, img_pos, view.curve_end,
                            ),
                            img,
                        );
                    }
                });
                *needs_recomposite = true;
                ui.ctx().request_repaint();

                // Click to lock ctrl2 and finalize
                if press_started {
                    with_target_image!(tilemap_scratch, sprite, active_layer_id, current_frame, |img| {
                        if let Some(tl) = tool_loop.as_mut() {
                            tl.process_event(
                                InputEvent::FourPointsRelease(
                                    view.curve_start, view.curve_ctrl1, img_pos, view.curve_end,
                                ),
                                img,
                            );
                        }
                    });
                    view.curve_phase = CurvePhase::Idle;
                    *needs_recomposite = true;
                    *stroke_finished = true;
                }
            }
        }
    }
}

/// Cancel an in-progress curve (called when user switches away from Curve tool).
pub(super) fn cancel_curve(
    sprite: &Sprite,
    view: &mut CanvasViewState,
    active_layer_id: Option<LayerId>,
    current_frame: FrameIndex,
    tool_loop: &mut Option<ToolLoop>,
    needs_recomposite: &mut bool,
    tilemap_scratch: &mut Option<yoyopix_core::Image>,
) {
    if view.curve_phase == CurvePhase::Idle {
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
    view.curve_phase = CurvePhase::Idle;
    *needs_recomposite = true;
}
