use egui;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use yoyopix_render::{ShaderCompileError, ParsedShaderParams, parse_shader_params, FINAL_SHADER};

// ── Shader tab (kept internally for pipeline compatibility) ──

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ShaderTab {
    Accumulate,
    Blur,
    Final,
}

impl ShaderTab {
    pub fn label(self) -> &'static str {
        match self {
            Self::Accumulate => "Accumulate",
            Self::Blur => "Blur",
            Self::Final => "Final",
        }
    }
}

// ── Preset ──

#[derive(Clone)]
pub struct ShaderPreset {
    pub name: String,
    /// The user-visible shader source (shown in editor).
    pub shader: String,
    // Internal pipeline fields (auto-generated for simple presets)
    pub accumulate: String,
    pub blur: String,
    pub final_pass: String,
    pub builtin: bool,
}

impl ShaderPreset {
    /// Create a simple single-shader preset. Accumulate/blur are auto-filled with passthroughs.
    fn simple(name: &str, shader: String) -> Self {
        Self {
            name: name.into(),
            accumulate: PASSTHROUGH_ACCUM.into(),
            blur: PASSTHROUGH_BLUR.into(),
            final_pass: shader.clone(),
            shader,
            builtin: true,
        }
    }
}

fn builtin_presets() -> Vec<ShaderPreset> {
    vec![
        ShaderPreset::simple("CRT Classic", FINAL_SHADER.into()),
        ShaderPreset::simple("Scanlines Only", make_scanlines_only_shader()),
        ShaderPreset::simple("Clean (No FX)", make_passthrough_final()),
    ]
}

// ── Editor state ──

pub struct ShaderEditorState {
    pub open: bool,
    /// The single shader source the user sees and edits.
    pub shader_source: String,
    pub compile_error: Option<ShaderCompileError>,
    pub needs_apply: bool,
    pub dirty: bool,
    pub selected_preset: usize,
    pub presets: Vec<ShaderPreset>,
    pub user_presets: Vec<ShaderPreset>,
    pub show_save_dialog: bool,
    pub save_name_buf: String,

    // Dynamic slider system
    pub parsed_params: Option<ParsedShaderParams>,
    /// Slider values keyed by field_name (e.g. "curvature").
    pub slider_values: HashMap<String, f32>,
    /// Whether custom (dynamic) uniforms are active.
    pub custom_uniforms_active: bool,
    /// Pending paste text from async clipboard read (WASM).
    pub pending_paste: Arc<Mutex<Option<String>>>,
}

impl Default for ShaderEditorState {
    fn default() -> Self {
        let presets = builtin_presets();
        Self {
            open: false,
            shader_source: FINAL_SHADER.into(),
            compile_error: None,
            needs_apply: false,
            dirty: false,
            selected_preset: 0,
            presets,
            user_presets: Vec::new(),
            show_save_dialog: false,
            save_name_buf: String::new(),
            parsed_params: None,
            slider_values: HashMap::new(),
            custom_uniforms_active: false,
            pending_paste: Arc::new(Mutex::new(None)),
        }
    }
}

impl ShaderEditorState {
    /// Load user presets from localStorage.
    pub fn load_user_presets(&mut self) {
        self.user_presets = crate::web_storage::load_shader_presets();
    }

    /// Take pending shader sources if Apply was requested. Clears the flag.
    /// Returns (accum, blur, final) — accum and blur are auto-generated passthroughs.
    pub fn take_pending(&mut self) -> Option<(String, String, String)> {
        if self.needs_apply {
            self.needs_apply = false;
            Some((
                PASSTHROUGH_ACCUM.into(),
                PASSTHROUGH_BLUR.into(),
                self.shader_source.clone(),
            ))
        } else {
            None
        }
    }

    fn load_preset(&mut self, preset: &ShaderPreset) {
        self.shader_source = preset.shader.clone();
        self.dirty = true;
        self.compile_error = None;
    }

    /// Parse the shader source for @slider/@builtin annotations.
    pub fn parse_all_params(&mut self) {
        let parsed = parse_shader_params(&self.shader_source);
        let has_annotations = !parsed.sliders.is_empty() || !parsed.builtins.is_empty();

        for slider in &parsed.sliders {
            self.slider_values.entry(slider.field_name.clone()).or_insert(slider.default);
        }

        self.parsed_params = Some(parsed);
        self.custom_uniforms_active = has_annotations;
    }

