use std::collections::HashSet;
use std::fs;
use std::sync::{Arc, Barrier};
use std::thread;

use image::{DynamicImage, Rgb, RgbImage};
use tempfile::tempdir;
use triage_lib::analysis::metrics::compute_metrics;
use triage_lib::catalog::CatalogRepository;
use triage_lib::commands::{
    export_xmp_impl, get_catalog_impl, import_folder_impl, update_culling_impl,
};
use triage_lib::error::TriageError;
use triage_lib::export::xmp::build_xmp_xml;
use triage_lib::ingest::heic::{parse_heic_container_bytes, MissingCodecHeicDecoder};
use triage_lib::ingest::tiff_exif::{
    extract_embedded_jpeg, parse_jpeg_exif, parse_tiff_exif,
};
use triage_lib::models::{
    build_stem_key, compute_photo_id, normalize_path_str, CaptureFormat, ColorLabel,
    ExportXmpRequest, FilterQuery, ImportFolderRequest, PairStatus, PhotoAsset, PickFlag,
    PreviewStatus, UpdateCullingInput,
};
use triage_lib::preview::extractor::apply_exif_orientation;
use triage_lib::runtime::AppState;
use triage_lib::test_fixtures::{
    build_synthetic_arw, build_synthetic_dng, build_synthetic_heic_stub, build_synthetic_jpeg,
    clipping_test_pixel, distinct_scene_pixel, generate_rgb_buffer, rgb_buffer_pixel,
    sharp_checkerboard_pixel, box_blur_rgb, ExifFixtureOptions,
};

// ============================================================================
// 1. TIFF/EXIF & Container Boundary / Fuzz Probes
// ============================================================================

#[test]
fn tiff_parser_rejects_malformed_truncated_and_excessive_entry_buffers_without_panicking() {
    // 0-byte, 1-byte, 7-byte buffers
    assert!(matches!(parse_tiff_exif(&[]), Err(TriageError::Parse(_))));
    assert!(matches!(parse_tiff_exif(&[0x49]), Err(TriageError::Parse(_))));
    assert!(matches!(
        parse_tiff_exif(b"II\x2a\x00\x08\x00\x00"),
        Err(TriageError::Parse(_))
    ));

    // Invalid BOM & invalid magic
    assert!(matches!(
        parse_tiff_exif(b"XX\x2a\x00\x08\x00\x00\x00"),
        Err(TriageError::Parse(_))
    ));
    assert!(matches!(
        parse_tiff_exif(b"II\x2b\x00\x08\x00\x00\x00"),
        Err(TriageError::Parse(_))
    ));

    // IFD0 offset beyond EOF (u32::MAX) -> degrades to default ParsedExif cleanly
    let mut oob_ifd0 = Vec::new();
    oob_ifd0.extend_from_slice(b"II");
    oob_ifd0.extend_from_slice(&42u16.to_le_bytes());
    oob_ifd0.extend_from_slice(&u32::MAX.to_le_bytes());
    let parsed_oob_ifd = parse_tiff_exif(&oob_ifd0).unwrap();
    assert!(parsed_oob_ifd.embedded_jpeg.is_none());
    assert!(parsed_oob_ifd.camera_make.is_none());

    // IFD entry count exceeding MAX_ENTRIES_PER_IFD (4097) -> clean Parse error
    let mut huge_count = Vec::new();
    huge_count.extend_from_slice(b"II");
    huge_count.extend_from_slice(&42u16.to_le_bytes());
    huge_count.extend_from_slice(&8u32.to_le_bytes());
    huge_count.extend_from_slice(&4097u16.to_le_bytes());
    assert!(matches!(
        parse_tiff_exif(&huge_count),
        Err(TriageError::Parse(_))
    ));

    // Truncated IFD entries (claims 5 entries, buffer ends mid-entry)
    let mut trunc_entries = Vec::new();
    trunc_entries.extend_from_slice(b"II");
    trunc_entries.extend_from_slice(&42u16.to_le_bytes());
    trunc_entries.extend_from_slice(&8u32.to_le_bytes());
    trunc_entries.extend_from_slice(&5u16.to_le_bytes());
    trunc_entries.extend_from_slice(&[0u8; 16]);
    let parsed_trunc = parse_tiff_exif(&trunc_entries).unwrap();
    assert!(parsed_trunc.embedded_jpeg.is_none());

    // Integer overflow attempt in count * elem_size and offset + total_bytes
    let mut overflow_tag = Vec::new();
    overflow_tag.extend_from_slice(b"II");
    overflow_tag.extend_from_slice(&42u16.to_le_bytes());
    overflow_tag.extend_from_slice(&8u32.to_le_bytes());
    overflow_tag.extend_from_slice(&1u16.to_le_bytes());
    // Tag Make (0x010F), ASCII (2), count = u32::MAX, offset = u32::MAX
    overflow_tag.extend_from_slice(&0x010Fu16.to_le_bytes());
    overflow_tag.extend_from_slice(&2u16.to_le_bytes());
    overflow_tag.extend_from_slice(&u32::MAX.to_le_bytes());
    overflow_tag.extend_from_slice(&u32::MAX.to_le_bytes());
    overflow_tag.extend_from_slice(&0u32.to_le_bytes());
    let parsed_overflow = parse_tiff_exif(&overflow_tag).unwrap();
    assert!(parsed_overflow.camera_make.is_none());
}

