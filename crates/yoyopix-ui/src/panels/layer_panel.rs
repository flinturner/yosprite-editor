use egui;
use yoyopix_core::{LayerId, Sprite, BlendMode, Layer};

/// Actions from the layer panel back to the app.
pub enum LayerAction {
    Select(LayerId),
    Add,
    AddGroup,
    AddTilemap,
    Remove(LayerId),
    RemoveMultiple(Vec<LayerId>),
    Duplicate(LayerId),
    DuplicateMultiple(Vec<LayerId>),
    MoveUp(LayerId),
    MoveDown(LayerId),
    MoveToPosition(LayerId, usize),
    MergeDown(LayerId),
    MergeVisible,
    FlattenImage,
    ToggleVisibility(LayerId),
    ToggleLock(LayerId),
    SetOpacity(LayerId, u8),
    SetBlendMode(LayerId, BlendMode),
    Rename(LayerId, String),
    QuickExportPng,
    ExportAs,
    GroupFromLayers(Vec<LayerId>, String),
    CopyLayers(Vec<LayerId>),
    PasteLayers,
    /// Toggle expand/collapse of a group layer.
    ToggleExpand(LayerId),
    /// Move a layer into a target group at a specific position.
    MoveToGroup(LayerId, LayerId, usize),
    /// Dissolve a group, moving its children to the parent group.
    UngroupLayers(LayerId),
    /// Convert a layer to a background layer.
    ConvertToBackground(LayerId),
    /// Convert a background/tilemap layer to a regular image layer.
    ConvertToLayer(LayerId),
    /// Convert an image layer to a tilemap layer (requires tile size dialog).
    ConvertToTilemap(LayerId),
    /// Open the Layer Style dialog for the given layer.
    EditLayerStyle(LayerId),
    /// Add a new text layer at the canvas position.
    AddTextLayer,
    /// Enter text editing mode for an existing text layer.
    EditTextLayer(LayerId),
    /// Rasterize a text layer to an image layer (destructive).
    RasterizeTextLayer(LayerId),
    /// Re-open the live-capture picker for a Reference layer.
    /// Also used for "Change source…" while streaming.
    ReconnectReferenceLayer(LayerId),
    /// Snapshot a Reference layer's current pixels into a new image layer
    /// and delete the reference. Frozen frames are preferred over the live
    /// stream, so the result matches what the user currently sees.
    ConvertReferenceToImage(LayerId),
}

/// Drag target: either between two layers (insertion line) or onto a group (nest inside).
#[derive(Clone, Copy, PartialEq)]
enum DragTarget {
    /// Insert between layers: target layer_id and whether to insert above or below.
    InsertAt { layer_id: LayerId, above: bool },
    /// Drop onto a group to nest inside it.
    OntoGroup(LayerId),
}

/// Collected info about a rendered row, used for drag hit-testing after rendering.
struct RowInfo {
    layer_id: LayerId,
    rect: egui::Rect,
    is_group: bool,
}

/// State for multi-selection and drag reorder in the layers panel.
pub struct LayerPanelState {
    /// Currently selected layer IDs (multi-select via Shift/Ctrl).
    pub selected_layers: Vec<LayerId>,
    /// Drag state for reordering.
    drag_source: Option<LayerId>,
    drag_target: Option<DragTarget>,
    dragging: bool,
    /// Group from Layers dialog state.
    pub group_dialog_open: bool,
    pub group_dialog_name: String,
    /// Inline rename state: which layer is being renamed + buffer.
    renaming_layer: Option<LayerId>,
    rename_buffer: String,
}

impl Default for LayerPanelState {
    fn default() -> Self {
        Self {
            selected_layers: Vec::new(),
            drag_source: None,
            drag_target: None,
            dragging: false,
            group_dialog_open: false,
            group_dialog_name: "Group 1".to_string(),
            renaming_layer: None,
            rename_buffer: String::new(),
        }
    }
}