    /// Build raw uniform bytes for a given pass using current slider values.
    pub fn build_uniform_data(
        &self,
        pass: ShaderTab,
        time: f32,
        frame_count: f32,
        resolution: [f32; 2],
    ) -> Option<Vec<u8>> {
        match pass {
            // Accum and blur use passthrough — build minimal uniform data
            ShaderTab::Accumulate => {
                let data = vec![0u8; 16];
                // acc_modulate=0, ghosting=0 → pure passthrough
                Some(data)
            }
            ShaderTab::Blur => {
                let data = vec![0u8; 16];
                // direction=[0,0], blur_amount=0 → no blur
                Some(data)
            }
            ShaderTab::Final => {
                let parsed = self.parsed_params.as_ref()?;
                Some(parsed.build_uniform_bytes(&self.slider_values, time, frame_count, resolution))
            }
        }
    }

    /// Check if the shader has @slider annotations for dynamic sliders.
    pub fn has_dynamic_sliders(&self) -> bool {
        self.custom_uniforms_active
            && self.parsed_params.as_ref().map_or(false, |p| !p.sliders.is_empty())
    }
}

// ── UI ──

pub fn show_shader_editor(ctx: &egui::Context, state: &mut ShaderEditorState) {
    if !state.open {
        return;
    }

    let mut open = state.open;

    egui::Window::new("Shader Editor")
        .open(&mut open)
        .default_width(720.0)
        .default_height(500.0)
        .resizable(true)
        .show(ctx, |ui| {
            let panel_height = ui.available_height();
            ui.horizontal(|ui| {
                // ── Left panel: preset list ──
                ui.vertical(|ui| {
                    ui.set_min_width(150.0);
                    ui.set_max_width(150.0);
                    ui.set_min_height(panel_height);
                    ui.label(egui::RichText::new("Presets").strong());
                    ui.separator();

                    egui::ScrollArea::vertical()
                        .id_salt("shader_preset_scroll")
                        .max_height(panel_height - 80.0)
                        .show(ui, |ui| {
                            let mut clicked_preset: Option<(usize, ShaderPreset)> = None;
                            for (i, preset) in state.presets.iter().enumerate() {
                                let selected = state.selected_preset == i;
                                ui.push_id(format!("builtin_{}", i), |ui| {
                                    if ui.selectable_label(selected, &preset.name).clicked() {
                                        clicked_preset = Some((i, preset.clone()));
                                    }
                                });
                            }

                            if !state.user_presets.is_empty() {
                                ui.separator();
                                ui.label(egui::RichText::new("User").small().weak());
                                let offset = state.presets.len();
                                for (i, preset) in state.user_presets.iter().enumerate() {
                                    let idx = offset + i;
                                    let selected = state.selected_preset == idx;
                                    ui.push_id(format!("user_{}", i), |ui| {
                                        if ui.selectable_label(selected, &preset.name).clicked() {
                                            clicked_preset = Some((idx, preset.clone()));
                                        }
                                    });
                                }
                            }

                            if let Some((idx, preset)) = clicked_preset {
                                state.selected_preset = idx;
                                state.load_preset(&preset);
                            }
                        });

                    ui.separator();

                    ui.horizontal(|ui| {
                        if ui.small_button("Save").clicked() {
                            state.show_save_dialog = true;
                            state.save_name_buf = String::from("My Shader");
                        }
                        let is_user = state.selected_preset >= state.presets.len();
                        if ui.add_enabled(is_user, egui::Button::new("Delete").small()).clicked() {
                            let user_idx = state.selected_preset - state.presets.len();
                            let name = state.user_presets[user_idx].name.clone();
                            crate::web_storage::delete_shader_preset(&name);
                            state.user_presets.remove(user_idx);
                            state.selected_preset = 0;
                        }
                    });

                    ui.horizontal(|ui| {
                        if ui.small_button("Import").clicked() {
                            import_shader_file(state);
                        }
                        if ui.small_button("Export").clicked() {
                            export_shader_file(state);
                        }
                    });
                });

                ui.separator();

                // ── Right panel: single code editor ──
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Shader (WGSL)").strong().small());
                        if ui.small_button("New").clicked() {
                            state.shader_source = STARTER_TEMPLATE.into();
                            state.dirty = true;
                            state.compile_error = None;
                        }
                    });
                    ui.separator();

                    let source = &mut state.shader_source;

                    // Line number gutter + code editor
                    let line_count = source.lines().count().max(1);
                    let max_h = ui.available_height() - 60.0;

                    egui::ScrollArea::both()
                        .id_salt("shader_code_scroll")
                        .max_height(max_h)
                        .show(ui, |ui| {
                            ui.horizontal_top(|ui| {
                                // Line number gutter
                                let digits = format!("{}", line_count).len().max(2);
                                let gutter_width = digits as f32 * 8.0 + 12.0;
                                ui.vertical(|ui| {
                                    ui.set_min_width(gutter_width);
                                    ui.set_max_width(gutter_width);
                                    let mut line_nums = String::new();
                                    for i in 1..=line_count {
                                        if i > 1 { line_nums.push('\n'); }
                                        line_nums.push_str(&format!("{:>width$}", i, width = digits));
                                    }
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(&line_nums)
                                                .monospace()
                                                .color(egui::Color32::from_rgb(100, 100, 120))
                                        ).wrap_mode(egui::TextWrapMode::Extend)
                                    );
                                });

                                // Code editor
                                let output = egui::TextEdit::multiline(source)
                                    .id(ui.id().with("shader_code_edit"))
                                    .font(egui::TextStyle::Monospace)
                                    .desired_width(f32::INFINITY)
                                    .desired_rows(20)
                                    .code_editor()
                                    .show(ui);
                            if output.response.changed() {
                                state.dirty = true;
                            }

                            // Manual clipboard handling for WASM compatibility.
                            if output.response.has_focus() {
                                if let Some(cursor_range) = output.cursor_range {
                                    let start = cursor_range.primary.index.min(cursor_range.secondary.index);
                                    let end = cursor_range.primary.index.max(cursor_range.secondary.index);
                                    let has_selection = start != end;

                                    let ctrl = ui.input(|i| i.modifiers.ctrl || i.modifiers.command);

                                    if ctrl && ui.input(|i| i.key_pressed(egui::Key::C)) && has_selection {
                                        let selected = source.get(start..end).unwrap_or("").to_string();
                                        ui.output_mut(|o| o.commands.push(egui::OutputCommand::CopyText(selected)));
                                    }

                                    if ctrl && ui.input(|i| i.key_pressed(egui::Key::X)) && has_selection {
                                        let selected = source.get(start..end).unwrap_or("").to_string();
                                        ui.output_mut(|o| o.commands.push(egui::OutputCommand::CopyText(selected)));
                                        source.drain(start..end);
                                        state.dirty = true;
                                    }

                                    let pasted = ui.input(|i| i.events.iter().find_map(|e| {
                                        if let egui::Event::Paste(text) = e { Some(text.clone()) } else { None }
                                    }));
                                    let async_pasted = state.pending_paste.lock().unwrap().take();
                                    let paste_text = pasted.or(async_pasted);
                                    if let Some(ref text) = paste_text {
                                        if has_selection {
                                            source.replace_range(start..end, text);
                                        } else {
                                            source.insert_str(start, text);
                                        }
                                        state.dirty = true;
                                    }

                                    if ctrl && ui.input(|i| i.key_pressed(egui::Key::V)) && paste_text.is_none() {
                                        #[cfg(target_arch = "wasm32")]
                                        {
                                            let pending = state.pending_paste.clone();
                                            let ctx = ui.ctx().clone();
                                            wasm_bindgen_futures::spawn_local(async move {
                                                match crate::web_clipboard::read_clipboard_text().await {
                                                    Ok(Some(text)) => {
                                                        *pending.lock().unwrap() = Some(text);
                                                        ctx.request_repaint();
                                                    }
                                                    Ok(None) => {}
                                                    Err(e) => log::warn!("Clipboard read failed: {}", e),
                                                }
                                            });
                                        }
                                    }
                                }
                            }
                            }); // end horizontal_top
                        });

                    // Error display
                    if let Some(ref err) = state.compile_error {
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new("Error:").color(egui::Color32::from_rgb(255, 80, 80)).strong());
                            ui.label(egui::RichText::new(&err.message)
                                .color(egui::Color32::from_rgb(255, 120, 120))
                                .monospace());
                        });
                    }

                    ui.add_space(4.0);

                    // Apply / Reset buttons
                    ui.horizontal(|ui| {
                        let apply_text = if state.dirty { "Apply *" } else { "Apply" };
                        if ui.button(apply_text).clicked() || (state.dirty && ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Enter))) {
                            state.needs_apply = true;
                            state.dirty = false;
                        }

                        if ui.button("Reset to Preset").clicked() {
                            let idx = state.selected_preset;
                            if idx < state.presets.len() {
                                state.load_preset(&state.presets[idx].clone());
                            } else {
                                let user_idx = idx - state.presets.len();
                                if user_idx < state.user_presets.len() {
                                    state.load_preset(&state.user_presets[user_idx].clone());
                                }
                            }
                            state.needs_apply = true;
                            state.dirty = false;
                        }
                    });
                });
            });
        });

    state.open = open;

    if state.show_save_dialog {
        show_save_preset_dialog(ctx, state);
    }
}

