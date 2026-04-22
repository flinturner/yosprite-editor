use std::collections::HashSet;
use egui;
use yoyopix_core::{FrameIndex, LayerId, Sprite, Layer, TagId, TagColor, TagDirection};

// ────────────────────────────── Types ──────────────────────────────

/// A cel coordinate in the timeline grid.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct CelCoord {
    pub layer_id: LayerId,
    pub frame: FrameIndex,
}

/// The set of selected cels in the timeline.
#[derive(Clone, Debug, Default)]
pub struct CelSelection {
    /// The anchor point for shift-extend operations.
    pub anchor: Option<CelCoord>,
    /// All selected cel coordinates.
    pub selected: HashSet<CelCoord>,
}

impl CelSelection {
    pub fn clear(&mut self) {
        self.selected.clear();
        self.anchor = None;
    }

    pub fn select_single(&mut self, coord: CelCoord) {
        self.selected.clear();
        self.selected.insert(coord);
        self.anchor = Some(coord);
    }

    pub fn contains(&self, coord: &CelCoord) -> bool {
        self.selected.contains(coord)
    }

    pub fn is_empty(&self) -> bool {
        self.selected.is_empty()
    }

    /// Select a rectangular range of cels given the visible layer order.
    pub fn select_rect(&mut self, from: CelCoord, to: CelCoord, visible_layers: &[LayerId]) {
        self.selected.clear();
        let from_idx = visible_layers.iter().position(|&id| id == from.layer_id);
        let to_idx = visible_layers.iter().position(|&id| id == to.layer_id);
        if let (Some(a), Some(b)) = (from_idx, to_idx) {
            let (min_l, max_l) = (a.min(b), a.max(b));
            let (min_f, max_f) = (from.frame.min(to.frame), from.frame.max(to.frame));
            for li in min_l..=max_l {
                for f in min_f..=max_f {
                    self.selected.insert(CelCoord { layer_id: visible_layers[li], frame: f });
                }
            }
        }
        self.anchor = Some(from);
    }

    /// Select entire columns (all layers) for a frame range.
    pub fn select_frame_range(
        &mut self,
        from_frame: FrameIndex,
        to_frame: FrameIndex,
        all_layers: &[LayerId],
    ) {
        self.selected.clear();
        let (min_f, max_f) = (from_frame.min(to_frame), from_frame.max(to_frame));
        for &lid in all_layers {
            for f in min_f..=max_f {
                self.selected.insert(CelCoord { layer_id: lid, frame: f });
            }
        }
        if let Some(&first_layer) = all_layers.first() {
            self.anchor = Some(CelCoord { layer_id: first_layer, frame: from_frame });
        }
    }

    /// Select entire rows (all frames) for a layer range.
    pub fn select_layer_range(
        &mut self,
        from_layer: LayerId,
        to_layer: LayerId,
        visible_layers: &[LayerId],
        num_frames: u32,
    ) {
        self.selected.clear();
        let from_idx = visible_layers.iter().position(|&id| id == from_layer);
        let to_idx = visible_layers.iter().position(|&id| id == to_layer);
        if let (Some(a), Some(b)) = (from_idx, to_idx) {
            let (min_l, max_l) = (a.min(b), a.max(b));
            for li in min_l..=max_l {
                for f in 0..num_frames {
                    self.selected.insert(CelCoord { layer_id: visible_layers[li], frame: f });
                }
            }
        }
        self.anchor = Some(CelCoord { layer_id: from_layer, frame: 0 });
    }

    /// Extend selection from anchor to the given coord (rectangular range).
    pub fn extend_to(&mut self, to: CelCoord, visible_layers: &[LayerId]) {
        if let Some(anchor) = self.anchor {
            self.select_rect(anchor, to, visible_layers);
        } else {
            self.select_single(to);
        }
    }

    /// Toggle a single cel in or out of the selection.
    pub fn toggle(&mut self, coord: CelCoord) {
        if self.selected.contains(&coord) {
            self.selected.remove(&coord);
        } else {
            self.selected.insert(coord);
        }
        self.anchor = Some(coord);
    }
}

/// What kind of drag-select is currently active.
#[derive(Clone, Copy, PartialEq, Default)]
enum DragSelectMode {
    #[default]
    None,
    /// Rectangular cel selection in the grid.
    Cels,
    /// Column selection from the frame header row.
    FrameHeaders,
    /// Row selection from the layer name column.
    LayerNames,
}

/// Tracks how the current selection was made, so Delete can behave differently.
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub enum SelectionSource {
    /// Selected individual cels in the grid (Delete = clear cels).
    #[default]
    Cels,
    /// Selected via frame headers (Delete = remove entire frames).
    FrameHeaders,
    /// Selected via layer names (Delete = clear cels).
    LayerNames,
}

/// Transient interaction state for the timeline panel (per-document).
pub struct TimelinePanelState {
    pub cel_selection: CelSelection,
    /// How the current selection was made (determines Delete behavior).
    pub selection_source: SelectionSource,
    // Drag-select state
    drag_select_mode: DragSelectMode,
    drag_select_origin: Option<CelCoord>,
    drag_header_start_frame: Option<FrameIndex>,
    drag_name_start_layer: Option<LayerId>,
    // Drag-move state (moving/duplicating selected cels)
    drag_moving: bool,
    drag_move_start_pos: Option<egui::Pos2>,
    drag_move_duplicate: bool,
    /// Tag Properties dialog state (None = closed).
    pub tag_dialog: Option<TagDialogState>,
    /// Snapshot of the tag that was right-clicked (frozen at click time so the
    /// context-menu content doesn't shift as the pointer moves).
    tag_context_hit: Option<TagContextHit>,
    /// Snapshot of the cel context state when right-clicked.
    cel_context_hit: Option<CelContextHit>,
    /// Coords of the last-copied cels, for dashed-border visual feedback.
    pub copied_cel_coords: HashSet<CelCoord>,
    /// Whether the document's cel clipboard is populated (set by app.rs before timeline_panel call).
    pub has_cel_clipboard: bool,
}

/// Frozen snapshot of right-click state for cel context menu.
#[derive(Clone)]
struct CelContextHit {
    /// Selection contains at least one non-empty cel.
    has_content: bool,
    /// Selection contains at least one linked cel.
    has_linked: bool,
    /// At least one layer has 2+ frames selected (link is possible).
    can_link: bool,
    /// Cel clipboard is populated (paste is possible).
    has_clipboard: bool,
}