/// Constants for the layers panel layout.
const INDENT_PX: f32 = 16.0;
const ROW_HEIGHT: f32 = 24.0;
const ARROW_SIZE: f32 = 18.0;
const ICON_BTN_SIZE: f32 = 24.0;
const INDENT_LINE_COLOR: egui::Color32 = egui::Color32::from_rgb(60, 60, 70);
const DROP_LINE_COLOR: egui::Color32 = egui::Color32::from_rgb(100, 160, 255);
const DROP_ONTO_COLOR: egui::Color32 = egui::Color32::from_rgba_premultiplied(100, 160, 255, 40);

/// Paint a small triangle for expand/collapse arrows (egui default font lacks ▼/▶).
fn paint_expand_arrow(ui: &mut egui::Ui, rect: egui::Rect, expanded: bool, enabled: bool) {
    let color = if enabled {
        ui.visuals().text_color()
    } else {
        ui.visuals().text_color().gamma_multiply(0.3)
    };
    let center = rect.center();
    let half = 4.0;
    let painter = ui.painter();
    if expanded {
        // Down-pointing triangle ▼
        painter.add(egui::Shape::convex_polygon(
            vec![
                egui::pos2(center.x - half, center.y - half * 0.5),
                egui::pos2(center.x + half, center.y - half * 0.5),
                egui::pos2(center.x, center.y + half * 0.5),
            ],
            color,
            egui::Stroke::NONE,
        ));
    } else {
        // Right-pointing triangle ▶
        painter.add(egui::Shape::convex_polygon(
            vec![
                egui::pos2(center.x - half * 0.5, center.y - half),
                egui::pos2(center.x + half * 0.5, center.y),
                egui::pos2(center.x - half * 0.5, center.y + half),
            ],
            color,
            egui::Stroke::NONE,
        ));
    }
}

