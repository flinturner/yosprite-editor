use yoyopix_core::{Image, Sprite, Layer, LayerId, Rgba, ColorMode, FrameIndex, TilemapLayer, BlendMode};
use yoyopix_core::layer_style::LayerStyle;
use yoyopix_core::layer_style_render::{self, RenderedEffect};

/// Composite all visible layers of a sprite at the given frame into a single RGBA buffer.
pub fn composite_frame(sprite: &Sprite, frame: FrameIndex) -> Image {
    let w = sprite.width();
    let h = sprite.height();
    let mut output = Image::new(w, h, ColorMode::Rgba);

    // Draw checkerboard background
    draw_checkerboard(&mut output);

    // Traverse layers bottom to top
    let layer_order = sprite.layer_order();

    for layer_id in &layer_order {
        let layer = match sprite.get_layer(*layer_id) {
            Some(l) => l,
            None => continue,
        };

        if !layer.is_visible() {
            continue;
        }

        match layer {
            Layer::Image(img_layer) => {
                if let Some(cel) = img_layer.cels.get(&frame) {
                    let cel_img = cel.image.read().unwrap();
                    let opacity = ((layer.common().opacity as u16) * (cel.opacity as u16) / 255) as u8;
                    let palette = sprite.palette();
                    let style = &layer.common().style;
                    composite_image_layer_with_styles(
                        &mut output, &cel_img, cel.position.x, cel.position.y, opacity, palette, style, w, h,
                    );
                }
            }
            Layer::Tilemap(tilemap) => {
                let opacity = layer.common().opacity;
                composite_tilemap(&mut output, tilemap, sprite, opacity);
            }
            Layer::Text(text_layer) => {
                if let Some(ref cached) = text_layer.cached_image {
                    let opacity = layer.common().opacity;
                    let palette = sprite.palette();
                    let style = &layer.common().style;
                    composite_image_layer_with_styles(
                        &mut output, cached,
                        text_layer.position_x, text_layer.position_y,
                        opacity, palette, style, w, h,
                    );
                }
            }
            Layer::Group(_) => {
                // Groups only affect ordering; handled by traversal
            }
            Layer::Reference(_) => {
                // Live-capture reference layers never contribute to the pixel
                // composite (they're overlay-only, not exportable).
            }
        }
    }

    output
}

/// Draw a checkerboard pattern (the classic transparency indicator).
fn draw_checkerboard(output: &mut Image) {
    let check_size = 8u32;
    let light = Rgba::rgb(204, 204, 204);
    let dark = Rgba::rgb(170, 170, 170);

    for y in 0..output.height() {
        for x in 0..output.width() {
            let checker = ((x / check_size) + (y / check_size)) % 2 == 0;
            output.set_pixel_rgba(x, y, if checker { light } else { dark });
        }
    }
}

/// Composite an image layer with its layer styles onto the destination Image.
fn composite_image_layer_with_styles(
    dst: &mut Image,
    src: &Image,
    offset_x: i32,
    offset_y: i32,
    opacity: u8,
    palette: &yoyopix_core::Palette,
    style: &LayerStyle,
    canvas_w: u32,
    canvas_h: u32,
) {
    // Render layer style effects if any are enabled
    if style.has_any_enabled() {
        let alpha_mask = yoyopix_core::imgproc::extract_alpha_mask(
            src.data(), src.width(), src.height(), src.bytes_per_pixel(), src.color_mode(), palette,
        );

        let (below, above) = render_style_effects(
            style, &alpha_mask, offset_x, offset_y, src.width(), src.height(), canvas_w, canvas_h,
        );

        // Composite "below" effects
        for (eff, bm) in &below {
            composite_effect_to_image(dst, eff, *bm);
        }

        // Composite the layer pixels
        composite_cel_image(dst, src, offset_x, offset_y, opacity, palette);

        // Composite "above" effects
        for (eff, bm) in &above {
            composite_effect_to_image(dst, eff, *bm);
        }
    } else {
        // No styles: just composite normally
        composite_cel_image(dst, src, offset_x, offset_y, opacity, palette);
    }
}

