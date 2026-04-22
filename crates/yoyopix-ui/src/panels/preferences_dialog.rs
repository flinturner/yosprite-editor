//! Preferences dialog — two-panel layout with section list and settings.

use egui;
use crate::app::{PreferencesDialogState, PreferencesSettings, PreferencesSection, BrushPreviewMode};

const SECTION_NAMES: [(&str, PreferencesSection); 6] = [
    ("General", PreferencesSection::General),
    ("Themes", PreferencesSection::Themes),
    ("Background", PreferencesSection::Background),
    ("Grid", PreferencesSection::Grid),
    ("Cursor", PreferencesSection::Cursor),
    ("Undo", PreferencesSection::Undo),
];

/// Show the Preferences dialog. Returns `true` if any setting changed this frame.
pub(crate) fn show_preferences_dialog(
    ctx: &egui::Context,
    dialog: &mut PreferencesDialogState,
    settings: &mut PreferencesSettings,
) -> bool {
    if !dialog.open { return false; }

    let mut changed = false;
    let mut open = dialog.open; // local copy avoids borrow conflict with closure

    // .open() gives a standard title-bar X button
    egui::Window::new("Preferences")
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_width(560.0)
        .default_height(500.0)
        .default_pos(ctx.screen_rect().center() - egui::vec2(280.0, 250.0))
        .show(ctx, |ui| {
            // Reserve space for the bottom button bar
            let panel_height = (ui.available_height() - 40.0).max(100.0);

            // Two-panel layout
            ui.horizontal(|ui| {
                // ── Left panel: section list ──
                ui.vertical(|ui| {
                    ui.set_min_width(120.0);
                    ui.set_max_width(120.0);
                    ui.set_min_height(panel_height);

                    for (name, section) in &SECTION_NAMES {
                        let selected = dialog.selected_section == *section;
                        if ui.selectable_label(selected, *name).clicked() {
                            dialog.selected_section = *section;
                        }
                    }
                });

                ui.separator();

                // ── Right panel: fills available height, scrollable ──
                ui.vertical(|ui| {
                    ui.set_min_width(380.0);
                    ui.set_max_width(400.0);

                    egui::ScrollArea::vertical()
                        .max_height(panel_height)
                        .show(ui, |ui| {
                        match dialog.selected_section {
                            PreferencesSection::General => {
                                show_general_section(ui, ctx, settings, dialog, &mut changed);
                            }

                            PreferencesSection::Themes => {
                                show_themes_section(ui, ctx, dialog);
                            }

                            PreferencesSection::Background => {
                                show_background_section(ui, settings, &mut changed);
                            }

                            PreferencesSection::Grid => {
                                show_grid_section(ui, settings, &mut changed);
                            }

                            PreferencesSection::Cursor => {
                                show_cursor_section(ui, settings, &mut changed);
                            }

                            PreferencesSection::Undo => {
                                show_undo_section(ui, settings, &mut changed);
                            }
                        }
                    });
                });
            });

            ui.add_space(4.0);
            ui.separator();
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.button("Reset to Defaults").clicked() {
                    settings.reset();
                    if settings.dark_mode {
                        ctx.set_visuals(egui::Visuals::dark());
                    } else {
                        ctx.set_visuals(egui::Visuals::light());
                    }
                    crate::web_storage::save_theme(settings.dark_mode);
                    changed = true;
                }
            });
        });

    dialog.open = open; // write back (X button may have set it to false)

    changed
}

// ── General Section ──────────────────────────────────────────────────────────