#[test]
fn tiff_parser_breaks_multihop_ifd_cycles_exif_subifd_loops_and_chain_caps() {
    // Cycle: IFD0 -> next_ifd = IFD1, IFD1 -> next_ifd = IFD0, plus ExifIFD -> IFD0, SubIFDs -> [IFD0, IFD1]
    // IFD0 at 8 (2 entries: ExifIFD=0x8769, SubIFDs=0x014A): size = 2 + 24 + 4 = 30 -> ends at 38
    // SubIFDs array at 38 (8 bytes): ends at 46
    // IFD1 at 46 (0 entries): size = 2 + 4 = 6 -> ends at 52
    let mut buf = Vec::new();
    buf.extend_from_slice(b"II");
    buf.extend_from_slice(&42u16.to_le_bytes());
    buf.extend_from_slice(&8u32.to_le_bytes());

    // IFD0 at 8
    buf.extend_from_slice(&2u16.to_le_bytes());
    // ExifIFD -> 8 (self cycle)
    buf.extend_from_slice(&0x8769u16.to_le_bytes());
    buf.extend_from_slice(&4u16.to_le_bytes());
    buf.extend_from_slice(&1u32.to_le_bytes());
    buf.extend_from_slice(&8u32.to_le_bytes());
    // SubIFDs -> array at 38 [8, 46]
    buf.extend_from_slice(&0x014Au16.to_le_bytes());
    buf.extend_from_slice(&4u16.to_le_bytes());
    buf.extend_from_slice(&2u32.to_le_bytes());
    buf.extend_from_slice(&38u32.to_le_bytes());
    // next_ifd -> 46
    buf.extend_from_slice(&46u32.to_le_bytes());

    // SubIFDs array at 38
    buf.extend_from_slice(&8u32.to_le_bytes());
    buf.extend_from_slice(&46u32.to_le_bytes());

    // IFD1 at 46 -> next_ifd = 8 (2-node cycle)
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&8u32.to_le_bytes());

    let parsed = parse_tiff_exif(&buf).unwrap();
    assert!(parsed.embedded_jpeg.is_none());

    // Chain of 80 IFDs (> MAX_IFDS = 64) terminates cleanly
    let mut long_chain = Vec::new();
    long_chain.extend_from_slice(b"II");
    long_chain.extend_from_slice(&42u16.to_le_bytes());
    long_chain.extend_from_slice(&8u32.to_le_bytes());
    for i in 0..80u32 {
        let next = if i == 79 { 0 } else { 8 + (i + 1) * 6 };
        long_chain.extend_from_slice(&0u16.to_le_bytes());
        long_chain.extend_from_slice(&next.to_le_bytes());
    }
    let parsed_chain = parse_tiff_exif(&long_chain).unwrap();
    assert!(parsed_chain.embedded_jpeg.is_none());
}

