use image::imageops::{self, FilterType};
use image::RgbImage;

/// Compute a 64-bit difference hash (dHash) from an RGB8 image.
///
/// Steps:
/// 1. Convert to 8-bit grayscale (`image::imageops::grayscale`).
/// 2. Resize to `9 x 8` using `FilterType::Triangle`.
/// 3. For `y in 0..8`, `x in 0..8`, compare `gray(x, y) > gray(x + 1, y)` and
///    set bit `63 - (y * 8 + x)`.
pub fn compute_dhash64(rgb: &RgbImage) -> u64 {
    if rgb.width() == 0 || rgb.height() == 0 {
        return 0;
    }

    let gray = imageops::grayscale(rgb);
    let resized = imageops::resize(&gray, 9, 8, FilterType::Triangle);

    let mut hash: u64 = 0;
    for y in 0..8u32 {
        for x in 0..8u32 {
            let left = resized.get_pixel(x, y)[0];
            let right = resized.get_pixel(x + 1, y)[0];
            if left > right {
                let bit_idx = y * 8 + x;
                hash |= 1u64 << (63 - bit_idx);
            }
        }
    }
    hash
}

/// Format a 64-bit perceptual hash as a 16-character lowercase hexadecimal string.
pub fn format_phash_hex(hash: u64) -> String {
    format!("{hash:016x}")
}

/// Parse a 16-character hexadecimal string into a `u64` perceptual hash.
pub fn parse_phash_hex(hex: &str) -> Option<u64> {
    let trimmed = hex.trim();
    if trimmed.len() != 16 || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u64::from_str_radix(trimmed, 16).ok()
}

/// Compute the Hamming distance between two 64-bit hashes.
pub fn hamming_distance(a: u64, b: u64) -> u32 {
    (a ^ b).count_ones()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::{
        box_blur_rgb, distinct_scene_pixel, generate_rgb_buffer, sharp_checkerboard_pixel,
    };
    use image::Rgb;

    fn rgb_from_buf(width: u32, height: u32, buf: &[u8]) -> RgbImage {
        RgbImage::from_fn(width, height, |x, y| {
            let idx = ((y * width + x) * 3) as usize;
            Rgb([buf[idx], buf[idx + 1], buf[idx + 2]])
        })
    }

    #[test]
    fn dhash_is_deterministic_and_roundtrips_hex() {
        let buf = generate_rgb_buffer(64, 64, distinct_scene_pixel(0));
        let img = rgb_from_buf(64, 64, &buf);

        let h1 = compute_dhash64(&img);
        let h2 = compute_dhash64(&img);
        assert_eq!(h1, h2);

        let hex = format_phash_hex(h1);
        assert_eq!(hex.len(), 16);
        assert_eq!(hex, hex.to_ascii_lowercase());
        assert_eq!(parse_phash_hex(&hex), Some(h1));
        assert_eq!(parse_phash_hex(&hex.to_ascii_uppercase()), Some(h1));
    }

    #[test]
    fn parse_phash_hex_rejects_invalid_inputs() {
        assert_eq!(parse_phash_hex(""), None);
        assert_eq!(parse_phash_hex("0123456789abcde"), None);
        assert_eq!(parse_phash_hex("0123456789abcdef0"), None);
        assert_eq!(parse_phash_hex("+123456789abcdef"), None);
        assert_eq!(parse_phash_hex("zzzzzzzzzzzzzzzz"), None);
        assert_eq!(parse_phash_hex("00000000000000ff"), Some(255));
    }

    #[test]
    fn hamming_distance_reflects_similarity_and_distinct_scenes() {
        assert_eq!(hamming_distance(0, 0), 0);
        assert_eq!(hamming_distance(0, u64::MAX), 64);
        assert_eq!(hamming_distance(0b1010, 0b0011), 2);

        let sharp_buf = generate_rgb_buffer(64, 64, sharp_checkerboard_pixel(4));
        let blurred_buf = box_blur_rgb(64, 64, &sharp_buf, 2);
        let sharp_img = rgb_from_buf(64, 64, &sharp_buf);
        let blurred_img = rgb_from_buf(64, 64, &blurred_buf);

        let h_sharp = compute_dhash64(&sharp_img);
        let h_blurred = compute_dhash64(&blurred_img);
        assert!(
            hamming_distance(h_sharp, h_blurred) <= 12,
            "blurred sibling should remain within burst pHash threshold, got {}",
            hamming_distance(h_sharp, h_blurred)
        );

        let scene_a = rgb_from_buf(64, 64, &generate_rgb_buffer(64, 64, distinct_scene_pixel(0)));
        let scene_b = rgb_from_buf(64, 64, &generate_rgb_buffer(64, 64, distinct_scene_pixel(1)));
        let h_a = compute_dhash64(&scene_a);
        let h_b = compute_dhash64(&scene_b);
        assert!(
            hamming_distance(h_a, h_b) > 18,
            "distinct scenes should differ significantly, got {}",
            hamming_distance(h_a, h_b)
        );
    }

    #[test]
    fn empty_image_returns_zero_hash() {
        let empty = RgbImage::new(0, 0);
        assert_eq!(compute_dhash64(&empty), 0);
    }
}
