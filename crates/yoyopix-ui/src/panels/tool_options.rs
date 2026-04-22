use egui;
use yoyopix_core::{TileEditMode, TileFlipFlags};
use crate::panels::toolbar::{ActiveTool, BrushShape, InkType, GradientShape, DitherPattern, FillSettings, PixelConnectivity, MarqueeMode, SelectionMode, SymmetryMode};
use crate::document::{TransformState, CropState, CropRatioMode, CropOverlay};
use crate::font_manager::{FontManager, TextToolSettings, TextAlignment};

/// Actions returned by the tool options bar.
pub enum ToolOptionsAction {
    ConfirmTransform,
    CancelTransform,
    FlipHorizontal,
    FlipVertical,
    NudgeTransform(f32, f32),
    /// Transform values (X/Y/W/H/Rot) changed in the inspector — needs recomposite.
    TransformChanged,
    TextSettingsChanged,
    LoadExternalFont,
    ConfirmText,
    CancelText,
    ConfirmCrop,
    CancelCrop,
}

/// Renders the tool options bar. Returns optional actions.
pub fn tool_options_bar(
    ui: &mut egui::Ui,
    active_tool: ActiveTool,
    brush_size: &mut u32,
    brush_shape: &mut BrushShape,
    pixel_perfect: &mut bool,
    ink_type: &mut InkType,
    ink_same_in_all_tools: &mut bool,
    gradient_shape: &mut GradientShape,
    dither_pattern: &mut DitherPattern,
    fill_settings: &mut FillSettings,
    spray_density: &mut u32,
    _marquee_mode: &mut MarqueeMode,
    symmetry: &mut SymmetryMode,
    transform_state: Option<&mut TransformState>,
    font_manager: &mut FontManager,
    text_settings: &mut TextToolSettings,
    selection_mode: &mut SelectionMode,
    tile_edit_mode: Option<&mut TileEditMode>,
    stamp_flip: Option<(&mut TileFlipFlags, bool)>,
    blur_strength: &mut f32,
    jumble_intensity: &mut u32,
    crop_state: Option<&mut CropState>,
    clone_aligned: &mut bool,
    clone_source: Option<yoyopix_core::Point>,
    show_character_panel: &mut bool,
    is_text_editing: bool,
    shade_ramp: &mut Vec<yoyopix_core::Rgba>,
) -> Option<ToolOptionsAction> {
    let mut action = None;

    ui.horizontal(|ui| {
        ui.set_height(24.0);

        // Tile edit mode toggle (when drawing pixels on tilemap layer)
        if let Some(mode) = tile_edit_mode {
            show_tile_edit_mode(ui, mode);
            ui.separator();
        }

        // Tile stamp flip toggles (when stamping tiles on tilemap layer)
        if let Some((flip, is_square)) = stamp_flip {
            show_stamp_flip_controls(ui, flip, is_square);
            ui.separator();
        }

        // Selection tools: always show mode icons first, regardless of transform state
        let is_selection_tool = matches!(active_tool,
            ActiveTool::RectSelect | ActiveTool::EllipseSelect | ActiveTool::MagicWand |
            ActiveTool::Lasso | ActiveTool::PolygonalLasso | ActiveTool::MagneticLasso
        );
        if is_selection_tool {
            show_selection_mode_icons(ui, selection_mode);
            ui.separator();
        }

        // If transform is active, show transform controls and return
        if let Some(ts) = transform_state {
            action = show_transform_options(ui, ts);
            return;
        }

        match active_tool {
            ActiveTool::Pencil | ActiveTool::Eraser | ActiveTool::Line | ActiveTool::Curve | ActiveTool::Contour | ActiveTool::Polygon => {
                show_brush_options(ui, brush_size, brush_shape);
                ui.separator();
                ui.checkbox(pixel_perfect, "Pixel Perfect");
                ui.separator();
                show_ink_options(ui, ink_type, ink_same_in_all_tools, shade_ramp);
                ui.separator();
                show_symmetry_options(ui, symmetry);
            }
            ActiveTool::Rectangle | ActiveTool::FilledRect | ActiveTool::Ellipse | ActiveTool::FilledEllipse => {
                show_brush_options(ui, brush_size, brush_shape);
                ui.separator();
                show_ink_options(ui, ink_type, ink_same_in_all_tools, shade_ramp);
                ui.separator();
                show_symmetry_options(ui, symmetry);
            }
            ActiveTool::Gradient => {
                ui.label("Shape:");
                if ui.selectable_label(*gradient_shape == GradientShape::Linear, "Linear").clicked() {
                    *gradient_shape = GradientShape::Linear;
                }
                if ui.selectable_label(*gradient_shape == GradientShape::Radial, "Radial").clicked() {
                    *gradient_shape = GradientShape::Radial;
                }
                ui.separator();
                ui.label("Dither:");
                if ui.selectable_label(*dither_pattern == DitherPattern::None, "Off").clicked() {
                    *dither_pattern = DitherPattern::None;
                }
                if ui.selectable_label(*dither_pattern == DitherPattern::Ordered2x2, "2x2").clicked() {
                    *dither_pattern = DitherPattern::Ordered2x2;
                }
                if ui.selectable_label(*dither_pattern == DitherPattern::Ordered4x4, "4x4").clicked() {
                    *dither_pattern = DitherPattern::Ordered4x4;
                }
                ui.separator();
                show_fill_settings(ui, fill_settings);
            }
            ActiveTool::Spray => {
                show_brush_options(ui, brush_size, brush_shape);
                ui.separator();
                ui.add(egui::Slider::new(spray_density, 1..=100).text("Density %"));
                ui.separator();
                show_ink_options(ui, ink_type, ink_same_in_all_tools, shade_ramp);
                ui.separator();
                show_symmetry_options(ui, symmetry);
            }
            ActiveTool::FloodFill => {
                show_fill_settings(ui, fill_settings);
            }
            ActiveTool::Eyedropper => {
                ui.label(egui::RichText::new("Eyedropper").weak());
            }
            ActiveTool::Move => {
                ui.label(egui::RichText::new("Move — drag canvas content").weak());
            }
            ActiveTool::Crop => {
                if let Some(cs) = crop_state {
                    show_crop_options(ui, cs, &mut action);
                } else {
                    ui.label(egui::RichText::new("Crop — resize canvas").weak());
                }
            }
            ActiveTool::MagicWand => {
                // Mode icons already shown above
                show_fill_settings(ui, fill_settings);
            }
            ActiveTool::RectSelect | ActiveTool::EllipseSelect |
            ActiveTool::Lasso | ActiveTool::PolygonalLasso => {
                // Mode icons already shown above (single code path for both transform/no-transform)
                ui.label(egui::RichText::new(active_tool.label()).weak());
            }
            ActiveTool::MagneticLasso => {
                ui.label(egui::RichText::new("Magnetic Lasso").weak());
            }
            ActiveTool::Blur => {
                show_brush_options(ui, brush_size, brush_shape);
                ui.separator();
                ui.add(egui::Slider::new(blur_strength, 0.1..=1.0).text("Strength"));
                ui.separator();
                show_symmetry_options(ui, symmetry);
            }
            ActiveTool::Jumble => {
                show_brush_options(ui, brush_size, brush_shape);
                ui.separator();
                ui.add(egui::Slider::new(jumble_intensity, 1..=8).text("Intensity"));
                ui.separator();
                show_symmetry_options(ui, symmetry);
            }
            ActiveTool::CloneStamp => {
                show_brush_options(ui, brush_size, brush_shape);
                ui.separator();
                ui.checkbox(clone_aligned, "Aligned");
                ui.separator();
                if let Some(src) = clone_source {
                    ui.label(egui::RichText::new(format!("Source: ({}, {})", src.x, src.y)).weak());
                } else {
                    ui.label(egui::RichText::new("Alt+Click to set source").weak());
                }
                ui.separator();
                show_symmetry_options(ui, symmetry);
            }
            ActiveTool::Text => {
                action = show_text_options(ui, font_manager, text_settings, show_character_panel, is_text_editing);
            }
        }
    });

    action
}

