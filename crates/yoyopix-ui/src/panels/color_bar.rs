use egui;
use std::collections::HashMap;
use yoyopix_core::{Rgba, Palette, PaletteSortOrder, Tileset};
use yoyopix_io;
use crate::widgets::color_picker::{self, hsv_to_rgb, rgb_to_hsv, color_to_hex, hex_to_color};

/// Info for rendering tile swatches in place of FG/BG colors when in stamp mode.
pub struct TileSwatchInfo<'a> {
    pub primary_tile: usize,
    pub secondary_tile: usize,
    pub tileset: &'a Tileset,
    pub tile_textures: &'a HashMap<(u64, usize), egui::TextureHandle>,
}

/// Actions from the palette panel
pub enum PaletteAction {
    SetForeground(u8),
    SetBackground(u8),
    EditColor(u8, Rgba),
    AddColor(Rgba),
    RemoveColor(u8),
    Resize(usize),
    SortPalette(PaletteSortOrder),
    ReversePalette,
    LoadPalette(Palette),
    LoadPaletteFromFile,
    LoadDefaultPalette,
    SavePalette,
    SavePaletteAsPreset,
    SavePaletteAsDefault,
    QuantizeCanvas(usize),
}

/// Swatch size for the palette grid.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PaletteSwatchSize {
    Small,
    Medium,
    Large,
}

impl PaletteSwatchSize {
    pub fn pixel_size(self) -> f32 {
        match self {
            Self::Small => 16.0,
            Self::Medium => 24.0,
            Self::Large => 36.0,
        }
    }
}

impl Default for PaletteSwatchSize {
    fn default() -> Self {
        Self::Medium
    }
}

/// A bundled or user-saved palette preset.
pub struct PalettePreset {
    pub name: String,
    pub palette: Palette,
    pub is_user: bool,
    pub pinned: bool,
}

/// State for the presets window.
pub struct PresetPanelState {
    pub open: bool,
    pub search_text: String,
    pub selected_index: Option<usize>,
    pub presets: Vec<PalettePreset>,
    pub presets_loaded: bool,
}

impl Default for PresetPanelState {
    fn default() -> Self {
        Self {
            open: false,
            search_text: String::new(),
            selected_index: None,
            presets: Vec::new(),
            presets_loaded: false,
        }
    }
}

/// Load built-in palette presets from compiled-in GPL files.
pub fn builtin_presets() -> Vec<PalettePreset> {
    let files: &[(&str, &[u8])] = &[
        ("DB16", include_bytes!("../../../../assets/palettes/db16.gpl")),
        ("DB32", include_bytes!("../../../../assets/palettes/db32.gpl")),
        ("Pico-8", include_bytes!("../../../../assets/palettes/pico8.gpl")),
        ("GameBoy", include_bytes!("../../../../assets/palettes/gameboy.gpl")),
        ("NES", include_bytes!("../../../../assets/palettes/nes.gpl")),
        ("CGA", include_bytes!("../../../../assets/palettes/cga.gpl")),
        ("Sweetie 16", include_bytes!("../../../../assets/palettes/sweetie16.gpl")),
        ("Endesga 32", include_bytes!("../../../../assets/palettes/endesga32.gpl")),
        ("AAP-64", include_bytes!("../../../../assets/palettes/aap64.gpl")),
    ];

    let mut presets = Vec::new();
    for (name, data) in files {
        if let Ok((palette, _parsed_name)) = yoyopix_io::import_gpl_from_bytes(data) {
            presets.push(PalettePreset {
                name: name.to_string(),
                palette,
                is_user: false,
                pinned: false,
            });
        }
    }
    presets
}

/// Ensure presets are loaded (builtin + user). Call once per session.
pub fn ensure_presets_loaded(state: &mut PresetPanelState) {
    if state.presets_loaded {
        return;
    }
    state.presets_loaded = true;

    // Load builtins
    state.presets = builtin_presets();

    // Load user presets from localStorage
    let user_presets = crate::web_storage::load_user_presets();
    for (name, bytes) in user_presets {
        if let Ok((palette, _)) = yoyopix_io::import_gpl_from_bytes(&bytes) {
            state.presets.push(PalettePreset {
                name,
                palette,
                is_user: true,
                pinned: false,
            });
        }
    }

    // Apply pinned state
    let pinned = crate::web_storage::load_pinned_list();
    for preset in &mut state.presets {
        if pinned.contains(&preset.name) {
            preset.pinned = true;
        }
    }
}

/// State for the color picker dialog window.
pub struct ColorPickerDialog {
    pub editing_fg: bool,
    pub original_color: [f32; 4],
    pub hsv: [f32; 3],
    pub alpha: f32,
    pub hex_input: String,
    pub r_input: String,
    pub g_input: String,
    pub b_input: String,
    pub a_input: String,
}

/// State for the color bar panel
pub struct ColorBarState {
    pub fg_color: [f32; 4],
    pub bg_color: [f32; 4],
    pub selected_palette_index: Option<u8>,
    pub fg_hsv: [f32; 3],
    pub bg_hsv: [f32; 3],
    pub editing_fg: bool,
    pub picker_dialog: Option<ColorPickerDialog>,
    pub fg_palette_origin: Option<(u8, Rgba)>,
    pub bg_palette_origin: Option<(u8, Rgba)>,
    pub swatch_size: PaletteSwatchSize,
    pub preset_panel: PresetPanelState,
    /// Accumulated horizontal drag delta for the palette resize grip (in pixels).
    pub resize_drag_accum_x: f32,
    /// Accumulated vertical drag delta for the palette resize grip (in pixels).
    pub resize_drag_accum_y: f32,
    /// Target color count for the quantize button.
    pub quantize_target: String,
}

impl Default for ColorBarState {
    fn default() -> Self {
        Self {
            fg_color: [0.0, 0.0, 0.0, 1.0],  // Black
            bg_color: [0.0, 0.0, 0.0, 0.0],  // Transparent
            selected_palette_index: None,
            fg_hsv: [270.0, 0.0, 0.0],
            bg_hsv: [270.0, 0.0, 0.0],
            editing_fg: true,
            picker_dialog: None,
            fg_palette_origin: None,
            bg_palette_origin: None,
            swatch_size: PaletteSwatchSize::default(),
            preset_panel: PresetPanelState::default(),
            resize_drag_accum_x: 0.0,
            resize_drag_accum_y: 0.0,
            quantize_target: "256".to_string(),
        }
    }
}

