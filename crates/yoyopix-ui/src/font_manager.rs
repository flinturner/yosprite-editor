//! Font manager and text rasterization for the Text tool.

use ab_glyph::{Font, FontRef, ScaleFont};
use yoyopix_core::{ColorMode, Image, Rgba};

// Re-export alignment enums from core (canonical definitions live in yoyopix-core::layer).
pub use yoyopix_core::{TextAlignment, VerticalAlign};

/// Where a font came from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FontSource {
    Bundled,
    UserLoaded,
}

/// A single font entry available in the font picker.
#[derive(Clone)]
pub struct FontEntry {
    pub name: String,
    pub data: Vec<u8>,
    pub source: FontSource,
    pub pinned: bool,
}

/// Global text tool settings that persist across text operations.
pub struct TextToolSettings {
    pub font_size: f32,
    pub bold: bool,
    pub italic: bool,
    /// true = solid fill, false = stroke (outline only)
    pub fill_mode: bool,
    pub stroke_width: u32,
    pub alignment: TextAlignment,
    /// Extra spacing between characters (pixels, can be negative).
    pub letter_spacing: i32,
    /// Multiplier for line height (1.0 = default from font metrics).
    pub line_height_multiplier: f32,
    /// Whether to use anti-aliased rendering (false = crisp binary threshold).
    pub anti_aliasing: bool,
    /// Optional text box width for word wrapping (None = no wrapping).
    pub box_width: Option<u32>,
    /// Vertical alignment within the text box (only used when box_width is set).
    pub vertical_align: VerticalAlign,
}

impl Default for TextToolSettings {
    fn default() -> Self {
        Self {
            font_size: 16.0,
            bold: false,
            italic: false,
            fill_mode: true,
            stroke_width: 1,
            alignment: TextAlignment::Left,
            letter_spacing: 0,
            line_height_multiplier: 1.0,
            anti_aliasing: true,
            box_width: None,
            vertical_align: VerticalAlign::Top,
        }
    }
}

/// Manages available fonts, selection, and search state.
pub struct FontManager {
    pub fonts: Vec<FontEntry>,
    pub selected_font_idx: usize,
    pub search_text: String,
    pub pinned_names: Vec<String>,
    /// Cached font preview textures (lazy-loaded, indexed by font index).
    preview_textures: Vec<Option<egui::TextureHandle>>,
}

impl FontManager {
    pub fn new() -> Self {
        let pinned_names = crate::web_storage::load_pinned_font_list();

        let mut mgr = Self {
            fonts: Vec::new(),
            selected_font_idx: 0,
            search_text: String::new(),
            pinned_names,
            preview_textures: Vec::new(),
        };

        // Bundled fonts (public domain / open-license)
        mgr.add_bundled_font(
            "Pixelated Elegance",
            include_bytes!("../../../assets/fonts/PixelatedEleganceRegular-ovyAA.ttf"),
        );
        mgr.add_bundled_font(
            "Fonstars",
            include_bytes!("../../../assets/fonts/Fonstars-4Bo0p.otf"),
        );
        mgr.add_bundled_font(
            "Home Video",
            include_bytes!("../../../assets/fonts/HomeVideo-BLG6G.ttf"),
        );
        mgr.add_bundled_font(
            "Home Video Bold",
            include_bytes!("../../../assets/fonts/HomeVideoBold-R90Dv.ttf"),
        );
        mgr.add_bundled_font(
            "Operation Napalm",
            include_bytes!("../../../assets/fonts/OperationNapalm-nRBWO.ttf"),
        );
        mgr.add_bundled_font(
            "Operation Napalm Italic",
            include_bytes!("../../../assets/fonts/OperationNapalmItalic-1GgAv.ttf"),
        );
        mgr.add_bundled_font(
            "Raster Forge",
            include_bytes!("../../../assets/fonts/RasterForgeRegular-JpBgm.ttf"),
        );
        mgr.add_bundled_font(
            "Type Light Sans",
            include_bytes!("../../../assets/fonts/TypeLightSans-KV84p.otf"),
        );
        mgr.add_bundled_font(
            "Unsightly",
            include_bytes!("../../../assets/fonts/Unsightly-6R4PY.ttf"),
        );
        mgr.add_bundled_font(
            "Y224",
            include_bytes!("../../../assets/fonts/Y224-2vdae.ttf"),
        );

        mgr
    }

