//! Layer Style dialog — Krita-style two-panel layout.
//! Left panel: effect list with checkboxes. Right panel: parameters for selected effect.

use egui;
use yoyopix_core::{
    BlendMode, Rgba, LayerStyle,
    DropShadowStyle, InnerShadowStyle, OuterGlowStyle, InnerGlowStyle, StrokeStyle,
    InnerGlowSource, StrokePosition,
};
use crate::document::Document;

/// The 5 effect slots.
const EFFECT_NAMES: [&str; 5] = [
    "Drop Shadow",
    "Inner Shadow",
    "Outer Glow",
    "Inner Glow",
    "Stroke",
];

/// Result of showing the dialog: whether we should push an undo entry.
pub enum LayerStyleDialogResult {
    /// Dialog still open, no action needed.
    Open,
    /// User clicked OK — push undo, keep style changes.
    Confirmed,
    /// User clicked Cancel — revert style changes, no undo.
    Cancelled,
}

/// Show the Layer Style dialog window. Call each frame while `doc.show_layer_style_dialog` is true.
pub fn show_layer_style_dialog(ctx: &egui::Context, doc: &mut Document) -> LayerStyleDialogResult {
    if !doc.show_layer_style_dialog {
        return LayerStyleDialogResult::Open;
    }

    let editing = match doc.layer_style_editing.as_mut() {
        Some(e) => e as *mut LayerStyle,
        None => return LayerStyleDialogResult::Open,
    };
    // SAFETY: We need mutable access to editing while also reading doc fields.
    // The editing field is only accessed through this pointer within this function.
    let editing = unsafe { &mut *editing };

    let mut result = LayerStyleDialogResult::Open;
    let mut changed = false;

    egui::Window::new("Layer Style")
        .collapsible(false)
        .resizable(false)
        .default_width(520.0)
        .default_pos(ctx.screen_rect().center() - egui::vec2(260.0, 200.0)) // screen_rect deprecated in 0.33, fix post-compile
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                // ─── Left panel: effect list ───
                ui.vertical(|ui| {
                    ui.set_min_width(140.0);
                    ui.set_max_width(140.0);

                    for (idx, name) in EFFECT_NAMES.iter().enumerate() {
                        let is_enabled = effect_is_enabled(editing, idx);
                        let is_selected = doc.layer_style_selected_effect == idx;

                        ui.horizontal(|ui| {
                            let mut checked = is_enabled;
                            if ui.checkbox(&mut checked, "").changed() {
                                toggle_effect(editing, idx, checked);
                                changed = true;
                            }

                            if ui.selectable_label(is_selected, *name).clicked() {
                                doc.layer_style_selected_effect = idx;
                                // If clicking on a None effect, create it with defaults
                                if !effect_exists(editing, idx) {
                                    create_effect_defaults(editing, idx);
                                    changed = true;
                                }
                            }
                        });
                    }
                });

                ui.separator();

                // ─── Right panel: parameters ───
                ui.vertical(|ui| {
                    ui.set_min_width(340.0);
                    let sel = doc.layer_style_selected_effect;
                    ui.heading(EFFECT_NAMES[sel]);
                    ui.separator();

                    match sel {
                        0 => {
                            if let Some(ref mut ds) = editing.drop_shadow {
                                changed |= show_drop_shadow_params(ui, ds);
                            } else {
                                ui.label("Click the checkbox to enable this effect.");
                            }
                        }
                        1 => {
                            if let Some(ref mut is) = editing.inner_shadow {
                                changed |= show_inner_shadow_params(ui, is);
                            } else {
                                ui.label("Click the checkbox to enable this effect.");
                            }
                        }
                        2 => {
                            if let Some(ref mut og) = editing.outer_glow {
                                changed |= show_outer_glow_params(ui, og);
                            } else {
                                ui.label("Click the checkbox to enable this effect.");
                            }
                        }
                        3 => {
                            if let Some(ref mut ig) = editing.inner_glow {
                                changed |= show_inner_glow_params(ui, ig);
                            } else {
                                ui.label("Click the checkbox to enable this effect.");
                            }
                        }
                        4 => {
                            if let Some(ref mut st) = editing.stroke {
                                changed |= show_stroke_params(ui, st);
                            } else {
                                ui.label("Click the checkbox to enable this effect.");
                            }
                        }
                        _ => {}
                    }
                });
            });

            ui.add_space(8.0);
            ui.separator();

            // ─── OK / Cancel buttons ───
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Cancel").clicked() {
                        result = LayerStyleDialogResult::Cancelled;
                    }
                    if ui.button("  OK  ").clicked() {
                        result = LayerStyleDialogResult::Confirmed;
                    }
                });
            });
        });

    // Live preview: apply style changes to the layer immediately
    if changed {
        if let (Some(target_id), Some(ref editing_style)) =
            (doc.layer_style_target_layer, &doc.layer_style_editing)
        {
            if let Some(layer) = doc.sprite.get_layer_mut(target_id) {
                layer.common_mut().style = editing_style.clone();
                doc.needs_recomposite = true;
            }
        }
    }

    result
}

