use yoyopix_core::{Image, Point, Rgba};

/// Applies color to pixels on the target image.
pub trait Ink: Send {
    fn apply(&self, point: Point, color: Rgba, target: &mut Image) -> Option<(u32, u32, Rgba, Rgba)>;

    /// When true, ToolLoop will ensure each pixel is painted at most once per stroke.
    /// This prevents alpha accumulation when compositing semi-transparent colors.
    fn once_per_stroke(&self) -> bool { false }
}

/// Standard paint ink: alpha-composites source onto destination.
/// Combined with ToolLoop's per-stroke uniqueness, each pixel is composited
/// at most once per stroke — preventing alpha accumulation within a stroke
/// while allowing layering between strokes.
pub struct PaintInk;

impl Ink for PaintInk {
    fn apply(&self, point: Point, color: Rgba, target: &mut Image) -> Option<(u32, u32, Rgba, Rgba)> {
        let x = point.x;
        let y = point.y;

        if x < 0 || y < 0 || x >= target.width() as i32 || y >= target.height() as i32 {
            return None;
        }

        let (ux, uy) = (x as u32, y as u32);
        let old = target.get_pixel_rgba(ux, uy);

        let sa = color.a as u32;

        // Alpha 0: erase (set to transparent)
        if sa == 0 {
            if old == Rgba::TRANSPARENT {
                return None;
            }
            target.set_pixel_rgba(ux, uy, Rgba::TRANSPARENT);
            return Some((ux, uy, old, Rgba::TRANSPARENT));
        }

        // Alpha 255: direct replacement (fast path)
        if sa == 255 {
            if old == color {
                return None;
            }
            target.set_pixel_rgba(ux, uy, color);
            return Some((ux, uy, old, color));
        }

        // Semi-transparent: Porter-Duff alpha compositing
        let da = old.a as u32;
        let inv_sa = 255 - sa;
        let out_a = sa + da * inv_sa / 255;

        if out_a == 0 {
            return None;
        }

        let sr = color.r as u32;
        let sg = color.g as u32;
        let sb = color.b as u32;
        let dr = old.r as u32;
        let dg = old.g as u32;
        let db = old.b as u32;

        let out_r = ((sr * sa + dr * da * inv_sa / 255) / out_a).min(255) as u8;
        let out_g = ((sg * sa + dg * da * inv_sa / 255) / out_a).min(255) as u8;
        let out_b = ((sb * sa + db * da * inv_sa / 255) / out_a).min(255) as u8;
        let out_a = out_a.min(255) as u8;

        let new_color = Rgba::new(out_r, out_g, out_b, out_a);
        if new_color == old {
            return None;
        }

        target.set_pixel_rgba(ux, uy, new_color);
        Some((ux, uy, old, new_color))
    }

    fn once_per_stroke(&self) -> bool { true }
}

/// Eraser ink: sets pixels to transparent.
pub struct EraseInk;

impl Ink for EraseInk {
    fn apply(&self, point: Point, _color: Rgba, target: &mut Image) -> Option<(u32, u32, Rgba, Rgba)> {
        let x = point.x;
        let y = point.y;

        if x < 0 || y < 0 || x >= target.width() as i32 || y >= target.height() as i32 {
            return None;
        }

        let (ux, uy) = (x as u32, y as u32);
        let old = target.get_pixel_rgba(ux, uy);

        if old == Rgba::TRANSPARENT {
            return None;
        }

        target.set_pixel_rgba(ux, uy, Rgba::TRANSPARENT);
        Some((ux, uy, old, Rgba::TRANSPARENT))
    }
}

/// Alpha blend ink: blends source color onto destination using alpha compositing.
/// This produces smooth, semi-transparent strokes.
pub struct AlphaBlendInk;