    /// Add a bundled font from embedded bytes.
    pub fn add_bundled_font(&mut self, name: &str, data: &[u8]) {
        let pinned = self.pinned_names.contains(&name.to_string());
        self.fonts.push(FontEntry {
            name: name.to_string(),
            data: data.to_vec(),
            source: FontSource::Bundled,
            pinned,
        });
    }

    /// Add a user-loaded font. Returns true if valid, false if invalid font data.
    pub fn add_user_font(&mut self, file_name: &str, data: Vec<u8>) -> bool {
        if FontRef::try_from_slice(&data).is_err() {
            return false;
        }
        let name = file_name
            .trim_end_matches(".ttf")
            .trim_end_matches(".TTF")
            .trim_end_matches(".otf")
            .trim_end_matches(".OTF")
            .to_string();
        let pinned = self.pinned_names.contains(&name);
        self.fonts.push(FontEntry {
            name,
            data,
            source: FontSource::UserLoaded,
            pinned,
        });
        self.selected_font_idx = self.fonts.len() - 1;
        true
    }

    /// Get the currently selected font's data.
    pub fn selected_font_data(&self) -> Option<&[u8]> {
        self.fonts.get(self.selected_font_idx).map(|f| f.data.as_slice())
    }

    /// Get the currently selected font's name.
    pub fn selected_font_name(&self) -> &str {
        self.fonts
            .get(self.selected_font_idx)
            .map(|f| f.name.as_str())
            .unwrap_or("No Font")
    }

    /// Toggle pin state for a font by index. Persists to localStorage.
    pub fn toggle_pin(&mut self, idx: usize) {
        if let Some(font) = self.fonts.get_mut(idx) {
            font.pinned = !font.pinned;
            if font.pinned {
                if !self.pinned_names.contains(&font.name) {
                    self.pinned_names.push(font.name.clone());
                }
            } else {
                self.pinned_names.retain(|n| n != &font.name);
            }
            crate::web_storage::save_pinned_font_list(&self.pinned_names);
        }
    }

    /// Get or create a preview texture for a font (lazy-loaded).
    /// Renders "AaBb 123" at 14px and caches the result.
    pub fn font_preview_texture(&mut self, ctx: &egui::Context, idx: usize) -> Option<egui::TextureId> {
        // Grow cache if needed (fonts may have been added since init)
        while self.preview_textures.len() <= idx {
            self.preview_textures.push(None);
        }

        if self.preview_textures[idx].is_some() {
            return self.preview_textures[idx].as_ref().map(|t| t.id());
        }

        // Rasterize preview text
        let font_data = &self.fonts.get(idx)?.data;
        let preview_text = "AaBb 123";
        let preview_size = 14.0;
        let color = Rgba::new(220, 220, 226, 255); // --mb-text approx
        let img = rasterize_text(
            font_data, preview_text, preview_size, color,
            true, 1, false, false,
            TextAlignment::Left, 0, 1.0, true,
            None, VerticalAlign::Top,
        )?;

        let pw = img.width();
        let ph = img.height();
        if pw == 0 || ph == 0 {
            return None;
        }

        let mut pixels = Vec::with_capacity((pw * ph) as usize);
        for y in 0..ph {
            for x in 0..pw {
                let rgba = img.get_pixel_rgba(x, y);
                pixels.push(egui::Color32::from_rgba_unmultiplied(rgba.r, rgba.g, rgba.b, rgba.a));
            }
        }

        let color_image = egui::ColorImage {
            size: [pw as usize, ph as usize],
            source_size: egui::vec2(pw as f32, ph as f32),
            pixels,
        };

        let texture_options = egui::TextureOptions {
            magnification: egui::TextureFilter::Nearest,
            minification: egui::TextureFilter::Nearest,
            ..Default::default()
        };

        let name = format!("font_preview_{}", idx);
        let tex = ctx.load_texture(name, color_image, texture_options);
        let id = tex.id();
        self.preview_textures[idx] = Some(tex);
        Some(id)
    }
}

