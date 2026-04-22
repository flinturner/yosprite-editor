use egui;
use yoyopix_core::{Point, Rgba, Sprite, FrameIndex, LayerId};
use yoyopix_tools::{ToolLoop, InputEvent};
use crate::document::{CropState, CropDragKind};
use crate::panels::toolbar::{ActiveTool, SymmetryMode, SelectionMode, GradientShape, DitherPattern};
use super::{
    CanvasViewState, CanvasAction,
    curve, polygon, lasso,
    get_symmetry_points, get_active_image, get_cel_offset,
    constrain_to_square, center_expand_corners,
    tool_uses_shift_constrain, tool_uses_center_expand,
};

pub(super) fn handle_primary_tool_input(
    ui: &mut egui::Ui,
    sprite: &Sprite,
    view: &mut CanvasViewState,
    response: &egui::Response,
    panel_rect: egui::Rect,
    active_tool: ActiveTool,
    active_layer_id: Option<LayerId>,
    current_frame: FrameIndex,
    symmetry: SymmetryMode,
    tool_loop: &mut Option<ToolLoop>,
    tool_loops_mirror: &mut Vec<ToolLoop>,
    needs_recomposite: &mut bool,
    stroke_finished: &mut bool,
    selection_mode: &mut SelectionMode,
    alt_eyedropper: bool,
    tilemap_scratch: &mut Option<yoyopix_core::Image>,
    fg_color: Rgba,
    bg_color: Rgba,
    gradient_shape: GradientShape,
    dither_pattern: DitherPattern,
    crop_state: &mut Option<CropState>,
    brush_size: u32,
    fill_tolerance: u8,
    fill_contiguous: bool,
    fill_four_connected: bool,
    pre_stroke_snapshot: &mut Option<Vec<u8>>,
) -> Option<CanvasAction> {
    let mut canvas_action: Option<CanvasAction> = None;

    // ── Manual primary-button state tracking ──
    // This bypasses egui's drag-threshold delay so the first pixel
    // is captured on the exact frame the button goes down, matching
    // the pattern already used by the secondary (right-click) handler.
    let primary_down = ui.input(|i| i.pointer.primary_down());
    let prev_primary_id = egui::Id::new("canvas_prev_primary");
    let tracking_id = egui::Id::new("canvas_primary_tracking");
    let was_primary_down: bool =
        ui.memory_mut(|m| *m.data.get_temp_mut_or_default::<bool>(prev_primary_id));
    let was_tracking: bool =
        ui.memory_mut(|m| *m.data.get_temp_mut_or_default::<bool>(tracking_id));

    let press_started = primary_down && !was_primary_down && response.hovered();
    let press_held = primary_down && was_tracking;
    let press_released = !primary_down && was_tracking;

    // Alt-hold eyedropper override: intercept mouse-down and drag regardless of active tool.
    // Must be checked AFTER press_started/press_held are computed so we catch the
    // exact frame the button goes down (before drawing tools can act).
    if alt_eyedropper && (press_started || press_held) {
        if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
            let canvas_pos = view.screen_to_canvas(
                pos, panel_rect, sprite.width(), sprite.height(),
            );
            // Update tracking state so the state machine stays consistent
            let now_tracking = true;
            ui.memory_mut(|m| m.data.insert_temp(prev_primary_id, primary_down));
            ui.memory_mut(|m| m.data.insert_temp(tracking_id, now_tracking));
            return Some(CanvasAction::Eyedropper(canvas_pos.x, canvas_pos.y));
        }
    }

    // Alt+Click for Clone Stamp: set clone source instead of painting.
    // We intentionally do NOT start tracking — this is a source pick, not a paint stroke.
    // Setting tracking=false prevents the paint handler from receiving stray Move/Release
    // events if the user releases Alt before releasing the mouse button.
    // We also take (invalidate) the current tool_loop to prevent any stale ink from
    // accidentally processing events — a fresh one will be created next frame.
    //
    // We use a persistent flag (clone_alt_consumed) to also block egui's response.clicked()
    // fallback, which fires on button release independently of our manual tracking.
    let clone_alt_consumed_id = egui::Id::new("clone_alt_consumed");
    let was_clone_alt_consumed: bool =
        ui.memory_mut(|m| *m.data.get_temp_mut_or_default::<bool>(clone_alt_consumed_id));
    if active_tool == ActiveTool::CloneStamp && ui.input(|i| i.modifiers.alt) {
        // Consume ALL button states while Alt is held (started, held, released)
        if press_started || press_held || press_released {
            // Set flag so the clicked() fallback also knows to skip
            ui.memory_mut(|m| m.data.insert_temp(clone_alt_consumed_id, true));
            // Invalidate current tool_loop — prevents any stale ink from leaking pixels
            if let Some(tl) = tool_loop.take() {
                // If there were uncommitted changes, restore the backup image
                // so Alt+Click never leaves behind partial paint artifacts
                if tl.is_active() {
                    if let Some(scratch_img) = tilemap_scratch.as_mut() {
                        tl.restore_backup(scratch_img);
                    } else if let Some(img_ref) = super::get_active_image(
                        sprite, active_layer_id, current_frame,
                    ) {
                        let mut guard = img_ref.write().unwrap();
                        tl.restore_backup(&mut guard);
                    }
                    *needs_recomposite = true;
                }
            }
            // Also clear mirror loops
            tool_loops_mirror.clear();

            ui.memory_mut(|m| m.data.insert_temp(prev_primary_id, primary_down));
            // Don't track — consume the click without starting a paint stroke
            ui.memory_mut(|m| m.data.insert_temp::<bool>(tracking_id, false));
            if press_started {
                if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                    let canvas_pos = view.screen_to_canvas(
                        pos, panel_rect, sprite.width(), sprite.height(),
                    );
                    // Convert to image-local coordinates (subtract cel offset) so the
                    // source position is in the same coordinate space as paint positions.
                    let use_scratch = tilemap_scratch.is_some();
                    let cel_off = if use_scratch {
                        Point::new(0, 0)
                    } else {
                        super::get_cel_offset(sprite, active_layer_id, current_frame)
                    };
                    let img_pos = Point::new(canvas_pos.x - cel_off.x, canvas_pos.y - cel_off.y);
                    view.clone_stamp_first_click = None;
                    return Some(CanvasAction::SetCloneSource(img_pos.x, img_pos.y));
                }
            }
            return None; // Consume held/released frames silently
        }
    }

    // Cancel in-progress curve if the user switched away from the Curve tool
    if active_tool != ActiveTool::Curve {
        curve::cancel_curve(sprite, view, active_layer_id, current_frame, tool_loop, needs_recomposite, tilemap_scratch);
    }

    // Cancel in-progress polygon if the user switched away from the Polygon tool
    if active_tool != ActiveTool::Polygon {
        polygon::cancel_polygon(sprite, view, active_layer_id, current_frame, tool_loop, needs_recomposite, tilemap_scratch);
    }

    // Cancel in-progress lasso if the user switched away from lasso tools
    if !matches!(active_tool, ActiveTool::Lasso | ActiveTool::PolygonalLasso | ActiveTool::MagneticLasso) {
        lasso::cancel_lasso(view);
    }

    // ── Reference layer gate ──
    // Live-capture reference layers are non-drawable overlays. When one is
    // active, only Eyedropper (sample the reference) and Move (drag it
    // around) do anything; everything else no-ops.
    let active_is_reference = active_layer_id
        .and_then(|lid| sprite.get_layer(lid))
        .map_or(false, |layer| layer.is_reference());
    if active_is_reference
        && !matches!(active_tool, ActiveTool::Eyedropper | ActiveTool::Move)
    {
        // Keep tracking state consistent so the next real layer doesn't see
        // a phantom "still held" transition.
        ui.memory_mut(|m| m.data.insert_temp(prev_primary_id, primary_down));
        ui.memory_mut(|m| m.data.insert_temp::<bool>(tracking_id, false));
        return None;
    }

    match active_tool {
        ActiveTool::Move => {
            let layer_movable = active_layer_id
                .and_then(|lid| sprite.get_layer(lid))
                .map_or(false, |layer| layer.common().editable && layer.is_visible());

            let is_text_layer = active_layer_id
                .and_then(|lid| sprite.get_layer(lid))
                .map_or(false, |layer| matches!(layer, yoyopix_core::Layer::Text(_)));
            let is_reference_layer = active_layer_id
                .and_then(|lid| sprite.get_layer(lid))
                .map_or(false, |layer| layer.is_reference());

            // Get text layer bounds for rotation handle hit-testing
            let text_layer_info: Option<(f32, f32, f32, f32, f32)> = active_layer_id
                .and_then(|lid| sprite.get_layer(lid))
                .and_then(|layer| {
                    if let yoyopix_core::Layer::Text(tl) = layer {
                        tl.cached_image.as_ref().map(|img| {
                            (tl.position_x as f32, tl.position_y as f32,
                             img.width() as f32, img.height() as f32,
                             tl.rotation_deg)
                        })
                    } else { None }
                });

            // Check if click is on a rotation handle (circle outside corners)
            let rotation_handle_hit = if is_text_layer && press_started {
                if let (Some(pos), Some((tx, ty, tw, th, _rot))) = (ui.input(|i| i.pointer.latest_pos()), text_layer_info) {
                    let canvas_pos = view.screen_to_canvas(pos, panel_rect, sprite.width(), sprite.height());
                    let cx = canvas_pos.x as f32;
                    let cy = canvas_pos.y as f32;
                    let handle_offset = 12.0; // pixels outside the corner
                    let handle_radius = 8.0;
                    let corners = [
                        (tx - handle_offset, ty - handle_offset),
                        (tx + tw + handle_offset, ty - handle_offset),
                        (tx + tw + handle_offset, ty + th + handle_offset),
                        (tx - handle_offset, ty + th + handle_offset),
                    ];
                    corners.iter().any(|&(hx, hy)| {
                        let dx = cx - hx;
                        let dy = cy - hy;
                        dx * dx + dy * dy <= handle_radius * handle_radius
                    })
                } else { false }
            } else { false };

            if layer_movable && press_started {
                if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                    let canvas_pos = view.screen_to_canvas(
                        pos, panel_rect, sprite.width(), sprite.height(),
                    );
                    if rotation_handle_hit {
                        // Start rotation drag
                        if let Some((tx, ty, tw, th, rot)) = text_layer_info {
                            let center_x = tx + tw / 2.0;
                            let center_y = ty + th / 2.0;
                            let start_angle = (canvas_pos.y as f32 - center_y).atan2(canvas_pos.x as f32 - center_x);
                            view.text_rotate_drag = Some((start_angle, rot));
                        }
                    } else {
                        view.move_start = Some(canvas_pos);
                    }
                }
            }

            // Handle rotation drag
            if press_held && view.text_rotate_drag.is_some() {
                if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                    let canvas_pos = view.screen_to_canvas(pos, panel_rect, sprite.width(), sprite.height());
                    if let (Some((start_angle, orig_rot)), Some((tx, ty, tw, th, _))) = (view.text_rotate_drag, text_layer_info) {
                        let center_x = tx + tw / 2.0;
                        let center_y = ty + th / 2.0;
                        let current_angle = (canvas_pos.y as f32 - center_y).atan2(canvas_pos.x as f32 - center_x);
                        let delta_angle = (current_angle - start_angle).to_degrees();
                        let mut new_rot = orig_rot + delta_angle;
                        // Shift constraint: snap to 15-degree increments
                        if ui.input(|i| i.modifiers.shift) {
                            new_rot = (new_rot / 15.0).round() * 15.0;
                        }
                        view.text_rotate_preview = Some(new_rot);
                        *needs_recomposite = true;
                    }
                }
            } else if press_held {
                if let Some(start) = view.move_start {
                    if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                        let current = view.screen_to_canvas(
                            pos, panel_rect, sprite.width(), sprite.height(),
                        );
                        let dx = current.x - start.x;
                        let dy = current.y - start.y;
                        view.move_preview_offset = Some((dx, dy));
                        *needs_recomposite = true;
                    }
                }
            }

            if press_released {
                // Track whether a move action was produced this release — the
                // corresponding handler clears `move_preview_offset` once it
                // applies the commit. If we cleared it here unconditionally,
                // the release-frame render would use `offset=None` + old
                // pos/pixels for one frame — a visible single-frame flash at
                // the source position.
                let mut move_action_produced = false;
                if let Some((_start_angle, _orig_rot)) = view.text_rotate_drag.take() {
                    // Commit rotation
                    if let Some(new_rot) = view.text_rotate_preview.take() {
                        canvas_action = Some(CanvasAction::RotateTextLayer(new_rot));
                    }
                } else if let Some(start) = view.move_start.take() {
                    if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                        let end = view.screen_to_canvas(
                            pos, panel_rect, sprite.width(), sprite.height(),
                        );
                        let dx = end.x - start.x;
                        let dy = end.y - start.y;
                        if dx != 0 || dy != 0 {
                            if is_text_layer {
                                canvas_action = Some(CanvasAction::MoveTextLayer(dx, dy));
                            } else if is_reference_layer {
                                canvas_action = Some(CanvasAction::MoveReferenceLayer(dx, dy));
                            } else {
                                canvas_action = Some(CanvasAction::MoveContent(dx, dy));
                            }
                            move_action_produced = true;
                        }
                    }
                }
                if !move_action_produced {
                    view.move_preview_offset = None;
                }
                view.text_rotate_preview = None;
            }
        }
        ActiveTool::FloodFill => {
            if response.clicked() {
                if let Some(pos) = response.interact_pointer_pos() {
                    let canvas_pos = view.screen_to_canvas(
                        pos, panel_rect, sprite.width(), sprite.height(),
                    );
                    canvas_action = Some(CanvasAction::FloodFill(canvas_pos.x, canvas_pos.y));
                }
            }
        }
        ActiveTool::Eyedropper => {
            if response.clicked() {
                if let Some(pos) = response.interact_pointer_pos() {
                    let canvas_pos = view.screen_to_canvas(
                        pos, panel_rect, sprite.width(), sprite.height(),
                    );
                    canvas_action = Some(CanvasAction::Eyedropper(canvas_pos.x, canvas_pos.y));
                }
            }
        }
        ActiveTool::Gradient => {
            if press_started {
                if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                    let canvas_pos = view.screen_to_canvas(
                        pos, panel_rect, sprite.width(), sprite.height(),
                    );
                    view.gradient_start = Some(canvas_pos);
                    // Backup image data for live preview
                    if let Some(img_ref) = get_active_image(sprite, active_layer_id, current_frame) {
                        let guard = img_ref.read().unwrap();
                        let w = guard.width();
                        let h = guard.height();
                        view.gradient_backup = Some(guard.data().to_vec());

                        // Build color mask when tolerance > 0 so the preview
                        // matches what do_gradient will actually paint.
                        if fill_tolerance > 0 {
                            let data = guard.data();
                            let get_px = |px: u32, py: u32| -> [u8; 4] {
                                let off = ((py as usize) * (w as usize) + (px as usize)) * 4;
                                [data[off], data[off + 1], data[off + 2], data[off + 3]]
                            };
                            let matching = if fill_contiguous {
                                yoyopix_algo::magic_wand_select(
                                    canvas_pos.x, canvas_pos.y, w, h,
                                    fill_tolerance, fill_four_connected, None, get_px,
                                )
                            } else {
                                yoyopix_algo::select_all_matching(
                                    canvas_pos.x, canvas_pos.y, w, h,
                                    fill_tolerance, get_px,
                                )
                            };
                            let mut mask = vec![false; (w as usize) * (h as usize)];
                            for (mx, my) in matching {
                                if mx >= 0 && my >= 0 && mx < w as i32 && my < h as i32 {
                                    mask[(my as usize) * (w as usize) + (mx as usize)] = true;
                                }
                            }
                            view.gradient_mask = Some(mask);
                        } else {
                            view.gradient_mask = None;
                        }
                    }
                }
            }

            // Live preview: restore backup then paint gradient at current mouse pos
            if press_held {
                if let Some(start) = view.gradient_start {
                    if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                        let end = view.screen_to_canvas(
                            pos, panel_rect, sprite.width(), sprite.height(),
                        );
                        if let Some(ref backup) = view.gradient_backup {
                            if let Some(img_ref) = get_active_image(sprite, active_layer_id, current_frame) {
                                let mut img = img_ref.write().unwrap();
                                // Restore original pixels
                                img.data_mut().copy_from_slice(backup);
                                // Compute and paint gradient preview
                                let w = img.width();
                                let h = img.height();
                                let c1 = fg_color.to_array();
                                let c2 = bg_color.to_array();
                                let pixels = match gradient_shape {
                                    GradientShape::Linear => yoyopix_algo::linear_gradient_fill(
                                        start.x, start.y, end.x, end.y, 0, 0, w, h, c1, c2, dither_pattern,
                                    ),
                                    GradientShape::Radial => yoyopix_algo::radial_gradient_fill(
                                        start.x, start.y, end.x, end.y, 0, 0, w, h, c1, c2, dither_pattern,
                                    ),
                                };
                                for (gx, gy, rgba) in pixels {
                                    if gx >= 0 && gy >= 0 && gx < w as i32 && gy < h as i32 {
                                        let ux = gx as u32;
                                        let uy = gy as u32;
                                        // Respect color mask so preview matches final apply
                                        if let Some(ref mask) = view.gradient_mask {
                                            if !mask[(uy as usize) * (w as usize) + (ux as usize)] {
                                                continue;
                                            }
                                        }
                                        img.set_pixel_rgba(ux, uy, Rgba::new(rgba[0], rgba[1], rgba[2], rgba[3]));
                                    }
                                }
                                *needs_recomposite = true;
                            }
                        }
                    }
                }
            }

            if press_released {
                // Restore backup (undo preview), then emit action for proper undo-tracked apply.
                // Don't set needs_recomposite here — the stale cached texture (showing the
                // last preview frame) is visually identical, and do_gradient will trigger
                // its own recomposite. This avoids a one-frame flash of the pre-gradient
                // image between the preview and the final apply.
                if let Some(backup) = view.gradient_backup.take() {
                    if let Some(img_ref) = get_active_image(sprite, active_layer_id, current_frame) {
                        let mut img = img_ref.write().unwrap();
                        img.data_mut().copy_from_slice(&backup);
                    }
                }
                view.gradient_mask = None;
                if let Some(start) = view.gradient_start.take() {
                    if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                        let end = view.screen_to_canvas(
                            pos, panel_rect, sprite.width(), sprite.height(),
                        );
                        canvas_action = Some(CanvasAction::Gradient(start.x, start.y, end.x, end.y));
                    }
                }
            }

            // Fallback: press+release in a single frame (sub-frame click)
            if response.clicked() && !press_started && !was_tracking {
                if let Some(pos) = response.interact_pointer_pos() {
                    let canvas_pos = view.screen_to_canvas(
                        pos, panel_rect, sprite.width(), sprite.height(),
                    );
                    canvas_action = Some(CanvasAction::Gradient(canvas_pos.x, canvas_pos.y, canvas_pos.x, canvas_pos.y));
                }
            }
        }
        ActiveTool::RectSelect | ActiveTool::EllipseSelect => {
            if press_started {
                // Lock selection mode from modifier keys at press-start (transient, not sticky)
                let (shift_held, ctrl_held) = ui.input(|i|
                    (i.modifiers.shift, i.modifiers.ctrl)
                );
                let mode = if ctrl_held && shift_held {
                    SelectionMode::Intersect
                } else if shift_held {
                    SelectionMode::Add
                } else {
                    *selection_mode
                };
                view.selection_mode_override = Some(mode);

                if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                    let canvas_pos = view.screen_to_canvas(
                        pos, panel_rect, sprite.width(), sprite.height(),
                    );
                    view.selection_start = Some(canvas_pos);
                }
            }

            if press_released {
                let locked_mode = view.selection_mode_override.unwrap_or(*selection_mode);
                // Shape constraints only apply in Replace mode (modifiers not used for mode)
                let use_constraints = locked_mode == SelectionMode::Replace;
                let (shift_held, ctrl_held) = if use_constraints {
                    ui.input(|i| (i.modifiers.shift, i.modifiers.ctrl))
                } else {
                    (false, false)
                };

                if let Some(start) = view.selection_start.take() {
                    if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                        let raw_end = view.screen_to_canvas(
                            pos, panel_rect, sprite.width(), sprite.height(),
                        );
                        let (p0, p1) = if ctrl_held {
                            let cur = if shift_held { constrain_to_square(start, raw_end) } else { raw_end };
                            center_expand_corners(start, cur)
                        } else {
                            let end = if shift_held { constrain_to_square(start, raw_end) } else { raw_end };
                            (start, end)
                        };
                        if active_tool == ActiveTool::RectSelect {
                            canvas_action = Some(CanvasAction::RectSelect(p0.x, p0.y, p1.x, p1.y, locked_mode));
                        } else {
                            canvas_action = Some(CanvasAction::EllipseSelect(p0.x, p0.y, p1.x, p1.y, locked_mode));
                        }
                    }
                }
                view.selection_mode_override = None;
            }

            // Fallback: press+release in a single frame (sub-frame click)
            if response.clicked() && !press_started && !was_tracking {
                let (shift_held, ctrl_held) = ui.input(|i|
                    (i.modifiers.shift, i.modifiers.ctrl)
                );
                let mode = if ctrl_held && shift_held {
                    SelectionMode::Intersect
                } else if shift_held {
                    SelectionMode::Add
                } else {
                    *selection_mode
                };

                if let Some(pos) = response.interact_pointer_pos() {
                    let canvas_pos = view.screen_to_canvas(
                        pos, panel_rect, sprite.width(), sprite.height(),
                    );
                    if active_tool == ActiveTool::RectSelect {
                        canvas_action = Some(CanvasAction::RectSelect(canvas_pos.x, canvas_pos.y, canvas_pos.x, canvas_pos.y, mode));
                    } else {
                        canvas_action = Some(CanvasAction::EllipseSelect(canvas_pos.x, canvas_pos.y, canvas_pos.x, canvas_pos.y, mode));
                    }
                }
            }
        }
        ActiveTool::Lasso => {
            canvas_action = lasso::handle_freehand_lasso_input(
                ui, view, panel_rect, sprite.width(), sprite.height(),
                selection_mode, press_started, press_held, press_released,
            );
        }
        ActiveTool::PolygonalLasso => {
            canvas_action = lasso::handle_polygonal_lasso_input(
                ui, view, panel_rect, sprite.width(), sprite.height(),
                selection_mode, press_started,
            );
        }
        ActiveTool::MagneticLasso => {
            let radius = view.magnetic_search_radius;
            let freq = view.magnetic_frequency;
            canvas_action = lasso::handle_magnetic_lasso_input(
                ui, view, panel_rect, sprite,
                active_layer_id, current_frame,
                selection_mode, press_started,
                radius, freq,
            );
        }
        ActiveTool::MagicWand => {
            if response.clicked() {
                let (shift_held, ctrl_held) = ui.input(|i|
                    (i.modifiers.shift, i.modifiers.ctrl)
                );
                let mode = if ctrl_held && shift_held {
                    SelectionMode::Intersect
                } else if shift_held {
                    SelectionMode::Add
                } else {
                    *selection_mode
                };

                if let Some(pos) = response.interact_pointer_pos() {
                    let canvas_pos = view.screen_to_canvas(
                        pos, panel_rect, sprite.width(), sprite.height(),
                    );
                    canvas_action = Some(CanvasAction::MagicWand(canvas_pos.x, canvas_pos.y, mode));
                }
            }
        }
        ActiveTool::Text => {
            if response.drag_started() {
                if let Some(pos) = response.interact_pointer_pos() {
                    let canvas_pos = view.screen_to_canvas(
                        pos, panel_rect, sprite.width(), sprite.height(),
                    );
                    canvas_action = Some(CanvasAction::TextDragStart(canvas_pos.x, canvas_pos.y));
                }
            } else if response.dragged() {
                if let Some(pos) = response.interact_pointer_pos() {
                    let canvas_pos = view.screen_to_canvas(
                        pos, panel_rect, sprite.width(), sprite.height(),
                    );
                    canvas_action = Some(CanvasAction::TextDrag(canvas_pos.x, canvas_pos.y));
                }
            } else if response.drag_stopped() {
                canvas_action = Some(CanvasAction::TextDragStop);
            } else if response.clicked() {
                if let Some(pos) = response.interact_pointer_pos() {
                    let canvas_pos = view.screen_to_canvas(
                        pos, panel_rect, sprite.width(), sprite.height(),
                    );
                    canvas_action = Some(CanvasAction::TextClick(canvas_pos.x, canvas_pos.y));
                }
            }
        }
        ActiveTool::Crop => {
            handle_crop_input(
                ui, sprite, view, response, panel_rect,
                crop_state, press_started, press_held, press_released,
            );
        }
        ActiveTool::Curve => {
            curve::handle_curve_input(
                ui, sprite, view, panel_rect, active_layer_id, current_frame,
                tool_loop, needs_recomposite, stroke_finished,
                tilemap_scratch, press_started, press_held, press_released,
            );
        }
        ActiveTool::Polygon => {
            polygon::handle_polygon_input(
                ui, sprite, view, panel_rect, active_layer_id, current_frame,
                tool_loop, needs_recomposite, stroke_finished,
                tilemap_scratch, press_started,
            );
        }
        _ => {
            let canvas_w = sprite.width();
            let canvas_h = sprite.height();
            // When painting on tilemap scratch, coordinates are sprite-relative (no cel offset)
            let use_scratch = tilemap_scratch.is_some();
            let cel_off = if use_scratch { Point::new(0, 0) } else { get_cel_offset(sprite, active_layer_id, current_frame) };
            let (shift_held, ctrl_held) = ui.input(|i| (i.modifiers.shift, i.modifiers.ctrl));
            let use_constrain = shift_held && tool_uses_shift_constrain(active_tool);
            let use_center = ctrl_held && tool_uses_center_expand(active_tool);

            // Helper: get mutable image target (scratch surface or active cel)
            // Both branches produce a `&mut Image` bound to `$img`.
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

            // Fallback: press+release in a single frame (sub-frame click).
            // Skip when the click was consumed by Clone Stamp's Alt+Click source picker.
            if response.clicked() && !press_started && !was_tracking && !was_clone_alt_consumed {
                if let Some(pos) = response.interact_pointer_pos() {
                    let canvas_pos = view.screen_to_canvas(
                        pos, panel_rect, canvas_w, canvas_h,
                    );
                    let img_pos = Point::new(canvas_pos.x - cel_off.x, canvas_pos.y - cel_off.y);
                    let sym_points = get_symmetry_points(canvas_pos, canvas_w, canvas_h, symmetry, brush_size);

                    with_target_image!(tilemap_scratch, sprite, active_layer_id, current_frame, |img| {
                        // Capture pre-stroke snapshot for symmetry undo
                        if !tool_loops_mirror.is_empty() && pre_stroke_snapshot.is_none() {
                            *pre_stroke_snapshot = Some(img.data().to_vec());
                        }
                        if let Some(tl) = tool_loop.as_mut() {
                            tl.process_event(InputEvent::Press(img_pos), img);
                            tl.process_event(InputEvent::Release(img_pos), img);
                        }
                        for (i, mirror_tl) in tool_loops_mirror.iter_mut().enumerate() {
                            if let Some(mirror_point) = sym_points.get(i + 1) {
                                let mp = Point::new(mirror_point.x - cel_off.x, mirror_point.y - cel_off.y);
                                mirror_tl.process_event(InputEvent::Press(mp), img);
                                mirror_tl.process_event(InputEvent::Release(mp), img);
                            }
                        }
                        *needs_recomposite = true;
                    });
                    *stroke_finished = true;
                }
            }

            if press_started {
                if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                    let canvas_pos = view.screen_to_canvas(
                        pos, panel_rect, canvas_w, canvas_h,
                    );
                    let raw_img_pos = Point::new(canvas_pos.x - cel_off.x, canvas_pos.y - cel_off.y);
                    view.shape_drag_start = Some(raw_img_pos);

                    // Record first click for Clone Stamp offset tracking
                    if active_tool == ActiveTool::CloneStamp {
                        view.clone_stamp_first_click = Some(raw_img_pos);
                    }

                    let sym_points = get_symmetry_points(canvas_pos, canvas_w, canvas_h, symmetry, brush_size);
                    // Store mirrored start points for shape tools (center-expand, constrain)
                    view.mirror_drag_starts = sym_points[1..].iter()
                        .map(|sp| Point::new(sp.x - cel_off.x, sp.y - cel_off.y))
                        .collect();

                    with_target_image!(tilemap_scratch, sprite, active_layer_id, current_frame, |img| {
                        // Capture pre-stroke snapshot for symmetry undo
                        if !tool_loops_mirror.is_empty() && pre_stroke_snapshot.is_none() {
                            *pre_stroke_snapshot = Some(img.data().to_vec());
                        }
                        if let Some(tl) = tool_loop.as_mut() {
                            tl.process_event(InputEvent::Press(raw_img_pos), img);
                        }
                        for (i, mirror_tl) in tool_loops_mirror.iter_mut().enumerate() {
                            if let Some(mp) = view.mirror_drag_starts.get(i).copied() {
                                mirror_tl.process_event(InputEvent::Press(mp), img);
                            }
                        }
                        *needs_recomposite = true;
                    });
                }
            } else if press_held {
                if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                    let canvas_pos = view.screen_to_canvas(
                        pos, panel_rect, canvas_w, canvas_h,
                    );
                    let raw_img_pos = Point::new(canvas_pos.x - cel_off.x, canvas_pos.y - cel_off.y);
                    let sym_points = get_symmetry_points(canvas_pos, canvas_w, canvas_h, symmetry, brush_size);

                    with_target_image!(tilemap_scratch, sprite, active_layer_id, current_frame, |img| {
                        let mut changed = false;

                        if use_center {
                            let center = view.shape_drag_start.unwrap_or(raw_img_pos);
                            let cur = if use_constrain {
                                constrain_to_square(center, raw_img_pos)
                            } else {
                                raw_img_pos
                            };
                            let (p0, p1) = center_expand_corners(center, cur);
                            if let Some(tl) = tool_loop.as_mut() {
                                if tl.process_event(InputEvent::TwoPoints(p0, p1), img) {
                                    changed = true;
                                }
                            }
                            // Send mirrored TwoPoints to mirror loops
                            for (i, mirror_tl) in tool_loops_mirror.iter_mut().enumerate() {
                                if let Some(mirror_start) = view.mirror_drag_starts.get(i).copied() {
                                    let mp = sym_points.get(i + 1)
                                        .map(|sp| Point::new(sp.x - cel_off.x, sp.y - cel_off.y))
                                        .unwrap_or(mirror_start);
                                    let mirror_cur = if use_constrain {
                                        constrain_to_square(mirror_start, mp)
                                    } else {
                                        mp
                                    };
                                    let (mp0, mp1) = center_expand_corners(mirror_start, mirror_cur);
                                    if mirror_tl.process_event(InputEvent::TwoPoints(mp0, mp1), img) {
                                        changed = true;
                                    }
                                }
                            }
                        } else {
                            let img_pos = if use_constrain {
                                view.shape_drag_start
                                    .map(|s| constrain_to_square(s, raw_img_pos))
                                    .unwrap_or(raw_img_pos)
                            } else {
                                raw_img_pos
                            };
                            if let Some(tl) = tool_loop.as_mut() {
                                if tl.process_event(InputEvent::Move(img_pos), img) {
                                    changed = true;
                                }
                            }

                            for (i, mirror_tl) in tool_loops_mirror.iter_mut().enumerate() {
                                if let Some(mirror_point) = sym_points.get(i + 1) {
                                    let mp = Point::new(mirror_point.x - cel_off.x, mirror_point.y - cel_off.y);
                                    let mirror_pos = if use_constrain {
                                        view.mirror_drag_starts.get(i)
                                            .map(|s| constrain_to_square(*s, mp))
                                            .unwrap_or(mp)
                                    } else {
                                        mp
                                    };
                                    if mirror_tl.process_event(InputEvent::Move(mirror_pos), img) {
                                        changed = true;
                                    }
                                }
                            }
                        }

                        if changed {
                            *needs_recomposite = true;
                        }
                    });
                }
            }

            if press_released {
                if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                    let canvas_pos = view.screen_to_canvas(
                        pos, panel_rect, canvas_w, canvas_h,
                    );
                    let raw_img_pos = Point::new(canvas_pos.x - cel_off.x, canvas_pos.y - cel_off.y);
                    let sym_points = get_symmetry_points(canvas_pos, canvas_w, canvas_h, symmetry, brush_size);

                    with_target_image!(tilemap_scratch, sprite, active_layer_id, current_frame, |img| {
                        if use_center {
                            let center = view.shape_drag_start.unwrap_or(raw_img_pos);
                            let cur = if use_constrain {
                                constrain_to_square(center, raw_img_pos)
                            } else {
                                raw_img_pos
                            };
                            let (p0, p1) = center_expand_corners(center, cur);
                            if let Some(tl) = tool_loop.as_mut() {
                                tl.process_event(InputEvent::TwoPointsRelease(p0, p1), img);
                            }
                            // Send mirrored TwoPointsRelease to mirror loops
                            for (i, mirror_tl) in tool_loops_mirror.iter_mut().enumerate() {
                                if let Some(mirror_start) = view.mirror_drag_starts.get(i).copied() {
                                    let mp = sym_points.get(i + 1)
                                        .map(|sp| Point::new(sp.x - cel_off.x, sp.y - cel_off.y))
                                        .unwrap_or(mirror_start);
                                    let mirror_cur = if use_constrain {
                                        constrain_to_square(mirror_start, mp)
                                    } else {
                                        mp
                                    };
                                    let (mp0, mp1) = center_expand_corners(mirror_start, mirror_cur);
                                    mirror_tl.process_event(InputEvent::TwoPointsRelease(mp0, mp1), img);
                                }
                            }
                        } else {
                            let img_pos = if use_constrain {
                                view.shape_drag_start
                                    .map(|s| constrain_to_square(s, raw_img_pos))
                                    .unwrap_or(raw_img_pos)
                            } else {
                                raw_img_pos
                            };
                            if let Some(tl) = tool_loop.as_mut() {
                                tl.process_event(InputEvent::Release(img_pos), img);
                            }

                            for (i, mirror_tl) in tool_loops_mirror.iter_mut().enumerate() {
                                if let Some(mirror_point) = sym_points.get(i + 1) {
                                    let mp = Point::new(mirror_point.x - cel_off.x, mirror_point.y - cel_off.y);
                                    let mirror_pos = if use_constrain {
                                        view.mirror_drag_starts.get(i)
                                            .map(|s| constrain_to_square(*s, mp))
                                            .unwrap_or(mp)
                                    } else {
                                        mp
                                    };
                                    mirror_tl.process_event(InputEvent::Release(mirror_pos), img);
                                }
                            }
                        }
                        *needs_recomposite = true;
                    });
                    view.shape_drag_start = None;
                    view.mirror_drag_starts.clear();
                }
                *stroke_finished = true;
            }
        }
    }

    // Save primary button tracking state for next frame
    let now_tracking = press_started || press_held;
    ui.memory_mut(|m| m.data.insert_temp(prev_primary_id, primary_down));
    ui.memory_mut(|m| m.data.insert_temp(tracking_id, now_tracking));

    // Clear the clone alt consumed flag when no button is pressed
    if !primary_down {
        ui.memory_mut(|m| m.data.insert_temp(clone_alt_consumed_id, false));
    }

    canvas_action
}