// ─── Effect helpers ──────────────────────────────────────────────────────────

fn effect_exists(style: &LayerStyle, idx: usize) -> bool {
    match idx {
        0 => style.drop_shadow.is_some(),
        1 => style.inner_shadow.is_some(),
        2 => style.outer_glow.is_some(),
        3 => style.inner_glow.is_some(),
        4 => style.stroke.is_some(),
        _ => false,
    }
}

fn effect_is_enabled(style: &LayerStyle, idx: usize) -> bool {
    match idx {
        0 => style.drop_shadow.as_ref().is_some_and(|s| s.enabled),
        1 => style.inner_shadow.as_ref().is_some_and(|s| s.enabled),
        2 => style.outer_glow.as_ref().is_some_and(|s| s.enabled),
        3 => style.inner_glow.as_ref().is_some_and(|s| s.enabled),
        4 => style.stroke.as_ref().is_some_and(|s| s.enabled),
        _ => false,
    }
}

fn toggle_effect(style: &mut LayerStyle, idx: usize, enabled: bool) {
    match idx {
        0 => {
            if enabled && style.drop_shadow.is_none() {
                style.drop_shadow = Some(DropShadowStyle::default());
            }
            if let Some(ref mut s) = style.drop_shadow {
                s.enabled = enabled;
            }
        }
        1 => {
            if enabled && style.inner_shadow.is_none() {
                style.inner_shadow = Some(InnerShadowStyle::default());
            }
            if let Some(ref mut s) = style.inner_shadow {
                s.enabled = enabled;
            }
        }
        2 => {
            if enabled && style.outer_glow.is_none() {
                style.outer_glow = Some(OuterGlowStyle::default());
            }
            if let Some(ref mut s) = style.outer_glow {
                s.enabled = enabled;
            }
        }
        3 => {
            if enabled && style.inner_glow.is_none() {
                style.inner_glow = Some(InnerGlowStyle::default());
            }
            if let Some(ref mut s) = style.inner_glow {
                s.enabled = enabled;
            }
        }
        4 => {
            if enabled && style.stroke.is_none() {
                style.stroke = Some(StrokeStyle::default());
            }
            if let Some(ref mut s) = style.stroke {
                s.enabled = enabled;
            }
        }
        _ => {}
    }
}

fn create_effect_defaults(style: &mut LayerStyle, idx: usize) {
    match idx {
        0 => { if style.drop_shadow.is_none() { style.drop_shadow = Some(DropShadowStyle::default()); } }
        1 => { if style.inner_shadow.is_none() { style.inner_shadow = Some(InnerShadowStyle::default()); } }
        2 => { if style.outer_glow.is_none() { style.outer_glow = Some(OuterGlowStyle::default()); } }
        3 => { if style.inner_glow.is_none() { style.inner_glow = Some(InnerGlowStyle::default()); } }
        4 => { if style.stroke.is_none() { style.stroke = Some(StrokeStyle::default()); } }
        _ => {}
    }
}

// ─── Blend mode UI helpers ───────────────────────────────────────────────────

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