// ---------------------------------------------------------------------------
// Text layout computation (shared between rasterization and hit-testing)
// ---------------------------------------------------------------------------

/// Layout information for a single line of text.
pub struct TextLayoutLine {
    /// Byte offset of this line's first character in the original text.
    pub byte_offset: usize,
    /// Number of characters in this line.
    pub char_count: usize,
    /// Rendered width of this line (pixels).
    pub width: f32,
    /// Horizontal offset from alignment (pixels from left edge of image).
    pub x_offset: f32,
    /// Left-edge x position of each character + right edge of the last.
    /// Length = char_count + 1.
    pub char_x_positions: Vec<f32>,
}

/// Complete layout of a block of text.
pub struct TextLayout {
    pub lines: Vec<TextLayoutLine>,
    pub line_height: f32,
    pub ascent: f32,
    pub total_width: f32,
    pub total_height: f32,
    pub padding: f32,
}

/// Compute the text layout without rasterizing.
pub fn compute_text_layout(
    font_data: &[u8],
    text: &str,
    font_size: f32,
    letter_spacing: i32,
    line_height_multiplier: f32,
    alignment: TextAlignment,
    fill_mode: bool,
    stroke_width: u32,
    box_width: Option<u32>,
    vertical_align: VerticalAlign,
) -> Option<TextLayout> {
    if text.is_empty() {
        return None;
    }

    let font = FontRef::try_from_slice(font_data).ok()?;
    let scaled = font.as_scaled(font_size);

    let ascent = scaled.ascent();
    let descent = scaled.descent();
    let line_gap = scaled.line_gap();

    let paragraphs: Vec<&str> = text.split('\n').collect();
    let line_height = ((ascent - descent + line_gap) * line_height_multiplier).max(1.0);

    let padding = if !fill_mode { stroke_width as f32 } else { 0.0 };
    let wrap_width = box_width.map(|w| w as f32);

    // Build layout lines (with optional word wrapping)
    let mut layout_lines = Vec::new();
    let mut byte_offset = 0usize;

    for para in &paragraphs {
        if let Some(max_w) = wrap_width {
            // Word-wrap this paragraph
            let words = split_words_with_offsets(para);
            if words.is_empty() {
                // Empty line
                layout_lines.push(TextLayoutLine {
                    byte_offset,
                    char_count: 0,
                    width: 0.0,
                    x_offset: 0.0,
                    char_x_positions: vec![0.0],
                });
            } else {
                let mut line_start_word = 0;
                let mut line_char_start = 0usize; // char offset within paragraph
                while line_start_word < words.len() {
                    // Accumulate words until we exceed max_w
                    let mut line_end_word = line_start_word;
                    let mut test_text = String::new();
                    loop {
                        let candidate = if test_text.is_empty() {
                            words[line_end_word].0.to_string()
                        } else {
                            format!("{}{}", test_text, words[line_end_word].0)
                        };
                        let w = measure_line_width(&scaled, &candidate, letter_spacing);
                        if w > max_w && line_end_word > line_start_word {
                            // This word pushes over; break before it
                            break;
                        }
                        test_text = candidate;
                        line_end_word += 1;
                        if line_end_word >= words.len() {
                            break;
                        }
                        // If even the first word exceeds, we must include it
                        if w > max_w && line_end_word == line_start_word + 1 {
                            break;
                        }
                    }

                    // Build this wrapped line
                    let line_str = &test_text;
                    let line_char_count = line_str.chars().count();
                    let line_width = measure_line_width(&scaled, line_str, letter_spacing);

                    let mut char_x_positions = Vec::with_capacity(line_char_count + 1);
                    let mut cursor_x: f32 = 0.0;
                    let mut prev_glyph_id = None;
                    for ch in line_str.chars() {
                        char_x_positions.push(cursor_x);
                        let glyph_id = scaled.glyph_id(ch);
                        if let Some(prev) = prev_glyph_id {
                            cursor_x += scaled.kern(prev, glyph_id);
                        }
                        cursor_x += scaled.h_advance(glyph_id);
                        cursor_x += letter_spacing as f32;
                        prev_glyph_id = Some(glyph_id);
                    }
                    char_x_positions.push(cursor_x);

                    // Calculate byte offset for this wrapped line within the full text
                    let line_byte_start = byte_offset + words[line_start_word].1;
                    layout_lines.push(TextLayoutLine {
                        byte_offset: line_byte_start,
                        char_count: line_char_count,
                        width: line_width,
                        x_offset: 0.0,
                        char_x_positions,
                    });

                    let _ = line_char_start; // will be used for cursor mapping
                    line_char_start += line_char_count;
                    line_start_word = line_end_word;
                }
            }
        } else {
            // No wrapping — single line per paragraph
            let line_width = measure_line_width(&scaled, para, letter_spacing);

            let mut char_x_positions = Vec::new();
            let mut cursor_x: f32 = 0.0;
            let mut prev_glyph_id = None;
            let char_count = para.chars().count();

            for ch in para.chars() {
                char_x_positions.push(cursor_x);
                let glyph_id = scaled.glyph_id(ch);
                if let Some(prev) = prev_glyph_id {
                    cursor_x += scaled.kern(prev, glyph_id);
                }
                cursor_x += scaled.h_advance(glyph_id);
                cursor_x += letter_spacing as f32;
                prev_glyph_id = Some(glyph_id);
            }
            char_x_positions.push(cursor_x);

            layout_lines.push(TextLayoutLine {
                byte_offset,
                char_count,
                width: line_width,
                x_offset: 0.0,
                char_x_positions,
            });
        }

        // Advance byte_offset past this paragraph + the newline separator
        byte_offset += para.len();
        if byte_offset < text.len() {
            byte_offset += 1; // skip the '\n'
        }
    }

    let total_text_height = line_height * layout_lines.len() as f32;

    // Compute max width (either from content or from box_width)
    let content_max_width = layout_lines.iter().map(|l| l.width).fold(0.0f32, f32::max);
    let max_width = wrap_width.unwrap_or(content_max_width);

    // Apply alignment offsets
    for line in &mut layout_lines {
        line.x_offset = padding + match alignment {
            TextAlignment::Left => 0.0,
            TextAlignment::Center => (max_width - line.width) / 2.0,
            TextAlignment::Right => max_width - line.width,
        };
    }

    // Vertical alignment offset (only meaningful with box_width)
    let v_offset = if box_width.is_some() {
        let _box_h = total_text_height; // for now, box height = content height
        match vertical_align {
            VerticalAlign::Top => 0.0,
            VerticalAlign::Middle => 0.0, // no extra height to center in yet
            VerticalAlign::Bottom => 0.0,
        }
    } else {
        0.0
    };
    let _ = v_offset; // will be used when box_height is added

    Some(TextLayout {
        lines: layout_lines,
        line_height,
        ascent,
        total_width: (max_width + padding * 2.0).ceil().max(1.0),
        total_height: (total_text_height + padding * 2.0).ceil().max(1.0),
        padding,
    })
}

