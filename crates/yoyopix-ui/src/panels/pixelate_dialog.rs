//! Pixelate/Dither filter dialog — movable window with pattern, palette, and preset controls.
//! Actually reduces canvas dimensions (downscale + dither). Backs up the entire sprite for cancel.

use egui;
use yoyopix_core::Sprite;
use yoyopix_algo::pixelate::PixelatePattern;
use crate::widgets::color_picker::hex_to_color;

// ---------------------------------------------------------------------------
// Presets
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PixelatePreset {
    BlackWhite,
    GameBoy,
    Cga,
    Sepia,
    Amber,
    Newspaper,
    Blueprint,
    Commodore,
    Pico8,
    Grayscale,
    Custom,
}

impl PixelatePreset {
    pub const ALL: [PixelatePreset; 10] = [
        Self::BlackWhite,
        Self::GameBoy,
        Self::Cga,
        Self::Sepia,
        Self::Amber,
        Self::Newspaper,
        Self::Blueprint,
        Self::Commodore,
        Self::Pico8,
        Self::Grayscale,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::BlackWhite => "B/W",
            Self::GameBoy => "GameBoy",
            Self::Cga => "CGA",
            Self::Sepia => "Sepia",
            Self::Amber => "Amber",
            Self::Newspaper => "Newspaper",
            Self::Blueprint => "Blueprint",
            Self::Commodore => "Commodore",
            Self::Pico8 => "Pico-8",
            Self::Grayscale => "Grayscale",
            Self::Custom => "Custom",
        }
    }

    pub fn colors(self) -> &'static [[u8; 3]] {
        match self {
            Self::BlackWhite => &[[0, 0, 0], [255, 255, 255]],
            Self::GameBoy => &[[15, 56, 15], [48, 98, 48], [139, 172, 15], [155, 188, 15]],
            Self::Cga => &[[0, 0, 0], [85, 255, 255], [255, 85, 255], [255, 255, 255]],
            Self::Sepia => &[[43, 23, 0], [107, 68, 0], [196, 148, 70], [255, 232, 184]],
            Self::Amber => &[[26, 8, 0], [255, 136, 0]],
            Self::Newspaper => &[[245, 240, 232], [26, 26, 26]],
            Self::Blueprint => &[[0, 17, 51], [0, 51, 102], [68, 136, 187], [187, 221, 255]],
            Self::Commodore => &[[0, 0, 0], [255, 255, 255], [136, 0, 0], [170, 255, 238], [204, 68, 204]],
            Self::Pico8 => &[[0, 0, 0], [29, 43, 83], [126, 37, 83], [255, 0, 77]],
            Self::Grayscale => &[[0, 0, 0], [85, 85, 85], [170, 170, 170], [255, 255, 255]],
            Self::Custom => &[],
        }
    }
}

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

pub struct PixelateState {
    /// Full backup of the sprite before any changes. Used for cancel and re-applying.
    pub backup_sprite: Sprite,
    /// Original sprite dimensions.
    pub orig_width: u32,
    pub orig_height: u32,

    // Parameters
    pub pattern: PixelatePattern,
    pub cell_size: u32,
    pub num_colors: usize,
    pub colors: [egui::Color32; 8],
    pub weights: [f32; 8],
    pub preset: PixelatePreset,
    pub hex_strings: [String; 8],

    /// When true, the sprite needs to be re-processed from the backup.
    pub params_dirty: bool,
}

impl PixelateState {
    pub fn new(sprite: Sprite) -> Self {
        let orig_width = sprite.width();
        let orig_height = sprite.height();
        let preset = PixelatePreset::BlackWhite;
        let mut state = Self {
            backup_sprite: sprite,
            orig_width,
            orig_height,
            pattern: PixelatePattern::Bayer4x4,
            cell_size: 2,
            num_colors: 2,
            colors: [egui::Color32::BLACK; 8],
            weights: [100.0; 8],
            preset,
            hex_strings: std::array::from_fn(|_| String::from("000000")),
            params_dirty: true,
        };
        state.apply_preset(preset);
        state
    }

    pub fn apply_preset(&mut self, preset: PixelatePreset) {
        self.preset = preset;
        let preset_colors = preset.colors();
        if preset_colors.is_empty() {
            return;
        }
        self.num_colors = preset_colors.len();
        for (i, &[r, g, b]) in preset_colors.iter().enumerate() {
            self.colors[i] = egui::Color32::from_rgb(r, g, b);
            self.hex_strings[i] = format!("{:02x}{:02x}{:02x}", r, g, b);
        }
        for i in preset_colors.len()..8 {
            self.weights[i] = 100.0;
        }
        self.params_dirty = true;
    }

    /// Fill extra color slots with descending greys when num_colors increases.
    pub fn fill_grey_slots(&mut self, old_count: usize) {
        if self.num_colors <= old_count {
            return;
        }
        for i in old_count..self.num_colors {
            let t = 1.0 - (i as f32 / (self.num_colors - 1).max(1) as f32);
            let v = (t * 255.0) as u8;
            self.colors[i] = egui::Color32::from_rgb(v, v, v);
            self.hex_strings[i] = format!("{:02x}{:02x}{:02x}", v, v, v);
            self.weights[i] = 100.0;
        }
    }

    fn sync_hex_from_color(&mut self, i: usize) {
        let c = self.colors[i];
        self.hex_strings[i] = format!("{:02x}{:02x}{:02x}", c.r(), c.g(), c.b());
    }