impl Ink for AlphaBlendInk {
    fn apply(&self, point: Point, color: Rgba, target: &mut Image) -> Option<(u32, u32, Rgba, Rgba)> {
        let x = point.x;
        let y = point.y;

        if x < 0 || y < 0 || x >= target.width() as i32 || y >= target.height() as i32 {
            return None;
        }

        let (ux, uy) = (x as u32, y as u32);
        let old = target.get_pixel_rgba(ux, uy);

        // Alpha compositing (Porter-Duff over)
        let sa = color.a as u32;
        let da = old.a as u32;

        if sa == 0 {
            return None;
        }

        let inv_sa = 255 - sa;
        let out_a = sa + da * inv_sa / 255;

        if out_a == 0 {
            return None;
        }

        let sr = color.r as u32;
        let sg = color.g as u32;
        let sb = color.b as u32;
        let dr = old.r as u32;
        let dg = old.g as u32;
        let db = old.b as u32;

        let out_r = ((sr * sa + dr * da * inv_sa / 255) / out_a).min(255) as u8;
        let out_g = ((sg * sa + dg * da * inv_sa / 255) / out_a).min(255) as u8;
        let out_b = ((sb * sa + db * da * inv_sa / 255) / out_a).min(255) as u8;
        let out_a = out_a.min(255) as u8;

        let new_color = Rgba::new(out_r, out_g, out_b, out_a);
        if new_color == old {
            return None;
        }

        target.set_pixel_rgba(ux, uy, new_color);
        Some((ux, uy, old, new_color))
    }
}

/// Replace ink: only affects non-transparent pixels.
/// Useful for recoloring existing artwork without changing the shape.
pub struct ReplaceInk;

impl Ink for ReplaceInk {
    fn apply(&self, point: Point, color: Rgba, target: &mut Image) -> Option<(u32, u32, Rgba, Rgba)> {
        let x = point.x;
        let y = point.y;

        if x < 0 || y < 0 || x >= target.width() as i32 || y >= target.height() as i32 {
            return None;
        }

        let (ux, uy) = (x as u32, y as u32);
        let old = target.get_pixel_rgba(ux, uy);

        // Only replace if destination is non-transparent
        if old.a == 0 {
            return None;
        }

        // Keep the destination alpha, use source RGB
        let new_color = Rgba::new(color.r, color.g, color.b, old.a);

        if new_color == old {
            return None;
        }

        target.set_pixel_rgba(ux, uy, new_color);
        Some((ux, uy, old, new_color))
    }
}

/// Lock alpha ink: paints only on non-transparent pixels, preserving the alpha mask.
/// Similar to "Lock Transparent Pixels" feature in other editors.
pub struct LockAlphaInk;

impl Ink for LockAlphaInk {
    fn apply(&self, point: Point, color: Rgba, target: &mut Image) -> Option<(u32, u32, Rgba, Rgba)> {
        let x = point.x;
        let y = point.y;

        if x < 0 || y < 0 || x >= target.width() as i32 || y >= target.height() as i32 {
            return None;
        }

        let (ux, uy) = (x as u32, y as u32);
        let old = target.get_pixel_rgba(ux, uy);

        // Only paint where there's existing content
        if old.a == 0 {
            return None;
        }

        // Blend the source color with existing pixel, keeping original alpha
        let sa = color.a as u32;
        let blend_factor = sa; // Use source alpha as blend factor

        let sr = color.r as u32;
        let sg = color.g as u32;
        let sb = color.b as u32;
        let dr = old.r as u32;
        let dg = old.g as u32;
        let db = old.b as u32;

        let inv = 255 - blend_factor;
        let out_r = ((sr * blend_factor + dr * inv) / 255).min(255) as u8;
        let out_g = ((sg * blend_factor + dg * inv) / 255).min(255) as u8;
        let out_b = ((sb * blend_factor + db * inv) / 255).min(255) as u8;

        let new_color = Rgba::new(out_r, out_g, out_b, old.a);

        if new_color == old {
            return None;
        }

        target.set_pixel_rgba(ux, uy, new_color);
        Some((ux, uy, old, new_color))
    }
}

/// Shading ink with adjustable intensity.
/// Positive values lighten, negative values darken.
pub struct ShadingInk {
    /// -255 to +255, where negative = darken, positive = lighten
    pub intensity: i32,
}