/// Draw the layers panel. Returns a list of actions to process.
pub fn layer_panel(
    ui: &mut egui::Ui,
    sprite: &Sprite,
    state: &mut LayerPanelState,
) -> Vec<LayerAction> {
    let mut actions = Vec::new();

    ui.vertical(|ui| {
        // ── Section A: Blend / Opacity / Eye / Lock header ──
        ui.heading("Layers");
        ui.separator();

        if let Some(active_id) = sprite.active_layer_id() {
            if let Some(layer) = sprite.get_layer(active_id) {
                let common = layer.common();

                ui.horizontal(|ui| {
                    ui.label("Blend:");
                    let current_mode = common.blend_mode;
                    egui::ComboBox::from_id_salt("active_blend")
                        .selected_text(blend_mode_name(current_mode))
                        .width(100.0)
                        .show_ui(ui, |ui| {
                            for mode in all_blend_modes() {
                                if ui.selectable_label(current_mode == mode, blend_mode_name(mode)).clicked() {
                                    actions.push(LayerAction::SetBlendMode(active_id, mode));
                                }
                            }
                        });
                });

                ui.horizontal(|ui| {
                    ui.label("Opacity:");
                    let mut opacity_pct = (common.opacity as f32 / 255.0 * 100.0) as u32;
                    if ui.add(egui::DragValue::new(&mut opacity_pct)
                        .range(0..=100)
                        .suffix("%")
                        .speed(1))
                        .changed()
                    {
                        let new_opacity = (opacity_pct as f32 / 100.0 * 255.0).round() as u8;
                        actions.push(LayerAction::SetOpacity(active_id, new_opacity));
                    }

                    ui.add_space(8.0);

                    // Eye + Lock toggles for active layer, right in the header
                    let vis_label = if common.visible { "\u{1f441}" } else { "\u{2014}" };
                    if ui.small_button(vis_label).on_hover_text("Toggle visibility").clicked() {
                        actions.push(LayerAction::ToggleVisibility(active_id));
                    }
                    let lock_label = if !common.editable { "\u{1f512}" } else { "\u{1f513}" };
                    if ui.small_button(lock_label).on_hover_text("Toggle lock").clicked() {
                        actions.push(LayerAction::ToggleLock(active_id));
                    }
                });
            }
        }

        ui.separator();

        // ── Section B: Layer list (scrollable) ──
        let active_id = sprite.active_layer_id();

        // Ensure selected_layers is in sync: if empty, use active layer
        if state.selected_layers.is_empty() {
            if let Some(id) = active_id {
                state.selected_layers = vec![id];
            }
        }

        // Remove any selected layers that no longer exist
        state.selected_layers.retain(|id| sprite.get_layer(*id).is_some());

        // Build display list (respects expand/collapse state)
        let display_list = sprite.display_list();
        let display_ids: Vec<LayerId> = display_list.iter().map(|&(id, _)| id).collect();

        // Collect row rects for drag hit-testing (populated during rendering)
        let mut row_infos: Vec<RowInfo> = Vec::new();

        egui::ScrollArea::vertical().id_salt("layer_list").auto_shrink([false, true]).show(ui, |ui| {
            let panel_width = ui.available_width();

            // ────────────────────── RENDER PASS ──────────────────────
            for (display_idx, &(layer_id, depth)) in display_list.iter().enumerate() {
                let layer = match sprite.get_layer(layer_id) {
                    Some(l) => l,
                    None => continue,
                };

                let is_selected = state.selected_layers.contains(&layer_id);
                let common = layer.common();
                let is_locked = !common.editable;
                let is_group = matches!(layer, Layer::Group(_));
                let is_expanded = if let Layer::Group(g) = layer { g.expanded } else { false };
                let has_children = if let Layer::Group(g) = layer { !g.children.is_empty() } else { false };

                let indent = depth as f32 * INDENT_PX;

                // ── Draw drop insertion line above this row (from previous frame's drag state) ──
                if state.dragging {
                    if let Some(DragTarget::InsertAt { layer_id: target_id, above: true }) = state.drag_target {
                        if target_id == layer_id {
                            draw_insertion_line(ui, indent, panel_width);
                        }
                    }
                }

                // ── Draw vertical indent lines ──
                if depth > 0 {
                    let row_top = ui.cursor().top();
                    let painter = ui.painter();
                    for d in 0..depth {
                        let x = (d as f32 * INDENT_PX) + INDENT_PX * 0.5;
                        painter.line_segment(
                            [egui::pos2(x + ui.min_rect().left(), row_top),
                             egui::pos2(x + ui.min_rect().left(), row_top + ROW_HEIGHT + 4.0)],
                            egui::Stroke::new(1.0, INDENT_LINE_COLOR),
                        );
                    }
                }

                // ── Determine row fill color ──
                let is_drop_onto = state.dragging
                    && state.drag_target == Some(DragTarget::OntoGroup(layer_id));

                let fill_color = if is_drop_onto {
                    DROP_ONTO_COLOR
                } else if is_selected {
                    ui.visuals().selection.bg_fill
                } else {
                    egui::Color32::TRANSPARENT
                };

                let layer_frame = egui::Frame::default()
                    .inner_margin(egui::Margin { left: indent as i8, right: 2, top: 2, bottom: 2 })
                    .fill(fill_color)
                    .corner_radius(egui::CornerRadius::same(2));

                let mut vis_clicked = false;
                let mut expand_clicked = false;
                let mut name_response: Option<egui::Response> = None;
                let is_renaming = state.renaming_layer == Some(layer_id);

                let row_max_w = ui.available_width();

                let frame_resp = layer_frame.show(ui, |ui: &mut egui::Ui| {
                    ui.set_max_width(row_max_w);
                    ui.set_min_height(ROW_HEIGHT);
                    ui.horizontal(|ui: &mut egui::Ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;

                        // ── Expand/Collapse arrow (groups only) ──
                        if is_group {
                            let (arrow_rect, arrow_resp) = ui.allocate_exact_size(
                                egui::vec2(ARROW_SIZE, ROW_HEIGHT),
                                egui::Sense::click(),
                            );
                            paint_expand_arrow(ui, arrow_rect, is_expanded, has_children);
                            if arrow_resp.clicked() && has_children {
                                expand_clicked = true;
                            }
                        } else {
                            ui.add_space(ARROW_SIZE);
                        }

                        // ── Eye toggle (per row) ──
                        let eye_icon = if common.visible { "\u{1f441}" } else { "\u{2014}" };
                        let eye_resp = ui.add_sized(
                            [ICON_BTN_SIZE, ROW_HEIGHT],
                            egui::Button::new(eye_icon).frame(false),
                        );
                        if eye_resp.clicked() {
                            vis_clicked = true;
                        }
                        eye_resp.on_hover_text(if common.visible { "Hide layer" } else { "Show layer" });

                        // ── Lock indicator (inline, only when locked) ──
                        if is_locked {
                            ui.colored_label(egui::Color32::from_rgb(200, 160, 80), "\u{1f512}");
                        }

                        // ── Layer name / rename ──
                        let available_w = ui.available_width().max(20.0);

                        if is_renaming {
                            let te = ui.add(
                                egui::TextEdit::singleline(&mut state.rename_buffer)
                                    .desired_width(available_w)
                                    .clip_text(true)
                            );
                            if te.lost_focus() {
                                let new_name = state.rename_buffer.clone();
                                if !new_name.is_empty() {
                                    actions.push(LayerAction::Rename(layer_id, new_name));
                                }
                                state.renaming_layer = None;
                            }
                            te.request_focus();
                            name_response = Some(te);
                        } else {
                            let is_tilemap = matches!(layer, Layer::Tilemap(_));
                            let is_text = matches!(layer, Layer::Text(_));
                            let is_bg = matches!(layer, Layer::Image(img) if img.is_background);
                            let type_icon = if is_group { "[] " } else if is_tilemap { "# " } else if is_text { "T " } else if is_bg { "BG " } else { "" };
                            let display_name = format!("{}{}", type_icon, &common.name);
                            let size = egui::vec2(available_w, ROW_HEIGHT);
                            let resp = ui.allocate_response(size, egui::Sense::click_and_drag());
                            let clip_rect = resp.rect;
                            let text_pos = egui::pos2(clip_rect.left() + 2.0, clip_rect.center().y);
                            let text_color = if !common.visible {
                                ui.visuals().text_color().gamma_multiply(0.4)
                            } else {
                                ui.visuals().text_color()
                            };
                            let name_rect = ui.painter().with_clip_rect(clip_rect).text(
                                text_pos,
                                egui::Align2::LEFT_CENTER,
                                display_name,
                                egui::FontId::default(),
                                text_color,
                            );
                            // Show "fx" badge if layer has any enabled style effects
                            if common.style.has_any_enabled() {
                                let fx_x = name_rect.max.x + 4.0;
                                let fx_pos = egui::pos2(fx_x, clip_rect.center().y);
                                let fx_font = egui::FontId::proportional(9.0);
                                let fx_color = egui::Color32::from_rgb(140, 180, 255);
                                ui.painter().with_clip_rect(clip_rect).text(
                                    fx_pos,
                                    egui::Align2::LEFT_CENTER,
                                    "fx",
                                    fx_font,
                                    fx_color,
                                );
                            }
                            name_response = Some(resp);
                        }
                    });
                });

                // Collect the frame's full rect for drag hit-testing
                row_infos.push(RowInfo {
                    layer_id,
                    rect: frame_resp.response.rect,
                    is_group,
                });

                if vis_clicked {
                    actions.push(LayerAction::ToggleVisibility(layer_id));
                }
                if expand_clicked {
                    actions.push(LayerAction::ToggleExpand(layer_id));
                }

                // Skip click/drag/context handling while renaming
                if is_renaming {
                    continue;
                }

                let row_response = name_response.unwrap();

                // ── Double-click to rename ──
                if row_response.double_clicked() {
                    if matches!(layer, Layer::Text(_)) {
                        actions.push(LayerAction::EditTextLayer(layer_id));
                    } else {
                        state.renaming_layer = Some(layer_id);
                        state.rename_buffer = common.name.clone();
                    }
                }
                // ── Left-click to select ──
                else if row_response.clicked() {
                    let modifiers = ui.input(|i| i.modifiers);

                    if modifiers.ctrl || modifiers.command {
                        if is_selected {
                            state.selected_layers.retain(|&id| id != layer_id);
                        } else {
                            state.selected_layers.push(layer_id);
                        }
                        actions.push(LayerAction::Select(layer_id));
                    } else if modifiers.shift {
                        if let Some(anchor_id) = active_id {
                            let anchor_pos = display_ids.iter().position(|&id| id == anchor_id);
                            let click_pos = display_idx;
                            if let Some(anchor_pos) = anchor_pos {
                                let start = anchor_pos.min(click_pos);
                                let end = anchor_pos.max(click_pos);
                                state.selected_layers.clear();
                                for i in start..=end {
                                    state.selected_layers.push(display_ids[i]);
                                }
                            }
                        }
                        actions.push(LayerAction::Select(layer_id));
                    } else {
                        state.selected_layers = vec![layer_id];
                        actions.push(LayerAction::Select(layer_id));
                    }
                }

                // ── Drag start detection ──
                if row_response.drag_started() && !is_locked {
                    state.drag_source = Some(layer_id);
                    state.dragging = true;
                }

                // ── Right-click context menu ──
                row_response.context_menu(|ui| {
                    if !is_selected {
                        state.selected_layers = vec![layer_id];
                        actions.push(LayerAction::Select(layer_id));
                    }

                    if ui.button("Layer Style...").clicked() {
                        actions.push(LayerAction::EditLayerStyle(layer_id));
                    }

                    ui.separator();

                    if ui.button("Duplicate Layer...").clicked() {
                        if state.selected_layers.len() > 1 {
                            actions.push(LayerAction::DuplicateMultiple(state.selected_layers.clone()));
                        } else {
                            actions.push(LayerAction::Duplicate(layer_id));
                        }
                    }

                    let can_delete = {
                        let sel = if state.selected_layers.len() > 1 {
                            &state.selected_layers
                        } else {
                            &vec![layer_id]
                        };
                        let any_locked = sel.iter().any(|id| {
                            sprite.get_layer(*id).map_or(false, |l| !l.common().editable)
                        });
                        let remaining_image_count = sprite.image_layer_count()
                            - sel.iter().filter(|id| matches!(sprite.get_layer(**id), Some(Layer::Image(_)))).count();
                        !any_locked && remaining_image_count >= 1
                    };
                    if ui.add_enabled(can_delete, egui::Button::new("Delete Layer")).clicked() {
                        if state.selected_layers.len() > 1 {
                            let deletable: Vec<LayerId> = state.selected_layers.iter()
                                .filter(|id| sprite.get_layer(**id).map_or(false, |l| l.common().editable))
                                .copied().collect();
                            actions.push(LayerAction::RemoveMultiple(deletable));
                        } else {
                            actions.push(LayerAction::Remove(layer_id));
                        }
                        state.selected_layers.clear();
                    }

                    if ui.add_enabled(
                        state.selected_layers.len() >= 2,
                        egui::Button::new("Group from Layers..."),
                    ).clicked() {
                        let group_count = sprite.layer_order().iter()
                            .filter(|id| matches!(sprite.get_layer(**id), Some(Layer::Group(_))))
                            .count();
                        state.group_dialog_name = format!("Group {}", group_count + 1);
                        state.group_dialog_open = true;
                    }

                    // Ungroup option for group layers
                    if is_group {
                        if ui.add_enabled(
                            has_children,
                            egui::Button::new("Ungroup"),
                        ).clicked() {
                            actions.push(LayerAction::UngroupLayers(layer_id));
                        }
                    }

                    // Rasterize — for text layers only
                    let is_text_layer = matches!(layer, Layer::Text(_));
                    if is_text_layer {
                        if ui.button("Rasterize").on_hover_text("Convert text to pixels (destructive)").clicked() {
                            actions.push(LayerAction::RasterizeTextLayer(layer_id));
                        }
                    }

                    // Reconnect / Change source + Convert to image — for Reference layers only
                    if let Layer::Reference(r) = layer {
                        let is_streaming = r.state == yoyopix_core::ReferenceState::Streaming;
                        let label = if is_streaming { "Change source…" } else { "Reconnect…" };
                        let tooltip = if is_streaming {
                            "Pick a different screen / window / tab to capture"
                        } else {
                            "Re-open the capture picker (previous stream ended)"
                        };
                        if ui.button(label).on_hover_text(tooltip).clicked() {
                            actions.push(LayerAction::ReconnectReferenceLayer(layer_id));
                        }
                        if ui.button("Convert to Image Layer")
                            .on_hover_text("Bake the current frame into a new pixel layer and remove the reference")
                            .clicked()
                        {
                            actions.push(LayerAction::ConvertReferenceToImage(layer_id));
                        }
                    }

                    // Convert To... submenu (not for groups or text layers)
                    if !is_group && !is_text_layer {
                        ui.menu_button("Convert To...", |ui| {
                            let is_bg = matches!(layer, Layer::Image(img) if img.is_background);
                            let is_image = matches!(layer, Layer::Image(_));
                            let is_tilemap = matches!(layer, Layer::Tilemap(_));

                            // Background — only for non-background image layers
                            if ui.add_enabled(is_image && !is_bg, egui::Button::new("Background")).clicked() {
                                actions.push(LayerAction::ConvertToBackground(layer_id));
                            }
                            // Layer — for background layers or tilemap layers
                            if ui.add_enabled(is_bg || is_tilemap, egui::Button::new("Layer")).clicked() {
                                actions.push(LayerAction::ConvertToLayer(layer_id));
                            }
                            // Tilemap — only for image layers (including background)
                            if ui.add_enabled(is_image, egui::Button::new("Tilemap")).clicked() {
                                actions.push(LayerAction::ConvertToTilemap(layer_id));
                            }
                        });
                    }

                    ui.separator();

                    if ui.button("Quick Export PNG").clicked() {
                        actions.push(LayerAction::QuickExportPng);
                    }
                    if ui.button("Export As...").clicked() {
                        actions.push(LayerAction::ExportAs);
                    }

                    ui.separator();

                    let can_merge_down = {
                        if let Some(parent_id) = sprite.find_parent(layer_id) {
                            if let Some(Layer::Group(parent)) = sprite.get_layer(parent_id) {
                                let pos = parent.children.iter().position(|&id| id == layer_id);
                                if let Some(p) = pos {
                                    if p > 0 {
                                        let below_id = parent.children[p - 1];
                                        matches!(sprite.get_layer(layer_id), Some(Layer::Image(_)))
                                            && matches!(sprite.get_layer(below_id), Some(Layer::Image(_)))
                                    } else {
                                        false
                                    }
                                } else {
                                    false
                                }
                            } else {
                                false
                            }
                        } else {
                            false
                        }
                    };
                    if ui.add_enabled(can_merge_down, egui::Button::new("Merge Down")).clicked() {
                        actions.push(LayerAction::MergeDown(layer_id));
                    }

                    let visible_count = sprite.layer_order().iter()
                        .filter(|id| sprite.get_layer(**id).map_or(false, |l| l.common().visible && matches!(l, Layer::Image(_))))
                        .count();
                    if ui.add_enabled(visible_count >= 2, egui::Button::new("Merge Visible")).clicked() {
                        actions.push(LayerAction::MergeVisible);
                    }

                    if ui.add_enabled(
                        sprite.image_layer_count() >= 2 || sprite.layer_order().iter().any(|id| matches!(sprite.get_layer(*id), Some(Layer::Group(_)))),
                        egui::Button::new("Flatten Image"),
                    ).clicked() {
                        actions.push(LayerAction::FlattenImage);
                    }

                });

                // ── Draw drop insertion line below this row ──
                if state.dragging {
                    if let Some(DragTarget::InsertAt { layer_id: target_id, above: false }) = state.drag_target {
                        if target_id == layer_id {
                            draw_insertion_line(ui, indent, panel_width);
                        }
                    }
                }
            }

            // ────────────────── DRAG HIT-TESTING (after render) ──────────────────
            if state.dragging {
                if let Some(src_id) = state.drag_source {
                    let pointer_pos = ui.input(|i| i.pointer.interact_pos());
                    if let Some(mouse_pos) = pointer_pos {
                        let mut new_target: Option<DragTarget> = None;
                        for row in &row_infos {
                            if row.layer_id == src_id {
                                continue;
                            }
                            if !row.rect.contains(mouse_pos) {
                                continue;
                            }
                            let is_valid_drop = !sprite.is_ancestor_of(src_id, row.layer_id);
                            if !is_valid_drop {
                                new_target = None;
                                break;
                            }

                            if row.is_group {
                                let row_third = row.rect.height() / 3.0;
                                if mouse_pos.y < row.rect.top() + row_third {
                                    new_target = Some(DragTarget::InsertAt { layer_id: row.layer_id, above: true });
                                } else if mouse_pos.y > row.rect.bottom() - row_third {
                                    new_target = Some(DragTarget::InsertAt { layer_id: row.layer_id, above: false });
                                } else {
                                    new_target = Some(DragTarget::OntoGroup(row.layer_id));
                                }
                            } else {
                                if mouse_pos.y < row.rect.center().y {
                                    new_target = Some(DragTarget::InsertAt { layer_id: row.layer_id, above: true });
                                } else {
                                    new_target = Some(DragTarget::InsertAt { layer_id: row.layer_id, above: false });
                                }
                            }
                            break;
                        }
                        state.drag_target = new_target;
                    }

                    // Complete drag on pointer release
                    let pointer_released = ui.input(|i| i.pointer.any_released());
                    if pointer_released {
                        if let Some(target) = state.drag_target {
                            match target {
                                DragTarget::OntoGroup(group_id) => {
                                    if let Some(Layer::Group(g)) = sprite.get_layer(group_id) {
                                        let pos = g.children.len();
                                        actions.push(LayerAction::MoveToGroup(src_id, group_id, pos));
                                    }
                                }
                                DragTarget::InsertAt { layer_id: target_id, above } => {
                                    let parent_id = sprite.find_parent(target_id)
                                        .unwrap_or(sprite.root_group_id());
                                    if let Some(Layer::Group(parent)) = sprite.get_layer(parent_id) {
                                        if let Some(pos) = parent.children.iter().position(|&id| id == target_id) {
                                            // "above" in display = later in children array
                                            let insert_pos = if above { pos + 1 } else { pos };
                                            actions.push(LayerAction::MoveToGroup(src_id, parent_id, insert_pos));
                                        }
                                    }
                                }
                            }
                        }
                        state.drag_source = None;
                        state.drag_target = None;
                        state.dragging = false;
                    }
                }

                ui.ctx().request_repaint();
            }
        });
    });

    actions
}