    fn sync_color_from_hex(&mut self, i: usize) {
        let hex = self.hex_strings[i].trim().trim_start_matches('#');
        if let Some(c) = hex_to_color(hex) {
            self.colors[i] = egui::Color32::from_rgb(
                (c[0] * 255.0) as u8,
                (c[1] * 255.0) as u8,
                (c[2] * 255.0) as u8,
            );
        }
    }

    /// Build the palette array for the algorithm.
    pub fn build_palette(&self) -> Vec<[u8; 4]> {
        (0..self.num_colors)
            .map(|i| {
                let c = self.colors[i];
                [c.r(), c.g(), c.b(), 255]
            })
            .collect()
    }

    /// Build the weights array for the algorithm (normalized from percentages).
    pub fn build_weights(&self) -> Vec<f32> {
        self.weights[..self.num_colors]
            .iter()
            .map(|&w| (w / 100.0).max(0.001))
            .collect()
    }

    /// Compute the output dimensions for the current cell_size.
    pub fn output_width(&self) -> u32 {
        let cs = self.cell_size.max(1);
        (self.orig_width + cs - 1) / cs
    }

    pub fn output_height(&self) -> u32 {
        let cs = self.cell_size.max(1);
        (self.orig_height + cs - 1) / cs
    }
}

// ---------------------------------------------------------------------------
// Dialog result
// ---------------------------------------------------------------------------

pub enum PixelateDialogResult {
    Open,
    Applied,
    Cancelled,
}

// ---------------------------------------------------------------------------
// Dialog UI
// ---------------------------------------------------------------------------

pub fn show_pixelate_dialog(
    ctx: &egui::Context,
    state: &mut PixelateState,
) -> PixelateDialogResult {
    let mut open = true;
    let mut result = PixelateDialogResult::Open;

    egui::Window::new("Pixelate")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_width(300.0)
        .show(ctx, |ui| {
            // -- Dimensions info --
            ui.horizontal(|ui| {
                ui.label(format!(
                    "{}x{} → {}x{}",
                    state.orig_width, state.orig_height,
                    state.output_width(), state.output_height(),
                ));
            });

            ui.add_space(4.0);

            // -- Pattern --
            ui.horizontal(|ui| {
                ui.label("Pattern");
                let current_label = state.pattern.label();
                egui::ComboBox::from_id_salt("pix_pattern")
                    .selected_text(current_label)
                    .width(140.0)
                    .show_ui(ui, |ui| {
                        for p in PixelatePattern::ALL {
                            if ui.selectable_label(state.pattern == p, p.label()).clicked() {
                                state.pattern = p;
                                state.params_dirty = true;
                            }
                        }
                    });
            });

            // -- Cell Size --
            ui.horizontal(|ui| {
                ui.label("Cell Size");
                let mut cs = state.cell_size as i32;
                if ui
                    .add(egui::Slider::new(&mut cs, 1..=32))
                    .changed()
                {
                    state.cell_size = cs as u32;
                    state.params_dirty = true;
                }
            });

            ui.separator();

            // -- Palette section --
            ui.label("Palette");

            // Preset
            ui.horizontal(|ui| {
                ui.label("Preset");
                let preset_label = state.preset.label();
                egui::ComboBox::from_id_salt("pix_preset")
                    .selected_text(preset_label)
                    .width(120.0)
                    .show_ui(ui, |ui| {
                        for p in PixelatePreset::ALL {
                            if ui.selectable_label(state.preset == p, p.label()).clicked() {
                                state.apply_preset(p);
                            }
                        }
                        if state.preset == PixelatePreset::Custom {
                            let _ = ui.selectable_label(true, "Custom");
                        }
                    });
            });

            // Colors count
            ui.horizontal(|ui| {
                ui.label("Colors");
                let mut nc = state.num_colors;
                egui::ComboBox::from_id_salt("pix_num_colors")
                    .selected_text(format!("{}", nc))
                    .width(60.0)
                    .show_ui(ui, |ui| {
                        for n in 2..=8usize {
                            if ui.selectable_label(nc == n, format!("{}", n)).clicked() {
                                nc = n;
                            }
                        }
                    });
                if nc != state.num_colors {
                    let old = state.num_colors;
                    state.num_colors = nc;
                    state.fill_grey_slots(old);
                    state.params_dirty = true;
                }
            });

            ui.add_space(4.0);

            // Color rows
            for i in 0..state.num_colors {
                ui.horizontal(|ui| {
                    let mut c = state.colors[i];
                    if ui.color_edit_button_srgba(&mut c).changed() {
                        state.colors[i] = c;
                        state.sync_hex_from_color(i);
                        state.preset = PixelatePreset::Custom;
                        state.params_dirty = true;
                    }

                    let hex_resp = ui.add(
                        egui::TextEdit::singleline(&mut state.hex_strings[i])
                            .desired_width(58.0)
                            .font(egui::TextStyle::Monospace),
                    );
                    if hex_resp.lost_focus() {
                        state.sync_color_from_hex(i);
                        state.preset = PixelatePreset::Custom;
                        state.params_dirty = true;
                    }

                    if ui
                        .add(
                            egui::Slider::new(&mut state.weights[i], 0.0..=100.0)
                                .suffix("%")
                                .fixed_decimals(0)
                                .max_decimals(0),
                        )
                        .changed()
                    {
                        state.params_dirty = true;
                    }
                });
            }

            ui.separator();

            // -- Buttons --
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() {
                    result = PixelateDialogResult::Cancelled;
                }
                if ui
                    .add(egui::Button::new("Apply").fill(egui::Color32::from_rgb(80, 127, 255)))
                    .clicked()
                {
                    result = PixelateDialogResult::Applied;
                }
            });
        });

    if !open {
        return PixelateDialogResult::Cancelled;
    }

    result
}