impl ShadingInk {
    pub fn darken(amount: u8) -> Self {
        Self { intensity: -(amount as i32) }
    }

    pub fn lighten(amount: u8) -> Self {
        Self { intensity: amount as i32 }
    }
}

impl Ink for ShadingInk {
    fn apply(&self, point: Point, _color: Rgba, target: &mut Image) -> Option<(u32, u32, Rgba, Rgba)> {
        let x = point.x;
        let y = point.y;

        if x < 0 || y < 0 || x >= target.width() as i32 || y >= target.height() as i32 {
            return None;
        }

        let (ux, uy) = (x as u32, y as u32);
        let old = target.get_pixel_rgba(ux, uy);

        // Don't shade transparent pixels
        if old.a == 0 {
            return None;
        }

        // Shift RGB by intensity while clamping
        let new_r = (old.r as i32 + self.intensity).clamp(0, 255) as u8;
        let new_g = (old.g as i32 + self.intensity).clamp(0, 255) as u8;
        let new_b = (old.b as i32 + self.intensity).clamp(0, 255) as u8;

        let new_color = Rgba::new(new_r, new_g, new_b, old.a);

        if new_color == old {
            return None;
        }

        target.set_pixel_rgba(ux, uy, new_color);
        Some((ux, uy, old, new_color))
    }
}

/// Shade ramp ink: steps through a user-defined color sequence.
/// Left-click steps forward, right-click steps backward.
pub struct ShadeRampInk {
    ramp: Vec<Rgba>,
    /// +1 = forward (left-click), -1 = backward (right-click)
    direction: i32,
}

impl ShadeRampInk {
    pub fn forward(ramp: Vec<Rgba>) -> Self {
        Self { ramp, direction: 1 }
    }

    pub fn backward(ramp: Vec<Rgba>) -> Self {
        Self { ramp, direction: -1 }
    }
}

impl Ink for ShadeRampInk {
    fn apply(&self, point: Point, color: Rgba, target: &mut Image) -> Option<(u32, u32, Rgba, Rgba)> {
        // Empty ramp: fall back to normal painting with fg color
        if self.ramp.is_empty() {
            return PaintInk.apply(point, color, target);
        }

        let x = point.x;
        let y = point.y;

        if x < 0 || y < 0 || x >= target.width() as i32 || y >= target.height() as i32 {
            return None;
        }

        let (ux, uy) = (x as u32, y as u32);
        let old = target.get_pixel_rgba(ux, uy);

        // Don't shade transparent pixels
        if old.a == 0 {
            return None;
        }

        let new_color = if let Some(idx) = self.ramp.iter().position(|c| *c == old) {
            // Color found in ramp — step by direction, clamped to bounds
            let new_idx = (idx as i32 + self.direction).clamp(0, self.ramp.len() as i32 - 1) as usize;
            self.ramp[new_idx]
        } else {
            // Not in ramp but pixel is visible — entry point
            if self.direction > 0 {
                self.ramp[0]
            } else {
                self.ramp[self.ramp.len() - 1]
            }
        };

        if new_color == old {
            return None;
        }

        target.set_pixel_rgba(ux, uy, new_color);
        Some((ux, uy, old, new_color))
    }

    fn once_per_stroke(&self) -> bool { true }
}

/// Tint ink: shifts existing pixel colors toward the source color.
/// Preserves luminosity while adjusting hue/saturation.
pub struct TintInk {
    /// 0.0 to 1.0, how much to tint toward source
    pub strength: f32,
}

impl TintInk {
    pub fn new(strength: f32) -> Self {
        Self { strength: strength.clamp(0.0, 1.0) }
    }
}