/// Split a string into words with their byte offsets.
/// Whitespace is attached to the preceding word (so wrapping preserves spacing).
fn split_words_with_offsets(text: &str) -> Vec<(&str, usize)> {
    let mut words = Vec::new();
    let mut start = 0;
    let mut in_word = false;

    for (i, ch) in text.char_indices() {
        if ch.is_whitespace() {
            if !in_word {
                // Leading whitespace or consecutive whitespace
                continue;
            }
            // Include this whitespace in the current word
        } else {
            if in_word {
                // Check if we just finished whitespace after a word
                // Start a new word at the current char
            } else {
                if start < i && !words.is_empty() {
                    // Trailing whitespace from previous word was consumed
                }
                start = i;
                in_word = true;
            }
        }
    }

    // Simpler approach: split on word boundaries
    words.clear();
    let _bytes = text.as_bytes();
    let mut word_start = 0;
    let mut i = 0;
    while i < text.len() {
        let ch = text[i..].chars().next().unwrap();
        let ch_len = ch.len_utf8();
        if ch.is_whitespace() {
            // If we have accumulated non-whitespace chars, emit the word
            // and include this whitespace in it
            if word_start < i {
                // Find the end of this whitespace run
                let mut ws_end = i + ch_len;
                while ws_end < text.len() {
                    let next = text[ws_end..].chars().next().unwrap();
                    if next.is_whitespace() {
                        ws_end += next.len_utf8();
                    } else {
                        break;
                    }
                }
                words.push((&text[word_start..ws_end], word_start));
                word_start = ws_end;
                i = ws_end;
                continue;
            } else {
                // Leading whitespace — include it in the next word
                i += ch_len;
                continue;
            }
        }
        i += ch_len;
    }
    // Remaining text
    if word_start < text.len() {
        words.push((&text[word_start..], word_start));
    }

    words
}

