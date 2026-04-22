//! Floating Character panel for detailed text tool settings.

use crate::font_manager::{TextToolSettings, VerticalAlign};

/// Show the floating Character panel. Returns `true` if any setting changed.
/// `rotation_deg` is an optional mutable ref to the text layer's rotation (None if no text layer active).
pub fn show_character_panel(
    ctx: &egui::Context,
    open: &mut bool,
    settings: &mut TextToolSettings,
    rotation_deg: Option<&mut f32>,
) -> (bool, bool) {  // (settings_changed, rotation_changed)
    let mut changed = false;
    let mut rotation_changed = false;

    let mut panel_open = *open;
    egui::Window::new("Character")
        .open(&mut panel_open)
        .resizable(false)
        .default_width(200.0)
        .show(ctx, |ui| {
            // Line Height
            ui.horizontal(|ui| {
                ui.label("Line Height:");
                let mut lh = settings.line_height_multiplier;
                if ui.add(
                    egui::DragValue::new(&mut lh)
                        .range(0.5..=3.0)
                        .speed(0.02)
                        .fixed_decimals(1)
                        .suffix("x"),
                ).changed() {
                    settings.line_height_multiplier = lh;
                    changed = true;
                }
            });

            // Letter Spacing
            ui.horizontal(|ui| {
                ui.label("Spacing:");
                let mut ls = settings.letter_spacing;
                if ui.add(
                    egui::DragValue::new(&mut ls)
                        .range(-10..=20)
                        .speed(0.2)
                        .suffix("px"),
                ).changed() {
                    settings.letter_spacing = ls;
                    changed = true;
                }
            });

            ui.separator();

            // Fill / Stroke
            ui.horizontal(|ui| {
                if ui.selectable_label(settings.fill_mode, "Fill")
                    .on_hover_text("Solid fill")
                    .clicked()
                {
                    settings.fill_mode = true;
                    changed = true;
                }
                if ui.selectable_label(!settings.fill_mode, "Stroke")
                    .on_hover_text("Outline only")
                    .clicked()
                {
                    settings.fill_mode = false;
                    changed = true;
                }
            });

            // Stroke width (only when in stroke mode)
            if !settings.fill_mode {
                ui.horizontal(|ui| {
                    ui.label("Stroke W:");
                    let mut sw = settings.stroke_width;
                    if ui.add(
                        egui::DragValue::new(&mut sw)
                            .range(1..=8)
                            .speed(0.2)
                            .suffix("px"),
                    ).changed() {
                        settings.stroke_width = sw;
                        changed = true;
                    }
                });
            }

            ui.separator();

            // Text Box (wrapping)
            let mut wrap_enabled = settings.box_width.is_some();
            if ui.checkbox(&mut wrap_enabled, "Wrap Text").changed() {
                if wrap_enabled {
                    settings.box_width = Some(128);
                } else {
                    settings.box_width = None;
                }
                changed = true;
            }

            if let Some(ref mut w) = settings.box_width {
                ui.horizontal(|ui| {
                    ui.label("Width:");
                    let mut width = *w;
                    if ui.add(
                        egui::DragValue::new(&mut width)
                            .range(8..=512)
                            .speed(1.0)
                            .suffix("px"),
                    ).changed() {
                        *w = width;
                        changed = true;
                    }
                });

                // Vertical alignment
                ui.horizontal(|ui| {
                    ui.label("V-Align:");
                    if ui.selectable_label(settings.vertical_align == VerticalAlign::Top, "T")
                        .on_hover_text("Top")
                        .clicked()
                    {
                        settings.vertical_align = VerticalAlign::Top;
                        changed = true;
                    }
                    if ui.selectable_label(settings.vertical_align == VerticalAlign::Middle, "M")
                        .on_hover_text("Middle")
                        .clicked()
                    {
                        settings.vertical_align = VerticalAlign::Middle;
                        changed = true;
                    }
                    if ui.selectable_label(settings.vertical_align == VerticalAlign::Bottom, "B")
                        .on_hover_text("Bottom")
                        .clicked()
                    {
                        settings.vertical_align = VerticalAlign::Bottom;
                        changed = true;
                    }
                });
            }

            // Rotation (only when a text layer is active)
            if let Some(rot) = rotation_deg {
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("Rotation:");
                    let mut r = *rot;
                    if ui.add(
                        egui::DragValue::new(&mut r)
                            .range(-360.0..=360.0)
                            .speed(0.5)
                            .fixed_decimals(1)
                            .suffix("°"),
                    ).changed() {
                        *rot = r;
                        rotation_changed = true;
                    }
                });
            }
        });
    *open = panel_open;

    (changed, rotation_changed)
}