/// Frozen snapshot of a right-click target in the tag bar.
#[derive(Clone)]
enum TagContextHit {
    /// Right-clicked on a specific tag.
    Tag {
        id: TagId,
        name: String,
        from_frame: FrameIndex,
        to_frame: FrameIndex,
        direction: TagDirection,
        color: TagColor,
    },
    /// Right-clicked on empty space in the tag bar.
    Empty,
}

impl Default for TimelinePanelState {
    fn default() -> Self {
        Self {
            cel_selection: CelSelection::default(),
            selection_source: SelectionSource::default(),
            drag_select_mode: DragSelectMode::None,
            drag_select_origin: None,
            drag_header_start_frame: None,
            drag_name_start_layer: None,
            drag_moving: false,
            drag_move_start_pos: None,
            drag_move_duplicate: false,
            tag_dialog: None,
            tag_context_hit: None,
            cel_context_hit: None,
            copied_cel_coords: HashSet::new(),
            has_cel_clipboard: false,
        }
    }
}

/// Stored rect + coordinate for a rendered cel cell, used for pointer hit-testing.
struct CelInfo {
    coord: CelCoord,
    rect: egui::Rect,
}

/// Stored rect + frame for a rendered header cell.
struct HeaderInfo {
    frame: FrameIndex,
    rect: egui::Rect,
}

/// Stored rect + layer_id for a rendered layer name cell.
struct LayerNameInfo {
    layer_id: LayerId,
    rect: egui::Rect,
}

/// Actions from the timeline panel back to the app.
pub enum TimelineAction {
    SelectFrame(FrameIndex),
    SelectLayerFrame(LayerId, FrameIndex),
    AddFrame,
    DuplicateFrame(FrameIndex),
    RemoveFrame(FrameIndex),
    RemoveFrames(Vec<FrameIndex>),
    // Tag actions
    AddTag(String, FrameIndex, FrameIndex, TagDirection, TagColor),
    RemoveTag(TagId),
    RenameTag(TagId, String),
    SetTagColor(TagId, TagColor),
    SetTagDirection(TagId, TagDirection),
    /// Update all editable properties of a tag at once.
    UpdateTag {
        id: TagId,
        name: String,
        from_frame: FrameIndex,
        to_frame: FrameIndex,
        direction: TagDirection,
        color: TagColor,
    },
    // Cel move/duplicate
    MoveCels {
        source_cels: Vec<CelCoord>,
        delta_layer: i32,
        delta_frame: i32,
        duplicate: bool,
    },
    // Cel context menu actions
    DeleteCels,
    LinkCels,
    UnlinkCels,
    CopyCels,
    CutCels,
    PasteCels,
}

// ────────────────────────────── Tag Dialog ──────────────────────────────

/// State for the Tag Properties dialog.
pub struct TagDialogState {
    /// None = creating a new tag, Some = editing existing.
    pub tag_id: Option<TagId>,
    pub name: String,
    /// 1-indexed frame number for display.
    pub from_frame: u32,
    /// 1-indexed frame number for display.
    pub to_frame: u32,
    pub direction: TagDirection,
    pub color: TagColor,
}

// ────────────────────────────── Helpers ──────────────────────────────

/// Find which cel the pointer is over, given the collected cel rects.
fn hit_test_cel(pos: egui::Pos2, cel_infos: &[CelInfo]) -> Option<CelCoord> {
    cel_infos.iter().find(|ci| ci.rect.contains(pos)).map(|ci| ci.coord)
}

/// Find which frame header the pointer is over.
fn hit_test_header(pos: egui::Pos2, header_infos: &[HeaderInfo]) -> Option<FrameIndex> {
    header_infos.iter().find(|hi| hi.rect.contains(pos)).map(|hi| hi.frame)
}

/// Find which layer name the pointer is over.
fn hit_test_layer_name(pos: egui::Pos2, name_infos: &[LayerNameInfo]) -> Option<LayerId> {
    name_infos.iter().find(|ni| ni.rect.contains(pos)).map(|ni| ni.layer_id)
}

// ────────────────────────────── Panel ──────────────────────────────

