use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::UNIX_EPOCH;

use rayon::prelude::*;
use walkdir::WalkDir;

use crate::error::TriageError;
use crate::ingest::exiftool::{FallbackExifMetadata, MetadataFallback};
use crate::ingest::heic::parse_heic_container;
use crate::ingest::tiff_exif::{parse_exif_from_file, EmbeddedJpegRange, ParsedExif};
use crate::models::{
    build_stem_key, compute_photo_id, normalize_path_str, now_epoch_ms, CaptureFormat, ColorLabel,
    PairStatus, PhotoAsset, PickFlag, PreviewStatus,
};

#[derive(Debug, Clone)]
pub struct ScanResult {
    pub folder_path: String,
    pub total_discovered_files: usize,
    pub assets: Vec<PhotoAsset>,
    pub embedded_jpegs: HashMap<String, EmbeddedJpegRange>,
    pub paired_count: usize,
    pub standalone_raw_count: usize,
    pub standalone_raster_count: usize,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone)]
struct DiscoveredFile {
    normalized_path: String,
    path_buf: PathBuf,
    file_name: String,
    ext_display: String,
    format: CaptureFormat,
    rank: u8,
}

#[derive(Debug, Default)]
struct StemBucket {
    raw: Option<DiscoveredFile>,
    raster: Option<DiscoveredFile>,
}

pub fn scan_folder(
    folder_path: &Path,
    recursive: bool,
    metadata_fallback: Option<&dyn MetadataFallback>,
) -> Result<ScanResult, TriageError> {
    scan_folder_with_progress(folder_path, recursive, metadata_fallback, None)
}

