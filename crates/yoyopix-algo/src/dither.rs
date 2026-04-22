/// Dithering and color mode conversion algorithms.

/// Dithering method for mode conversion.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum DitherMethod {
    #[default]
    None,
    FloydSteinberg,
    Ordered2x2,
    Ordered4x4,
}

/// Bayer 2x2 dither matrix (normalized thresholds)
const BAYER_2X2: [[f32; 2]; 2] = [
    [0.0 / 4.0, 2.0 / 4.0],
    [3.0 / 4.0, 1.0 / 4.0],
];

/// Bayer 4x4 dither matrix (normalized thresholds)
const BAYER_4X4: [[f32; 4]; 4] = [
    [ 0.0 / 16.0,  8.0 / 16.0,  2.0 / 16.0, 10.0 / 16.0],
    [12.0 / 16.0,  4.0 / 16.0, 14.0 / 16.0,  6.0 / 16.0],
    [ 3.0 / 16.0, 11.0 / 16.0,  1.0 / 16.0,  9.0 / 16.0],
    [15.0 / 16.0,  7.0 / 16.0, 13.0 / 16.0,  5.0 / 16.0],
];

/// Find closest palette color index to an RGB triplet.
fn find_closest(r: i32, g: i32, b: i32, palette: &[[u8; 4]]) -> u8 {
    let mut best = 0u8;
    let mut best_dist = i64::MAX;
    for (i, c) in palette.iter().enumerate() {
        let dr = r - c[0] as i32;
        let dg = g - c[1] as i32;
        let db = b - c[2] as i32;
        let dist = (dr as i64 * dr as i64 + dg as i64 * dg as i64 + db as i64 * db as i64) as i64;
        if dist < best_dist {
            best_dist = dist;
            best = i as u8;
        }
        if dist == 0 { break; }
    }
    best
}

/// Floyd-Steinberg error diffusion dithering.
/// Input: RGBA data (4 bpp). Output: indexed data (1 bpp).
/// Palette is an array of [R, G, B, A] entries.
pub fn floyd_steinberg_dither(
    width: u32,
    height: u32,
    rgba_data: &[u8],
    palette: &[[u8; 4]],
) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;
    let total = w * h;
    let mut result = vec![0u8; total];

    // Working buffer with signed values for error accumulation
    let mut buf_r = vec![0i32; total];
    let mut buf_g = vec![0i32; total];
    let mut buf_b = vec![0i32; total];

    // Initialize from source
    for i in 0..total {
        let off = i * 4;
        buf_r[i] = rgba_data[off] as i32;
        buf_g[i] = rgba_data[off + 1] as i32;
        buf_b[i] = rgba_data[off + 2] as i32;
    }

    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            let old_r = buf_r[idx].clamp(0, 255);
            let old_g = buf_g[idx].clamp(0, 255);
            let old_b = buf_b[idx].clamp(0, 255);

            // Handle transparent pixels
            let src_off = idx * 4;
            if rgba_data[src_off + 3] == 0 {
                result[idx] = 0; // Transparent index
                continue;
            }

            let pal_idx = find_closest(old_r, old_g, old_b, palette);
            result[idx] = pal_idx;

            let pc = &palette[pal_idx as usize];
            let err_r = old_r - pc[0] as i32;
            let err_g = old_g - pc[1] as i32;
            let err_b = old_b - pc[2] as i32;

            // Distribute error to neighbors (Floyd-Steinberg weights: 7/16, 3/16, 5/16, 1/16)
            let neighbors = [
                (x.wrapping_add(1), y, 7),       // right
                (x.wrapping_sub(1), y + 1, 3),   // bottom-left
                (x, y + 1, 5),                    // bottom
                (x + 1, y + 1, 1),                // bottom-right
            ];

            for (nx, ny, weight) in neighbors {
                if nx < w && ny < h {
                    let ni = ny * w + nx;
                    buf_r[ni] += err_r * weight / 16;
                    buf_g[ni] += err_g * weight / 16;
                    buf_b[ni] += err_b * weight / 16;
                }
            }
        }
    }

    result
}

/// Ordered (Bayer matrix) dithering.
/// Input: RGBA data (4 bpp). Output: indexed data (1 bpp).
pub fn ordered_dither(
    width: u32,
    height: u32,
    rgba_data: &[u8],
    palette: &[[u8; 4]],
    matrix_size: u32,
) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;
    let total = w * h;
    let mut result = vec![0u8; total];

    // Spread factor controls dithering intensity
    let spread = 32.0f32;

    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            let off = idx * 4;

            if rgba_data[off + 3] == 0 {
                result[idx] = 0;
                continue;
            }

            let threshold = match matrix_size {
                2 => {
                    let mx = x % 2;
                    let my = y % 2;
                    BAYER_2X2[my][mx] - 0.5
                }
                _ => {
                    let mx = x % 4;
                    let my = y % 4;
                    BAYER_4X4[my][mx] - 0.5
                }
            };

            let r = (rgba_data[off] as f32 + threshold * spread).clamp(0.0, 255.0) as i32;
            let g = (rgba_data[off + 1] as f32 + threshold * spread).clamp(0.0, 255.0) as i32;
            let b = (rgba_data[off + 2] as f32 + threshold * spread).clamp(0.0, 255.0) as i32;

            result[idx] = find_closest(r, g, b, palette);
        }
    }

    result
}