fn show_text_options(
    ui: &mut egui::Ui,
    font_manager: &mut FontManager,
    settings: &mut TextToolSettings,
    show_character_panel: &mut bool,
    is_text_editing: bool,
) -> Option<ToolOptionsAction> {
    let mut action = None;

    // Font picker dropdown
    let selected_name = font_manager.selected_font_name().to_string();

    let combo_response = egui::ComboBox::from_id_salt("text_font_picker")
        .selected_text(&selected_name)
        .width(160.0)
        .show_ui(ui, |ui| {
            // Search field at top
            ui.text_edit_singleline(&mut font_manager.search_text);
            ui.separator();

            let filter = font_manager.search_text.to_lowercase();
            let mut new_selection = None;
            let mut pin_toggle = None;

            // Pinned fonts section
            let mut shown_pinned = false;
            for idx in 0..font_manager.fonts.len() {
                let font = &font_manager.fonts[idx];
                if font.pinned && (filter.is_empty() || font.name.to_lowercase().contains(&filter)) {
                    shown_pinned = true;
                    let selected = idx == font_manager.selected_font_idx;
                    ui.horizontal(|ui| {
                        if ui.selectable_label(selected, &font.name).clicked() {
                            new_selection = Some(idx);
                        }
                        if ui.small_button("★").on_hover_text("Unpin").clicked() {
                            pin_toggle = Some(idx);
                        }
                    });
                }
            }

            if shown_pinned {
                ui.separator();
            }

            // All fonts (non-pinned)
            for idx in 0..font_manager.fonts.len() {
                let font = &font_manager.fonts[idx];
                if !font.pinned && (filter.is_empty() || font.name.to_lowercase().contains(&filter)) {
                    let selected = idx == font_manager.selected_font_idx;
                    ui.horizontal(|ui| {
                        if ui.selectable_label(selected, &font.name).clicked() {
                            new_selection = Some(idx);
                        }
                        if ui.small_button("☆").on_hover_text("Pin to favorites").clicked() {
                            pin_toggle = Some(idx);
                        }
                    });
                }
            }

            ui.separator();
            if ui.button("Load External Font...").clicked() {
                action = Some(ToolOptionsAction::LoadExternalFont);
            }

            (new_selection, pin_toggle)
        });

    // Apply font selection / pin toggle from dropdown
    if let Some(inner) = combo_response.inner {
        let (new_sel, pin_tog) = inner;
        if let Some(idx) = new_sel {
            if idx != font_manager.selected_font_idx {
                font_manager.selected_font_idx = idx;
                action = Some(ToolOptionsAction::TextSettingsChanged);
            }
        }
        if let Some(idx) = pin_tog {
            font_manager.toggle_pin(idx);
        }
    }

    // Font preview thumbnail (of currently selected font)
    {
        let ctx = ui.ctx().clone();
        let idx = font_manager.selected_font_idx;
        if let Some(tex_id) = font_manager.font_preview_texture(&ctx, idx) {
            let size = egui::vec2(80.0, 16.0);
            ui.image(egui::ImageSource::Texture(egui::load::SizedTexture::new(tex_id, size)));
        }
    }

    ui.separator();

    // Font size
    ui.label("Size:");
    let mut size = settings.font_size as u32;
    if ui.add(egui::DragValue::new(&mut size).range(4..=256).speed(0.5)).changed() {
        settings.font_size = size as f32;
        action = Some(ToolOptionsAction::TextSettingsChanged);
    }

    ui.separator();

    // Bold / Italic toggles
    let bold_text = egui::RichText::new("B").strong();
    if ui.selectable_label(settings.bold, bold_text)
        .on_hover_text("Bold")
        .clicked()
    {
        settings.bold = !settings.bold;
        action = Some(ToolOptionsAction::TextSettingsChanged);
    }
    let italic_text = egui::RichText::new("I").italics();
    if ui.selectable_label(settings.italic, italic_text)
        .on_hover_text("Italic")
        .clicked()
    {
        settings.italic = !settings.italic;
        action = Some(ToolOptionsAction::TextSettingsChanged);
    }

    ui.separator();

    // Alignment buttons
    if ui.selectable_label(settings.alignment == TextAlignment::Left, "L")
        .on_hover_text("Align left")
        .clicked()
    {
        settings.alignment = TextAlignment::Left;
        action = Some(ToolOptionsAction::TextSettingsChanged);
    }
    if ui.selectable_label(settings.alignment == TextAlignment::Center, "C")
        .on_hover_text("Align center")
        .clicked()
    {
        settings.alignment = TextAlignment::Center;
        action = Some(ToolOptionsAction::TextSettingsChanged);
    }
    if ui.selectable_label(settings.alignment == TextAlignment::Right, "R")
        .on_hover_text("Align right")
        .clicked()
    {
        settings.alignment = TextAlignment::Right;
        action = Some(ToolOptionsAction::TextSettingsChanged);
    }

    ui.separator();

    // Anti-aliasing toggle
    if ui.selectable_label(settings.anti_aliasing, "AA")
        .on_hover_text("Anti-aliasing (off = crisp pixel mode)")
        .clicked()
    {
        settings.anti_aliasing = !settings.anti_aliasing;
        action = Some(ToolOptionsAction::TextSettingsChanged);
    }

    ui.separator();

    // Fill / Stroke radio toggles
    if ui.selectable_label(settings.fill_mode, "Fill")
        .on_hover_text("Solid fill")
        .clicked()
    {
        settings.fill_mode = true;
        action = Some(ToolOptionsAction::TextSettingsChanged);
    }
    if ui.selectable_label(!settings.fill_mode, "Stroke")
        .on_hover_text("Outline only")
        .clicked()
    {
        settings.fill_mode = false;
        action = Some(ToolOptionsAction::TextSettingsChanged);
    }

    // Stroke width (only when in stroke mode)
    if !settings.fill_mode {
        ui.label("W:");
        let mut sw = settings.stroke_width;
        if ui.add(egui::DragValue::new(&mut sw).range(1..=8).speed(0.2)).changed() {
            settings.stroke_width = sw;
            action = Some(ToolOptionsAction::TextSettingsChanged);
        }
    }

    ui.separator();

    // Character panel toggle
    let panel_label = if *show_character_panel { "Char" } else { "Char" };
    if ui.selectable_label(*show_character_panel, egui::RichText::new(panel_label).small())
        .on_hover_text("Toggle Character panel")
        .clicked()
    {
        *show_character_panel = !*show_character_panel;
    }

    // Confirm / Cancel buttons (shown when text editing is active)
    if is_text_editing {
        ui.separator();
        if ui.button("Cancel").on_hover_text("Cancel text editing (Esc)").clicked() {
            action = Some(ToolOptionsAction::CancelText);
        }
        if ui.button("Commit").on_hover_text("Commit text (Enter)").clicked() {
            action = Some(ToolOptionsAction::ConfirmText);
        }
    }

    action
}

