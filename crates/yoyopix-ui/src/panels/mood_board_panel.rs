use egui;
use crate::mood_board::{
    MoodBoardState, MoodBoardAction, MoodBoardNode, MoodBoardNodeKind,
    DragState, ResizeHandle, Anchor, ConnectingState, closest_anchor,
};

const BG_COLOR: egui::Color32 = egui::Color32::from_rgb(30, 30, 34);
const DOT_COLOR: egui::Color32 = egui::Color32::from_rgb(55, 55, 60);
const DOT_SPACING: f32 = 50.0;
const SELECTION_COLOR: egui::Color32 = egui::Color32::from_rgb(80, 140, 255);
const HANDLE_SIZE: f32 = 8.0;
const MIN_NODE_W: f32 = 60.0;
const MIN_NODE_H: f32 = 30.0;
const EDGE_ZONE: f32 = 5.0;

// Edge/connection constants
const ANCHOR_DOT_RADIUS: f32 = 5.0;
const ANCHOR_DOT_COLOR: egui::Color32 = egui::Color32::from_rgb(80, 200, 120);
const EDGE_LINE_COLOR: egui::Color32 = egui::Color32::from_rgb(160, 160, 170);
const EDGE_SELECTED_COLOR: egui::Color32 = egui::Color32::from_rgb(80, 140, 255);
const EDGE_LINE_WIDTH: f32 = 2.0;
const ARROW_SIZE: f32 = 10.0;
const ANCHOR_HOVER_ZONE: f32 = 20.0;
/// Larger snap zone for connection targets — more forgiving when completing a connection.
const ANCHOR_CONNECT_ZONE: f32 = 40.0;
const EDGE_HIT_TOLERANCE: f32 = 6.0;