impl Ink for TintInk {
    fn apply(&self, point: Point, color: Rgba, target: &mut Image) -> Option<(u32, u32, Rgba, Rgba)> {
        let x = point.x;
        let y = point.y;

        if x < 0 || y < 0 || x >= target.width() as i32 || y >= target.height() as i32 {
            return None;
        }

        let (ux, uy) = (x as u32, y as u32);
        let old = target.get_pixel_rgba(ux, uy);

        // Don't tint transparent pixels
        if old.a == 0 {
            return None;
        }

        // Calculate luminosity of original pixel
        let lum = (old.r as f32 * 0.299 + old.g as f32 * 0.587 + old.b as f32 * 0.114) / 255.0;

        // Blend toward source color
        let s = self.strength;
        let inv_s = 1.0 - s;

        // Mix RGB channels
        let mixed_r = old.r as f32 * inv_s + color.r as f32 * s;
        let mixed_g = old.g as f32 * inv_s + color.g as f32 * s;
        let mixed_b = old.b as f32 * inv_s + color.b as f32 * s;

        // Calculate luminosity of mixed color
        let mixed_lum = (mixed_r * 0.299 + mixed_g * 0.587 + mixed_b * 0.114) / 255.0;

        // Adjust to preserve original luminosity
        let lum_adjust = if mixed_lum > 0.001 { lum / mixed_lum } else { 1.0 };

        let new_r = (mixed_r * lum_adjust).clamp(0.0, 255.0) as u8;
        let new_g = (mixed_g * lum_adjust).clamp(0.0, 255.0) as u8;
        let new_b = (mixed_b * lum_adjust).clamp(0.0, 255.0) as u8;

        let new_color = Rgba::new(new_r, new_g, new_b, old.a);

        if new_color == old {
            return None;
        }

        target.set_pixel_rgba(ux, uy, new_color);
        Some((ux, uy, old, new_color))
    }
}

/// Blur ink: 3x3 box blur that reads from a pre-stroke snapshot.
/// Averages each pixel with its 8 neighbors, lerped by strength.
pub struct BlurInk {
    /// RGBA pixel data snapshot taken before the stroke began
    snapshot: Vec<u8>,
    width: u32,
    height: u32,
    /// 0.0–1.0 lerp between original and blurred color
    strength: f32,
}

impl BlurInk {
    pub fn new(source: &Image, strength: f32) -> Self {
        let w = source.width();
        let h = source.height();
        let mut snapshot = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let c = source.get_pixel_rgba(x, y);
                snapshot.push(c.r);
                snapshot.push(c.g);
                snapshot.push(c.b);
                snapshot.push(c.a);
            }
        }
        Self { snapshot, width: w, height: h, strength: strength.clamp(0.0, 1.0) }
    }

    fn snapshot_pixel(&self, x: i32, y: i32) -> Option<Rgba> {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return None;
        }
        let off = ((y as u32) * self.width + (x as u32)) as usize * 4;
        Some(Rgba::new(
            self.snapshot[off],
            self.snapshot[off + 1],
            self.snapshot[off + 2],
            self.snapshot[off + 3],
        ))
    }
}

impl Ink for BlurInk {
    fn apply(&self, point: Point, _color: Rgba, target: &mut Image) -> Option<(u32, u32, Rgba, Rgba)> {
        let x = point.x;
        let y = point.y;

        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return None;
        }

        let (ux, uy) = (x as u32, y as u32);
        let old = target.get_pixel_rgba(ux, uy);

        // 3x3 box blur: average pixel with its 8 neighbors from the snapshot
        let mut sum_r: u32 = 0;
        let mut sum_g: u32 = 0;
        let mut sum_b: u32 = 0;
        let mut sum_a: u32 = 0;
        let mut count: u32 = 0;

        for dy in -1..=1i32 {
            for dx in -1..=1i32 {
                if let Some(c) = self.snapshot_pixel(x + dx, y + dy) {
                    sum_r += c.r as u32;
                    sum_g += c.g as u32;
                    sum_b += c.b as u32;
                    sum_a += c.a as u32;
                    count += 1;
                }
            }
        }

        if count == 0 {
            return None;
        }

        let avg_r = (sum_r / count) as u8;
        let avg_g = (sum_g / count) as u8;
        let avg_b = (sum_b / count) as u8;
        let avg_a = (sum_a / count) as u8;