/// Convert RGBA data to grayscale (2 bytes per pixel: value, alpha).
pub fn rgba_to_grayscale(rgba_data: &[u8]) -> Vec<u8> {
    let pixel_count = rgba_data.len() / 4;
    let mut result = vec![0u8; pixel_count * 2];

    for i in 0..pixel_count {
        let off = i * 4;
        let r = rgba_data[off] as u32;
        let g = rgba_data[off + 1] as u32;
        let b = rgba_data[off + 2] as u32;
        let a = rgba_data[off + 3];

        // ITU-R BT.601 luminance
        let v = ((r * 77 + g * 150 + b * 29) / 256) as u8;

        result[i * 2] = v;
        result[i * 2 + 1] = a;
    }

    result
}

/// Convert grayscale data (2 bpp) to RGBA (4 bpp).
pub fn grayscale_to_rgba(gray_data: &[u8]) -> Vec<u8> {
    let pixel_count = gray_data.len() / 2;
    let mut result = vec![0u8; pixel_count * 4];

    for i in 0..pixel_count {
        let v = gray_data[i * 2];
        let a = gray_data[i * 2 + 1];
        let off = i * 4;
        result[off] = v;
        result[off + 1] = v;
        result[off + 2] = v;
        result[off + 3] = a;
    }

    result
}

/// Convert indexed data (1 bpp) to RGBA (4 bpp) using palette lookup.
pub fn indexed_to_rgba(indexed_data: &[u8], palette: &[[u8; 4]]) -> Vec<u8> {
    let pixel_count = indexed_data.len();
    let mut result = vec![0u8; pixel_count * 4];

    for i in 0..pixel_count {
        let idx = indexed_data[i] as usize;
        let off = i * 4;
        if idx < palette.len() {
            result[off] = palette[idx][0];
            result[off + 1] = palette[idx][1];
            result[off + 2] = palette[idx][2];
            result[off + 3] = palette[idx][3];
        }
    }

    result
}

/// Convert RGBA data to indexed using nearest color matching (no dithering).
pub fn rgba_to_indexed_nearest(rgba_data: &[u8], palette: &[[u8; 4]]) -> Vec<u8> {
    let pixel_count = rgba_data.len() / 4;
    let mut result = vec![0u8; pixel_count];

    for i in 0..pixel_count {
        let off = i * 4;
        if rgba_data[off + 3] == 0 {
            result[i] = 0; // Transparent
        } else {
            result[i] = find_closest(
                rgba_data[off] as i32,
                rgba_data[off + 1] as i32,
                rgba_data[off + 2] as i32,
                palette,
            );
        }
    }

    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_palette() -> Vec<[u8; 4]> {
        vec![
            [0, 0, 0, 255],       // black
            [255, 255, 255, 255], // white
            [255, 0, 0, 255],     // red
            [0, 255, 0, 255],     // green
            [0, 0, 255, 255],     // blue
        ]
    }

    #[test]
    fn test_rgba_to_grayscale() {
        let rgba = vec![255, 0, 0, 255, 0, 255, 0, 255];
        let gray = rgba_to_grayscale(&rgba);
        assert_eq!(gray.len(), 4); // 2 pixels * 2 bpp
        assert_eq!(gray[1], 255); // alpha preserved
        assert_eq!(gray[3], 255);
    }

    #[test]
    fn test_grayscale_to_rgba() {
        let gray = vec![128, 255];
        let rgba = grayscale_to_rgba(&gray);
        assert_eq!(rgba, vec![128, 128, 128, 255]);
    }

    #[test]
    fn test_indexed_to_rgba() {
        let pal = test_palette();
        let indexed = vec![2]; // red
        let rgba = indexed_to_rgba(&indexed, &pal);
        assert_eq!(rgba, vec![255, 0, 0, 255]);
    }

    #[test]
    fn test_nearest_color_matching() {
        let pal = test_palette();
        // Pure red should map to index 2
        let rgba = vec![255, 0, 0, 255];
        let indexed = rgba_to_indexed_nearest(&rgba, &pal);
        assert_eq!(indexed, vec![2]);
    }

    #[test]
    fn test_floyd_steinberg_basic() {
        let pal = test_palette();
        // Single red pixel
        let rgba = vec![255, 0, 0, 255];
        let result = floyd_steinberg_dither(1, 1, &rgba, &pal);
        assert_eq!(result, vec![2]); // Should map to red (index 2)
    }

    #[test]
    fn test_ordered_dither_basic() {
        let pal = test_palette();
        let rgba = vec![0, 0, 0, 255]; // black
        let result = ordered_dither(1, 1, &rgba, &pal, 4);
        assert_eq!(result, vec![0]); // Should map to black (index 0)
    }

    #[test]
    fn test_transparent_pixels_preserved() {
        let pal = test_palette();
        let rgba = vec![255, 0, 0, 0]; // transparent
        let result = floyd_steinberg_dither(1, 1, &rgba, &pal);
        assert_eq!(result, vec![0]); // Should be index 0 (transparent)
    }
}
