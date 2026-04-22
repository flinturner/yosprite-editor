/// Debug / Backend inspection panels.
///
/// These wrap egui's built-in introspection UIs into toggleable windows,
/// similar to the "Backend" tab in the official egui demo.

use egui::Theme;

/// Which debug windows are currently open.
#[derive(Default)]
pub struct DebugWindows {
    pub show_backend: bool,
    pub show_inspection: bool,
    pub show_settings: bool,
    pub show_memory: bool,
}

impl DebugWindows {
    /// Returns `true` if any window is open.
    pub fn any_open(&self) -> bool {
        self.show_backend || self.show_inspection || self.show_settings || self.show_memory
    }
}

/// Render all open debug windows. Call once per frame from the main `update`.
pub fn show_debug_windows(ctx: &egui::Context, state: &mut DebugWindows) {
    // ── Backend / Renderer Info ──────────────────────────────────────
    egui::Window::new("\u{2699} Backend")
        .open(&mut state.show_backend)
        .default_size([380.0, 440.0])
        .show(ctx, |ui| {
            backend_panel(ui, ctx);
        });

    // ── Inspection (input state, paint stats, repaint causes) ────────
    egui::Window::new("\u{1F50D} Inspection")
        .open(&mut state.show_inspection)
        .default_size([380.0, 500.0])
        .show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ctx.inspection_ui(ui);
            });
        });

    // ── Settings (options, font tweaks, tessellation) ────────────────
    egui::Window::new("\u{1F527} Settings")
        .open(&mut state.show_settings)
        .default_size([380.0, 500.0])
        .show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ctx.settings_ui(ui);
            });
        });

    // ── Memory (widget state, area rects, etc.) ──────────────────────
    egui::Window::new("\u{1F4BE} Memory")
        .open(&mut state.show_memory)
        .default_size([380.0, 500.0])
        .show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ctx.memory_ui(ui);
            });
        });
}

/// Content for the "Backend" window: renderer info, screen metrics, frame stats.
fn backend_panel(ui: &mut egui::Ui, ctx: &egui::Context) {
    ui.heading("Renderer");
    ui.label("Backend: wgpu (WebGPU / WebGL)");

    // Screen / viewport info
    ui.separator();
    ui.heading("Screen");
    let ppp = ctx.pixels_per_point();
    ui.label(format!("Pixels per point: {:.2}", ppp));

    let screen = ctx.screen_rect();
    ui.label(format!(
        "Screen size: {:.0} x {:.0} pts ({:.0} x {:.0} px)",
        screen.width(),
        screen.height(),
        screen.width() * ppp,
        screen.height() * ppp,
    ));

    // Zoom factor control
    ui.separator();
    ui.heading("UI Scale");
    let mut zoom = ppp;
    ui.horizontal(|ui| {
        ui.label("Pixels per point:");
        if ui.add(egui::DragValue::new(&mut zoom).range(0.5..=4.0).speed(0.02)).changed() {
            ctx.set_pixels_per_point(zoom);
        }
        if ui.button("Reset").clicked() {
            ctx.set_pixels_per_point(1.0);
        }
    });

    // Textures
    ui.separator();
    ui.heading("Textures");
    ui.collapsing("Texture allocations", |ui| {
        ctx.texture_ui(ui);
    });

    // Style preview / theme toggle
    ui.separator();
    ui.heading("Theme");
    let current_theme = if ctx.global_style().visuals.dark_mode {
        Theme::Dark
    } else {
        Theme::Light
    };
    ui.horizontal(|ui| {
        if ui.selectable_label(current_theme == Theme::Dark, "Dark").clicked() {
            ctx.set_visuals(egui::Visuals::dark());
        }
        if ui.selectable_label(current_theme == Theme::Light, "Light").clicked() {
            ctx.set_visuals(egui::Visuals::light());
        }
    });

    // Live style editor
    ui.collapsing("Style editor", |ui| {
        ctx.style_ui(ui, current_theme);
    });
}
