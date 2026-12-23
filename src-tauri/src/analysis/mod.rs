pub mod ai_provider;
pub mod burst;
pub mod gemini;
pub mod metrics;
pub mod ollama;
pub mod phash;

use std::path::PathBuf;

use image::RgbImage;
use rayon::prelude::*;

pub use ai_provider::{
    AiBatchEvaluationRequest, AiBatchEvaluationResult, AiEvaluationRequest, AiEvaluationResult,
    AiMetadataSummary, AiMoodProposal, AiMoodRequest, AiMoodResponse, AiProvider, AiTokenUsage,
    NoopAiProvider,
};
pub use burst::{
    group_bursts, BurstAssignment, BurstCandidate, BurstGroupingOutput, BURST_MAX_ANCHOR_HAMMING,
    BURST_MAX_GAP_MS, BURST_MAX_PREV_HAMMING,
};
pub use gemini::{
    mask_api_key, GeminiConfig, GeminiHttpTransport, GeminiProvider, HttpResponse,
    WinHttpTransport, DEFAULT_AI_MAX_IMAGE_EDGE, DEFAULT_GEMINI_MODEL,
};
pub use metrics::{compute_metrics, ImageMetrics};
pub use ollama::{
    OllamaConfig, OllamaProvider, DEFAULT_OLLAMA_ENDPOINT, DEFAULT_OLLAMA_MODEL,
};
pub use phash::{compute_dhash64, format_phash_hex, hamming_distance, parse_phash_hex};

use crate::error::TriageError;

/// Compute local pre-pass metrics in parallel across decoded RGB8 buffers.
pub fn compute_metrics_batch(items: &[(String, RgbImage)]) -> Vec<(String, ImageMetrics)> {
    items
        .par_iter()
        .map(|(photo_id, rgb)| (photo_id.clone(), compute_metrics(rgb)))
        .collect()
}

/// Decode and compute local pre-pass metrics in parallel for image file paths.
pub fn analyze_image_files_batch(
    items: &[(String, PathBuf)],
) -> Vec<(String, Result<ImageMetrics, TriageError>)> {
    items
        .par_iter()
        .map(|(photo_id, path)| {
            let result = image::open(path)
                .map_err(TriageError::Image)
                .map(|dyn_img| compute_metrics(&dyn_img.to_rgb8()));
            (photo_id.clone(), result)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::{build_synthetic_jpeg, sharp_checkerboard_pixel};
    use tempfile::tempdir;

    #[test]
    fn batch_helpers_compute_metrics_in_parallel() {
        let dir = tempdir().expect("tempdir");
        let jpg_path = dir.path().join("frame.jpg");
        let jpg_bytes = build_synthetic_jpeg(64, 64, sharp_checkerboard_pixel(4), None);
        std::fs::write(&jpg_path, &jpg_bytes).expect("write jpg");

        let rgb = image::load_from_memory(&jpg_bytes)
            .expect("decode")
            .to_rgb8();

        let mem_results = compute_metrics_batch(&[("p1".to_string(), rgb.clone())]);
        assert_eq!(mem_results.len(), 1);
        assert_eq!(mem_results[0].0, "p1");
        assert!(mem_results[0].1.sharpness_score > 0.0);

        let file_results = analyze_image_files_batch(&[
            ("p1".to_string(), jpg_path),
            ("missing".to_string(), dir.path().join("does_not_exist.jpg")),
        ]);
        assert_eq!(file_results.len(), 2);
        assert!(file_results[0].1.is_ok());
        assert!(file_results[1].1.is_err());
    }
}