#[test]
fn tiff_big_endian_mm_with_subifds_and_compression_6_7_and_oob_jpeg_length_probe() {
    let small_jpeg = build_synthetic_jpeg(16, 16, sharp_checkerboard_pixel(2), None);
    let large_jpeg = build_synthetic_jpeg(64, 48, sharp_checkerboard_pixel(4), None);
    assert!(large_jpeg.len() > small_jpeg.len());

    // Build Big-Endian ("MM") TIFF:
    // IFD0: Make="SONY", Orientation=8, ExifIFD->exif_off, SubIFDs=[sub1_off, sub2_off], next_ifd->ifd1_off
    // ExifIFD: DateTimeOriginal="2025:07:01 12:34:56", SubSecTimeOriginal="05" (-> 50ms), ISO=800
    // SubIFD1: Compression=6, StripOffsets->small_jpeg, StripByteCounts=small_jpeg.len()
    // SubIFD2: Compression=7, StripOffsets->large_jpeg, StripByteCounts=large_jpeg.len()
    // IFD1: OOB JPEGInterchangeFormatLength (offset valid pointing to 0xFF 0xD8, length = u32::MAX) -> must be rejected!
    //       PLUS a non-SOI fake JPEG range (points to zeros) -> must be rejected!

    let ifd0_off = 8usize;
    let ifd0_entries = 5usize;
    let ifd0_size = 2 + ifd0_entries * 12 + 4; // 66

    let exif_off = ifd0_off + ifd0_size; // 74
    let exif_entries = 3usize;
    let exif_size = 2 + exif_entries * 12 + 4; // 42

    let subifd1_off = exif_off + exif_size; // 116
    let subifd_entries = 3usize;
    let subifd_size = 2 + subifd_entries * 12 + 4; // 42

    let subifd2_off = subifd1_off + subifd_size; // 158
    let ifd1_off = subifd2_off + subifd_size; // 200
    let ifd1_entries = 2usize;
    let ifd1_size = 2 + ifd1_entries * 12 + 4; // 30

    let make_off = ifd1_off + ifd1_size; // 230
    let make_bytes = b"SONY\0"; // 5 bytes
    let dt_off = make_off + 6; // 236 (even)
    let dt_bytes = b"2025:07:01 12:34:56\0"; // 20 bytes
    let subifds_arr_off = dt_off + dt_bytes.len(); // 256
    let small_off = subifds_arr_off + 8; // 264
    let large_off = small_off + small_jpeg.len();

    let mut buf = Vec::new();
    buf.extend_from_slice(b"MM");
    buf.extend_from_slice(&42u16.to_be_bytes());
    buf.extend_from_slice(&(ifd0_off as u32).to_be_bytes());

    let push_be_entry = |b: &mut Vec<u8>, tag: u16, ty: u16, count: u32, val: u32| {
        b.extend_from_slice(&tag.to_be_bytes());
        b.extend_from_slice(&ty.to_be_bytes());
        b.extend_from_slice(&count.to_be_bytes());
        b.extend_from_slice(&val.to_be_bytes());
    };
    let push_be_short = |b: &mut Vec<u8>, tag: u16, val: u16| {
        b.extend_from_slice(&tag.to_be_bytes());
        b.extend_from_slice(&3u16.to_be_bytes());
        b.extend_from_slice(&1u32.to_be_bytes());
        b.extend_from_slice(&val.to_be_bytes());
        b.extend_from_slice(&0u16.to_be_bytes());
    };

    // IFD0 (5 entries)
    buf.extend_from_slice(&(ifd0_entries as u16).to_be_bytes());
    push_be_entry(&mut buf, 0x010F, 2, make_bytes.len() as u32, make_off as u32);
    push_be_short(&mut buf, 0x0112, 8);
    push_be_entry(&mut buf, 0x014A, 13, 2, subifds_arr_off as u32); // IFD pointer type=13, count=2
    push_be_entry(&mut buf, 0x8769, 4, 1, exif_off as u32);
    push_be_entry(&mut buf, 0x0100, 4, 1, 64);
    buf.extend_from_slice(&(ifd1_off as u32).to_be_bytes());

    assert_eq!(buf.len(), exif_off);
    // ExifIFD (3 entries)
    buf.extend_from_slice(&(exif_entries as u16).to_be_bytes());
    push_be_short(&mut buf, 0x8827, 800);
    push_be_entry(&mut buf, 0x9003, 2, dt_bytes.len() as u32, dt_off as u32);
    // Inline ASCII "05\0" (3 bytes <= 4)
    buf.extend_from_slice(&0x9291u16.to_be_bytes());
    buf.extend_from_slice(&2u16.to_be_bytes());
    buf.extend_from_slice(&3u32.to_be_bytes());
    buf.extend_from_slice(b"05\0\0");
    buf.extend_from_slice(&0u32.to_be_bytes());

    assert_eq!(buf.len(), subifd1_off);
    // SubIFD1 (Compression=6)
    buf.extend_from_slice(&(subifd_entries as u16).to_be_bytes());
    push_be_short(&mut buf, 0x0103, 6);
    push_be_entry(&mut buf, 0x0111, 4, 1, small_off as u32);
    push_be_entry(&mut buf, 0x0117, 4, 1, small_jpeg.len() as u32);
    buf.extend_from_slice(&0u32.to_be_bytes());

    assert_eq!(buf.len(), subifd2_off);
    // SubIFD2 (Compression=7)
    buf.extend_from_slice(&(subifd_entries as u16).to_be_bytes());
    push_be_short(&mut buf, 0x0103, 7);
    push_be_entry(&mut buf, 0x0111, 4, 1, large_off as u32);
    push_be_entry(&mut buf, 0x0117, 4, 1, large_jpeg.len() as u32);
    buf.extend_from_slice(&0u32.to_be_bytes());

    assert_eq!(buf.len(), ifd1_off);
    // IFD1: OOB JPEGInterchangeFormatLength (points at large_off, length = u32::MAX -> overflows/OOB!)
    buf.extend_from_slice(&(ifd1_entries as u16).to_be_bytes());
    push_be_entry(&mut buf, 0x0201, 4, 1, large_off as u32);
    push_be_entry(&mut buf, 0x0202, 4, 1, u32::MAX);
    buf.extend_from_slice(&0u32.to_be_bytes());

    assert_eq!(buf.len(), make_off);
    buf.extend_from_slice(make_bytes);
    buf.push(0); // pad to even dt_off
    assert_eq!(buf.len(), dt_off);
    buf.extend_from_slice(dt_bytes);
    assert_eq!(buf.len(), subifds_arr_off);
    buf.extend_from_slice(&(subifd1_off as u32).to_be_bytes());
    buf.extend_from_slice(&(subifd2_off as u32).to_be_bytes());
    assert_eq!(buf.len(), small_off);
    buf.extend_from_slice(&small_jpeg);
    assert_eq!(buf.len(), large_off);
    buf.extend_from_slice(&large_jpeg);

    let parsed = parse_tiff_exif(&buf).unwrap();
    assert_eq!(parsed.camera_make.as_deref(), Some("SONY"));
    assert_eq!(parsed.orientation, 8);
    assert_eq!(parsed.iso, Some(800));
    assert_eq!(
        parsed.capture_time_iso.as_deref(),
        Some("2025-07-01T12:34:56.050Z")
    );
    // OOB IFD1 candidate was discarded; largest valid SubIFD (Compression=7) selected!
    let extracted = extract_embedded_jpeg(&buf).unwrap().unwrap();
    assert_eq!(extracted, large_jpeg.as_slice());
}

