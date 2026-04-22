//! Reference Inspector bar — the context-sensitive row of controls that
//! appears in place of the tool options bar when the active layer is a
//! live-capture Reference layer.
//!
//! Keeps the bar compact: position (X/Y), size (W/H), uniform scale %, flip
//! toggles, opacity, pixel-snap, and the two most useful shortcut actions
//! (Fit to canvas, Reset crop). Re-pick / disconnect live in the Layers panel
//! right-click menu.
//!
//! All edits go straight into the supplied `ReferenceLayer` (by &mut); the
//! caller re-composites when any `ReferenceAction::Changed` is returned.

use egui;
use yoyopix_core::ReferenceLayer;

pub enum ReferenceAction {
    /// Position / size / opacity / flip / snap changed — needs recomposite.
    Changed,
    /// Fit to canvas — scale to fit inside canvas, preserve aspect, align to anchor.
    FitToCanvas,
    /// Grab the current live frame into `frozen_frame`; display uses it until unfrozen.
    Freeze,
    /// Drop the frozen frame; resume showing the live stream.
    Unfreeze,
    /// Create a new Image layer from the current frame (live or frozen) at the
    /// reference's canvas pos/size with flip applied.
    Snapshot,
}

/// 9-point anchor used for scale / fit alignment. Matches the typical pivot
/// grid seen in image editors.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Anchor {
    TopLeft, Top, TopRight,
    Left, Center, Right,
    BottomLeft, Bottom, BottomRight,
}

impl Anchor {
    /// Unit offsets (0..1). The anchor point is at `(pos_x + ax*w, pos_y + ay*h)`.
    fn unit(self) -> (f32, f32) {
        match self {
            Anchor::TopLeft => (0.0, 0.0),
            Anchor::Top => (0.5, 0.0),
            Anchor::TopRight => (1.0, 0.0),
            Anchor::Left => (0.0, 0.5),
            Anchor::Center => (0.5, 0.5),
            Anchor::Right => (1.0, 0.5),
            Anchor::BottomLeft => (0.0, 1.0),
            Anchor::Bottom => (0.5, 1.0),
            Anchor::BottomRight => (1.0, 1.0),
        }
    }
}