pub(super) fn handle_secondary_tool_input(
    ui: &mut egui::Ui,
    sprite: &Sprite,
    view: &mut CanvasViewState,
    response: &egui::Response,
    panel_rect: egui::Rect,
    active_tool: ActiveTool,
    active_layer_id: Option<LayerId>,
    current_frame: FrameIndex,
    symmetry: SymmetryMode,
    bg_tool_loop: &mut Option<ToolLoop>,
    bg_tool_loops_mirror: &mut Vec<ToolLoop>,
    needs_recomposite: &mut bool,
    bg_stroke_finished: &mut bool,
    alt_eyedropper: bool,
    tilemap_scratch: &mut Option<yoyopix_core::Image>,
    brush_size: u32,
    fg_color: Rgba,
    bg_color: Rgba,
    gradient_shape: GradientShape,
    dither_pattern: DitherPattern,
    fill_tolerance: u8,
    fill_contiguous: bool,
    fill_four_connected: bool,
    pre_stroke_snapshot: &mut Option<Vec<u8>>,
) -> Option<CanvasAction> {
    let mut canvas_action: Option<CanvasAction> = None;

    let secondary_down = ui.input(|i| i.pointer.secondary_down());
    let secondary_id = egui::Id::new("canvas_secondary_state");
    let was_secondary_down: bool = ui.memory_mut(|m| *m.data.get_temp_mut_or_default::<bool>(secondary_id));

    // Alt-hold eyedropper override: right-click picks into BG color.
    // Intercept on button-down and held (not secondary_clicked which fires on release).
    let secondary_press_started = secondary_down && !was_secondary_down && response.hovered();
    let secondary_press_held = secondary_down && was_secondary_down;
    if alt_eyedropper && (secondary_press_started || secondary_press_held) {
        if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
            let canvas_pos = view.screen_to_canvas(
                pos, panel_rect, sprite.width(), sprite.height(),
            );
            ui.memory_mut(|m| m.data.insert_temp(secondary_id, secondary_down));
            return Some(CanvasAction::EyedropperBg(canvas_pos.x, canvas_pos.y));
        }
    }

    // Reference layer gate (secondary): only BG eyedropper passes through.
    let active_is_reference = active_layer_id
        .and_then(|lid| sprite.get_layer(lid))
        .map_or(false, |layer| layer.is_reference());
    if active_is_reference && !matches!(active_tool, ActiveTool::Eyedropper) {
        ui.memory_mut(|m| m.data.insert_temp(secondary_id, secondary_down));
        return None;
    }

    if response.hovered() || was_secondary_down {
        match active_tool {
            ActiveTool::FloodFill => {
                if response.secondary_clicked() {
                    if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                        let canvas_pos = view.screen_to_canvas(
                            pos, panel_rect, sprite.width(), sprite.height(),
                        );
                        canvas_action = Some(CanvasAction::FloodFillBg(canvas_pos.x, canvas_pos.y));
                    }
                }
            }
            ActiveTool::Eyedropper => {
                if response.secondary_clicked() {
                    if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                        let canvas_pos = view.screen_to_canvas(
                            pos, panel_rect, sprite.width(), sprite.height(),
                        );
                        canvas_action = Some(CanvasAction::EyedropperBg(canvas_pos.x, canvas_pos.y));
                    }
                }
            }
            ActiveTool::RectSelect | ActiveTool::EllipseSelect => {
                // Right-click drag = Subtract from selection
                if secondary_down && !was_secondary_down {
                    // Start right-click selection drag
                    view.selection_mode_override = Some(SelectionMode::Subtract);
                    if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                        let canvas_pos = view.screen_to_canvas(
                            pos, panel_rect, sprite.width(), sprite.height(),
                        );
                        view.selection_start = Some(canvas_pos);
                    }
                } else if !secondary_down && was_secondary_down {
                    // Release right-click selection drag
                    if let Some(start) = view.selection_start.take() {
                        if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                            let raw_end = view.screen_to_canvas(
                                pos, panel_rect, sprite.width(), sprite.height(),
                            );
                            if active_tool == ActiveTool::RectSelect {
                                canvas_action = Some(CanvasAction::RectSelect(start.x, start.y, raw_end.x, raw_end.y, SelectionMode::Subtract));
                            } else {
                                canvas_action = Some(CanvasAction::EllipseSelect(start.x, start.y, raw_end.x, raw_end.y, SelectionMode::Subtract));
                            }
                        }
                    }
                    view.selection_mode_override = None;
                }
            }
            ActiveTool::MagicWand => {
                // Right-click = Subtract magic wand
                if response.secondary_clicked() {
                    if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                        let canvas_pos = view.screen_to_canvas(
                            pos, panel_rect, sprite.width(), sprite.height(),
                        );
                        canvas_action = Some(CanvasAction::MagicWand(canvas_pos.x, canvas_pos.y, SelectionMode::Subtract));
                    }
                }
            }
            ActiveTool::Lasso => {
                // Right-click drag = Subtract with freehand lasso
                if response.hovered() || was_secondary_down {
                    let result = lasso::handle_freehand_lasso_secondary(
                        ui, view, panel_rect, sprite.width(), sprite.height(),
                        secondary_down, was_secondary_down,
                    );
                    if result.is_some() {
                        canvas_action = result;
                    }
                }
            }
            ActiveTool::Gradient => {
                // Right-click gradient: same drag mechanic but emits GradientBg
                // (which swaps fg/bg colors in the app action handler).
                if secondary_down && !was_secondary_down && response.hovered() {
                    if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                        let canvas_pos = view.screen_to_canvas(
                            pos, panel_rect, sprite.width(), sprite.height(),
                        );
                        view.gradient_start = Some(canvas_pos);
                        // Backup for live preview
                        if let Some(img_ref) = get_active_image(sprite, active_layer_id, current_frame) {
                            let guard = img_ref.read().unwrap();
                            let w = guard.width();
                            let h = guard.height();
                            view.gradient_backup = Some(guard.data().to_vec());
                            if fill_tolerance > 0 {
                                let data = guard.data();
                                let get_px = |px: u32, py: u32| -> [u8; 4] {
                                    let off = ((py as usize) * (w as usize) + (px as usize)) * 4;
                                    [data[off], data[off + 1], data[off + 2], data[off + 3]]
                                };
                                let matching = if fill_contiguous {
                                    yoyopix_algo::magic_wand_select(
                                        canvas_pos.x, canvas_pos.y, w, h,
                                        fill_tolerance, fill_four_connected, None, get_px,
                                    )
                                } else {
                                    yoyopix_algo::select_all_matching(
                                        canvas_pos.x, canvas_pos.y, w, h,
                                        fill_tolerance, get_px,
                                    )
                                };
                                let mut mask = vec![false; (w as usize) * (h as usize)];
                                for (mx, my) in matching {
                                    if mx >= 0 && my >= 0 && mx < w as i32 && my < h as i32 {
                                        mask[(my as usize) * (w as usize) + (mx as usize)] = true;
                                    }
                                }
                                view.gradient_mask = Some(mask);
                            } else {
                                view.gradient_mask = None;
                            }
                        }
                    }
                }
                // Live preview with swapped colors
                if secondary_down && was_secondary_down {
                    if let Some(start) = view.gradient_start {
                        if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                            let end = view.screen_to_canvas(
                                pos, panel_rect, sprite.width(), sprite.height(),
                            );
                            if let Some(ref backup) = view.gradient_backup {
                                if let Some(img_ref) = get_active_image(sprite, active_layer_id, current_frame) {
                                    let mut img = img_ref.write().unwrap();
                                    img.data_mut().copy_from_slice(backup);
                                    let w = img.width();
                                    let h = img.height();
                                    // Swapped: bg first, fg second
                                    let c1 = bg_color.to_array();
                                    let c2 = fg_color.to_array();
                                    let pixels = match gradient_shape {
                                        GradientShape::Linear => yoyopix_algo::linear_gradient_fill(
                                            start.x, start.y, end.x, end.y, 0, 0, w, h, c1, c2, dither_pattern,
                                        ),
                                        GradientShape::Radial => yoyopix_algo::radial_gradient_fill(
                                            start.x, start.y, end.x, end.y, 0, 0, w, h, c1, c2, dither_pattern,
                                        ),
                                    };
                                    for (gx, gy, rgba) in pixels {
                                        if gx >= 0 && gy >= 0 && gx < w as i32 && gy < h as i32 {
                                            let ux = gx as u32;
                                            let uy = gy as u32;
                                            if let Some(ref mask) = view.gradient_mask {
                                                if !mask[(uy as usize) * (w as usize) + (ux as usize)] {
                                                    continue;
                                                }
                                            }
                                            img.set_pixel_rgba(ux, uy, Rgba::new(rgba[0], rgba[1], rgba[2], rgba[3]));
                                        }
                                    }
                                    *needs_recomposite = true;
                                }
                            }
                        }
                    }
                }
                // Release: restore backup and emit GradientBg action
                if !secondary_down && was_secondary_down {
                    if let Some(backup) = view.gradient_backup.take() {
                        if let Some(img_ref) = get_active_image(sprite, active_layer_id, current_frame) {
                            let mut img = img_ref.write().unwrap();
                            img.data_mut().copy_from_slice(&backup);
                        }
                    }
                    view.gradient_mask = None;
                    if let Some(start) = view.gradient_start.take() {
                        if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                            let end = view.screen_to_canvas(
                                pos, panel_rect, sprite.width(), sprite.height(),
                            );
                            canvas_action = Some(CanvasAction::GradientBg(start.x, start.y, end.x, end.y));
                        }
                    }
                }
            }
            ActiveTool::Move | ActiveTool::Crop | ActiveTool::Polygon |
            ActiveTool::PolygonalLasso | ActiveTool::MagneticLasso |
            ActiveTool::Text => {}
            _ => {
                let canvas_w = sprite.width();
                let canvas_h = sprite.height();
                let use_scratch = tilemap_scratch.is_some();
                let bg_cel_off = if use_scratch { Point::new(0, 0) } else { get_cel_offset(sprite, active_layer_id, current_frame) };
                let (shift_held, ctrl_held) = ui.input(|i| (i.modifiers.shift, i.modifiers.ctrl));
                let use_constrain = shift_held && tool_uses_shift_constrain(active_tool);
                let use_center = ctrl_held && tool_uses_center_expand(active_tool);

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

                if secondary_down && !was_secondary_down {
                    if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                        let canvas_pos = view.screen_to_canvas(pos, panel_rect, canvas_w, canvas_h);
                        let raw_img_pos = Point::new(canvas_pos.x - bg_cel_off.x, canvas_pos.y - bg_cel_off.y);
                        view.bg_shape_drag_start = Some(raw_img_pos);
                        let sym_points = get_symmetry_points(canvas_pos, canvas_w, canvas_h, symmetry, brush_size);
                        // Store mirrored start points for BG shape tools
                        view.bg_mirror_drag_starts = sym_points[1..].iter()
                            .map(|sp| Point::new(sp.x - bg_cel_off.x, sp.y - bg_cel_off.y))
                            .collect();

                        with_target_image!(tilemap_scratch, sprite, active_layer_id, current_frame, |img| {
                            // Capture pre-stroke snapshot for symmetry undo
                            if !bg_tool_loops_mirror.is_empty() && pre_stroke_snapshot.is_none() {
                                *pre_stroke_snapshot = Some(img.data().to_vec());
                            }
                            if let Some(tl) = bg_tool_loop.as_mut() {
                                tl.process_event(InputEvent::Press(raw_img_pos), img);
                            }
                            for (i, mirror_tl) in bg_tool_loops_mirror.iter_mut().enumerate() {
                                if let Some(mp) = view.bg_mirror_drag_starts.get(i).copied() {
                                    mirror_tl.process_event(InputEvent::Press(mp), img);
                                }
                            }
                            *needs_recomposite = true;
                        });
                    }
                } else if secondary_down && was_secondary_down {
                    if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                        let canvas_pos = view.screen_to_canvas(pos, panel_rect, canvas_w, canvas_h);
                        let raw_img_pos = Point::new(canvas_pos.x - bg_cel_off.x, canvas_pos.y - bg_cel_off.y);
                        let sym_points = get_symmetry_points(canvas_pos, canvas_w, canvas_h, symmetry, brush_size);

                        with_target_image!(tilemap_scratch, sprite, active_layer_id, current_frame, |img| {
                            let mut changed = false;

                            if use_center {
                                let center = view.bg_shape_drag_start.unwrap_or(raw_img_pos);
                                let cur = if use_constrain {
                                    constrain_to_square(center, raw_img_pos)
                                } else {
                                    raw_img_pos
                                };
                                let (p0, p1) = center_expand_corners(center, cur);
                                if let Some(tl) = bg_tool_loop.as_mut() {
                                    if tl.process_event(InputEvent::TwoPoints(p0, p1), img) {
                                        changed = true;
                                    }
                                }
                                // Send mirrored TwoPoints to BG mirror loops
                                for (i, mirror_tl) in bg_tool_loops_mirror.iter_mut().enumerate() {
                                    if let Some(mirror_start) = view.bg_mirror_drag_starts.get(i).copied() {
                                        let mp = sym_points.get(i + 1)
                                            .map(|sp| Point::new(sp.x - bg_cel_off.x, sp.y - bg_cel_off.y))
                                            .unwrap_or(mirror_start);
                                        let mirror_cur = if use_constrain {
                                            constrain_to_square(mirror_start, mp)
                                        } else {
                                            mp
                                        };
                                        let (mp0, mp1) = center_expand_corners(mirror_start, mirror_cur);
                                        if mirror_tl.process_event(InputEvent::TwoPoints(mp0, mp1), img) {
                                            changed = true;
                                        }
                                    }
                                }
                            } else {
                                let img_pos = if use_constrain {
                                    view.bg_shape_drag_start
                                        .map(|s| constrain_to_square(s, raw_img_pos))
                                        .unwrap_or(raw_img_pos)
                                } else {
                                    raw_img_pos
                                };
                                if let Some(tl) = bg_tool_loop.as_mut() {
                                    if tl.process_event(InputEvent::Move(img_pos), img) {
                                        changed = true;
                                    }
                                }

                                for (i, mirror_tl) in bg_tool_loops_mirror.iter_mut().enumerate() {
                                    if let Some(mirror_point) = sym_points.get(i + 1) {
                                        let mp = Point::new(mirror_point.x - bg_cel_off.x, mirror_point.y - bg_cel_off.y);
                                        let mirror_pos = if use_constrain {
                                            view.bg_mirror_drag_starts.get(i)
                                                .map(|s| constrain_to_square(*s, mp))
                                                .unwrap_or(mp)
                                        } else {
                                            mp
                                        };
                                        if mirror_tl.process_event(InputEvent::Move(mirror_pos), img) {
                                            changed = true;
                                        }
                                    }
                                }
                            }

                            if changed {
                                *needs_recomposite = true;
                            }
                        });
                    }
                } else if !secondary_down && was_secondary_down {
                    if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                        let canvas_pos = view.screen_to_canvas(pos, panel_rect, canvas_w, canvas_h);
                        let raw_img_pos = Point::new(canvas_pos.x - bg_cel_off.x, canvas_pos.y - bg_cel_off.y);
                        let sym_points = get_symmetry_points(canvas_pos, canvas_w, canvas_h, symmetry, brush_size);

                        with_target_image!(tilemap_scratch, sprite, active_layer_id, current_frame, |img| {
                            if use_center {
                                let center = view.bg_shape_drag_start.unwrap_or(raw_img_pos);
                                let cur = if use_constrain {
                                    constrain_to_square(center, raw_img_pos)
                                } else {
                                    raw_img_pos
                                };
                                let (p0, p1) = center_expand_corners(center, cur);
                                if let Some(tl) = bg_tool_loop.as_mut() {
                                    tl.process_event(InputEvent::TwoPointsRelease(p0, p1), img);
                                }
                                // Send mirrored TwoPointsRelease to BG mirror loops
                                for (i, mirror_tl) in bg_tool_loops_mirror.iter_mut().enumerate() {
                                    if let Some(mirror_start) = view.bg_mirror_drag_starts.get(i).copied() {
                                        let mp = sym_points.get(i + 1)
                                            .map(|sp| Point::new(sp.x - bg_cel_off.x, sp.y - bg_cel_off.y))
                                            .unwrap_or(mirror_start);
                                        let mirror_cur = if use_constrain {
                                            constrain_to_square(mirror_start, mp)
                                        } else {
                                            mp
                                        };
                                        let (mp0, mp1) = center_expand_corners(mirror_start, mirror_cur);
                                        mirror_tl.process_event(InputEvent::TwoPointsRelease(mp0, mp1), img);
                                    }
                                }
                            } else {
                                let img_pos = if use_constrain {
                                    view.bg_shape_drag_start
                                        .map(|s| constrain_to_square(s, raw_img_pos))
                                        .unwrap_or(raw_img_pos)
                                } else {
                                    raw_img_pos
                                };
                                if let Some(tl) = bg_tool_loop.as_mut() {
                                    tl.process_event(InputEvent::Release(img_pos), img);
                                }

                                for (i, mirror_tl) in bg_tool_loops_mirror.iter_mut().enumerate() {
                                    if let Some(mirror_point) = sym_points.get(i + 1) {
                                        let mp = Point::new(mirror_point.x - bg_cel_off.x, mirror_point.y - bg_cel_off.y);
                                        let mirror_pos = if use_constrain {
                                            view.bg_mirror_drag_starts.get(i)
                                                .map(|s| constrain_to_square(*s, mp))
                                                .unwrap_or(mp)
                                        } else {
                                            mp
                                        };
                                        mirror_tl.process_event(InputEvent::Release(mirror_pos), img);
                                    }
                                }
                            }
                            *needs_recomposite = true;
                        });
                    }
                    view.bg_shape_drag_start = None;
                    view.bg_mirror_drag_starts.clear();
                    *bg_stroke_finished = true;
                }
            }
        }
    }

    ui.memory_mut(|m| m.data.insert_temp(secondary_id, secondary_down));

    canvas_action
}