fn show_selection_mode_icons(ui: &mut egui::Ui, selection_mode: &mut SelectionMode) {
    // Auto-detect mode from modifier keys for visual feedback
    // (Right-click = Subtract is not reflected here since it's a mouse action)
    let (shift_held, ctrl_held) = ui.ctx().input(|i|
        (i.modifiers.shift, i.modifiers.ctrl)
    );
    let highlight_mode = if ctrl_held && shift_held {
        SelectionMode::Intersect
    } else if shift_held {
        SelectionMode::Add
    } else {
        *selection_mode
    };

    for mode in [SelectionMode::Replace, SelectionMode::Add,
                 SelectionMode::Subtract, SelectionMode::Intersect] {
        let selected = highlight_mode == mode;
        let icon_size = 18.0;
        let padding = 2.0;
        let total = icon_size + padding * 2.0;
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(total, total),
            egui::Sense::click(),
        );

        if response.clicked() {
            *selection_mode = mode;
        }

        if ui.is_rect_visible(rect) {
            let visuals = ui.style().interact_selectable(&response, selected);
            ui.painter().rect_filled(rect, 2.0, visuals.bg_fill);
            let icon_rect = rect.shrink(padding);
            let color = visuals.text_color();
            paint_selection_mode_icon(ui.painter(), icon_rect, mode, color);
        }

        response.on_hover_text(format!("{} — {}", mode.label(), mode.tooltip()));
    }
}

