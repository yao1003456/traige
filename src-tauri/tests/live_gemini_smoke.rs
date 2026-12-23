use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use rusqlite::{Connection, OpenFlags};
use tempfile::tempdir;

use triage_lib::analysis::{GeminiConfig, GeminiProvider, DEFAULT_GEMINI_MODEL};
use triage_lib::catalog::CatalogRepository;
use triage_lib::commands::{
    get_catalog_impl, import_folder_impl, propose_moods_impl, run_ai_culling_impl,
};
use triage_lib::ingest::heic::MissingCodecHeicDecoder;
use triage_lib::models::{ImportFolderRequest, ProposeMoodsRequest, RunAiCullingRequest};
use triage_lib::runtime::AppState;
use triage_lib::test_fixtures::{
    build_synthetic_arw, build_synthetic_jpeg, sharp_checkerboard_pixel, ExifFixtureOptions,
};

fn read_gemini_credentials_readonly() -> (String, String) {
    let local_app_data = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .expect("LOCALAPPDATA environment variable must be set on Windows");
    let live_db_path = local_app_data.join("com.triage.app").join("triage.db");

    if !live_db_path.exists() {
        panic!("Live triage database was not found at expected location");
    }

    let conn = Connection::open_with_flags(&live_db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("Failed to open live triage database strictly read-only");

    let api_key: String = conn
        .query_row(
            "SELECT value FROM app_settings WHERE key = 'ai.gemini.api_key'",
            [],
            |row| row.get(0),
        )
        .ok()
        .map(|s: String| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .expect("ai.gemini.api_key is not configured in live triage database");

    let model: String = conn
        .query_row(
            "SELECT value FROM app_settings WHERE key = 'ai.gemini.model'",
            [],
            |row| row.get(0),
        )
        .ok()
        .map(|s: String| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_GEMINI_MODEL.to_string());

    (api_key, model)
}

#[test]
#[ignore = "Live Gemini API smoke test; requires configured ai.gemini.api_key and network access"]
fn live_gemini_api_culling_and_mood_proposals_smoke() {
    let (api_key, configured_model) = read_gemini_credentials_readonly();

    let shoot_dir = tempdir().unwrap();
    let isolated_app_dir = tempdir().unwrap();
    let isolated_db = isolated_app_dir.path().join("isolated_smoke.db");
    let isolated_cache = isolated_app_dir.path().join("cache");

    // Generate deterministic synthetic Sony a6700 fixture image in an isolated folder
    let opts = ExifFixtureOptions::sony_a6700("2026:12:22 17:15:00", Some("250"));
    let warm_scene_jpg = build_synthetic_jpeg(
        256,
        192,
        |x, y| {
            // Warm sunset sky gradient over textured foreground
            if y < 96 {
                let r = (220 - (y / 2)) as u8;
                let g = (150 - (y / 3)) as u8;
                let b = (95 + (x / 4)) as u8;
                [r, g, b]
            } else {
                let base = sharp_checkerboard_pixel(8)(x, y);
                [base[0], (base[1] as u16 * 3 / 4) as u8, (base[2] / 2)]
            }
        },
        Some(&opts),
    );
    let arw_bytes = build_synthetic_arw(&warm_scene_jpg, &opts);
    fs::write(shoot_dir.path().join("SMOKE_001.JPG"), &warm_scene_jpg).unwrap();
    fs::write(shoot_dir.path().join("SMOKE_001.ARW"), &arw_bytes).unwrap();

    // Use an isolated temporary catalog so the user's live DB is never mutated
    let repo = CatalogRepository::open(&isolated_db).unwrap();
    let provider = Arc::new(GeminiProvider::new(GeminiConfig::new(
        api_key.clone(),
        Some(configured_model.clone()),
        Some(768),
    )));
    let mut state = AppState::new(repo, isolated_cache, Arc::new(MissingCodecHeicDecoder))
        .with_ai_provider(provider);

    let import_report = import_folder_impl(
        &state,
        ImportFolderRequest {
            folder_path: shoot_dir.path().to_string_lossy().to_string(),
            recursive: false,
            run_analysis: true,
        },
    )
    .unwrap();
    assert_eq!(import_report.imported_photos, 1);

    let catalog = get_catalog_impl(&state, None).unwrap();
    assert_eq!(catalog.photos.len(), 1);
    let photo_id = catalog.photos[0].asset.id.clone();

    // 1. Live AI Culling
    let mut cull_report = run_ai_culling_impl(
        &state,
        RunAiCullingRequest {
            photo_ids: Some(vec![photo_id.clone()]),
            burst_group_id: None,
            intent_prompt: Some("golden hour landscape and exposure balance".to_string()),
            skip_already_evaluated: Some(false),
            auto_apply_suggestions: Some(false),
        },
    )
    .expect("Live Gemini AI culling should succeed");

    // If configured/default model returns HTTP 404 deprecation (e.g. gemini-2.5-flash -> gemini-3.5-flash-lite),
    // retry with recommended replacement model so smoke test still verifies live API connectivity & JSON schemas.
    if cull_report
        .errors
        .iter()
        .any(|e| e.contains("HTTP 404") && e.contains("no longer available"))
    {
        eprintln!(
            "Note: configured model '{}' returned HTTP 404 (deprecated); retrying live smoke with 'gemini-3.5-flash-lite'",
            configured_model
        );
        state = state.with_ai_provider(Arc::new(GeminiProvider::new(GeminiConfig::new(
            api_key,
            Some("gemini-3.5-flash-lite".to_string()),
            Some(768),
        ))));
        cull_report = run_ai_culling_impl(
            &state,
            RunAiCullingRequest {
                photo_ids: Some(vec![photo_id.clone()]),
                burst_group_id: None,
                intent_prompt: Some("golden hour landscape and exposure balance".to_string()),
                skip_already_evaluated: Some(false),
                auto_apply_suggestions: Some(false),
            },
        )
        .expect("Live Gemini AI culling retry should succeed");
    }

    assert!(
        cull_report.errors.is_empty(),
        "Live AI culling (model={}, skipped={}) returned errors: {:?}",
        cull_report.model_id,
        cull_report.skipped_count,
        cull_report.errors
    );
    assert_eq!(
        cull_report.evaluated_count, 1,
        "Expected 1 evaluated photo (model={}, skipped={}, errors={:?})",
        cull_report.model_id, cull_report.skipped_count, cull_report.errors
    );

    let after_cull = get_catalog_impl(&state, None).unwrap();
    let eval = after_cull.photos[0]
        .ai_evaluation
        .as_ref()
        .expect("Live AI evaluation should be persisted in isolated catalog");
    assert!((0.0..=10.0).contains(&eval.aesthetic_score));
    assert!(eval.suggested_rating <= 5);

    // 2. Live AI Mood Proposals
    let mood_res = propose_moods_impl(
        &state,
        ProposeMoodsRequest {
            photo_id: photo_id.clone(),
            mood_prompt: Some("warm editorial sunset".to_string()),
            force_refresh: Some(true),
        },
    )
    .expect("Live Gemini mood proposals should succeed");

    assert_eq!(mood_res.provider_id, "gemini");
    assert_eq!(mood_res.photo_id, photo_id);
    assert!(
        (3..=4).contains(&mood_res.moods.len()),
        "Expected 3..=4 mood cards, got {}",
        mood_res.moods.len()
    );
    for mood in &mood_res.moods {
        assert!(!mood.name.trim().is_empty());
        assert!(!mood.description.trim().is_empty());
        assert_eq!(mood.recipe, mood.recipe.sanitized());
    }
}