/// Draw the timeline panel at the bottom. Returns actions to process.
pub fn timeline_panel(
    ui: &mut egui::Ui,
    sprite: &Sprite,
    state: &mut TimelinePanelState,
) -> Vec<TimelineAction> {
    let mut actions = Vec::new();
    let active_frame = sprite.active_frame();
    let active_layer = sprite.active_layer_id();
    let num_frames = sprite.num_frames();
    let children = sprite.root_children();

    // Visible layers in display order (top layer first, matching row rendering order).
    let visible_layers: Vec<LayerId> = children.iter().rev().copied().collect();

    // Collect rects for hit-testing during drag operations.
    // Declared outside closures so they're accessible in post-render drag handling.
    let mut cel_infos: Vec<CelInfo> = Vec::new();
    let mut header_infos: Vec<HeaderInfo> = Vec::new();
    let mut layer_name_infos: Vec<LayerNameInfo> = Vec::new();

    ui.vertical(|ui| {
        // Frame controls
        ui.horizontal(|ui| {
            ui.heading("Timeline");
            ui.separator();

            // Frame navigation
            if ui.small_button("◀").on_hover_text("Previous frame").clicked() {
                if active_frame > 0 {
                    actions.push(TimelineAction::SelectFrame(active_frame - 1));
                }
            }

            ui.label(format!("Frame {}/{}", active_frame + 1, num_frames));

            if ui.small_button("▶").on_hover_text("Next frame").clicked() {
                if active_frame + 1 < num_frames {
                    actions.push(TimelineAction::SelectFrame(active_frame + 1));
                }
            }

            ui.separator();

            if ui.small_button("+ Frame").on_hover_text("Add frame").clicked() {
                actions.push(TimelineAction::AddFrame);
            }
            if ui.small_button("Dup").on_hover_text("Duplicate frame").clicked() {
                actions.push(TimelineAction::DuplicateFrame(active_frame));
            }
            if num_frames > 1 {
                if ui.small_button("Del").on_hover_text("Delete frame").clicked() {
                    actions.push(TimelineAction::RemoveFrame(active_frame));
                }
            }

        });

        ui.separator();

        // Grid: layers (rows, top = highest layer) × frames (columns)
        let cell_w = 28.0;
        let cell_h = 22.0;
        let label_w = 90.0;

        egui::ScrollArea::both().id_salt("timeline_grid").auto_shrink([false, false]).show(ui, |ui| {
            // ── Tag bar with bracket-style rendering + vertical lane stacking ──
            let tags = sprite.tags();
            let lane_h = 18.0_f32;
            let bracket_thickness = 1.5_f32;

            // Assign each tag to a vertical lane to avoid overlaps.
            // Sort by from_frame, then greedily place into the lowest free lane.
            let mut sorted_indices: Vec<usize> = (0..tags.len()).collect();
            sorted_indices.sort_by_key(|&i| tags[i].from_frame);

            // lane_ends[lane] = end_frame of the last tag placed in that lane
            let mut lane_ends: Vec<Option<FrameIndex>> = Vec::new();
            let mut tag_lanes: Vec<usize> = vec![0; tags.len()];
            for &idx in &sorted_indices {
                let tag = &tags[idx];
                let mut placed = false;
                for (lane, end) in lane_ends.iter_mut().enumerate() {
                    let free = match *end {
                        Some(e) => tag.from_frame > e,
                        None => true,
                    };
                    if free {
                        *end = Some(tag.to_frame);
                        tag_lanes[idx] = lane;
                        placed = true;
                        break;
                    }
                }
                if !placed {
                    tag_lanes[idx] = lane_ends.len();
                    lane_ends.push(Some(tag.to_frame));
                }
            }

            let num_lanes = lane_ends.len().max(1);
            let tag_area_h = (num_lanes as f32) * lane_h;

            ui.horizontal(|ui| {
                // Label cell
                let (label_rect, _) = ui.allocate_exact_size(
                    egui::vec2(label_w, tag_area_h),
                    egui::Sense::hover(),
                );
                ui.painter().rect_filled(label_rect, 0.0, egui::Color32::from_gray(45));
                ui.painter().text(
                    egui::pos2(label_rect.left() + 4.0, label_rect.top() + lane_h * 0.5),
                    egui::Align2::LEFT_CENTER,
                    "Tags",
                    egui::FontId::proportional(10.0),
                    egui::Color32::from_gray(160),
                );

                // The header row below allocates N individual cells with item_spacing
                // between them. We must match that total width exactly so tag brackets
                // line up with frame columns.
                let spacing = ui.spacing().item_spacing.x;
                let stride = cell_w + spacing; // distance from one cell's left edge to the next
                let total_w = if num_frames > 0 {
                    (num_frames as f32 - 1.0) * stride + cell_w
                } else {
                    0.0
                };
                // Allocate the full grid area for tags so we can paint + interact.
                let (grid_rect, grid_response) = ui.allocate_exact_size(
                    egui::vec2(total_w, tag_area_h),
                    egui::Sense::click(),
                );
                let start_x = grid_rect.left();
                let top_y = grid_rect.top();
                let painter = ui.painter();

                // Draw a subtle background for the tag area
                painter.rect_filled(grid_rect, 0.0, egui::Color32::from_gray(35));

                // Draw each tag as a bracket
                for (idx, tag) in tags.iter().enumerate() {
                    let lane = tag_lanes[idx];
                    let from_x = start_x + (tag.from_frame as f32) * stride;
                    let to_x = start_x + (tag.to_frame as f32) * stride + cell_w;
                    // Lanes are drawn top-down (lane 0 = bottom, highest lane = top)
                    // so that wider/outer tags stack above
                    let lane_top = top_y + ((num_lanes - 1 - lane) as f32) * lane_h;
                    let lane_bottom = lane_top + lane_h;

                    let rgb = tag.color.to_rgb();
                    let tag_color = egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                    let dark_color = egui::Color32::from_rgb(
                        (rgb[0] as f32 * 0.5) as u8,
                        (rgb[1] as f32 * 0.5) as u8,
                        (rgb[2] as f32 * 0.5) as u8,
                    );
                    let stroke = egui::Stroke::new(bracket_thickness, tag_color);

                    // Fill: subtle colored background inside the bracket
                    let inner_rect = egui::Rect::from_min_max(
                        egui::pos2(from_x, lane_top + 2.0),
                        egui::pos2(to_x, lane_bottom - 1.0),
                    );
                    painter.rect_filled(inner_rect, 2.0, dark_color);

                    // Bracket: top horizontal line
                    painter.line_segment(
                        [egui::pos2(from_x, lane_top + 2.0), egui::pos2(to_x, lane_top + 2.0)],
                        stroke,
                    );
                    // Left vertical [ leg
                    painter.line_segment(
                        [egui::pos2(from_x, lane_top + 2.0), egui::pos2(from_x, lane_bottom - 1.0)],
                        stroke,
                    );
                    // Right vertical ] leg
                    painter.line_segment(
                        [egui::pos2(to_x, lane_top + 2.0), egui::pos2(to_x, lane_bottom - 1.0)],
                        stroke,
                    );

                    // Tag name text centered in bracket
                    let text = format!("{} {}", tag.name, tag.direction.symbol());
                    let text_center = egui::pos2(
                        (from_x + to_x) * 0.5,
                        (lane_top + lane_bottom) * 0.5,
                    );
                    painter.text(
                        text_center,
                        egui::Align2::CENTER_CENTER,
                        text,
                        egui::FontId::proportional(9.0),
                        egui::Color32::WHITE,
                    );
                }

                // ── Tag bar interactions: left-click opens edit, right-click context menu ──
                // Check which tag (if any) was clicked
                if let Some(pos) = grid_response.interact_pointer_pos() {
                    for (idx, tag) in tags.iter().enumerate() {
                        let lane = tag_lanes[idx];
                        let from_x = start_x + (tag.from_frame as f32) * stride;
                        let to_x = start_x + (tag.to_frame as f32) * stride + cell_w;
                        let lane_top = top_y + ((num_lanes - 1 - lane) as f32) * lane_h;
                        let lane_bottom = lane_top + lane_h;
                        let tag_rect = egui::Rect::from_min_max(
                            egui::pos2(from_x, lane_top),
                            egui::pos2(to_x, lane_bottom),
                        );
                        if tag_rect.contains(pos) && grid_response.clicked() {
                            // Left-click on a tag → open Tag Properties dialog
                            state.tag_dialog = Some(TagDialogState {
                                tag_id: Some(tag.id),
                                name: tag.name.clone(),
                                from_frame: tag.from_frame + 1,
                                to_frame: tag.to_frame + 1,
                                direction: tag.direction,
                                color: tag.color,
                            });
                            break;
                        }
                    }
                }

                // ── Right-click: snapshot the target at click time ──
                // secondary_clicked() is only true on the frame of the right-click,
                // so we freeze the hit-test result into state once and reuse it for
                // as long as the context menu stays open.
                if grid_response.secondary_clicked() {
                    let click_pos = ui.input(|i| i.pointer.interact_pos()).unwrap_or_default();
                    let mut found = false;
                    for (idx, tag) in tags.iter().enumerate() {
                        let lane = tag_lanes[idx];
                        let from_x = start_x + (tag.from_frame as f32) * stride;
                        let to_x = start_x + (tag.to_frame as f32) * stride + cell_w;
                        let lane_top = top_y + ((num_lanes - 1 - lane) as f32) * lane_h;
                        let lane_bottom = lane_top + lane_h;
                        let tag_rect = egui::Rect::from_min_max(
                            egui::pos2(from_x, lane_top),
                            egui::pos2(to_x, lane_bottom),
                        );
                        if tag_rect.contains(click_pos) {
                            state.tag_context_hit = Some(TagContextHit::Tag {
                                id: tag.id,
                                name: tag.name.clone(),
                                from_frame: tag.from_frame,
                                to_frame: tag.to_frame,
                                direction: tag.direction,
                                color: tag.color,
                            });
                            found = true;
                            break;
                        }
                    }
                    if !found {
                        state.tag_context_hit = Some(TagContextHit::Empty);
                    }
                }

                // The context_menu closure reads from the frozen snapshot.
                let frozen_hit = state.tag_context_hit.clone();
                let sel_source_ctx = state.selection_source;
                let sel_empty_ctx = state.cel_selection.is_empty();
                let sel_frames_ctx: Vec<FrameIndex> = state.cel_selection.selected.iter().map(|c| c.frame).collect();
                let tag_count_ctx = tags.len();

                grid_response.context_menu(|ui| {
                    match &frozen_hit {
                        Some(TagContextHit::Tag { id, name, from_frame, to_frame, direction, color }) => {
                            ui.label(egui::RichText::new(format!("Tag: {}", name)).strong());
                            ui.separator();
                            if ui.button("Tag Properties...").clicked() {
                                state.tag_dialog = Some(TagDialogState {
                                    tag_id: Some(*id),
                                    name: name.clone(),
                                    from_frame: from_frame + 1,
                                    to_frame: to_frame + 1,
                                    direction: *direction,
                                    color: *color,
                                });
                                state.tag_context_hit = None;
                            }
                            if ui.button("Delete Tag").clicked() {
                                actions.push(TimelineAction::RemoveTag(*id));
                                state.tag_context_hit = None;
                            }
                        }
                        Some(TagContextHit::Empty) | None => {
                            ui.label(egui::RichText::new("Tags").strong());
                            ui.separator();
                            if ui.button("New Tag...").clicked() {
                                let (tag_from, tag_to) = if sel_source_ctx == SelectionSource::FrameHeaders
                                    && !sel_empty_ctx
                                {
                                    let min_f = sel_frames_ctx.iter().copied().min().unwrap_or(active_frame);
                                    let max_f = sel_frames_ctx.iter().copied().max().unwrap_or(active_frame);
                                    (min_f, max_f)
                                } else {
                                    (active_frame, active_frame)
                                };
                                state.tag_dialog = Some(TagDialogState {
                                    tag_id: None,
                                    name: format!("Tag {}", tag_count_ctx + 1),
                                    from_frame: tag_from + 1,
                                    to_frame: tag_to + 1,
                                    direction: TagDirection::default(),
                                    color: TagColor::default(),
                                });
                                state.tag_context_hit = None;
                            }
                        }
                    }
                });
            });

            // Collect which frames are in the selection (for header highlighting).
            let selected_frames: HashSet<FrameIndex> = if state.selection_source == SelectionSource::FrameHeaders {
                state.cel_selection.selected.iter().map(|c| c.frame).collect()
            } else {
                HashSet::new()
            };

            // Header row: frame numbers
            ui.horizontal(|ui| {
                ui.allocate_space(egui::vec2(label_w, cell_h));

                for f in 0..num_frames {
                    let (rect, response) = ui.allocate_exact_size(
                        egui::vec2(cell_w, cell_h),
                        egui::Sense::click_and_drag(),
                    );

                    header_infos.push(HeaderInfo { frame: f, rect });

                    let is_active_frame = f == active_frame;
                    let is_frame_selected = selected_frames.contains(&f);
                    let bg = if is_frame_selected {
                        // Brighter highlight for frame-header-selected frames
                        egui::Color32::from_rgba_premultiplied(80, 140, 220, 255)
                    } else if is_active_frame {
                        ui.visuals().selection.bg_fill
                    } else {
                        egui::Color32::from_gray(60)
                    };
                    ui.painter().rect_filled(rect, 2.0, bg);
                    ui.painter().rect_stroke(rect, 2.0, egui::Stroke::new(0.5, egui::Color32::from_gray(80)), egui::StrokeKind::Outside);

                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        format!("{}", f + 1),
                        egui::FontId::proportional(10.0),
                        egui::Color32::WHITE,
                    );

                    // Click: select column. Drag-start: begin header drag.
                    if response.drag_started() {
                        state.drag_select_mode = DragSelectMode::FrameHeaders;
                        state.drag_header_start_frame = Some(f);
                        state.selection_source = SelectionSource::FrameHeaders;
                        state.cel_selection.select_frame_range(f, f, &visible_layers);
                        actions.push(TimelineAction::SelectFrame(f));
                    } else if response.clicked() {
                        state.selection_source = SelectionSource::FrameHeaders;
                        let (shift, ctrl) = ui.input(|i| (i.modifiers.shift, i.modifiers.ctrl || i.modifiers.command));
                        if shift {
                            // Extend from anchor frame
                            if let Some(anchor) = state.cel_selection.anchor {
                                state.cel_selection.select_frame_range(anchor.frame, f, &visible_layers);
                            } else {
                                state.cel_selection.select_frame_range(f, f, &visible_layers);
                            }
                        } else if ctrl {
                            // Toggle entire column
                            for &lid in &visible_layers {
                                state.cel_selection.toggle(CelCoord { layer_id: lid, frame: f });
                            }
                        } else {
                            state.cel_selection.select_frame_range(f, f, &visible_layers);
                        }
                        actions.push(TimelineAction::SelectFrame(f));
                    }

                    // Right-click context menu on frame header
                    let sel_source = state.selection_source;
                    let sel_empty = state.cel_selection.is_empty();
                    let sel_frames: Vec<FrameIndex> = state.cel_selection.selected.iter().map(|c| c.frame).collect();
                    response.context_menu(|ui| {
                        ui.set_min_width(200.0);
                        if ui.button("Frame Properties...          P").clicked() {
                            // Placeholder for future
                        }
                        if ui.button("New Frame                Alt+N").clicked() {
                            actions.push(TimelineAction::AddFrame);
                        }
                        if ui.button("New Empty Frame          Alt+B").clicked() {
                            actions.push(TimelineAction::AddFrame);
                        }
                        ui.separator();
                        if ui.button("New Tag").clicked() {
                            let (tag_from, tag_to) = if sel_source == SelectionSource::FrameHeaders && !sel_empty {
                                let min_f = sel_frames.iter().copied().min().unwrap_or(f);
                                let max_f = sel_frames.iter().copied().max().unwrap_or(f);
                                (min_f, max_f)
                            } else {
                                (f, f)
                            };
                            let tag_count = sprite.tags().len();
                            state.tag_dialog = Some(TagDialogState {
                                tag_id: None,
                                name: format!("Tag {}", tag_count + 1),
                                from_frame: tag_from + 1,
                                to_frame: tag_to + 1,
                                direction: TagDirection::default(),
                                color: TagColor::default(),
                            });
                        }
                        ui.separator();
                        let can_delete = num_frames > 1;
                        if ui.add_enabled(can_delete, egui::Button::new("Delete Frame             Alt+C")).clicked() {
                            actions.push(TimelineAction::RemoveFrame(f));
                        }
                        ui.separator();
                        if ui.button("Set Loop Section              F2").clicked() {
                            // Placeholder
                        }
                        if ui.button("Reverse Frames          Alt+I").clicked() {
                            // Placeholder
                        }
                    });
                }
            });

            // Pre-compute linked cel ranges per layer for visual rendering.
            // Map: layer_id -> list of (start_frame, end_frame) for consecutive linked runs.
            let mut linked_ranges: std::collections::HashMap<LayerId, Vec<(FrameIndex, FrameIndex)>> = std::collections::HashMap::new();
            for &lid in children.iter().rev() {
                if let Some(Layer::Image(img_layer)) = sprite.get_layer(lid) {
                    // Group cels by Arc pointer identity.
                    let mut ptr_groups: Vec<(*const std::sync::RwLock<yoyopix_core::Image>, Vec<FrameIndex>)> = Vec::new();
                    for (&frame, cel) in &img_layer.cels {
                        let ptr = std::sync::Arc::as_ptr(&cel.image);
                        if let Some(entry) = ptr_groups.iter_mut().find(|(p, _)| *p == ptr) {
                            entry.1.push(frame);
                        } else {
                            ptr_groups.push((ptr, vec![frame]));
                        }
                    }
                    let mut ranges = Vec::new();
                    for (_, mut frames) in ptr_groups {
                        if frames.len() < 2 { continue; }
                        frames.sort_unstable();
                        // Split into consecutive runs.
                        let mut start = frames[0];
                        let mut end = frames[0];
                        for &f in &frames[1..] {
                            if f == end + 1 {
                                end = f;
                            } else {
                                ranges.push((start, end));
                                start = f;
                                end = f;
                            }
                        }
                        ranges.push((start, end));
                    }
                    if !ranges.is_empty() {
                        linked_ranges.insert(lid, ranges);
                    }
                }
            }

            // Layer rows (top layer first)
            for &layer_id in children.iter().rev() {
                let layer = match sprite.get_layer(layer_id) {
                    Some(l) => l,
                    None => continue,
                };
                let common = layer.common();
                let is_active_layer = active_layer == Some(layer_id);

                ui.horizontal(|ui| {
                    // Layer name label
                    let (name_rect, name_response) = ui.allocate_exact_size(
                        egui::vec2(label_w, cell_h),
                        egui::Sense::click_and_drag(),
                    );

                    layer_name_infos.push(LayerNameInfo { layer_id, rect: name_rect });

                    let name_bg = if is_active_layer {
                        ui.visuals().selection.bg_fill.linear_multiply(0.5)
                    } else {
                        egui::Color32::from_gray(50)
                    };
                    ui.painter().rect_filled(name_rect, 0.0, name_bg);

                    let name_color = if common.visible {
                        egui::Color32::WHITE
                    } else {
                        egui::Color32::from_gray(120)
                    };
                    ui.painter().text(
                        egui::pos2(name_rect.left() + 4.0, name_rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        &common.name,
                        egui::FontId::proportional(11.0),
                        name_color,
                    );

                    // Click: select row. Drag-start: begin layer name drag.
                    if name_response.drag_started() {
                        state.drag_select_mode = DragSelectMode::LayerNames;
                        state.drag_name_start_layer = Some(layer_id);
                        state.selection_source = SelectionSource::LayerNames;
                        state.cel_selection.select_layer_range(layer_id, layer_id, &visible_layers, num_frames);
                        actions.push(TimelineAction::SelectLayerFrame(layer_id, active_frame));
                    } else if name_response.clicked() {
                        state.selection_source = SelectionSource::LayerNames;
                        let (shift, ctrl) = ui.input(|i| (i.modifiers.shift, i.modifiers.ctrl || i.modifiers.command));
                        if shift {
                            if let Some(anchor) = state.cel_selection.anchor {
                                state.cel_selection.select_layer_range(anchor.layer_id, layer_id, &visible_layers, num_frames);
                            } else {
                                state.cel_selection.select_layer_range(layer_id, layer_id, &visible_layers, num_frames);
                            }
                        } else if ctrl {
                            // Toggle entire row
                            for f in 0..num_frames {
                                state.cel_selection.toggle(CelCoord { layer_id, frame: f });
                            }
                        } else {
                            state.cel_selection.select_layer_range(layer_id, layer_id, &visible_layers, num_frames);
                        }
                        actions.push(TimelineAction::SelectLayerFrame(layer_id, active_frame));
                    }

                    // Cel cells
                    for f in 0..num_frames {
                        let has_cel = matches!(layer, Layer::Image(_))
                            && sprite.get_cel(layer_id, f)
                                .map(|cel| !cel.image.read().unwrap().is_empty())
                                .unwrap_or(false);

                        let (rect, response) = ui.allocate_exact_size(
                            egui::vec2(cell_w, cell_h),
                            egui::Sense::click_and_drag(),
                        );

                        let coord = CelCoord { layer_id, frame: f };
                        cel_infos.push(CelInfo { coord, rect });

                        let is_selected = state.cel_selection.contains(&coord);

                        let bg = if is_selected {
                            ui.visuals().selection.bg_fill
                        } else if f == active_frame {
                            egui::Color32::from_gray(55)
                        } else if is_active_layer {
                            egui::Color32::from_gray(48)
                        } else {
                            egui::Color32::from_gray(40)
                        };

                        ui.painter().rect_filled(rect, 1.0, bg);
                        ui.painter().rect_stroke(rect, 1.0, egui::Stroke::new(0.5, egui::Color32::from_gray(70)), egui::StrokeKind::Outside);

                        // Draw cel content indicator: linked bar or single dot.
                        if has_cel {
                            let is_in_linked_range = linked_ranges.get(&layer_id)
                                .map(|ranges| ranges.iter().any(|&(s, e)| f >= s && f <= e))
                                .unwrap_or(false);

                            if is_in_linked_range {
                                let bar_color = if common.visible {
                                    egui::Color32::from_rgba_premultiplied(80, 160, 80, 200)
                                } else {
                                    egui::Color32::from_rgba_premultiplied(60, 100, 60, 150)
                                };
                                let bar_rect = rect.shrink2(egui::vec2(0.5, 3.0));
                                ui.painter().rect_filled(bar_rect, 1.0, bar_color);
                            } else {
                                let dot_color = if common.visible {
                                    egui::Color32::from_gray(200)
                                } else {
                                    egui::Color32::from_gray(100)
                                };
                                ui.painter().circle_filled(rect.center(), 3.0, dot_color);
                            }
                        }

                        // Cel interaction: drag-select vs drag-move vs click
                        if response.drag_started() {
                            if is_selected && state.cel_selection.selected.len() > 1 {
                                // Drag-move: pointer down on an already-selected cel
                                state.drag_moving = true;
                                state.drag_move_start_pos = ui.input(|i| i.pointer.interact_pos());
                                state.drag_move_duplicate = ui.input(|i| i.modifiers.ctrl || i.modifiers.command);
                            } else {
                                // Drag-select: pointer down on unselected cel
                                state.drag_select_mode = DragSelectMode::Cels;
                                state.drag_select_origin = Some(coord);
                                state.selection_source = SelectionSource::Cels;
                                state.cel_selection.select_single(coord);
                                actions.push(TimelineAction::SelectLayerFrame(layer_id, f));
                            }
                        } else if response.clicked() {
                            state.selection_source = SelectionSource::Cels;
                            let (shift, ctrl) = ui.input(|i| (i.modifiers.shift, i.modifiers.ctrl || i.modifiers.command));
                            if shift {
                                state.cel_selection.extend_to(coord, &visible_layers);
                            } else if ctrl {
                                state.cel_selection.toggle(coord);
                            } else {
                                state.cel_selection.select_single(coord);
                            }
                            actions.push(TimelineAction::SelectLayerFrame(layer_id, f));
                        }

                        // Right-click: freeze context state and show context menu.
                        if response.secondary_clicked() {
                            // If clicking outside the selection, select this cel first.
                            if !is_selected {
                                state.selection_source = SelectionSource::Cels;
                                state.cel_selection.select_single(coord);
                                actions.push(TimelineAction::SelectLayerFrame(layer_id, f));
                            }
                            // Compute frozen context state.
                            let mut has_content = false;
                            let mut has_linked = false;
                            let mut layer_frame_counts: std::collections::HashMap<LayerId, usize> = std::collections::HashMap::new();
                            for sc in &state.cel_selection.selected {
                                *layer_frame_counts.entry(sc.layer_id).or_insert(0) += 1;
                                if let Some(cel) = sprite.get_cel(sc.layer_id, sc.frame) {
                                    if !cel.image.read().unwrap().is_empty() {
                                        has_content = true;
                                    }
                                }
                                if sprite.is_cel_linked(sc.layer_id, sc.frame) {
                                    has_linked = true;
                                }
                            }
                            let can_link = layer_frame_counts.values().any(|&count| count >= 2);
                            let has_clipboard = state.has_cel_clipboard;
                            state.cel_context_hit = Some(CelContextHit { has_content, has_linked, can_link, has_clipboard });
                        }

                        // Cel context menu.
                        let frozen_cel_ctx = state.cel_context_hit.clone();
                        response.context_menu(|ui| {
                            if let Some(hit) = &frozen_cel_ctx {
                                ui.set_min_width(180.0);
                                // Copy / Cut / Paste
                                if ui.button("Copy Cels").clicked() {
                                    actions.push(TimelineAction::CopyCels);
                                    ui.close_menu();
                                }
                                if ui.add_enabled(hit.has_content, egui::Button::new("Cut Cels")).clicked() {
                                    actions.push(TimelineAction::CutCels);
                                    ui.close_menu();
                                }
                                if ui.add_enabled(hit.has_clipboard, egui::Button::new("Paste Cels")).clicked() {
                                    actions.push(TimelineAction::PasteCels);
                                    ui.close_menu();
                                }
                                ui.separator();
                                if ui.add_enabled(hit.has_content, egui::Button::new("Delete")).clicked() {
                                    actions.push(TimelineAction::DeleteCels);
                                    ui.close_menu();
                                }
                                ui.separator();
                                if ui.add_enabled(hit.can_link, egui::Button::new("Link Cels")).clicked() {
                                    actions.push(TimelineAction::LinkCels);
                                    ui.close_menu();
                                }
                                if ui.add_enabled(hit.has_linked, egui::Button::new("Unlink")).clicked() {
                                    actions.push(TimelineAction::UnlinkCels);
                                    ui.close_menu();
                                }
                            }
                        });

                        // Cursor feedback: show grab cursor when hovering over selected cels
                        if response.hovered() && is_selected && state.cel_selection.selected.len() > 1 {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                        }
                    }
                });
            }

            // ── Selection bounding-box outline ──
            // Draw a highlight border around the selected cels.
            if !state.cel_selection.is_empty() {
                // Find the bounding rect in screen coordinates from all selected cel rects.
                let mut min_x = f32::MAX;
                let mut min_y = f32::MAX;
                let mut max_x = f32::MIN;
                let mut max_y = f32::MIN;
                for ci in &cel_infos {
                    if state.cel_selection.contains(&ci.coord) {
                        min_x = min_x.min(ci.rect.left());
                        min_y = min_y.min(ci.rect.top());
                        max_x = max_x.max(ci.rect.right());
                        max_y = max_y.max(ci.rect.bottom());
                    }
                }
                if min_x < max_x && min_y < max_y {
                    let sel_rect = egui::Rect::from_min_max(
                        egui::pos2(min_x, min_y),
                        egui::pos2(max_x, max_y),
                    );
                    let sel_color = ui.visuals().selection.bg_fill;
                    ui.painter().rect_stroke(sel_rect, 1.0, egui::Stroke::new(2.0, sel_color), egui::StrokeKind::Outside);
                }
            }

            // ── Clipboard visual feedback (dashed border on copied cels) ──
            if !state.copied_cel_coords.is_empty() {
                let dash_color = egui::Color32::from_rgb(100, 180, 255);
                // Build a set for fast neighbor lookup.
                let copied = &state.copied_cel_coords;
                for ci in &cel_infos {
                    if !copied.contains(&ci.coord) { continue; }
                    let r = ci.rect;
                    let lid = ci.coord.layer_id;
                    let f = ci.coord.frame;
                    // Only draw edges that are on the outer boundary (neighbor not copied).
                    let has_left = f > 0 && copied.contains(&CelCoord { layer_id: lid, frame: f - 1 });
                    let has_right = copied.contains(&CelCoord { layer_id: lid, frame: f + 1 });
                    // For top/bottom, check same frame on adjacent layers in visible order.
                    let vi = visible_layers.iter().position(|&id| id == lid);
                    let has_top = vi.map(|i| i > 0 && copied.contains(&CelCoord { layer_id: visible_layers[i - 1], frame: f })).unwrap_or(false);
                    let has_bottom = vi.map(|i| i + 1 < visible_layers.len() && copied.contains(&CelCoord { layer_id: visible_layers[i + 1], frame: f })).unwrap_or(false);
                    if !has_top { draw_dashed_line(ui.painter(), r.left_top(), r.right_top(), 3.0, 3.0, dash_color); }
                    if !has_bottom { draw_dashed_line(ui.painter(), r.left_bottom(), r.right_bottom(), 3.0, 3.0, dash_color); }
                    if !has_left { draw_dashed_line(ui.painter(), r.left_top(), r.left_bottom(), 3.0, 3.0, dash_color); }
                    if !has_right { draw_dashed_line(ui.painter(), r.right_top(), r.right_bottom(), 3.0, 3.0, dash_color); }
                }
            }
        });
    });

    // ── Post-render drag handling (pointer may be over any cell) ──
    let pointer_pos = ui.input(|i| i.pointer.interact_pos());
    let primary_down = ui.input(|i| i.pointer.primary_down());
    let any_drag_active = state.drag_select_mode != DragSelectMode::None || state.drag_moving;

    // While drag-selecting, update selection each frame based on pointer position.
    if state.drag_select_mode != DragSelectMode::None {
        if let Some(pos) = pointer_pos {
            match state.drag_select_mode {
                DragSelectMode::Cels => {
                    if let Some(origin) = state.drag_select_origin {
                        let current = hit_test_cel(pos, &cel_infos).unwrap_or(
                            clamp_to_nearest_cel(pos, &cel_infos).unwrap_or(origin)
                        );
                        state.cel_selection.select_rect(origin, current, &visible_layers);
                    }
                }
                DragSelectMode::FrameHeaders => {
                    if let Some(start_f) = state.drag_header_start_frame {
                        let current_f = hit_test_header(pos, &header_infos)
                            .or_else(|| clamp_to_nearest_header(pos, &header_infos))
                            .unwrap_or(start_f);
                        state.cel_selection.select_frame_range(start_f, current_f, &visible_layers);
                    }
                }
                DragSelectMode::LayerNames => {
                    if let Some(start_lid) = state.drag_name_start_layer {
                        let current_lid = hit_test_layer_name(pos, &layer_name_infos)
                            .or_else(|| clamp_to_nearest_layer_name(pos, &layer_name_infos))
                            .unwrap_or(start_lid);
                        state.cel_selection.select_layer_range(start_lid, current_lid, &visible_layers, num_frames);
                    }
                }
                DragSelectMode::None => {}
            }
        }
    }

    // While drag-moving, show grabbing cursor.
    if state.drag_moving && primary_down {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }

    // On pointer release, finalize any active drag.
    if !primary_down && any_drag_active {
        // Finalize move-drag: compute delta and emit MoveCels action.
        if state.drag_moving {
            if let (Some(start_pos), Some(current_pos)) = (state.drag_move_start_pos, pointer_pos) {
                let cell_w = 28.0_f32;
                let cell_h = 22.0_f32;
                let dx = current_pos.x - start_pos.x;
                let dy = current_pos.y - start_pos.y;
                let delta_frame = (dx / cell_w).round() as i32;
                let delta_layer = (dy / cell_h).round() as i32;

                if delta_frame != 0 || delta_layer != 0 {
                    let source_cels: Vec<CelCoord> = state.cel_selection.selected.iter().copied().collect();
                    actions.push(TimelineAction::MoveCels {
                        source_cels,
                        delta_layer,
                        delta_frame,
                        duplicate: state.drag_move_duplicate,
                    });
                }
            }
        }

        // Reset all drag state.
        state.drag_select_mode = DragSelectMode::None;
        state.drag_select_origin = None;
        state.drag_header_start_frame = None;
        state.drag_name_start_layer = None;
        state.drag_moving = false;
        state.drag_move_start_pos = None;
        state.drag_move_duplicate = false;
    }

    actions
}

