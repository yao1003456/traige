use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rayon::prelude::*;
use tempfile::NamedTempFile;

use crate::catalog::CatalogRepository;
use crate::edit_recipe::{apply_stage_b_pixel, EditRecipe};
use crate::error::TriageError;
use crate::export::decode_fullres_source_rgb;
use crate::ingest::heic::HeicDecoder;
use crate::models::{normalize_path_str, ExportTiffReport, ExportTiffRequest, PhotoItem};

const TIFF_TYPE_SHORT: u16 = 3;
const TIFF_TYPE_LONG: u16 = 4;
const TIFF_TYPE_RATIONAL: u16 = 5;

fn push_ifd_entry_inline(buf: &mut Vec<u8>, tag: u16, field_type: u16, count: u32, value_bytes: [u8; 4]) {
    buf.extend_from_slice(&tag.to_le_bytes());
    buf.extend_from_slice(&field_type.to_le_bytes());
    buf.extend_from_slice(&count.to_le_bytes());
    buf.extend_from_slice(&value_bytes);
}

fn push_ifd_entry_short(buf: &mut Vec<u8>, tag: u16, val: u16) {
    let mut bytes = [0u8; 4];
    bytes[0..2].copy_from_slice(&val.to_le_bytes());
    push_ifd_entry_inline(buf, tag, TIFF_TYPE_SHORT, 1, bytes);
}

fn push_ifd_entry_long(buf: &mut Vec<u8>, tag: u16, val: u32) {
    push_ifd_entry_inline(buf, tag, TIFF_TYPE_LONG, 1, val.to_le_bytes());
}

fn push_ifd_entry_offset(buf: &mut Vec<u8>, tag: u16, field_type: u16, count: u32, offset: u32) {
    push_ifd_entry_inline(buf, tag, field_type, count, offset.to_le_bytes());
}

/// Pure-Rust little-endian (`II`, magic `42`) uncompressed 16-bit RGB TIFF encoder.
/// IFD0 tags are sorted strictly ascending:
/// `0x0100`, `0x0101`, `0x0102`, `0x0103`, `0x0106`, `0x0111`, `0x0115`, `0x0116`,
/// `0x0117`, `0x011A`, `0x011B`, `0x011C`, `0x0128`.
pub fn encode_tiff16_rgb(width: u32, height: u32, rgb16_interleaved: &[u16]) -> Vec<u8> {
    let expected_samples = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(3))
        .expect("TIFF16 sample count overflow");
    assert_eq!(
        rgb16_interleaved.len(),
        expected_samples,
        "rgb16_interleaved length ({}) must equal width*height*3 ({expected_samples})",
        rgb16_interleaved.len()
    );

    let strip_byte_counts = u32::try_from(expected_samples * 2)
        .expect("TIFF16 strip byte count exceeds 4 GiB baseline TIFF limit");

    const NUM_ENTRIES: u16 = 13;
    const IFD0_OFFSET: u32 = 8;
    const IFD0_SIZE: u32 = 2 + (NUM_ENTRIES as u32) * 12 + 4; // 162 bytes -> ends at 170
    const BITS_PER_SAMPLE_OFFSET: u32 = IFD0_OFFSET + IFD0_SIZE; // 170 (6 bytes)
    const X_RES_OFFSET: u32 = BITS_PER_SAMPLE_OFFSET + 6; // 176 (8 bytes)
    const Y_RES_OFFSET: u32 = X_RES_OFFSET + 8; // 184 (8 bytes)
    const PIXEL_DATA_OFFSET: u32 = Y_RES_OFFSET + 8; // 192

    let mut out = Vec::with_capacity(PIXEL_DATA_OFFSET as usize + expected_samples * 2);

    // 1. Little-endian TIFF header
    out.extend_from_slice(b"II");
    out.extend_from_slice(&42u16.to_le_bytes());
    out.extend_from_slice(&IFD0_OFFSET.to_le_bytes());

    // 2. IFD0 entries in strictly ascending tag order
    out.extend_from_slice(&NUM_ENTRIES.to_le_bytes());
    push_ifd_entry_long(&mut out, 0x0100, width); // ImageWidth
    push_ifd_entry_long(&mut out, 0x0101, height); // ImageLength
    push_ifd_entry_offset(&mut out, 0x0102, TIFF_TYPE_SHORT, 3, BITS_PER_SAMPLE_OFFSET); // BitsPerSample
    push_ifd_entry_short(&mut out, 0x0103, 1); // Compression = 1 (uncompressed)
    push_ifd_entry_short(&mut out, 0x0106, 2); // PhotometricInterpretation = 2 (RGB)
    push_ifd_entry_long(&mut out, 0x0111, PIXEL_DATA_OFFSET); // StripOffsets
    push_ifd_entry_short(&mut out, 0x0115, 3); // SamplesPerPixel = 3
    push_ifd_entry_long(&mut out, 0x0116, height); // RowsPerStrip
    push_ifd_entry_long(&mut out, 0x0117, strip_byte_counts); // StripByteCounts
    push_ifd_entry_offset(&mut out, 0x011A, TIFF_TYPE_RATIONAL, 1, X_RES_OFFSET); // XResolution
    push_ifd_entry_offset(&mut out, 0x011B, TIFF_TYPE_RATIONAL, 1, Y_RES_OFFSET); // YResolution
    push_ifd_entry_short(&mut out, 0x011C, 1); // PlanarConfiguration = 1 (chunky)
    push_ifd_entry_short(&mut out, 0x0128, 2); // ResolutionUnit = 2 (inches)
    out.extend_from_slice(&0u32.to_le_bytes()); // Next IFD = 0

    // 3. Out-of-line tag data
    debug_assert_eq!(out.len(), BITS_PER_SAMPLE_OFFSET as usize);
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());

    debug_assert_eq!(out.len(), X_RES_OFFSET as usize);
    out.extend_from_slice(&72u32.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());

    debug_assert_eq!(out.len(), Y_RES_OFFSET as usize);
    out.extend_from_slice(&72u32.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());

    // 4. Row-major little-endian 16-bit RGB samples
    debug_assert_eq!(out.len(), PIXEL_DATA_OFFSET as usize);
    for &sample in rgb16_interleaved {
        out.extend_from_slice(&sample.to_le_bytes());
    }

    out
}