fn show_brush_options(ui: &mut egui::Ui, brush_size: &mut u32, brush_shape: &mut BrushShape) {
    ui.label("Size:");
    ui.add(egui::DragValue::new(brush_size).range(1..=64).speed(0.2));
    ui.separator();
    if ui.selectable_label(*brush_shape == BrushShape::Circle, "○").on_hover_text("Circle").clicked() {
        *brush_shape = BrushShape::Circle;
    }
    if ui.selectable_label(*brush_shape == BrushShape::Square, "□").on_hover_text("Square").clicked() {
        *brush_shape = BrushShape::Square;
    }
}

fn show_ink_options(ui: &mut egui::Ui, ink_type: &mut InkType, ink_same_in_all_tools: &mut bool, shade_ramp: &mut Vec<yoyopix_core::Rgba>) {
    ui.label("Ink:");
    egui::ComboBox::from_id_salt("tool_options_ink")
        .selected_text(ink_type.label())
        .width(100.0)
        .show_ui(ui, |ui| {
            let inks = [
                InkType::Simple,
                InkType::AlphaBlend,
                InkType::Replace,
                InkType::LockAlpha,
                InkType::ShadingDarken,
                InkType::ShadingLighten,
                InkType::Shading,
                InkType::Tint,
            ];
            for ink in inks {
                ui.selectable_value(ink_type, ink, ink.label())
                    .on_hover_text(ink.description());
            }
            ui.separator();
            ui.checkbox(ink_same_in_all_tools, "Same in all Tools");
        });

    // Show shade ramp UI when Shading ink is active
    if *ink_type == InkType::Shading {
        ui.separator();

        // Draw each color in the ramp as a small square
        let mut remove_idx: Option<usize> = None;
        for (i, &color) in shade_ramp.iter().enumerate() {
            let size = egui::vec2(16.0, 16.0);
            let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
            let ec = egui::Color32::from_rgba_unmultiplied(color.r, color.g, color.b, color.a);
            ui.painter().rect_filled(rect, 0.0, ec);
            ui.painter().rect_stroke(rect, 0.0, egui::Stroke::new(0.5, egui::Color32::from_gray(80)), egui::StrokeKind::Outside);
            if resp.secondary_clicked() {
                remove_idx = Some(i);
            }
            resp.on_hover_text(format!("#{}: ({}, {}, {}, {}) — right-click to remove", i, color.r, color.g, color.b, color.a));
        }
        if let Some(idx) = remove_idx {
            shade_ramp.remove(idx);
        }

        if shade_ramp.is_empty() {
            ui.label(egui::RichText::new("Shift+click palette to build ramp").weak());
        }

        // Gear menu for Reverse / Clear
        ui.menu_button("\u{2699}", |ui| {
            ui.set_min_width(140.0);
            if ui.button("Reverse Shade").clicked() {
                shade_ramp.reverse();
                ui.close_menu();
            }
            if ui.button("Clear Shade").clicked() {
                shade_ramp.clear();
                ui.close_menu();
            }
        });
    }
}

