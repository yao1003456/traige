use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use image::codecs::jpeg::JpegEncoder;
use rayon::prelude::*;
use tempfile::NamedTempFile;

use crate::catalog::CatalogRepository;
use crate::edit_recipe::{apply_full_recipe_image, EditRecipe};
use crate::error::TriageError;
use crate::export::decode_fullres_source_rgb;
use crate::ingest::heic::HeicDecoder;
use crate::models::{
    normalize_path_str, BatchExportJpegReport, BatchExportJpegRequest, PhotoItem,
};
use crate::preview::resize_max_edge;

pub const DEFAULT_BATCH_JPEG_QUALITY: u8 = 92;

pub fn batch_export_jpeg(
    repo: &CatalogRepository,
    heic_decoder: &Arc<dyn HeicDecoder>,
    req: &BatchExportJpegRequest,
) -> Result<BatchExportJpegReport, TriageError> {
    let trimmed_dir = req.output_dir.trim();
    if trimmed_dir.is_empty() {
        return Err(TriageError::InvalidInput(
            "outputDir cannot be empty".to_string(),
        ));
    }

    let out_dir = PathBuf::from(trimmed_dir);
    fs::create_dir_all(&out_dir)?;

    let quality = req.quality.unwrap_or(DEFAULT_BATCH_JPEG_QUALITY).clamp(1, 100);
    let max_edge = req.max_edge.filter(|&e| e > 0);

    let all_items = repo.list_all_items()?;
    let id_filter: Option<HashSet<String>> = req
        .photo_ids
        .as_ref()
        .filter(|ids| !ids.is_empty())
        .map(|ids| ids.iter().cloned().collect());

    let mut targets: Vec<PhotoItem> = Vec::new();
    let mut skipped_count = 0usize;

    if let Some(ref ids) = id_filter {
        let mut found_ids = HashSet::new();
        for item in all_items {
            if ids.contains(&item.asset.id) {
                found_ids.insert(item.asset.id.clone());
                targets.push(item);
            }
        }
        skipped_count = ids.len().saturating_sub(found_ids.len());
    } else {
        targets = all_items;
    }

    let mut used_paths = HashSet::new();
    let mut tasks: Vec<(PhotoItem, PathBuf)> = Vec::with_capacity(targets.len());
    for item in targets {
        let primary = Path::new(&item.asset.primary_path);
        let stem = primary
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("photo");
        let mut dest = out_dir.join(format!("{stem}.jpg"));
        let key = normalize_path_str(&dest).to_ascii_lowercase();
        if !used_paths.insert(key) {
            let short_id = &item.asset.id[..item.asset.id.len().min(8)];
            dest = out_dir.join(format!("{stem}_{short_id}.jpg"));
            used_paths.insert(normalize_path_str(&dest).to_ascii_lowercase());
        }
        tasks.push((item, dest));
    }

    let results: Vec<Result<String, String>> = tasks
        .into_par_iter()
        .map(|(item, dest_path)| {
            let rgb = decode_fullres_source_rgb(&item.asset, heic_decoder.as_ref())
                .map_err(|err| format!("{}: {}", item.asset.primary_path, err))?;

            let recipe = item
                .edit_recipe
                .unwrap_or_else(EditRecipe::default)
                .sanitized();
            let processed = apply_full_recipe_image(&rgb, &recipe);
            let final_img = match max_edge {
                Some(edge) => resize_max_edge(&processed, edge),
                None => processed,
            };

            let mut encoded = Vec::new();
            let mut encoder = JpegEncoder::new_with_quality(&mut encoded, quality);
            encoder
                .encode_image(&final_img)
                .map_err(|err| format!("{}: {}", item.asset.primary_path, err))?;

            let mut temp = NamedTempFile::new_in(&out_dir)
                .map_err(|err| format!("{}: {}", item.asset.primary_path, err))?;
            temp.write_all(&encoded)
                .map_err(|err| format!("{}: {}", item.asset.primary_path, err))?;
            temp.flush()
                .map_err(|err| format!("{}: {}", item.asset.primary_path, err))?;
            temp.as_file()
                .sync_all()
                .map_err(|err| format!("{}: {}", item.asset.primary_path, err))?;
            temp.persist(&dest_path)
                .map_err(|err| format!("{}: {}", item.asset.primary_path, err.error))?;

            Ok(normalize_path_str(&dest_path))
        })
        .collect();

    let mut written_paths = Vec::new();
    let mut errors = Vec::new();
    for res in results {
        match res {
            Ok(p) => written_paths.push(p),
            Err(e) => errors.push(e),
        }
    }

    Ok(BatchExportJpegReport {
        exported_count: written_paths.len(),
        skipped_count,
        written_paths,
        errors,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit_recipe::CropSettings;
    use crate::ingest::heic::MissingCodecHeicDecoder;
    use crate::models::{
        build_stem_key, compute_photo_id, CaptureFormat, ColorLabel, PairStatus, PhotoAsset,
        PickFlag, PreviewStatus,
    };
    use crate::test_fixtures::{build_synthetic_arw, build_synthetic_jpeg, ExifFixtureOptions};
    use tempfile::tempdir;

    #[test]
    fn batch_export_jpeg_applies_crop_grade_and_max_edge() {
        let dir = tempdir().unwrap();
        let out_dir = dir.path().join("export_jpgs");
        let arw_path = dir.path().join("DSC0100.ARW");

        let opts = ExifFixtureOptions::sony_a6700("2025:06:15 11:00:00", None);
        // 80x40 image: left half red, right half blue
        let jpg_bytes = build_synthetic_jpeg(
            80,
            40,
            |x, _| if x < 40 { [210, 40, 40] } else { [40, 40, 210] },
            Some(&opts),
        );
        let arw_bytes = build_synthetic_arw(&jpg_bytes, &opts);
        fs::write(&arw_path, arw_bytes).unwrap();

        let stem_key = build_stem_key(dir.path(), "DSC0100");
        let asset = PhotoAsset {
            id: compute_photo_id(&stem_key),
            stem_key,
            file_name: "DSC0100.ARW".to_string(),
            primary_path: normalize_path_str(&arw_path),
            raw_path: Some(normalize_path_str(&arw_path)),
            raster_path: None,
            raw_format: Some(CaptureFormat::Arw),
            raster_format: None,
            pair_status: PairStatus::RawOnly,
            camera_make: Some("SONY".to_string()),
            camera_model: Some("ILCE-6700".to_string()),
            capture_time_ms: None,
            capture_time_iso: None,
            width: Some(80),
            height: Some(40),
            orientation: 1,
            iso: None,
            shutter_speed: None,
            aperture: None,
            focal_length_mm: None,
            thumb_path: None,
            preview_path: None,
            preview_status: PreviewStatus::Ready,
            preview_note: None,
            pick_flag: PickFlag::Pick,
            rating: 5,
            color_label: ColorLabel::None,
            xmp_synced_at_ms: None,
            file_size_bytes: 100,
            modified_time_ms: 100,
            imported_at_ms: 100,
        };

        let repo = CatalogRepository::open_in_memory().unwrap();
        repo.upsert_assets(&[asset.clone()]).unwrap();

        // Crop right half (blue region -> 40x40) and boost contrast + saturation
        let mut recipe = EditRecipe::default();
        recipe.crop = CropSettings {
            top: 0.0,
            left: 0.5,
            bottom: 1.0,
            right: 1.0,
            angle: 0.0,
            aspect_ratio: Some("1:1".to_string()),
        };
        recipe.contrast = 20.0;
        recipe.saturation = 15.0;
        repo.upsert_edit_recipe(&asset.id, &recipe).unwrap();

        let decoder: Arc<dyn HeicDecoder> = Arc::new(MissingCodecHeicDecoder);
        let report = batch_export_jpeg(
            &repo,
            &decoder,
            &BatchExportJpegRequest {
                photo_ids: Some(vec![asset.id.clone()]),
                output_dir: normalize_path_str(&out_dir),
                quality: Some(90),
                max_edge: Some(32),
            },
        )
        .unwrap();

        assert_eq!(report.exported_count, 1);
        assert_eq!(report.skipped_count, 0);
        assert!(report.errors.is_empty());

        let exported_path = out_dir.join("DSC0100.jpg");
        assert!(exported_path.exists());
        let decoded = image::open(&exported_path).unwrap().to_rgb8();
        // Cropped 40x40 downscaled to max_edge 32 -> 32x32
        assert_eq!(decoded.dimensions(), (32, 32));
        let center_px = decoded.get_pixel(16, 16).0;
        assert!(
            center_px[2] > center_px[0] + 80,
            "expected cropped blue region, got {center_px:?}"
        );
    }
}