pub fn scan_folder_with_progress(
    folder_path: &Path,
    recursive: bool,
    metadata_fallback: Option<&dyn MetadataFallback>,
    on_progress: Option<&(dyn Fn(usize, usize, Option<&str>) + Send + Sync)>,
) -> Result<ScanResult, TriageError> {
    if !folder_path.exists() {
        return Err(TriageError::NotFound(format!(
            "folder does not exist: {}",
            folder_path.display()
        )));
    }
    if !folder_path.is_dir() {
        return Err(TriageError::InvalidInput(format!(
            "path is not a directory: {}",
            folder_path.display()
        )));
    }

    let canon_root = fs::canonicalize(folder_path)?;
    let normalized_root = normalize_path_str(&canon_root);

    let max_depth = if recursive { usize::MAX } else { 1 };
    let mut entries: Vec<PathBuf> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();

    for entry in WalkDir::new(&canon_root).max_depth(max_depth).into_iter() {
        match entry {
            Ok(e) => {
                if e.file_type().is_file() {
                    entries.push(e.into_path());
                }
            }
            Err(err) => {
                warnings.push(format!("Skipped unreadable directory entry: {err}"));
            }
        }
    }
    entries.sort();

    let mut total_discovered_files = 0usize;
    let mut buckets: BTreeMap<String, StemBucket> = BTreeMap::new();

    for raw_entry in entries {
        let Some(ext_os) = raw_entry.extension() else {
            continue;
        };
        let ext_display = ext_os.to_string_lossy().into_owned();
        let ext_lower = ext_display.to_ascii_lowercase();

        // Explicitly ignore .xmp sidecars and unsupported extensions.
        let (format, rank) = match ext_lower.as_str() {
            "arw" => (CaptureFormat::Arw, 2u8),
            "dng" => (CaptureFormat::Dng, 1u8),
            "jpg" => (CaptureFormat::Jpg, 3u8),
            "jpeg" => (CaptureFormat::Jpg, 2u8),
            "heic" => (CaptureFormat::Heic, 1u8),
            _ => continue,
        };

        total_discovered_files += 1;

        let canon_file = match fs::canonicalize(&raw_entry) {
            Ok(p) => p,
            Err(err) => {
                warnings.push(format!(
                    "Failed to canonicalize '{}': {err}",
                    raw_entry.display()
                ));
                continue;
            }
        };
        let normalized_path = normalize_path_str(&canon_file);
        let norm_path_obj = Path::new(&normalized_path);

        let Some(stem) = norm_path_obj.file_stem().and_then(|s| s.to_str()) else {
            warnings.push(format!("Skipped file with invalid stem: {normalized_path}"));
            continue;
        };
        let Some(file_name) = norm_path_obj.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let parent_dir = norm_path_obj.parent().unwrap_or_else(|| Path::new(""));
        let stem_key = build_stem_key(parent_dir, stem);

        let candidate = DiscoveredFile {
            normalized_path: normalized_path.clone(),
            path_buf: PathBuf::from(&normalized_path),
            file_name: file_name.to_string(),
            ext_display,
            format,
            rank,
        };

        let bucket = buckets.entry(stem_key).or_default();
        if format.is_raw() {
            match &mut bucket.raw {
                None => bucket.raw = Some(candidate),
                Some(existing) => {
                    if candidate.rank > existing.rank {
                        warnings.push(format!(
                            "Duplicate RAW for stem '{}': preferred '{}' over '{}'",
                            stem, candidate.normalized_path, existing.normalized_path
                        ));
                        *existing = candidate;
                    } else {
                        warnings.push(format!(
                            "Duplicate RAW for stem '{}': kept '{}', ignored '{}'",
                            stem, existing.normalized_path, candidate.normalized_path
                        ));
                    }
                }
            }
        } else {
            match &mut bucket.raster {
                None => bucket.raster = Some(candidate),
                Some(existing) => {
                    if candidate.rank > existing.rank {
                        warnings.push(format!(
                            "Duplicate raster for stem '{}': preferred '{}' over '{}'",
                            stem, candidate.normalized_path, existing.normalized_path
                        ));
                        *existing = candidate;
                    } else {
                        warnings.push(format!(
                            "Duplicate raster for stem '{}': kept '{}', ignored '{}'",
                            stem, existing.normalized_path, candidate.normalized_path
                        ));
                    }
                }
            }
        }
    }

    let imported_at_ms = now_epoch_ms();
    let bucket_vec: Vec<(String, StemBucket)> = buckets.into_iter().collect();
    let total_buckets = bucket_vec.len();
    let scanned_counter = AtomicUsize::new(0);

    struct ScannedBucketOutput {
        asset: PhotoAsset,
        embedded_jpeg: Option<EmbeddedJpegRange>,
        pair_status: PairStatus,
        warnings: Vec<String>,
    }

    let bucket_outputs: Vec<Option<ScannedBucketOutput>> = bucket_vec
        .into_par_iter()
        .map(|(stem_key, bucket)| {
            let id = compute_photo_id(&stem_key);
            let (raw, raster) = (bucket.raw, bucket.raster);

            let (pair_status, primary_file, file_name) = match (&raw, &raster) {
                (Some(r), Some(j)) => (
                    PairStatus::Paired,
                    r,
                    format!("{} + .{}", r.file_name, j.ext_display),
                ),
                (Some(r), None) => (PairStatus::RawOnly, r, r.file_name.clone()),
                (None, Some(j)) => (PairStatus::RasterOnly, j, j.file_name.clone()),
                (None, None) => return None,
            };

            let mut local_warnings = Vec::new();
            let mut initial_preview_status = PreviewStatus::FallbackMetadataOnly;
            let mut initial_preview_note: Option<String> = None;

            if let Some(ref rst) = raster {
                if rst.format == CaptureFormat::Heic {
                    if let Err(err) = parse_heic_container(&rst.path_buf) {
                        local_warnings.push(format!(
                            "Invalid HEIC container '{}': {err}",
                            rst.normalized_path
                        ));
                        if raw.is_none() {
                            initial_preview_status = PreviewStatus::Error;
                            initial_preview_note = Some(err.to_string());
                        }
                    }
                }
            }

            let mut exif = extract_best_exif(raw.as_ref(), raster.as_ref(), &mut local_warnings);
            let embedded_jpeg = exif.embedded_jpeg;

            if exif_needs_fallback(&exif) {
                if let Some(fb) = metadata_fallback {
                    if fb.is_available() {
                        if let Some(fb_meta) = fb.extract_metadata(&primary_file.path_buf) {
                            merge_fallback_exif(&mut exif, fb_meta);
                        }
                    }
                }
            }

            let (file_size_bytes, modified_time_ms) = match fs::metadata(&primary_file.path_buf) {
                Ok(meta) => {
                    let mtime = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map(|d| d.as_millis() as i64)
                        .unwrap_or(0);
                    (meta.len(), mtime)
                }
                Err(err) => {
                    local_warnings.push(format!(
                        "Failed to stat '{}': {err}",
                        primary_file.normalized_path
                    ));
                    (0, 0)
                }
            };

            let done = scanned_counter.fetch_add(1, Ordering::Relaxed) + 1;
            if let Some(cb) = on_progress {
                if done == 1 || done == total_buckets || done % 10 == 0 {
                    cb(done, total_buckets, Some(&file_name));
                }
            }

            Some(ScannedBucketOutput {
                asset: PhotoAsset {
                    id,
                    stem_key,
                    file_name,
                    primary_path: primary_file.normalized_path.clone(),
                    raw_path: raw.as_ref().map(|r| r.normalized_path.clone()),
                    raster_path: raster.as_ref().map(|j| j.normalized_path.clone()),
                    raw_format: raw.as_ref().map(|r| r.format),
                    raster_format: raster.as_ref().map(|j| j.format),
                    pair_status,
                    camera_make: exif.camera_make,
                    camera_model: exif.camera_model,
                    capture_time_ms: exif.capture_time_ms,
                    capture_time_iso: exif.capture_time_iso,
                    width: exif.width,
                    height: exif.height,
                    orientation: exif.orientation,
                    iso: exif.iso,
                    shutter_speed: exif.shutter_speed,
                    aperture: exif.aperture,
                    focal_length_mm: exif.focal_length_mm,
                    thumb_path: None,
                    preview_path: None,
                    preview_status: initial_preview_status,
                    preview_note: initial_preview_note,
                    pick_flag: PickFlag::Unflagged,
                    rating: 0,
                    color_label: ColorLabel::None,
                    xmp_synced_at_ms: None,
                    file_size_bytes,
                    modified_time_ms,
                    imported_at_ms,
                },
                embedded_jpeg,
                pair_status,
                warnings: local_warnings,
            })
        })
        .collect();

    let mut assets = Vec::with_capacity(total_buckets);
    let mut embedded_jpegs = HashMap::new();
    let mut paired_count = 0usize;
    let mut standalone_raw_count = 0usize;
    let mut standalone_raster_count = 0usize;

    for out in bucket_outputs.into_iter().flatten() {
        match out.pair_status {
            PairStatus::Paired => paired_count += 1,
            PairStatus::RawOnly => standalone_raw_count += 1,
            PairStatus::RasterOnly => standalone_raster_count += 1,
        }
        if let Some(range) = out.embedded_jpeg {
            embedded_jpegs.insert(out.asset.id.clone(), range);
        }
        warnings.extend(out.warnings);
        assets.push(out.asset);
    }

    Ok(ScanResult {
        folder_path: normalized_root,
        total_discovered_files,
        assets,
        embedded_jpegs,
        paired_count,
        standalone_raw_count,
        standalone_raster_count,
        warnings,
    })
}

