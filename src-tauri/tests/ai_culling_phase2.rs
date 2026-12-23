use std::sync::{Arc, Mutex};

use tempfile::tempdir;
use triage_lib::analysis::{
    AiBatchEvaluationRequest, AiBatchEvaluationResult, AiEvaluationRequest, AiEvaluationResult,
    AiProvider,
};
use triage_lib::catalog::CatalogRepository;
use triage_lib::commands::{
    apply_ai_suggestions_impl, get_ai_settings_impl, get_catalog_impl, import_folder_impl,
    run_ai_culling_impl, save_ai_settings_impl, update_culling_impl,
};
use triage_lib::error::TriageError;
use triage_lib::ingest::heic::MissingCodecHeicDecoder;
use triage_lib::models::{
    now_epoch_ms, ApplyAiSuggestionsRequest, FilterQuery, GazeDirection, HeadAngle,
    ImportFolderRequest, PickFlag, RunAiCullingRequest, SmileQuality, SortDirection, SortField,
    UpdateAiSettingsInput, UpdateCullingInput,
};
use triage_lib::runtime::AppState;
use triage_lib::test_fixtures::{
    build_synthetic_jpeg, sharp_checkerboard_pixel, ExifFixtureOptions,
};

struct RecordingBurstAiProvider {
    recorded_batches: Mutex<Vec<(Option<String>, Vec<String>, Option<String>)>>,
}

impl RecordingBurstAiProvider {
    fn new() -> Self {
        Self {
            recorded_batches: Mutex::new(Vec::new()),
        }
    }
}

impl AiProvider for RecordingBurstAiProvider {
    fn provider_id(&self) -> &'static str {
        "gemini"
    }

    fn model_id(&self) -> String {
        "gemini-2.5-flash".to_string()
    }

    fn is_configured(&self) -> bool {
        true
    }

    fn evaluate(&self, request: &AiEvaluationRequest) -> Result<AiEvaluationResult, TriageError> {
        Ok(AiEvaluationResult {
            photo_id: request.photo_id.clone(),
            provider_id: self.provider_id().to_string(),
            model_id: self.model_id(),
            aesthetic_score: 7.5,
            focus_subject_ok: true,
            suggested_pick: PickFlag::Pick,
            suggested_rating: 4,
            has_faces: true,
            face_count: 1,
            eyes_closed: false,
            smile_quality: SmileQuality::Candid,
            gaze_direction: GazeDirection::Away,
            head_angle: HeadAngle::Profile,
            framing_notes: "Clean candid side profile".to_string(),
            rationale: "Great candid laughing expression".to_string(),
            tags: vec!["candid laughing".to_string(), "side profile".to_string()],
            burst_ai_rank: None,
            evaluated_at_ms: now_epoch_ms(),
        })
    }

    fn evaluate_batch(
        &self,
        request: &AiBatchEvaluationRequest,
    ) -> Result<AiBatchEvaluationResult, TriageError> {
        let ids: Vec<String> = request.items.iter().map(|i| i.photo_id.clone()).collect();
        self.recorded_batches.lock().unwrap().push((
            request.burst_group_id.clone(),
            ids,
            request.intent_prompt.clone(),
        ));

        let mut evaluations = Vec::with_capacity(request.items.len());
        let is_burst = request.burst_group_id.is_some() && request.items.len() > 1;

        for (idx, req) in request.items.iter().enumerate() {
            let name = req.metadata.file_name.as_deref().unwrap_or("");
            if name.contains("BURST_1") {
                evaluations.push(AiEvaluationResult {
                    photo_id: req.photo_id.clone(),
                    provider_id: self.provider_id().to_string(),
                    model_id: self.model_id(),
                    aesthetic_score: 4.2,
                    focus_subject_ok: true,
                    suggested_pick: PickFlag::Reject,
                    suggested_rating: 1,
                    has_faces: true,
                    face_count: 1,
                    eyes_closed: true,
                    smile_quality: SmileQuality::Awkward,
                    gaze_direction: GazeDirection::Down,
                    head_angle: HeadAngle::Front,
                    framing_notes: "Subject blinking".to_string(),
                    rationale: "Closed eyes mid-blink".to_string(),
                    tags: vec!["eyes closed".to_string(), "blink".to_string()],
                    burst_ai_rank: if is_burst { Some(2) } else { None },
                    evaluated_at_ms: now_epoch_ms(),
                });
            } else if name.contains("BURST_2") {
                evaluations.push(AiEvaluationResult {
                    photo_id: req.photo_id.clone(),
                    provider_id: self.provider_id().to_string(),
                    model_id: self.model_id(),
                    aesthetic_score: 9.4,
                    focus_subject_ok: true,
                    suggested_pick: PickFlag::Pick,
                    suggested_rating: 5,
                    has_faces: true,
                    face_count: 1,
                    eyes_closed: false,
                    smile_quality: SmileQuality::Natural,
                    gaze_direction: GazeDirection::Camera,
                    head_angle: HeadAngle::ThreeQuarter,
                    framing_notes: "Flattering 3/4 portrait with eye contact".to_string(),
                    rationale: "Sharp eyes and warm natural smile".to_string(),
                    tags: vec![
                        "natural smile".to_string(),
                        "sharp eyes".to_string(),
                        "golden hour".to_string(),
                    ],
                    burst_ai_rank: if is_burst { Some(1) } else { None },
                    evaluated_at_ms: now_epoch_ms(),
                });
            } else {
                let mut eval = self.evaluate(req)?;
                if is_burst {
                    eval.burst_ai_rank = Some((idx + 1) as u32);
                }
                evaluations.push(eval);
            }
        }

        let burst_winner_photo_id = if is_burst {
            evaluations
                .iter()
                .find(|e| e.burst_ai_rank == Some(1))
                .map(|e| e.photo_id.clone())
        } else {
            None
        };

        Ok(AiBatchEvaluationResult {
            evaluations,
            burst_winner_photo_id,
            usage: Default::default(),
        })
    }
}

