use yoyopix_core::{ColorMode, Sprite, Rgba, Palette};
use crate::IoResult;

/// Export a sprite as animated GIF bytes.
pub fn export_gif_to_bytes(sprite: &Sprite) -> IoResult<Vec<u8>> {
    let w = sprite.width() as u16;
    let h = sprite.height() as u16;
    let num_frames = sprite.num_frames();

    let mut buf = Vec::new();

    {
        let mut encoder = image::codecs::gif::GifEncoder::new(&mut buf);
        encoder.set_repeat(image::codecs::gif::Repeat::Infinite)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;

        for frame_idx in 0..num_frames {
            let composited = composite_frame_for_export(sprite, frame_idx);
            let raw = composited.data().to_vec();

            let duration_ms = sprite.frame_data(frame_idx)
                .map(|fd| fd.duration_ms)
                .unwrap_or(100);

            let frame = image::Frame::from_parts(
                image::RgbaImage::from_raw(w as u32, h as u32, raw).unwrap(),
                0, 0,
                image::Delay::from_numer_denom_ms(duration_ms, 1),
            );

            encoder.encode_frame(frame)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
        }
    } // encoder drops, flushes data to buf

    Ok(buf)
}

/// Import a GIF from raw bytes as a multi-frame sprite.
pub fn import_gif_from_bytes(data: &[u8]) -> IoResult<Sprite> {
    use image::AnimationDecoder;

    let decoder = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(data))
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;

    let frames: Vec<image::Frame> = decoder.into_frames()
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;

    if frames.is_empty() {
        return Err(crate::IoError::UnsupportedFormat("GIF has no frames".to_string()));
    }

    let first = &frames[0];
    let width = first.buffer().width();
    let height = first.buffer().height();

    let mut sprite = Sprite::new(width, height, ColorMode::Rgba);
    let layer_id = sprite.first_image_layer_id().unwrap();

    // Write first frame data
    {
        let cel = sprite.get_cel(layer_id, 0).unwrap();
        let mut img = cel.image.write().unwrap();
        let src = first.buffer().as_raw();
        let dst = img.data_mut();
        let len = dst.len().min(src.len());
        dst[..len].copy_from_slice(&src[..len]);
    }

    let (numer, denom) = first.delay().numer_denom_ms();
    let duration_ms = if denom > 0 { numer / denom } else { 100 };
    if let Some(fd) = sprite.frame_data_mut(0) {
        fd.duration_ms = duration_ms.max(10);
    }

    for (_i, frame) in frames.iter().enumerate().skip(1) {
        let new_frame_idx = sprite.add_frame();

        let (numer, denom) = frame.delay().numer_denom_ms();
        let duration_ms = if denom > 0 { numer / denom } else { 100 };
        if let Some(fd) = sprite.frame_data_mut(new_frame_idx) {
            fd.duration_ms = duration_ms.max(10);
        }

        sprite.ensure_cel(layer_id, new_frame_idx);
        if let Some(cel) = sprite.get_cel(layer_id, new_frame_idx) {
            let mut img = cel.image.write().unwrap();
            let src_buf = frame.buffer();
            let fw = src_buf.width();
            let fh = src_buf.height();
            let src = src_buf.as_raw();

            if fw == width && fh == height {
                let dst = img.data_mut();
                let len = dst.len().min(src.len());
                dst[..len].copy_from_slice(&src[..len]);
            } else {
                for y in 0..fh.min(height) {
                    for x in 0..fw.min(width) {
                        let src_off = ((y * fw + x) * 4) as usize;
                        if src_off + 3 < src.len() {
                            let color = Rgba::new(src[src_off], src[src_off + 1], src[src_off + 2], src[src_off + 3]);
                            img.set_pixel_rgba(x, y, color);
                        }
                    }
                }
            }
        }
    }

    // Extract a representative palette from the first frame
    if let Some(cel) = sprite.get_cel(layer_id, 0) {
        let image_ref = cel.image.read().unwrap();
        let palette = Palette::from_image_quantized(&image_ref, 256);
        drop(image_ref);
        *sprite.palette_mut() = palette;
    }

    Ok(sprite)
}

