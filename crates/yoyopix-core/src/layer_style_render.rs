//! Rendering functions for each layer style effect.
//! Each function takes the layer's alpha mask and style parameters,
//! and returns an RGBA buffer positioned on the canvas.

use crate::imgproc::*;
use crate::layer_style::*;

/// A rendered effect: RGBA pixels at a canvas position.
pub struct RenderedEffect {
    /// RGBA pixel data (4 bytes per pixel, length = w * h * 4).
    pub data: Vec<u8>,
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

/// Render a drop shadow effect.
///
/// Pipeline: copy alpha → offset by angle/distance → spread → blur →
/// optional knockout → colorize with color × opacity.
pub fn render_drop_shadow(
    alpha_mask: &[u8],
    cel_x: i32,
    cel_y: i32,
    cel_w: u32,
    cel_h: u32,
    canvas_w: u32,
    canvas_h: u32,
    style: &DropShadowStyle,
) -> Option<RenderedEffect> {
    if canvas_w == 0 || canvas_h == 0 {
        return None;
    }

    // Place the cel alpha mask onto a full-canvas alpha buffer
    let cw = canvas_w as usize;
    let ch = canvas_h as usize;
    let mut full_alpha = vec![0u8; cw * ch];
    blit_alpha_to_canvas(&mut full_alpha, canvas_w, canvas_h, alpha_mask, cel_x, cel_y, cel_w, cel_h);

    // Keep a copy of original alpha for knockout
    let original_alpha = if style.layer_knocks_out {
        Some(full_alpha.clone())
    } else {
        None
    };

    // Offset by angle + distance
    let angle_rad = (style.angle_deg as f64 + 180.0).to_radians();
    let dx = (angle_rad.cos() * style.distance as f64).round() as i32;
    let dy = (angle_rad.sin() * style.distance as f64).round() as i32;
    let mut shadow = offset_alpha(&full_alpha, canvas_w, canvas_h, dx, dy);

    // Apply spread (choke)
    apply_spread(&mut shadow, style.spread);

    // Gaussian blur
    gaussian_blur_alpha(&mut shadow, canvas_w, canvas_h, style.size);

    // Knockout: subtract original layer alpha from shadow
    if let Some(ref orig) = original_alpha {
        for i in 0..shadow.len() {
            shadow[i] = shadow[i].saturating_sub(orig[i]);
        }
    }

    // Colorize
    let data = colorize_alpha(&shadow, canvas_w, canvas_h, style.color, style.opacity);

    Some(RenderedEffect {
        data,
        x: 0,
        y: 0,
        w: canvas_w,
        h: canvas_h,
    })
}

/// Render an inner shadow effect.
///
/// Pipeline: invert alpha → offset → spread → blur → intersect with original → colorize.
pub fn render_inner_shadow(
    alpha_mask: &[u8],
    cel_x: i32,
    cel_y: i32,
    cel_w: u32,
    cel_h: u32,
    canvas_w: u32,
    canvas_h: u32,
    style: &InnerShadowStyle,
) -> Option<RenderedEffect> {
    if canvas_w == 0 || canvas_h == 0 {
        return None;
    }

    let cw = canvas_w as usize;
    let ch = canvas_h as usize;
    let mut full_alpha = vec![0u8; cw * ch];
    blit_alpha_to_canvas(&mut full_alpha, canvas_w, canvas_h, alpha_mask, cel_x, cel_y, cel_w, cel_h);

    let original = full_alpha.clone();

    // Invert alpha (shadow comes from outside edges inward)
    let mut inverted = vec![0u8; cw * ch];
    for i in 0..inverted.len() {
        inverted[i] = 255 - full_alpha[i];
    }

    // Offset by angle + distance
    let angle_rad = (style.angle_deg as f64 + 180.0).to_radians();
    let dx = (angle_rad.cos() * style.distance as f64).round() as i32;
    let dy = (angle_rad.sin() * style.distance as f64).round() as i32;
    let mut shadow = offset_alpha(&inverted, canvas_w, canvas_h, dx, dy);

    // Apply spread
    apply_spread(&mut shadow, style.spread);

    // Gaussian blur
    gaussian_blur_alpha(&mut shadow, canvas_w, canvas_h, style.size);

    // Intersect with original alpha (clip to inside of layer shape)
    for i in 0..shadow.len() {
        shadow[i] = ((shadow[i] as u16 * original[i] as u16) / 255).min(255) as u8;
    }

    let data = colorize_alpha(&shadow, canvas_w, canvas_h, style.color, style.opacity);

    Some(RenderedEffect {
        data,
        x: 0,
        y: 0,
        w: canvas_w,
        h: canvas_h,
    })
}

/// Render an outer glow effect.
///
/// Pipeline: copy alpha → spread (dilate) → blur → subtract original → colorize.
pub fn render_outer_glow(
    alpha_mask: &[u8],
    cel_x: i32,
    cel_y: i32,
    cel_w: u32,
    cel_h: u32,
    canvas_w: u32,
    canvas_h: u32,
    style: &OuterGlowStyle,
) -> Option<RenderedEffect> {
    if canvas_w == 0 || canvas_h == 0 {
        return None;
    }

    let cw = canvas_w as usize;
    let ch = canvas_h as usize;
    let mut full_alpha = vec![0u8; cw * ch];
    blit_alpha_to_canvas(&mut full_alpha, canvas_w, canvas_h, alpha_mask, cel_x, cel_y, cel_w, cel_h);

    let original = full_alpha.clone();

    // Apply spread via dilation
    let spread_radius = (style.spread as u32 * style.size / 100).max(0);
    let mut glow = if spread_radius > 0 {
        dilate_alpha(&full_alpha, canvas_w, canvas_h, spread_radius)
    } else {
        full_alpha
    };

    // Gaussian blur
    gaussian_blur_alpha(&mut glow, canvas_w, canvas_h, style.size);

    // Subtract original alpha (glow only outside the layer)
    for i in 0..glow.len() {
        glow[i] = glow[i].saturating_sub(original[i]);
    }

    let data = colorize_alpha(&glow, canvas_w, canvas_h, style.color, style.opacity);

    Some(RenderedEffect {
        data,
        x: 0,
        y: 0,
        w: canvas_w,
        h: canvas_h,
    })
}

/// Render an inner glow effect.
///
/// Edge source: invert alpha → blur → intersect with original.
/// Center source: distance-from-center falloff → intersect with alpha.
pub fn render_inner_glow(
    alpha_mask: &[u8],
    cel_x: i32,
    cel_y: i32,
    cel_w: u32,
    cel_h: u32,
    canvas_w: u32,
    canvas_h: u32,
    style: &InnerGlowStyle,
) -> Option<RenderedEffect> {
    if canvas_w == 0 || canvas_h == 0 {
        return None;
    }

    let cw = canvas_w as usize;
    let ch = canvas_h as usize;
    let mut full_alpha = vec![0u8; cw * ch];
    blit_alpha_to_canvas(&mut full_alpha, canvas_w, canvas_h, alpha_mask, cel_x, cel_y, cel_w, cel_h);

    let original = full_alpha.clone();

    let mut glow = match style.source {
        InnerGlowSource::Edge => {
            // Invert, blur, then clip to original shape
            let mut inverted = vec![0u8; cw * ch];
            for i in 0..inverted.len() {
                inverted[i] = 255 - full_alpha[i];
            }
            // Spread via erosion on original alpha
            let spread_radius = (style.spread as u32 * style.size / 100).max(0);
            if spread_radius > 0 {
                let eroded = erode_alpha(&original, canvas_w, canvas_h, spread_radius);
                // Use eroded to limit the inverted mask
                for i in 0..inverted.len() {
                    let limit = original[i].saturating_sub(eroded[i]);
                    inverted[i] = inverted[i].min(limit.max(inverted[i]));
                }
            }
            gaussian_blur_alpha(&mut inverted, canvas_w, canvas_h, style.size);
            inverted
        }
        InnerGlowSource::Center => {
            // The glow radiates from the center of opaque region outward
            // Approximate by using the alpha itself, blurred inward
            let mut center_glow = full_alpha.clone();
            let spread_radius = (style.spread as u32 * style.size / 100).max(0);
            if spread_radius > 0 {
                center_glow = erode_alpha(&center_glow, canvas_w, canvas_h, spread_radius);
            }
            gaussian_blur_alpha(&mut center_glow, canvas_w, canvas_h, style.size);
            center_glow
        }
    };

    // Intersect with original alpha
    for i in 0..glow.len() {
        glow[i] = ((glow[i] as u16 * original[i] as u16) / 255).min(255) as u8;
    }

    let data = colorize_alpha(&glow, canvas_w, canvas_h, style.color, style.opacity);

    Some(RenderedEffect {
        data,
        x: 0,
        y: 0,
        w: canvas_w,
        h: canvas_h,
    })
}

/// Render a stroke effect.
///
/// Outside: dilate − original. Inside: original − eroded. Center: dilate − eroded.
pub fn render_stroke(
    alpha_mask: &[u8],
    cel_x: i32,
    cel_y: i32,
    cel_w: u32,
    cel_h: u32,
    canvas_w: u32,
    canvas_h: u32,
    style: &StrokeStyle,
) -> Option<RenderedEffect> {
    if canvas_w == 0 || canvas_h == 0 || style.size == 0 {
        return None;
    }

    let cw = canvas_w as usize;
    let ch = canvas_h as usize;
    let mut full_alpha = vec![0u8; cw * ch];
    blit_alpha_to_canvas(&mut full_alpha, canvas_w, canvas_h, alpha_mask, cel_x, cel_y, cel_w, cel_h);

    let mut stroke_mask = vec![0u8; cw * ch];

    match style.position {
        StrokePosition::Outside => {
            let dilated = dilate_alpha(&full_alpha, canvas_w, canvas_h, style.size);
            for i in 0..stroke_mask.len() {
                stroke_mask[i] = dilated[i].saturating_sub(full_alpha[i]);
            }
        }
        StrokePosition::Inside => {
            let eroded = erode_alpha(&full_alpha, canvas_w, canvas_h, style.size);
            for i in 0..stroke_mask.len() {
                stroke_mask[i] = full_alpha[i].saturating_sub(eroded[i]);
            }
        }
        StrokePosition::Center => {
            let half = (style.size + 1) / 2;
            let dilated = dilate_alpha(&full_alpha, canvas_w, canvas_h, half);
            let eroded = erode_alpha(&full_alpha, canvas_w, canvas_h, half);
            for i in 0..stroke_mask.len() {
                stroke_mask[i] = dilated[i].saturating_sub(eroded[i]);
            }
        }
    }

    let data = colorize_alpha(&stroke_mask, canvas_w, canvas_h, style.color, style.opacity);

    Some(RenderedEffect {
        data,
        x: 0,
        y: 0,
        w: canvas_w,
        h: canvas_h,
    })
}

/// Helper: blit a cel-sized alpha mask onto a full-canvas alpha buffer.
fn blit_alpha_to_canvas(
    canvas: &mut [u8],
    canvas_w: u32,
    canvas_h: u32,
    mask: &[u8],
    cel_x: i32,
    cel_y: i32,
    cel_w: u32,
    cel_h: u32,
) {
    let cw = canvas_w as usize;
    for sy in 0..cel_h as usize {
        let dy = cel_y + sy as i32;
        if dy < 0 || dy >= canvas_h as i32 {
            continue;
        }
        for sx in 0..cel_w as usize {
            let dx = cel_x + sx as i32;
            if dx < 0 || dx >= canvas_w as i32 {
                continue;
            }
            let src_idx = sy * cel_w as usize + sx;
            if src_idx < mask.len() {
                canvas[dy as usize * cw + dx as usize] = mask[src_idx];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blend::BlendMode;
    use crate::color::Rgba;

    fn make_square_mask(size: u32) -> Vec<u8> {
        vec![255u8; (size * size) as usize]
    }

    #[test]
    fn drop_shadow_produces_output() {
        let mask = make_square_mask(4);
        let style = DropShadowStyle {
            enabled: true,
            blend_mode: BlendMode::Multiply,
            color: Rgba::new(0, 0, 0, 255),
            opacity: 255,
            angle_deg: 0.0,
            distance: 2,
            spread: 0,
            size: 1,
            layer_knocks_out: false,
        };
        let result = render_drop_shadow(&mask, 4, 4, 4, 4, 16, 16, &style);
        assert!(result.is_some());
        let eff = result.unwrap();
        assert_eq!(eff.w, 16);
        assert_eq!(eff.h, 16);
        // There should be non-zero pixels (the shadow)
        assert!(eff.data.iter().any(|&v| v > 0));
    }

    #[test]
    fn inner_shadow_clipped_to_shape() {
        let mask = make_square_mask(6);
        let style = InnerShadowStyle::default();
        let result = render_inner_shadow(&mask, 5, 5, 6, 6, 20, 20, &style);
        assert!(result.is_some());
        let eff = result.unwrap();
        // Inner shadow should only have non-zero alpha where the original shape was
        for y in 0..20u32 {
            for x in 0..20u32 {
                let idx = (y as usize * 20 + x as usize) * 4;
                let a = eff.data[idx + 3];
                // Outside the cel (5..11, 5..11) there should be no inner shadow
                if x < 5 || x >= 11 || y < 5 || y >= 11 {
                    assert_eq!(a, 0, "outer pixel ({x},{y}) should be 0, got {a}");
                }
            }
        }
    }

    #[test]
    fn stroke_outside_surrounds_shape() {
        let mask = make_square_mask(4);
        let style = StrokeStyle {
            enabled: true,
            size: 1,
            position: StrokePosition::Outside,
            blend_mode: BlendMode::Normal,
            color: Rgba::new(255, 0, 0, 255),
            opacity: 255,
        };
        let result = render_stroke(&mask, 4, 4, 4, 4, 16, 16, &style);
        assert!(result.is_some());
        let eff = result.unwrap();
        // Check that pixel just outside the shape (3,4) has stroke
        let idx = (4usize * 16 + 3) * 4;
        assert!(eff.data[idx + 3] > 0, "stroke should exist outside shape");
        // Check that pixel inside shape center (5,5) has no stroke
        let idx2 = (5usize * 16 + 5) * 4;
        assert_eq!(eff.data[idx2 + 3], 0, "inside center should have no stroke");
    }

    #[test]
    fn outer_glow_only_outside() {
        let mask = make_square_mask(4);
        let style = OuterGlowStyle {
            enabled: true,
            blend_mode: BlendMode::Screen,
            color: Rgba::new(255, 255, 0, 255),
            opacity: 255,
            spread: 0,
            size: 2,
        };
        let result = render_outer_glow(&mask, 4, 4, 4, 4, 16, 16, &style);
        assert!(result.is_some());
        let eff = result.unwrap();
        // Inside the shape, glow alpha should be 0 (subtracted original)
        for y in 4..8u32 {
            for x in 4..8u32 {
                let idx = (y as usize * 16 + x as usize) * 4;
                assert_eq!(eff.data[idx + 3], 0, "glow inside shape at ({x},{y}) should be 0");
            }
        }
    }
}