/// Draw a horizontal insertion line indicator for drag-and-drop.
fn draw_insertion_line(ui: &mut egui::Ui, indent: f32, width: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 2.0), egui::Sense::hover());
    let paint_rect = egui::Rect::from_min_max(
        egui::pos2(rect.left() + indent, rect.top()),
        rect.right_bottom(),
    );
    ui.painter().rect_filled(paint_rect, 0.0, DROP_LINE_COLOR);
}

/// Show the "New Group from Layers" dialog. Returns actions if dialog completed.
pub fn show_group_from_layers_dialog(
    ctx: &egui::Context,
    state: &mut LayerPanelState,
) -> Vec<LayerAction> {
    let mut actions = Vec::new();

    if !state.group_dialog_open { return actions; }

    let mut open = state.group_dialog_open;
    egui::Window::new("New Group from Layers")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label("Name:");
                ui.text_edit_singleline(&mut state.group_dialog_name);
            });

            ui.add_space(8.0);

            ui.horizontal(|ui| {
                if ui.button("OK").clicked() {
                    let name = state.group_dialog_name.clone();
                    let layers = state.selected_layers.clone();
                    if !layers.is_empty() {
                        actions.push(LayerAction::GroupFromLayers(layers, name));
                    }
                    state.group_dialog_open = false;
                }
                if ui.button("Cancel").clicked() {
                    state.group_dialog_open = false;
                }
            });
        });
    state.group_dialog_open = open;

    actions
}