fn show_transform_options(ui: &mut egui::Ui, ts: &mut TransformState) -> Option<ToolOptionsAction> {
    let mut action = None;

    // Read current decomposed values for the UI
    let origin = ts.current_transform.canvas_origin();
    let (sx, sy, angle_rad, _shear) = ts.current_transform.decompose();
    let lb = ts.current_transform.local_bounds;

    ui.label("X:");
    let mut x = origin.x;
    if ui.add(egui::DragValue::new(&mut x).speed(1.0)).changed() {
        let dx = x - origin.x;
        ts.current_transform.translate(dx, 0.0);
        action = Some(ToolOptionsAction::TransformChanged);
    }

    ui.label("Y:");
    let mut y = origin.y;
    if ui.add(egui::DragValue::new(&mut y).speed(1.0)).changed() {
        let dy = y - origin.y;
        ts.current_transform.translate(0.0, dy);
        action = Some(ToolOptionsAction::TransformChanged);
    }

    ui.separator();

    ui.label("W:");
    let mut w = (sx.abs() * lb.w).round();
    if ui.add(egui::DragValue::new(&mut w).range(1.0..=4096.0).speed(1.0)).changed() {
        let new_sx = w.max(1.0) / lb.w;
        let ratio = if sx.abs() > 0.001 { new_sx / sx.abs() } else { new_sx };
        let pivot = ts.current_transform.pivot();
        ts.current_transform.scale_around(ratio, 1.0, pivot);
        action = Some(ToolOptionsAction::TransformChanged);
    }

    ui.label("H:");
    let mut h = (sy.abs() * lb.h).round();
    if ui.add(egui::DragValue::new(&mut h).range(1.0..=4096.0).speed(1.0)).changed() {
        let new_sy = h.max(1.0) / lb.h;
        let ratio = if sy.abs() > 0.001 { new_sy / sy.abs() } else { new_sy };
        let pivot = ts.current_transform.pivot();
        ts.current_transform.scale_around(1.0, ratio, pivot);
        action = Some(ToolOptionsAction::TransformChanged);
    }

    ui.separator();

    ui.label("Rot:");
    let mut rot_deg = angle_rad.to_degrees();
    if ui.add(egui::DragValue::new(&mut rot_deg).speed(1.0).suffix("°")).changed() {
        ts.current_transform.set_angle_deg(rot_deg);
        action = Some(ToolOptionsAction::TransformChanged);
    }

    ui.separator();

    if ui.button("Flip H").on_hover_text("Shift+H").clicked() {
        action = Some(ToolOptionsAction::FlipHorizontal);
    }
    if ui.button("Flip V").on_hover_text("Shift+V").clicked() {
        action = Some(ToolOptionsAction::FlipVertical);
    }

    ui.separator();

    ui.checkbox(&mut ts.use_rotsprite, "RotSprite")
        .on_hover_text("Pixel-art-aware rotation (smoother edges)");

    ui.separator();

    if ui.button("✓ Confirm").on_hover_text("Enter").clicked() {
        action = Some(ToolOptionsAction::ConfirmTransform);
    }
    if ui.button("✗ Cancel").on_hover_text("Backspace").clicked() {
        action = Some(ToolOptionsAction::CancelTransform);
    }

    action
}