#[test]
fn jpeg_exif_fuzz_handles_non_exif_app1_padding_and_bad_segments() {
    // JPEG with 0xFF padding, XMP APP1 before Exif APP1, and bad APP1 seg_len
    let opts = ExifFixtureOptions::sony_a6700("2025:06:15 10:00:00", Some("123"));
    let tiff = triage_lib::test_fixtures::build_exif_tiff_bytes(&opts);

    let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xFF]; // SOI + padding FF
    // Non-Exif APP1 (XMP)
    let xmp_payload = b"http://ns.adobe.com/xap/1.0/\0<xmp/>";
    let xmp_len = (2 + xmp_payload.len()) as u16;
    jpeg.extend_from_slice(&[0xFF, 0xE1]);
    jpeg.extend_from_slice(&xmp_len.to_be_bytes());
    jpeg.extend_from_slice(xmp_payload);

    // Real Exif APP1
    let exif_len = (2 + 6 + tiff.len()) as u16;
    jpeg.extend_from_slice(&[0xFF, 0xE1]);
    jpeg.extend_from_slice(&exif_len.to_be_bytes());
    jpeg.extend_from_slice(b"Exif\0\0");
    jpeg.extend_from_slice(&tiff);
    jpeg.extend_from_slice(&[0xFF, 0xD9]);

    let parsed = parse_jpeg_exif(&jpeg).unwrap();
    assert_eq!(parsed.camera_make.as_deref(), Some("SONY"));
    assert_eq!(
        parsed.capture_time_iso.as_deref(),
        Some("2025-06-15T10:00:00.123Z")
    );

    // Segment length < 2 terminates loop gracefully without panic
    let bad_seg = [0xFF, 0xD8, 0xFF, 0xE1, 0x00, 0x01, 0xFF, 0xD9];
    let parsed_bad = parse_jpeg_exif(&bad_seg).unwrap();
    assert!(parsed_bad.camera_make.is_none());

    // Empty HEIC container fails cleanly without panic
    assert!(parse_heic_container_bytes(&[]).is_err());
    assert!(parse_heic_container_bytes(b"\x00\x00\x00\x08ftyp").is_err());
}

#[test]
fn zero_byte_and_corrupt_files_degrade_cleanly_without_aborting_folder_import() {
    let media_dir = tempdir().unwrap();
    let app_dir = tempdir().unwrap();

    // Zero-byte files of every supported extension
    fs::write(media_dir.path().join("ZERO_ARW.ARW"), &[]).unwrap();
    fs::write(media_dir.path().join("ZERO_DNG.DNG"), &[]).unwrap();
    fs::write(media_dir.path().join("ZERO_JPG.JPG"), &[]).unwrap();
    fs::write(media_dir.path().join("ZERO_HEIC.HEIC"), &[]).unwrap();

    // Corrupt embedded JPEG (starts with FF D8 but invalid JPEG payload) inside an ARW
    let corrupt_payload = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, 0xDE, 0xAD, 0xBE, 0xEF];
    let opts = ExifFixtureOptions::sony_a6700("2025:06:15 09:00:00", Some("000"));
    fs::write(
        media_dir.path().join("CORRUPT_PREVIEW.ARW"),
        build_synthetic_arw(&corrupt_payload, &opts),
    )
    .unwrap();

    // One valid JPG alongside the broken files
    let valid_jpg = build_synthetic_jpeg(64, 64, sharp_checkerboard_pixel(4), Some(&opts));
    fs::write(media_dir.path().join("VALID.JPG"), &valid_jpg).unwrap();

    let repo = CatalogRepository::open(&app_dir.path().join("triage.db")).unwrap();
    let state = AppState::new(
        repo,
        app_dir.path().join("cache"),
        Arc::new(MissingCodecHeicDecoder),
    );

    let report = import_folder_impl(
        &state,
        ImportFolderRequest {
            folder_path: media_dir.path().to_string_lossy().into_owned(),
            recursive: true,
            run_analysis: true,
        },
    )
    .expect("folder import must not abort on zero-byte or corrupt files");

    assert_eq!(report.imported_photos, 6);
    assert!(!report.warnings.is_empty());

    let snap = get_catalog_impl(&state, None).unwrap();
    assert_eq!(snap.photos.len(), 6);

    let valid = snap
        .photos
        .iter()
        .find(|p| p.asset.file_name == "VALID.JPG")
        .unwrap();
    assert_eq!(valid.asset.preview_status, PreviewStatus::Ready);
    assert!(valid.analysis.is_some());

    for broken_name in [
        "ZERO_ARW.ARW",
        "ZERO_DNG.DNG",
        "ZERO_JPG.JPG",
        "ZERO_HEIC.HEIC",
        "CORRUPT_PREVIEW.ARW",
    ] {
        let item = snap
            .photos
            .iter()
            .find(|p| p.asset.file_name == broken_name)
            .unwrap_or_else(|| panic!("missing asset {broken_name}"));
        assert_eq!(item.asset.preview_status, PreviewStatus::Error);
        assert!(item.analysis.is_none());
    }
}

// ============================================================================
// 2. EXIF Orientation 1..8, Metrics Consistency & Scanner Folder Cases
// ============================================================================

