use crate::color::{ColorMode, Rgba};
use crate::palette::Palette;

/// Raw pixel data storage.
/// Data is stored as a flat Vec<u8> whose interpretation depends on ColorMode.
/// For RGBA: 4 bytes per pixel. For Grayscale: 2 bytes per pixel. For Indexed: 1 byte per pixel.
#[derive(Clone, Debug)]
pub struct Image {
    width: u32,
    height: u32,
    color_mode: ColorMode,
    data: Vec<u8>,
}

impl Image {
    /// Create a new image filled with transparent pixels.
    pub fn new(width: u32, height: u32, color_mode: ColorMode) -> Self {
        let bpp = Self::bytes_per_pixel_for(color_mode);
        let data = vec![0u8; (width as usize) * (height as usize) * bpp];
        Self { width, height, color_mode, data }
    }

    /// Create an RGBA image from existing pixel data.
    pub fn from_rgba_data(width: u32, height: u32, data: Vec<u8>) -> Self {
        Self { width, height, color_mode: ColorMode::Rgba, data }
    }

    /// Create a new RGBA image filled with a specific color.
    pub fn new_with_color(width: u32, height: u32, color: Rgba) -> Self {
        let mut img = Self::new(width, height, ColorMode::Rgba);
        for y in 0..height {
            for x in 0..width {
                img.set_pixel_rgba(x, y, color);
            }
        }
        img
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn color_mode(&self) -> ColorMode {
        self.color_mode
    }

    pub fn bytes_per_pixel(&self) -> usize {
        Self::bytes_per_pixel_for(self.color_mode)
    }

    pub fn bytes_per_pixel_for(mode: ColorMode) -> usize {
        match mode {
            ColorMode::Rgba => 4,
            ColorMode::Grayscale => 2,
            ColorMode::Indexed => 1,
        }
    }

    fn pixel_offset(&self, x: u32, y: u32) -> usize {
        ((y as usize) * (self.width as usize) + (x as usize)) * self.bytes_per_pixel()
    }

    /// Get the RGBA color at (x, y). For non-RGBA modes, converts to RGBA.
    /// For Indexed mode without a palette, returns the index as grayscale.
    pub fn get_pixel_rgba(&self, x: u32, y: u32) -> Rgba {
        if x >= self.width || y >= self.height {
            return Rgba::TRANSPARENT;
        }
        let off = self.pixel_offset(x, y);
        match self.color_mode {
            ColorMode::Rgba => {
                Rgba::new(self.data[off], self.data[off + 1], self.data[off + 2], self.data[off + 3])
            }
            ColorMode::Grayscale => {
                let v = self.data[off];
                let a = self.data[off + 1];
                Rgba::new(v, v, v, a)
            }
            ColorMode::Indexed => {
                let idx = self.data[off];
                Rgba::new(idx, idx, idx, 255)
            }
        }
    }

    /// Get the RGBA color at (x, y) using a palette for Indexed mode lookup.
    pub fn get_pixel_rgba_with_palette(&self, x: u32, y: u32, palette: &Palette) -> Rgba {
        if x >= self.width || y >= self.height {
            return Rgba::TRANSPARENT;
        }
        let off = self.pixel_offset(x, y);
        match self.color_mode {
            ColorMode::Rgba => {
                Rgba::new(self.data[off], self.data[off + 1], self.data[off + 2], self.data[off + 3])
            }
            ColorMode::Grayscale => {
                let v = self.data[off];
                let a = self.data[off + 1];
                Rgba::new(v, v, v, a)
            }
            ColorMode::Indexed => {
                let idx = self.data[off];
                if palette.is_transparent(idx) {
                    Rgba::TRANSPARENT
                } else {
                    palette.get_color(idx)
                }
            }
        }
    }

    /// Get the palette index at (x, y). Only meaningful for Indexed mode.
    pub fn get_pixel_indexed(&self, x: u32, y: u32) -> u8 {
        if x >= self.width || y >= self.height {
            return 0;
        }
        let off = self.pixel_offset(x, y);
        self.data[off]
    }

    /// Set the palette index at (x, y). Only meaningful for Indexed mode.
    pub fn set_pixel_indexed(&mut self, x: u32, y: u32, index: u8) {
        if x >= self.width || y >= self.height {
            return;
        }
        let off = self.pixel_offset(x, y);
        self.data[off] = index;
    }

    /// Get the grayscale value and alpha at (x, y). Only meaningful for Grayscale mode.
    pub fn get_pixel_grayscale(&self, x: u32, y: u32) -> (u8, u8) {
        if x >= self.width || y >= self.height {
            return (0, 0);
        }
        let off = self.pixel_offset(x, y);
        (self.data[off], self.data[off + 1])
    }

    /// Set the grayscale value and alpha at (x, y). Only meaningful for Grayscale mode.
    pub fn set_pixel_grayscale(&mut self, x: u32, y: u32, value: u8, alpha: u8) {
        if x >= self.width || y >= self.height {
            return;
        }
        let off = self.pixel_offset(x, y);
        self.data[off] = value;
        self.data[off + 1] = alpha;
    }

    /// Set the RGBA color at (x, y). Handles all color modes:
    /// - RGBA: sets all 4 channels directly
    /// - Grayscale: converts to luminance + alpha
    /// - Indexed: finds closest palette color (requires palette)
    pub fn set_pixel_rgba(&mut self, x: u32, y: u32, color: Rgba) {
        if x >= self.width || y >= self.height {
            return;
        }
        let off = self.pixel_offset(x, y);
        match self.color_mode {
            ColorMode::Rgba => {
                self.data[off] = color.r;
                self.data[off + 1] = color.g;
                self.data[off + 2] = color.b;
                self.data[off + 3] = color.a;
            }
            ColorMode::Grayscale => {
                let v = rgba_to_gray(color);
                self.data[off] = v;
                self.data[off + 1] = color.a;
            }
            ColorMode::Indexed => {
                // Without palette, store raw intensity as index
                let v = rgba_to_gray(color);
                self.data[off] = v;
            }
        }
    }

    /// Set the RGBA color at (x, y) with palette support for Indexed mode.
    pub fn set_pixel_rgba_with_palette(&mut self, x: u32, y: u32, color: Rgba, palette: &Palette) {
        if x >= self.width || y >= self.height {
            return;
        }
        let off = self.pixel_offset(x, y);
        match self.color_mode {
            ColorMode::Rgba => {
                self.data[off] = color.r;
                self.data[off + 1] = color.g;
                self.data[off + 2] = color.b;
                self.data[off + 3] = color.a;
            }
            ColorMode::Grayscale => {
                let v = rgba_to_gray(color);
                self.data[off] = v;
                self.data[off + 1] = color.a;
            }
            ColorMode::Indexed => {
                if color.a == 0 {
                    self.data[off] = palette.transparent_index().unwrap_or(0);
                } else {
                    self.data[off] = palette.find_closest_color(color);
                }
            }
        }
    }

    /// Convert the entire image to an RGBA buffer for display.
    pub fn to_rgba_buffer(&self, palette: &Palette) -> Vec<u8> {
        let total = (self.width as usize) * (self.height as usize);
        let mut buf = vec![0u8; total * 4];

        match self.color_mode {
            ColorMode::Rgba => {
                buf.copy_from_slice(&self.data);
            }
            ColorMode::Grayscale => {
                for i in 0..total {
                    let src = i * 2;
                    let dst = i * 4;
                    let v = self.data[src];
                    let a = self.data[src + 1];
                    buf[dst] = v;
                    buf[dst + 1] = v;
                    buf[dst + 2] = v;
                    buf[dst + 3] = a;
                }
            }
            ColorMode::Indexed => {
                for i in 0..total {
                    let idx = self.data[i];
                    let dst = i * 4;
                    if palette.is_transparent(idx) {
                        buf[dst] = 0;
                        buf[dst + 1] = 0;
                        buf[dst + 2] = 0;
                        buf[dst + 3] = 0;
                    } else {
                        let c = palette.get_color(idx);
                        buf[dst] = c.r;
                        buf[dst + 1] = c.g;
                        buf[dst + 2] = c.b;
                        buf[dst + 3] = c.a;
                    }
                }
            }
        }

        buf
    }

    /// Returns true if every pixel is fully transparent (all bytes zero).
    pub fn is_empty(&self) -> bool {
        self.data.iter().all(|&b| b == 0)
    }

    /// Raw data access (for GPU upload, etc.)
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    pub fn data_mut(&mut self) -> &mut [u8] {
        &mut self.data
    }

    /// Row stride in bytes
    pub fn stride(&self) -> usize {
        self.width as usize * self.bytes_per_pixel()
    }

    /// Flip the image horizontally (mirror along vertical axis).
    pub fn flip_horizontal(&mut self) {
        let bpp = self.bytes_per_pixel();
        let w = self.width as usize;
        let h = self.height as usize;

        for y in 0..h {
            for x in 0..w / 2 {
                let left_off = (y * w + x) * bpp;
                let right_off = (y * w + (w - 1 - x)) * bpp;

                for b in 0..bpp {
                    self.data.swap(left_off + b, right_off + b);
                }
            }
        }
    }

    /// Flip the image vertically (mirror along horizontal axis).
    pub fn flip_vertical(&mut self) {
        let bpp = self.bytes_per_pixel();
        let w = self.width as usize;
        let h = self.height as usize;
        let row_bytes = w * bpp;

        for y in 0..h / 2 {
            let top_start = y * row_bytes;
            let bottom_start = (h - 1 - y) * row_bytes;

            for x in 0..row_bytes {
                self.data.swap(top_start + x, bottom_start + x);
            }
        }
    }

    /// Rotate the image 90 degrees clockwise.
    /// Returns a new Image with swapped dimensions.
    pub fn rotate_90_cw(&self) -> Self {
        let bpp = self.bytes_per_pixel();
        let old_w = self.width as usize;
        let old_h = self.height as usize;
        let new_w = old_h;
        let new_h = old_w;

        let mut new_data = vec![0u8; new_w * new_h * bpp];

        for y in 0..old_h {
            for x in 0..old_w {
                let old_off = (y * old_w + x) * bpp;
                // New position: (old_h - 1 - y, x) in new image
                let new_x = old_h - 1 - y;
                let new_y = x;
                let new_off = (new_y * new_w + new_x) * bpp;

                for b in 0..bpp {
                    new_data[new_off + b] = self.data[old_off + b];
                }
            }
        }

        Self {
            width: new_w as u32,
            height: new_h as u32,
            color_mode: self.color_mode,
            data: new_data,
        }
    }

    /// Rotate the image 90 degrees counter-clockwise.
    /// Returns a new Image with swapped dimensions.
    pub fn rotate_90_ccw(&self) -> Self {
        let bpp = self.bytes_per_pixel();
        let old_w = self.width as usize;
        let old_h = self.height as usize;
        let new_w = old_h;
        let new_h = old_w;

        let mut new_data = vec![0u8; new_w * new_h * bpp];

        for y in 0..old_h {
            for x in 0..old_w {
                let old_off = (y * old_w + x) * bpp;
                // New position: (y, old_w - 1 - x) in new image
                let new_x = y;
                let new_y = old_w - 1 - x;
                let new_off = (new_y * new_w + new_x) * bpp;

                for b in 0..bpp {
                    new_data[new_off + b] = self.data[old_off + b];
                }
            }
        }

        Self {
            width: new_w as u32,
            height: new_h as u32,
            color_mode: self.color_mode,
            data: new_data,
        }
    }

    /// Rotate the image 180 degrees (in-place).
    pub fn rotate_180(&mut self) {
        let bpp = self.bytes_per_pixel();
        let total_pixels = (self.width as usize) * (self.height as usize);

        for i in 0..total_pixels / 2 {
            let j = total_pixels - 1 - i;
            let off_i = i * bpp;
            let off_j = j * bpp;

            for b in 0..bpp {
                self.data.swap(off_i + b, off_j + b);
            }
        }
    }

    /// Resize the canvas to new dimensions, placing existing content at offset (offset_x, offset_y).
    /// Returns a new Image with the resized canvas.
    pub fn resize_canvas(&self, new_width: u32, new_height: u32, offset_x: i32, offset_y: i32) -> Self {
        let bpp = self.bytes_per_pixel();
        let mut new_img = Self::new(new_width, new_height, self.color_mode);

        let old_w = self.width as i32;
        let old_h = self.height as i32;
        let new_w = new_width as i32;
        let new_h = new_height as i32;

        for old_y in 0..old_h {
            for old_x in 0..old_w {
                let new_x = old_x + offset_x;
                let new_y = old_y + offset_y;

                if new_x >= 0 && new_x < new_w && new_y >= 0 && new_y < new_h {
                    let old_off = ((old_y as usize) * (old_w as usize) + (old_x as usize)) * bpp;
                    let new_off = ((new_y as usize) * (new_w as usize) + (new_x as usize)) * bpp;

                    for b in 0..bpp {
                        new_img.data[new_off + b] = self.data[old_off + b];
                    }
                }
            }
        }

        new_img
    }

    /// Crop the image to the specified rectangle.
    /// Returns a new Image with just the cropped region.
    pub fn crop(&self, x: u32, y: u32, crop_width: u32, crop_height: u32) -> Self {
        let bpp = self.bytes_per_pixel();
        let mut new_img = Self::new(crop_width, crop_height, self.color_mode);

        let old_w = self.width as usize;
        let new_w = crop_width as usize;

        for cy in 0..crop_height {
            let src_y = y + cy;
            if src_y >= self.height {
                continue;
            }

            for cx in 0..crop_width {
                let src_x = x + cx;
                if src_x >= self.width {
                    continue;
                }

                let old_off = ((src_y as usize) * old_w + (src_x as usize)) * bpp;
                let new_off = ((cy as usize) * new_w + (cx as usize)) * bpp;

                for b in 0..bpp {
                    new_img.data[new_off + b] = self.data[old_off + b];
                }
            }
        }

        new_img
    }

    /// Find the bounding box of non-transparent pixels.
    /// Returns (min_x, min_y, max_x, max_y) or None if entirely transparent.
    pub fn opaque_bounds(&self) -> Option<(u32, u32, u32, u32)> {
        let mut min_x = self.width;
        let mut min_y = self.height;
        let mut max_x = 0u32;
        let mut max_y = 0u32;

        for y in 0..self.height {
            for x in 0..self.width {
                let alpha = match self.color_mode {
                    ColorMode::Rgba => self.data[self.pixel_offset(x, y) + 3],
                    ColorMode::Grayscale => self.data[self.pixel_offset(x, y) + 1],
                    ColorMode::Indexed => {
                        if self.data[self.pixel_offset(x, y)] == 0 { 0 } else { 255 }
                    }
                };
                if alpha > 0 {
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                }
            }
        }

        if max_x >= min_x && max_y >= min_y {
            Some((min_x, min_y, max_x, max_y))
        } else {
            None
        }
    }

    /// Trim transparent edges, returning the cropped image.
    pub fn trim(&self) -> Self {
        if let Some((min_x, min_y, max_x, max_y)) = self.opaque_bounds() {
            self.crop(min_x, min_y, max_x - min_x + 1, max_y - min_y + 1)
        } else {
            Self::new(1, 1, self.color_mode)
        }
    }

    /// Scale the image using nearest neighbor interpolation.
    /// Returns a new Image with the scaled dimensions.
    pub fn scale_nearest(&self, new_width: u32, new_height: u32) -> Self {
        if new_width == 0 || new_height == 0 {
            return Self::new(1, 1, self.color_mode);
        }

        let bpp = self.bytes_per_pixel();
        let mut new_img = Self::new(new_width, new_height, self.color_mode);

        let old_w = self.width as f32;
        let old_h = self.height as f32;
        let new_w = new_width as f32;
        let new_h = new_height as f32;

        for new_y in 0..new_height {
            for new_x in 0..new_width {
                let src_x = ((new_x as f32 + 0.5) * old_w / new_w).floor() as u32;
                let src_y = ((new_y as f32 + 0.5) * old_h / new_h).floor() as u32;

                let src_x = src_x.min(self.width - 1);
                let src_y = src_y.min(self.height - 1);

                let old_off = ((src_y as usize) * (self.width as usize) + (src_x as usize)) * bpp;
                let new_off = ((new_y as usize) * (new_width as usize) + (new_x as usize)) * bpp;

                for b in 0..bpp {
                    new_img.data[new_off + b] = self.data[old_off + b];
                }
            }
        }

        new_img
    }
}

/// Convert an RGBA color to grayscale luminance (ITU-R BT.601).
pub fn rgba_to_gray(color: Rgba) -> u8 {
    ((color.r as u32 * 77 + color.g as u32 * 150 + color.b as u32 * 29) / 256) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_image_is_transparent() {
        let img = Image::new(4, 4, ColorMode::Rgba);
        assert_eq!(img.get_pixel_rgba(0, 0), Rgba::TRANSPARENT);
        assert_eq!(img.get_pixel_rgba(3, 3), Rgba::TRANSPARENT);
    }

    #[test]
    fn set_get_pixel() {
        let mut img = Image::new(4, 4, ColorMode::Rgba);
        let red = Rgba::rgb(255, 0, 0);
        img.set_pixel_rgba(1, 2, red);
        assert_eq!(img.get_pixel_rgba(1, 2), red);
        assert_eq!(img.get_pixel_rgba(0, 0), Rgba::TRANSPARENT);
    }

    #[test]
    fn out_of_bounds_returns_transparent() {
        let img = Image::new(4, 4, ColorMode::Rgba);
        assert_eq!(img.get_pixel_rgba(10, 10), Rgba::TRANSPARENT);
    }

    #[test]
    fn new_with_color() {
        let blue = Rgba::rgb(0, 0, 255);
        let img = Image::new_with_color(2, 2, blue);
        assert_eq!(img.get_pixel_rgba(0, 0), blue);
        assert_eq!(img.get_pixel_rgba(1, 1), blue);
    }

    #[test]
    fn indexed_get_set() {
        let mut img = Image::new(4, 4, ColorMode::Indexed);
        img.set_pixel_indexed(1, 1, 42);
        assert_eq!(img.get_pixel_indexed(1, 1), 42);
        assert_eq!(img.get_pixel_indexed(0, 0), 0);
    }

    #[test]
    fn indexed_palette_lookup() {
        let mut img = Image::new(2, 2, ColorMode::Indexed);
        let mut pal = Palette::new(256);
        pal.set_color(5, Rgba::rgb(255, 0, 0));
        img.set_pixel_indexed(0, 0, 5);
        let color = img.get_pixel_rgba_with_palette(0, 0, &pal);
        assert_eq!(color, Rgba::rgb(255, 0, 0));
    }

    #[test]
    fn grayscale_get_set() {
        let mut img = Image::new(4, 4, ColorMode::Grayscale);
        img.set_pixel_grayscale(2, 2, 128, 200);
        let (v, a) = img.get_pixel_grayscale(2, 2);
        assert_eq!(v, 128);
        assert_eq!(a, 200);
    }

    #[test]
    fn grayscale_to_rgba() {
        let mut img = Image::new(2, 2, ColorMode::Grayscale);
        img.set_pixel_grayscale(0, 0, 100, 255);
        let rgba = img.get_pixel_rgba(0, 0);
        assert_eq!(rgba, Rgba::new(100, 100, 100, 255));
    }

    #[test]
    fn set_rgba_on_grayscale() {
        let mut img = Image::new(2, 2, ColorMode::Grayscale);
        img.set_pixel_rgba(0, 0, Rgba::rgb(255, 255, 255));
        let (v, a) = img.get_pixel_grayscale(0, 0);
        assert_eq!(v, 255);
        assert_eq!(a, 255);
    }

    #[test]
    fn to_rgba_buffer_grayscale() {
        let mut img = Image::new(1, 1, ColorMode::Grayscale);
        img.set_pixel_grayscale(0, 0, 128, 255);
        let pal = Palette::new(0);
        let buf = img.to_rgba_buffer(&pal);
        assert_eq!(buf, vec![128, 128, 128, 255]);
    }

    #[test]
    fn to_rgba_buffer_indexed() {
        let mut img = Image::new(1, 1, ColorMode::Indexed);
        let mut pal = Palette::new(256);
        pal.set_color(3, Rgba::rgb(0, 255, 0));
        img.set_pixel_indexed(0, 0, 3);
        let buf = img.to_rgba_buffer(&pal);
        assert_eq!(buf, vec![0, 255, 0, 255]);
    }
}