fn show_general_section(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    settings: &mut PreferencesSettings,
    dialog: &mut PreferencesDialogState,
    changed: &mut bool,
) {
    ui.heading("General");
    ui.add_space(8.0);

    // ── Theme Mode ──
    let is_dark = settings.dark_mode;
    ui.horizontal(|ui| {
        ui.label("Theme Mode:");
        if ui.selectable_label(!is_dark, "Light").clicked() {
            settings.dark_mode = false;
            ctx.set_visuals(egui::Visuals::light());
            crate::web_storage::save_theme(false);
            *changed = true;
        }
        if ui.selectable_label(is_dark, "Dark").clicked() {
            settings.dark_mode = true;
            ctx.set_visuals(egui::Visuals::dark());
            crate::web_storage::save_theme(true);
            *changed = true;
        }
    });

    // ── UI Scale ──
    // The scale is staged: the DragValue edits a pending value, and the actual
    // pixels_per_point is only applied when the user releases the drag or
    // presses Reset. This prevents the window from jumping while dragging.
    ui.add_space(12.0);
    ui.separator();
    ui.add_space(4.0);
    ui.heading("UI Scale");

    let live_ppp = ctx.pixels_per_point();
    let mut ppp = dialog.pending_ppp.unwrap_or(live_ppp);

    ui.horizontal(|ui| {
        ui.label("Pixels per point:");
        let resp = ui.add(egui::DragValue::new(&mut ppp).range(0.5..=4.0).speed(0.02));
        if resp.changed() {
            dialog.pending_ppp = Some(ppp);
        }
        // Apply when drag ends or text input is committed
        if resp.drag_stopped() || resp.lost_focus() {
            if let Some(val) = dialog.pending_ppp.take() {
                ctx.set_pixels_per_point(val);
                crate::web_storage::save_pixels_per_point(val);
            }
        }
        if ui.button("Reset").clicked() {
            dialog.pending_ppp = None;
            ctx.set_pixels_per_point(1.0);
            crate::web_storage::save_pixels_per_point(1.0);
        }
    });
    if dialog.pending_ppp.is_some() {
        ui.small("Release to apply.");
    }

    // ── Renderer ──
    ui.add_space(12.0);
    ui.separator();
    ui.add_space(4.0);
    ui.heading("Renderer");
    ui.label("Backend: wgpu (WebGPU / WebGL)");

    // ── Screen ──
    ui.add_space(12.0);
    ui.separator();
    ui.add_space(4.0);
    ui.heading("Screen");
    ui.label(format!("Pixels per point: {:.2}", live_ppp));
    #[allow(deprecated)]
    let screen = ctx.screen_rect();
    ui.label(format!(
        "Screen size: {:.0} x {:.0} pts ({:.0} x {:.0} px)",
        screen.width(),
        screen.height(),
        screen.width() * live_ppp,
        screen.height() * live_ppp,
    ));
}

// ── Themes Section ───────────────────────────────────────────────────────────

fn show_themes_section(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    dialog: &mut PreferencesDialogState,
) {
    ui.heading("Theme Style");
    ui.add_space(8.0);

    // Export / Import buttons
    ui.horizontal(|ui| {
        if ui.button("Export Theme...").clicked() {
            export_theme(ctx);
        }
        if ui.button("Import Theme...").clicked() {
            dialog.import_pending = true;
        }
    });

    ui.add_space(8.0);
    ui.separator();
    ui.add_space(8.0);

    // Determine current theme for the style editor
    let current_theme = if ctx.global_style().visuals.dark_mode {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };

    // Snapshot style before editing
    let before = (*ctx.global_style()).clone();

    // egui's built-in style editor
    ctx.style_ui(ui, current_theme);

    // Detect changes and auto-save
    let after = (*ctx.global_style()).clone();
    if before != after {
        if let Ok(json) = serde_json::to_string(&*ctx.global_style()) {
            crate::web_storage::save_style(&json);
        }
    }
}

/// Handle the deferred import file input (call from app update loop).
pub(crate) fn handle_theme_import(ctx: &egui::Context, dialog: &mut PreferencesDialogState) {
    if !dialog.import_pending { return; }
    dialog.import_pending = false;

    #[cfg(target_arch = "wasm32")]
    {
        use wasm_bindgen::prelude::*;
        use wasm_bindgen::JsCast;

        let document = match web_sys::window().and_then(|w| w.document()) {
            Some(d) => d,
            None => return,
        };

        let input: web_sys::HtmlInputElement = match document
            .create_element("input")
            .ok()
            .and_then(|e| e.dyn_into::<web_sys::HtmlInputElement>().ok())
        {
            Some(i) => i,
            None => return,
        };
        input.set_type("file");
        let _ = input.set_attribute("accept", ".json");
        let _ = input.set_attribute("style", "display:none");
        input.set_id("__yosprite_theme_import");

        if let Some(body) = document.body() {
            let _ = body.append_child(&input);
        }

        let ctx_clone = ctx.clone();
        let change_cb = Closure::once_into_js(move |_event: web_sys::Event| {
            let input: web_sys::HtmlInputElement = match web_sys::window()
                .and_then(|w| w.document())
                .and_then(|d| d.get_element_by_id("__yosprite_theme_import"))
                .and_then(|e| e.dyn_into::<web_sys::HtmlInputElement>().ok())
            {
                Some(i) => i,
                None => return,
            };

            let file = match input.files().and_then(|f| f.get(0)) {
                Some(f) => f,
                None => { input.remove(); return; },
            };

            let reader: web_sys::FileReader = match web_sys::FileReader::new().ok() {
                Some(r) => r,
                None => { input.remove(); return; },
            };

            let ctx_inner = ctx_clone.clone();
            let onload_cb = Closure::once_into_js(move |event: web_sys::Event| {
                let target = match event.target() {
                    Some(t) => t,
                    None => return,
                };
                let fr: web_sys::FileReader = match target.dyn_into::<web_sys::FileReader>().ok() {
                    Some(r) => r,
                    None => return,
                };
                let result = match fr.result().ok().and_then(|r| r.as_string()) {
                    Some(s) => s,
                    None => return,
                };
                if let Ok(style) = serde_json::from_str::<egui::Style>(&result) {
                    ctx_inner.set_global_style(style);
                    crate::web_storage::save_style(&result);
                    ctx_inner.request_repaint();
                }
            });

            reader.set_onload(Some(onload_cb.unchecked_ref()));
            let _ = reader.read_as_text(&file);
            input.remove();
        });

        input.set_onchange(Some(change_cb.unchecked_ref()));
        input.click();
    }
}