impl ColorBarState {
    pub fn fg_rgba(&self) -> Rgba {
        Rgba::new(
            (self.fg_color[0] * 255.0) as u8,
            (self.fg_color[1] * 255.0) as u8,
            (self.fg_color[2] * 255.0) as u8,
            (self.fg_color[3] * 255.0) as u8,
        )
    }

    pub fn bg_rgba(&self) -> Rgba {
        Rgba::new(
            (self.bg_color[0] * 255.0) as u8,
            (self.bg_color[1] * 255.0) as u8,
            (self.bg_color[2] * 255.0) as u8,
            (self.bg_color[3] * 255.0) as u8,
        )
    }

    pub fn swap_colors(&mut self) {
        std::mem::swap(&mut self.fg_color, &mut self.bg_color);
        std::mem::swap(&mut self.fg_hsv, &mut self.bg_hsv);
        std::mem::swap(&mut self.fg_palette_origin, &mut self.bg_palette_origin);
    }

    /// Sync fg_hsv from fg_color RGB. Preserves hue when color is gray.
    pub fn sync_fg_hsv_from_rgb(&mut self) {
        let [h, s, v] = rgb_to_hsv(self.fg_color[0], self.fg_color[1], self.fg_color[2]);
        if s > 0.001 && v > 0.001 {
            self.fg_hsv[0] = h;
        }
        self.fg_hsv[1] = s;
        self.fg_hsv[2] = v;
    }

    /// Sync fg_color RGB from fg_hsv.
    pub fn sync_fg_rgb_from_hsv(&mut self) {
        let [r, g, b] = hsv_to_rgb(self.fg_hsv[0], self.fg_hsv[1], self.fg_hsv[2]);
        self.fg_color[0] = r;
        self.fg_color[1] = g;
        self.fg_color[2] = b;
    }

    /// Sync bg_hsv from bg_color RGB. Preserves hue when color is gray.
    pub fn sync_bg_hsv_from_rgb(&mut self) {
        let [h, s, v] = rgb_to_hsv(self.bg_color[0], self.bg_color[1], self.bg_color[2]);
        if s > 0.001 && v > 0.001 {
            self.bg_hsv[0] = h;
        }
        self.bg_hsv[1] = s;
        self.bg_hsv[2] = v;
    }

    /// Sync bg_color RGB from bg_hsv.
    pub fn sync_bg_rgb_from_hsv(&mut self) {
        let [r, g, b] = hsv_to_rgb(self.bg_hsv[0], self.bg_hsv[1], self.bg_hsv[2]);
        self.bg_color[0] = r;
        self.bg_color[1] = g;
        self.bg_color[2] = b;
    }

    /// Returns true if FG color has been modified from its palette origin.
    pub fn fg_is_modified(&self) -> bool {
        match self.fg_palette_origin {
            Some((_idx, orig)) => self.fg_rgba() != orig,
            None => true,
        }
    }

    /// Returns true if BG color has been modified from its palette origin.
    pub fn bg_is_modified(&self) -> bool {
        match self.bg_palette_origin {
            Some((_idx, orig)) => self.bg_rgba() != orig,
            None => true,
        }
    }

    /// Open the color picker dialog for the given color (fg or bg).
    pub fn open_dialog(&mut self, for_fg: bool) {
        let color = if for_fg { self.fg_color } else { self.bg_color };
        let hsv = if for_fg { self.fg_hsv } else { self.bg_hsv };
        let r = (color[0] * 255.0).round() as u8;
        let g = (color[1] * 255.0).round() as u8;
        let b = (color[2] * 255.0).round() as u8;
        let a = (color[3] * 255.0).round() as u8;
        self.picker_dialog = Some(ColorPickerDialog {
            editing_fg: for_fg,
            original_color: color,
            hsv,
            alpha: color[3],
            hex_input: color_to_hex(color),
            r_input: r.to_string(),
            g_input: g.to_string(),
            b_input: b.to_string(),
            a_input: a.to_string(),
        });
    }

    /// Confirm and close the dialog.
    pub fn confirm_dialog(&mut self) {
        self.picker_dialog = None;
    }

    /// Cancel: revert color to original, close dialog.
    pub fn cancel_dialog(&mut self) {
        if let Some(ref dialog) = self.picker_dialog {
            let orig = dialog.original_color;
            if dialog.editing_fg {
                self.fg_color = orig;
                self.sync_fg_hsv_from_rgb();
            } else {
                self.bg_color = orig;
                self.sync_bg_hsv_from_rgb();
            }
        }
        self.picker_dialog = None;
    }
}

