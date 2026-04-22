use std::collections::HashMap;
use egui;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum IconId {
    CreateNew,
    OpenFile,
    RecoverFiles,
    ColorModeRgba,
    ColorModeGrayscale,
    ColorModeIndexed,
    BgTransparent,
    BgWhite,
    BgBlack,
    BgCustom,
    HomeTab,
    CloseTab,
}

pub struct IconCache {
    textures: HashMap<IconId, Option<egui::TextureHandle>>,
}

impl IconCache {
    pub fn new() -> Self {
        Self {
            textures: HashMap::new(),
        }
    }

    /// Get or load an icon texture. Returns None if the icon PNG doesn't exist.
    pub fn get(&mut self, ctx: &egui::Context, icon_id: IconId) -> Option<&egui::TextureHandle> {
        self.textures.entry(icon_id).or_insert_with(|| {
            let png_data = match icon_id {
                IconId::CreateNew => option_bytes("create_new"),
                IconId::OpenFile => option_bytes("open_file"),
                IconId::RecoverFiles => option_bytes("recover_files"),
                IconId::ColorModeRgba => option_bytes("color_mode_rgba"),
                IconId::ColorModeGrayscale => option_bytes("color_mode_grayscale"),
                IconId::ColorModeIndexed => option_bytes("color_mode_indexed"),
                IconId::BgTransparent => option_bytes("bg_transparent"),
                IconId::BgWhite => option_bytes("bg_white"),
                IconId::BgBlack => option_bytes("bg_black"),
                IconId::BgCustom => option_bytes("bg_custom"),
                IconId::HomeTab => option_bytes("home_tab"),
                IconId::CloseTab => option_bytes("close_tab"),
            };

            png_data.and_then(|data| {
                decode_png_to_texture(ctx, &format!("icon_{:?}", icon_id), data)
            })
        }).as_ref()
    }
}

fn option_bytes(name: &str) -> Option<&'static [u8]> {
    Some(match name {
        "create_new" => include_bytes!("../../../assets/icons/create_new.png"),
        "open_file" => include_bytes!("../../../assets/icons/open_file.png"),
        "recover_files" => include_bytes!("../../../assets/icons/recover_files.png"),
        "color_mode_rgba" => include_bytes!("../../../assets/icons/color_mode_rgba.png"),
        "color_mode_grayscale" => include_bytes!("../../../assets/icons/color_mode_grayscale.png"),
        "color_mode_indexed" => include_bytes!("../../../assets/icons/color_mode_indexed.png"),
        "bg_transparent" => include_bytes!("../../../assets/icons/bg_transparent.png"),
        "bg_white" => include_bytes!("../../../assets/icons/bg_white.png"),
        "bg_black" => include_bytes!("../../../assets/icons/bg_black.png"),
        "bg_custom" => include_bytes!("../../../assets/icons/bg_custom.png"),
        "home_tab" => include_bytes!("../../../assets/icons/home_tab.png"),
        "close_tab" => include_bytes!("../../../assets/icons/close_tab.png"),
        _ => return None,
    })
}

fn decode_png_to_texture(ctx: &egui::Context, name: &str, data: &[u8]) -> Option<egui::TextureHandle> {
    let image = image::load_from_memory(data).ok()?;
    let rgba = image.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    let pixels = rgba.into_raw();
    let color_image = egui::ColorImage::from_rgba_unmultiplied(size, &pixels);
    Some(ctx.load_texture(name, color_image, egui::TextureOptions::NEAREST))
}

/// Render an icon button with text label beside it. Falls back to text-only button if icon is missing.
pub fn icon_button(
    ui: &mut egui::Ui,
    icon_cache: &mut IconCache,
    ctx: &egui::Context,
    icon_id: IconId,
    label: &str,
    icon_size: f32,
) -> egui::Response {
    let texture_info = icon_cache.get(ctx, icon_id).map(|t| (t.id(), t.size_vec2()));
    if let Some((tex_id, _)) = texture_info {
        let padding = 6.0;
        let text_galley = ui.painter().layout_no_wrap(
            label.to_owned(),
            egui::FontId::default(),
            ui.visuals().text_color(),
        );
        let text_height = text_galley.size().y;
        let row_height = icon_size.max(text_height);
        let desired_size = egui::vec2(
            padding + icon_size + padding + text_galley.size().x + padding,
            row_height + padding * 2.0,
        );
        let (rect, response) = ui.allocate_exact_size(desired_size, egui::Sense::click());

        if ui.is_rect_visible(rect) {
            let visuals = ui.style().interact(&response);
            ui.painter().rect(rect, visuals.corner_radius, visuals.bg_fill, visuals.bg_stroke, egui::StrokeKind::Inside);

            // Icon
            let icon_rect = egui::Rect::from_min_size(
                egui::pos2(rect.min.x + padding, rect.center().y - icon_size / 2.0),
                egui::vec2(icon_size, icon_size),
            );
            let img = egui::Image::new((tex_id, egui::vec2(icon_size, icon_size)));
            img.paint_at(ui, icon_rect);

            // Text
            let text_pos = egui::pos2(
                icon_rect.max.x + padding,
                rect.center().y - text_height / 2.0,
            );
            ui.painter().galley(text_pos, text_galley, visuals.text_color());
        }

        response
    } else {
        ui.button(label)
    }
}

/// Render a selectable value with an icon + text label. Falls back to plain text if icon is missing.
pub fn icon_selectable_value<V: PartialEq + Copy>(
    ui: &mut egui::Ui,
    icon_cache: &mut IconCache,
    ctx: &egui::Context,
    current: &mut V,
    value: V,
    icon_id: IconId,
    label: &str,
    icon_size: f32,
) -> egui::Response {
    let selected = *current == value;

    let texture_info = icon_cache.get(ctx, icon_id).map(|t| (t.id(), t.size_vec2()));
    if let Some((tex_id, _)) = texture_info {
        let padding = 4.0;
        let text_galley = ui.painter().layout_no_wrap(
            label.to_owned(),
            egui::FontId::default(),
            ui.visuals().text_color(),
        );
        let text_height = text_galley.size().y;
        let row_height = icon_size.max(text_height);
        let desired_size = egui::vec2(
            padding + icon_size + padding + text_galley.size().x + padding,
            row_height + padding * 2.0,
        );
        let (rect, response) = ui.allocate_exact_size(desired_size, egui::Sense::click());

        if ui.is_rect_visible(rect) {
            let rounding = ui.visuals().widgets.active.corner_radius;
            if selected {
                ui.painter().rect_filled(rect, rounding, ui.visuals().selection.bg_fill);
            } else if response.hovered() {
                ui.painter().rect_filled(rect, rounding, ui.visuals().widgets.hovered.bg_fill);
            }

            // Icon
            let icon_rect = egui::Rect::from_min_size(
                egui::pos2(rect.min.x + padding, rect.center().y - icon_size / 2.0),
                egui::vec2(icon_size, icon_size),
            );
            let img = egui::Image::new((tex_id, egui::vec2(icon_size, icon_size)));
            img.paint_at(ui, icon_rect);

            // Text
            let text_color = if selected {
                ui.visuals().selection.stroke.color
            } else {
                ui.visuals().text_color()
            };
            let text_pos = egui::pos2(
                icon_rect.max.x + padding,
                rect.center().y - text_height / 2.0,
            );
            ui.painter().galley(text_pos, text_galley, text_color);
        }

        if response.clicked() {
            *current = value;
        }
        response
    } else {
        ui.selectable_value(current, value, label)
    }
}