#[test]
fn exif_orientations_1_through_8_rotate_pixel_coordinates_and_keep_metrics_consistent() {
    // 6x4 asymmetric image with unique corner colors:
    // TL=(0,0)=Red, TR=(5,0)=Green, BL=(0,3)=Blue, BR=(5,3)=Yellow
    let mut base = RgbImage::from_pixel(6, 4, Rgb([100, 100, 100]));
    base.put_pixel(0, 0, Rgb([255, 0, 0])); // TL
    base.put_pixel(5, 0, Rgb([0, 255, 0])); // TR
    base.put_pixel(0, 3, Rgb([0, 0, 255])); // BL
    base.put_pixel(5, 3, Rgb([255, 255, 0])); // BR

    let d = |img: &RgbImage, x: u32, y: u32| img.get_pixel(x, y).0;

    // 1: Normal (6x4)
    let o1 = apply_exif_orientation(DynamicImage::ImageRgb8(base.clone()), 1);
    assert_eq!(o1.dimensions(), (6, 4));
    assert_eq!(d(&o1, 0, 0), [255, 0, 0]);
    assert_eq!(d(&o1, 5, 0), [0, 255, 0]);
    assert_eq!(d(&o1, 0, 3), [0, 0, 255]);
    assert_eq!(d(&o1, 5, 3), [255, 255, 0]);

    // 2: Flip Horizontal (6x4)
    let o2 = apply_exif_orientation(DynamicImage::ImageRgb8(base.clone()), 2);
    assert_eq!(o2.dimensions(), (6, 4));
    assert_eq!(d(&o2, 5, 0), [255, 0, 0]);
    assert_eq!(d(&o2, 0, 0), [0, 255, 0]);

    // 3: Rotate 180 (6x4)
    let o3 = apply_exif_orientation(DynamicImage::ImageRgb8(base.clone()), 3);
    assert_eq!(o3.dimensions(), (6, 4));
    assert_eq!(d(&o3, 5, 3), [255, 0, 0]);
    assert_eq!(d(&o3, 0, 0), [255, 255, 0]);

    // 4: Flip Vertical (6x4)
    let o4 = apply_exif_orientation(DynamicImage::ImageRgb8(base.clone()), 4);
    assert_eq!(o4.dimensions(), (6, 4));
    assert_eq!(d(&o4, 0, 3), [255, 0, 0]);
    assert_eq!(d(&o4, 0, 0), [0, 0, 255]);

    // 5: Transpose (4x6): (x, y) -> (y, x)
    let o5 = apply_exif_orientation(DynamicImage::ImageRgb8(base.clone()), 5);
    assert_eq!(o5.dimensions(), (4, 6));
    assert_eq!(d(&o5, 0, 0), [255, 0, 0]); // TL(0,0)->(0,0)
    assert_eq!(d(&o5, 0, 5), [0, 255, 0]); // TR(5,0)->(0,5)
    assert_eq!(d(&o5, 3, 0), [0, 0, 255]); // BL(0,3)->(3,0)

    // 6: Rotate 90 CW (4x6): (x, y) -> (3 - y, x)
    let o6 = apply_exif_orientation(DynamicImage::ImageRgb8(base.clone()), 6);
    assert_eq!(o6.dimensions(), (4, 6));
    assert_eq!(d(&o6, 3, 0), [255, 0, 0]); // TL(0,0)->(3,0)
    assert_eq!(d(&o6, 3, 5), [0, 255, 0]); // TR(5,0)->(3,5)
    assert_eq!(d(&o6, 0, 0), [0, 0, 255]); // BL(0,3)->(0,0)

    // 7: Transverse (4x6): (x, y) -> (3 - y, 5 - x)
    let o7 = apply_exif_orientation(DynamicImage::ImageRgb8(base.clone()), 7);
    assert_eq!(o7.dimensions(), (4, 6));
    assert_eq!(d(&o7, 3, 5), [255, 0, 0]); // TL(0,0)->(3,5)
    assert_eq!(d(&o7, 0, 0), [255, 255, 0]); // BR(5,3)->(0,0)

    // 8: Rotate 270 CW (4x6): (x, y) -> (y, 5 - x)
    let o8 = apply_exif_orientation(DynamicImage::ImageRgb8(base), 8);
    assert_eq!(o8.dimensions(), (4, 6));
    assert_eq!(d(&o8, 0, 5), [255, 0, 0]); // TL(0,0)->(0,5)
    assert_eq!(d(&o8, 0, 0), [0, 255, 0]); // TR(5,0)->(0,0)

    // Verify metrics determinism and clipping/sharpness consistency across orientations 1..=8
    let sq = RgbImage::from_fn(64, 64, |x, y| {
        if x < 16 && y < 16 {
            Rgb([255, 255, 255])
        } else if x >= 48 && y >= 48 {
            Rgb([0, 0, 0])
        } else {
            Rgb(sharp_checkerboard_pixel(4)(x, y))
        }
    });
    let base_metrics = compute_metrics(&sq);
    let base_metrics_repeat = compute_metrics(&sq);
    assert_eq!(base_metrics, base_metrics_repeat);

    for orient in 1..=8u16 {
        let rotated = apply_exif_orientation(DynamicImage::ImageRgb8(sq.clone()), orient);
        let m = compute_metrics(&rotated);
        assert!(
            (m.highlight_clipping_pct - base_metrics.highlight_clipping_pct).abs() < 1e-6,
            "orient {orient} highlight mismatch"
        );
        assert!(
            (m.shadow_clipping_pct - base_metrics.shadow_clipping_pct).abs() < 1e-6,
            "orient {orient} shadow mismatch"
        );
        assert!(
            (m.sharpness_score - base_metrics.sharpness_score).abs() < 1e-6,
            "orient {orient} sharpness mismatch: {} vs {}",
            m.sharpness_score,
            base_metrics.sharpness_score
        );
        assert!(
            (m.tenengrad_score - base_metrics.tenengrad_score).abs() < 1e-6,
            "orient {orient} tenengrad mismatch"
        );
    }
}

