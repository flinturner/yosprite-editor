/// Pixelate/dither filter: box-filter downscale → ordered dither.
/// The output is at the reduced resolution (actual pixel reduction).

/// Pattern type for the pixelate filter.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum PixelatePattern {
    Bayer2x2,
    #[default]
    Bayer4x4,
    Bayer8x8,
    Halftone,
    Lines,
    Crosses,
    Grid,
}

impl PixelatePattern {
    pub const ALL: [PixelatePattern; 7] = [
        Self::Bayer2x2,
        Self::Bayer4x4,
        Self::Bayer8x8,
        Self::Halftone,
        Self::Lines,
        Self::Crosses,
        Self::Grid,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Bayer2x2 => "Bayer 2x2",
            Self::Bayer4x4 => "Bayer 4x4",
            Self::Bayer8x8 => "Bayer 8x8",
            Self::Halftone => "Halftone",
            Self::Lines => "Lines",
            Self::Crosses => "Crosses",
            Self::Grid => "Grid",
        }
    }
}

/// Parameters for the pixelate filter.
pub struct PixelateParams<'a> {
    pub width: u32,
    pub height: u32,
    pub rgba_data: &'a [u8],
    pub palette: &'a [[u8; 4]],
    pub weights: &'a [f32],
    pub pattern: PixelatePattern,
    pub cell_size: u32,
}