fn show_save_preset_dialog(ctx: &egui::Context, state: &mut ShaderEditorState) {
    let mut close = false;

    egui::Window::new("Save Shader Preset")
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label("Name:");
                ui.text_edit_singleline(&mut state.save_name_buf);
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.button("Save").clicked() {
                    let preset = ShaderPreset {
                        name: state.save_name_buf.clone(),
                        shader: state.shader_source.clone(),
                        accumulate: PASSTHROUGH_ACCUM.into(),
                        blur: PASSTHROUGH_BLUR.into(),
                        final_pass: state.shader_source.clone(),
                        builtin: false,
                    };
                    let json = preset_to_json(&preset);
                    crate::web_storage::save_shader_preset(&preset.name, &json);
                    if let Some(existing) = state.user_presets.iter_mut().find(|p| p.name == preset.name) {
                        *existing = preset;
                    } else {
                        state.user_presets.push(preset);
                    }
                    close = true;
                }
                if ui.button("Cancel").clicked() {
                    close = true;
                }
            });
        });

    if close {
        state.show_save_dialog = false;
    }
}

// ── JSON serialization ──

pub fn preset_to_json(preset: &ShaderPreset) -> String {
    format!(
        r#"{{"name":"{}","shader":{},"accumulate":{},"blur":{},"final_pass":{}}}"#,
        escape_json_string(&preset.name),
        serde_json::to_string(&preset.shader).unwrap_or_default(),
        serde_json::to_string(&preset.accumulate).unwrap_or_default(),
        serde_json::to_string(&preset.blur).unwrap_or_default(),
        serde_json::to_string(&preset.final_pass).unwrap_or_default(),
    )
}