        // Lerp between original and averaged color by strength
        let s = self.strength;
        let inv = 1.0 - s;
        let new_r = (old.r as f32 * inv + avg_r as f32 * s).round() as u8;
        let new_g = (old.g as f32 * inv + avg_g as f32 * s).round() as u8;
        let new_b = (old.b as f32 * inv + avg_b as f32 * s).round() as u8;
        let new_a = (old.a as f32 * inv + avg_a as f32 * s).round() as u8;

        let new_color = Rgba::new(new_r, new_g, new_b, new_a);
        if new_color == old {
            return None;
        }

        target.set_pixel_rgba(ux, uy, new_color);
        Some((ux, uy, old, new_color))
    }
}

/// Jumble ink: randomly displaces pixels within the brush area.
/// Reads from a pre-stroke snapshot so only existing pixels are relocated —
/// no new colors are created, making it inherently palette-safe.
pub struct JumbleInk {
    /// RGBA pixel data snapshot taken before the stroke began
    snapshot: Vec<u8>,
    width: u32,
    height: u32,
    /// Max displacement radius in pixels (1–8)
    intensity: u32,
}

impl JumbleInk {
    pub fn new(source: &Image, intensity: u32) -> Self {
        let w = source.width();
        let h = source.height();
        let mut snapshot = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let c = source.get_pixel_rgba(x, y);
                snapshot.push(c.r);
                snapshot.push(c.g);
                snapshot.push(c.b);
                snapshot.push(c.a);
            }
        }
        Self { snapshot, width: w, height: h, intensity: intensity.clamp(1, 8) }
    }

    fn snapshot_pixel(&self, x: i32, y: i32) -> Option<Rgba> {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return None;
        }
        let off = ((y as u32) * self.width + (x as u32)) as usize * 4;
        Some(Rgba::new(
            self.snapshot[off],
            self.snapshot[off + 1],
            self.snapshot[off + 2],
            self.snapshot[off + 3],
        ))
    }
}

impl Ink for JumbleInk {
    fn apply(&self, point: Point, _color: Rgba, target: &mut Image) -> Option<(u32, u32, Rgba, Rgba)> {
        use crate::point_shape::random_u32;

        let x = point.x;
        let y = point.y;

        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return None;
        }

        let (ux, uy) = (x as u32, y as u32);
        let old = target.get_pixel_rgba(ux, uy);

        // Random displacement within [-intensity, +intensity]
        let range = self.intensity * 2 + 1;
        let dx = (random_u32() % range) as i32 - self.intensity as i32;
        let dy = (random_u32() % range) as i32 - self.intensity as i32;

        let src_x = x + dx;
        let src_y = y + dy;

        let new_color = match self.snapshot_pixel(src_x, src_y) {
            Some(c) => c,
            None => return None, // Source out of bounds, skip
        };

        if new_color == old {
            return None;
        }

        target.set_pixel_rgba(ux, uy, new_color);
        Some((ux, uy, old, new_color))
    }
}

/// Clone stamp ink: samples pixels from a pre-stroke snapshot at an offset.
/// Used by the Clone Stamp tool — Alt+Click sets the source point, then painting
/// copies pixels from (paint_pos + offset) in the snapshot.
///
/// The offset is computed lazily: if `clone_source` is provided but no fixed offset,
/// the first `apply()` call computes offset = clone_source - first_paint_point.
pub struct CloneStampInk {
    /// RGBA pixel data snapshot taken before the stroke began
    snapshot: Vec<u8>,
    width: u32,
    height: u32,
    /// Clone source position in canvas coordinates
    source_x: i32,
    source_y: i32,
    /// Computed offset (set on first apply, or pre-set for aligned mode)
    offset: std::cell::Cell<Option<(i32, i32)>>,
}

impl CloneStampInk {
    /// Create with a pre-computed offset (aligned mode, continuing strokes).
    pub fn new_with_offset(source: &Image, offset_x: i32, offset_y: i32) -> Self {
        let (snapshot, w, h) = Self::snapshot_image(source);
        Self { snapshot, width: w, height: h, source_x: 0, source_y: 0, offset: std::cell::Cell::new(Some((offset_x, offset_y))) }
    }

