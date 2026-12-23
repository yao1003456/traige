use std::borrow::Cow;

use image::imageops::{self, FilterType};
use image::RgbImage;
use serde::{Deserialize, Serialize};

use crate::analysis::phash::{compute_dhash64, format_phash_hex};

const MAX_SHARPNESS_EDGE: u32 = 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageMetrics {
    pub phash_hex: String,
    pub sharpness_score: f64,
    pub laplacian_variance: f64,
    pub tenengrad_score: f64,
    pub highlight_clipping_pct: f64,
    pub shadow_clipping_pct: f64,
}

/// Compute local pre-pass analysis metrics on a decoded RGB8 image buffer.
pub fn compute_metrics(rgb: &RgbImage) -> ImageMetrics {
    let phash_hex = format_phash_hex(compute_dhash64(rgb));
    let (highlight_clipping_pct, shadow_clipping_pct) = compute_clipping_percentages(rgb);
    let (laplacian_variance, tenengrad_score) = compute_sharpness_metrics(rgb);

    ImageMetrics {
        phash_hex,
        sharpness_score: laplacian_variance,
        laplacian_variance,
        tenengrad_score,
        highlight_clipping_pct,
        shadow_clipping_pct,
    }
}

fn compute_clipping_percentages(rgb: &RgbImage) -> (f64, f64) {
    let total_pixels = (rgb.width() as u64).saturating_mul(rgb.height() as u64);
    if total_pixels == 0 {
        return (0.0, 0.0);
    }

    let mut highlight_count: u64 = 0;
    let mut shadow_count: u64 = 0;

    for pixel in rgb.pixels() {
        let [r, g, b] = pixel.0;
        if r >= 250 && g >= 250 && b >= 250 {
            highlight_count += 1;
        }
        if r <= 5 && g <= 5 && b <= 5 {
            shadow_count += 1;
        }
    }

    let total_f = total_pixels as f64;
    let highlight_pct = (highlight_count as f64 / total_f) * 100.0;
    let shadow_pct = (shadow_count as f64 / total_f) * 100.0;
    (highlight_pct, shadow_pct)
}