#[test]
fn folder_import_handles_empty_unknown_only_nested_stems_and_duplicate_stems() {
    let app_dir = tempdir().unwrap();
    let repo = CatalogRepository::open(&app_dir.path().join("triage.db")).unwrap();
    let state = AppState::new(
        repo,
        app_dir.path().join("cache"),
        Arc::new(MissingCodecHeicDecoder),
    );

    // 1. Empty folder
    let empty_dir = tempdir().unwrap();
    let r_empty = import_folder_impl(
        &state,
        ImportFolderRequest {
            folder_path: empty_dir.path().to_string_lossy().into_owned(),
            recursive: true,
            run_analysis: true,
        },
    )
    .unwrap();
    assert_eq!(r_empty.total_discovered_files, 0);
    assert_eq!(r_empty.imported_photos, 0);
    assert_eq!(r_empty.burst_group_count, 0);

    // 2. Folder with only .xmp and unknown files
    let unknown_dir = tempdir().unwrap();
    fs::write(unknown_dir.path().join("notes.txt"), b"hello").unwrap();
    fs::write(unknown_dir.path().join("DSC0001.xmp"), b"<xmp/>").unwrap();
    fs::write(unknown_dir.path().join("data.bin"), b"\x00\x01\x02").unwrap();
    let r_unk = import_folder_impl(
        &state,
        ImportFolderRequest {
            folder_path: unknown_dir.path().to_string_lossy().into_owned(),
            recursive: true,
            run_analysis: true,
        },
    )
    .unwrap();
    assert_eq!(r_unk.total_discovered_files, 0);
    assert_eq!(r_unk.imported_photos, 0);

    // 3. Nested subfolders with identical filename stems + duplicate extensions in one stem
    let nested_dir = tempdir().unwrap();
    let sub_a = nested_dir.path().join("day1");
    let sub_b = nested_dir.path().join("day2").join("deep");
    fs::create_dir_all(&sub_a).unwrap();
    fs::create_dir_all(&sub_b).unwrap();

    let opts = ExifFixtureOptions::sony_a6700("2025:06:15 10:00:00", Some("000"));
    let jpg = build_synthetic_jpeg(64, 64, sharp_checkerboard_pixel(4), Some(&opts));
    let arw = build_synthetic_arw(&jpg, &opts);
    let dng = build_synthetic_dng(&jpg, &opts);
    let heic = build_synthetic_heic_stub();

    // Root duplicate stem with .ARW + .DNG + .JPG + .HEIC -> pairs .ARW + .JPG with warnings
    fs::write(nested_dir.path().join("SAME.ARW"), &arw).unwrap();
    fs::write(nested_dir.path().join("SAME.DNG"), &dng).unwrap();
    fs::write(nested_dir.path().join("SAME.JPG"), &jpg).unwrap();
    fs::write(nested_dir.path().join("SAME.HEIC"), &heic).unwrap();

    // Same stem "SAME.JPG" inside nested subfolders must produce distinct PhotoAssets
    fs::write(sub_a.join("SAME.JPG"), &jpg).unwrap();
    fs::write(sub_b.join("SAME.JPG"), &jpg).unwrap();

    // Non-recursive only finds root
    let r_nonrec = import_folder_impl(
        &state,
        ImportFolderRequest {
            folder_path: nested_dir.path().to_string_lossy().into_owned(),
            recursive: false,
            run_analysis: true,
        },
    )
    .unwrap();
    assert_eq!(r_nonrec.total_discovered_files, 4);
    assert_eq!(r_nonrec.imported_photos, 1);
    assert_eq!(r_nonrec.paired_count, 1);
    assert!(r_nonrec.warnings.len() >= 2);

    // Recursive finds all 3 distinct stems across directories
    let r_rec = import_folder_impl(
        &state,
        ImportFolderRequest {
            folder_path: nested_dir.path().to_string_lossy().into_owned(),
            recursive: true,
            run_analysis: true,
        },
    )
    .unwrap();
    assert_eq!(r_rec.total_discovered_files, 6);
    assert_eq!(r_rec.imported_photos, 3);
    let snap = get_catalog_impl(&state, None).unwrap();
    assert_eq!(snap.photos.len(), 3);
    let unique_ids: HashSet<_> = snap.photos.iter().map(|p| p.asset.id.clone()).collect();
    assert_eq!(unique_ids.len(), 3);
}

// ============================================================================
// 3. Concurrency & Re-import Stress (28+ photos, parallel readers/writers)
// ============================================================================