/// Draw the color bar panel on the right side.
/// Returns a list of palette actions to be processed by the app.
/// When `tile_swatch_info` is Some, replaces the FG/BG color swatches with tile previews.
/// `tile_swap_requested` is set to true if the user clicks the tile swap button.
pub fn color_bar_panel(
    ui: &mut egui::Ui,
    state: &mut ColorBarState,
    palette: &Palette,
    tile_swatch_info: Option<TileSwatchInfo<'_>>,
    tile_swap_requested: &mut bool,
    shade_ramp: &mut Vec<Rgba>,
) -> Vec<PaletteAction> {
    let mut actions = Vec::new();

    ui.vertical(|ui| {
        if let Some(ref tile_info) = tile_swatch_info {
            // ── STAMP MODE: Show tile swatches instead of FG/BG colors ──
            ui.heading("Tiles");
            ui.separator();
            draw_tile_swatches(ui, tile_info, tile_swap_requested);
        } else {
            // ── NORMAL MODE: Show FG/BG color swatches ──
            ui.heading("Colors");
            ui.separator();

            // FG/BG color swatches - clicking opens dialog
            let mut open_fg_dialog = false;
            let mut open_bg_dialog = false;

            ui.horizontal(|ui| {
                // Foreground color swatch (larger)
                let fg_size = egui::vec2(40.0, 40.0);
                let (fg_rect, fg_response) = ui.allocate_exact_size(fg_size, egui::Sense::click());
                let fg_color = egui::Color32::from_rgba_unmultiplied(
                    (state.fg_color[0] * 255.0) as u8,
                    (state.fg_color[1] * 255.0) as u8,
                    (state.fg_color[2] * 255.0) as u8,
                    (state.fg_color[3] * 255.0) as u8,
                );
                draw_checkerboard(ui, fg_rect);
                ui.painter().rect_filled(fg_rect, 4.0, fg_color);
                ui.painter().rect_stroke(fg_rect, 4.0, egui::Stroke::new(2.0, egui::Color32::WHITE), egui::StrokeKind::Outside);
                fg_response.clone().on_hover_text("Foreground (click to edit)");

                // Background color swatch (overlapping, smaller)
                let bg_size = egui::vec2(30.0, 30.0);
                let bg_rect = egui::Rect::from_min_size(
                    fg_rect.max - egui::vec2(20.0, 20.0),
                    bg_size,
                );
                let bg_id = ui.id().with("bg_swatch");
                let bg_response = ui.interact(bg_rect, bg_id, egui::Sense::click());
                let bg_color = egui::Color32::from_rgba_unmultiplied(
                    (state.bg_color[0] * 255.0) as u8,
                    (state.bg_color[1] * 255.0) as u8,
                    (state.bg_color[2] * 255.0) as u8,
                    (state.bg_color[3] * 255.0) as u8,
                );
                draw_checkerboard(ui, bg_rect);
                ui.painter().rect_filled(bg_rect, 4.0, bg_color);
                ui.painter().rect_stroke(bg_rect, 4.0, egui::Stroke::new(1.0, egui::Color32::GRAY), egui::StrokeKind::Outside);
                bg_response.clone().on_hover_text("Background (click to edit)");

                if fg_response.clicked() {
                    open_fg_dialog = true;
                }
                if bg_response.clicked() {
                    open_bg_dialog = true;
                }

                ui.add_space(10.0);

                ui.vertical(|ui| {
                    if ui.small_button("Swap (X)").on_hover_text("Swap FG/BG").clicked() {
                        state.swap_colors();
                    }
                    if ui.small_button("FG Reset").on_hover_text("Reset FG to black").clicked() {
                        state.fg_color = [0.0, 0.0, 0.0, 1.0];
                        state.fg_hsv = [0.0, 0.0, 0.0];
                        state.fg_palette_origin = None;
                    }
                    if ui.small_button("BG Reset").on_hover_text("Reset BG to transparent").clicked() {
                        state.bg_color = [0.0, 0.0, 0.0, 0.0];
                        state.bg_hsv = [0.0, 0.0, 0.0];
                        state.bg_palette_origin = None;
                    }
                });
            });

            // Open dialog if swatch was clicked
            if open_fg_dialog {
                state.open_dialog(true);
            }
            if open_bg_dialog {
                state.open_dialog(false);
            }

            // Add to Palette buttons + Quantize
            ui.horizontal(|ui| {
                if ui.small_button("+ FG").on_hover_text("Add FG color to palette").clicked() {
                    actions.push(PaletteAction::AddColor(state.fg_rgba()));
                }
                if ui.small_button("+ BG").on_hover_text("Add BG color to palette").clicked() {
                    actions.push(PaletteAction::AddColor(state.bg_rgba()));
                }

                ui.add_space(4.0);

                // Quantize button (tornado icon) + target count
                let btn_size = egui::vec2(22.0, 18.0);
                let (q_rect, q_btn) = ui.allocate_exact_size(btn_size, egui::Sense::click());
                {
                    let visuals = if q_btn.hovered() {
                        ui.visuals().widgets.hovered
                    } else {
                        ui.visuals().widgets.inactive
                    };
                    ui.painter().rect_filled(q_rect, 2.0, visuals.bg_fill);
                    ui.painter().rect_stroke(q_rect, 2.0, visuals.bg_stroke, egui::StrokeKind::Outside);
                    // Paint tornado: 3 horizontal bars narrowing downward
                    let cx = q_rect.center().x;
                    let top = q_rect.top() + 2.0;
                    let color = visuals.fg_stroke.color;
                    let h = 3.5; // bar height
                    let gap = 1.0;
                    // Wide bar
                    let w1 = 8.0;
                    ui.painter().rect_filled(egui::Rect::from_min_size(egui::pos2(cx - w1, top), egui::vec2(w1 * 2.0, h)), 0.0, color);
                    // Medium bar
                    let w2 = 5.0;
                    let y2 = top + h + gap;
                    ui.painter().rect_filled(egui::Rect::from_min_size(egui::pos2(cx - w2, y2), egui::vec2(w2 * 2.0, h)), 0.0, color);
                    // Narrow bar
                    let w3 = 2.5;
                    let y3 = y2 + h + gap;
                    ui.painter().rect_filled(egui::Rect::from_min_size(egui::pos2(cx - w3, y3), egui::vec2(w3 * 2.0, h)), 0.0, color);
                }
                q_btn.clone().on_hover_text("Quantize: sample canvas and extract palette colors");
                if q_btn.clicked() {
                    if let Ok(n) = state.quantize_target.trim().parse::<usize>() {
                        let n = n.clamp(1, 256);
                        actions.push(PaletteAction::QuantizeCanvas(n));
                    }
                }

                let q_field = egui::TextEdit::singleline(&mut state.quantize_target)
                    .desired_width(30.0)
                    .horizontal_align(egui::Align::Center);
                let q_resp = ui.add(q_field).on_hover_text("Number of palette colors (1-256)");
                if q_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    if let Ok(n) = state.quantize_target.trim().parse::<usize>() {
                        let n = n.clamp(1, 256);
                        actions.push(PaletteAction::QuantizeCanvas(n));
                    }
                }
            });
        }

        ui.add_space(4.0);

        // FG / BG toggle for inline picker (only in normal color mode)
        if tile_swatch_info.is_none() {
            ui.horizontal(|ui| {
                if ui.selectable_label(state.editing_fg, "FG").clicked() {
                    state.editing_fg = true;
                }
                if ui.selectable_label(!state.editing_fg, "BG").clicked() {
                    state.editing_fg = false;
                }
            });
        }

        ui.add_space(4.0);

        // Inline HSV Triangle + Alpha Bar (hidden in tile stamp mode)
        if tile_swatch_info.is_none() {
            let tri_size = ui.available_width().min(300.0);

            let (hsv, alpha) = if state.editing_fg {
                (&mut state.fg_hsv as *mut [f32; 3], &mut state.fg_color[3] as *mut f32)
            } else {
                (&mut state.bg_hsv as *mut [f32; 3], &mut state.bg_color[3] as *mut f32)
            };

            // SAFETY: We're splitting borrows on different fields of state. The pointers
            // are only used within this scope while state is not borrowed elsewhere.
            let hsv = unsafe { &mut *hsv };
            let alpha = unsafe { &mut *alpha };

            let mut picker_changed = false;

            {
                let (h_slice, sv_slice) = hsv.split_at_mut(1);
                let (s_slice, v_slice) = sv_slice.split_at_mut(1);
                if color_picker::hue_triangle(ui, tri_size, &mut h_slice[0], &mut s_slice[0], &mut v_slice[0]) {
                    picker_changed = true;
                }
            }

            // Alpha bar
            let alpha_height = 14.0;
            let rgb = hsv_to_rgb(hsv[0], hsv[1], hsv[2]);
            if color_picker::alpha_bar_horizontal(ui, tri_size, alpha_height, rgb, alpha) {
                picker_changed = true;
            }

            if picker_changed {
                if state.editing_fg {
                    state.sync_fg_rgb_from_hsv();
                } else {
                    state.sync_bg_rgb_from_hsv();
                }
            }
        }

        ui.separator();

        // Palette heading with 4 action buttons
        ui.horizontal(|ui| {
            ui.heading("Palette");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // Options button (hamburger)
                ui.menu_button("\u{2261}", |ui| {
                    ui.menu_button("Select", |_ui| {
                        // These could be implemented later for indexed mode
                    });
                    ui.separator();
                    if ui.radio_value(&mut state.swatch_size, PaletteSwatchSize::Small, "Small size").clicked() {
                    }
                    if ui.radio_value(&mut state.swatch_size, PaletteSwatchSize::Medium, "Medium size").clicked() {
                    }
                    if ui.radio_value(&mut state.swatch_size, PaletteSwatchSize::Large, "Large size").clicked() {
                    }
                    ui.separator();
                    if ui.button("Load Palette").clicked() {
                        actions.push(PaletteAction::LoadPaletteFromFile);
                    }
                    if ui.button("Load Default Palette").clicked() {
                        actions.push(PaletteAction::LoadDefaultPalette);
                    }
                    if ui.button("Save Palette").clicked() {
                        actions.push(PaletteAction::SavePalette);
                    }
                    if ui.button("Save Palette as Preset").clicked() {
                        actions.push(PaletteAction::SavePaletteAsPreset);
                    }
                    if ui.button("Save Palette as Default").clicked() {
                        actions.push(PaletteAction::SavePaletteAsDefault);
                    }
                }).response.on_hover_text("Options");

                // Presets button (floppy disk)
                if ui.small_button("\u{1F4BE}").on_hover_text("Presets").clicked() {
                    state.preset_panel.open = !state.preset_panel.open;
                }

                // Sort button (down arrow dropdown)
                ui.menu_button("\u{2193}", |ui| {
                    if ui.button("Reverse Colors").clicked() {
                        actions.push(PaletteAction::ReversePalette);
                    }
                    ui.separator();
                    if ui.button("Sort by Hue").clicked() {
                        actions.push(PaletteAction::SortPalette(PaletteSortOrder::Hue));
                    }
                    if ui.button("Sort by Saturation").clicked() {
                        actions.push(PaletteAction::SortPalette(PaletteSortOrder::Saturation));
                    }
                    if ui.button("Sort by Brightness").clicked() {
                        actions.push(PaletteAction::SortPalette(PaletteSortOrder::Brightness));
                    }
                    if ui.button("Sort by Luminance").clicked() {
                        actions.push(PaletteAction::SortPalette(PaletteSortOrder::Luminance));
                    }
                    ui.separator();
                    if ui.button("Sort by Red").clicked() {
                        actions.push(PaletteAction::SortPalette(PaletteSortOrder::Red));
                    }
                    if ui.button("Sort by Green").clicked() {
                        actions.push(PaletteAction::SortPalette(PaletteSortOrder::Green));
                    }
                    if ui.button("Sort by Blue").clicked() {
                        actions.push(PaletteAction::SortPalette(PaletteSortOrder::Blue));
                    }
                    if ui.button("Sort by Alpha").clicked() {
                        actions.push(PaletteAction::SortPalette(PaletteSortOrder::Alpha));
                    }
                }).response.on_hover_text("Sort");
            });
        });

        // Edit selected palette color — shown here (below heading) so it's never hidden
        // by the Layers panel drag handle at the bottom of the palette section.
        if let Some(idx) = state.selected_palette_index {
            ui.horizontal(|ui| {
                ui.label(format!("Edit #{}", idx));
                if let Some(entry) = palette.get(idx) {
                    let mut color = egui::Color32::from_rgba_unmultiplied(
                        entry.color.r, entry.color.g, entry.color.b, entry.color.a,
                    );
                    if ui.color_edit_button_srgba(&mut color).changed() {
                        let new_color = Rgba::new(color.r(), color.g(), color.b(), color.a());
                        actions.push(PaletteAction::EditColor(idx, new_color));
                    }
                }
            });
        }

        // Palette grid with dynamic sizing
        let sw = state.swatch_size.pixel_size();
        let swatch_size = egui::vec2(sw, sw);
        let avail = ui.available_width();
        let cols = (avail / sw).floor().max(1.0) as usize;
        let num_entries = palette.len().min(256);

        // Palette grid fills the remaining panel space; scrollbar appears when grid is taller than area.
        egui::ScrollArea::vertical()
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);

                // Total cells = palette entries + 1 grip handle
                let total_cells = num_entries + 1;
                let mut row_start = 0;
                while row_start < total_cells {
                    let row_end = (row_start + cols).min(total_cells);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
                        for cell in row_start..row_end {
                            if cell < num_entries {
                                // --- Normal palette swatch ---
                                let i = cell;
                                let entry = palette.get(i as u8);
                                let color = entry.map(|e| e.color).unwrap_or(Rgba::TRANSPARENT);

                                let (rect, response) = ui.allocate_exact_size(swatch_size, egui::Sense::click());

                                // Draw checkerboard for transparency
                                if color.a < 255 {
                                    draw_checkerboard_small(ui, rect);
                                }

                                let egui_color = egui::Color32::from_rgba_unmultiplied(
                                    color.r, color.g, color.b, color.a,
                                );
                                ui.painter().rect_filled(rect, 0.0, egui_color);

                                // Only draw border on hover or selection (no default stroke)
                                let is_selected = state.selected_palette_index == Some(i as u8);
                                if is_selected {
                                    ui.painter().rect_stroke(rect, 0.0, egui::Stroke::new(1.0, egui::Color32::WHITE), egui::StrokeKind::Outside);
                                } else if response.hovered() {
                                    ui.painter().rect_stroke(rect, 0.0, egui::Stroke::new(1.0, egui::Color32::from_gray(200)), egui::StrokeKind::Outside);
                                }

                                // Shift+click: append to shade ramp
                                let shift_held = response.ctx.input(|i| i.modifiers.shift);
                                if response.clicked() && shift_held {
                                    if !shade_ramp.contains(&color) {
                                        shade_ramp.push(color);
                                    }
                                } else if response.clicked() {
                                    // Regular click clears shade ramp
                                    if !shade_ramp.is_empty() {
                                        shade_ramp.clear();
                                    }
                                    // Left click: set FG color
                                    state.fg_color = [
                                        color.r as f32 / 255.0,
                                        color.g as f32 / 255.0,
                                        color.b as f32 / 255.0,
                                        color.a as f32 / 255.0,
                                    ];
                                    state.sync_fg_hsv_from_rgb();
                                    state.selected_palette_index = Some(i as u8);
                                    state.fg_palette_origin = Some((i as u8, color));
                                    actions.push(PaletteAction::SetForeground(i as u8));
                                }

                                // Right click: set background color
                                if response.secondary_clicked() {
                                    state.bg_color = [
                                        color.r as f32 / 255.0,
                                        color.g as f32 / 255.0,
                                        color.b as f32 / 255.0,
                                        color.a as f32 / 255.0,
                                    ];
                                    state.sync_bg_hsv_from_rgb();
                                    state.bg_palette_origin = Some((i as u8, color));
                                    actions.push(PaletteAction::SetBackground(i as u8));
                                }

                                // Tooltip with index and color info
                                let name = entry.and_then(|e| e.name.as_ref()).map(|s| s.as_str()).unwrap_or("");
                                response.on_hover_text(format!(
                                    "#{}: {} ({}, {}, {}, {})",
                                    i, name, color.r, color.g, color.b, color.a
                                ));
                            } else {
                                // --- Resize grip handle (inline, right after last swatch) ---
                                let (grip_rect, grip_response) = ui.allocate_exact_size(
                                    swatch_size,
                                    egui::Sense::drag(),
                                );

                                let is_active = grip_response.dragged() || grip_response.hovered();

                                // Dark background matching empty palette area
                                ui.painter().rect_filled(
                                    grip_rect,
                                    0.0,
                                    if is_active {
                                        egui::Color32::from_gray(50)
                                    } else {
                                        egui::Color32::from_gray(30)
                                    },
                                );

                                // Draw || grip lines centered in the swatch cell
                                let cx = grip_rect.center().x;
                                let cy = grip_rect.center().y;
                                let line_half_h = (sw * 0.3).max(2.0);
                                let gap = (sw * 0.12).max(1.5);
                                let line_color = if is_active {
                                    egui::Color32::from_gray(180)
                                } else {
                                    egui::Color32::from_gray(110)
                                };
                                let stroke = egui::Stroke::new(1.0, line_color);
                                ui.painter().line_segment(
                                    [egui::pos2(cx - gap, cy - line_half_h), egui::pos2(cx - gap, cy + line_half_h)],
                                    stroke,
                                );
                                ui.painter().line_segment(
                                    [egui::pos2(cx + gap, cy - line_half_h), egui::pos2(cx + gap, cy + line_half_h)],
                                    stroke,
                                );

                                // Border on hover
                                if is_active {
                                    ui.painter().rect_stroke(
                                        grip_rect,
                                        0.0,
                                        egui::Stroke::new(1.0, egui::Color32::from_gray(80)),
                                        egui::StrokeKind::Outside,
                                    );
                                }

                                // Resize cursor
                                if is_active {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                                }

                                // Handle drag — X and Y axes independently
                                // X (horizontal): +/- 1 slot per swatch width
                                // Y (vertical):   +/- 1 full row (cols slots) per swatch height
                                if grip_response.dragged() {
                                    let delta = grip_response.drag_delta();
                                    state.resize_drag_accum_x += delta.x;
                                    state.resize_drag_accum_y += delta.y;
                                    let mut target = num_entries;

                                    // Horizontal: each swatch-width = +/- 1 slot
                                    while state.resize_drag_accum_x >= sw {
                                        state.resize_drag_accum_x -= sw;
                                        target = (target + 1).min(256);
                                    }
                                    while state.resize_drag_accum_x <= -sw {
                                        state.resize_drag_accum_x += sw;
                                        target = target.saturating_sub(1).max(1);
                                    }

                                    // Vertical: each swatch-height = +/- cols slots (full row)
                                    while state.resize_drag_accum_y >= sw {
                                        state.resize_drag_accum_y -= sw;
                                        target = (target + cols).min(256);
                                    }
                                    while state.resize_drag_accum_y <= -sw {
                                        state.resize_drag_accum_y += sw;
                                        target = target.saturating_sub(cols).max(1);
                                    }

                                    if target != num_entries {
                                        actions.push(PaletteAction::Resize(target));
                                    }
                                }

                                // Reset accumulators when drag ends
                                if grip_response.drag_stopped() {
                                    state.resize_drag_accum_x = 0.0;
                                    state.resize_drag_accum_y = 0.0;
                                }

                                grip_response.on_hover_text(format!(
                                    "Drag to resize palette ({} colors)", num_entries
                                ));
                            }
                        }
                    });
                    row_start += cols;
                }
            });

        // DEL key: remove selected palette entry
        if let Some(idx) = state.selected_palette_index {
            if ui.input(|i| i.key_pressed(egui::Key::Delete)) && palette.len() > 1 {
                actions.push(PaletteAction::RemoveColor(idx));
            }
        }

    });


    actions
}

