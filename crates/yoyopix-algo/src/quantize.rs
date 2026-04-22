/// Median Cut color quantization for palette extraction.
///
/// Takes raw RGBA pixel data and reduces the color space to at most
/// `max_colors` representative colors using the Median Cut algorithm.

use std::collections::HashSet;

/// Quantize an RGBA image to at most `max_colors` representative colors.
///
/// Transparent pixels (a == 0) are skipped. Returns a vec of `[R, G, B, A]`
/// entries (A is always 255). Returns an empty vec if the image has no
/// opaque pixels.
pub fn median_cut_quantize(rgba_data: &[u8], max_colors: usize) -> Vec<[u8; 4]> {
    let max_colors = max_colors.clamp(1, 256);

    // Collect all opaque pixels as (r, g, b)
    let pixel_count = rgba_data.len() / 4;
    let mut pixels: Vec<[u8; 3]> = Vec::with_capacity(pixel_count);
    for i in 0..pixel_count {
        let off = i * 4;
        if rgba_data[off + 3] == 0 {
            continue;
        }
        pixels.push([rgba_data[off], rgba_data[off + 1], rgba_data[off + 2]]);
    }

    if pixels.is_empty() {
        return Vec::new();
    }

    // Fast path: if unique colors fit within max_colors, return them directly
    let unique: HashSet<[u8; 3]> = pixels.iter().copied().collect();
    if unique.len() <= max_colors {
        return unique
            .into_iter()
            .map(|[r, g, b]| [r, g, b, 255])
            .collect();
    }

    // Median Cut: repeatedly split the bucket with the widest color range
    let mut buckets: Vec<Vec<[u8; 3]>> = vec![pixels];

    while buckets.len() < max_colors {
        // Find the bucket with the largest color range
        let (split_idx, channel) = find_widest_bucket(&buckets);

        let bucket = buckets.swap_remove(split_idx);
        let (left, right) = split_bucket(bucket, channel);

        if !left.is_empty() {
            buckets.push(left);
        }
        if !right.is_empty() {
            buckets.push(right);
        }

        // If we couldn't split further (all identical colors), stop
        if buckets.len() <= split_idx + 1 && buckets.len() < max_colors {
            // Check if any remaining bucket can be split
            let can_split = buckets.iter().any(|b| {
                let (r_range, g_range, b_range) = channel_ranges(b);
                r_range > 0 || g_range > 0 || b_range > 0
            });
            if !can_split {
                break;
            }
        }
    }

    // Average each bucket to get the representative color
    buckets
        .iter()
        .map(|bucket| {
            let (sum_r, sum_g, sum_b) = bucket.iter().fold((0u64, 0u64, 0u64), |(r, g, b), px| {
                (r + px[0] as u64, g + px[1] as u64, b + px[2] as u64)
            });
            let n = bucket.len() as u64;
            [(sum_r / n) as u8, (sum_g / n) as u8, (sum_b / n) as u8, 255]
        })
        .collect()
}

/// Compute (max - min) range for each channel in a bucket.
fn channel_ranges(bucket: &[[u8; 3]]) -> (u8, u8, u8) {
    let mut r_min = 255u8;
    let mut r_max = 0u8;
    let mut g_min = 255u8;
    let mut g_max = 0u8;
    let mut b_min = 255u8;
    let mut b_max = 0u8;

    for px in bucket {
        r_min = r_min.min(px[0]);
        r_max = r_max.max(px[0]);
        g_min = g_min.min(px[1]);
        g_max = g_max.max(px[1]);
        b_min = b_min.min(px[2]);
        b_max = b_max.max(px[2]);
    }

    (r_max - r_min, g_max - g_min, b_max - b_min)
}