pub fn preset_from_json(json: &str) -> Option<ShaderPreset> {
    let val: serde_json::Value = serde_json::from_str(json).ok()?;
    // Support both new format (has "shader" field) and old format (only has final_pass)
    let shader = val.get("shader").and_then(|v| v.as_str())
        .or_else(|| val.get("final_pass").and_then(|v| v.as_str()))?
        .to_string();
    Some(ShaderPreset {
        name: val.get("name")?.as_str()?.to_string(),
        shader,
        accumulate: val.get("accumulate").and_then(|v| v.as_str())
            .unwrap_or(PASSTHROUGH_ACCUM).to_string(),
        blur: val.get("blur").and_then(|v| v.as_str())
            .unwrap_or(PASSTHROUGH_BLUR).to_string(),
        final_pass: val.get("final_pass").and_then(|v| v.as_str())
            .unwrap_or("").to_string(),
        builtin: false,
    })
}

fn escape_json_string(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
}

// ── File import / export ──

fn import_shader_file(_state: &mut ShaderEditorState) {
    #[cfg(target_arch = "wasm32")]
    {
        log::info!("Shader import: use File > Import Shader or the pending_io channel");
    }
}

fn export_shader_file(state: &ShaderEditorState) {
    #[cfg(target_arch = "wasm32")]
    {
        let json = preset_to_json(&ShaderPreset {
            name: "Exported Shader".into(),
            shader: state.shader_source.clone(),
            accumulate: PASSTHROUGH_ACCUM.into(),
            blur: PASSTHROUGH_BLUR.into(),
            final_pass: state.shader_source.clone(),
            builtin: false,
        });
        let bytes = json.into_bytes();
        wasm_bindgen_futures::spawn_local(async move {
            match crate::web_fs::pick_and_save("shader.json", "Shader Preset", ".json", &bytes).await {
                Ok(_) => log::info!("Shader exported successfully"),
                Err(e) => {
                    if !e.contains("AbortError") && !e.contains("user aborted") {
                        log::error!("Shader export failed: {}", e);
                    }
                }
            }
        });
    }
}