/// Show the preset panel as a floating window. Returns actions to process.
pub fn show_preset_panel(ctx: &egui::Context, state: &mut ColorBarState) -> Vec<PaletteAction> {
    let mut actions = Vec::new();

    if !state.preset_panel.open {
        return actions;
    }

    // Lazy-load presets on first open
    ensure_presets_loaded(&mut state.preset_panel);

    let mut open = state.preset_panel.open;
    let mut toggle_pin_idx: Option<usize> = None;

    egui::Window::new("Presets")
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_width(300.0)
        .default_height(350.0)
        .show(ctx, |ui| {
            // Search bar
            ui.horizontal(|ui| {
                ui.label("Search:");
                ui.text_edit_singleline(&mut state.preset_panel.search_text);
                if ui.small_button("R").on_hover_text("Refresh presets").clicked() {
                    state.preset_panel.presets_loaded = false;
                }
            });

            ui.separator();

            let search = state.preset_panel.search_text.to_lowercase();

            // Build sorted+filtered index list
            let mut filtered: Vec<usize> = state.preset_panel.presets
                .iter()
                .enumerate()
                .filter(|(_, p)| search.is_empty() || p.name.to_lowercase().contains(&search))
                .map(|(i, _)| i)
                .collect();

            // Pinned items first
            filtered.sort_by(|&a, &b| {
                state.preset_panel.presets[b].pinned.cmp(&state.preset_panel.presets[a].pinned)
            });

            // Preset list
            egui::ScrollArea::vertical()
                .max_height(250.0)
                .show(ui, |ui| {
                    for &idx in &filtered {
                        let preset = &state.preset_panel.presets[idx];
                        let is_selected = state.preset_panel.selected_index == Some(idx);
                        let pin_icon = if preset.pinned { "*" } else { " " };

                        ui.horizontal(|ui| {
                            // Pin area
                            if ui.small_button(pin_icon).on_hover_text("Pin this item").clicked() {
                                toggle_pin_idx = Some(idx);
                            }

                            // Name + color preview
                            let label_resp = ui.selectable_label(is_selected, &preset.name);
                            if label_resp.clicked() {
                                state.preset_panel.selected_index = Some(idx);
                            }
                            if label_resp.double_clicked() {
                                actions.push(PaletteAction::LoadPalette(preset.palette.clone()));
                            }

                            // Color preview strip (first 16 colors as tiny rects)
                            let strip_width = 80.0;
                            let strip_height = 12.0;
                            let (strip_rect, _) = ui.allocate_exact_size(
                                egui::vec2(strip_width, strip_height),
                                egui::Sense::hover(),
                            );
                            let n = preset.palette.len().min(16);
                            if n > 0 {
                                let cell_w = strip_width / n as f32;
                                for j in 0..n {
                                    let c = preset.palette.get_color(j as u8);
                                    let cell_rect = egui::Rect::from_min_size(
                                        egui::pos2(strip_rect.left() + j as f32 * cell_w, strip_rect.top()),
                                        egui::vec2(cell_w, strip_height),
                                    );
                                    let ec = egui::Color32::from_rgba_unmultiplied(c.r, c.g, c.b, c.a);
                                    ui.painter().rect_filled(cell_rect, 0.0, ec);
                                }
                            }
                        });
                    }
                });

            ui.separator();

            // Bottom buttons
            ui.horizontal(|ui| {
                if ui.button("Load").clicked() {
                    if let Some(idx) = state.preset_panel.selected_index {
                        if let Some(preset) = state.preset_panel.presets.get(idx) {
                            actions.push(PaletteAction::LoadPalette(preset.palette.clone()));
                        }
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Open File").clicked() {
                        actions.push(PaletteAction::LoadPaletteFromFile);
                    }
                });
            });
        });

    // Handle pin toggle outside the borrow
    if let Some(idx) = toggle_pin_idx {
        if let Some(preset) = state.preset_panel.presets.get_mut(idx) {
            preset.pinned = !preset.pinned;
        }
        // Persist pinned list
        let pinned: Vec<String> = state.preset_panel.presets.iter()
            .filter(|p| p.pinned)
            .map(|p| p.name.clone())
            .collect();
        crate::web_storage::save_pinned_list(&pinned);
    }

    state.preset_panel.open = open;
    actions
}