/// Render all style effects, split into below/above groups.
fn render_style_effects(
    style: &LayerStyle,
    alpha_mask: &[u8],
    cel_x: i32,
    cel_y: i32,
    cel_w: u32,
    cel_h: u32,
    canvas_w: u32,
    canvas_h: u32,
) -> (Vec<(RenderedEffect, BlendMode)>, Vec<(RenderedEffect, BlendMode)>) {
    let mut below = Vec::new();
    let mut above = Vec::new();

    if let Some(ref ds) = style.drop_shadow {
        if ds.enabled {
            if let Some(eff) = layer_style_render::render_drop_shadow(
                alpha_mask, cel_x, cel_y, cel_w, cel_h, canvas_w, canvas_h, ds,
            ) {
                below.push((eff, ds.blend_mode));
            }
        }
    }
    if let Some(ref og) = style.outer_glow {
        if og.enabled {
            if let Some(eff) = layer_style_render::render_outer_glow(
                alpha_mask, cel_x, cel_y, cel_w, cel_h, canvas_w, canvas_h, og,
            ) {
                below.push((eff, og.blend_mode));
            }
        }
    }
    if let Some(ref is) = style.inner_shadow {
        if is.enabled {
            if let Some(eff) = layer_style_render::render_inner_shadow(
                alpha_mask, cel_x, cel_y, cel_w, cel_h, canvas_w, canvas_h, is,
            ) {
                above.push((eff, is.blend_mode));
            }
        }
    }
    if let Some(ref ig) = style.inner_glow {
        if ig.enabled {
            if let Some(eff) = layer_style_render::render_inner_glow(
                alpha_mask, cel_x, cel_y, cel_w, cel_h, canvas_w, canvas_h, ig,
            ) {
                above.push((eff, ig.blend_mode));
            }
        }
    }
    if let Some(ref st) = style.stroke {
        if st.enabled {
            if let Some(eff) = layer_style_render::render_stroke(
                alpha_mask, cel_x, cel_y, cel_w, cel_h, canvas_w, canvas_h, st,
            ) {
                match st.position {
                    yoyopix_core::StrokePosition::Outside => below.push((eff, st.blend_mode)),
                    _ => above.push((eff, st.blend_mode)),
                }
            }
        }
    }

    (below, above)
}

/// Composite a RenderedEffect onto an Image using alpha blending.
fn composite_effect_to_image(dst: &mut Image, effect: &RenderedEffect, _blend_mode: BlendMode) {
    let ew = effect.w as usize;
    let eh = effect.h as usize;
    let dw = dst.width();
    let dh = dst.height();

    for ey in 0..eh {
        let dy = effect.y + ey as i32;
        if dy < 0 || dy >= dh as i32 { continue; }
        for ex in 0..ew {
            let dxv = effect.x + ex as i32;
            if dxv < 0 || dxv >= dw as i32 { continue; }

            let src_off = (ey * ew + ex) * 4;
            let sa = effect.data[src_off + 3] as u16;
            if sa == 0 { continue; }

            let s = Rgba::new(
                effect.data[src_off],
                effect.data[src_off + 1],
                effect.data[src_off + 2],
                sa as u8,
            );
            let d = dst.get_pixel_rgba(dxv as u32, dy as u32);

            let da = d.a as u16;
            let inv_sa = 255 - sa;
            let out_a = sa + (da * inv_sa / 255);
            if out_a == 0 { continue; }

            let out_r = (s.r as u16 * sa + d.r as u16 * da * inv_sa / 255) / out_a;
            let out_g = (s.g as u16 * sa + d.g as u16 * da * inv_sa / 255) / out_a;
            let out_b = (s.b as u16 * sa + d.b as u16 * da * inv_sa / 255) / out_a;

            dst.set_pixel_rgba(dxv as u32, dy as u32, Rgba::new(
                out_r.min(255) as u8,
                out_g.min(255) as u8,
                out_b.min(255) as u8,
                out_a.min(255) as u8,
            ));
        }
    }
}

/// Composite a cel image onto destination, handling all color modes via palette lookup.
fn composite_cel_image(dst: &mut Image, src: &Image, offset_x: i32, offset_y: i32, opacity: u8, palette: &yoyopix_core::Palette) {
    for sy in 0..src.height() {
        let dy = offset_y + sy as i32;
        if dy < 0 || dy >= dst.height() as i32 { continue; }
        for sx in 0..src.width() {
            let dx = offset_x + sx as i32;
            if dx < 0 || dx >= dst.width() as i32 { continue; }

            let s = src.get_pixel_rgba_with_palette(sx, sy, palette);

            let sa = (s.a as u16 * opacity as u16 / 255) as u8;
            if sa == 0 { continue; }

            let d = dst.get_pixel_rgba(dx as u32, dy as u32);

            let sa16 = sa as u16;
            let da16 = d.a as u16;
            let inv_sa = 255 - sa16;
            let out_a = sa16 + (da16 * inv_sa / 255);
            if out_a == 0 { continue; }

            let out_r = (s.r as u16 * sa16 + d.r as u16 * da16 * inv_sa / 255) / out_a;
            let out_g = (s.g as u16 * sa16 + d.g as u16 * da16 * inv_sa / 255) / out_a;
            let out_b = (s.b as u16 * sa16 + d.b as u16 * da16 * inv_sa / 255) / out_a;

            dst.set_pixel_rgba(dx as u32, dy as u32, Rgba::new(
                out_r.min(255) as u8,
                out_g.min(255) as u8,
                out_b.min(255) as u8,
                out_a.min(255) as u8,
            ));
        }
    }
}