// ── Passthrough shaders (used internally for accumulate and blur passes) ──

pub const PASSTHROUGH_ACCUM: &str = r#"struct AccumUniforms {
    acc_modulate: f32,
    ghosting: f32,
    _pad0: f32,
    _pad1: f32,
};

@group(0) @binding(0) var current_tex: texture_2d<f32>;
@group(0) @binding(1) var feedback_tex: texture_2d<f32>;
@group(0) @binding(2) var tex_sampler: sampler;
@group(0) @binding(3) var<uniform> params: AccumUniforms;

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32) -> VertexOutput {
    var out: VertexOutput;
    let x = f32(i32(vi & 1u)) * 4.0 - 1.0;
    let y = f32(i32(vi >> 1u)) * 4.0 - 1.0;
    out.position = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = vec2<f32>((x + 1.0) * 0.5, (1.0 - y) * 0.5);
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    return textureSampleLevel(current_tex, tex_sampler, in.uv, 0.0);
}
"#;

pub const PASSTHROUGH_BLUR: &str = r#"struct BlurUniforms {
    direction: vec2<f32>,
    blur_amount: f32,
    _pad: f32,
};

@group(0) @binding(0) var input_tex: texture_2d<f32>;
@group(0) @binding(1) var tex_sampler: sampler;
@group(0) @binding(2) var<uniform> params: BlurUniforms;

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32) -> VertexOutput {
    var out: VertexOutput;
    let x = f32(i32(vi & 1u)) * 4.0 - 1.0;
    let y = f32(i32(vi >> 1u)) * 4.0 - 1.0;
    out.position = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = vec2<f32>((x + 1.0) * 0.5, (1.0 - y) * 0.5);
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    return textureSampleLevel(input_tex, tex_sampler, in.uv, 0.0);
}
"#;

// ── Preset shader variants ──

fn make_passthrough_final() -> String {
    r#"// Clean passthrough — source image with no effects
//
// @builtin resolution
// @builtin time

struct Params {
    resolution: vec2<f32>,
    time: f32,
    _pad: f32,
};

@group(0) @binding(0) var sharp_tex: texture_2d<f32>;
@group(0) @binding(1) var blur_tex: texture_2d<f32>;
@group(0) @binding(2) var tex_sampler: sampler;
@group(0) @binding(3) var<uniform> params: Params;

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32) -> VertexOutput {
    var out: VertexOutput;
    let x = f32(i32(vi & 1u)) * 4.0 - 1.0;
    let y = f32(i32(vi >> 1u)) * 4.0 - 1.0;
    out.position = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = vec2<f32>((x + 1.0) * 0.5, (1.0 - y) * 0.5);
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let color = textureSampleLevel(sharp_tex, tex_sampler, in.uv, 0.0);
    return vec4<f32>(color.rgb, 1.0);
}
"#.into()
}