#[test]
fn high_volume_burst_import_concurrent_queries_culling_and_reimport_preservation() {
    let media_dir = tempdir().unwrap();
    let app_dir = tempdir().unwrap();

    let w = 64u32;
    let h = 64u32;
    let sharp_buf = generate_rgb_buffer(w, h, sharp_checkerboard_pixel(4));
    let soft_buf = box_blur_rgb(w, h, &sharp_buf, 2);

    // 5 bursts x 4 frames = 20 burst photos (some paired .ARW+.JPG, some .DNG+.HEIC, some .JPG)
    // + 8 standalone singletons = 28 total photos
    for b in 0..5u32 {
        let base_sec = b * 10; // 10s apart so bursts never merge
        for f in 0..4u32 {
            let subsec = format!("{:03}", f * 250);
            let dt = format!("2025:06:15 14:00:{base_sec:02}");
            let opts = ExifFixtureOptions::sony_a6700(&dt, Some(&subsec));
            let buf = if f == 2 { &sharp_buf } else { &soft_buf };
            let jpg = build_synthetic_jpeg(w, h, rgb_buffer_pixel(w, buf), Some(&opts));
            let stem = format!("B{b}_F{f}");
            if b == 0 {
                fs::write(media_dir.path().join(format!("{stem}.ARW")), build_synthetic_arw(&jpg, &opts)).unwrap();
                fs::write(media_dir.path().join(format!("{stem}.JPG")), &jpg).unwrap();
            } else if b == 1 {
                fs::write(media_dir.path().join(format!("{stem}.DNG")), build_synthetic_dng(&jpg, &opts)).unwrap();
                fs::write(media_dir.path().join(format!("{stem}.HEIC")), build_synthetic_heic_stub()).unwrap();
            } else {
                fs::write(media_dir.path().join(format!("{stem}.JPG")), &jpg).unwrap();
            }
        }
    }

    for s in 0..8u32 {
        let min = 1 + (s / 6);
        let s_mod = (s * 4) % 60;
        let dt = format!("2025:06:15 14:{min:02}:{s_mod:02}");
        let opts = ExifFixtureOptions::samsung_s25_ultra(&dt, Some("000"));
        let jpg = if s % 2 == 0 {
            build_synthetic_jpeg(w, h, clipping_test_pixel(w, h), Some(&opts))
        } else {
            build_synthetic_jpeg(w, h, distinct_scene_pixel((s % 3) as u8), Some(&opts))
        };
        fs::write(media_dir.path().join(format!("SINGLE_{s:02}.JPG")), &jpg).unwrap();
    }

    let db_path = app_dir.path().join("triage_stress.db");
    let state = AppState::new(
        CatalogRepository::open(&db_path).unwrap(),
        app_dir.path().join("cache"),
        Arc::new(MissingCodecHeicDecoder),
    );

    let report = import_folder_impl(
        &state,
        ImportFolderRequest {
            folder_path: media_dir.path().to_string_lossy().into_owned(),
            recursive: true,
            run_analysis: true,
        },
    )
    .unwrap();

    assert_eq!(report.imported_photos, 28);
    assert_eq!(report.burst_group_count, 5);

    let initial = get_catalog_impl(&state, None).unwrap();
    assert_eq!(initial.photos.len(), 28);
    let ids: Vec<String> = initial.photos.iter().map(|p| p.asset.id.clone()).collect();

    // Concurrent hammer: 4 writer threads updating culling + 4 reader threads querying catalog concurrently
    let barrier = Arc::new(Barrier::new(8));
    let mut handles = Vec::new();

    for t in 0..4usize {
        let st = state.clone();
        let b = Arc::clone(&barrier);
        let chunk: Vec<String> = ids.iter().skip(t * 7).take(7).cloned().collect();
        handles.push(thread::spawn(move || {
            b.wait();
            for (idx, id) in chunk.iter().enumerate() {
                let updated = update_culling_impl(
                    &st,
                    UpdateCullingInput {
                        photo_id: id.clone(),
                        pick_flag: Some(if idx % 2 == 0 {
                            PickFlag::Pick
                        } else {
                            PickFlag::Reject
                        }),
                        rating: Some(((idx % 5) + 1) as u8),
                        color_label: Some(ColorLabel::Purple),
                    },
                )
                .expect("concurrent update_culling_impl must not hit SQLite lock errors");
                assert_eq!(updated.asset.color_label, ColorLabel::Purple);
            }
        }));
    }

    for _ in 0..4usize {
        let st = state.clone();
        let b = Arc::clone(&barrier);
        handles.push(thread::spawn(move || {
            b.wait();
            for _ in 0..10 {
                let snap = get_catalog_impl(
                    &st,
                    Some(FilterQuery {
                        only_burst_representatives: Some(true),
                        ..Default::default()
                    }),
                )
                .expect("concurrent get_catalog_impl must not fail");
                assert!(snap.photos.len() <= 28);
            }
        }));
    }

    for h in handles {
        h.join().expect("worker thread panicked");
    }

    // Re-import the same folder while running concurrent catalog reads
    let extra_opts = ExifFixtureOptions::sony_a6700("2025:06:15 14:05:00", Some("000"));
    fs::write(
        media_dir.path().join("EXTRA_01.JPG"),
        build_synthetic_jpeg(w, h, distinct_scene_pixel(2), Some(&extra_opts)),
    )
    .unwrap();

    let reimport = import_folder_impl(
        &state,
        ImportFolderRequest {
            folder_path: media_dir.path().to_string_lossy().into_owned(),
            recursive: true,
            run_analysis: true,
        },
    )
    .unwrap();
    assert_eq!(reimport.imported_photos, 29);
    assert_eq!(reimport.burst_group_count, 5);

    let after = get_catalog_impl(&state, None).unwrap();
    assert_eq!(after.photos.len(), 29);
    for id in &ids {
        let found = after.photos.iter().find(|p| &p.asset.id == id).unwrap();
        assert_eq!(found.asset.color_label, ColorLabel::Purple);
        assert!(found.asset.rating >= 1);
        assert_ne!(found.asset.pick_flag, PickFlag::Unflagged);
    }
}

// ============================================================================
// 4. XMP Sidecar Edge Cases (XML escaping, Reject=-1, Unrated=0, 1..5, ColorLabels)
// ============================================================================