/// Find the bucket with the widest color range and return (bucket_index, channel).
/// Channel: 0 = R, 1 = G, 2 = B.
fn find_widest_bucket(buckets: &[Vec<[u8; 3]>]) -> (usize, usize) {
    let mut best_idx = 0;
    let mut best_channel = 0;
    let mut best_range = 0u8;

    for (i, bucket) in buckets.iter().enumerate() {
        let (r_range, g_range, b_range) = channel_ranges(bucket);

        // Pick the channel with the widest spread
        let (range, ch) = if r_range >= g_range && r_range >= b_range {
            (r_range, 0)
        } else if g_range >= b_range {
            (g_range, 1)
        } else {
            (b_range, 2)
        };

        if range > best_range {
            best_range = range;
            best_idx = i;
            best_channel = ch;
        }
    }

    (best_idx, best_channel)
}

/// Split a bucket at the median along the given channel.
fn split_bucket(mut bucket: Vec<[u8; 3]>, channel: usize) -> (Vec<[u8; 3]>, Vec<[u8; 3]>) {
    bucket.sort_unstable_by_key(|px| px[channel]);
    let mid = bucket.len() / 2;
    let right = bucket.split_off(mid);
    (bucket, right)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_rgba(pixels: &[[u8; 4]]) -> Vec<u8> {
        pixels.iter().flat_map(|p| p.iter().copied()).collect()
    }

    #[test]
    fn test_single_color() {
        let data = make_rgba(&[[255, 0, 0, 255]; 16]);
        let result = median_cut_quantize(&data, 256);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0], [255, 0, 0, 255]);
    }

    #[test]
    fn test_two_colors() {
        let mut pixels = vec![[255, 0, 0, 255]; 8];
        pixels.extend_from_slice(&[[0, 0, 255, 255]; 8]);
        let data = make_rgba(&pixels);
        let result = median_cut_quantize(&data, 2);
        assert_eq!(result.len(), 2);
        // Both red and blue should be present
        let has_red = result.iter().any(|c| c[0] > 200 && c[1] < 50 && c[2] < 50);
        let has_blue = result.iter().any(|c| c[0] < 50 && c[1] < 50 && c[2] > 200);
        assert!(has_red, "Expected red in result: {:?}", result);
        assert!(has_blue, "Expected blue in result: {:?}", result);
    }

    #[test]
    fn test_transparent_ignored() {
        let data = make_rgba(&[[255, 0, 0, 0]; 16]); // all transparent
        let result = median_cut_quantize(&data, 256);
        assert!(result.is_empty());
    }

    #[test]
    fn test_max_colors_respected() {
        // Create an image with many unique colors (a gradient)
        let mut pixels = Vec::new();
        for r in 0..32 {
            for g in 0..32 {
                pixels.push([(r * 8) as u8, (g * 8) as u8, 128, 255]);
            }
        }
        let data = make_rgba(&pixels);
        let result = median_cut_quantize(&data, 16);
        assert_eq!(result.len(), 16);
    }

    #[test]
    fn test_fast_path_few_colors() {
        let mut pixels = Vec::new();
        let colors: [[u8; 4]; 5] = [
            [255, 0, 0, 255],
            [0, 255, 0, 255],
            [0, 0, 255, 255],
            [255, 255, 0, 255],
            [0, 255, 255, 255],
        ];
        for c in &colors {
            pixels.extend_from_slice(&[*c; 10]);
        }
        let data = make_rgba(&pixels);
        let result = median_cut_quantize(&data, 256);
        assert_eq!(result.len(), 5);
    }

    #[test]
    fn test_mixed_transparent_and_opaque() {
        let mut pixels = vec![[0, 0, 0, 0]; 8]; // 8 transparent
        pixels.extend_from_slice(&[[100, 200, 50, 255]; 8]); // 8 green
        let data = make_rgba(&pixels);
        let result = median_cut_quantize(&data, 256);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0], [100, 200, 50, 255]);
    }

    #[test]
    fn test_empty_input() {
        let result = median_cut_quantize(&[], 256);
        assert!(result.is_empty());
    }

    #[test]
    fn test_max_colors_clamped() {
        let data = make_rgba(&[[255, 0, 0, 255]; 4]);
        // max_colors > 256 should be clamped
        let result = median_cut_quantize(&data, 1000);
        assert_eq!(result.len(), 1);
        // max_colors = 0 should be clamped to 1
        let result = median_cut_quantize(&data, 0);
        assert_eq!(result.len(), 1);
    }
}