fn show_tile_edit_mode(ui: &mut egui::Ui, mode: &mut TileEditMode) {
    ui.label("Tile:");
    if ui.selectable_label(*mode == TileEditMode::Manual, "Manual")
        .on_hover_text("Edit tile in-place (all instances update)")
        .clicked()
    {
        *mode = TileEditMode::Manual;
    }
    if ui.selectable_label(*mode == TileEditMode::Auto, "Auto")
        .on_hover_text("Match existing tile or create new")
        .clicked()
    {
        *mode = TileEditMode::Auto;
    }
    if ui.selectable_label(*mode == TileEditMode::Stack, "Stack")
        .on_hover_text("Always create new tile copy")
        .clicked()
    {
        *mode = TileEditMode::Stack;
    }
}

fn show_stamp_flip_controls(ui: &mut egui::Ui, flip: &mut TileFlipFlags, is_square: bool) {
    ui.label("Flip:");
    if ui.selectable_label(flip.flip_h, "H")
        .on_hover_text("Flip Horizontal (Space+B)")
        .clicked()
    {
        flip.flip_h = !flip.flip_h;
    }
    if ui.selectable_label(flip.flip_v, "V")
        .on_hover_text("Flip Vertical (Space+N)")
        .clicked()
    {
        flip.flip_v = !flip.flip_v;
    }
    if is_square {
        if ui.selectable_label(flip.flip_d, "D")
            .on_hover_text("Flip Diagonal (Space+M)")
            .clicked()
        {
            flip.flip_d = !flip.flip_d;
        }
    }
}

fn show_symmetry_options(ui: &mut egui::Ui, symmetry: &mut SymmetryMode) {
    ui.label("Sym:");
    for mode in [SymmetryMode::None, SymmetryMode::Horizontal, SymmetryMode::Vertical, SymmetryMode::Both] {
        if ui.selectable_label(*symmetry == mode, mode.label()).clicked() {
            *symmetry = mode;
        }
    }
}