/// Draw the layer action toolbar. Returns a list of actions to process.
/// Rendered separately so it can be anchored at the bottom of the right panel.
pub fn layer_action_toolbar(ui: &mut egui::Ui, sprite: &Sprite, state: &mut LayerPanelState) -> Vec<LayerAction> {
    let mut actions = Vec::new();

    ui.horizontal(|ui| {
        if ui.small_button("Grp").on_hover_text("New group").clicked() {
            actions.push(LayerAction::AddGroup);
        }
        if ui.small_button("+").on_hover_text("New layer").clicked() {
            actions.push(LayerAction::Add);
        }
        if ui.small_button("T+").on_hover_text("New tilemap layer").clicked() {
            actions.push(LayerAction::AddTilemap);
        }
        if let Some(active_id) = sprite.active_layer_id() {
            if ui.small_button("Dup").on_hover_text("Duplicate layer").clicked() {
                if state.selected_layers.len() > 1 {
                    actions.push(LayerAction::DuplicateMultiple(state.selected_layers.clone()));
                } else {
                    actions.push(LayerAction::Duplicate(active_id));
                }
            }
            if ui.small_button("Up").on_hover_text("Move up").clicked() {
                actions.push(LayerAction::MoveUp(active_id));
            }
            if ui.small_button("Dn").on_hover_text("Move down").clicked() {
                actions.push(LayerAction::MoveDown(active_id));
            }
            let deletable: Vec<LayerId> = if state.selected_layers.len() > 1 {
                state.selected_layers.iter()
                    .filter(|id| sprite.get_layer(**id).map_or(false, |l| l.common().editable))
                    .copied().collect()
            } else {
                let is_locked = sprite.get_layer(active_id).map_or(false, |l| !l.common().editable);
                if is_locked { Vec::new() } else { vec![active_id] }
            };
            let can_delete = !deletable.is_empty()
                && (sprite.image_layer_count() > deletable.iter().filter(|id| matches!(sprite.get_layer(**id), Some(Layer::Image(_)))).count());
            if ui.add_enabled(can_delete, egui::Button::new("Del").small())
                .on_hover_text("Delete layer")
                .clicked()
            {
                if deletable.len() > 1 {
                    actions.push(LayerAction::RemoveMultiple(deletable));
                } else if let Some(&id) = deletable.first() {
                    actions.push(LayerAction::Remove(id));
                }
                state.selected_layers.clear();
            }
        }
    });

    actions
}