// ──────────────────────────────────────────────────────────────────────────────
// Crop tool interaction
// ──────────────────────────────────────────────────────────────────────────────

const CROP_HANDLE_RADIUS: f32 = 5.0;

/// Hit-test the 8 crop handles + interior. Returns the drag kind if the mouse
/// is near a handle or inside the box, or `DrawNew` if outside.
pub(super) fn crop_hit_test(
    view: &CanvasViewState,
    panel_rect: egui::Rect,
    canvas_w: u32,
    canvas_h: u32,
    cs: &CropState,
    screen_pos: egui::Pos2,
) -> CropDragKind {
    // Convert crop rect corners to screen coordinates
    let tl = view.canvas_to_screen(cs.x as f32, cs.y as f32, panel_rect, canvas_w, canvas_h);
    let br = view.canvas_to_screen(
        cs.x as f32 + cs.w as f32,
        cs.y as f32 + cs.h as f32,
        panel_rect, canvas_w, canvas_h,
    );
    let mid_x = (tl.x + br.x) * 0.5;
    let mid_y = (tl.y + br.y) * 0.5;

    let r = CROP_HANDLE_RADIUS + 3.0; // hit tolerance

    // Check corners first (they take priority)
    let handles: [(egui::Pos2, CropDragKind); 8] = [
        (egui::pos2(tl.x, tl.y), CropDragKind::TopLeft),
        (egui::pos2(br.x, tl.y), CropDragKind::TopRight),
        (egui::pos2(tl.x, br.y), CropDragKind::BottomLeft),
        (egui::pos2(br.x, br.y), CropDragKind::BottomRight),
        (egui::pos2(mid_x, tl.y), CropDragKind::Top),
        (egui::pos2(br.x, mid_y), CropDragKind::Right),
        (egui::pos2(mid_x, br.y), CropDragKind::Bottom),
        (egui::pos2(tl.x, mid_y), CropDragKind::Left),
    ];

    for (pos, kind) in &handles {
        if (screen_pos.x - pos.x).abs() < r && (screen_pos.y - pos.y).abs() < r {
            return *kind;
        }
    }

    // Check if inside the crop box
    let crop_screen_rect = egui::Rect::from_min_max(
        egui::pos2(tl.x.min(br.x), tl.y.min(br.y)),
        egui::pos2(tl.x.max(br.x), tl.y.max(br.y)),
    );
    if crop_screen_rect.contains(screen_pos) {
        return CropDragKind::MoveAll;
    }

    CropDragKind::DrawNew
}