    /// Create with lazy offset computation (first stroke, or non-aligned mode).
    /// Offset will be computed as (source - first_paint_point) on the first apply.
    pub fn new_lazy(source: &Image, source_x: i32, source_y: i32) -> Self {
        let (snapshot, w, h) = Self::snapshot_image(source);
        Self { snapshot, width: w, height: h, source_x, source_y, offset: std::cell::Cell::new(None) }
    }

    fn snapshot_image(source: &Image) -> (Vec<u8>, u32, u32) {
        let w = source.width();
        let h = source.height();
        let mut snapshot = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let c = source.get_pixel_rgba(x, y);
                snapshot.push(c.r);
                snapshot.push(c.g);
                snapshot.push(c.b);
                snapshot.push(c.a);
            }
        }
        (snapshot, w, h)
    }

    fn snapshot_pixel(&self, x: i32, y: i32) -> Option<Rgba> {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return None;
        }
        let off = ((y as u32) * self.width + (x as u32)) as usize * 4;
        Some(Rgba::new(
            self.snapshot[off],
            self.snapshot[off + 1],
            self.snapshot[off + 2],
            self.snapshot[off + 3],
        ))
    }

    /// Returns the computed offset, if available.
    pub fn get_offset(&self) -> Option<(i32, i32)> {
        self.offset.get()
    }
}

impl Ink for CloneStampInk {
    fn apply(&self, point: Point, _color: Rgba, target: &mut Image) -> Option<(u32, u32, Rgba, Rgba)> {
        let x = point.x;
        let y = point.y;

        if x < 0 || y < 0 || x >= target.width() as i32 || y >= target.height() as i32 {
            return None;
        }

        // Compute offset lazily on first apply
        let (off_x, off_y) = match self.offset.get() {
            Some(off) => off,
            None => {
                let off = (self.source_x - x, self.source_y - y);
                self.offset.set(Some(off));
                off
            }
        };

        let (ux, uy) = (x as u32, y as u32);
        let old = target.get_pixel_rgba(ux, uy);

        // Sample from snapshot at offset position
        let src_x = x + off_x;
        let src_y = y + off_y;

        let new_color = match self.snapshot_pixel(src_x, src_y) {
            Some(c) => c,
            None => return None, // Source out of bounds, skip
        };

        if new_color == old {
            return None;
        }

        target.set_pixel_rgba(ux, uy, new_color);
        Some((ux, uy, old, new_color))
    }
}

/// Which ink type to use for drawing
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum InkType {
    #[default]
    Simple,         // PaintInk - direct overwrite
    AlphaBlend,     // AlphaBlendInk - smooth blending
    Replace,        // ReplaceInk - only affects non-transparent
    LockAlpha,      // LockAlphaInk - preserves alpha mask
    ShadingDarken,  // ShadingInk - darken pixels
    ShadingLighten, // ShadingInk - lighten pixels
    Shading,        // ShadeRampInk - step through shade ramp
    Tint,           // TintInk - color shift while preserving luminosity
}

impl InkType {
    pub fn label(&self) -> &str {
        match self {
            InkType::Simple => "Simple",
            InkType::AlphaBlend => "Alpha",
            InkType::Replace => "Replace",
            InkType::LockAlpha => "Lock Alpha",
            InkType::ShadingDarken => "Darken",
            InkType::ShadingLighten => "Lighten",
            InkType::Shading => "Shading",
            InkType::Tint => "Tint",
        }
    }

    pub fn description(&self) -> &str {
        match self {
            InkType::Simple => "Alpha compositing (once per stroke)",
            InkType::AlphaBlend => "Smooth alpha blending",
            InkType::Replace => "Only replace visible pixels",
            InkType::LockAlpha => "Paint without changing transparency",
            InkType::ShadingDarken => "Darken existing pixels",
            InkType::ShadingLighten => "Lighten existing pixels",
            InkType::Shading => "Step through a shade ramp",
            InkType::Tint => "Shift colors while keeping brightness",
        }
    }
}