/// Result of the pixelate operation — a reduced-resolution RGBA image.
pub struct PixelateResult {
    pub data: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

// ---------------------------------------------------------------------------
// Bayer matrices
// ---------------------------------------------------------------------------

const BAYER_2X2: [[f32; 2]; 2] = [
    [0.0 / 4.0, 2.0 / 4.0],
    [3.0 / 4.0, 1.0 / 4.0],
];

const BAYER_4X4: [[f32; 4]; 4] = [
    [ 0.0 / 16.0,  8.0 / 16.0,  2.0 / 16.0, 10.0 / 16.0],
    [12.0 / 16.0,  4.0 / 16.0, 14.0 / 16.0,  6.0 / 16.0],
    [ 3.0 / 16.0, 11.0 / 16.0,  1.0 / 16.0,  9.0 / 16.0],
    [15.0 / 16.0,  7.0 / 16.0, 13.0 / 16.0,  5.0 / 16.0],
];

#[rustfmt::skip]
const BAYER_8X8: [[f32; 8]; 8] = [
    [ 0.0/64.0, 32.0/64.0,  8.0/64.0, 40.0/64.0,  2.0/64.0, 34.0/64.0, 10.0/64.0, 42.0/64.0],
    [48.0/64.0, 16.0/64.0, 56.0/64.0, 24.0/64.0, 50.0/64.0, 18.0/64.0, 58.0/64.0, 26.0/64.0],
    [12.0/64.0, 44.0/64.0,  4.0/64.0, 36.0/64.0, 14.0/64.0, 46.0/64.0,  6.0/64.0, 38.0/64.0],
    [60.0/64.0, 28.0/64.0, 52.0/64.0, 20.0/64.0, 62.0/64.0, 30.0/64.0, 54.0/64.0, 22.0/64.0],
    [ 3.0/64.0, 35.0/64.0, 11.0/64.0, 43.0/64.0,  1.0/64.0, 33.0/64.0,  9.0/64.0, 41.0/64.0],
    [51.0/64.0, 19.0/64.0, 59.0/64.0, 27.0/64.0, 49.0/64.0, 17.0/64.0, 57.0/64.0, 25.0/64.0],
    [15.0/64.0, 47.0/64.0,  7.0/64.0, 39.0/64.0, 13.0/64.0, 45.0/64.0,  5.0/64.0, 37.0/64.0],
    [63.0/64.0, 31.0/64.0, 55.0/64.0, 23.0/64.0, 61.0/64.0, 29.0/64.0, 53.0/64.0, 21.0/64.0],
];

// ---------------------------------------------------------------------------
// Threshold helpers (operate on the downscaled pixel coordinates)
// ---------------------------------------------------------------------------

fn bayer_threshold(x: usize, y: usize, pattern: PixelatePattern) -> f32 {
    match pattern {
        PixelatePattern::Bayer2x2 => BAYER_2X2[y % 2][x % 2],
        PixelatePattern::Bayer4x4 => BAYER_4X4[y % 4][x % 4],
        PixelatePattern::Bayer8x8 => BAYER_8X8[y % 8][x % 8],
        _ => 0.5,
    }
}

fn halftone_threshold(x: usize, y: usize, pattern_size: usize) -> f32 {
    let ps = pattern_size.max(1) as f32;
    let cx = (x as f32 % ps) - ps / 2.0;
    let cy = (y as f32 % ps) - ps / 2.0;
    let max_dist = (ps / 2.0) * std::f32::consts::SQRT_2;
    let dist = (cx * cx + cy * cy).sqrt() / max_dist;
    dist.clamp(0.0, 1.0)
}

fn lines_threshold(y: usize, pattern_size: usize) -> f32 {
    let ps = pattern_size.max(1) as f32;
    let fy = (y as f32 % ps) / ps;
    (fy * std::f32::consts::PI).sin()
}

fn crosses_threshold(x: usize, y: usize, pattern_size: usize) -> f32 {
    let ps = pattern_size.max(1) as f32;
    let fx = ((x as f32 % ps) / ps - 0.5).abs();
    let fy = ((y as f32 % ps) / ps - 0.5).abs();
    (fx.min(fy) * 2.0).clamp(0.0, 1.0)
}

fn grid_threshold(x: usize, y: usize, pattern_size: usize) -> f32 {
    let ps = pattern_size.max(1) as f32;
    let fx = ((x as f32 % ps) / ps - 0.5).abs() * 2.0;
    let fy = ((y as f32 % ps) / ps - 0.5).abs() * 2.0;
    fx.max(fy).clamp(0.0, 1.0)
}

const PATTERN_TILE: usize = 4;

fn pattern_threshold(x: usize, y: usize, pattern: PixelatePattern) -> f32 {
    match pattern {
        PixelatePattern::Bayer2x2 | PixelatePattern::Bayer4x4 | PixelatePattern::Bayer8x8 => {
            bayer_threshold(x, y, pattern)
        }
        PixelatePattern::Halftone => halftone_threshold(x, y, PATTERN_TILE),
        PixelatePattern::Lines => lines_threshold(y, PATTERN_TILE),
        PixelatePattern::Crosses => crosses_threshold(x, y, PATTERN_TILE),
        PixelatePattern::Grid => grid_threshold(x, y, PATTERN_TILE),
    }
}

// ---------------------------------------------------------------------------
// Closest color search
// ---------------------------------------------------------------------------

fn find_closest_weighted(r: i32, g: i32, b: i32, palette: &[[u8; 4]], weights: &[f32]) -> usize {
    let mut best = 0usize;
    let mut best_dist = f64::MAX;
    for (i, c) in palette.iter().enumerate() {
        let w = weights.get(i).copied().unwrap_or(1.0) as f64;
        if w <= 0.0 {
            continue;
        }
        let dr = (r - c[0] as i32) as f64;
        let dg = (g - c[1] as i32) as f64;
        let db = (b - c[2] as i32) as f64;
        let dist = (dr * dr + dg * dg + db * db) / (w * w);
        if dist < best_dist {
            best_dist = dist;
            best = i;
        }
        if dist == 0.0 {
            break;
        }
    }
    best
}

// ---------------------------------------------------------------------------
// Main pixelate function
// ---------------------------------------------------------------------------

const SPREAD: f32 = 64.0;

/// Apply pixelate/dither filter.
///
/// Pipeline: box-filter downscale → ordered dither.
/// Returns the dithered image at reduced dimensions.
/// cell_size=1 means no downscale, just dither at full resolution.
pub fn pixelate(params: &PixelateParams) -> PixelateResult {
    let orig_w = params.width;
    let orig_h = params.height;
    let cs = params.cell_size.max(1);

    let small_w = (orig_w + cs - 1) / cs; // ceil division
    let small_h = (orig_h + cs - 1) / cs;

    // Step 1: Downscale using box filter (area average)
    let small_data = if cs == 1 {
        params.rgba_data.to_vec()
    } else {
        downscale_box(params.rgba_data, orig_w, orig_h, small_w, small_h, cs)
    };

    // Step 2: Dither at the reduced resolution
    let sw = small_w as usize;
    let sh = small_h as usize;
    let total = sw * sh;
    let mut dithered = vec![0u8; total * 4];

    for y in 0..sh {
        for x in 0..sw {
            let idx = y * sw + x;
            let off = idx * 4;

            let a = small_data[off + 3];
            if a == 0 {
                continue;
            }

            let t = pattern_threshold(x, y, params.pattern);
            let bias = (t - 0.5) * SPREAD;

            let r = (small_data[off] as f32 + bias).clamp(0.0, 255.0) as i32;
            let g = (small_data[off + 1] as f32 + bias).clamp(0.0, 255.0) as i32;
            let b = (small_data[off + 2] as f32 + bias).clamp(0.0, 255.0) as i32;

            let ci = find_closest_weighted(r, g, b, params.palette, params.weights);
            let c = &params.palette[ci];
            dithered[off] = c[0];
            dithered[off + 1] = c[1];
            dithered[off + 2] = c[2];
            dithered[off + 3] = 255;
        }
    }

    PixelateResult {
        data: dithered,
        width: small_w,
        height: small_h,
    }
}

/// Downscale RGBA data by averaging each cell_size x cell_size block.
fn downscale_box(
    src: &[u8],
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
    cell_size: u32,
) -> Vec<u8> {
    let dw = dst_w as usize;
    let dh = dst_h as usize;
    let sw = src_w as usize;
    let cs = cell_size as usize;
    let mut dst = vec![0u8; dw * dh * 4];

    for dy in 0..dh {
        for dx in 0..dw {
            let src_x0 = dx * cs;
            let src_y0 = dy * cs;
            let src_x1 = ((dx + 1) * cs).min(src_w as usize);
            let src_y1 = ((dy + 1) * cs).min(src_h as usize);

            let mut sum_r: u32 = 0;
            let mut sum_g: u32 = 0;
            let mut sum_b: u32 = 0;
            let mut sum_a: u32 = 0;
            let mut count: u32 = 0;

            for sy in src_y0..src_y1 {
                for sx in src_x0..src_x1 {
                    let off = (sy * sw + sx) * 4;
                    sum_r += src[off] as u32;
                    sum_g += src[off + 1] as u32;
                    sum_b += src[off + 2] as u32;
                    sum_a += src[off + 3] as u32;
                    count += 1;
                }
            }

            let doff = (dy * dw + dx) * 4;
            if count > 0 {
                dst[doff] = (sum_r / count) as u8;
                dst[doff + 1] = (sum_g / count) as u8;
                dst[doff + 2] = (sum_b / count) as u8;
                dst[doff + 3] = (sum_a / count) as u8;
            }
        }
    }

    dst
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn bw_palette() -> Vec<[u8; 4]> {
        vec![[0, 0, 0, 255], [255, 255, 255, 255]]
    }

    fn equal_weights(n: usize) -> Vec<f32> {
        vec![1.0; n]
    }

    #[test]
    fn output_contains_only_palette_colors() {
        let pal = bw_palette();
        let rgba: Vec<u8> = (0..64).flat_map(|_| [128, 128, 128, 255]).collect();
        for pattern in PixelatePattern::ALL {
            let result = pixelate(&PixelateParams {
                width: 8,
                height: 8,
                rgba_data: &rgba,
                palette: &pal,
                weights: &equal_weights(2),
                pattern,
                cell_size: 1,
            });
            assert_eq!(result.width, 8);
            assert_eq!(result.height, 8);
            let total = (result.width * result.height) as usize;
            for i in 0..total {
                let off = i * 4;
                let pixel = [result.data[off], result.data[off + 1], result.data[off + 2], result.data[off + 3]];
                assert!(
                    pixel == [0, 0, 0, 255] || pixel == [255, 255, 255, 255],
                    "pattern {:?} produced non-palette pixel {:?}",
                    pattern, pixel,
                );
            }
        }
    }

    #[test]
    fn transparent_pixels_preserved() {
        let pal = bw_palette();
        let rgba = vec![255, 0, 0, 0];
        let result = pixelate(&PixelateParams {
            width: 1,
            height: 1,
            rgba_data: &rgba,
            palette: &pal,
            weights: &equal_weights(2),
            pattern: PixelatePattern::Bayer4x4,
            cell_size: 1,
        });
        assert_eq!(result.data[3], 0);
    }

    #[test]
    fn weighted_selection_biases() {
        let pal = vec![[0, 0, 0, 255], [128, 128, 128, 255]];
        let rgba = vec![64, 64, 64, 255];
        let weights = vec![0.01, 100.0];
        let result = pixelate(&PixelateParams {
            width: 1,
            height: 1,
            rgba_data: &rgba,
            palette: &pal,
            weights: &weights,
            pattern: PixelatePattern::Bayer4x4,
            cell_size: 1,
        });
        assert_eq!(result.data[0], 128, "should pick the heavily-weighted grey");
    }

    #[test]
    fn cell_size_reduces_dimensions() {
        let pal = bw_palette();
        let rgba: Vec<u8> = (0..64).flat_map(|_| [128, 128, 128, 255]).collect();
        let result = pixelate(&PixelateParams {
            width: 8,
            height: 8,
            rgba_data: &rgba,
            palette: &pal,
            weights: &equal_weights(2),
            pattern: PixelatePattern::Bayer4x4,
            cell_size: 4,
        });
        // 8/4 = 2x2 output
        assert_eq!(result.width, 2);
        assert_eq!(result.height, 2);
        assert_eq!(result.data.len(), 2 * 2 * 4);
    }

    #[test]
    fn cell_size_1_no_reduction() {
        let pal = bw_palette();
        let rgba: Vec<u8> = (0..16).flat_map(|_| [128, 128, 128, 255]).collect();
        let result = pixelate(&PixelateParams {
            width: 4,
            height: 4,
            rgba_data: &rgba,
            palette: &pal,
            weights: &equal_weights(2),
            pattern: PixelatePattern::Bayer4x4,
            cell_size: 1,
        });
        assert_eq!(result.width, 4);
        assert_eq!(result.height, 4);
    }

    #[test]
    fn non_divisible_dimensions_ceil() {
        let pal = bw_palette();
        let rgba: Vec<u8> = (0..100).flat_map(|_| [128, 128, 128, 255]).collect();
        let result = pixelate(&PixelateParams {
            width: 10,
            height: 10,
            rgba_data: &rgba,
            palette: &pal,
            weights: &equal_weights(2),
            pattern: PixelatePattern::Bayer4x4,
            cell_size: 3,
        });
        // ceil(10/3) = 4
        assert_eq!(result.width, 4);
        assert_eq!(result.height, 4);
        assert_eq!(result.data.len(), 4 * 4 * 4);
    }

    #[test]
    fn black_pixel_maps_to_black() {
        let pal = bw_palette();
        let rgba = vec![0, 0, 0, 255];
        let result = pixelate(&PixelateParams {
            width: 1,
            height: 1,
            rgba_data: &rgba,
            palette: &pal,
            weights: &equal_weights(2),
            pattern: PixelatePattern::Bayer4x4,
            cell_size: 1,
        });
        assert_eq!(&result.data[..3], &[0, 0, 0]);
    }

    #[test]
    fn white_pixel_maps_to_white() {
        let pal = bw_palette();
        let rgba = vec![255, 255, 255, 255];
        let result = pixelate(&PixelateParams {
            width: 1,
            height: 1,
            rgba_data: &rgba,
            palette: &pal,
            weights: &equal_weights(2),
            pattern: PixelatePattern::Bayer4x4,
            cell_size: 1,
        });
        assert_eq!(&result.data[..3], &[255, 255, 255]);
    }

    #[test]
    fn multi_color_palette() {
        let pal = vec![
            [0, 0, 0, 255],
            [255, 0, 0, 255],
            [0, 255, 0, 255],
            [0, 0, 255, 255],
        ];
        let rgba = vec![200, 10, 10, 255];
        let result = pixelate(&PixelateParams {
            width: 1,
            height: 1,
            rgba_data: &rgba,
            palette: &pal,
            weights: &equal_weights(4),
            pattern: PixelatePattern::Bayer4x4,
            cell_size: 1,
        });
        assert_eq!(result.data[0], 255, "should map to red");
        assert_eq!(result.data[1], 0);
        assert_eq!(result.data[2], 0);
    }
}