/// Hit-test a click position against a text layout.
/// `click_x` and `click_y` are relative to the text image origin (top-left).
/// Returns the byte offset for cursor placement.
pub fn hit_test_text(layout: &TextLayout, text: &str, click_x: f32, click_y: f32) -> usize {
    if layout.lines.is_empty() {
        return 0;
    }

    // Determine which line was clicked
    let line_idx = ((click_y - layout.padding) / layout.line_height)
        .floor()
        .max(0.0) as usize;
    let line_idx = line_idx.min(layout.lines.len() - 1);
    let line = &layout.lines[line_idx];

    if line.char_count == 0 {
        return line.byte_offset;
    }

    // Find which character boundary the click is nearest to
    let local_x = click_x - line.x_offset;

    // Walk character positions to find the nearest boundary
    let mut best_char_idx = 0;
    let mut best_dist = f32::MAX;
    for i in 0..=line.char_count {
        let pos = line.char_x_positions[i];
        let dist = (local_x - pos).abs();
        if dist < best_dist {
            best_dist = dist;
            best_char_idx = i;
        }
    }

    // Convert char index within this line to byte offset in full text
    let line_text = &text[line.byte_offset..];
    let mut byte_pos = line.byte_offset;
    for (i, (bi, _)) in line_text.char_indices().enumerate() {
        if i == best_char_idx {
            byte_pos = line.byte_offset + bi;
            break;
        }
        // If we've gone past char_count, the cursor is at the end of the line
        if i >= line.char_count {
            break;
        }
    }
    // If best_char_idx == char_count, cursor is at end of line
    if best_char_idx >= line.char_count {
        byte_pos = line.byte_offset + line_text.chars().take(line.char_count).map(|c| c.len_utf8()).sum::<usize>();
    }

    byte_pos
}

/// Get the cursor render position for a given byte offset.
/// Returns (x, y_top, y_bottom) relative to the text image origin.
pub fn cursor_position_in_layout(layout: &TextLayout, text: &str, cursor_pos: usize) -> (f32, f32, f32) {
    // Find which line contains this cursor position
    let mut line_idx = 0;
    for (i, _line) in layout.lines.iter().enumerate() {
        let line_end = if i + 1 < layout.lines.len() {
            layout.lines[i + 1].byte_offset
        } else {
            text.len()
        };
        if cursor_pos <= line_end {
            line_idx = i;
            break;
        }
        // If we're past all lines, stay on last line
        line_idx = i;
    }

    let line = &layout.lines[line_idx];

    // Find which character index within this line corresponds to cursor_pos
    let offset_in_line = cursor_pos.saturating_sub(line.byte_offset);
    let line_text = &text[line.byte_offset..];
    let mut char_idx = 0;
    for (i, (bi, _)) in line_text.char_indices().enumerate() {
        if bi >= offset_in_line {
            char_idx = i;
            break;
        }
        char_idx = i + 1;
        if i >= line.char_count {
            break;
        }
    }
    char_idx = char_idx.min(line.char_count);

    let x = line.x_offset + line.char_x_positions[char_idx];
    let y_top = layout.padding + line_idx as f32 * layout.line_height;
    let y_bottom = y_top + layout.line_height;

    (x, y_top, y_bottom)
}