pub fn reference_inspector_bar(
    ui: &mut egui::Ui,
    layer: &mut ReferenceLayer,
    canvas_w: u32,
    canvas_h: u32,
    anchor: &mut Anchor,
) -> Option<ReferenceAction> {
    let mut action: Option<ReferenceAction> = None;

    ui.horizontal(|ui| {
        ui.set_height(24.0);

        ui.label("Ref:");

        // ── Position ──
        ui.label("X");
        if ui.add(egui::DragValue::new(&mut layer.pos_x).speed(1.0)).changed() {
            action = Some(ReferenceAction::Changed);
        }
        ui.label("Y");
        if ui.add(egui::DragValue::new(&mut layer.pos_y).speed(1.0)).changed() {
            action = Some(ReferenceAction::Changed);
        }

        ui.separator();

        // ── Size ──
        ui.label("W");
        let mut w = layer.display_w as i64;
        if ui
            .add(egui::DragValue::new(&mut w).speed(1.0).range(1..=16_384))
            .changed()
        {
            layer.display_w = w.max(1) as u32;
            action = Some(ReferenceAction::Changed);
        }
        ui.label("H");
        let mut h = layer.display_h as i64;
        if ui
            .add(egui::DragValue::new(&mut h).speed(1.0).range(1..=16_384))
            .changed()
        {
            layer.display_h = h.max(1) as u32;
            action = Some(ReferenceAction::Changed);
        }

        ui.separator();

        // ── Uniform scale % ──
        // Based on crop_w (the native cropped source width). Editing scale
        // resizes both display dims to the same aspect-preserving ratio.
        let (base_w, base_h) = if layer.crop_w > 0 && layer.crop_h > 0 {
            (layer.crop_w, layer.crop_h)
        } else {
            (layer.source_w.max(1), layer.source_h.max(1))
        };
        let mut scale_pct: f32 = if base_w > 0 {
            (layer.display_w as f32 / base_w as f32) * 100.0
        } else {
            100.0
        };
        ui.label("Scale");
        if ui
            .add(
                egui::DragValue::new(&mut scale_pct)
                    .speed(1.0)
                    .range(1.0..=10_000.0)
                    .suffix("%"),
            )
            .changed()
        {
            let s = scale_pct.max(0.01) / 100.0;
            // Anchor-aware resize: keep the anchor point fixed on the canvas.
            let (ax, ay) = anchor.unit();
            let anchor_cx = layer.pos_x as f32 + layer.display_w as f32 * ax;
            let anchor_cy = layer.pos_y as f32 + layer.display_h as f32 * ay;
            let new_w = ((base_w as f32 * s).round() as u32).max(1);
            let new_h = ((base_h as f32 * s).round() as u32).max(1);
            layer.display_w = new_w;
            layer.display_h = new_h;
            layer.pos_x = (anchor_cx - new_w as f32 * ax).round() as i32;
            layer.pos_y = (anchor_cy - new_h as f32 * ay).round() as i32;
            action = Some(ReferenceAction::Changed);
        }

        ui.separator();

        // ── Flip ──
        if ui
            .selectable_label(layer.flip_h, "↔")
            .on_hover_text("Flip horizontal")
            .clicked()
        {
            layer.flip_h = !layer.flip_h;
            action = Some(ReferenceAction::Changed);
        }
        if ui
            .selectable_label(layer.flip_v, "↕")
            .on_hover_text("Flip vertical")
            .clicked()
        {
            layer.flip_v = !layer.flip_v;
            action = Some(ReferenceAction::Changed);
        }

        ui.separator();

        // ── Opacity (0..255 shown as 0..100 %) ──
        let mut opac_pct = (layer.common.opacity as f32 / 255.0 * 100.0).round() as i32;
        ui.label("Opacity");
        if ui
            .add(
                egui::DragValue::new(&mut opac_pct)
                    .speed(1.0)
                    .range(0..=100)
                    .suffix("%"),
            )
            .changed()
        {
            layer.common.opacity =
                ((opac_pct.clamp(0, 100) as f32 / 100.0) * 255.0).round() as u8;
            action = Some(ReferenceAction::Changed);
        }

        ui.separator();

        // ── Pixel snap ──
        if ui
            .checkbox(&mut layer.pixel_snap, "Snap")
            .on_hover_text("Snap position / size to integer canvas pixels")
            .changed()
        {
            action = Some(ReferenceAction::Changed);
        }

        ui.separator();

        // ── Z-order: Front (on top) vs Back (baked under drawing layers) ──
        // "Front" is the rotoscoping default — trace lines over the footage.
        // "Back" lets the user draw on another layer and see their strokes
        //        composite above the reference (handy for cleanup / colouring).
        ui.label("Z");
        let front_resp = ui.selectable_label(layer.on_top, "Front");
        if front_resp.clicked() && !layer.on_top {
            layer.on_top = true;
            action = Some(ReferenceAction::Changed);
        }
        front_resp.on_hover_text("Reference paints on top — draw underneath it");
        let back_resp = ui.selectable_label(!layer.on_top, "Back");
        if back_resp.clicked() && layer.on_top {
            layer.on_top = false;
            action = Some(ReferenceAction::Changed);
        }
        back_resp.on_hover_text("Reference sits behind drawings — strokes on other layers paint on top");

        ui.separator();

        // ── 9-dot anchor picker ──
        // Tiny 3×3 grid of toggle buttons — the selected one is the pivot for
        // scale % and Fit. Defaults to Center, which is usually what you want.
        ui.label("Anchor");
        show_anchor_picker(ui, anchor);

        ui.separator();

        // ── Fit to canvas ──
        if ui
            .button("Fit")
            .on_hover_text("Fit reference inside canvas, preserving aspect, aligned to anchor")
            .clicked()
        {
            let _ = (canvas_w, canvas_h); // applied by caller
            action = Some(ReferenceAction::FitToCanvas);
        }

        ui.separator();

        // ── Freeze / Unfreeze ──
        // Capture the current live frame and show it statically. Stream keeps
        // streaming underneath so Unfreeze immediately resumes live.
        let is_frozen = layer.frozen_frame.is_some();
        let streaming = layer.state == yoyopix_core::ReferenceState::Streaming;
        let freeze_label = if is_frozen { "Unfreeze" } else { "Freeze" };
        let freeze_resp = ui.add_enabled(streaming || is_frozen, egui::Button::new(freeze_label));
        if freeze_resp.clicked() {
            action = Some(if is_frozen { ReferenceAction::Unfreeze } else { ReferenceAction::Freeze });
        }
        freeze_resp.on_hover_text(if is_frozen {
            "Drop the frozen frame and show the live stream again"
        } else {
            "Grab the current frame and display it statically"
        });

        // ── Snapshot → image layer ──
        // Produces a normal pixel layer from whatever the ref is showing
        // (live OR frozen) at the current display transform.
        let snapshot_resp = ui.add_enabled(streaming || is_frozen, egui::Button::new("Snapshot"));
        if snapshot_resp.clicked() {
            action = Some(ReferenceAction::Snapshot);
        }
        snapshot_resp.on_hover_text("Create an image layer from the current frame at the reference's position, size and flip");

        // Connection indicator on the far right
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let streaming = layer.state == yoyopix_core::ReferenceState::Streaming;
            let (text, color) = if streaming {
                ("● Streaming", egui::Color32::from_rgb(80, 200, 120))
            } else {
                ("○ Disconnected", egui::Color32::from_rgb(200, 100, 100))
            };
            ui.colored_label(color, text);
        });
    });

    action
}