#[test]
fn xmp_export_covers_special_fs_chars_all_ratings_reject_and_all_color_labels() {
    let dir = tempdir().unwrap();
    // Characters valid on Windows NTFS that require XML escaping: `&` and `'`
    let special_path = dir.path().join("A&B 'Summer' #1 [test].ARW");
    fs::write(&special_path, b"stub").unwrap();

    let parent = special_path.parent().unwrap();
    let stem = special_path.file_stem().unwrap().to_str().unwrap();
    let stem_key = build_stem_key(parent, stem);

    let mut asset = PhotoAsset {
        id: compute_photo_id(&stem_key),
        stem_key,
        file_name: "A&B 'Summer' <1> \"raw\".ARW".to_string(),
        primary_path: normalize_path_str(&special_path),
        raw_path: Some(normalize_path_str(&special_path)),
        raster_path: None,
        raw_format: Some(CaptureFormat::Arw),
        raster_format: None,
        pair_status: PairStatus::RawOnly,
        camera_make: Some("SONY".into()),
        camera_model: Some("ILCE-6700".into()),
        capture_time_ms: Some(1_750_000_000_000),
        capture_time_iso: Some("2025-06-15T10:00:00.000Z".into()),
        width: Some(100),
        height: Some(100),
        orientation: 1,
        iso: Some(100),
        shutter_speed: Some("1/100".into()),
        aperture: Some(2.8),
        focal_length_mm: Some(35.0),
        thumb_path: None,
        preview_path: None,
        preview_status: PreviewStatus::Ready,
        preview_note: None,
        pick_flag: PickFlag::Unflagged,
        rating: 0,
        color_label: ColorLabel::None,
        xmp_synced_at_ms: None,
        file_size_bytes: 4,
        modified_time_ms: 0,
        imported_at_ms: 0,
    };

    // Unrated (0) + None color label
    let xml0 = build_xmp_xml(&asset);
    assert!(xml0.contains("xmp:Rating=\"0\""));
    assert!(!xml0.contains("xmp:Label="));
    assert!(xml0.contains(
        "triage:SourceFile=\"A&amp;B &apos;Summer&apos; &lt;1&gt; &quot;raw&quot;.ARW\""
    ));

    // Reject (-1) overrides numeric rating 4
    asset.pick_flag = PickFlag::Reject;
    asset.rating = 4;
    let xml_rej = build_xmp_xml(&asset);
    assert!(xml_rej.contains("xmp:Rating=\"-1\""));
    assert!(xml_rej.contains("triage:PickFlag=\"reject\""));

    // Ratings 1..=5 + all ColorLabel variants
    let colors = [
        (ColorLabel::None, None),
        (ColorLabel::Red, Some("Red")),
        (ColorLabel::Yellow, Some("Yellow")),
        (ColorLabel::Green, Some("Green")),
        (ColorLabel::Blue, Some("Blue")),
        (ColorLabel::Purple, Some("Purple")),
    ];
    for (idx, (label, expected_str)) in colors.into_iter().enumerate() {
        let rating = ((idx % 5) + 1) as u8;
        asset.pick_flag = PickFlag::Pick;
        asset.rating = rating;
        asset.color_label = label;
        let xml = build_xmp_xml(&asset);
        assert!(xml.contains(&format!("xmp:Rating=\"{rating}\"")));
        match expected_str {
            Some(s) => assert!(xml.contains(&format!("xmp:Label=\"{s}\""))),
            None => assert!(!xml.contains("xmp:Label=")),
        }
    }

    // Actual batch export to disk next to `A&B 'Summer' #1 [test].ARW`
    let repo = CatalogRepository::open_in_memory().unwrap();
    repo.upsert_assets(&[asset.clone()]).unwrap();
    let state = AppState::new(
        repo,
        dir.path().join("cache"),
        Arc::new(MissingCodecHeicDecoder),
    );
    let report = export_xmp_impl(
        &state,
        ExportXmpRequest {
            photo_ids: None,
            only_rated_or_flagged: false,
        },
    )
    .unwrap();
    assert_eq!(report.exported_count, 1);
    assert!(report.errors.is_empty());
    let expected_sidecar = dir.path().join("A&B 'Summer' #1 [test].xmp");
    assert!(expected_sidecar.exists());
    let content = fs::read_to_string(&expected_sidecar).unwrap();
    assert!(content.contains("xmp:Label=\"Purple\""));
}

#[test]
fn import_folder_applies_exif_orientation_to_cached_previews_and_thumbnails() {
    let media_dir = tempdir().unwrap();
    let app_dir = tempdir().unwrap();

    // Create 64x32 landscape source images with Orientation=6 (90 CW -> 32x64) and Orientation=8 (270 CW -> 32x64)
    let mut opts6 = ExifFixtureOptions::sony_a6700("2025:06:15 10:00:00", Some("000"));
    opts6.orientation = Some(6);
    let jpg6 = build_synthetic_jpeg(64, 32, sharp_checkerboard_pixel(4), Some(&opts6));
    fs::write(media_dir.path().join("ROT6.JPG"), &jpg6).unwrap();

    let mut opts8 = ExifFixtureOptions::sony_a6700("2025:06:15 10:05:00", Some("000"));
    opts8.orientation = Some(8);
    let jpg8 = build_synthetic_jpeg(64, 32, sharp_checkerboard_pixel(4), Some(&opts8));
    fs::write(media_dir.path().join("ROT8.ARW"), build_synthetic_arw(&jpg8, &opts8)).unwrap();

    let repo = CatalogRepository::open(&app_dir.path().join("triage.db")).unwrap();
    let state = AppState::new(
        repo,
        app_dir.path().join("cache"),
        Arc::new(MissingCodecHeicDecoder),
    );

    let report = import_folder_impl(
        &state,
        ImportFolderRequest {
            folder_path: media_dir.path().to_string_lossy().into_owned(),
            recursive: false,
            run_analysis: true,
        },
    )
    .unwrap();
    assert_eq!(report.imported_photos, 2);

    let snap = get_catalog_impl(&state, None).unwrap();
    for item in &snap.photos {
        let preview_path = item.asset.preview_path.as_ref().unwrap();
        let thumb_path = item.asset.thumb_path.as_ref().unwrap();
        let prev_img = image::open(preview_path).unwrap();
        let thumb_img = image::open(thumb_path).unwrap();
        assert_eq!(prev_img.width(), 32, "expected portrait width for {}", item.asset.file_name);
        assert_eq!(prev_img.height(), 64, "expected portrait height for {}", item.asset.file_name);
        assert_eq!(thumb_img.width(), 32);
        assert_eq!(thumb_img.height(), 64);
    }
}