// ────────────────────────────── Tag Properties Dialog ──────────────────────

/// Draw the Tag Properties dialog if open. Returns actions to process.
pub fn show_tag_dialog(
    ctx: &egui::Context,
    state: &mut TimelinePanelState,
    num_frames: u32,
) -> Vec<TimelineAction> {
    let mut actions = Vec::new();
    let dialog = match &mut state.tag_dialog {
        Some(d) => d,
        None => return actions,
    };

    let mut close = false;
    let title = if dialog.tag_id.is_some() { "Tag Properties" } else { "New Tag" };

    egui::Window::new(title)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .default_width(300.0)
        .show(ctx, |ui| {
            egui::Grid::new("tag_props_grid")
                .num_columns(2)
                .spacing([12.0, 6.0])
                .show(ui, |ui| {
                    // Name
                    ui.label("Name:");
                    ui.add(egui::TextEdit::singleline(&mut dialog.name).desired_width(180.0));
                    ui.end_row();

                    // From
                    ui.label("From:");
                    ui.add(
                        egui::DragValue::new(&mut dialog.from_frame)
                            .range(1..=num_frames)
                            .speed(0.3),
                    );
                    ui.end_row();

                    // To
                    ui.label("To:");
                    ui.add(
                        egui::DragValue::new(&mut dialog.to_frame)
                            .range(1..=num_frames)
                            .speed(0.3),
                    );
                    ui.end_row();

                    // Clamp to >= from
                    if dialog.to_frame < dialog.from_frame {
                        dialog.to_frame = dialog.from_frame;
                    }

                    // Animation Direction
                    ui.label("Animation Direction:");
                    let dir_text = dialog.direction.label();
                    egui::ComboBox::from_id_salt("tag_direction")
                        .selected_text(dir_text)
                        .width(120.0)
                        .show_ui(ui, |ui| {
                            for &d in &[TagDirection::Forward, TagDirection::Reverse, TagDirection::PingPong] {
                                ui.selectable_value(&mut dialog.direction, d, d.label());
                            }
                        });
                    ui.end_row();

                    // Color
                    ui.label("Color:");
                    ui.horizontal(|ui| {
                        for &c in TagColor::all() {
                            let rgb = c.to_rgb();
                            let color = egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                            let selected = dialog.color == c;
                            let size = if selected { 18.0 } else { 14.0 };
                            let (rect, resp) = ui.allocate_exact_size(
                                egui::vec2(size, size),
                                egui::Sense::click(),
                            );
                            ui.painter().rect_filled(rect, 3.0, color);
                            if selected {
                                ui.painter().rect_stroke(
                                    rect,
                                    3.0,
                                    egui::Stroke::new(2.0, egui::Color32::WHITE),
                                    egui::StrokeKind::Outside,
                                );
                            }
                            if resp.clicked() {
                                dialog.color = c;
                            }
                            resp.on_hover_text(c.label());
                        }
                    });
                    ui.end_row();
                });

            ui.add_space(8.0);

            // OK / Cancel
            ui.horizontal(|ui| {
                if ui.button("OK").clicked() {
                    let from_0 = dialog.from_frame.saturating_sub(1);
                    let to_0 = dialog.to_frame.saturating_sub(1);
                    if let Some(id) = dialog.tag_id {
                        actions.push(TimelineAction::UpdateTag {
                            id,
                            name: dialog.name.clone(),
                            from_frame: from_0,
                            to_frame: to_0,
                            direction: dialog.direction,
                            color: dialog.color,
                        });
                    } else {
                        actions.push(TimelineAction::AddTag(
                            dialog.name.clone(),
                            from_0,
                            to_0,
                            dialog.direction,
                            dialog.color,
                        ));
                    }
                    close = true;
                }
                if ui.button("Cancel").clicked() {
                    close = true;
                }
            });
        });

    if close {
        state.tag_dialog = None;
    }

    actions
}