/// Rasterize a text string to an RGBA Image.
///
/// If `fill_mode` is true, glyphs are filled solid.
/// If `fill_mode` is false, only the outline is drawn (stroke mode) with the given width.
pub fn rasterize_text(
    font_data: &[u8],
    text: &str,
    font_size: f32,
    color: Rgba,
    fill_mode: bool,
    stroke_width: u32,
    bold: bool,
    italic: bool,
    alignment: TextAlignment,
    letter_spacing: i32,
    line_height_multiplier: f32,
    anti_aliasing: bool,
    box_width: Option<u32>,
    vertical_align: VerticalAlign,
) -> Option<Image> {
    if text.is_empty() {
        return None;
    }

    let layout = compute_text_layout(
        font_data, text, font_size, letter_spacing,
        line_height_multiplier, alignment, fill_mode, stroke_width,
        box_width, vertical_align,
    )?;

    let font = FontRef::try_from_slice(font_data).ok()?;

    let img_w = layout.total_width as u32;
    let img_h = layout.total_height as u32;
    let mut img = Image::new(img_w, img_h, ColorMode::Rgba);

    // Rasterize each line using layout positions
    for (line_idx, ll) in layout.lines.iter().enumerate() {
        // Extract the text for this layout line from byte offsets
        let line_end = ll.byte_offset + text[ll.byte_offset..].chars().take(ll.char_count).map(|c| c.len_utf8()).sum::<usize>();
        let line_str = &text[ll.byte_offset..line_end];
        let start_x = ll.x_offset;
        let baseline_y = layout.padding + layout.ascent + line_idx as f32 * layout.line_height;
        rasterize_line(
            &font,
            font_size,
            line_str,
            start_x,
            baseline_y,
            color,
            &mut img,
            italic,
            letter_spacing,
            anti_aliasing,
        );
    }

    // Bold simulation: shift+OR by 1px right
    if bold {
        apply_bold(&mut img);
    }

    // Stroke mode: extract outline only
    if !fill_mode {
        apply_stroke_mode(&mut img, color, stroke_width);
    }

    Some(img)
}

fn measure_line_width(scaled: &ab_glyph::PxScaleFont<&FontRef>, line: &str, letter_spacing: i32) -> f32 {
    let mut width: f32 = 0.0;
    let mut char_count = 0u32;
    let mut prev_glyph_id = None;
    for ch in line.chars() {
        let glyph_id = scaled.glyph_id(ch);
        if let Some(prev) = prev_glyph_id {
            width += scaled.kern(prev, glyph_id);
        }
        width += scaled.h_advance(glyph_id);
        prev_glyph_id = Some(glyph_id);
        char_count += 1;
    }
    // Letter spacing applies between characters (n-1 gaps for n chars)
    if char_count > 1 {
        width += letter_spacing as f32 * (char_count - 1) as f32;
    }
    width
}

fn rasterize_line(
    font: &FontRef,
    font_size: f32,
    line: &str,
    start_x: f32,
    baseline_y: f32,
    color: Rgba,
    img: &mut Image,
    italic: bool,
    letter_spacing: i32,
    anti_aliasing: bool,
) {
    let scaled = font.as_scaled(font_size);
    let img_w = img.width();
    let img_h = img.height();
    let mut cursor_x = start_x;
    let mut prev_glyph_id = None;

    // Italic shear factor: ~12 degrees
    let shear = if italic { 0.21 } else { 0.0 };

    for ch in line.chars() {
        let glyph_id = scaled.glyph_id(ch);
        if let Some(prev) = prev_glyph_id {
            cursor_x += scaled.kern(prev, glyph_id);
        }

        let glyph = glyph_id.with_scale_and_position(
            font_size,
            ab_glyph::point(cursor_x, baseline_y),
        );

        if let Some(outlined) = font.outline_glyph(glyph) {
            let bounds = outlined.px_bounds();
            outlined.draw(|px, py, coverage| {
                if anti_aliasing {
                    if coverage < 0.05 {
                        return;
                    }
                } else {
                    // Crisp mode: binary threshold
                    if coverage < 0.5 {
                        return;
                    }
                }
                let base_x = bounds.min.x as i32 + px as i32;
                let base_y = bounds.min.y as i32 + py as i32;

                // Apply italic shear: shift x based on distance from baseline
                let y_offset = base_y as f32 - baseline_y;
                let shear_offset = (-y_offset * shear).round() as i32;
                let x = (base_x + shear_offset) as u32;
                let y = base_y as u32;

                if x < img_w && y < img_h {
                    let alpha = if anti_aliasing {
                        (coverage * color.a as f32).round() as u8
                    } else {
                        color.a
                    };
                    let existing = img.get_pixel_rgba(x, y);
                    // Keep the higher alpha (simple max compositing for overlapping glyphs)
                    if alpha > existing.a {
                        img.set_pixel_rgba(x, y, Rgba::new(color.r, color.g, color.b, alpha));
                    }
                }
            });
        }

        cursor_x += scaled.h_advance(glyph_id);
        cursor_x += letter_spacing as f32;
        prev_glyph_id = Some(glyph_id);
    }
}