/// Render the mood board infinite canvas. Returns an action if the user requested one.
pub fn mood_board_panel(
    ctx: &egui::Context,
    state: &mut MoodBoardState,
) -> Option<MoodBoardAction> {
    let mut action = None;

    egui::CentralPanel::default()
        .frame(egui::Frame::none().fill(BG_COLOR))
        .show(ctx, |ui| {
            let panel_rect = ui.max_rect();
            let panel_center = panel_rect.center();

            // Allocate the full area for input sensing
            // When editing text, only sense hover — let the text Area receive all input
            let sense = if state.interaction.editing_text.is_some() {
                egui::Sense::hover()
            } else {
                egui::Sense::click_and_drag()
            };
            let response = ui.allocate_rect(panel_rect, sense);

            // --- Pan & Zoom ---
            handle_pan_zoom(&response, ui, state, panel_center);

            let painter = ui.painter_at(panel_rect);

            // --- Dot grid background ---
            draw_dot_grid(&painter, &state.camera, panel_rect, panel_center);

            // --- Draw nodes ---
            let selected = state.interaction.selected_node;
            let editing = state.interaction.editing_text;
            let view_scroll = state.interaction.text_view_scroll;
            for node in &state.nodes {
                let is_selected = selected == Some(node.id);
                let is_editing = editing == Some(node.id);
                let scroll = if is_selected { view_scroll } else { 0.0 };
                draw_node(ui, &painter, node, &state.camera, panel_center, is_selected,
                          is_editing, scroll, &mut state.interaction.texture_cache);
            }

            // --- Draw edges (connection arrows) ---
            draw_edges(&painter, state, panel_center);

            // --- Draw resize handles for selected node ---
            if let Some(sel_id) = selected {
                if let Some(node) = state.nodes.iter().find(|n| n.id == sel_id) {
                    draw_resize_handles(&painter, node, &state.camera, panel_center);
                }
            }

            // --- Anchor hover detection ---
            update_anchor_hover(ui, state, panel_center);

            // --- Draw anchor dot ---
            draw_anchor_dot(&painter, state, panel_center);

            // --- Draw connecting preview line ---
            draw_connecting_preview(&painter, state, panel_center);

            // --- Node interaction (click, drag, resize, delete) ---
            if !state.interaction.is_panning {
                handle_node_interaction(&response, ui, state, panel_center);
            }

            // --- Scroll text in State A (selected, not editing) ---
            if state.interaction.editing_text.is_none() {
                if let Some(sel_id) = state.interaction.selected_node {
                    if let Some(node) = state.nodes.iter().find(|n| n.id == sel_id) {
                        if matches!(node.kind, MoodBoardNodeKind::Text { .. }) {
                            let node_rect = node_screen_rect(node, &state.camera, panel_center);
                            let hover = ui.input(|i| {
                                i.pointer.latest_pos().map(|p| node_rect.contains(p)).unwrap_or(false)
                            });
                            if hover {
                                let scroll_delta = ui.input(|i| i.smooth_scroll_delta.y);
                                if scroll_delta != 0.0 {
                                    // Compute total text height to cap the scroll
                                    let font_size = (14.0 * state.camera.zoom).clamp(6.0, 40.0);
                                    let padding = 6.0 * state.camera.zoom;
                                    let text_rect = node_rect.shrink(padding);
                                    if let MoodBoardNodeKind::Text { content } = &node.kind {
                                        let mut job = egui::text::LayoutJob::single_section(
                                            content.clone(),
                                            egui::TextFormat {
                                                font_id: egui::FontId::proportional(font_size),
                                                color: egui::Color32::from_gray(220),
                                                ..Default::default()
                                            },
                                        );
                                        job.wrap = egui::text::TextWrapping {
                                            max_width: text_rect.width(),
                                            ..Default::default()
                                        };
                                        let galley = ui.fonts_mut(|f| f.layout_job(job));
                                        let text_h = galley.rect.height();
                                        let max_scroll = (text_h - text_rect.height()).max(0.0);
                                        state.interaction.text_view_scroll = (state.interaction.text_view_scroll - scroll_delta)
                                            .clamp(0.0, max_scroll);
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // --- Resize cursor icons ---
            update_resize_cursor(ui, state, panel_center);

            // --- Text editing overlay ---
            handle_text_editing(ui, state, panel_center);

            // --- Keyboard shortcuts ---
            handle_keyboard(ui, state, &mut action, panel_center);

            // --- Right-click context menu ---
            if let Some(ctx_action) = draw_context_menu(ui, state, panel_center, &response) {
                action = Some(ctx_action);
            }

            // --- Sync iframe overlays for WebPage nodes ---
            #[cfg(target_arch = "wasm32")]
            {
                sync_iframes(state, panel_center, panel_rect);
            }

            // --- Floating toolbar (bottom center) ---
            if let Some(toolbar_action) = draw_floating_toolbar(ui, panel_rect) {
                action = Some(toolbar_action);
            }

            // --- Right side zoom controls ---
            draw_zoom_controls(ui, panel_rect, state, panel_center);
        });
    action
}

// ── Pan & Zoom ──

fn handle_pan_zoom(
    response: &egui::Response,
    ui: &egui::Ui,
    state: &mut MoodBoardState,
    panel_center: egui::Pos2,
) {
    let input = ui.input(|i| {
        (
            i.pointer.middle_down(),
            i.pointer.latest_pos(),
            i.smooth_scroll_delta,
            i.key_down(egui::Key::Space),
        )
    });
    let (middle_down, pointer_pos, scroll_delta, space_held) = input;

    let panning = middle_down || (space_held && response.dragged_by(egui::PointerButton::Primary));

    if panning {
        if let Some(pos) = pointer_pos {
            if let Some(last) = state.interaction.last_pan_pos {
                let delta = pos - last;
                state.camera.pan_x -= delta.x / state.camera.zoom;
                state.camera.pan_y -= delta.y / state.camera.zoom;
            }
            state.interaction.last_pan_pos = Some(pos);
            state.interaction.is_panning = true;
        }
    } else {
        state.interaction.last_pan_pos = None;
        state.interaction.is_panning = false;
    }

    if scroll_delta.y != 0.0 && response.hovered() {
        if let Some(pos) = pointer_pos {
            let factor = 1.003_f32.powf(scroll_delta.y);
            state.camera.zoom_at(pos, panel_center, factor);
        }
    }
}

// ── Dot Grid ──

fn draw_dot_grid(
    painter: &egui::Painter,
    camera: &crate::mood_board::MoodBoardCamera,
    panel_rect: egui::Rect,
    panel_center: egui::Pos2,
) {
    let dot_radius = (1.5 * camera.zoom).clamp(0.5, 3.0);
    if dot_radius < 0.6 {
        return;
    }

    let (min_bx, min_by) = camera.screen_to_board(panel_rect.left_top(), panel_center);
    let (max_bx, max_by) = camera.screen_to_board(panel_rect.right_bottom(), panel_center);

    let start_x = (min_bx / DOT_SPACING).floor() as i32;
    let end_x = (max_bx / DOT_SPACING).ceil() as i32;
    let start_y = (min_by / DOT_SPACING).floor() as i32;
    let end_y = (max_by / DOT_SPACING).ceil() as i32;

    let total_dots = (end_x - start_x + 1) as i64 * (end_y - start_y + 1) as i64;
    if total_dots > 10_000 {
        return;
    }

    for gx in start_x..=end_x {
        for gy in start_y..=end_y {
            let pos = camera.board_to_screen(
                gx as f32 * DOT_SPACING,
                gy as f32 * DOT_SPACING,
                panel_center,
            );
            if panel_rect.contains(pos) {
                painter.circle_filled(pos, dot_radius, DOT_COLOR);
            }
        }
    }
}

// ── Node Drawing ──

fn node_screen_rect(
    node: &MoodBoardNode,
    camera: &crate::mood_board::MoodBoardCamera,
    panel_center: egui::Pos2,
) -> egui::Rect {
    let tl = camera.board_to_screen(node.x, node.y, panel_center);
    let br = camera.board_to_screen(node.x + node.width, node.y + node.height, panel_center);
    egui::Rect::from_min_max(tl, br)
}

fn draw_node(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    node: &MoodBoardNode,
    camera: &crate::mood_board::MoodBoardCamera,
    panel_center: egui::Pos2,
    is_selected: bool,
    is_editing: bool,
    text_scroll_offset: f32,
    texture_cache: &mut std::collections::HashMap<crate::mood_board::NodeId, egui::TextureHandle>,
) {
    let rect = node_screen_rect(node, camera, panel_center);
    if rect.max.x < 0.0 || rect.max.y < 0.0 {
        return;
    }

    let bg = egui::Color32::from_rgba_unmultiplied(
        (node.color[0] * 255.0) as u8,
        (node.color[1] * 255.0) as u8,
        (node.color[2] * 255.0) as u8,
        (node.color[3] * 255.0) as u8,
    );

    painter.rect_filled(rect, 6.0, bg);

    let border_color = if is_selected {
        SELECTION_COLOR
    } else {
        egui::Color32::from_gray(70)
    };
    let border_width = if is_selected { 2.0 } else { 1.0 };
    painter.rect_stroke(rect, 6.0, egui::Stroke::new(border_width, border_color), egui::StrokeKind::Outside);

    match &node.kind {
        MoodBoardNodeKind::Text { content } => {
            // Skip rendering text when the editor overlay is active for this node
            if !is_editing {
                let font_size = (14.0 * camera.zoom).clamp(6.0, 40.0);
                let padding = 6.0 * camera.zoom;
                let text_rect = rect.shrink(padding);
                if text_rect.width() > 4.0 && text_rect.height() > 4.0 {
                    // Use a LayoutJob to get word wrapping within the card width
                    let mut job = egui::text::LayoutJob::single_section(
                        content.clone(),
                        egui::TextFormat {
                            font_id: egui::FontId::proportional(font_size),
                            color: egui::Color32::from_gray(220),
                            ..Default::default()
                        },
                    );
                    job.wrap = egui::text::TextWrapping {
                        max_width: text_rect.width(),
                        ..Default::default()
                    };
                    let galley = ui.fonts_mut(|f| f.layout_job(job));
                    // Clip to the card boundary so text doesn't escape
                    // Apply scroll offset (shift text upward when scrolled)
                    let text_pos = text_rect.left_top() - egui::vec2(0.0, text_scroll_offset);
                    painter.with_clip_rect(rect).galley(
                        text_pos,
                        galley,
                        egui::Color32::TRANSPARENT,
                    );
                }
            }
        }
        MoodBoardNodeKind::Image { base64_png } => {
            // Load texture on first render
            let tex = texture_cache.entry(node.id).or_insert_with(|| {
                decode_base64_texture(ui.ctx(), node.id, base64_png)
            });
            let img_rect = rect.shrink(2.0);
            painter.image(
                tex.id(),
                img_rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        }
        MoodBoardNodeKind::WebPage { url, title } => {
            // Draw a title bar at the top; the iframe covers the rest
            let title_bar_h = webpage_title_bar_height(camera);
            let title_rect = egui::Rect::from_min_size(
                rect.left_top(),
                egui::vec2(rect.width(), title_bar_h),
            );
            painter.rect_filled(title_rect, egui::CornerRadius { nw: 6, ne: 6, sw: 0, se: 0 },
                egui::Color32::from_rgb(40, 40, 48));

            // Link icon + title text (leave room for "Open ↗" on the right)
            let font_size = (12.0 * camera.zoom).clamp(6.0, 24.0);
            let padding = 4.0 * camera.zoom;
            let display = if title.is_empty() { url.as_str() } else { title.as_str() };
            let text_pos = title_rect.left_top() + egui::vec2(padding, (title_bar_h - font_size) * 0.5);

            // "Open ↗" label on the right side of the title bar
            let open_font = (10.0 * camera.zoom).clamp(5.0, 18.0);
            let open_text_pos = egui::pos2(
                title_rect.right() - padding,
                title_rect.center().y,
            );
            painter.text(
                open_text_pos,
                egui::Align2::RIGHT_CENTER,
                "\u{2197} Open",
                egui::FontId::proportional(open_font),
                egui::Color32::from_rgb(120, 180, 255),
            );

            // Title text (clip to not overlap the "Open" button)
            let title_clip = egui::Rect::from_min_max(
                title_rect.left_top(),
                egui::pos2(title_rect.right() - padding * 2.0 - open_font * 4.0, title_rect.bottom()),
            );
            let clipped_painter = painter.with_clip_rect(title_clip);
            clipped_painter.text(
                text_pos,
                egui::Align2::LEFT_TOP,
                format!("\u{1F517} {}", display),
                egui::FontId::proportional(font_size),
                egui::Color32::from_gray(200),
            );

            // Fallback body behind the iframe — visible when iframe can't load (X-Frame-Options, etc.)
            let body_rect = egui::Rect::from_min_max(
                egui::pos2(rect.left(), rect.top() + title_bar_h),
                rect.right_bottom(),
            );
            if body_rect.height() > 2.0 {
                painter.rect_filled(body_rect, egui::CornerRadius { nw: 0, ne: 0, sw: 6, se: 6 },
                    egui::Color32::from_rgb(26, 26, 46));

                // Globe icon + URL + "click to open"
                let body_font = (11.0 * camera.zoom).clamp(6.0, 20.0);
                let center = body_rect.center();

                // Globe icon
                let icon_size = (28.0 * camera.zoom).clamp(12.0, 48.0);
                painter.text(
                    egui::pos2(center.x, center.y - icon_size * 0.6),
                    egui::Align2::CENTER_CENTER,
                    "\u{1F310}",
                    egui::FontId::proportional(icon_size),
                    egui::Color32::from_gray(120),
                );

                // Truncated URL
                let url_short = if url.len() > 60 { format!("{}...", &url[..57]) } else { url.clone() };
                painter.text(
                    egui::pos2(center.x, center.y + body_font * 0.4),
                    egui::Align2::CENTER_CENTER,
                    &url_short,
                    egui::FontId::proportional(body_font),
                    egui::Color32::from_gray(140),
                );

                // "Click to open" hint
                let hint_font = (9.0 * camera.zoom).clamp(5.0, 16.0);
                painter.text(
                    egui::pos2(center.x, center.y + body_font * 1.8),
                    egui::Align2::CENTER_CENTER,
                    "Click to select, click again to open in browser",
                    egui::FontId::proportional(hint_font),
                    egui::Color32::from_gray(90),
                );
            }
        }
    }
}

/// Height of the WebPage title bar in screen pixels (scales with zoom).
fn webpage_title_bar_height(camera: &crate::mood_board::MoodBoardCamera) -> f32 {
    (24.0 * camera.zoom).clamp(14.0, 40.0)
}

fn decode_base64_texture(
    ctx: &egui::Context,
    node_id: crate::mood_board::NodeId,
    base64_png: &str,
) -> egui::TextureHandle {
    use image::GenericImageView;

    // Try to decode the base64 image
    if let Ok(bytes) = base64_decode(base64_png) {
        if let Ok(img) = image::load_from_memory(&bytes) {
            let rgba = img.to_rgba8();
            let (w, h) = img.dimensions();
            let color_image = egui::ColorImage::from_rgba_unmultiplied(
                [w as usize, h as usize],
                rgba.as_raw(),
            );
            return ctx.load_texture(
                format!("mb_img_{}", node_id),
                color_image,
                egui::TextureOptions::LINEAR,
            );
        }
    }

    // Fallback: 1x1 magenta pixel for decode errors
    let fallback = egui::ColorImage::from_rgba_unmultiplied([1, 1], &[255, 0, 255, 255]);
    ctx.load_texture(
        format!("mb_img_{}_err", node_id),
        fallback,
        egui::TextureOptions::NEAREST,
    )
}

fn base64_decode(input: &str) -> Result<Vec<u8>, ()> {
    // Simple base64 decode (standard alphabet)
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut lookup = [255u8; 256];
    for (i, &c) in TABLE.iter().enumerate() {
        lookup[c as usize] = i as u8;
    }

    let input: Vec<u8> = input.bytes().filter(|&b| b != b'\n' && b != b'\r' && b != b' ').collect();
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u32;

    for &byte in &input {
        if byte == b'=' {
            break;
        }
        let val = lookup[byte as usize];
        if val == 255 {
            return Err(());
        }
        buf = (buf << 6) | val as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }

    Ok(out)
}

pub fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((input.len() + 2) / 3 * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn draw_resize_handles(
    painter: &egui::Painter,
    node: &MoodBoardNode,
    camera: &crate::mood_board::MoodBoardCamera,
    panel_center: egui::Pos2,
) {
    let rect = node_screen_rect(node, camera, panel_center);

    // Corner handles
    let corners = [
        rect.left_top(),
        rect.right_top(),
        rect.left_bottom(),
        rect.right_bottom(),
    ];
    for &c in &corners {
        let handle_rect = egui::Rect::from_center_size(c, egui::vec2(HANDLE_SIZE, HANDLE_SIZE));
        painter.rect_filled(handle_rect, 1.0, egui::Color32::WHITE);
        painter.rect_stroke(handle_rect, 1.0, egui::Stroke::new(1.0, SELECTION_COLOR), egui::StrokeKind::Outside);
    }

    // Edge midpoint handles (smaller)
    let edge_size = HANDLE_SIZE * 0.75;
    let midpoints = [
        rect.center_top(),
        rect.center_bottom(),
        egui::pos2(rect.left(), rect.center().y),
        egui::pos2(rect.right(), rect.center().y),
    ];
    for &m in &midpoints {
        let handle_rect = egui::Rect::from_center_size(m, egui::vec2(edge_size, edge_size));
        painter.rect_filled(handle_rect, 1.0, egui::Color32::WHITE);
        painter.rect_stroke(handle_rect, 1.0, egui::Stroke::new(1.0, SELECTION_COLOR), egui::StrokeKind::Outside);
    }
}

// ── Node Interaction ──

fn handle_node_interaction(
    response: &egui::Response,
    ui: &egui::Ui,
    state: &mut MoodBoardState,
    panel_center: egui::Pos2,
) {
    let pointer_pos = ui.input(|i| i.pointer.latest_pos());
    let primary_down = ui.input(|i| i.pointer.primary_down());
    let primary_just_pressed = ui.input(|i| i.pointer.primary_pressed());
    let double_clicked = response.double_clicked();

    // Skip all node interaction while editing text — the text Area handles input
    if state.interaction.editing_text.is_some() {
        return;
    }

    // ── Handle ongoing connection drag ──
    if let Some(cs) = &state.interaction.connecting {
        if primary_down {
            if let Some(pos) = pointer_pos {
                let (bx, by) = state.camera.screen_to_board(pos, panel_center);
                // Update cursor position (need to drop borrow first)
                let source_node = cs.source_node;
                let source_anchor = cs.source_anchor;
                state.interaction.connecting = Some(ConnectingState {
                    source_node,
                    source_anchor,
                    cursor_bx: bx,
                    cursor_by: by,
                });
            }
        } else {
            // Released — try to complete the connection
            let source_node = cs.source_node;
            let source_anchor = cs.source_anchor;
            // Grab the snapped target before clearing state
            let snapped_target = state.interaction.connect_target_anchor.take();
            state.interaction.connecting = None;

            if let Some((target_id, target_anchor)) = snapped_target {
                // Snap-to-connect: use the detected target anchor directly
                state.add_edge(source_node, source_anchor, target_id, target_anchor);
            } else if let Some(pos) = pointer_pos {
                // Fallback: check if cursor is inside a node rect
                let (bx, by) = state.camera.screen_to_board(pos, panel_center);
                let target = state.nodes.iter().rev().find(|n| {
                    n.id != source_node && {
                        let r = node_screen_rect(n, &state.camera, panel_center);
                        r.contains(pos)
                    }
                }).map(|n| n.id);

                if let Some(target_id) = target {
                    if let Some(target_node) = state.nodes.iter().find(|n| n.id == target_id) {
                        let target_anchor = closest_anchor(target_node, bx, by);
                        state.add_edge(source_node, source_anchor, target_id, target_anchor);
                    }
                }
            }
        }
        return;
    }

    // ── Handle ongoing drag ──
    if let Some(drag) = &state.interaction.drag_state {
        if primary_down {
            if let Some(pos) = pointer_pos {
                match drag {
                    DragState::Moving { node_id, offset_x, offset_y } => {
                        let node_id = *node_id;
                        let offset_x = *offset_x;
                        let offset_y = *offset_y;
                        let (bx, by) = state.camera.screen_to_board(pos, panel_center);
                        if let Some(node) = state.find_node_mut(node_id) {
                            node.x = bx - offset_x;
                            node.y = by - offset_y;
                        }
                    }
                    DragState::Resizing { node_id, handle, start_x, start_y, start_w, start_h } => {
                        let node_id = *node_id;
                        let handle = *handle;
                        let (sx, sy, sw, sh) = (*start_x, *start_y, *start_w, *start_h);
                        let (bx, by) = state.camera.screen_to_board(pos, panel_center);
                        if let Some(node) = state.find_node_mut(node_id) {
                            let lock_aspect = matches!(node.kind, MoodBoardNodeKind::Image { .. });
                            apply_resize(node, handle, bx, by, sx, sy, sw, sh, lock_aspect);
                        }
                    }
                }
            }
        } else {
            // Drag released — push undo if we have a snapshot
            if let Some(old_snapshot) = state.interaction.drag_snapshot.take() {
                state.push_modify_undo(old_snapshot);
            }
            state.interaction.drag_state = None;
        }
        return;
    }

    // ── Promote pending press to drag if pointer moved beyond threshold ──
    const DRAG_THRESHOLD: f32 = 4.0;
    if let Some((origin, node_id)) = state.interaction.press_origin {
        if primary_down {
            if let Some(pos) = pointer_pos {
                let dist = (pos - origin).length();
                if dist > DRAG_THRESHOLD {
                    // Passed threshold — start a real move drag
                    let (bx, by) = state.camera.screen_to_board(origin, panel_center);
                    if let Some(node) = state.nodes.iter().find(|n| n.id == node_id) {
                        state.interaction.drag_snapshot = Some(node.clone());
                        state.interaction.drag_state = Some(DragState::Moving {
                            node_id,
                            offset_x: bx - node.x,
                            offset_y: by - node.y,
                        });
                    }
                    state.interaction.press_origin = None;
                }
            }
            return; // Still holding — wait for threshold or release
        } else {
            // Released without exceeding threshold → this was a click
            state.interaction.press_origin = None;
            let was_already_selected = state.interaction.selected_node == Some(node_id);
            if !was_already_selected {
                state.interaction.text_view_scroll = 0.0;
            }
            state.interaction.selected_node = Some(node_id);
            state.interaction.selected_edge = None;

            if was_already_selected {
                if let Some(node) = state.nodes.iter().find(|n| n.id == node_id) {
                    match &node.kind {
                        MoodBoardNodeKind::Text { content } => {
                            // Single click on already-selected text node → enter edit mode
                            state.interaction.editing_text = Some(node_id);
                            state.interaction.edit_buffer = content.clone();
                        }
                        MoodBoardNodeKind::WebPage { url: _url, .. } => {
                            // Single click on already-selected WebPage → open URL
                            #[cfg(target_arch = "wasm32")]
                            {
                                if let Some(window) = web_sys::window() {
                                    let _ = window.open_with_url_and_target(_url, "_blank");
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            // If not already selected, just selecting it (State A) — done
            return;
        }
    }

    // ── Start new interaction on press ──
    if primary_just_pressed || double_clicked {
        if let Some(pos) = pointer_pos {
            // Check anchor dot first — start connection drag
            if primary_just_pressed && !double_clicked {
                if let Some((node_id, anchor)) = state.interaction.hovered_anchor {
                    let (bx, by) = state.camera.screen_to_board(pos, panel_center);
                    state.interaction.connecting = Some(ConnectingState {
                        source_node: node_id,
                        source_anchor: anchor,
                        cursor_bx: bx,
                        cursor_by: by,
                    });
                    state.interaction.hovered_anchor = None;
                    return;
                }
            }

            // Check resize handles first (selected node)
            if let Some(sel_id) = state.interaction.selected_node {
                if let Some(node) = state.nodes.iter().find(|n| n.id == sel_id) {
                    if let Some(handle) = hit_test_resize_handle(node, &state.camera, panel_center, pos) {
                        state.interaction.drag_snapshot = Some(node.clone());
                        state.interaction.drag_state = Some(DragState::Resizing {
                            node_id: sel_id,
                            handle,
                            start_x: node.x,
                            start_y: node.y,
                            start_w: node.width,
                            start_h: node.height,
                        });
                        return;
                    }
                }
            }

            // Hit test nodes (reverse order = topmost first)
            let hit = state.nodes.iter().rev().find(|n| {
                let r = node_screen_rect(n, &state.camera, panel_center);
                r.contains(pos)
            }).map(|n| n.id);

            if let Some(node_id) = hit {
                if double_clicked {
                    // Double-click → select + enter text editing (Text) or open URL (WebPage)
                    state.interaction.text_view_scroll = 0.0;
                    state.interaction.selected_node = Some(node_id);
                    state.interaction.selected_edge = None;
                    if let Some(node) = state.nodes.iter().find(|n| n.id == node_id) {
                        match &node.kind {
                            MoodBoardNodeKind::Text { content } => {
                                state.interaction.editing_text = Some(node_id);
                                state.interaction.edit_buffer = content.clone();
                            }
                            #[cfg(target_arch = "wasm32")]
                            MoodBoardNodeKind::WebPage { url, .. } => {
                                // Open URL in a new browser tab
                                if let Some(window) = web_sys::window() {
                                    let _ = window.open_with_url_and_target(url, "_blank");
                                }
                            }
                            #[cfg(not(target_arch = "wasm32"))]
                            MoodBoardNodeKind::WebPage { .. } => {}

                            _ => {}
                        }
                    }
                } else {
                    // Single press on a node → record press origin, wait for drag vs click
                    state.interaction.press_origin = Some((pos, node_id));
                }
            } else {
                // Pressed on empty space — check if clicking on an edge
                if let Some(edge_id) = hit_test_edge(state, panel_center, pos) {
                    state.interaction.selected_edge = Some(edge_id);
                    state.interaction.selected_node = None;
                } else {
                    // Truly empty space — deselect everything
                    state.interaction.selected_node = None;
                    state.interaction.selected_edge = None;
                    state.interaction.editing_text = None;
                }
            }
        }
    }
}

fn hit_test_resize_handle(
    node: &MoodBoardNode,
    camera: &crate::mood_board::MoodBoardCamera,
    panel_center: egui::Pos2,
    pos: egui::Pos2,
) -> Option<ResizeHandle> {
    let rect = node_screen_rect(node, camera, panel_center);
    let half = HANDLE_SIZE * 0.5;
    let edge_zone = EDGE_ZONE;

    // Corners first (highest priority)
    let corners = [
        (rect.left_top(), ResizeHandle::TopLeft),
        (rect.right_top(), ResizeHandle::TopRight),
        (rect.left_bottom(), ResizeHandle::BottomLeft),
        (rect.right_bottom(), ResizeHandle::BottomRight),
    ];
    for (corner, handle) in &corners {
        let hr = egui::Rect::from_center_size(*corner, egui::vec2(HANDLE_SIZE, HANDLE_SIZE));
        if hr.contains(pos) {
            return Some(*handle);
        }
    }

    // Edge zones (strips along each edge, excluding corner areas)
    let near_top = (pos.y - rect.top()).abs() < edge_zone;
    let near_bottom = (pos.y - rect.bottom()).abs() < edge_zone;
    let near_left = (pos.x - rect.left()).abs() < edge_zone;
    let near_right = (pos.x - rect.right()).abs() < edge_zone;
    let in_x = pos.x >= rect.left() - half && pos.x <= rect.right() + half;
    let in_y = pos.y >= rect.top() - half && pos.y <= rect.bottom() + half;

    if near_top && in_x { return Some(ResizeHandle::Top); }
    if near_bottom && in_x { return Some(ResizeHandle::Bottom); }
    if near_left && in_y { return Some(ResizeHandle::Left); }
    if near_right && in_y { return Some(ResizeHandle::Right); }

    None
}

fn apply_resize(
    node: &mut MoodBoardNode,
    handle: ResizeHandle,
    bx: f32,
    by: f32,
    sx: f32,
    sy: f32,
    sw: f32,
    sh: f32,
    lock_aspect: bool,
) {
    if lock_aspect && sw > 0.0 && sh > 0.0 {
        apply_resize_locked(node, handle, bx, by, sx, sy, sw, sh);
    } else {
        apply_resize_free(node, handle, bx, by, sx, sy, sw, sh);
    }
}

/// Aspect-ratio-locked resize (for image nodes).
fn apply_resize_locked(
    node: &mut MoodBoardNode,
    handle: ResizeHandle,
    bx: f32,
    by: f32,
    sx: f32,
    sy: f32,
    sw: f32,
    sh: f32,
) {
    let aspect = sw / sh;

    match handle {
        // Corner handles: pick the dominant axis, derive the other from aspect ratio
        ResizeHandle::BottomRight => {
            let dw = bx - sx;
            let dh = by - sy;
            let (w, _) = fit_aspect(dw, dh, aspect);
            node.width = w.max(MIN_NODE_W);
            node.height = (node.width / aspect).max(MIN_NODE_H);
            node.width = node.height * aspect; // re-derive in case min-height clamped
        }
        ResizeHandle::BottomLeft => {
            let right = sx + sw;
            let dw = right - bx;
            let dh = by - sy;
            let (w, _) = fit_aspect(dw, dh, aspect);
            node.width = w.max(MIN_NODE_W);
            node.height = (node.width / aspect).max(MIN_NODE_H);
            node.width = node.height * aspect;
            node.x = right - node.width;
        }
        ResizeHandle::TopRight => {
            let bottom = sy + sh;
            let dw = bx - sx;
            let dh = bottom - by;
            let (w, _) = fit_aspect(dw, dh, aspect);
            node.width = w.max(MIN_NODE_W);
            node.height = (node.width / aspect).max(MIN_NODE_H);
            node.width = node.height * aspect;
            node.y = bottom - node.height;
        }
        ResizeHandle::TopLeft => {
            let right = sx + sw;
            let bottom = sy + sh;
            let dw = right - bx;
            let dh = bottom - by;
            let (w, _) = fit_aspect(dw, dh, aspect);
            node.width = w.max(MIN_NODE_W);
            node.height = (node.width / aspect).max(MIN_NODE_H);
            node.width = node.height * aspect;
            node.x = right - node.width;
            node.y = bottom - node.height;
        }
        // Edge handles: scale uniformly from the dragged dimension
        ResizeHandle::Top => {
            let bottom = sy + sh;
            let new_h = (bottom - by).max(MIN_NODE_H);
            node.height = new_h;
            node.width = (new_h * aspect).max(MIN_NODE_W);
            node.height = node.width / aspect;
            node.y = bottom - node.height;
            // Keep horizontally centered
            node.x = sx + (sw - node.width) * 0.5;
        }
        ResizeHandle::Bottom => {
            let new_h = (by - sy).max(MIN_NODE_H);
            node.height = new_h;
            node.width = (new_h * aspect).max(MIN_NODE_W);
            node.height = node.width / aspect;
            node.x = sx + (sw - node.width) * 0.5;
        }
        ResizeHandle::Left => {
            let right = sx + sw;
            let new_w = (right - bx).max(MIN_NODE_W);
            node.width = new_w;
            node.height = (new_w / aspect).max(MIN_NODE_H);
            node.width = node.height * aspect;
            node.x = right - node.width;
            node.y = sy + (sh - node.height) * 0.5;
        }
        ResizeHandle::Right => {
            let new_w = (bx - sx).max(MIN_NODE_W);
            node.width = new_w;
            node.height = (new_w / aspect).max(MIN_NODE_H);
            node.width = node.height * aspect;
            node.y = sy + (sh - node.height) * 0.5;
        }
    }
}

/// Pick the dimension that changed less and derive the other to maintain aspect ratio.
fn fit_aspect(dw: f32, dh: f32, aspect: f32) -> (f32, f32) {
    if dw.abs() < dh.abs() {
        (dw, dw / aspect)
    } else {
        (dh * aspect, dh)
    }
}

/// Free-form resize (for text nodes and other non-image content).
fn apply_resize_free(
    node: &mut MoodBoardNode,
    handle: ResizeHandle,
    bx: f32,
    by: f32,
    sx: f32,
    sy: f32,
    sw: f32,
    sh: f32,
) {
    match handle {
        ResizeHandle::BottomRight => {
            node.width = (bx - sx).max(MIN_NODE_W);
            node.height = (by - sy).max(MIN_NODE_H);
        }
        ResizeHandle::BottomLeft => {
            let right = sx + sw;
            node.x = bx.min(right - MIN_NODE_W);
            node.width = (right - node.x).max(MIN_NODE_W);
            node.height = (by - sy).max(MIN_NODE_H);
        }
        ResizeHandle::TopRight => {
            let bottom = sy + sh;
            node.y = by.min(bottom - MIN_NODE_H);
            node.height = (bottom - node.y).max(MIN_NODE_H);
            node.width = (bx - sx).max(MIN_NODE_W);
        }
        ResizeHandle::TopLeft => {
            let right = sx + sw;
            let bottom = sy + sh;
            node.x = bx.min(right - MIN_NODE_W);
            node.y = by.min(bottom - MIN_NODE_H);
            node.width = (right - node.x).max(MIN_NODE_W);
            node.height = (bottom - node.y).max(MIN_NODE_H);
        }
        ResizeHandle::Top => {
            let bottom = sy + sh;
            node.y = by.min(bottom - MIN_NODE_H);
            node.height = (bottom - node.y).max(MIN_NODE_H);
        }
        ResizeHandle::Bottom => {
            node.height = (by - sy).max(MIN_NODE_H);
        }
        ResizeHandle::Left => {
            let right = sx + sw;
            node.x = bx.min(right - MIN_NODE_W);
            node.width = (right - node.x).max(MIN_NODE_W);
        }
        ResizeHandle::Right => {
            node.width = (bx - sx).max(MIN_NODE_W);
        }
    }
}

// ── Resize Cursor ──

fn resize_cursor_icon(handle: ResizeHandle) -> egui::CursorIcon {
    match handle {
        ResizeHandle::TopLeft | ResizeHandle::BottomRight => egui::CursorIcon::ResizeNwSe,
        ResizeHandle::TopRight | ResizeHandle::BottomLeft => egui::CursorIcon::ResizeNeSw,
        ResizeHandle::Top | ResizeHandle::Bottom => egui::CursorIcon::ResizeVertical,
        ResizeHandle::Left | ResizeHandle::Right => egui::CursorIcon::ResizeHorizontal,
    }
}

fn update_resize_cursor(
    ui: &egui::Ui,
    state: &MoodBoardState,
    panel_center: egui::Pos2,
) {
    // During an active drag, show the appropriate resize cursor
    if let Some(drag) = &state.interaction.drag_state {
        if let DragState::Resizing { handle, .. } = drag {
            ui.ctx().set_cursor_icon(resize_cursor_icon(*handle));
            return;
        }
    }

    // On hover over a selected node's edges/corners, show resize cursor
    if let Some(sel_id) = state.interaction.selected_node {
        if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
            if let Some(node) = state.nodes.iter().find(|n| n.id == sel_id) {
                if let Some(handle) = hit_test_resize_handle(node, &state.camera, panel_center, pos) {
                    ui.ctx().set_cursor_icon(resize_cursor_icon(handle));
                }
            }
        }
    }
}

// ── Text Editing ──

fn handle_text_editing(
    ui: &mut egui::Ui,
    state: &mut MoodBoardState,
    panel_center: egui::Pos2,
) {
    let editing_id = match state.interaction.editing_text {
        Some(id) => id,
        None => return,
    };

    // Find node screen rect
    let node_rect = state.nodes.iter()
        .find(|n| n.id == editing_id)
        .map(|n| node_screen_rect(n, &state.camera, panel_center));

    let node_rect = match node_rect {
        Some(r) => r,
        None => {
            state.interaction.editing_text = None;
            return;
        }
    };

    let mut close_editor = false;
    let padding = 6.0 * state.camera.zoom;
    let edit_width = (node_rect.width() - padding * 2.0).max(80.0);
    let avail_h = (node_rect.height() - padding * 2.0).max(20.0);
    let font_size = (14.0 * state.camera.zoom).clamp(6.0, 40.0);

    let _area_resp = egui::Area::new(egui::Id::new("mb_text_edit"))
        .fixed_pos(node_rect.left_top() + egui::vec2(padding, padding))
        .interactable(true)
        .order(egui::Order::Foreground)
        .show(ui.ctx(), |ui| {
            ui.set_max_width(edit_width);
            ui.set_max_height(avail_h);

            // Wrap in a ScrollArea so text scrolls within the card boundary
            egui::ScrollArea::vertical()
                .max_height(avail_h)
                .auto_shrink([false, false])
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    let te = egui::TextEdit::multiline(&mut state.interaction.edit_buffer)
                        .desired_width(edit_width)
                        .font(egui::FontId::proportional(font_size))
                        .text_color(egui::Color32::from_gray(220))
                        .frame(egui::Frame::NONE);
                    let resp = ui.add(te);
                    resp.request_focus();

                    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        close_editor = true;
                    }
                });
        });

    // Close if clicked outside the node card
    let click_outside = ui.input(|i| i.pointer.primary_pressed())
        && ui.input(|i| {
            i.pointer.latest_pos()
                .map(|p| !node_rect.contains(p))
                .unwrap_or(false)
        });

    if close_editor || click_outside {
        // Snapshot before edit for undo
        let old_snapshot = state.snapshot_node(editing_id);
        // Commit the edit
        let new_content = state.interaction.edit_buffer.clone();
        if let Some(node) = state.find_node_mut(editing_id) {
            if let MoodBoardNodeKind::Text { content } = &mut node.kind {
                *content = new_content;
            }
        }
        if let Some(old) = old_snapshot {
            state.push_modify_undo(old);
        }
        state.interaction.editing_text = None;
    }
}

// ── Keyboard Shortcuts ──

fn handle_keyboard(
    ui: &egui::Ui,
    state: &mut MoodBoardState,
    action: &mut Option<MoodBoardAction>,
    _panel_center: egui::Pos2,
) {
    // Skip keyboard shortcuts when editing text
    if state.interaction.editing_text.is_some() {
        return;
    }

    let delete_pressed = ui.input(|i| {
        i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace)
    });
    let t_pressed = ui.input(|i| i.key_pressed(egui::Key::T));
    let undo_pressed = ui.input(|i| {
        i.modifiers.command && !i.modifiers.shift && i.key_pressed(egui::Key::Z)
    });
    let redo_pressed = ui.input(|i| {
        (i.modifiers.command && i.modifiers.shift && i.key_pressed(egui::Key::Z))
            || (i.modifiers.command && i.key_pressed(egui::Key::Y))
    });

    // Delete selected node or edge
    if delete_pressed {
        if let Some(sel_id) = state.interaction.selected_node {
            state.remove_node(sel_id);
            state.interaction.selected_node = None;
            state.interaction.drag_state = None;
        } else if let Some(edge_id) = state.interaction.selected_edge {
            state.remove_edge(edge_id);
            state.interaction.selected_edge = None;
        }
    }

    // T key = add text node
    if t_pressed {
        *action = Some(MoodBoardAction::AddText);
    }

    // Undo / Redo
    if undo_pressed {
        state.undo();
    }
    if redo_pressed {
        state.redo();
    }
}

// ── Floating Toolbar ──

fn draw_floating_toolbar(
    ui: &mut egui::Ui,
    panel_rect: egui::Rect,
) -> Option<MoodBoardAction> {
    let mut action = None;
    let toolbar_width = 280.0;
    let anchor_pos = egui::pos2(
        panel_rect.center().x - toolbar_width / 2.0,
        panel_rect.bottom() - 56.0,
    );

    egui::Area::new(egui::Id::new("mood_board_toolbar"))
        .fixed_pos(anchor_pos)
        .interactable(true)
        .order(egui::Order::Foreground)
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style())
                .corner_radius(20)
                .inner_margin(egui::Margin::symmetric(16, 8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if ui.button("T  Text").clicked() {
                            action = Some(MoodBoardAction::AddText);
                        }
                        ui.separator();
                        if ui.button("\u{1f5bc}  Image").clicked() {
                            action = Some(MoodBoardAction::AddImage);
                        }
                        ui.separator();
                        if ui.button("\u{1f4be}  Save").clicked() {
                            action = Some(MoodBoardAction::SaveCanvas);
                        }
                        ui.separator();
                        if ui.button("\u{1f4c2}  Load").clicked() {
                            action = Some(MoodBoardAction::LoadCanvas);
                        }
                    });
                });
        });
    action
}

// ── Zoom Controls ──

fn draw_zoom_controls(
    ui: &mut egui::Ui,
    panel_rect: egui::Rect,
    state: &mut MoodBoardState,
    panel_center: egui::Pos2,
) {
    let anchor_pos = egui::pos2(
        panel_rect.right() - 48.0,
        panel_rect.center().y - 60.0,
    );

    egui::Area::new(egui::Id::new("mood_board_zoom"))
        .fixed_pos(anchor_pos)
        .interactable(true)
        .order(egui::Order::Foreground)
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style())
                .corner_radius(8)
                .inner_margin(4)
                .show(ui, |ui| {
                    ui.vertical(|ui| {
                        if ui.small_button("+").on_hover_text("Zoom in").clicked() {
                            state.camera.zoom_at(panel_center, panel_center, 1.3);
                        }
                        let zoom_pct = (state.camera.zoom * 100.0).round() as u32;
                        ui.label(egui::RichText::new(format!("{}%", zoom_pct)).small());
                        if ui.small_button("\u{2212}").on_hover_text("Zoom out").clicked() {
                            state.camera.zoom_at(panel_center, panel_center, 1.0 / 1.3);
                        }
                        ui.separator();
                        if ui.small_button("\u{25a3}").on_hover_text("Fit to screen").clicked() {
                            fit_to_screen(state, panel_rect, panel_center);
                        }
                    });
                });
        });
}

// ── Edge/Connection Rendering ──

fn anchor_screen_pos(
    node: &MoodBoardNode,
    anchor: Anchor,
    camera: &crate::mood_board::MoodBoardCamera,
    panel_center: egui::Pos2,
) -> egui::Pos2 {
    let (bx, by) = anchor.midpoint(node);
    camera.board_to_screen(bx, by, panel_center)
}

/// Number of line segments used to approximate each Bézier curve.
const BEZIER_SEGMENTS: usize = 48;

/// Compute cubic Bézier control points for a sweeping curve between two anchors.
fn bezier_control_points(
    from: egui::Pos2,
    to: egui::Pos2,
    src_anchor: Anchor,
    tgt_anchor: Anchor,
) -> (egui::Pos2, egui::Pos2) {
    let dist = (to - from).length().max(1.0);
    // Control point offset scales with distance, clamped for short/long edges
    let offset = (dist * 0.4).clamp(30.0, 200.0);
    let (sdx, sdy) = src_anchor.outward_dir();
    let (tdx, tdy) = tgt_anchor.outward_dir();
    let cp1 = egui::pos2(from.x + sdx * offset, from.y + sdy * offset);
    let cp2 = egui::pos2(to.x + tdx * offset, to.y + tdy * offset);
    (cp1, cp2)
}

/// Evaluate cubic Bézier at parameter t ∈ [0, 1].
fn bezier_point(p0: egui::Pos2, p1: egui::Pos2, p2: egui::Pos2, p3: egui::Pos2, t: f32) -> egui::Pos2 {
    let u = 1.0 - t;
    let uu = u * u;
    let tt = t * t;
    egui::pos2(
        uu * u * p0.x + 3.0 * uu * t * p1.x + 3.0 * u * tt * p2.x + tt * t * p3.x,
        uu * u * p0.y + 3.0 * uu * t * p1.y + 3.0 * u * tt * p2.y + tt * t * p3.y,
    )
}

/// Tangent direction (unnormalized) of cubic Bézier at parameter t.
fn bezier_tangent(p0: egui::Pos2, p1: egui::Pos2, p2: egui::Pos2, p3: egui::Pos2, t: f32) -> egui::Vec2 {
    let u = 1.0 - t;
    egui::vec2(
        3.0 * u * u * (p1.x - p0.x) + 6.0 * u * t * (p2.x - p1.x) + 3.0 * t * t * (p3.x - p2.x),
        3.0 * u * u * (p1.y - p0.y) + 6.0 * u * t * (p2.y - p1.y) + 3.0 * t * t * (p3.y - p2.y),
    )
}

/// Sample a cubic Bézier curve into a polyline.
fn sample_bezier(p0: egui::Pos2, cp1: egui::Pos2, cp2: egui::Pos2, p3: egui::Pos2) -> Vec<egui::Pos2> {
    (0..=BEZIER_SEGMENTS)
        .map(|i| {
            let t = i as f32 / BEZIER_SEGMENTS as f32;
            bezier_point(p0, cp1, cp2, p3, t)
        })
        .collect()
}

fn draw_edges(
    painter: &egui::Painter,
    state: &MoodBoardState,
    panel_center: egui::Pos2,
) {
    let selected_edge = state.interaction.selected_edge;
    for edge in &state.edges {
        let src = state.nodes.iter().find(|n| n.id == edge.source_node);
        let tgt = state.nodes.iter().find(|n| n.id == edge.target_node);
        let (src, tgt) = match (src, tgt) {
            (Some(s), Some(t)) => (s, t),
            _ => continue,
        };
        let from = anchor_screen_pos(src, edge.source_anchor, &state.camera, panel_center);
        let to = anchor_screen_pos(tgt, edge.target_anchor, &state.camera, panel_center);
        let (cp1, cp2) = bezier_control_points(from, to, edge.source_anchor, edge.target_anchor);

        let is_selected = selected_edge == Some(edge.id);
        let color = if is_selected { EDGE_SELECTED_COLOR } else { EDGE_LINE_COLOR };
        let width = if is_selected { EDGE_LINE_WIDTH + 1.0 } else { EDGE_LINE_WIDTH };

        let points = sample_bezier(from, cp1, cp2, to);
        let stroke = egui::Stroke::new(width, color);
        painter.add(egui::Shape::line(points, stroke));

        // Arrowhead aligned to curve tangent at endpoint
        let tangent = bezier_tangent(from, cp1, cp2, to, 1.0);
        draw_arrowhead(painter, to, tangent, color);
    }
}

/// Draw an arrowhead at `tip` pointing in the direction of `tangent`.
fn draw_arrowhead(
    painter: &egui::Painter,
    tip: egui::Pos2,
    tangent: egui::Vec2,
    color: egui::Color32,
) {
    let len = tangent.length();
    if len < 0.001 { return; }
    let d = tangent / len;
    let perp = egui::vec2(-d.y, d.x);
    let left = tip - d * ARROW_SIZE + perp * ARROW_SIZE * 0.4;
    let right = tip - d * ARROW_SIZE - perp * ARROW_SIZE * 0.4;
    painter.add(egui::Shape::convex_polygon(
        vec![tip, left, right],
        color,
        egui::Stroke::NONE,
    ));
}

fn draw_anchor_dot(
    painter: &egui::Painter,
    state: &MoodBoardState,
    panel_center: egui::Pos2,
) {
    // Draw hover dot on source anchor (when not connecting)
    if let Some((node_id, anchor)) = state.interaction.hovered_anchor {
        if let Some(node) = state.nodes.iter().find(|n| n.id == node_id) {
            let pos = anchor_screen_pos(node, anchor, &state.camera, panel_center);
            painter.circle_filled(pos, ANCHOR_DOT_RADIUS, ANCHOR_DOT_COLOR);
            painter.circle_stroke(pos, ANCHOR_DOT_RADIUS, egui::Stroke::new(1.0, egui::Color32::WHITE));
        }
    }
    // Draw snap dot on target anchor while dragging a connection
    if let Some((node_id, anchor)) = state.interaction.connect_target_anchor {
        if let Some(node) = state.nodes.iter().find(|n| n.id == node_id) {
            let pos = anchor_screen_pos(node, anchor, &state.camera, panel_center);
            // Larger, more prominent target dot
            painter.circle_filled(pos, ANCHOR_DOT_RADIUS * 1.6, ANCHOR_DOT_COLOR);
            painter.circle_stroke(pos, ANCHOR_DOT_RADIUS * 1.6, egui::Stroke::new(2.0, egui::Color32::WHITE));
        }
    }
}

fn draw_connecting_preview(
    painter: &egui::Painter,
    state: &MoodBoardState,
    panel_center: egui::Pos2,
) {
    if let Some(cs) = &state.interaction.connecting {
        if let Some(src) = state.nodes.iter().find(|n| n.id == cs.source_node) {
            let from = anchor_screen_pos(src, cs.source_anchor, &state.camera, panel_center);

            // Snap preview line to target anchor when one is detected
            let (to, tgt_anchor) = if let Some((target_nid, target_a)) = state.interaction.connect_target_anchor {
                if let Some(target_node) = state.nodes.iter().find(|n| n.id == target_nid) {
                    let snap_pos = anchor_screen_pos(target_node, target_a, &state.camera, panel_center);
                    (snap_pos, target_a)
                } else {
                    let cursor = state.camera.board_to_screen(cs.cursor_bx, cs.cursor_by, panel_center);
                    (cursor, preview_target_anchor(from, cursor))
                }
            } else {
                let cursor = state.camera.board_to_screen(cs.cursor_bx, cs.cursor_by, panel_center);
                (cursor, preview_target_anchor(from, cursor))
            };

            let (cp1, cp2) = bezier_control_points(from, to, cs.source_anchor, tgt_anchor);
            let points = sample_bezier(from, cp1, cp2, to);
            painter.add(egui::Shape::line(points, egui::Stroke::new(EDGE_LINE_WIDTH, ANCHOR_DOT_COLOR)));
            let tangent = bezier_tangent(from, cp1, cp2, to, 1.0);
            draw_arrowhead(painter, to, tangent, ANCHOR_DOT_COLOR);
        }
    }
}

/// Guess a plausible target anchor for the connecting preview based on direction.
fn preview_target_anchor(from: egui::Pos2, to: egui::Pos2) -> Anchor {
    let dx = to.x - from.x;
    let dy = to.y - from.y;
    if dx.abs() > dy.abs() {
        if dx > 0.0 { Anchor::West } else { Anchor::East }
    } else {
        if dy > 0.0 { Anchor::North } else { Anchor::South }
    }
}

fn update_anchor_hover(
    ui: &egui::Ui,
    state: &mut MoodBoardState,
    panel_center: egui::Pos2,
) {
    // While connecting, detect target anchors with a generous hit zone
    if state.interaction.connecting.is_some() {
        let pos = match ui.input(|i| i.pointer.latest_pos()) {
            Some(p) => p,
            None => {
                state.interaction.connect_target_anchor = None;
                return;
            }
        };

        let source_node = state.interaction.connecting.as_ref().unwrap().source_node;
        let mut best: Option<(crate::mood_board::NodeId, Anchor, f32)> = None;

        for node in &state.nodes {
            // Skip the source node — can't connect to yourself
            if node.id == source_node {
                continue;
            }
            let anchors = [Anchor::North, Anchor::East, Anchor::South, Anchor::West];
            for &a in &anchors {
                let sp = anchor_screen_pos(node, a, &state.camera, panel_center);
                let dist = (pos - sp).length();
                if dist < ANCHOR_CONNECT_ZONE {
                    if best.is_none() || dist < best.unwrap().2 {
                        best = Some((node.id, a, dist));
                    }
                }
            }
        }

        if let Some((nid, anchor, _)) = best {
            state.interaction.connect_target_anchor = Some((nid, anchor));
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        } else {
            state.interaction.connect_target_anchor = None;
        }
        return;
    }

    // Don't show anchor dots during drag, resize, or text editing
    if state.interaction.drag_state.is_some()
        || state.interaction.editing_text.is_some()
        || state.interaction.press_origin.is_some()
    {
        state.interaction.hovered_anchor = None;
        return;
    }

    let pos = match ui.input(|i| i.pointer.latest_pos()) {
        Some(p) => p,
        None => {
            state.interaction.hovered_anchor = None;
            return;
        }
    };

    let mut best: Option<(crate::mood_board::NodeId, Anchor, f32)> = None;

    for node in &state.nodes {
        let anchors = [Anchor::North, Anchor::East, Anchor::South, Anchor::West];
        for &a in &anchors {
            let sp = anchor_screen_pos(node, a, &state.camera, panel_center);
            let dist = (pos - sp).length();
            if dist < ANCHOR_HOVER_ZONE {
                if best.is_none() || dist < best.unwrap().2 {
                    best = Some((node.id, a, dist));
                }
            }
        }
    }

    if let Some((nid, anchor, _)) = best {
        state.interaction.hovered_anchor = Some((nid, anchor));
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    } else {
        state.interaction.hovered_anchor = None;
    }
}

fn hit_test_edge(
    state: &MoodBoardState,
    panel_center: egui::Pos2,
    screen_pos: egui::Pos2,
) -> Option<crate::mood_board::EdgeId> {
    let mut best_id = None;
    let mut best_dist = EDGE_HIT_TOLERANCE;

    for edge in &state.edges {
        let src = state.nodes.iter().find(|n| n.id == edge.source_node);
        let tgt = state.nodes.iter().find(|n| n.id == edge.target_node);
        let (src, tgt) = match (src, tgt) {
            (Some(s), Some(t)) => (s, t),
            _ => continue,
        };
        let from = anchor_screen_pos(src, edge.source_anchor, &state.camera, panel_center);
        let to = anchor_screen_pos(tgt, edge.target_anchor, &state.camera, panel_center);
        let (cp1, cp2) = bezier_control_points(from, to, edge.source_anchor, edge.target_anchor);
        let dist = point_to_bezier_dist(screen_pos, from, cp1, cp2, to);
        if dist < best_dist {
            best_dist = dist;
            best_id = Some(edge.id);
        }
    }
    best_id
}

/// Minimum distance from point P to a cubic Bézier curve (sampled).
fn point_to_bezier_dist(p: egui::Pos2, p0: egui::Pos2, cp1: egui::Pos2, cp2: egui::Pos2, p3: egui::Pos2) -> f32 {
    let mut min_dist = f32::MAX;
    let steps = BEZIER_SEGMENTS;
    let mut prev = p0;
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let curr = bezier_point(p0, cp1, cp2, p3, t);
        let dist = point_to_segment_dist(p, prev, curr);
        if dist < min_dist {
            min_dist = dist;
        }
        prev = curr;
    }
    min_dist
}

/// Minimum distance from point P to line segment AB.
fn point_to_segment_dist(p: egui::Pos2, a: egui::Pos2, b: egui::Pos2) -> f32 {
    let ab = b - a;
    let ap = p - a;
    let len_sq = ab.length_sq();
    if len_sq < 0.001 {
        return ap.length();
    }
    let t = (ap.x * ab.x + ap.y * ab.y) / len_sq;
    let t = t.clamp(0.0, 1.0);
    let proj = a + ab * t;
    (p - proj).length()
}

fn fit_to_screen(state: &mut MoodBoardState, panel_rect: egui::Rect, _panel_center: egui::Pos2) {
    if state.nodes.is_empty() {
        state.camera.pan_x = 0.0;
        state.camera.pan_y = 0.0;
        state.camera.zoom = 1.0;
        return;
    }

    // Find bounding box of all nodes
    let mut min_x = f32::MAX;
    let mut min_y = f32::MAX;
    let mut max_x = f32::MIN;
    let mut max_y = f32::MIN;
    for node in &state.nodes {
        min_x = min_x.min(node.x);
        min_y = min_y.min(node.y);
        max_x = max_x.max(node.x + node.width);
        max_y = max_y.max(node.y + node.height);
    }

    let content_w = max_x - min_x;
    let content_h = max_y - min_y;
    let margin = 50.0;

    let zoom_x = (panel_rect.width() - margin * 2.0) / content_w.max(1.0);
    let zoom_y = (panel_rect.height() - margin * 2.0) / content_h.max(1.0);
    state.camera.zoom = zoom_x.min(zoom_y).clamp(0.1, 10.0);
    state.camera.pan_x = min_x + content_w / 2.0;
    state.camera.pan_y = min_y + content_h / 2.0;
}

// ── Right-Click Context Menu ──

fn draw_context_menu(
    ui: &mut egui::Ui,
    state: &mut MoodBoardState,
    panel_center: egui::Pos2,
    response: &egui::Response,
) -> Option<MoodBoardAction> {
    let mut action = None;

    // Open on right-click (secondary)
    if response.secondary_clicked() {
        if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
            let (bx, by) = state.camera.screen_to_board(pos, panel_center);
            state.interaction.context_menu_screen_pos = Some(pos);
            state.interaction.context_menu_board_pos = Some((bx, by));
        }
    }

    // Render menu if open
    if let Some(screen_pos) = state.interaction.context_menu_screen_pos {
        let menu_id = egui::Id::new("mood_board_ctx_menu");
        let area_resp = egui::Area::new(menu_id)
            .fixed_pos(screen_pos)
            .interactable(true)
            .order(egui::Order::Foreground)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style())
                    .corner_radius(6)
                    .inner_margin(egui::Margin::same(4))
                    .show(ui, |ui| {
                        ui.set_min_width(140.0);
                        if ui.button("\u{1F4CB}  Paste").clicked() {
                            action = Some(MoodBoardAction::PasteClipboard);
                            state.interaction.context_menu_screen_pos = None;
                        }
                        ui.separator();
                        if ui.button("T  Add Text").clicked() {
                            action = Some(MoodBoardAction::AddText);
                            state.interaction.context_menu_screen_pos = None;
                        }
                        if ui.button("\u{1F5BC}  Add Image").clicked() {
                            action = Some(MoodBoardAction::AddImage);
                            state.interaction.context_menu_screen_pos = None;
                        }
                    });
            });

        // Dismiss on click outside the menu
        let menu_rect = area_resp.response.rect;
        let clicked_outside = ui.input(|i| {
            i.pointer.any_pressed() && i.pointer.latest_pos()
                .map(|p| !menu_rect.contains(p))
                .unwrap_or(false)
        });
        if clicked_outside {
            state.interaction.context_menu_screen_pos = None;
            state.interaction.context_menu_board_pos = None;
        }
    }

    action
}

