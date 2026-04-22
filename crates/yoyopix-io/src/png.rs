use yoyopix_core::{ColorMode, Sprite, Palette};
use crate::IoResult;

/// Import a PNG from raw bytes as a new Sprite.
///
/// Also extracts a quantized palette (up to 256 representative colors)
/// from the imported image using Median Cut color quantization.
pub fn import_png_from_bytes(data: &[u8]) -> IoResult<Sprite> {
    let img = image::load_from_memory(data)?;
    let rgba_img = img.to_rgba8();
    let width = rgba_img.width();
    let height = rgba_img.height();

    let mut sprite = Sprite::new(width, height, ColorMode::Rgba);
    let layer_id = sprite.first_image_layer_id().unwrap();

    if let Some(cel) = sprite.get_cel(layer_id, 0) {
        let mut image_data = cel.image.write().unwrap();
        let raw = rgba_img.as_raw();
        image_data.data_mut().copy_from_slice(raw);
    }

    // Extract a representative palette from the imported image
    let cel = sprite.get_cel(layer_id, 0).unwrap();
    let image_ref = cel.image.read().unwrap();
    let palette = Palette::from_image_quantized(&image_ref, 256);
    drop(image_ref);
    *sprite.palette_mut() = palette;

    Ok(sprite)
}

/// Export the current frame of a Sprite as PNG bytes.
pub fn export_png_to_bytes(sprite: &Sprite, frame: u32) -> IoResult<Vec<u8>> {
    let composited = yoyopix_render::composite_frame(sprite, frame);
    let width = composited.width();
    let height = composited.height();

    let img_buf = image::RgbaImage::from_raw(
        width,
        height,
        composited.data().to_vec(),
    ).unwrap();

    let mut buf = std::io::Cursor::new(Vec::new());
    img_buf.write_to(&mut buf, image::ImageFormat::Png)?;
    Ok(buf.into_inner())
}

/// Import a PNG file as a new Sprite.
#[cfg(not(target_arch = "wasm32"))]
pub fn import_png(path: &std::path::Path) -> IoResult<Sprite> {
    let data = std::fs::read(path)?;
    import_png_from_bytes(&data)
}

/// Export the current frame of a Sprite as a PNG file.
#[cfg(not(target_arch = "wasm32"))]
pub fn export_png(sprite: &Sprite, frame: u32, path: &std::path::Path) -> IoResult<()> {
    let bytes = export_png_to_bytes(sprite, frame)?;
    std::fs::write(path, bytes)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use yoyopix_core::Rgba;

    #[test]
    fn roundtrip_png() {
        let sprite = Sprite::new(4, 4, ColorMode::Rgba);
        let layer_id = sprite.first_image_layer_id().unwrap();

        // Draw a red pixel
        if let Some(cel) = sprite.get_cel(layer_id, 0) {
            let mut img = cel.image.write().unwrap();
            img.set_pixel_rgba(1, 1, Rgba::rgb(255, 0, 0));
        }

        let tmp = std::env::temp_dir().join("yoyopix_test_roundtrip.png");
        export_png(&sprite, 0, &tmp).unwrap();

        let imported = import_png(&tmp).unwrap();
        assert_eq!(imported.width(), 4);
        assert_eq!(imported.height(), 4);

        // Check that the red pixel survived
        let lid = imported.first_image_layer_id().unwrap();
        let cel = imported.get_cel(lid, 0).unwrap();
        let img = cel.image.read().unwrap();
        let px = img.get_pixel_rgba(1, 1);
        assert_eq!(px.r, 255);
        assert_eq!(px.g, 0);
        assert_eq!(px.b, 0);

        std::fs::remove_file(&tmp).ok();
    }
}