fn make_scanlines_only_shader() -> String {
    r#"// Scanlines only — minimal CRT effect
//
// @builtin resolution
// @slider scanline_strength 0.0 1.0 0.5 "Scanline Strength"
// @slider mask_strength 0.0 1.0 0.4 "Shadow Mask"
// @slider gamma 0.3 3.0 1.0 "Gamma"

struct Params {
    resolution: vec2<f32>,
    scanline_strength: f32,
    mask_strength: f32,
    gamma: f32,
    _pad0: f32,
    _pad1: f32,
    _pad2: f32,
};

@group(0) @binding(0) var sharp_tex: texture_2d<f32>;
@group(0) @binding(1) var blur_tex: texture_2d<f32>;
@group(0) @binding(2) var tex_sampler: sampler;
@group(0) @binding(3) var<uniform> params: Params;

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32) -> VertexOutput {
    var out: VertexOutput;
    let x = f32(i32(vi & 1u)) * 4.0 - 1.0;
    let y = f32(i32(vi >> 1u)) * 4.0 - 1.0;
    out.position = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = vec2<f32>((x + 1.0) * 0.5, (1.0 - y) * 0.5);
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    var color = textureSampleLevel(sharp_tex, tex_sampler, in.uv, 0.0).rgb;

    // Scanlines
    let scan_y = in.uv.y * params.resolution.y;
    let scanline = 1.0 - params.scanline_strength * 0.5 * (1.0 - cos(scan_y * 3.14159265 * 2.0));
    color *= scanline;

    // Shadow mask (vertical RGB sub-pixel)
    if params.mask_strength > 0.0 {
        let px = i32(in.uv.x * params.resolution.x);
        let mask_phase = px % 3;
        var mask = vec3<f32>(1.0);
        if mask_phase == 0 {
            mask = vec3<f32>(1.0, 1.0 - params.mask_strength * 0.5, 1.0 - params.mask_strength * 0.5);
        } else if mask_phase == 1 {
            mask = vec3<f32>(1.0 - params.mask_strength * 0.5, 1.0, 1.0 - params.mask_strength * 0.5);
        } else {
            mask = vec3<f32>(1.0 - params.mask_strength * 0.5, 1.0 - params.mask_strength * 0.5, 1.0);
        }
        color *= mask;
    }

    // Gamma
    let inv_gamma = vec3<f32>(1.0 / params.gamma);
    color = pow(max(color, vec3<f32>(0.0)), inv_gamma);

    return vec4<f32>(clamp(color, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
"#.into()
}

/// Starter template for a new shader. Minimal working shader with comments explaining the API.
pub const STARTER_TEMPLATE: &str = r#"// ── New Shader ──
// Write your effect here! Available inputs:
//   sharp_tex  — the pixel art source image (texture)
//   blur_tex   — unused in single-shader mode
//   tex_sampler — linear sampler for texture reads
//   params     — your custom uniform struct (driven by @slider annotations)
//
// Add sliders with:  // @slider field_name min max default "Label"
// Add builtins with: // @builtin time  (or: resolution, frame_count)
//
// Example:
// @slider brightness 0.5 2.0 1.0 "Brightness"
// @builtin resolution
// @builtin time

// @slider brightness 0.5 2.0 1.0 "Brightness"
// @builtin resolution
// @builtin time

struct Params {
    resolution: vec2<f32>,
    brightness: f32,
    time: f32,
};

@group(0) @binding(0) var sharp_tex: texture_2d<f32>;
@group(0) @binding(1) var blur_tex: texture_2d<f32>;
@group(0) @binding(2) var tex_sampler: sampler;
@group(0) @binding(3) var<uniform> params: Params;

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32) -> VertexOutput {
    var out: VertexOutput;
    let x = f32(i32(vi & 1u)) * 4.0 - 1.0;
    let y = f32(i32(vi >> 1u)) * 4.0 - 1.0;
    out.position = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = vec2<f32>((x + 1.0) * 0.5, (1.0 - y) * 0.5);
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    // Pixel-perfect read (sharp, no blending between pixels):
    let pixel = vec2<i32>(in.uv * params.resolution);
    var color = textureLoad(sharp_tex, pixel, 0).rgb;

    // Alternative: smooth/blurry read (good for CRT glow effects):
    // var color = textureSampleLevel(sharp_tex, tex_sampler, in.uv, 0.0).rgb;

    // ── Your effect goes here ──
    color *= params.brightness;

    return vec4<f32>(color, 1.0);
}
"#;