fn compute_sharpness_metrics(rgb: &RgbImage) -> (f64, f64) {
    let w = rgb.width();
    let h = rgb.height();
    if w == 0 || h == 0 {
        return (0.0, 0.0);
    }

    let max_edge = w.max(h);
    let working: Cow<'_, RgbImage> = if max_edge > MAX_SHARPNESS_EDGE {
        let scale = MAX_SHARPNESS_EDGE as f64 / max_edge as f64;
        let target_w = ((w as f64 * scale).round() as u32).max(1);
        let target_h = ((h as f64 * scale).round() as u32).max(1);
        Cow::Owned(imageops::resize(
            rgb,
            target_w,
            target_h,
            FilterType::Triangle,
        ))
    } else {
        Cow::Borrowed(rgb)
    };

    let sw = working.width() as usize;
    let sh = working.height() as usize;
    if sw < 3 || sh < 3 {
        return (0.0, 0.0);
    }

    let mut gray = Vec::with_capacity(sw * sh);
    for pixel in working.pixels() {
        let [r, g, b] = pixel.0;
        let luma = 0.299 * (r as f64) + 0.587 * (g as f64) + 0.114 * (b as f64);
        gray.push(luma);
    }

    let interior_count = ((sw - 2) * (sh - 2)) as f64;
    let mut sum_lap = 0.0f64;
    let mut sum_lap_sq = 0.0f64;
    let mut sum_tenengrad = 0.0f64;

    for y in 1..(sh - 1) {
        let row_prev = (y - 1) * sw;
        let row_curr = y * sw;
        let row_next = (y + 1) * sw;

        for x in 1..(sw - 1) {
            let tl = gray[row_prev + x - 1];
            let tc = gray[row_prev + x];
            let tr = gray[row_prev + x + 1];

            let ml = gray[row_curr + x - 1];
            let mc = gray[row_curr + x];
            let mr = gray[row_curr + x + 1];

            let bl = gray[row_next + x - 1];
            let bc = gray[row_next + x];
            let br = gray[row_next + x + 1];

            // 4-neighbor Laplacian: [0, 1, 0; 1, -4, 1; 0, 1, 0]
            let lap = tc + bc + ml + mr - 4.0 * mc;
            sum_lap += lap;
            sum_lap_sq += lap * lap;

            // Sobel Gx, Gy
            let gx = (tr + 2.0 * mr + br) - (tl + 2.0 * ml + bl);
            let gy = (bl + 2.0 * bc + br) - (tl + 2.0 * tc + tr);
            sum_tenengrad += gx * gx + gy * gy;
        }
    }

    let mean_lap = sum_lap / interior_count;
    let mean_lap_sq = sum_lap_sq / interior_count;
    let laplacian_variance = (mean_lap_sq - mean_lap * mean_lap).max(0.0);
    let tenengrad_score = sum_tenengrad / interior_count;

    (laplacian_variance, tenengrad_score)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::{
        blurred_flat_pixel, box_blur_rgb, build_synthetic_jpeg, clipping_test_pixel,
        generate_rgb_buffer, sharp_checkerboard_pixel,
    };
    use image::Rgb;

    fn rgb_from_fn<F>(width: u32, height: u32, mut f: F) -> RgbImage
    where
        F: FnMut(u32, u32) -> [u8; 3],
    {
        RgbImage::from_fn(width, height, |x, y| Rgb(f(x, y)))
    }

    #[test]
    fn sharp_checkerboard_beats_blurred_pattern() {
        let sharp_buf = generate_rgb_buffer(128, 128, sharp_checkerboard_pixel(4));
        let box_blurred_buf = box_blur_rgb(128, 128, &sharp_buf, 3);

        let sharp_img = RgbImage::from_fn(128, 128, |x, y| {
            let idx = ((y * 128 + x) * 3) as usize;
            Rgb([sharp_buf[idx], sharp_buf[idx + 1], sharp_buf[idx + 2]])
        });
        let box_blurred_img = RgbImage::from_fn(128, 128, |x, y| {
            let idx = ((y * 128 + x) * 3) as usize;
            Rgb([
                box_blurred_buf[idx],
                box_blurred_buf[idx + 1],
                box_blurred_buf[idx + 2],
            ])
        });
        let flat_blurred_img = rgb_from_fn(128, 128, blurred_flat_pixel());

        let sharp_metrics = compute_metrics(&sharp_img);
        let box_blurred_metrics = compute_metrics(&box_blurred_img);
        let flat_blurred_metrics = compute_metrics(&flat_blurred_img);

        assert!(
            sharp_metrics.sharpness_score > box_blurred_metrics.sharpness_score,
            "expected sharp ({}) > box_blurred ({})",
            sharp_metrics.sharpness_score,
            box_blurred_metrics.sharpness_score
        );
        assert!(
            sharp_metrics.tenengrad_score > box_blurred_metrics.tenengrad_score,
            "expected sharp tenengrad ({}) > box_blurred tenengrad ({})",
            sharp_metrics.tenengrad_score,
            box_blurred_metrics.tenengrad_score
        );
        assert!(
            sharp_metrics.sharpness_score > flat_blurred_metrics.sharpness_score,
            "expected sharp ({}) > flat_blurred ({})",
            sharp_metrics.sharpness_score,
            flat_blurred_metrics.sharpness_score
        );
        assert!(
            sharp_metrics.tenengrad_score > flat_blurred_metrics.tenengrad_score,
            "expected sharp tenengrad ({}) > flat_blurred tenengrad ({})",
            sharp_metrics.tenengrad_score,
            flat_blurred_metrics.tenengrad_score
        );
        assert_eq!(
            sharp_metrics.sharpness_score,
            sharp_metrics.laplacian_variance
        );
    }

    #[test]
    fn clipping_percentages_match_known_pattern_raw_and_jpeg_roundtrip() {
        let w = 64;
        let h = 64;

        // Raw buffer check
        let raw_img = rgb_from_fn(w, h, clipping_test_pixel(w, h));
        let raw_metrics = compute_metrics(&raw_img);
        assert!(
            (raw_metrics.highlight_clipping_pct - 50.0).abs() < 0.001,
            "expected 50% highlight clipping on raw buffer, got {}",
            raw_metrics.highlight_clipping_pct
        );
        assert!(
            (raw_metrics.shadow_clipping_pct - 25.0).abs() < 0.001,
            "expected 25% shadow clipping on raw buffer, got {}",
            raw_metrics.shadow_clipping_pct
        );

        // High-quality JPEG round-trip check
        let jpeg_bytes = build_synthetic_jpeg(w, h, clipping_test_pixel(w, h), None);
        let decoded = image::load_from_memory(&jpeg_bytes)
            .expect("clipping JPEG should decode")
            .to_rgb8();
        let jpeg_metrics = compute_metrics(&decoded);
        assert!(
            (jpeg_metrics.highlight_clipping_pct - 50.0).abs() < 0.1,
            "expected ~50% highlight clipping after JPEG roundtrip, got {}",
            jpeg_metrics.highlight_clipping_pct
        );
        assert!(
            (jpeg_metrics.shadow_clipping_pct - 25.0).abs() < 0.1,
            "expected ~25% shadow clipping after JPEG roundtrip, got {}",
            jpeg_metrics.shadow_clipping_pct
        );
    }

    #[test]
    fn downscales_large_images_without_panic_and_handles_tiny_images() {
        let large = rgb_from_fn(1400, 700, sharp_checkerboard_pixel(8));
        let large_metrics = compute_metrics(&large);
        assert!(large_metrics.sharpness_score > 0.0);
        assert!(large_metrics.tenengrad_score > 0.0);

        let tiny = rgb_from_fn(2, 2, |_, _| [255, 255, 255]);
        let tiny_metrics = compute_metrics(&tiny);
        assert_eq!(tiny_metrics.sharpness_score, 0.0);
        assert_eq!(tiny_metrics.tenengrad_score, 0.0);
        assert_eq!(tiny_metrics.highlight_clipping_pct, 100.0);
        assert_eq!(tiny_metrics.shadow_clipping_pct, 0.0);

        let empty = RgbImage::new(0, 0);
        let empty_metrics = compute_metrics(&empty);
        assert_eq!(empty_metrics.sharpness_score, 0.0);
        assert_eq!(empty_metrics.highlight_clipping_pct, 0.0);
        assert_eq!(empty_metrics.shadow_clipping_pct, 0.0);
    }
}