fn handle_crop_input(
    ui: &mut egui::Ui,
    sprite: &Sprite,
    view: &mut CanvasViewState,
    _response: &egui::Response,
    panel_rect: egui::Rect,
    crop_state: &mut Option<CropState>,
    press_started: bool,
    press_held: bool,
    press_released: bool,
) {
    let canvas_w = sprite.width();
    let canvas_h = sprite.height();

    // Auto-initialize crop state if not yet created
    if crop_state.is_none() {
        *crop_state = Some(CropState {
            x: 0,
            y: 0,
            w: canvas_w,
            h: canvas_h,
            ratio_mode: crate::document::CropRatioMode::Unconstrained,
            original_ratio: canvas_w as f64 / canvas_h.max(1) as f64,
            custom_w: canvas_w.to_string(),
            custom_h: canvas_h.to_string(),
            overlay: crate::document::CropOverlay::RuleOfThirds,
            drag: None,
            drag_start_rect: None,
            drag_start_mouse: None,
        });
    }

    let cs = crop_state.as_mut().unwrap();

    // Get mouse position
    let mouse_pos = match ui.input(|i| i.pointer.latest_pos()) {
        Some(p) => p,
        None => return,
    };

    // (Cursor icon is handled in mod.rs using crop_hit_test directly)

    if press_started {
        let hit = crop_hit_test(view, panel_rect, canvas_w, canvas_h, cs, mouse_pos);
        cs.drag = Some(hit);
        cs.drag_start_rect = Some((cs.x, cs.y, cs.w, cs.h));
        cs.drag_start_mouse = Some((mouse_pos.x, mouse_pos.y));

        if hit == CropDragKind::DrawNew {
            // Start a new crop rect from scratch at mouse position
            let canvas_pos = view.screen_to_canvas(mouse_pos, panel_rect, canvas_w, canvas_h);
            cs.x = canvas_pos.x;
            cs.y = canvas_pos.y;
            cs.w = 1;
            cs.h = 1;
            cs.drag_start_rect = Some((canvas_pos.x, canvas_pos.y, 1, 1));
        }
    }

    if press_held {
        if let (Some(drag_kind), Some((start_x, start_y, start_w, start_h)), Some((start_mx, start_my))) =
            (cs.drag, cs.drag_start_rect, cs.drag_start_mouse)
        {
            let pixel_size = view.pixel_size(panel_rect, canvas_w, canvas_h);
            let dx_pixels = ((mouse_pos.x - start_mx) / pixel_size).round() as i32;
            let dy_pixels = ((mouse_pos.y - start_my) / pixel_size).round() as i32;

            match drag_kind {
                CropDragKind::MoveAll => {
                    cs.x = (start_x + dx_pixels).clamp(0, canvas_w as i32 - cs.w as i32);
                    cs.y = (start_y + dy_pixels).clamp(0, canvas_h as i32 - cs.h as i32);
                }
                CropDragKind::DrawNew => {
                    let canvas_pos = view.screen_to_canvas(mouse_pos, panel_rect, canvas_w, canvas_h);
                    let x0 = start_x;
                    let y0 = start_y;
                    let x1 = canvas_pos.x;
                    let y1 = canvas_pos.y;
                    let mut new_x = x0.min(x1);
                    let mut new_y = y0.min(y1);
                    let mut new_w = (x0 - x1).unsigned_abs().max(1);
                    let mut new_h = (y0 - y1).unsigned_abs().max(1);
                    // Apply ratio constraint
                    if let Some((rw, rh)) = cs.effective_ratio() {
                        let (cw, ch) = cs.constrain_to_ratio(new_w, new_h, rw, rh);
                        new_w = cw;
                        new_h = ch;
                    }
                    // Clamp to canvas
                    new_x = new_x.max(0);
                    new_y = new_y.max(0);
                    if new_x + new_w as i32 > canvas_w as i32 {
                        new_w = (canvas_w as i32 - new_x) as u32;
                    }
                    if new_y + new_h as i32 > canvas_h as i32 {
                        new_h = (canvas_h as i32 - new_y) as u32;
                    }
                    cs.x = new_x;
                    cs.y = new_y;
                    cs.w = new_w.max(1);
                    cs.h = new_h.max(1);
                }
                _ => {
                    // Handle/edge resize
                    let (mut new_x, mut new_y, mut new_w, mut new_h) =
                        (start_x, start_y, start_w, start_h);

                    match drag_kind {
                        CropDragKind::TopLeft => {
                            new_x = start_x + dx_pixels;
                            new_y = start_y + dy_pixels;
                            new_w = (start_w as i32 - dx_pixels).max(1) as u32;
                            new_h = (start_h as i32 - dy_pixels).max(1) as u32;
                        }
                        CropDragKind::Top => {
                            new_y = start_y + dy_pixels;
                            new_h = (start_h as i32 - dy_pixels).max(1) as u32;
                        }
                        CropDragKind::TopRight => {
                            new_y = start_y + dy_pixels;
                            new_w = (start_w as i32 + dx_pixels).max(1) as u32;
                            new_h = (start_h as i32 - dy_pixels).max(1) as u32;
                        }
                        CropDragKind::Left => {
                            new_x = start_x + dx_pixels;
                            new_w = (start_w as i32 - dx_pixels).max(1) as u32;
                        }
                        CropDragKind::Right => {
                            new_w = (start_w as i32 + dx_pixels).max(1) as u32;
                        }
                        CropDragKind::BottomLeft => {
                            new_x = start_x + dx_pixels;
                            new_w = (start_w as i32 - dx_pixels).max(1) as u32;
                            new_h = (start_h as i32 + dy_pixels).max(1) as u32;
                        }
                        CropDragKind::Bottom => {
                            new_h = (start_h as i32 + dy_pixels).max(1) as u32;
                        }
                        CropDragKind::BottomRight => {
                            new_w = (start_w as i32 + dx_pixels).max(1) as u32;
                            new_h = (start_h as i32 + dy_pixels).max(1) as u32;
                        }
                        _ => {}
                    }

                    // Apply ratio constraint
                    if let Some((rw, rh)) = cs.effective_ratio() {
                        let (cw, ch) = cs.constrain_to_ratio(new_w, new_h, rw, rh);
                        // Adjust position for top/left anchored resizes
                        match drag_kind {
                            CropDragKind::TopLeft => {
                                new_x += new_w as i32 - cw as i32;
                                new_y += new_h as i32 - ch as i32;
                            }
                            CropDragKind::Top => {
                                new_y += new_h as i32 - ch as i32;
                            }
                            CropDragKind::TopRight => {
                                new_y += new_h as i32 - ch as i32;
                            }
                            CropDragKind::Left | CropDragKind::BottomLeft => {
                                new_x += new_w as i32 - cw as i32;
                            }
                            _ => {}
                        }
                        new_w = cw;
                        new_h = ch;
                    }

                    // Clamp to canvas bounds
                    new_x = new_x.max(0);
                    new_y = new_y.max(0);
                    if new_x + new_w as i32 > canvas_w as i32 {
                        new_w = (canvas_w as i32 - new_x).max(1) as u32;
                    }
                    if new_y + new_h as i32 > canvas_h as i32 {
                        new_h = (canvas_h as i32 - new_y).max(1) as u32;
                    }

                    cs.x = new_x;
                    cs.y = new_y;
                    cs.w = new_w;
                    cs.h = new_h;
                }
            }
        }
    }

    if press_released {
        cs.drag = None;
        cs.drag_start_rect = None;
        cs.drag_start_mouse = None;
    }
}