/// Draw a selection mode icon using the "two overlapping squares" metaphor.
fn paint_selection_mode_icon(
    painter: &egui::Painter,
    rect: egui::Rect,
    mode: SelectionMode,
    color: egui::Color32,
) {
    let w = rect.width();
    let h = rect.height();
    let stroke = egui::Stroke::new(1.2, color);
    let dim_stroke = egui::Stroke::new(1.2, color.linear_multiply(0.4));
    let fill = color.linear_multiply(0.25);

    match mode {
        SelectionMode::Replace => {
            // Single dashed square
            let inset = w * 0.15;
            let sq = rect.shrink(inset);
            let dash = 3.0;
            let gap = 2.0;
            let sw = 1.2;
            draw_dashed_line_h(painter, sq.left_top(), sq.right_top(), sw, dash, gap, color);
            draw_dashed_line_v(painter, sq.right_top(), sq.right_bottom(), sw, dash, gap, color);
            draw_dashed_line_h(painter, sq.left_bottom(), sq.right_bottom(), sw, dash, gap, color);
            draw_dashed_line_v(painter, sq.left_top(), sq.left_bottom(), sw, dash, gap, color);
        }
        SelectionMode::Add => {
            // Two overlapping squares, both filled (union)
            let a_size = w * 0.6;
            let a_rect = egui::Rect::from_min_size(rect.min, egui::vec2(a_size, a_size));
            let b_rect = egui::Rect::from_min_size(
                rect.min + egui::vec2(w - a_size, h - a_size),
                egui::vec2(a_size, a_size),
            );
            painter.rect_filled(a_rect, 0.0, fill);
            painter.rect_stroke(a_rect, 0.0, stroke, egui::StrokeKind::Outside);
            painter.rect_filled(b_rect, 0.0, fill);
            painter.rect_stroke(b_rect, 0.0, stroke, egui::StrokeKind::Outside);
            // Small "+" sign in top-right corner
            let cx = rect.right() - 3.0;
            let cy = rect.top() + 3.0;
            let s = 2.0;
            painter.line_segment([egui::pos2(cx - s, cy), egui::pos2(cx + s, cy)], stroke);
            painter.line_segment([egui::pos2(cx, cy - s), egui::pos2(cx, cy + s)], stroke);
        }
        SelectionMode::Subtract => {
            // First square filled, second is outline only (cuts from first)
            let a_size = w * 0.6;
            let a_rect = egui::Rect::from_min_size(rect.min, egui::vec2(a_size, a_size));
            let b_rect = egui::Rect::from_min_size(
                rect.min + egui::vec2(w - a_size, h - a_size),
                egui::vec2(a_size, a_size),
            );
            painter.rect_filled(a_rect, 0.0, fill);
            painter.rect_stroke(a_rect, 0.0, stroke, egui::StrokeKind::Outside);
            painter.rect_stroke(b_rect, 0.0, dim_stroke, egui::StrokeKind::Outside);
            // Small "−" sign in top-right corner
            let cx = rect.right() - 3.0;
            let cy = rect.top() + 3.0;
            let s = 2.0;
            painter.line_segment([egui::pos2(cx - s, cy), egui::pos2(cx + s, cy)], stroke);
        }
        SelectionMode::Intersect => {
            // Two outline squares, only overlap region filled
            let a_size = w * 0.6;
            let a_rect = egui::Rect::from_min_size(rect.min, egui::vec2(a_size, a_size));
            let b_rect = egui::Rect::from_min_size(
                rect.min + egui::vec2(w - a_size, h - a_size),
                egui::vec2(a_size, a_size),
            );
            // Compute overlap region
            let overlap_rect = egui::Rect::from_min_max(
                egui::pos2(a_rect.left().max(b_rect.left()), a_rect.top().max(b_rect.top())),
                egui::pos2(a_rect.right().min(b_rect.right()), a_rect.bottom().min(b_rect.bottom())),
            );
            if overlap_rect.width() > 0.0 && overlap_rect.height() > 0.0 {
                painter.rect_filled(overlap_rect, 0.0, fill);
            }
            painter.rect_stroke(a_rect, 0.0, dim_stroke, egui::StrokeKind::Outside);
            painter.rect_stroke(b_rect, 0.0, dim_stroke, egui::StrokeKind::Outside);
            // Redraw overlap edges with full stroke
            painter.rect_stroke(overlap_rect, 0.0, stroke, egui::StrokeKind::Outside);
        }
    }
}

fn draw_dashed_line_h(
    painter: &egui::Painter,
    from: egui::Pos2,
    to: egui::Pos2,
    sw: f32,
    dash: f32,
    gap: f32,
    color: egui::Color32,
) {
    let total = (to.x - from.x).abs();
    let mut x = 0.0;
    let y = from.y;
    let x0 = from.x.min(to.x);
    while x < total {
        let end = (x + dash).min(total);
        painter.line_segment(
            [egui::pos2(x0 + x, y), egui::pos2(x0 + end, y)],
            egui::Stroke::new(sw, color),
        );
        x += dash + gap;
    }
}

fn draw_dashed_line_v(
    painter: &egui::Painter,
    from: egui::Pos2,
    to: egui::Pos2,
    sw: f32,
    dash: f32,
    gap: f32,
    color: egui::Color32,
) {
    let total = (to.y - from.y).abs();
    let mut y = 0.0;
    let x = from.x;
    let y0 = from.y.min(to.y);
    while y < total {
        let end = (y + dash).min(total);
        painter.line_segment(
            [egui::pos2(x, y0 + y), egui::pos2(x, y0 + end)],
            egui::Stroke::new(sw, color),
        );
        y += dash + gap;
    }
}

// ──────────────────────────────────────────────────────────────────────────────
// Crop tool options bar
// ──────────────────────────────────────────────────────────────────────────────