/// Show the color picker dialog window. Called from app.rs.
/// Returns true if the dialog was confirmed or cancelled this frame.
pub fn show_color_picker_dialog(ctx: &egui::Context, state: &mut ColorBarState) -> bool {
    if state.picker_dialog.is_none() {
        return false;
    }

    let editing_fg = state.picker_dialog.as_ref().unwrap().editing_fg;
    let orig_color = state.picker_dialog.as_ref().unwrap().original_color;

    let mut confirm = false;
    let mut cancel = false;

    // Extract dialog fields into locals to avoid borrow conflicts
    let mut d_hsv = state.picker_dialog.as_ref().unwrap().hsv;
    let mut d_alpha = state.picker_dialog.as_ref().unwrap().alpha;
    let mut d_hex = state.picker_dialog.as_ref().unwrap().hex_input.clone();
    let mut d_r = state.picker_dialog.as_ref().unwrap().r_input.clone();
    let mut d_g = state.picker_dialog.as_ref().unwrap().g_input.clone();
    let mut d_b = state.picker_dialog.as_ref().unwrap().b_input.clone();
    let mut d_a = state.picker_dialog.as_ref().unwrap().a_input.clone();

    let mut hsv_changed = false;
    let mut alpha_changed = false;
    let mut hex_changed = false;
    let mut rgba_changed = false;
    let mut revert_clicked = false;

    egui::Window::new(if editing_fg { "Edit Foreground Color" } else { "Edit Background Color" })
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            // HSV Triangle
            {
                let (h_slice, sv_slice) = d_hsv.split_at_mut(1);
                let (s_slice, v_slice) = sv_slice.split_at_mut(1);
                if color_picker::hue_triangle(ui, 220.0, &mut h_slice[0], &mut s_slice[0], &mut v_slice[0]) {
                    hsv_changed = true;
                }
            }

            // Alpha bar
            let rgb = hsv_to_rgb(d_hsv[0], d_hsv[1], d_hsv[2]);
            if color_picker::alpha_bar_horizontal(ui, 220.0, 16.0, rgb, &mut d_alpha) {
                alpha_changed = true;
            }

            ui.add_space(4.0);

            // New / Current comparison
            let new_color = if editing_fg { state.fg_color } else { state.bg_color };

            ui.horizontal(|ui| {
                let new_egui = egui::Color32::from_rgba_unmultiplied(
                    (new_color[0] * 255.0) as u8,
                    (new_color[1] * 255.0) as u8,
                    (new_color[2] * 255.0) as u8,
                    (new_color[3] * 255.0) as u8,
                );
                let (new_rect, _) = ui.allocate_exact_size(egui::vec2(60.0, 30.0), egui::Sense::hover());
                draw_checkerboard(ui, new_rect);
                ui.painter().rect_filled(new_rect, 2.0, new_egui);
                ui.painter().text(new_rect.center(), egui::Align2::CENTER_CENTER,
                    "New", egui::FontId::proportional(10.0), contrast_text_color(new_color));

                let orig_egui = egui::Color32::from_rgba_unmultiplied(
                    (orig_color[0] * 255.0) as u8,
                    (orig_color[1] * 255.0) as u8,
                    (orig_color[2] * 255.0) as u8,
                    (orig_color[3] * 255.0) as u8,
                );
                let (orig_rect, orig_resp) = ui.allocate_exact_size(egui::vec2(60.0, 30.0), egui::Sense::click());
                draw_checkerboard(ui, orig_rect);
                ui.painter().rect_filled(orig_rect, 2.0, orig_egui);
                ui.painter().text(orig_rect.center(), egui::Align2::CENTER_CENTER,
                    "Current", egui::FontId::proportional(10.0), contrast_text_color(orig_color));

                if orig_resp.clicked() {
                    revert_clicked = true;
                }
            });

            ui.add_space(4.0);

            // Hex input
            ui.horizontal(|ui| {
                ui.label("Hex:");
                if ui.text_edit_singleline(&mut d_hex).changed() {
                    hex_changed = true;
                }
            });

            // R, G, B, A numeric inputs
            ui.horizontal(|ui| {
                ui.label("R:");
                let r_resp = ui.add(egui::TextEdit::singleline(&mut d_r).desired_width(35.0));
                ui.label("G:");
                let g_resp = ui.add(egui::TextEdit::singleline(&mut d_g).desired_width(35.0));
                ui.label("B:");
                let b_resp = ui.add(egui::TextEdit::singleline(&mut d_b).desired_width(35.0));
                ui.label("A:");
                let a_resp = ui.add(egui::TextEdit::singleline(&mut d_a).desired_width(35.0));

                if r_resp.changed() || g_resp.changed() || b_resp.changed() || a_resp.changed() {
                    rgba_changed = true;
                }
            });

            ui.add_space(8.0);

            // OK / Cancel buttons
            ui.horizontal(|ui| {
                if ui.button("OK").clicked() {
                    confirm = true;
                }
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
            });
        });

    // Apply changes back to state
    if revert_clicked {
        if editing_fg {
            state.fg_color = orig_color;
            state.sync_fg_hsv_from_rgb();
            d_hsv = state.fg_hsv;
        } else {
            state.bg_color = orig_color;
            state.sync_bg_hsv_from_rgb();
            d_hsv = state.bg_hsv;
        }
        d_alpha = orig_color[3];
        let color = orig_color;
        d_hex = color_to_hex(color);
        d_r = ((color[0] * 255.0).round() as u8).to_string();
        d_g = ((color[1] * 255.0).round() as u8).to_string();
        d_b = ((color[2] * 255.0).round() as u8).to_string();
        d_a = ((color[3] * 255.0).round() as u8).to_string();
    } else if hsv_changed || alpha_changed {
        let [r, g, b] = hsv_to_rgb(d_hsv[0], d_hsv[1], d_hsv[2]);
        if editing_fg {
            state.fg_color = [r, g, b, d_alpha];
            state.fg_hsv = d_hsv;
        } else {
            state.bg_color = [r, g, b, d_alpha];
            state.bg_hsv = d_hsv;
        }
        let color = if editing_fg { state.fg_color } else { state.bg_color };
        d_hex = color_to_hex(color);
        d_r = ((color[0] * 255.0).round() as u8).to_string();
        d_g = ((color[1] * 255.0).round() as u8).to_string();
        d_b = ((color[2] * 255.0).round() as u8).to_string();
        d_a = ((color[3] * 255.0).round() as u8).to_string();
    } else if hex_changed {
        if let Some(parsed) = hex_to_color(&d_hex) {
            if editing_fg {
                state.fg_color = parsed;
                state.sync_fg_hsv_from_rgb();
                d_hsv = state.fg_hsv;
            } else {
                state.bg_color = parsed;
                state.sync_bg_hsv_from_rgb();
                d_hsv = state.bg_hsv;
            }
            d_alpha = parsed[3];
            d_r = ((parsed[0] * 255.0).round() as u8).to_string();
            d_g = ((parsed[1] * 255.0).round() as u8).to_string();
            d_b = ((parsed[2] * 255.0).round() as u8).to_string();
            d_a = ((parsed[3] * 255.0).round() as u8).to_string();
        }
    } else if rgba_changed {
        let r = d_r.parse::<i32>().unwrap_or(0).clamp(0, 255) as u8;
        let g = d_g.parse::<i32>().unwrap_or(0).clamp(0, 255) as u8;
        let b = d_b.parse::<i32>().unwrap_or(0).clamp(0, 255) as u8;
        let a = d_a.parse::<i32>().unwrap_or(255).clamp(0, 255) as u8;
        d_r = r.to_string();
        d_g = g.to_string();
        d_b = b.to_string();
        d_a = a.to_string();
        let color = [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a as f32 / 255.0];
        if editing_fg {
            state.fg_color = color;
            state.sync_fg_hsv_from_rgb();
            d_hsv = state.fg_hsv;
        } else {
            state.bg_color = color;
            state.sync_bg_hsv_from_rgb();
            d_hsv = state.bg_hsv;
        }
        d_alpha = color[3];
        d_hex = color_to_hex(color);
    }

    // Write locals back to dialog
    if let Some(ref mut dialog) = state.picker_dialog {
        dialog.hsv = d_hsv;
        dialog.alpha = d_alpha;
        dialog.hex_input = d_hex;
        dialog.r_input = d_r;
        dialog.g_input = d_g;
        dialog.b_input = d_b;
        dialog.a_input = d_a;
    }

    if cancel {
        state.cancel_dialog();
        return true;
    }
    if confirm {
        state.confirm_dialog();
        return true;
    }

    false
}