/// Export the current egui style as a JSON file download.
fn export_theme(ctx: &egui::Context) {
    #[cfg(target_arch = "wasm32")]
    {
        use wasm_bindgen::JsCast;

        let style = ctx.global_style();
        let json = match serde_json::to_string_pretty(&*style) {
            Ok(j) => j,
            Err(_) => return,
        };

        let bytes = json.as_bytes();
        let uint8 = js_sys::Uint8Array::from(bytes);
        let parts = js_sys::Array::new();
        parts.push(&uint8.buffer());

        let opts = web_sys::BlobPropertyBag::new();
        opts.set_type("application/json");

        let blob = match web_sys::Blob::new_with_buffer_source_sequence_and_options(&parts, &opts).ok() {
            Some(b) => b,
            None => return,
        };

        let url = match web_sys::Url::create_object_url_with_blob(&blob).ok() {
            Some(u) => u,
            None => return,
        };

        let document = match web_sys::window().and_then(|w| w.document()) {
            Some(d) => d,
            None => return,
        };

        let anchor: web_sys::HtmlAnchorElement = match document
            .create_element("a")
            .ok()
            .and_then(|e| e.dyn_into::<web_sys::HtmlAnchorElement>().ok())
        {
            Some(a) => a,
            None => return,
        };

        anchor.set_href(&url);
        anchor.set_download("yosprite-theme.json");
        anchor.click();
        let _ = web_sys::Url::revoke_object_url(&url);
    }
}

// ── Background Section ───────────────────────────────────────────────────────