// ── Iframe sync for WebPage nodes ──

#[cfg(target_arch = "wasm32")]
fn sync_iframes(
    state: &mut MoodBoardState,
    panel_center: egui::Pos2,
    panel_rect: egui::Rect,
) {
    use crate::mood_board::MoodBoardNodeKind;

    let iframe_mgr = &mut state.interaction.iframe_manager;

    // Ensure iframes exist for all WebPage nodes
    for node in &state.nodes {
        if let MoodBoardNodeKind::WebPage { url, .. } = &node.kind {
            iframe_mgr.ensure_iframe(node.id, url);
        }
    }

    // Remove stale iframes (deleted nodes)
    iframe_mgr.cleanup_stale(&state.nodes);

    // Title bar height
    let title_bar_h = webpage_title_bar_height(&state.camera);

    // Sync positions
    iframe_mgr.sync_positions(
        &state.nodes,
        &state.camera,
        panel_center,
        panel_rect,
        title_bar_h,
    );

    // Disable pointer events on iframes during pan, drag, connect, or resize
    let is_busy = state.interaction.is_panning
        || state.interaction.drag_state.is_some()
        || state.interaction.connecting.is_some()
        || state.interaction.context_menu_screen_pos.is_some();
    iframe_mgr.set_interactive(!is_busy);
}