/// Choose black or white text for contrast against a background color.
fn contrast_text_color(color: [f32; 4]) -> egui::Color32 {
    let luma = color[0] * 0.299 + color[1] * 0.587 + color[2] * 0.114;
    if luma > 0.5 && color[3] > 0.5 {
        egui::Color32::BLACK
    } else {
        egui::Color32::WHITE
    }
}

/// Draw tile swatches (primary + secondary) in place of FG/BG color swatches.
fn draw_tile_swatches(ui: &mut egui::Ui, info: &TileSwatchInfo<'_>, swap_requested: &mut bool) {
    ui.horizontal(|ui| {
        let ts_id = info.tileset.id.0;

        // Primary tile swatch (larger, like FG)
        let primary_size = egui::vec2(40.0, 40.0);
        let (primary_rect, _primary_response) = ui.allocate_exact_size(primary_size, egui::Sense::hover());

        draw_checkerboard(ui, primary_rect);
        let primary_key = (ts_id, info.primary_tile);
        if let Some(tex) = info.tile_textures.get(&primary_key) {
            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            ui.painter().image(tex.id(), primary_rect, uv, egui::Color32::WHITE);
        }
        ui.painter().rect_stroke(primary_rect, 4.0, egui::Stroke::new(2.0, egui::Color32::YELLOW), egui::StrokeKind::Outside);
        _primary_response.on_hover_text(format!("Primary stamp: Tile {}", info.primary_tile));

        // Secondary tile swatch (smaller, overlapping, like BG)
        let sec_size = egui::vec2(30.0, 30.0);
        let sec_rect = egui::Rect::from_min_size(
            primary_rect.max - egui::vec2(20.0, 20.0),
            sec_size,
        );
        let sec_id = ui.id().with("sec_tile_swatch");
        let sec_response = ui.interact(sec_rect, sec_id, egui::Sense::hover());

        draw_checkerboard(ui, sec_rect);
        let sec_key = (ts_id, info.secondary_tile);
        if let Some(tex) = info.tile_textures.get(&sec_key) {
            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            ui.painter().image(tex.id(), sec_rect, uv, egui::Color32::WHITE);
        }
        ui.painter().rect_stroke(sec_rect, 4.0, egui::Stroke::new(1.0, egui::Color32::from_rgb(100, 180, 255)), egui::StrokeKind::Outside);
        sec_response.on_hover_text(format!("Secondary stamp: Tile {}", info.secondary_tile));

        ui.add_space(10.0);

        ui.vertical(|ui| {
            if ui.small_button("Swap").on_hover_text("Swap primary/secondary tiles").clicked() {
                *swap_requested = true;
            }
            ui.label(format!("L: Tile {}", info.primary_tile));
            ui.label(format!("R: Tile {}", info.secondary_tile));
        });
    });
}