/// Composite a tilemap layer onto destination.
fn composite_tilemap(dst: &mut Image, tilemap: &TilemapLayer, sprite: &Sprite, opacity: u8) {
    let ts = match sprite.get_tileset(tilemap.tileset_id) {
        Some(t) => t,
        None => return,
    };

    let tw = ts.tile_width;
    let th = ts.tile_height;
    let palette = sprite.palette();

    for gy in 0..tilemap.grid_height {
        for gx in 0..tilemap.grid_width {
            let tile_idx = tilemap.get_tile(gx, gy) as usize;
            if tile_idx == 0 { continue; } // Empty tile

            let tile_img = match ts.get_tile(tile_idx) {
                Some(t) => t,
                None => continue,
            };

            let ox = (gx * tw) as i32;
            let oy = (gy * th) as i32;

            composite_cel_image(dst, tile_img, ox, oy, opacity, palette);
        }
    }
}

/// Composite all visible layers at the given frame with a transparent background (for export).
pub fn composite_frame_for_export(sprite: &Sprite, frame: FrameIndex) -> Image {
    let w = sprite.width();
    let h = sprite.height();
    let mut output = Image::new(w, h, ColorMode::Rgba); // all zeros = transparent

    let layer_order = sprite.layer_order();
    for layer_id in &layer_order {
        let layer = match sprite.get_layer(*layer_id) {
            Some(l) => l,
            None => continue,
        };
        if !layer.is_visible() { continue; }

        match layer {
            Layer::Image(img_layer) => {
                if let Some(cel) = img_layer.cels.get(&frame) {
                    let cel_img = cel.image.read().unwrap();
                    let opacity = ((layer.common().opacity as u16) * (cel.opacity as u16) / 255) as u8;
                    let palette = sprite.palette();
                    let style = &layer.common().style;
                    composite_image_layer_with_styles(
                        &mut output, &cel_img, cel.position.x, cel.position.y, opacity, palette, style, w, h,
                    );
                }
            }
            Layer::Tilemap(tilemap) => {
                let opacity = layer.common().opacity;
                composite_tilemap(&mut output, tilemap, sprite, opacity);
            }
            Layer::Text(text_layer) => {
                if let Some(ref cached) = text_layer.cached_image {
                    let opacity = layer.common().opacity;
                    let palette = sprite.palette();
                    let style = &layer.common().style;
                    composite_image_layer_with_styles(
                        &mut output, cached,
                        text_layer.position_x, text_layer.position_y,
                        opacity, palette, style, w, h,
                    );
                }
            }
            Layer::Group(_) => {}
            Layer::Reference(_) => {} // overlay-only; never in the pixel composite
        }
    }

    output
}

/// Composite only the specified layers at the given frame (transparent background).
pub fn composite_frame_layers(sprite: &Sprite, frame: FrameIndex, layer_ids: &[LayerId]) -> Image {
    let w = sprite.width();
    let h = sprite.height();
    let mut output = Image::new(w, h, ColorMode::Rgba);

    for layer_id in layer_ids {
        let layer = match sprite.get_layer(*layer_id) {
            Some(l) => l,
            None => continue,
        };

        match layer {
            Layer::Image(img_layer) => {
                if let Some(cel) = img_layer.cels.get(&frame) {
                    let cel_img = cel.image.read().unwrap();
                    let opacity = ((layer.common().opacity as u16) * (cel.opacity as u16) / 255) as u8;
                    let palette = sprite.palette();
                    let style = &layer.common().style;
                    composite_image_layer_with_styles(
                        &mut output, &cel_img, cel.position.x, cel.position.y, opacity, palette, style, w, h,
                    );
                }
            }
            Layer::Tilemap(tilemap) => {
                let opacity = layer.common().opacity;
                composite_tilemap(&mut output, tilemap, sprite, opacity);
            }
            Layer::Text(text_layer) => {
                if let Some(ref cached) = text_layer.cached_image {
                    let opacity = layer.common().opacity;
                    let palette = sprite.palette();
                    let style = &layer.common().style;
                    composite_image_layer_with_styles(
                        &mut output, cached,
                        text_layer.position_x, text_layer.position_y,
                        opacity, palette, style, w, h,
                    );
                }
            }
            Layer::Group(_) => {}
            Layer::Reference(_) => {} // overlay-only; never in the pixel composite
        }
    }

    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composite_produces_correct_size() {
        let sprite = Sprite::new(32, 32, ColorMode::Rgba);
        let output = composite_frame(&sprite, 0);
        assert_eq!(output.width(), 32);
        assert_eq!(output.height(), 32);
    }
}
