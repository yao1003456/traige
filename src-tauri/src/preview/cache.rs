use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use image::codecs::jpeg::JpegEncoder;
use image::imageops::{resize, FilterType};
use image::RgbImage;
use rayon::prelude::*;
use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;

use crate::analysis::{self, ImageMetrics};
use crate::error::TriageError;
use crate::ingest::heic::HeicDecoder;
use crate::ingest::tiff_exif::EmbeddedJpegRange;
use crate::models::{normalize_path_str, PhotoAsset, PreviewStatus};
use crate::preview::extractor::{
    extract_source_rgb, extract_source_rgb_with_hint, PreviewExtractError,
};

pub const THUMB_MAX_EDGE: u32 = 320;
pub const THUMB_JPEG_QUALITY: u8 = 82;
pub const PREVIEW_MAX_EDGE: u32 = 1600;
pub const PREVIEW_JPEG_QUALITY: u8 = 88;

#[derive(Debug, Clone)]
pub struct CachedPreviewItem {
    pub asset: PhotoAsset,
    pub source_rgb: Option<RgbImage>,
}

#[derive(Debug, Clone)]
pub struct PreviewCacheReport {
    pub items: Vec<CachedPreviewItem>,
    pub missing_codec_count: usize,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct StreamedPreviewItem {
    pub asset: PhotoAsset,
    pub metrics: Option<ImageMetrics>,
}

#[derive(Debug, Clone)]
pub struct StreamingCacheReport {
    pub items: Vec<StreamedPreviewItem>,
    pub missing_codec_count: usize,
    pub warnings: Vec<String>,
}

/// Memory-bounded streaming preview cache + per-photo local analysis.
///
/// Key optimizations for large SD card / RAW shoots:
/// 1. Uses pre-scanned `embedded_jpegs` hints to seek straight to the embedded JPEG bytes.
/// 2. Two-stage downscale: 26MP -> 1600px preview -> 320px thumb (~10x faster than resizing 26MP twice).
/// 3. Computes `ImageMetrics` while the decoded buffer is hot in cache and drops `RgbImage`
///    immediately per worker so peak RAM stays flat across thousands of photos.
pub fn generate_preview_cache_streaming(
    assets: Vec<PhotoAsset>,
    embedded_jpegs: &HashMap<String, EmbeddedJpegRange>,
    already_analyzed_ids: &HashSet<String>,
    run_analysis: bool,
    cache_root: &Path,
    heic_decoder: Arc<dyn HeicDecoder>,
    on_progress: Option<&(dyn Fn(usize, usize, Option<&str>) + Send + Sync)>,
) -> Result<StreamingCacheReport, TriageError> {
    let thumbs_dir = cache_root.join("thumbs");
    let previews_dir = cache_root.join("previews");
    fs::create_dir_all(&thumbs_dir)?;
    fs::create_dir_all(&previews_dir)?;

    let total = assets.len();
    let completed = AtomicUsize::new(0);

    struct StreamOutcome {
        item: StreamedPreviewItem,
        missing_codec: bool,
        warning: Option<String>,
    }

    let outcomes: Vec<StreamOutcome> = assets
        .into_par_iter()
        .map(|mut asset| {
            let hash8 = compute_source_hash8(&asset);
            let thumb_file = thumbs_dir.join(format!("{}_{}.jpg", asset.id, hash8));
            let preview_file = previews_dir.join(format!("{}_{}.jpg", asset.id, hash8));

            let outcome = if thumb_file.exists() && preview_file.exists() {
                asset.thumb_path = Some(normalize_path_str(&thumb_file));
                asset.preview_path = Some(normalize_path_str(&preview_file));
                asset.preview_status = PreviewStatus::Ready;
                asset.preview_note = None;

                let mut warning = None;
                let metrics = if run_analysis && !already_analyzed_ids.contains(&asset.id) {
                    match image::open(&preview_file) {
                        Ok(img) => Some(analysis::compute_metrics(&img.to_rgb8())),
                        Err(err) => {
                            warning = Some(format!(
                                "Failed opening cached preview '{}' for analysis: {err}",
                                preview_file.display()
                            ));
                            None
                        }
                    }
                } else {
                    None
                };

                StreamOutcome {
                    item: StreamedPreviewItem { asset, metrics },
                    missing_codec: false,
                    warning,
                }
            } else {
                let hint = embedded_jpegs.get(&asset.id).copied();
                match extract_source_rgb_with_hint(&asset, heic_decoder.as_ref(), hint) {
                    Ok(rgb) => {
                        if asset.width.is_none() {
                            asset.width = Some(rgb.width());
                        }
                        if asset.height.is_none() {
                            asset.height = Some(rgb.height());
                        }

                        // Compute metrics while decoded buffer is hot, then resize once to 1600px
                        // and derive 320px thumbnail from the 1600px preview.
                        let metrics = if run_analysis {
                            Some(analysis::compute_metrics(&rgb))
                        } else {
                            None
                        };

                        let preview_rgb = resize_max_edge(&rgb, PREVIEW_MAX_EDGE);
                        drop(rgb);

                        if let Err(err) =
                            write_jpeg_if_missing(&preview_rgb, &preview_file, PREVIEW_JPEG_QUALITY)
                        {
                            let msg = format!(
                                "Failed writing preview for '{}': {err}",
                                asset.file_name
                            );
                            asset.preview_status = PreviewStatus::Error;
                            asset.preview_note = Some(msg.clone());
                            StreamOutcome {
                                item: StreamedPreviewItem { asset, metrics },
                                missing_codec: false,
                                warning: Some(msg),
                            }
                        } else if let Err(err) = write_resized_jpeg_if_missing(
                            &preview_rgb,
                            &thumb_file,
                            THUMB_MAX_EDGE,
                            THUMB_JPEG_QUALITY,
                        ) {
                            let msg = format!(
                                "Failed writing thumbnail for '{}': {err}",
                                asset.file_name
                            );
                            asset.preview_status = PreviewStatus::Error;
                            asset.preview_note = Some(msg.clone());
                            StreamOutcome {
                                item: StreamedPreviewItem { asset, metrics },
                                missing_codec: false,
                                warning: Some(msg),
                            }
                        } else {
                            asset.thumb_path = Some(normalize_path_str(&thumb_file));
                            asset.preview_path = Some(normalize_path_str(&preview_file));
                            asset.preview_status = PreviewStatus::Ready;
                            asset.preview_note = None;
                            StreamOutcome {
                                item: StreamedPreviewItem { asset, metrics },
                                missing_codec: false,
                                warning: None,
                            }
                        }
                    }
                    Err(PreviewExtractError::MissingCodec(msg)) => {
                        asset.thumb_path = None;
                        asset.preview_path = None;
                        asset.preview_status = PreviewStatus::MissingCodec;
                        asset.preview_note = Some(msg);
                        StreamOutcome {
                            item: StreamedPreviewItem {
                                asset,
                                metrics: None,
                            },
                            missing_codec: true,
                            warning: None,
                        }
                    }
                    Err(err) => {
                        let msg = format!(
                            "Preview extraction failed for '{}': {err}",
                            asset.file_name
                        );
                        asset.thumb_path = None;
                        asset.preview_path = None;
                        asset.preview_status = PreviewStatus::Error;
                        asset.preview_note = Some(msg.clone());
                        StreamOutcome {
                            item: StreamedPreviewItem {
                                asset,
                                metrics: None,
                            },
                            missing_codec: false,
                            warning: Some(msg),
                        }
                    }
                }
            };

            let done = completed.fetch_add(1, Ordering::Relaxed) + 1;
            if let Some(cb) = on_progress {
                if done == 1 || done == total || done % 4 == 0 {
                    cb(done, total, Some(&outcome.item.asset.file_name));
                }
            }

            outcome
        })
        .collect();

    let mut items = Vec::with_capacity(outcomes.len());
    let mut missing_codec_count = 0usize;
    let mut warnings = Vec::new();
    for out in outcomes {
        items.push(out.item);
        if out.missing_codec {
            missing_codec_count += 1;
        }
        if let Some(w) = out.warning {
            warnings.push(w);
        }
    }

    Ok(StreamingCacheReport {
        items,
        missing_codec_count,
        warnings,
    })
}

enum ItemOutcome {
    Ok {
        item: CachedPreviewItem,
        missing_codec: bool,
        warning: Option<String>,
    },
}

/// Generate cached 320px thumbnails and 1600px previews in parallel using `rayon`.
/// Skips regeneration when both cached JPEGs already exist on disk.
/// Returns updated `PhotoAsset`s alongside decoded source `RgbImage`s for immediate analysis.
pub fn generate_preview_cache(
    assets: Vec<PhotoAsset>,
    cache_root: &Path,
    heic_decoder: Arc<dyn HeicDecoder>,
) -> Result<PreviewCacheReport, TriageError> {
    let thumbs_dir = cache_root.join("thumbs");
    let previews_dir = cache_root.join("previews");
    fs::create_dir_all(&thumbs_dir)?;
    fs::create_dir_all(&previews_dir)?;

    let outcomes: Vec<ItemOutcome> = assets
        .into_par_iter()
        .map(|mut asset| {
            let hash8 = compute_source_hash8(&asset);
            let thumb_file = thumbs_dir.join(format!("{}_{}.jpg", asset.id, hash8));
            let preview_file = previews_dir.join(format!("{}_{}.jpg", asset.id, hash8));

            if thumb_file.exists() && preview_file.exists() {
                asset.thumb_path = Some(normalize_path_str(&thumb_file));
                asset.preview_path = Some(normalize_path_str(&preview_file));
                asset.preview_status = PreviewStatus::Ready;
                asset.preview_note = None;
                return ItemOutcome::Ok {
                    item: CachedPreviewItem {
                        asset,
                        source_rgb: None,
                    },
                    missing_codec: false,
                    warning: None,
                };
            }

            match extract_source_rgb(&asset, heic_decoder.as_ref()) {
                Ok(rgb) => {
                    if asset.width.is_none() {
                        asset.width = Some(rgb.width());
                    }
                    if asset.height.is_none() {
                        asset.height = Some(rgb.height());
                    }

                    if let Err(err) = write_resized_jpeg_if_missing(
                        &rgb,
                        &thumb_file,
                        THUMB_MAX_EDGE,
                        THUMB_JPEG_QUALITY,
                    ) {
                        let msg = format!(
                            "Failed writing thumbnail for '{}': {err}",
                            asset.file_name
                        );
                        asset.preview_status = PreviewStatus::Error;
                        asset.preview_note = Some(msg.clone());
                        return ItemOutcome::Ok {
                            item: CachedPreviewItem {
                                asset,
                                source_rgb: Some(rgb),
                            },
                            missing_codec: false,
                            warning: Some(msg),
                        };
                    }

                    if let Err(err) = write_resized_jpeg_if_missing(
                        &rgb,
                        &preview_file,
                        PREVIEW_MAX_EDGE,
                        PREVIEW_JPEG_QUALITY,
                    ) {
                        let msg =
                            format!("Failed writing preview for '{}': {err}", asset.file_name);
                        asset.preview_status = PreviewStatus::Error;
                        asset.preview_note = Some(msg.clone());
                        return ItemOutcome::Ok {
                            item: CachedPreviewItem {
                                asset,
                                source_rgb: Some(rgb),
                            },
                            missing_codec: false,
                            warning: Some(msg),
                        };
                    }

                    asset.thumb_path = Some(normalize_path_str(&thumb_file));
                    asset.preview_path = Some(normalize_path_str(&preview_file));
                    asset.preview_status = PreviewStatus::Ready;
                    asset.preview_note = None;

                    ItemOutcome::Ok {
                        item: CachedPreviewItem {
                            asset,
                            source_rgb: Some(rgb),
                        },
                        missing_codec: false,
                        warning: None,
                    }
                }
                Err(PreviewExtractError::MissingCodec(msg)) => {
                    asset.thumb_path = None;
                    asset.preview_path = None;
                    asset.preview_status = PreviewStatus::MissingCodec;
                    asset.preview_note = Some(msg);
                    ItemOutcome::Ok {
                        item: CachedPreviewItem {
                            asset,
                            source_rgb: None,
                        },
                        missing_codec: true,
                        warning: None,
                    }
                }
                Err(err) => {
                    let msg = format!(
                        "Preview extraction failed for '{}': {err}",
                        asset.file_name
                    );
                    asset.thumb_path = None;
                    asset.preview_path = None;
                    asset.preview_status = PreviewStatus::Error;
                    asset.preview_note = Some(msg.clone());
                    ItemOutcome::Ok {
                        item: CachedPreviewItem {
                            asset,
                            source_rgb: None,
                        },
                        missing_codec: false,
                        warning: Some(msg),
                    }
                }
            }
        })
        .collect();

    let mut items = Vec::with_capacity(outcomes.len());
    let mut missing_codec_count = 0usize;
    let mut warnings = Vec::new();

    for outcome in outcomes {
        match outcome {
            ItemOutcome::Ok {
                item,
                missing_codec,
                warning,
            } => {
                items.push(item);
                if missing_codec {
                    missing_codec_count += 1;
                }
                if let Some(w) = warning {
                    warnings.push(w);
                }
            }
        }
    }

    Ok(PreviewCacheReport {
        items,
        missing_codec_count,
        warnings,
    })
}

pub fn compute_source_hash8(asset: &PhotoAsset) -> String {
    let key = format!(
        "{}|{}|{}",
        asset.primary_path, asset.file_size_bytes, asset.modified_time_ms
    );
    let digest = Sha256::digest(key.as_bytes());
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(8);
    for &b in &digest[..4] {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

pub fn resize_max_edge(img: &RgbImage, max_edge: u32) -> RgbImage {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 || (w <= max_edge && h <= max_edge) {
        return img.clone();
    }
    let (new_w, new_h) = if w >= h {
        let nh = ((h as f64 * max_edge as f64) / w as f64).round().max(1.0) as u32;
        (max_edge, nh)
    } else {
        let nw = ((w as f64 * max_edge as f64) / h as f64).round().max(1.0) as u32;
        (nw, max_edge)
    };
    resize(img, new_w, new_h, FilterType::Triangle)
}

fn write_jpeg_if_missing(
    img: &RgbImage,
    target_path: &PathBuf,
    quality: u8,
) -> Result<(), TriageError> {
    if target_path.exists() {
        return Ok(());
    }
    let mut encoded = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut encoded, quality);
    encoder.encode_image(img)?;

    let parent = target_path
        .parent()
        .ok_or_else(|| TriageError::Internal("cache target missing parent dir".into()))?;
    let mut tmp = NamedTempFile::new_in(parent)?;
    tmp.write_all(&encoded)?;
    tmp.flush()?;
    tmp.persist(target_path).map_err(|e| TriageError::Io(e.error))?;
    Ok(())
}

fn write_resized_jpeg_if_missing(
    source_rgb: &RgbImage,
    target_path: &PathBuf,
    max_edge: u32,
    quality: u8,
) -> Result<(), TriageError> {
    if target_path.exists() {
        return Ok(());
    }
    let resized = resize_max_edge(source_rgb, max_edge);
    write_jpeg_if_missing(&resized, target_path, quality)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ingest::heic::MissingCodecHeicDecoder;
    use crate::ingest::scanner::scan_folder;
    use crate::test_fixtures::{
        build_synthetic_arw, build_synthetic_heic_stub, build_synthetic_jpeg,
        sharp_checkerboard_pixel, ExifFixtureOptions,
    };
    use tempfile::tempdir;

    #[test]
    fn generates_parallel_thumbs_and_previews_and_skips_when_cached() {
        let src_dir = tempdir().unwrap();
        let cache_dir = tempdir().unwrap();

        let opts = ExifFixtureOptions::sony_a6700("2025:06:15 12:00:00", Some("000"));
        let large_jpg =
            build_synthetic_jpeg(640, 480, sharp_checkerboard_pixel(8), Some(&opts));
        let arw = build_synthetic_arw(&large_jpg, &opts);
        fs::write(src_dir.path().join("DSC0001.ARW"), &arw).unwrap();
        fs::write(src_dir.path().join("IMG_0002.JPG"), &large_jpg).unwrap();
        fs::write(
            src_dir.path().join("IMG_0003.HEIC"),
            build_synthetic_heic_stub(),
        )
        .unwrap();

        let scan = scan_folder(src_dir.path(), false, None).unwrap();
        assert_eq!(scan.assets.len(), 3);

        let decoder: Arc<dyn HeicDecoder> = Arc::new(MissingCodecHeicDecoder);
        let report =
            generate_preview_cache(scan.assets.clone(), cache_dir.path(), Arc::clone(&decoder))
                .unwrap();

        assert_eq!(report.missing_codec_count, 1);
        assert_eq!(report.items.len(), 3);

        let mut ready_thumb_path = None;
        let mut ready_preview_path = None;

        for item in &report.items {
            if item.asset.file_name.ends_with(".HEIC") {
                assert_eq!(item.asset.preview_status, PreviewStatus::MissingCodec);
                assert!(item.asset.preview_note.is_some());
                assert!(item.asset.thumb_path.is_none());
                assert!(item.source_rgb.is_none());
            } else {
                assert_eq!(item.asset.preview_status, PreviewStatus::Ready);
                let tp = item.asset.thumb_path.as_ref().unwrap();
                let pp = item.asset.preview_path.as_ref().unwrap();
                assert!(!tp.starts_with(r"\\?\"));
                assert!(!pp.starts_with(r"\\?\"));
                assert!(Path::new(tp).exists());
                assert!(Path::new(pp).exists());

                let thumb_img = image::open(tp).unwrap();
                assert_eq!(thumb_img.width(), 320);
                assert_eq!(thumb_img.height(), 240);

                let prev_img = image::open(pp).unwrap();
                assert_eq!(prev_img.width(), 640);
                assert_eq!(prev_img.height(), 480);

                assert!(item.source_rgb.is_some());
                ready_thumb_path = Some(tp.clone());
                ready_preview_path = Some(pp.clone());
            }
        }

        // Write sentinel bytes to cached files and re-run to verify skip-if-exists behavior
        let tp = ready_thumb_path.unwrap();
        let pp = ready_preview_path.unwrap();
        fs::write(&tp, b"SENTINEL_THUMB").unwrap();
        fs::write(&pp, b"SENTINEL_PREVIEW").unwrap();

        let report2 = generate_preview_cache(scan.assets, cache_dir.path(), decoder).unwrap();
        assert_eq!(report2.missing_codec_count, 1);
        assert_eq!(fs::read(&tp).unwrap(), b"SENTINEL_THUMB");
        assert_eq!(fs::read(&pp).unwrap(), b"SENTINEL_PREVIEW");
    }
}