/// Apply `FitToCanvas`: scale the reference so it fits inside the canvas,
/// preserving aspect ratio. The anchor point determines where in the canvas
/// the fitted reference is aligned (e.g. TopLeft keeps it at 0,0; Center
/// centers it; BottomRight pins it to the bottom-right corner).
pub fn apply_fit_to_canvas(
    layer: &mut ReferenceLayer,
    canvas_w: u32,
    canvas_h: u32,
    anchor: Anchor,
) {
    if canvas_w == 0 || canvas_h == 0 {
        return;
    }
    let (sw, sh) = if layer.crop_w > 0 && layer.crop_h > 0 {
        (layer.crop_w, layer.crop_h)
    } else if layer.source_w > 0 && layer.source_h > 0 {
        (layer.source_w, layer.source_h)
    } else {
        return;
    };
    let s = (canvas_w as f32 / sw as f32).min(canvas_h as f32 / sh as f32);
    let dw = ((sw as f32 * s).round() as u32).max(1);
    let dh = ((sh as f32 * s).round() as u32).max(1);
    layer.display_w = dw;
    layer.display_h = dh;
    let (ax, ay) = anchor.unit();
    // Anchor point on canvas = (canvas * anchor), on layer = (pos + size * anchor).
    // Solve for pos.
    layer.pos_x = (canvas_w as f32 * ax - dw as f32 * ax).round() as i32;
    layer.pos_y = (canvas_h as f32 * ay - dh as f32 * ay).round() as i32;
}

/// 3×3 grid of tiny toggle buttons. Selected anchor is highlighted.
fn show_anchor_picker(ui: &mut egui::Ui, anchor: &mut Anchor) {
    // Inspector bar is a single row (~22–24 px interior), so keep the
    // 3×3 dot grid compact enough that the bottom row isn't clipped.
    const DOT: f32 = 6.0;
    const GAP: f32 = 2.0;
    let cell = DOT + GAP;
    let total = cell * 3.0 - GAP;
    let (rect, _resp) =
        ui.allocate_exact_size(egui::vec2(total, total), egui::Sense::hover());
    let painter = ui.painter_at(rect);

    let cells: [[Anchor; 3]; 3] = [
        [Anchor::TopLeft, Anchor::Top, Anchor::TopRight],
        [Anchor::Left, Anchor::Center, Anchor::Right],
        [Anchor::BottomLeft, Anchor::Bottom, Anchor::BottomRight],
    ];

    let accent = ui.visuals().selection.bg_fill;
    let idle = ui.visuals().weak_text_color();
    let hover = ui.visuals().strong_text_color();

    for row in 0..3 {
        for col in 0..3 {
            let a = cells[row][col];
            let min = rect.min + egui::vec2(col as f32 * cell, row as f32 * cell);
            let cell_rect = egui::Rect::from_min_size(min, egui::vec2(DOT, DOT));
            let id = ui.make_persistent_id(("ref_anchor", row, col));
            let resp = ui.interact(cell_rect, id, egui::Sense::click());
            let selected = *anchor == a;
            let color = if selected {
                accent
            } else if resp.hovered() {
                hover
            } else {
                idle
            };
            painter.rect_filled(cell_rect, 1.5, color);
            if resp.clicked() {
                *anchor = a;
            }
            if resp.hovered() {
                resp.on_hover_text(anchor_tooltip(a));
            }
        }
    }
}

fn anchor_tooltip(a: Anchor) -> &'static str {
    match a {
        Anchor::TopLeft => "Top-left",
        Anchor::Top => "Top",
        Anchor::TopRight => "Top-right",
        Anchor::Left => "Left",
        Anchor::Center => "Center",
        Anchor::Right => "Right",
        Anchor::BottomLeft => "Bottom-left",
        Anchor::Bottom => "Bottom",
        Anchor::BottomRight => "Bottom-right",
    }
}