fn show_crop_options(
    ui: &mut egui::Ui,
    cs: &mut CropState,
    action: &mut Option<ToolOptionsAction>,
) {
    // 1. Ratio dropdown
    egui::ComboBox::from_id_salt("crop_ratio")
        .selected_text(cs.ratio_mode.label())
        .width(120.0)
        .show_ui(ui, |ui| {
            for &mode in CropRatioMode::ALL {
                if ui.selectable_label(cs.ratio_mode == mode, mode.label()).clicked() {
                    cs.ratio_mode = mode;
                    // When switching to a constrained ratio, apply it immediately
                    if let Some((rw, rh)) = cs.effective_ratio() {
                        let (cw, ch) = cs.constrain_to_ratio(cs.w, cs.h, rw, rh);
                        cs.w = cw;
                        cs.h = ch;
                    }
                }
            }
        });

    // 2. Swap button (landscape ↔ portrait)
    if ui.small_button("\u{21c4}").on_hover_text("Swap width and height").clicked() {
        std::mem::swap(&mut cs.w, &mut cs.h);
        // Also swap custom W/H strings
        let tmp = cs.custom_w.clone();
        cs.custom_w = cs.custom_h.clone();
        cs.custom_h = tmp;
    }

    ui.separator();

    // 3. W and H fields
    ui.label("W:");
    let mut w_val = cs.w as i32;
    let w_resp = ui.add(egui::DragValue::new(&mut w_val).range(1..=16384).speed(1));
    if w_resp.changed() {
        cs.w = w_val.max(1) as u32;
        // Apply ratio constraint to height if ratio is active
        if let Some((rw, rh)) = cs.effective_ratio() {
            cs.h = (cs.w as f64 * rh / rw).round().max(1.0) as u32;
        }
    }

    ui.label("H:");
    let mut h_val = cs.h as i32;
    let h_resp = ui.add(egui::DragValue::new(&mut h_val).range(1..=16384).speed(1));
    if h_resp.changed() {
        cs.h = h_val.max(1) as u32;
        // Apply ratio constraint to width if ratio is active
        if let Some((rw, rh)) = cs.effective_ratio() {
            cs.w = (cs.h as f64 * rw / rh).round().max(1.0) as u32;
        }
    }

    ui.separator();

    // 4. Overlay dropdown
    egui::ComboBox::from_id_salt("crop_overlay")
        .selected_text(cs.overlay.label())
        .width(110.0)
        .show_ui(ui, |ui| {
            for &ov in CropOverlay::ALL {
                if ui.selectable_label(cs.overlay == ov, ov.label()).clicked() {
                    cs.overlay = ov;
                }
            }
        });

    ui.separator();

    // 5. Cancel / Confirm buttons
    if ui.small_button("\u{2717}").on_hover_text("Cancel crop (Backspace)").clicked() {
        *action = Some(ToolOptionsAction::CancelCrop);
    }
    if ui.small_button("\u{2713}").on_hover_text("Apply crop (Enter)").clicked() {
        *action = Some(ToolOptionsAction::ConfirmCrop);
    }
}

/// Renders Tolerance slider + Contiguous checkbox + advanced settings gear for fill-type tools.
fn show_fill_settings(ui: &mut egui::Ui, fs: &mut FillSettings) {
    ui.label("Tolerance:");
    let mut tol_i32 = fs.tolerance as i32;
    if ui.add(egui::DragValue::new(&mut tol_i32).range(0..=255).speed(1)).changed() {
        fs.tolerance = tol_i32.clamp(0, 255) as u8;
    }
    ui.separator();
    ui.checkbox(&mut fs.contiguous, "Contiguous");

    // Advanced settings gear popup
    ui.menu_button("\u{2699}", |ui| {
        ui.set_min_width(160.0);
        ui.label(egui::RichText::new("Pixel Connectivity").strong());
        ui.add_enabled_ui(fs.contiguous, |ui| {
            ui.radio_value(&mut fs.connectivity, PixelConnectivity::FourConnected, "4-Connected")
                .on_hover_text("Up/Down/Left/Right only");
            ui.radio_value(&mut fs.connectivity, PixelConnectivity::EightConnected, "8-Connected")
                .on_hover_text("Includes diagonals");
        });
        ui.separator();
        ui.add_enabled_ui(fs.contiguous, |ui| {
            ui.checkbox(&mut fs.stop_at_grid, "Stop at Grid")
                .on_hover_text("Grid lines act as walls for fill/selection");
        });
        ui.separator();
        ui.label(egui::RichText::new("Refer").strong());
        ui.radio_value(&mut fs.refer_visible, false, "Active Layer")
            .on_hover_text("Detect boundaries from active layer only");
        ui.radio_value(&mut fs.refer_visible, true, "Visible Layers")
            .on_hover_text("Detect boundaries from all visible layers");
    }).response.on_hover_text("Advanced fill settings");
}