fn all_blend_modes() -> &'static [BlendMode] {
    &[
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

fn show_blend_mode_combo(ui: &mut egui::Ui, id_salt: &str, mode: &mut BlendMode) -> bool {
    let mut changed = false;
    let current = *mode;
    egui::ComboBox::from_id_salt(id_salt)
        .selected_text(blend_mode_name(current))
        .width(120.0)
        .show_ui(ui, |ui| {
            for &m in all_blend_modes() {
                if ui.selectable_label(current == m, blend_mode_name(m)).clicked() {
                    *mode = m;
                    changed = true;
                }
            }
        });
    changed
}

fn show_color_button(ui: &mut egui::Ui, _id_salt: &str, color: &mut Rgba) -> bool {
    let mut egui_color = egui::Color32::from_rgb(color.r, color.g, color.b);
    let response = ui.color_edit_button_srgba(&mut egui_color);
    if response.changed() {
        color.r = egui_color.r();
        color.g = egui_color.g();
        color.b = egui_color.b();
        true
    } else {
        false
    }
}

fn show_opacity_slider(ui: &mut egui::Ui, opacity: &mut u8) -> bool {
    let mut pct = (*opacity as f32 / 255.0 * 100.0).round() as u32;
    let changed = ui.add(
        egui::Slider::new(&mut pct, 0..=100).suffix(" %").text("Opacity"),
    ).changed();
    if changed {
        *opacity = (pct as f32 / 100.0 * 255.0).round() as u8;
    }
    changed
}

// ─── Parameter panels ────────────────────────────────────────────────────────

fn show_drop_shadow_params(ui: &mut egui::Ui, ds: &mut DropShadowStyle) -> bool {
    let mut changed = false;

    ui.horizontal(|ui| {
        ui.label("Blend Mode:");
        changed |= show_blend_mode_combo(ui, "ds_blend", &mut ds.blend_mode);
        ui.label("Color:");
        changed |= show_color_button(ui, "ds_color", &mut ds.color);
    });

    changed |= show_opacity_slider(ui, &mut ds.opacity);

    ui.horizontal(|ui| {
        ui.label("Angle:");
        let mut angle = ds.angle_deg as i32;
        if ui.add(egui::DragValue::new(&mut angle).range(0..=360).suffix("°").speed(1.0)).changed() {
            ds.angle_deg = angle as f32;
            changed = true;
        }
    });

    ui.horizontal(|ui| {
        ui.label("Distance:");
        changed |= ui.add(egui::DragValue::new(&mut ds.distance).range(0..=500).suffix(" px").speed(0.5)).changed();
    });

    ui.horizontal(|ui| {
        ui.label("Spread:");
        let mut spread = ds.spread as u32;
        if ui.add(egui::DragValue::new(&mut spread).range(0..=100).suffix(" %").speed(0.5)).changed() {
            ds.spread = spread as u8;
            changed = true;
        }
    });

    ui.horizontal(|ui| {
        ui.label("Size:");
        changed |= ui.add(egui::DragValue::new(&mut ds.size).range(0..=100).suffix(" px").speed(0.5)).changed();
    });

    changed |= ui.checkbox(&mut ds.layer_knocks_out, "Layer knocks out Drop Shadow").changed();

    changed
}

fn show_inner_shadow_params(ui: &mut egui::Ui, is: &mut InnerShadowStyle) -> bool {
    let mut changed = false;

    ui.horizontal(|ui| {
        ui.label("Blend Mode:");
        changed |= show_blend_mode_combo(ui, "is_blend", &mut is.blend_mode);
        ui.label("Color:");
        changed |= show_color_button(ui, "is_color", &mut is.color);
    });

    changed |= show_opacity_slider(ui, &mut is.opacity);

    ui.horizontal(|ui| {
        ui.label("Angle:");
        let mut angle = is.angle_deg as i32;
        if ui.add(egui::DragValue::new(&mut angle).range(0..=360).suffix("°").speed(1.0)).changed() {
            is.angle_deg = angle as f32;
            changed = true;
        }
    });

    ui.horizontal(|ui| {
        ui.label("Distance:");
        changed |= ui.add(egui::DragValue::new(&mut is.distance).range(0..=500).suffix(" px").speed(0.5)).changed();
    });

    ui.horizontal(|ui| {
        ui.label("Spread:");
        let mut spread = is.spread as u32;
        if ui.add(egui::DragValue::new(&mut spread).range(0..=100).suffix(" %").speed(0.5)).changed() {
            is.spread = spread as u8;
            changed = true;
        }
    });

    ui.horizontal(|ui| {
        ui.label("Size:");
        changed |= ui.add(egui::DragValue::new(&mut is.size).range(0..=100).suffix(" px").speed(0.5)).changed();
    });

    changed
}

fn show_outer_glow_params(ui: &mut egui::Ui, og: &mut OuterGlowStyle) -> bool {
    let mut changed = false;

    ui.horizontal(|ui| {
        ui.label("Blend Mode:");
        changed |= show_blend_mode_combo(ui, "og_blend", &mut og.blend_mode);
        ui.label("Color:");
        changed |= show_color_button(ui, "og_color", &mut og.color);
    });

    changed |= show_opacity_slider(ui, &mut og.opacity);

    ui.horizontal(|ui| {
        ui.label("Spread:");
        let mut spread = og.spread as u32;
        if ui.add(egui::DragValue::new(&mut spread).range(0..=100).suffix(" %").speed(0.5)).changed() {
            og.spread = spread as u8;
            changed = true;
        }
    });

    ui.horizontal(|ui| {
        ui.label("Size:");
        changed |= ui.add(egui::DragValue::new(&mut og.size).range(0..=100).suffix(" px").speed(0.5)).changed();
    });

    changed
}

fn show_inner_glow_params(ui: &mut egui::Ui, ig: &mut InnerGlowStyle) -> bool {
    let mut changed = false;

    ui.horizontal(|ui| {
        ui.label("Blend Mode:");
        changed |= show_blend_mode_combo(ui, "ig_blend", &mut ig.blend_mode);
        ui.label("Color:");
        changed |= show_color_button(ui, "ig_color", &mut ig.color);
    });

    changed |= show_opacity_slider(ui, &mut ig.opacity);

    ui.horizontal(|ui| {
        ui.label("Spread:");
        let mut spread = ig.spread as u32;
        if ui.add(egui::DragValue::new(&mut spread).range(0..=100).suffix(" %").speed(0.5)).changed() {
            ig.spread = spread as u8;
            changed = true;
        }
    });

    ui.horizontal(|ui| {
        ui.label("Size:");
        changed |= ui.add(egui::DragValue::new(&mut ig.size).range(0..=100).suffix(" px").speed(0.5)).changed();
    });

    ui.horizontal(|ui| {
        ui.label("Source:");
        if ui.selectable_label(ig.source == InnerGlowSource::Edge, "Edge").clicked() {
            ig.source = InnerGlowSource::Edge;
            changed = true;
        }
        if ui.selectable_label(ig.source == InnerGlowSource::Center, "Center").clicked() {
            ig.source = InnerGlowSource::Center;
            changed = true;
        }
    });

    changed
}

fn show_stroke_params(ui: &mut egui::Ui, st: &mut StrokeStyle) -> bool {
    let mut changed = false;

    ui.horizontal(|ui| {
        ui.label("Size:");
        changed |= ui.add(egui::DragValue::new(&mut st.size).range(1..=100).suffix(" px").speed(0.5)).changed();
    });

    ui.horizontal(|ui| {
        ui.label("Position:");
        if ui.selectable_label(st.position == StrokePosition::Outside, "Outside").clicked() {
            st.position = StrokePosition::Outside;
            changed = true;
        }
        if ui.selectable_label(st.position == StrokePosition::Inside, "Inside").clicked() {
            st.position = StrokePosition::Inside;
            changed = true;
        }
        if ui.selectable_label(st.position == StrokePosition::Center, "Center").clicked() {
            st.position = StrokePosition::Center;
            changed = true;
        }
    });

    ui.horizontal(|ui| {
        ui.label("Blend Mode:");
        changed |= show_blend_mode_combo(ui, "st_blend", &mut st.blend_mode);
        ui.label("Color:");
        changed |= show_color_button(ui, "st_color", &mut st.color);
    });

    changed |= show_opacity_slider(ui, &mut st.opacity);

    changed
}