// ────────────────────────────── Clamp helpers ──────────────────────────────

/// Find the nearest cel to a pointer position (for when pointer leaves the grid during drag).
fn clamp_to_nearest_cel(pos: egui::Pos2, cel_infos: &[CelInfo]) -> Option<CelCoord> {
    cel_infos.iter()
        .min_by(|a, b| {
            let da = distance_to_rect(pos, a.rect);
            let db = distance_to_rect(pos, b.rect);
            da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|ci| ci.coord)
}

/// Find the nearest header frame to a pointer position.
fn clamp_to_nearest_header(pos: egui::Pos2, header_infos: &[HeaderInfo]) -> Option<FrameIndex> {
    header_infos.iter()
        .min_by(|a, b| {
            let da = (pos.x - a.rect.center().x).abs();
            let db = (pos.x - b.rect.center().x).abs();
            da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|hi| hi.frame)
}

/// Find the nearest layer name to a pointer position.
fn clamp_to_nearest_layer_name(pos: egui::Pos2, name_infos: &[LayerNameInfo]) -> Option<LayerId> {
    name_infos.iter()
        .min_by(|a, b| {
            let da = (pos.y - a.rect.center().y).abs();
            let db = (pos.y - b.rect.center().y).abs();
            da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|ni| ni.layer_id)
}

/// Squared distance from a point to the nearest edge of a rect.
fn distance_to_rect(pos: egui::Pos2, rect: egui::Rect) -> f32 {
    let cx = pos.x.clamp(rect.left(), rect.right());
    let cy = pos.y.clamp(rect.top(), rect.bottom());
    let dx = pos.x - cx;
    let dy = pos.y - cy;
    dx * dx + dy * dy
}

/// Draw a dashed line segment between two points.
fn draw_dashed_line(
    painter: &egui::Painter,
    from: egui::Pos2,
    to: egui::Pos2,
    dash: f32,
    gap: f32,
    color: egui::Color32,
) {
    let total = from.distance(to);
    if total < 0.5 { return; }
    let dir = (to - from) / total;
    let mut pos = 0.0;
    while pos < total {
        let seg_end = (pos + dash).min(total);
        painter.line_segment(
            [from + dir * pos, from + dir * seg_end],
            egui::Stroke::new(1.0, color),
        );
        pos = seg_end + gap;
    }
}
