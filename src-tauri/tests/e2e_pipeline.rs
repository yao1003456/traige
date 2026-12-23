use std::fs;
use std::path::Path;
use std::sync::Arc;

use tempfile::tempdir;
use triage_lib::catalog::CatalogRepository;
use triage_lib::commands::{
    export_xmp_impl, get_catalog_impl, import_folder_impl, update_culling_impl,
};
use triage_lib::error::TriageError;
use triage_lib::ingest::MissingCodecHeicDecoder;
use triage_lib::models::{
    CaptureFormat, ColorLabel, ExportXmpRequest, FilterQuery, ImportFolderRequest, PairStatus,
    PhotoItem, PickFlag, PreviewStatus, SortDirection, SortField, UpdateCullingInput,
};
use triage_lib::runtime::AppState;
use triage_lib::test_fixtures::{
    build_synthetic_jpeg, distinct_scene_pixel, write_realistic_folder_fixture, ExifFixtureOptions,
};

fn find_item<'a>(photos: &'a [PhotoItem], prefix: &str) -> &'a PhotoItem {
    photos
        .iter()
        .find(|p| p.asset.file_name.starts_with(prefix))
        .unwrap_or_else(|| panic!("expected photo starting with '{prefix}'"))
}

#[test]
fn full_e2e_pipeline_persists_reopens_filters_and_exports_xmp() {
    let media_dir = tempdir().expect("media tempdir");
    let app_dir = tempdir().expect("app data tempdir");
    let fixture = write_realistic_folder_fixture(media_dir.path()).expect("write realistic fixture");

    let db_path = app_dir.path().join("triage.db");
    let cache_root = app_dir.path().join("cache");

    let repo = CatalogRepository::open(&db_path).expect("open sqlite repo");
    let state = AppState::new(repo, cache_root.clone(), Arc::new(MissingCodecHeicDecoder));

    // 1. Import realistic mixed camera folder
    let report = import_folder_impl(
        &state,
        ImportFolderRequest {
            folder_path: fixture.root.to_string_lossy().into_owned(),
            recursive: true,
            run_analysis: true,
        },
    )
    .expect("import_folder_impl succeeds");

    assert_eq!(report.total_discovered_files, 14);
    assert_eq!(report.imported_photos, 11);
    assert_eq!(report.paired_count, 3);
    assert_eq!(report.standalone_raw_count, 2);
    assert_eq!(report.standalone_raster_count, 6);
    assert_eq!(report.missing_codec_count, 1);
    assert_eq!(report.burst_group_count, 1);

    // 2. Verify catalog contents, pairing, caches, metrics, and burst ranking
    let snapshot = get_catalog_impl(&state, None).expect("get_catalog_impl");
    assert_eq!(snapshot.photos.len(), 11);
    assert_eq!(snapshot.burst_groups.len(), 1);

    let sony = find_item(&snapshot.photos, &fixture.sony_paired_stem);
    assert_eq!(sony.asset.pair_status, PairStatus::Paired);
    assert_eq!(sony.asset.raw_format, Some(CaptureFormat::Arw));
    assert_eq!(sony.asset.raster_format, Some(CaptureFormat::Jpg));
    assert_eq!(sony.asset.preview_status, PreviewStatus::Ready);
    assert!(!sony.asset.primary_path.starts_with(r"\\?\"));
    let sony_thumb = sony.asset.thumb_path.as_deref().expect("sony thumb");
    let sony_preview = sony.asset.preview_path.as_deref().expect("sony preview");
    assert!(Path::new(sony_thumb).starts_with(&cache_root.join("thumbs")));
    assert!(Path::new(sony_preview).starts_with(&cache_root.join("previews")));
    assert!(Path::new(sony_thumb).exists());
    assert!(Path::new(sony_preview).exists());

    let s25_dng_jpg = find_item(&snapshot.photos, &fixture.s25_paired_dng_jpg_stem);
    assert_eq!(s25_dng_jpg.asset.pair_status, PairStatus::Paired);
    assert_eq!(s25_dng_jpg.asset.raw_format, Some(CaptureFormat::Dng));
    assert_eq!(s25_dng_jpg.asset.raster_format, Some(CaptureFormat::Jpg));
    assert_eq!(s25_dng_jpg.asset.preview_status, PreviewStatus::Ready);

    let s25_dng_heic = find_item(&snapshot.photos, &fixture.s25_paired_dng_heic_stem);
    assert_eq!(s25_dng_heic.asset.pair_status, PairStatus::Paired);
    assert_eq!(s25_dng_heic.asset.raw_format, Some(CaptureFormat::Dng));
    assert_eq!(s25_dng_heic.asset.raster_format, Some(CaptureFormat::Heic));
    // Paired .DNG + .HEIC extracts preview from embedded DNG JPEG even when HEIC codec is missing
    assert_eq!(s25_dng_heic.asset.preview_status, PreviewStatus::Ready);

    let solo_arw = find_item(&snapshot.photos, &fixture.standalone_arw_stem);
    assert_eq!(solo_arw.asset.pair_status, PairStatus::RawOnly);
    assert_eq!(solo_arw.asset.preview_status, PreviewStatus::Ready);

    let solo_dng = find_item(&snapshot.photos, &fixture.standalone_dng_stem);
    assert_eq!(solo_dng.asset.pair_status, PairStatus::RawOnly);
    assert_eq!(solo_dng.asset.preview_status, PreviewStatus::Ready);

    let solo_jpg = find_item(&snapshot.photos, &fixture.standalone_jpg_stem);
    assert_eq!(solo_jpg.asset.pair_status, PairStatus::RasterOnly);
    assert_eq!(solo_jpg.asset.preview_status, PreviewStatus::Ready);
    let solo_jpg_analysis = solo_jpg.analysis.as_ref().expect("solo_jpg analysis");
    let hi_clip = solo_jpg_analysis
        .highlight_clipping_pct
        .expect("highlight clipping");
    let lo_clip = solo_jpg_analysis
        .shadow_clipping_pct
        .expect("shadow clipping");
    assert!(
        (hi_clip - 50.0).abs() < 0.1,
        "expected ~50% highlight clipping, got {hi_clip}"
    );
    assert!(
        (lo_clip - 25.0).abs() < 0.1,
        "expected ~25% shadow clipping, got {lo_clip}"
    );

    let solo_heic = find_item(&snapshot.photos, &fixture.standalone_heic_stem);
    assert_eq!(solo_heic.asset.pair_status, PairStatus::RasterOnly);
    assert_eq!(solo_heic.asset.preview_status, PreviewStatus::MissingCodec);
    assert!(solo_heic.asset.preview_note.is_some());
    assert!(solo_heic.asset.thumb_path.is_none());
    assert!(solo_heic.asset.preview_path.is_none());
    assert!(solo_heic.analysis.is_none());

    // Burst sequence verification
    let burst_1 = find_item(&snapshot.photos, &fixture.burst_stems[0]);
    let burst_2 = find_item(&snapshot.photos, &fixture.burst_stems[1]);
    let burst_3 = find_item(&snapshot.photos, &fixture.burst_stems[2]);
    let singleton = find_item(&snapshot.photos, &fixture.singleton_stem);

    let group = &snapshot.burst_groups[0];
    assert_eq!(group.count, 3);
    assert_eq!(group.representative_photo_id, burst_2.asset.id);
    assert_eq!(
        group.best_sharpness_photo_id.as_deref(),
        Some(burst_2.asset.id.as_str())
    );
    assert_eq!(
        group.photo_ids,
        vec![
            burst_1.asset.id.clone(),
            burst_2.asset.id.clone(),
            burst_3.asset.id.clone(),
        ]
    );

    let b1_a = burst_1.analysis.as_ref().expect("b1 analysis");
    let b2_a = burst_2.analysis.as_ref().expect("b2 analysis");
    let b3_a = burst_3.analysis.as_ref().expect("b3 analysis");
    let s_a = singleton.analysis.as_ref().expect("singleton analysis");

    assert!(b2_a.sharpness_score.unwrap() > b1_a.sharpness_score.unwrap());
    assert!(b2_a.sharpness_score.unwrap() > b3_a.sharpness_score.unwrap());
    assert_eq!(b2_a.burst_rank, Some(1));
    assert!(b2_a.is_burst_representative);
    assert!(!b1_a.is_burst_representative);
    assert!(!b3_a.is_burst_representative);
    assert!(s_a.burst_group_id.is_none());
    assert!(!s_a.is_burst_representative);

    // 3. Persist culling updates
    let updated_sony = update_culling_impl(
        &state,
        UpdateCullingInput {
            photo_id: sony.asset.id.clone(),
            pick_flag: Some(PickFlag::Pick),
            rating: Some(5),
            color_label: Some(ColorLabel::Green),
        },
    )
    .expect("update sony culling");
    assert_eq!(updated_sony.asset.pick_flag, PickFlag::Pick);
    assert_eq!(updated_sony.asset.rating, 5);
    assert_eq!(updated_sony.asset.color_label, ColorLabel::Green);

    update_culling_impl(
        &state,
        UpdateCullingInput {
            photo_id: burst_1.asset.id.clone(),
            pick_flag: Some(PickFlag::Reject),
            rating: Some(0),
            color_label: Some(ColorLabel::Red),
        },
    )
    .expect("update burst_1 culling");

    update_culling_impl(
        &state,
        UpdateCullingInput {
            photo_id: solo_heic.asset.id.clone(),
            pick_flag: None,
            rating: Some(3),
            color_label: Some(ColorLabel::Blue),
        },
    )
    .expect("update solo_heic culling");

    // 4. Reopen SQLite DB from disk and confirm full state persistence
    drop(state);
    let reopened_repo = CatalogRepository::open(&db_path).expect("reopen sqlite repo");
    let reopened_state = AppState::new(
        reopened_repo,
        cache_root.clone(),
        Arc::new(MissingCodecHeicDecoder),
    );

    let reopened_snapshot = get_catalog_impl(&reopened_state, None).expect("get reopened catalog");
    assert_eq!(reopened_snapshot.photos.len(), 11);
    assert_eq!(reopened_snapshot.burst_groups.len(), 1);
    let reopened_sony = find_item(&reopened_snapshot.photos, &fixture.sony_paired_stem);
    assert_eq!(reopened_sony.asset.pick_flag, PickFlag::Pick);
    assert_eq!(reopened_sony.asset.rating, 5);
    assert_eq!(reopened_sony.asset.color_label, ColorLabel::Green);

    // 5. Verify FilterQuery behavior (burst collapse must keep standalone non-burst photos visible!)
    let collapsed = get_catalog_impl(
        &reopened_state,
        Some(FilterQuery {
            only_burst_representatives: Some(true),
            ..Default::default()
        }),
    )
    .expect("collapsed burst filter");
    assert_eq!(collapsed.photos.len(), 9);
    assert!(collapsed
        .photos
        .iter()
        .any(|p| p.asset.id == burst_2.asset.id));
    assert!(!collapsed
        .photos
        .iter()
        .any(|p| p.asset.id == burst_1.asset.id || p.asset.id == burst_3.asset.id));
    assert!(collapsed
        .photos
        .iter()
        .any(|p| p.asset.id == singleton.asset.id));
    assert!(collapsed
        .photos
        .iter()
        .any(|p| p.asset.id == solo_heic.asset.id));

    let picks = get_catalog_impl(
        &reopened_state,
        Some(FilterQuery {
            pick_flags: Some(vec![PickFlag::Pick]),
            min_rating: Some(4),
            sort_by: Some(SortField::Rating),
            sort_dir: Some(SortDirection::Desc),
            ..Default::default()
        }),
    )
    .expect("picks filter");
    assert_eq!(picks.photos.len(), 1);
    assert_eq!(picks.photos[0].asset.id, sony.asset.id);

    // 6. Add a new frame close to SINGLETON_004 and re-import:
    //    - Preserves user culling flags/ratings/labels
    //    - Recomputes burst groups cleanly (promoting SINGLETON_004 + SINGLETON_005 into a 2nd burst)
    let singleton2_exif = ExifFixtureOptions::sony_a6700("2025:06:15 10:30:05", Some("350"));
    let singleton2_jpeg =
        build_synthetic_jpeg(64, 64, distinct_scene_pixel(1), Some(&singleton2_exif));
    fs::write(
        fixture.root.join("burst").join("SINGLETON_005.JPG"),
        singleton2_jpeg,
    )
    .expect("write second singleton frame");

    let reimport_report = import_folder_impl(
        &reopened_state,
        ImportFolderRequest {
            folder_path: fixture.root.to_string_lossy().into_owned(),
            recursive: true,
            run_analysis: true,
        },
    )
    .expect("re-import succeeds");

    assert_eq!(reimport_report.imported_photos, 12);
    assert_eq!(reimport_report.burst_group_count, 2);

    let after_reimport = get_catalog_impl(&reopened_state, None).expect("catalog after re-import");
    assert_eq!(after_reimport.photos.len(), 12);
    assert_eq!(after_reimport.burst_groups.len(), 2);

    let preserved_sony = find_item(&after_reimport.photos, &fixture.sony_paired_stem);
    assert_eq!(preserved_sony.asset.pick_flag, PickFlag::Pick);
    assert_eq!(preserved_sony.asset.rating, 5);
    assert_eq!(preserved_sony.asset.color_label, ColorLabel::Green);

    let preserved_burst1 = find_item(&after_reimport.photos, &fixture.burst_stems[0]);
    assert_eq!(preserved_burst1.asset.pick_flag, PickFlag::Reject);
    assert_eq!(preserved_burst1.asset.color_label, ColorLabel::Red);

    let preserved_heic = find_item(&after_reimport.photos, &fixture.standalone_heic_stem);
    assert_eq!(preserved_heic.asset.rating, 3);
    assert_eq!(preserved_heic.asset.color_label, ColorLabel::Blue);

    // 7. Export XMP sidecars for rated/flagged items and verify XML & xmp_synced_at_ms
    let xmp_report = export_xmp_impl(
        &reopened_state,
        ExportXmpRequest {
            photo_ids: None,
            only_rated_or_flagged: true,
        },
    )
    .expect("export_xmp_impl");

    assert_eq!(xmp_report.exported_count, 3);
    assert_eq!(xmp_report.skipped_count, 9);
    assert!(xmp_report.errors.is_empty());
    assert_eq!(xmp_report.written_paths.len(), 3);

    let sony_xmp = fs::read_to_string(fixture.root.join("DSC0001.xmp")).expect("read DSC0001.xmp");
    assert!(sony_xmp.contains("xmp:Rating=\"5\""));
    assert!(sony_xmp.contains("xmp:Label=\"Green\""));
    assert!(sony_xmp.contains("triage:PickFlag=\"pick\""));

    let reject_xmp =
        fs::read_to_string(fixture.root.join("burst").join("BURST_001.xmp")).expect("read BURST_001.xmp");
    assert!(reject_xmp.contains("xmp:Rating=\"-1\""));
    assert!(reject_xmp.contains("xmp:Label=\"Red\""));
    assert!(reject_xmp.contains("triage:PickFlag=\"reject\""));

    let heic_xmp =
        fs::read_to_string(fixture.root.join("SOLO_HEIC.xmp")).expect("read SOLO_HEIC.xmp");
    assert!(heic_xmp.contains("xmp:Rating=\"3\""));
    assert!(heic_xmp.contains("xmp:Label=\"Blue\""));
    assert!(heic_xmp.contains("triage:PickFlag=\"unflagged\""));

    let final_snap = get_catalog_impl(&reopened_state, None).expect("final catalog");
    assert!(find_item(&final_snap.photos, "DSC0001")
        .asset
        .xmp_synced_at_ms
        .is_some());
    assert!(find_item(&final_snap.photos, "BURST_001")
        .asset
        .xmp_synced_at_ms
        .is_some());
    assert!(find_item(&final_snap.photos, "SOLO_HEIC")
        .asset
        .xmp_synced_at_ms
        .is_some());
    assert!(find_item(&final_snap.photos, "SOLO_JPG")
        .asset
        .xmp_synced_at_ms
        .is_none());

    // Explicit photo_ids export with only_rated_or_flagged: false exports unflagged photo too
    let explicit_xmp = export_xmp_impl(
        &reopened_state,
        ExportXmpRequest {
            photo_ids: Some(vec![solo_jpg.asset.id.clone()]),
            only_rated_or_flagged: false,
        },
    )
    .expect("explicit export_xmp_impl");
    assert_eq!(explicit_xmp.exported_count, 1);
    assert_eq!(explicit_xmp.skipped_count, 0);
    let solo_jpg_xmp =
        fs::read_to_string(fixture.root.join("SOLO_JPG.xmp")).expect("read SOLO_JPG.xmp");
    assert!(solo_jpg_xmp.contains("xmp:Rating=\"0\""));
    assert!(!solo_jpg_xmp.contains("xmp:Label="));
}

#[test]
fn default_wic_decoder_never_panics_or_fails_import() {
    let media_dir = tempdir().expect("media tempdir");
    let app_dir = tempdir().expect("app data tempdir");
    let fixture = write_realistic_folder_fixture(media_dir.path()).expect("write fixture");

    let db_path = app_dir.path().join("triage.db");
    let cache_root = app_dir.path().join("cache");
    let state = AppState::with_default_decoders(&db_path, cache_root).expect("default app state");

    let report = import_folder_impl(
        &state,
        ImportFolderRequest {
            folder_path: fixture.root.to_string_lossy().into_owned(),
            recursive: true,
            run_analysis: true,
        },
    )
    .expect("import with WindowsWicHeicDecoder never fails");

    assert_eq!(report.imported_photos, 11);
    assert_eq!(report.burst_group_count, 1);

    let snap = get_catalog_impl(&state, None).expect("catalog");
    let solo_heic = find_item(&snap.photos, &fixture.standalone_heic_stem);
    // Synthetic stub has no HEVC bitstream: WIC reports either MissingCodec or Error cleanly.
    assert!(matches!(
        solo_heic.asset.preview_status,
        PreviewStatus::MissingCodec | PreviewStatus::Error
    ));

    // All other 10 items (including DNG+HEIC paired item) must be Ready
    let ready_count = snap
        .photos
        .iter()
        .filter(|p| p.asset.preview_status == PreviewStatus::Ready)
        .count();
    assert_eq!(ready_count, 10);
}

#[test]
fn handles_invalid_paths_and_deferred_analysis_via_cached_previews() {
    let media_dir = tempdir().expect("media tempdir");
    let app_dir = tempdir().expect("app data tempdir");
    let fixture = write_realistic_folder_fixture(media_dir.path()).expect("write fixture");

    let db_path = app_dir.path().join("triage.db");
    let cache_root = app_dir.path().join("cache");
    let state = AppState::new(
        CatalogRepository::open(&db_path).expect("open db"),
        cache_root,
        Arc::new(MissingCodecHeicDecoder),
    );

    // Empty / missing / file path validation
    assert!(matches!(
        import_folder_impl(
            &state,
            ImportFolderRequest {
                folder_path: "   ".into(),
                recursive: true,
                run_analysis: true,
            }
        ),
        Err(TriageError::InvalidInput(_))
    ));
    assert!(matches!(
        import_folder_impl(
            &state,
            ImportFolderRequest {
                folder_path: media_dir.path().join("does_not_exist").to_string_lossy().into_owned(),
                recursive: true,
                run_analysis: true,
            }
        ),
        Err(TriageError::NotFound(_))
    ));
    let file_not_dir = fixture.root.join("SOLO_JPG.JPG");
    assert!(matches!(
        import_folder_impl(
            &state,
            ImportFolderRequest {
                folder_path: file_not_dir.to_string_lossy().into_owned(),
                recursive: true,
                run_analysis: true,
            }
        ),
        Err(TriageError::InvalidInput(_))
    ));

    // First import with run_analysis: false populates cache & assets without analyses
    let first = import_folder_impl(
        &state,
        ImportFolderRequest {
            folder_path: fixture.root.to_string_lossy().into_owned(),
            recursive: true,
            run_analysis: false,
        },
    )
    .expect("import without analysis");
    assert_eq!(first.imported_photos, 11);
    assert_eq!(first.burst_group_count, 0);

    let snap1 = get_catalog_impl(&state, None).expect("snap1");
    assert!(snap1.photos.iter().all(|p| p.analysis.is_none()));
    assert!(snap1.burst_groups.is_empty());

    // Second import with run_analysis: true hits cached previews on disk (source_rgb == None)
    // and loads preview_path to compute ImageMetrics + BurstGroups
    let second = import_folder_impl(
        &state,
        ImportFolderRequest {
            folder_path: fixture.root.to_string_lossy().into_owned(),
            recursive: true,
            run_analysis: true,
        },
    )
    .expect("re-import with analysis");
    assert_eq!(second.imported_photos, 11);
    assert_eq!(second.burst_group_count, 1);

    let snap2 = get_catalog_impl(&state, None).expect("snap2");
    assert_eq!(snap2.burst_groups.len(), 1);
    let ready_analyzed = snap2
        .photos
        .iter()
        .filter(|p| p.asset.preview_status == PreviewStatus::Ready && p.analysis.is_some())
        .count();
    assert_eq!(ready_analyzed, 10);
}