/// Draw a checkerboard pattern for transparency indication
fn draw_checkerboard(ui: &egui::Ui, rect: egui::Rect) {
    let check_size: f32 = 8.0;
    let light = egui::Color32::from_gray(200);
    let dark = egui::Color32::from_gray(150);

    let mut y = rect.top();
    let mut row = 0;
    while y < rect.bottom() {
        let mut x = rect.left();
        let mut col = 0;
        while x < rect.right() {
            let check_rect = egui::Rect::from_min_size(
                egui::pos2(x, y),
                egui::vec2(check_size.min(rect.right() - x), check_size.min(rect.bottom() - y)),
            );
            let color = if (row + col) % 2 == 0 { light } else { dark };
            ui.painter().rect_filled(check_rect, 0.0, color);
            x += check_size;
            col += 1;
        }
        y += check_size;
        row += 1;
    }
}

/// Draw a small checkerboard pattern for palette swatches
fn draw_checkerboard_small(ui: &egui::Ui, rect: egui::Rect) {
    let check_size: f32 = 4.0;
    let light = egui::Color32::from_gray(200);
    let dark = egui::Color32::from_gray(150);

    let mut y = rect.top();
    let mut row = 0;
    while y < rect.bottom() {
        let mut x = rect.left();
        let mut col = 0;
        while x < rect.right() {
            let check_rect = egui::Rect::from_min_size(
                egui::pos2(x, y),
                egui::vec2(check_size.min(rect.right() - x), check_size.min(rect.bottom() - y)),
            );
            let color = if (row + col) % 2 == 0 { light } else { dark };
            ui.painter().rect_filled(check_rect, 0.0, color);
            x += check_size;
            col += 1;
        }
        y += check_size;
        row += 1;
    }
}