fn exif_is_complete(exif: &ParsedExif) -> bool {
    exif.camera_make.is_some()
        && exif.camera_model.is_some()
        && exif.capture_time_ms.is_some()
        && exif.width.is_some()
        && exif.height.is_some()
        && exif.iso.is_some()
        && exif.shutter_speed.is_some()
        && exif.aperture.is_some()
        && exif.focal_length_mm.is_some()
}

fn extract_best_exif(
    raw: Option<&DiscoveredFile>,
    raster: Option<&DiscoveredFile>,
    warnings: &mut Vec<String>,
) -> ParsedExif {
    let raw_exif = raw.and_then(|r| match parse_exif_from_file(&r.path_buf) {
        Ok(e) => Some(e),
        Err(err) => {
            warnings.push(format!(
                "Failed to parse EXIF from '{}': {err}",
                r.normalized_path
            ));
            None
        }
    });

    // Optimization: if the paired RAW already provided complete EXIF, skip opening the JPG
    // completely during folder scan (cuts SD card file opens in half!).
    if let Some(ref primary) = raw_exif {
        if exif_is_complete(primary) {
            return primary.clone();
        }
    }

    let raster_exif = raster.and_then(|rst| {
        if rst.format == CaptureFormat::Jpg {
            match parse_exif_from_file(&rst.path_buf) {
                Ok(e) => Some(e),
                Err(err) => {
                    warnings.push(format!(
                        "Failed to parse EXIF from '{}': {err}",
                        rst.normalized_path
                    ));
                    None
                }
            }
        } else {
            None
        }
    });

    match (raw_exif, raster_exif) {
        (Some(mut primary), Some(secondary)) => {
            if primary.camera_make.is_none() {
                primary.camera_make = secondary.camera_make;
            }
            if primary.camera_model.is_none() {
                primary.camera_model = secondary.camera_model;
            }
            if primary.capture_time_ms.is_none() {
                primary.capture_time_ms = secondary.capture_time_ms;
                primary.capture_time_iso = secondary.capture_time_iso;
            }
            if primary.width.is_none() {
                primary.width = secondary.width;
            }
            if primary.height.is_none() {
                primary.height = secondary.height;
            }
            if primary.orientation == 1 && secondary.orientation != 1 {
                primary.orientation = secondary.orientation;
            }
            if primary.iso.is_none() {
                primary.iso = secondary.iso;
            }
            if primary.shutter_speed.is_none() {
                primary.shutter_speed = secondary.shutter_speed;
            }
            if primary.aperture.is_none() {
                primary.aperture = secondary.aperture;
            }
            if primary.focal_length_mm.is_none() {
                primary.focal_length_mm = secondary.focal_length_mm;
            }
            primary
        }
        (Some(primary), None) => primary,
        (None, Some(secondary)) => secondary,
        (None, None) => ParsedExif::default(),
    }
}