#[test]
fn phase2_ai_culling_burst_filters_persistence_and_settings_e2e() {
    let shoot_dir = tempdir().unwrap();
    let app_dir = tempdir().unwrap();
    let db_path = app_dir.path().join("triage.db");
    let cache_root = app_dir.path().join("cache");

    // Two burst frames (300ms apart, identical pHash) + one standalone frame (5 minutes later)
    let b1 = build_synthetic_jpeg(
        160,
        120,
        sharp_checkerboard_pixel(6),
        Some(&ExifFixtureOptions::sony_a6700(
            "2026:12:20 17:10:00",
            Some("100"),
        )),
    );
    let b2 = build_synthetic_jpeg(
        160,
        120,
        sharp_checkerboard_pixel(6),
        Some(&ExifFixtureOptions::sony_a6700(
            "2026:12:20 17:10:00",
            Some("400"),
        )),
    );
    let solo = build_synthetic_jpeg(
        160,
        120,
        |x, y| {
            let r = ((x * 255) / 160) as u8;
            let g = ((y * 255) / 120) as u8;
            [r, g, 128u8]
        },
        Some(&ExifFixtureOptions::samsung_s25_ultra(
            "2026:12:20 17:15:00",
            Some("000"),
        )),
    );

    std::fs::write(shoot_dir.path().join("BURST_1.JPG"), &b1).unwrap();
    std::fs::write(shoot_dir.path().join("BURST_2.JPG"), &b2).unwrap();
    std::fs::write(shoot_dir.path().join("SOLO_CANDID.JPG"), &solo).unwrap();

    let repo = CatalogRepository::open(&db_path).unwrap();
    let recording_provider = Arc::new(RecordingBurstAiProvider::new());
    let state = AppState::new(repo, cache_root.clone(), Arc::new(MissingCodecHeicDecoder))
        .with_ai_provider(recording_provider.clone());

    let import_report = import_folder_impl(
        &state,
        ImportFolderRequest {
            folder_path: shoot_dir.path().to_string_lossy().to_string(),
            recursive: true,
            run_analysis: true,
        },
    )
    .unwrap();
    assert_eq!(import_report.imported_photos, 3);
    assert_eq!(import_report.burst_group_count, 1);

    // Manually star SOLO_CANDID before AI auto-apply so we verify user picks are preserved.
    let initial = get_catalog_impl(&state, None).unwrap();
    let solo_item = initial
        .photos
        .iter()
        .find(|p| p.asset.file_name.contains("SOLO_CANDID"))
        .unwrap();
    update_culling_impl(
        &state,
        UpdateCullingInput {
            photo_id: solo_item.asset.id.clone(),
            pick_flag: Some(PickFlag::Pick),
            rating: Some(3),
            color_label: None,
        },
    )
    .unwrap();

    // Run Phase 2 AI culling across the catalog
    let ai_report = run_ai_culling_impl(
        &state,
        RunAiCullingRequest {
            photo_ids: None,
            burst_group_id: None,
            intent_prompt: Some("natural smile and sharp eyes".to_string()),
            skip_already_evaluated: Some(false),
            auto_apply_suggestions: Some(true),
        },
    )
    .unwrap();

    assert_eq!(ai_report.evaluated_count, 3);
    assert_eq!(ai_report.bursts_evaluated, 1);
    assert_eq!(ai_report.auto_applied_count, 2); // BURST_1 + BURST_2; SOLO_CANDID already manually rated
    assert!(ai_report.errors.is_empty());

    // Confirm multi-image burst went in ONE batch call with both burst frames together
    let batches = recording_provider.recorded_batches.lock().unwrap();
    assert_eq!(batches.len(), 2);
    assert!(batches[0].0.is_some());
    assert_eq!(batches[0].1.len(), 2);
    assert_eq!(batches[0].2.as_deref(), Some("natural smile and sharp eyes"));
    assert!(batches[1].0.is_none());
    assert_eq!(batches[1].1.len(), 1);

    // Reopen DB from disk to verify persistence and test smart AI filters
    let reopened_repo = CatalogRepository::open(&db_path).unwrap();
    let reopened_state = AppState::new(
        reopened_repo,
        cache_root,
        Arc::new(MissingCodecHeicDecoder),
    );

    // Filter 1: No blinks
    let no_blinks = get_catalog_impl(
        &reopened_state,
        Some(FilterQuery {
            exclude_eyes_closed: Some(true),
            ..Default::default()
        }),
    )
    .unwrap();
    assert_eq!(no_blinks.photos.len(), 2);
    assert!(no_blinks
        .photos
        .iter()
        .all(|p| !p.ai_evaluation.as_ref().unwrap().eyes_closed));

    // Filter 2: Natural smile + 3/4 head angle
    let portrait_winners = get_catalog_impl(
        &reopened_state,
        Some(FilterQuery {
            smile_qualities: Some(vec![SmileQuality::Natural]),
            head_angles: Some(vec![HeadAngle::ThreeQuarter]),
            ..Default::default()
        }),
    )
    .unwrap();
    assert_eq!(portrait_winners.photos.len(), 1);
    assert!(portrait_winners.photos[0]
        .asset
        .file_name
        .contains("BURST_2"));

    // Filter 3: AI Best per burst (returns BURST_2 + SOLO_CANDID)
    let ai_best = get_catalog_impl(
        &reopened_state,
        Some(FilterQuery {
            only_ai_best_in_burst: Some(true),
            ..Default::default()
        }),
    )
    .unwrap();
    assert_eq!(ai_best.photos.len(), 2);
    assert!(ai_best
        .photos
        .iter()
        .all(|p| !p.asset.file_name.contains("BURST_1")));

    // Filter 4: Natural-language search across AI tags & rationale
    let candid_search = get_catalog_impl(
        &reopened_state,
        Some(FilterQuery {
            search_text: Some("candid laughing".to_string()),
            ..Default::default()
        }),
    )
    .unwrap();
    assert_eq!(candid_search.photos.len(), 1);
    assert!(candid_search.photos[0]
        .asset
        .file_name
        .contains("SOLO_CANDID"));

    // Sort by AI Aesthetic Score descending -> BURST_2 (9.4), SOLO (7.5), BURST_1 (4.2)
    let by_ai = get_catalog_impl(
        &reopened_state,
        Some(FilterQuery {
            sort_by: Some(SortField::AestheticScore),
            sort_dir: Some(SortDirection::Desc),
            ..Default::default()
        }),
    )
    .unwrap();
    assert!(by_ai.photos[0].asset.file_name.contains("BURST_2"));
    assert!(by_ai.photos[1].asset.file_name.contains("SOLO_CANDID"));
    assert!(by_ai.photos[2].asset.file_name.contains("BURST_1"));

    // Verify SOLO_CANDID retained its manual rating (3), then apply with overwrite_existing: true
    assert_eq!(by_ai.photos[1].asset.rating, 3);
    let apply_report = apply_ai_suggestions_impl(
        &reopened_state,
        ApplyAiSuggestionsRequest {
            photo_ids: Some(vec![solo_item.asset.id.clone()]),
            overwrite_existing: true,
            reject_blinks: true,
        },
    )
    .unwrap();
    assert_eq!(apply_report.updated_count, 1);
    let after_apply = get_catalog_impl(&reopened_state, None).unwrap();
    let updated_solo = after_apply
        .photos
        .iter()
        .find(|p| p.asset.id == solo_item.asset.id)
        .unwrap();
    assert_eq!(updated_solo.asset.rating, 4);

    // Settings persistence & key masking
    let saved = save_ai_settings_impl(
        &reopened_state,
        UpdateAiSettingsInput {
            provider: Some("gemini".to_string()),
            model: Some("gemini-2.5-pro".to_string()),
            api_key: Some("AIzaSySecretKey123456".to_string()),
            max_image_edge: Some(1024),
            auto_apply_suggestions: Some(true),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(saved.api_key_configured);
    assert_eq!(saved.api_key_preview.as_deref(), Some("AIza••••3456"));
    assert_eq!(saved.model, "gemini-2.5-pro");
    assert_eq!(saved.max_image_edge, 1024);
    assert!(saved.auto_apply_suggestions);

    // Clear API key
    let cleared = save_ai_settings_impl(
        &reopened_state,
        UpdateAiSettingsInput {
            api_key: Some(String::new()),
            ..Default::default()
        },
    )
    .unwrap();
    let reloaded = get_ai_settings_impl(&reopened_state).unwrap();
    assert_eq!(cleared.api_key_source, reloaded.api_key_source);
}