/// Export a sprite as an animated GIF file.
#[cfg(not(target_arch = "wasm32"))]
pub fn export_gif(sprite: &Sprite, path: &std::path::Path) -> IoResult<()> {
    let bytes = export_gif_to_bytes(sprite)?;
    std::fs::write(path, bytes)?;
    Ok(())
}

/// Import a GIF file as a multi-frame sprite.
#[cfg(not(target_arch = "wasm32"))]
pub fn import_gif(path: &std::path::Path) -> IoResult<Sprite> {
    let data = std::fs::read(path)?;
    import_gif_from_bytes(&data)
}

/// Composite a frame for export — white background, no checkerboard.
fn composite_frame_for_export(sprite: &Sprite, frame: u32) -> yoyopix_core::Image {
    use yoyopix_core::{Image, Layer};

    let w = sprite.width();
    let h = sprite.height();
    let mut output = Image::new_with_color(w, h, Rgba::WHITE);

    let layer_order = sprite.layer_order();
    for &layer_id in &layer_order {
        let layer = match sprite.get_layer(layer_id) {
            Some(l) => l,
            None => continue,
        };

        if !layer.is_visible() {
            continue;
        }

        match layer {
            Layer::Image(_) => {
                if let Some(cel) = sprite.get_cel(layer_id, frame) {
                    let cel_img = cel.image.read().unwrap();
                    let opacity = ((layer.common().opacity as u16) * (cel.opacity as u16) / 255) as u8;
                    composite_rgba_onto(&mut output, &cel_img, cel.position.x, cel.position.y, opacity);
                }
            }
            Layer::Text(text_layer) => {
                if let Some(ref cached) = text_layer.cached_image {
                    let opacity = layer.common().opacity;
                    composite_rgba_onto(&mut output, cached, text_layer.position_x, text_layer.position_y, opacity);
                }
            }
            Layer::Group(_) | Layer::Tilemap(_) => {}
            Layer::Reference(_) => {} // live-capture overlays never export
        }
    }

    output
}

/// Alpha-composite src onto dst (Normal blend).
fn composite_rgba_onto(dst: &mut yoyopix_core::Image, src: &yoyopix_core::Image, offset_x: i32, offset_y: i32, opacity: u8) {
    for sy in 0..src.height() {
        let dy = offset_y + sy as i32;
        if dy < 0 || dy >= dst.height() as i32 { continue; }
        for sx in 0..src.width() {
            let dx = offset_x + sx as i32;
            if dx < 0 || dx >= dst.width() as i32 { continue; }

            let s = src.get_pixel_rgba(sx, sy);
            let sa = (s.a as u16 * opacity as u16 / 255) as u8;
            if sa == 0 { continue; }

            let d = dst.get_pixel_rgba(dx as u32, dy as u32);

            if sa == 255 {
                dst.set_pixel_rgba(dx as u32, dy as u32, Rgba::new(s.r, s.g, s.b, 255));
            } else {
                let sa16 = sa as u16;
                let da16 = d.a as u16;
                let inv_sa = 255 - sa16;
                let out_a = sa16 + da16 * inv_sa / 255;
                if out_a == 0 { continue; }
                let out_r = (s.r as u16 * sa16 + d.r as u16 * da16 * inv_sa / 255) / out_a;
                let out_g = (s.g as u16 * sa16 + d.g as u16 * da16 * inv_sa / 255) / out_a;
                let out_b = (s.b as u16 * sa16 + d.b as u16 * da16 * inv_sa / 255) / out_a;
                dst.set_pixel_rgba(dx as u32, dy as u32, Rgba::new(
                    out_r.min(255) as u8, out_g.min(255) as u8, out_b.min(255) as u8, out_a.min(255) as u8,
                ));
            }
        }
    }
}