fn exif_needs_fallback(exif: &ParsedExif) -> bool {
    exif.camera_model.is_none()
        || exif.capture_time_ms.is_none()
        || exif.width.is_none()
        || exif.height.is_none()
}

fn merge_fallback_exif(exif: &mut ParsedExif, fb: FallbackExifMetadata) {
    if exif.camera_make.is_none() {
        exif.camera_make = fb.camera_make;
    }
    if exif.camera_model.is_none() {
        exif.camera_model = fb.camera_model;
    }
    if exif.capture_time_ms.is_none() {
        exif.capture_time_ms = fb.capture_time_ms;
        exif.capture_time_iso = fb.capture_time_iso;
    }
    if exif.width.is_none() {
        exif.width = fb.width;
    }
    if exif.height.is_none() {
        exif.height = fb.height;
    }
    if exif.orientation == 1 {
        if let Some(o) = fb.orientation {
            exif.orientation = o;
        }
    }
    if exif.iso.is_none() {
        exif.iso = fb.iso;
    }
    if exif.shutter_speed.is_none() {
        exif.shutter_speed = fb.shutter_speed;
    }
    if exif.aperture.is_none() {
        exif.aperture = fb.aperture;
    }
    if exif.focal_length_mm.is_none() {
        exif.focal_length_mm = fb.focal_length_mm;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::{
        build_synthetic_arw, build_synthetic_dng, build_synthetic_heic_stub,
        build_synthetic_jpeg, sharp_checkerboard_pixel, write_realistic_folder_fixture,
        ExifFixtureOptions,
    };
    use tempfile::tempdir;

    #[test]
    fn scans_and_pairs_realistic_mixed_camera_folder_and_normalizes_paths() {
        let dir = tempdir().unwrap();
        let fixture = write_realistic_folder_fixture(dir.path()).unwrap();

        // Add .xmp and unknown files that must be ignored
        fs::write(dir.path().join("DSC0001.xmp"), b"<xmp/>").unwrap();
        fs::write(dir.path().join("README.txt"), b"ignore me").unwrap();

        let scan = scan_folder(dir.path(), true, None).unwrap();

        // 7 root items (DSC0001, S25_0001, S25_0002, SOLO_ARW, SOLO_DNG, SOLO_JPG, SOLO_HEIC)
        // + 4 in burst/ (BURST_001..003, SINGLETON_004) = 11 assets, 14 discovered files
        assert_eq!(scan.total_discovered_files, 14);
        assert_eq!(scan.assets.len(), 11);
        assert_eq!(scan.paired_count, 3);
        assert_eq!(scan.standalone_raw_count, 2);
        assert_eq!(scan.standalone_raster_count, 6);
        assert!(!scan.folder_path.starts_with(r"\\?\"));

        let find = |prefix: &str| {
            scan.assets
                .iter()
                .find(|a| a.file_name.starts_with(prefix))
                .expect("expected asset")
        };

        let sony = find("DSC0001");
        assert_eq!(sony.pair_status, PairStatus::Paired);
        assert_eq!(sony.raw_format, Some(CaptureFormat::Arw));
        assert_eq!(sony.raster_format, Some(CaptureFormat::Jpg));
        assert_eq!(sony.file_name, "DSC0001.ARW + .JPG");
        assert_eq!(sony.primary_path, sony.raw_path.clone().unwrap());
        assert!(!sony.primary_path.starts_with(r"\\?\"));
        assert_eq!(sony.camera_make.as_deref(), Some("SONY"));
        assert_eq!(sony.camera_model.as_deref(), Some("ILCE-6700"));

        let s25_jpg = find("S25_0001");
        assert_eq!(s25_jpg.pair_status, PairStatus::Paired);
        assert_eq!(s25_jpg.raw_format, Some(CaptureFormat::Dng));
        assert_eq!(s25_jpg.raster_format, Some(CaptureFormat::Jpg));

        let s25_heic = find("S25_0002");
        assert_eq!(s25_heic.pair_status, PairStatus::Paired);
        assert_eq!(s25_heic.raw_format, Some(CaptureFormat::Dng));
        assert_eq!(s25_heic.raster_format, Some(CaptureFormat::Heic));

        let solo_arw = find(&fixture.standalone_arw_stem);
        assert_eq!(solo_arw.pair_status, PairStatus::RawOnly);
        let solo_dng = find(&fixture.standalone_dng_stem);
        assert_eq!(solo_dng.pair_status, PairStatus::RawOnly);
        let solo_jpg = find(&fixture.standalone_jpg_stem);
        assert_eq!(solo_jpg.pair_status, PairStatus::RasterOnly);
        let solo_heic = find(&fixture.standalone_heic_stem);
        assert_eq!(solo_heic.pair_status, PairStatus::RasterOnly);

        // Non-recursive scan skips the burst subdirectory
        let non_rec = scan_folder(dir.path(), false, None).unwrap();
        assert_eq!(non_rec.assets.len(), 7);
    }

    #[test]
    fn duplicate_raw_and_raster_precedence_emits_non_fatal_warnings() {
        let dir = tempdir().unwrap();
        let opts = ExifFixtureOptions::sony_a6700("2025:06:15 10:00:00", Some("000"));
        let jpg = build_synthetic_jpeg(32, 32, sharp_checkerboard_pixel(4), Some(&opts));
        let arw = build_synthetic_arw(&jpg, &opts);
        let dng = build_synthetic_dng(&jpg, &opts);
        let heic = build_synthetic_heic_stub();

        fs::write(dir.path().join("DUP_01.DNG"), &dng).unwrap();
        fs::write(dir.path().join("DUP_01.ARW"), &arw).unwrap();
        fs::write(dir.path().join("DUP_01.HEIC"), &heic).unwrap();
        fs::write(dir.path().join("DUP_01.JPG"), &jpg).unwrap();

        let scan = scan_folder(dir.path(), false, None).unwrap();
        assert_eq!(scan.assets.len(), 1);
        assert_eq!(scan.paired_count, 1);
        let asset = &scan.assets[0];
        assert_eq!(asset.raw_format, Some(CaptureFormat::Arw));
        assert_eq!(asset.raster_format, Some(CaptureFormat::Jpg));
        assert!(scan.warnings.len() >= 2);
    }

    #[test]
    fn normalizes_verbatim_input_folder_and_applies_exiftool_fallback_trait() {
        use crate::ingest::exiftool::{FallbackExifMetadata, MetadataFallback};

        struct MockFallback;
        impl MetadataFallback for MockFallback {
            fn is_available(&self) -> bool {
                true
            }
            fn extract_metadata(&self, _path: &Path) -> Option<FallbackExifMetadata> {
                Some(FallbackExifMetadata {
                    camera_make: Some("APPLE".into()),
                    camera_model: Some("iPhone 16 Pro".into()),
                    capture_time_ms: Some(1_750_000_000_000),
                    capture_time_iso: Some("2025-06-15T14:13:20.000Z".into()),
                    width: Some(4032),
                    height: Some(3024),
                    orientation: Some(1),
                    iso: Some(64),
                    shutter_speed: Some("1/250".into()),
                    aperture: Some(1.78),
                    focal_length_mm: Some(24.0),
                })
            }
        }

        let dir = tempdir().unwrap();
        fs::write(dir.path().join("FALLBACK.HEIC"), build_synthetic_heic_stub()).unwrap();

        let canon = fs::canonicalize(dir.path()).unwrap();
        let scan = scan_folder(&canon, false, Some(&MockFallback)).unwrap();
        assert!(!scan.folder_path.starts_with(r"\\?\"));
        assert_eq!(scan.assets.len(), 1);
        let heic = &scan.assets[0];
        assert!(!heic.primary_path.starts_with(r"\\?\"));
        assert!(!heic.stem_key.contains(r"\\?\"));
        assert_eq!(heic.camera_make.as_deref(), Some("APPLE"));
        assert_eq!(heic.camera_model.as_deref(), Some("iPhone 16 Pro"));
        assert_eq!(heic.width, Some(4032));
        assert_eq!(heic.height, Some(3024));
    }
}