fn blend_mode_name(mode: BlendMode) -> &'static str {
    match mode {
        BlendMode::Normal => "Normal",
        BlendMode::Multiply => "Multiply",
        BlendMode::Screen => "Screen",
        BlendMode::Overlay => "Overlay",
        BlendMode::Darken => "Darken",
        BlendMode::Lighten => "Lighten",
        BlendMode::ColorDodge => "Color Dodge",
        BlendMode::ColorBurn => "Color Burn",
        BlendMode::HardLight => "Hard Light",
        BlendMode::SoftLight => "Soft Light",
        BlendMode::Difference => "Difference",
        BlendMode::Exclusion => "Exclusion",
        BlendMode::HslHue => "Hue",
        BlendMode::HslSaturation => "Saturation",
        BlendMode::HslColor => "Color",
        BlendMode::HslLuminosity => "Luminosity",
        BlendMode::Addition => "Addition",
        BlendMode::Subtract => "Subtract",
        BlendMode::Divide => "Divide",
    }
}

fn all_blend_modes() -> Vec<BlendMode> {
    vec![
        BlendMode::Normal,
        BlendMode::Multiply,
        BlendMode::Screen,
        BlendMode::Overlay,
        BlendMode::Darken,
        BlendMode::Lighten,
        BlendMode::ColorDodge,
        BlendMode::ColorBurn,
        BlendMode::HardLight,
        BlendMode::SoftLight,
        BlendMode::Difference,
        BlendMode::Exclusion,
        BlendMode::HslHue,
        BlendMode::HslSaturation,
        BlendMode::HslColor,
        BlendMode::HslLuminosity,
        BlendMode::Addition,
        BlendMode::Subtract,
        BlendMode::Divide,
    ]
}