fn show_background_section(
    ui: &mut egui::Ui,
    settings: &mut PreferencesSettings,
    changed: &mut bool,
) {
    ui.heading("Background");
    ui.add_space(8.0);

    ui.label("Transparency checkerboard pattern:");
    ui.add_space(4.0);

    ui.horizontal(|ui| {
        ui.label("Check Size:");
        let mut size = settings.checker_size as u32;
        if ui.add(egui::DragValue::new(&mut size).range(2..=32).speed(0.2)).changed() {
            settings.checker_size = size as usize;
            *changed = true;
        }
        ui.label("px");
    });

    ui.add_space(4.0);

    ui.horizontal(|ui| {
        ui.label("Light Color:");
        let (rect, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
        ui.painter().rect_filled(rect, 2.0, egui::Color32::from_gray(settings.checker_light));
        let mut val = settings.checker_light as u32;
        if ui.add(egui::DragValue::new(&mut val).range(0..=255).speed(0.5)).changed() {
            settings.checker_light = val as u8;
            *changed = true;
        }
    });

    ui.horizontal(|ui| {
        ui.label("Dark Color:");
        let (rect, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
        ui.painter().rect_filled(rect, 2.0, egui::Color32::from_gray(settings.checker_dark));
        let mut val = settings.checker_dark as u32;
        if ui.add(egui::DragValue::new(&mut val).range(0..=255).speed(0.5)).changed() {
            settings.checker_dark = val as u8;
            *changed = true;
        }
    });
}

// ── Grid Section ─────────────────────────────────────────────────────────────

fn show_grid_section(
    ui: &mut egui::Ui,
    settings: &mut PreferencesSettings,
    changed: &mut bool,
) {
    ui.heading("Grid");
    ui.add_space(8.0);

    ui.label("Pixel grid overlay (visible when zoomed in):");
    ui.add_space(4.0);

    ui.horizontal(|ui| {
        ui.label("Color:");
        let preview_color = egui::Color32::from_rgba_unmultiplied(
            settings.grid_color[0],
            settings.grid_color[1],
            settings.grid_color[2],
            settings.grid_opacity,
        );
        let (rect, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
        ui.painter().rect_filled(rect, 2.0, egui::Color32::from_gray(200));
        ui.painter().rect_filled(rect, 2.0, preview_color);
    });

    ui.horizontal(|ui| {
        ui.label("  R:");
        let mut r = settings.grid_color[0] as u32;
        if ui.add(egui::DragValue::new(&mut r).range(0..=255).speed(0.5)).changed() {
            settings.grid_color[0] = r as u8;
            *changed = true;
        }
        ui.label("  G:");
        let mut g = settings.grid_color[1] as u32;
        if ui.add(egui::DragValue::new(&mut g).range(0..=255).speed(0.5)).changed() {
            settings.grid_color[1] = g as u8;
            *changed = true;
        }
        ui.label("  B:");
        let mut b = settings.grid_color[2] as u32;
        if ui.add(egui::DragValue::new(&mut b).range(0..=255).speed(0.5)).changed() {
            settings.grid_color[2] = b as u8;
            *changed = true;
        }
    });

    ui.horizontal(|ui| {
        ui.label("Opacity:");
        let mut val = settings.grid_opacity as u32;
        if ui.add(egui::DragValue::new(&mut val).range(0..=255).speed(0.5)).changed() {
            settings.grid_opacity = val as u8;
            *changed = true;
        }
    });

    ui.add_space(4.0);

    ui.horizontal(|ui| {
        ui.label("Stroke Width:");
        let mut val = settings.grid_stroke_width;
        if ui.add(egui::DragValue::new(&mut val).range(0.1..=3.0).speed(0.05).fixed_decimals(1)).changed() {
            settings.grid_stroke_width = val;
            *changed = true;
        }
        ui.label("px");
    });
}

// ── Cursor Section ───────────────────────────────────────────────────────────

fn show_cursor_section(
    ui: &mut egui::Ui,
    settings: &mut PreferencesSettings,
    changed: &mut bool,
) {
    ui.heading("Cursor");
    ui.add_space(8.0);

    ui.label("Brush preview overlay on the canvas:");
    ui.add_space(4.0);

    ui.horizontal(|ui| {
        ui.label("Brush Preview:");
        let current = settings.brush_preview_mode;
        egui::ComboBox::from_id_salt("brush_preview_mode")
            .selected_text(current.label())
            .show_ui(ui, |ui| {
                for mode in [BrushPreviewMode::None, BrushPreviewMode::EdgesOnly, BrushPreviewMode::FullPreview] {
                    if ui.selectable_value(&mut settings.brush_preview_mode, mode, mode.label()).changed() {
                        *changed = true;
                    }
                }
            });
    });

    if settings.brush_preview_mode == BrushPreviewMode::FullPreview {
        ui.add_space(8.0);
        ui.label("Fill style:");
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.checkbox(&mut settings.brush_preview_color, "Color").changed() {
                *changed = true;
            }
            if ui.checkbox(&mut settings.brush_preview_transparency, "Transparency").changed() {
                *changed = true;
            }
        });
        if !settings.brush_preview_color {
            ui.label("(Grey when Color is off)");
        }
    }
}

// ── Undo Section ─────────────────────────────────────────────────────────────

fn show_undo_section(
    ui: &mut egui::Ui,
    settings: &mut PreferencesSettings,
    changed: &mut bool,
) {
    ui.heading("Undo");
    ui.add_space(8.0);

    ui.horizontal(|ui| {
        ui.label("Memory Limit:");
        let mut val = settings.undo_memory_limit_mb as u32;
        if ui.add(egui::Slider::new(&mut val, 8..=256).suffix(" MB")).changed() {
            settings.undo_memory_limit_mb = val as usize;
            *changed = true;
        }
    });

    ui.add_space(4.0);
    ui.label("Undo history will be trimmed when it exceeds this limit.");
}