pub fn export_tiff16_batch(
    repo: &CatalogRepository,
    heic_decoder: &Arc<dyn HeicDecoder>,
    req: &ExportTiffRequest,
) -> Result<ExportTiffReport, TriageError> {
    if req.photo_ids.is_empty() {
        return Ok(ExportTiffReport::default());
    }

    let custom_out_dir = req
        .output_dir
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    if let Some(ref dir) = custom_out_dir {
        fs::create_dir_all(dir)?;
    }

    let all_items = repo.list_all_items()?;
    let mut seen_ids = HashSet::new();
    let mut targets: Vec<PhotoItem> = Vec::new();
    let mut missing_errors = Vec::new();

    for id in &req.photo_ids {
        if !seen_ids.insert(id.clone()) {
            continue;
        }
        if let Some(item) = all_items.iter().find(|i| &i.asset.id == id) {
            targets.push(item.clone());
        } else {
            missing_errors.push(format!("{id}: photo asset not found"));
        }
    }

    // Precompute collision-free output paths
    let mut used_paths = HashSet::new();
    let mut tasks: Vec<(PhotoItem, PathBuf)> = Vec::with_capacity(targets.len());
    for item in targets {
        let primary = Path::new(&item.asset.primary_path);
        let stem = primary
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("photo");
        let parent = match &custom_out_dir {
            Some(dir) => dir.as_path(),
            None => primary
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new(".")),
        };
        let mut dest = parent.join(format!("{stem}_base16.tif"));
        let key = normalize_path_str(&dest).to_ascii_lowercase();
        if !used_paths.insert(key) {
            let short_id = &item.asset.id[..item.asset.id.len().min(8)];
            dest = parent.join(format!("{stem}_{short_id}_base16.tif"));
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
            let (w, h) = rgb.dimensions();
            let mut rgb16 = Vec::with_capacity((w as usize) * (h as usize) * 3);
            for px in rgb.pixels() {
                let srgb = [
                    px.0[0] as f32 / 255.0,
                    px.0[1] as f32 / 255.0,
                    px.0[2] as f32 / 255.0,
                ];
                // Stage B ONLY (exposure + WB base correction; do NOT bake Stage C mood)
                let base = apply_stage_b_pixel(srgb, &recipe);
                rgb16.push((base[0].clamp(0.0, 1.0) * 65535.0).round().clamp(0.0, 65535.0) as u16);
                rgb16.push((base[1].clamp(0.0, 1.0) * 65535.0).round().clamp(0.0, 65535.0) as u16);
                rgb16.push((base[2].clamp(0.0, 1.0) * 65535.0).round().clamp(0.0, 65535.0) as u16);
            }

            let tiff_bytes = encode_tiff16_rgb(w, h, &rgb16);
            let parent = dest_path.parent().unwrap_or_else(|| Path::new("."));
            let mut temp = NamedTempFile::new_in(parent)
                .map_err(|err| format!("{}: {}", item.asset.primary_path, err))?;
            temp.write_all(&tiff_bytes)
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
    let mut errors = missing_errors;
    for res in results {
        match res {
            Ok(p) => written_paths.push(p),
            Err(e) => errors.push(e),
        }
    }

    Ok(ExportTiffReport {
        exported_count: written_paths.len(),
        written_paths,
        errors,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit_recipe::ColorWheel;
    use crate::ingest::heic::MissingCodecHeicDecoder;
    use crate::models::{
        build_stem_key, compute_photo_id, CaptureFormat, ColorLabel, PairStatus, PhotoAsset,
        PickFlag, PreviewStatus,
    };
    use crate::test_fixtures::{build_synthetic_jpeg, ExifFixtureOptions};
    use tempfile::tempdir;

    #[test]
    fn tiff16_binary_header_ifd_tag_order_and_samples_are_valid() {
        let samples = vec![
            0u16, 32768u16, 65535u16, // pixel (0,0)
            1000u16, 2000u16, 3000u16, // pixel (1,0)
            4000u16, 5000u16, 6000u16, // pixel (0,1)
            65535u16, 0u16, 32767u16, // pixel (1,1)
        ];
        let bytes = encode_tiff16_rgb(2, 2, &samples);

        assert_eq!(&bytes[0..2], b"II");
        assert_eq!(u16::from_le_bytes([bytes[2], bytes[3]]), 42);
        let ifd0_offset = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
        assert_eq!(ifd0_offset, 8);

        let entry_count = u16::from_le_bytes(bytes[ifd0_offset..ifd0_offset + 2].try_into().unwrap());
        assert_eq!(entry_count, 13);

        let mut tags = Vec::new();
        let mut strip_offset = 0usize;
        let mut strip_bytes = 0usize;
        let mut bits_offset = 0usize;

        for i in 0..entry_count as usize {
            let base = ifd0_offset + 2 + i * 12;
            let tag = u16::from_le_bytes(bytes[base..base + 2].try_into().unwrap());
            let ftype = u16::from_le_bytes(bytes[base + 2..base + 4].try_into().unwrap());
            let count = u32::from_le_bytes(bytes[base + 4..base + 8].try_into().unwrap());
            let val = u32::from_le_bytes(bytes[base + 8..base + 12].try_into().unwrap());
            tags.push(tag);
            match tag {
                0x0100 => assert_eq!(val, 2),
                0x0101 => assert_eq!(val, 2),
                0x0102 => {
                    assert_eq!((ftype, count), (TIFF_TYPE_SHORT, 3));
                    bits_offset = val as usize;
                }
                0x0103 => assert_eq!(val & 0xFFFF, 1),
                0x0106 => assert_eq!(val & 0xFFFF, 2),
                0x0111 => strip_offset = val as usize,
                0x0115 => assert_eq!(val & 0xFFFF, 3),
                0x0116 => assert_eq!(val, 2),
                0x0117 => strip_bytes = val as usize,
                _ => {}
            }
        }

        // Verify strictly ascending tag IDs
        let expected_tags = vec![
            0x0100, 0x0101, 0x0102, 0x0103, 0x0106, 0x0111, 0x0115, 0x0116, 0x0117, 0x011A,
            0x011B, 0x011C, 0x0128,
        ];
        assert_eq!(tags, expected_tags);

        // Verify BitsPerSample = [16, 16, 16]
        assert_eq!(
            [
                u16::from_le_bytes(bytes[bits_offset..bits_offset + 2].try_into().unwrap()),
                u16::from_le_bytes(bytes[bits_offset + 2..bits_offset + 4].try_into().unwrap()),
                u16::from_le_bytes(bytes[bits_offset + 4..bits_offset + 6].try_into().unwrap()),
            ],
            [16, 16, 16]
        );

        assert_eq!(strip_bytes, 2 * 2 * 6);
        assert_eq!(bytes.len(), strip_offset + strip_bytes);
        let first_r = u16::from_le_bytes(bytes[strip_offset..strip_offset + 2].try_into().unwrap());
        let first_g = u16::from_le_bytes(bytes[strip_offset + 2..strip_offset + 4].try_into().unwrap());
        let first_b = u16::from_le_bytes(bytes[strip_offset + 4..strip_offset + 6].try_into().unwrap());
        assert_eq!([first_r, first_g, first_b], [0, 32768, 65535]);
    }

    #[test]
    fn export_tiff16_applies_stage_b_only_and_ignores_stage_c_mood() {
        let dir = tempdir().unwrap();
        let out_dir = dir.path().join("tiff_out");
        let jpg_path = dir.path().join("TEST_GRAY.JPG");
        let opts = ExifFixtureOptions::sony_a6700("2025:06:15 10:00:00", None);
        let jpg = build_synthetic_jpeg(8, 8, |_, _| [100, 100, 100], Some(&opts));
        fs::write(&jpg_path, jpg).unwrap();

        let stem_key = build_stem_key(dir.path(), "TEST_GRAY");
        let asset = PhotoAsset {
            id: compute_photo_id(&stem_key),
            stem_key,
            file_name: "TEST_GRAY.JPG".to_string(),
            primary_path: normalize_path_str(&jpg_path),
            raw_path: None,
            raster_path: Some(normalize_path_str(&jpg_path)),
            raw_format: None,
            raster_format: Some(CaptureFormat::Jpg),
            pair_status: PairStatus::RasterOnly,
            camera_make: None,
            camera_model: None,
            capture_time_ms: None,
            capture_time_iso: None,
            width: Some(8),
            height: Some(8),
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

        // Recipe has +1 EV exposure (Stage B) AND strong Stage C saturation/color-grade mood.
        // TIFF16 must apply ONLY Stage B, so neutral gray stays neutral gray (R == G == B)
        // and is brighter than 100/255!
        let mut recipe = EditRecipe::default();
        recipe.exposure = 1.0;
        recipe.saturation = 80.0;
        recipe.color_grading.midtones = ColorWheel {
            hue: 30.0,
            saturation: 80.0,
            luminance: 0.0,
        };
        repo.upsert_edit_recipe(&asset.id, &recipe).unwrap();

        let decoder: Arc<dyn HeicDecoder> = Arc::new(MissingCodecHeicDecoder);
        let report = export_tiff16_batch(
            &repo,
            &decoder,
            &ExportTiffRequest {
                photo_ids: vec![asset.id.clone()],
                output_dir: Some(normalize_path_str(&out_dir)),
            },
        )
        .unwrap();

        assert_eq!(report.exported_count, 1);
        assert!(report.errors.is_empty());
        let tif_path = out_dir.join("TEST_GRAY_base16.tif");
        assert!(tif_path.exists());

        let tif_bytes = fs::read(&tif_path).unwrap();
        let strip_offset =
            u32::from_le_bytes(tif_bytes[8 + 2 + 5 * 12 + 8..8 + 2 + 5 * 12 + 12].try_into().unwrap())
                as usize;
        let r = u16::from_le_bytes(tif_bytes[strip_offset..strip_offset + 2].try_into().unwrap());
        let g = u16::from_le_bytes(tif_bytes[strip_offset + 2..strip_offset + 4].try_into().unwrap());
        let b = u16::from_le_bytes(tif_bytes[strip_offset + 4..strip_offset + 6].try_into().unwrap());

        // Neutral gray stays neutral (Stage C midtone tint was NOT baked!)
        assert!((r as i32 - g as i32).abs() <= 300);
        assert!((g as i32 - b as i32).abs() <= 300);
        // +1 EV brightened 100/255 (~25700 in 16-bit) significantly
        assert!(r > 32000, "expected +1 EV brightened sample > 32000, got {r}");
    }
}