/// Bold simulation: OR the alpha shifted 1px to the right.
fn apply_bold(img: &mut Image) {
    let w = img.width();
    let h = img.height();
    // Work right-to-left to avoid double-thickening
    for y in 0..h {
        for x in (1..w).rev() {
            let left = img.get_pixel_rgba(x - 1, y);
            if left.a > 0 {
                let cur = img.get_pixel_rgba(x, y);
                if left.a > cur.a {
                    img.set_pixel_rgba(x, y, left);
                }
            }
        }
    }
}

/// Convert filled text to outline-only (stroke mode).
/// Keeps only pixels that are near the edge of the filled region.
fn apply_stroke_mode(img: &mut Image, color: Rgba, stroke_width: u32) {
    let w = img.width();
    let h = img.height();
    let sw = stroke_width.max(1) as i32;

    // Build alpha mask of the filled text
    let mut alpha_mask = vec![0u8; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            alpha_mask[(y * w + x) as usize] = img.get_pixel_rgba(x, y).a;
        }
    }

    // For each pixel, determine if it's an edge pixel:
    // An edge pixel is one that is non-transparent AND has at least one transparent
    // neighbor within stroke_width distance. Also include transparent pixels that
    // are within stroke_width of a non-transparent pixel (to create the outline).
    let mut result_alpha = vec![0u8; (w * h) as usize];

    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let idx = (y as u32 * w + x as u32) as usize;
            let current_a = alpha_mask[idx];

            if current_a > 0 {
                // Check if this filled pixel is near an edge
                let mut near_transparent = false;
                'outer: for dy in -sw..=sw {
                    for dx in -sw..=sw {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        let nx = x + dx;
                        let ny = y + dy;
                        if nx < 0 || ny < 0 || nx as u32 >= w || ny as u32 >= h {
                            near_transparent = true;
                            break 'outer;
                        }
                        if alpha_mask[(ny as u32 * w + nx as u32) as usize] == 0 {
                            near_transparent = true;
                            break 'outer;
                        }
                    }
                }
                if near_transparent {
                    result_alpha[idx] = current_a;
                }
                // else: interior pixel, will be cleared to transparent
            } else {
                // Transparent pixel: check if near a filled pixel (for outer stroke)
                let mut max_a: u8 = 0;
                for dy in -sw..=sw {
                    for dx in -sw..=sw {
                        if dx * dx + dy * dy > sw * sw {
                            continue;
                        }
                        let nx = x + dx;
                        let ny = y + dy;
                        if nx >= 0 && ny >= 0 && (nx as u32) < w && (ny as u32) < h {
                            let a = alpha_mask[(ny as u32 * w + nx as u32) as usize];
                            max_a = max_a.max(a);
                        }
                    }
                }
                if max_a > 0 {
                    result_alpha[idx] = max_a;
                }
            }
        }
    }

    // Write result back to image
    for y in 0..h {
        for x in 0..w {
            let a = result_alpha[(y * w + x) as usize];
            if a > 0 {
                img.set_pixel_rgba(x, y, Rgba::new(color.r, color.g, color.b, a));
            } else {
                img.set_pixel_rgba(x, y, Rgba::TRANSPARENT);
            }
        }
    }
}
