use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::analysis::gemini::{MAX_AI_IMAGE_EDGE, MIN_AI_IMAGE_EDGE};
use crate::analysis::{
    self, mask_api_key, parse_phash_hex, AiBatchEvaluationRequest, AiEvaluationRequest,
    AiMetadataSummary, AiMoodRequest, AiMoodResponse, AiProvider, BurstCandidate, GeminiConfig,
    GeminiProvider, NoopAiProvider, OllamaConfig, OllamaProvider, DEFAULT_AI_MAX_IMAGE_EDGE,
    DEFAULT_GEMINI_MODEL, DEFAULT_OLLAMA_ENDPOINT, DEFAULT_OLLAMA_MODEL,
};
use crate::catalog::CatalogRepository;
use crate::edit_recipe::{compute_auto_exposure_ev, compute_mean_linear_luma};
use crate::error::TriageError;
use crate::export;
use crate::ingest::{self, ExifToolHook};
use crate::models::{
    estimate_ai_cost_usd, normalize_path_str, now_epoch_ms, AiCullingProgressEvent,
    AiSettingsView, AiTokenUsage, AiUsageSummary, AnalysisResult, ApplyAiSuggestionsReport,
    ApplyAiSuggestionsRequest, BatchExportJpegReport, BatchExportJpegRequest, CatalogSnapshot,
    ExportLutReport, ExportLutRequest, ExportTiffReport, ExportTiffRequest, ExportXmpReport,
    ExportXmpRequest, FilterQuery, ImportFolderReport, ImportFolderRequest, ImportProgressEvent,
    PhotoItem, PickFlag, ProposeMoodsRequest, RunAiCullingReport, RunAiCullingRequest,
    SaveEditRecipeInput, SyncLookReport, SyncLookRequest, UpdateAiSettingsInput,
    UpdateCullingInput,
};
#[cfg(test)]
use crate::models::{PhotoAsset, PreviewStatus};
use crate::preview;
use crate::runtime::AppState;

const SETTING_AI_PROVIDER: &str = "ai.provider";
const SETTING_GEMINI_API_KEY: &str = "ai.gemini.api_key";
const SETTING_GEMINI_MODEL: &str = "ai.gemini.model";
const SETTING_OLLAMA_ENDPOINT: &str = "ai.ollama.endpoint";
const SETTING_OLLAMA_MODEL: &str = "ai.ollama.model";
const SETTING_AI_MAX_EDGE: &str = "ai.max_image_edge";
const SETTING_AI_AUTO_APPLY: &str = "ai.auto_apply_suggestions";
const STANDALONE_AI_BATCH_SIZE: usize = 6;
const GEMINI_AI_CONCURRENCY: usize = 3;
const AI_MAX_RETRIES: usize = 3;
const DEFAULT_RETRY_BASE_DELAY_MS: u64 = 2_000;
const MAX_RETRY_DELAY_MS: u64 = 15_000;

pub fn import_folder_impl(
    state: &AppState,
    request: ImportFolderRequest,
) -> Result<ImportFolderReport, TriageError> {
    import_folder_with_progress(state, request, None)
}

pub fn import_folder_with_progress(
    state: &AppState,
    request: ImportFolderRequest,
    on_progress: Option<&(dyn Fn(ImportProgressEvent) + Send + Sync)>,
) -> Result<ImportFolderReport, TriageError> {
    let trimmed = request.folder_path.trim();
    if trimmed.is_empty() {
        return Err(TriageError::InvalidInput(
            "folderPath cannot be empty".to_string(),
        ));
    }

    let folder = Path::new(trimmed);
    if !folder.exists() {
        return Err(TriageError::NotFound(format!(
            "folder does not exist: {}",
            folder.display()
        )));
    }
    if !folder.is_dir() {
        return Err(TriageError::InvalidInput(format!(
            "path is not a directory: {}",
            folder.display()
        )));
    }

    if let Some(cb) = on_progress {
        cb(ImportProgressEvent {
            stage: "scanning".to_string(),
            completed: 0,
            total: 0,
            current_file: None,
        });
    }

    let exiftool = ExifToolHook::new();
    let scan_cb = on_progress.map(|cb| {
        move |done: usize, total: usize, file: Option<&str>| {
            cb(ImportProgressEvent {
                stage: "scanning".to_string(),
                completed: done,
                total,
                current_file: file.map(ToOwned::to_owned),
            });
        }
    });
    let scan = ingest::scan_folder_with_progress(
        folder,
        request.recursive,
        Some(&exiftool),
        scan_cb
            .as_ref()
            .map(|f| f as &(dyn Fn(usize, usize, Option<&str>) + Send + Sync)),
    )?;
    let mut warnings = scan.warnings;

    let complete_analyzed_ids: HashSet<String> = if request.run_analysis {
        state
            .repo
            .list_all_items()?
            .into_iter()
            .filter_map(|item| {
                item.analysis.and_then(|a| {
                    if a.phash_hex.is_some() && a.sharpness_score.is_some() {
                        Some(a.photo_id)
                    } else {
                        None
                    }
                })
            })
            .collect()
    } else {
        HashSet::new()
    };

    let cache_cb = on_progress.map(|cb| {
        move |done: usize, total: usize, file: Option<&str>| {
            cb(ImportProgressEvent {
                stage: "importing".to_string(),
                completed: done,
                total,
                current_file: file.map(ToOwned::to_owned),
            });
        }
    });

    let cache_report = preview::generate_preview_cache_streaming(
        scan.assets,
        &scan.embedded_jpegs,
        &complete_analyzed_ids,
        request.run_analysis,
        &state.cache_root,
        Arc::clone(&state.heic_decoder),
        cache_cb
            .as_ref()
            .map(|f| f as &(dyn Fn(usize, usize, Option<&str>) + Send + Sync)),
    )?;
    warnings.extend(cache_report.warnings);

    let imported_photos = cache_report.items.len();
    let analyzed_at_ms = now_epoch_ms();
    let mut assets = Vec::with_capacity(imported_photos);
    let mut analyses = Vec::new();

    for item in cache_report.items {
        if let Some(metrics) = item.metrics {
            analyses.push(AnalysisResult {
                photo_id: item.asset.id.clone(),
                phash_hex: Some(metrics.phash_hex),
                sharpness_score: Some(metrics.sharpness_score),
                laplacian_variance: Some(metrics.laplacian_variance),
                tenengrad_score: Some(metrics.tenengrad_score),
                highlight_clipping_pct: Some(metrics.highlight_clipping_pct),
                shadow_clipping_pct: Some(metrics.shadow_clipping_pct),
                burst_group_id: None,
                burst_rank: None,
                is_burst_representative: false,
                analyzed_at_ms,
            });
        }
        assets.push(item.asset);
    }

    state.repo.upsert_assets(&assets)?;

    let burst_group_count = if request.run_analysis {
        if let Some(cb) = on_progress {
            cb(ImportProgressEvent {
                stage: "bursts".to_string(),
                completed: imported_photos,
                total: imported_photos,
                current_file: None,
            });
        }

        state.repo.upsert_analyses(&analyses)?;

        let all_items = state.repo.list_all_items()?;
        let candidates: Vec<BurstCandidate> = all_items
            .iter()
            .map(|item| BurstCandidate {
                photo_id: item.asset.id.clone(),
                file_name: item.asset.file_name.clone(),
                capture_time_ms: item.asset.capture_time_ms,
                phash: item
                    .analysis
                    .as_ref()
                    .and_then(|a| a.phash_hex.as_deref())
                    .and_then(parse_phash_hex),
                sharpness_score: item.analysis.as_ref().and_then(|a| a.sharpness_score),
                highlight_clipping_pct: item
                    .analysis
                    .as_ref()
                    .and_then(|a| a.highlight_clipping_pct),
            })
            .collect();

        let burst_out = analysis::group_bursts(&candidates);
        let member_assignments: Vec<(String, Option<String>, Option<u32>, bool)> = burst_out
            .assignments
            .iter()
            .map(|a| {
                (
                    a.photo_id.clone(),
                    Some(a.burst_group_id.clone()),
                    Some(a.burst_rank),
                    a.is_burst_representative,
                )
            })
            .collect();

        state
            .repo
            .replace_burst_groups(&burst_out.burst_groups, &member_assignments)?;

        burst_out.burst_groups.len()
    } else {
        state.repo.query_catalog(None)?.burst_groups.len()
    };

    Ok(ImportFolderReport {
        folder_path: scan.folder_path,
        total_discovered_files: scan.total_discovered_files,
        imported_photos,
        paired_count: scan.paired_count,
        standalone_raw_count: scan.standalone_raw_count,
        standalone_raster_count: scan.standalone_raster_count,
        burst_group_count,
        missing_codec_count: cache_report.missing_codec_count,
        warnings,
    })
}

pub fn get_catalog_impl(
    state: &AppState,
    filter: Option<FilterQuery>,
) -> Result<CatalogSnapshot, TriageError> {
    state.repo.query_catalog(filter.as_ref())
}

pub fn update_culling_impl(
    state: &AppState,
    input: UpdateCullingInput,
) -> Result<PhotoItem, TriageError> {
    state.repo.update_culling(&input)
}

pub fn export_xmp_impl(
    state: &AppState,
    request: ExportXmpRequest,
) -> Result<ExportXmpReport, TriageError> {
    export::export_xmp_batch(&state.repo, &request)
}

struct ResolvedAiSettings {
    provider: String,
    gemini_model: String,
    ollama_endpoint: String,
    ollama_model: String,
    api_key: String,
    api_key_source: String,
    max_image_edge: u32,
    auto_apply_suggestions: bool,
}

impl ResolvedAiSettings {
    fn active_model(&self) -> String {
        if self.provider == "ollama" {
            self.ollama_model.clone()
        } else {
            self.gemini_model.clone()
        }
    }
}

fn resolve_ai_settings(repo: &CatalogRepository) -> ResolvedAiSettings {
    let provider = repo
        .get_setting(SETTING_AI_PROVIDER)
        .ok()
        .flatten()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "gemini".to_string());

    let gemini_model = repo
        .get_setting(SETTING_GEMINI_MODEL)
        .ok()
        .flatten()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_GEMINI_MODEL.to_string());

    let ollama_endpoint = repo
        .get_setting(SETTING_OLLAMA_ENDPOINT)
        .ok()
        .flatten()
        .map(|s| s.trim().trim_end_matches('/').to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_OLLAMA_ENDPOINT.to_string());

    let ollama_model = repo
        .get_setting(SETTING_OLLAMA_MODEL)
        .ok()
        .flatten()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_OLLAMA_MODEL.to_string());

    let stored_key = repo
        .get_setting(SETTING_GEMINI_API_KEY)
        .ok()
        .flatten()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let (api_key, api_key_source) = match stored_key {
        Some(k) => (k, "settings".to_string()),
        None => match std::env::var("GEMINI_API_KEY")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        {
            Some(env_k) => (env_k, "env".to_string()),
            None => (String::new(), "none".to_string()),
        },
    };

    let max_image_edge = repo
        .get_setting(SETTING_AI_MAX_EDGE)
        .ok()
        .flatten()
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(DEFAULT_AI_MAX_IMAGE_EDGE)
        .clamp(MIN_AI_IMAGE_EDGE, MAX_AI_IMAGE_EDGE);

    let auto_apply_suggestions = repo
        .get_setting(SETTING_AI_AUTO_APPLY)
        .ok()
        .flatten()
        .map(|s| s.eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    ResolvedAiSettings {
        provider,
        gemini_model,
        ollama_endpoint,
        ollama_model,
        api_key,
        api_key_source,
        max_image_edge,
        auto_apply_suggestions,
    }
}

pub fn build_ai_provider_from_repo(repo: &CatalogRepository) -> Arc<dyn AiProvider> {
    let cfg = resolve_ai_settings(repo);
    match cfg.provider.as_str() {
        "gemini" => Arc::new(GeminiProvider::new(GeminiConfig::new(
            cfg.api_key,
            Some(cfg.gemini_model),
            Some(cfg.max_image_edge),
        ))),
        "ollama" => Arc::new(OllamaProvider::new(OllamaConfig::new(
            Some(cfg.ollama_endpoint),
            Some(cfg.ollama_model),
            Some(cfg.max_image_edge),
        ))),
        _ => Arc::new(NoopAiProvider),
    }
}

pub fn get_ai_settings_impl(state: &AppState) -> Result<AiSettingsView, TriageError> {
    let cfg = resolve_ai_settings(&state.repo);
    let api_key_configured = !cfg.api_key.is_empty();
    let api_key_preview = mask_api_key(&cfg.api_key);
    let model = cfg.active_model();
    Ok(AiSettingsView {
        provider: cfg.provider,
        model,
        api_key_configured,
        api_key_preview,
        api_key_source: cfg.api_key_source,
        max_image_edge: cfg.max_image_edge,
        auto_apply_suggestions: cfg.auto_apply_suggestions,
        ollama_endpoint: cfg.ollama_endpoint,
        ollama_model: cfg.ollama_model,
    })
}

pub fn save_ai_settings_impl(
    state: &AppState,
    input: UpdateAiSettingsInput,
) -> Result<AiSettingsView, TriageError> {
    let target_provider = if let Some(ref provider) = input.provider {
        let normalized = provider.trim().to_ascii_lowercase();
        if normalized != "gemini" && normalized != "ollama" && normalized != "noop" {
            return Err(TriageError::InvalidInput(format!(
                "Unsupported AI provider '{normalized}'. Expected 'gemini', 'ollama', or 'noop'."
            )));
        }
        state.repo.set_setting(SETTING_AI_PROVIDER, &normalized)?;
        normalized
    } else {
        resolve_ai_settings(&state.repo).provider
    };

    if let Some(endpoint) = input.ollama_endpoint {
        let trimmed = endpoint.trim().trim_end_matches('/');
        if trimmed.is_empty() {
            state.repo.delete_setting(SETTING_OLLAMA_ENDPOINT)?;
        } else {
            state.repo.set_setting(SETTING_OLLAMA_ENDPOINT, trimmed)?;
        }
    }

    let explicit_ollama_model = input.ollama_model.is_some();
    if let Some(ollama_model) = input.ollama_model {
        let trimmed = ollama_model.trim();
        if trimmed.is_empty() {
            state.repo.delete_setting(SETTING_OLLAMA_MODEL)?;
        } else {
            state.repo.set_setting(SETTING_OLLAMA_MODEL, trimmed)?;
        }
    }

    if let Some(model) = input.model {
        let trimmed = model.trim();
        if target_provider == "ollama" {
            if !explicit_ollama_model {
                if trimmed.is_empty() {
                    state.repo.delete_setting(SETTING_OLLAMA_MODEL)?;
                } else {
                    state.repo.set_setting(SETTING_OLLAMA_MODEL, trimmed)?;
                }
            }
        } else if trimmed.is_empty() {
            state.repo.delete_setting(SETTING_GEMINI_MODEL)?;
        } else {
            state.repo.set_setting(SETTING_GEMINI_MODEL, trimmed)?;
        }
    }

    if let Some(api_key) = input.api_key {
        let trimmed = api_key.trim();
        if trimmed.is_empty() {
            state.repo.delete_setting(SETTING_GEMINI_API_KEY)?;
        } else {
            state.repo.set_setting(SETTING_GEMINI_API_KEY, trimmed)?;
        }
    }

    if let Some(edge) = input.max_image_edge {
        let clamped = edge.clamp(MIN_AI_IMAGE_EDGE, MAX_AI_IMAGE_EDGE);
        state
            .repo
            .set_setting(SETTING_AI_MAX_EDGE, &clamped.to_string())?;
    }

    if let Some(auto_apply) = input.auto_apply_suggestions {
        state.repo.set_setting(
            SETTING_AI_AUTO_APPLY,
            if auto_apply { "true" } else { "false" },
        )?;
    }

    state.reload_ai_provider()?;
    get_ai_settings_impl(state)
}

fn resolve_ai_preview_path(item: &PhotoItem) -> Option<PathBuf> {
    for candidate in [
        item.asset.preview_path.as_deref(),
        item.asset.thumb_path.as_deref(),
        item.asset.raster_path.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        let p = PathBuf::from(candidate);
        if p.exists() {
            return Some(p);
        }
    }
    None
}

fn build_eval_request(
    item: &PhotoItem,
    preview_path: PathBuf,
    intent_prompt: Option<&str>,
) -> AiEvaluationRequest {
    let a = item.analysis.as_ref();
    AiEvaluationRequest {
        photo_id: item.asset.id.clone(),
        preview_path,
        metadata: AiMetadataSummary {
            file_name: Some(item.asset.file_name.clone()),
            camera_model: item.asset.camera_model.clone(),
            iso: item.asset.iso,
            shutter_speed: item.asset.shutter_speed.clone(),
            aperture: item.asset.aperture,
            sharpness_score: a.and_then(|x| x.sharpness_score),
            laplacian_variance: a.and_then(|x| x.laplacian_variance),
            tenengrad_score: a.and_then(|x| x.tenengrad_score),
            highlight_clipping_pct: a.and_then(|x| x.highlight_clipping_pct),
            shadow_clipping_pct: a.and_then(|x| x.shadow_clipping_pct),
            burst_group_id: a.and_then(|x| x.burst_group_id.clone()),
            local_burst_rank: a.and_then(|x| x.burst_rank),
        },
        prompt_profile: intent_prompt.map(ToOwned::to_owned),
    }
}

fn unconfigured_provider_message(provider: &Arc<dyn AiProvider>) -> String {
    match provider.provider_id() {
        "gemini" => {
            "Gemini API key is not configured. Open AI Settings to enter your API key.".to_string()
        }
        "ollama" => {
            "Ollama endpoint and model are not configured. Open AI Settings to configure Ollama."
                .to_string()
        }
        other => format!(
            "AI provider '{other}' is not configured. Open AI Settings to select Gemini or Ollama."
        ),
    }
}

struct AiCullingRunGuard<'a> {
    active: &'a AtomicBool,
    cancel: &'a AtomicBool,
}

impl<'a> AiCullingRunGuard<'a> {
    fn acquire(state: &'a AppState) -> Result<Self, TriageError> {
        state
            .ai_culling_active
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .map_err(|_| {
                TriageError::InvalidInput("Auto-culling is already running.".to_string())
            })?;
        state.ai_culling_cancel.store(false, Ordering::SeqCst);
        Ok(Self {
            active: &state.ai_culling_active,
            cancel: &state.ai_culling_cancel,
        })
    }
}

impl Drop for AiCullingRunGuard<'_> {
    fn drop(&mut self) {
        self.cancel.store(false, Ordering::SeqCst);
        self.active.store(false, Ordering::SeqCst);
    }
}

fn is_fatal_ai_error(err: &TriageError) -> bool {
    match err {
        TriageError::NotConfigured(_) => true,
        TriageError::AiProvider(msg) => {
            let lower = msg.to_ascii_lowercase();
            lower.contains("http 401")
                || lower.contains("http 403")
                || lower.contains("http 404")
                || lower.contains("authentication failed")
                || lower.contains("api key not valid")
        }
        _ => false,
    }
}

fn is_retryable_ai_error(err: &TriageError) -> bool {
    match err {
        TriageError::Network(_) => true,
        TriageError::AiProvider(msg) => {
            let lower = msg.to_ascii_lowercase();
            lower.contains("429")
                || lower.contains("rate limit")
                || lower.contains("resource_exhausted")
                || lower.contains("http 500")
                || lower.contains("http 502")
                || lower.contains("http 503")
                || lower.contains("http 504")
                || lower.contains("unavailable")
                || lower.contains("overloaded")
        }
        _ => false,
    }
}

fn sleep_with_cancel(delay_ms: u64, cancel: &AtomicBool, fatal_abort: &AtomicBool) -> bool {
    let mut remaining = delay_ms;
    while remaining > 0 {
        if cancel.load(Ordering::SeqCst) || fatal_abort.load(Ordering::SeqCst) {
            return true;
        }
        let slice = remaining.min(50);
        std::thread::sleep(Duration::from_millis(slice));
        remaining -= slice;
    }
    cancel.load(Ordering::SeqCst) || fatal_abort.load(Ordering::SeqCst)
}

#[derive(Default)]
struct CullingAccumulator {
    completed_photos: usize,
    evaluated_count: usize,
    bursts_evaluated: usize,
    auto_applied_count: usize,
    api_calls: usize,
    usage: AiTokenUsage,
    estimated_cost_usd: f64,
    errors: Vec<String>,
}

impl CullingAccumulator {
    fn snapshot_event(
        &self,
        stage: &str,
        total: usize,
        skipped_count: usize,
        current_note: Option<String>,
    ) -> AiCullingProgressEvent {
        AiCullingProgressEvent {
            stage: stage.to_string(),
            completed: self.completed_photos.min(total),
            total,
            evaluated_count: self.evaluated_count,
            skipped_count,
            bursts_evaluated: self.bursts_evaluated,
            error_count: self.errors.len(),
            api_calls: self.api_calls,
            input_tokens: self.usage.input_tokens,
            output_tokens: self.usage.output_tokens,
            total_tokens: self.usage.total_tokens,
            estimated_cost_usd: self.estimated_cost_usd,
            current_note,
        }
    }
}

struct CullingWorkUnit {
    burst_group_id: Option<String>,
    members: Vec<(PhotoItem, AiEvaluationRequest)>,
}

pub fn run_ai_culling_impl(
    state: &AppState,
    request: RunAiCullingRequest,
) -> Result<RunAiCullingReport, TriageError> {
    run_ai_culling_with_progress(state, request, None)
}

pub fn run_ai_culling_with_progress(
    state: &AppState,
    request: RunAiCullingRequest,
    on_progress: Option<&(dyn Fn(AiCullingProgressEvent) + Send + Sync)>,
) -> Result<RunAiCullingReport, TriageError> {
    run_ai_culling_internal(state, request, on_progress, DEFAULT_RETRY_BASE_DELAY_MS)
}

fn run_ai_culling_internal(
    state: &AppState,
    request: RunAiCullingRequest,
    on_progress: Option<&(dyn Fn(AiCullingProgressEvent) + Send + Sync)>,
    retry_base_delay_ms: u64,
) -> Result<RunAiCullingReport, TriageError> {
    let provider = state.current_ai_provider()?;
    if !provider.is_configured() {
        return Err(TriageError::NotConfigured(unconfigured_provider_message(&provider)));
    }

    let _run_guard = AiCullingRunGuard::acquire(state)?;
    let cancel_flag = &state.ai_culling_cancel;
    let fatal_abort = AtomicBool::new(false);

    let settings = resolve_ai_settings(&state.repo);
    let auto_apply = request
        .auto_apply_suggestions
        .unwrap_or(settings.auto_apply_suggestions);
    let intent_prompt = request
        .intent_prompt
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let skip_already = request.skip_already_evaluated.unwrap_or(false);

    let all_items = state.repo.list_all_items()?;
    let id_filter: Option<HashSet<String>> = request
        .photo_ids
        .as_ref()
        .filter(|ids| !ids.is_empty())
        .map(|ids| ids.iter().cloned().collect());

    let scoped_items: Vec<PhotoItem> = all_items
        .into_iter()
        .filter(|item| {
            if let Some(ref gid) = request.burst_group_id {
                return item
                    .analysis
                    .as_ref()
                    .and_then(|a| a.burst_group_id.as_deref())
                    == Some(gid.as_str());
            }
            if let Some(ref ids) = id_filter {
                return ids.contains(&item.asset.id);
            }
            true
        })
        .collect();

    let mut skipped_count = 0usize;
    let mut burst_buckets: BTreeMap<String, Vec<(PhotoItem, AiEvaluationRequest)>> =
        BTreeMap::new();
    let mut standalone: Vec<(PhotoItem, AiEvaluationRequest)> = Vec::new();

    for item in scoped_items {
        if skip_already && item.ai_evaluation.is_some() {
            skipped_count += 1;
            continue;
        }
        let Some(preview_path) = resolve_ai_preview_path(&item) else {
            skipped_count += 1;
            continue;
        };
        let eval_req = build_eval_request(&item, preview_path, intent_prompt.as_deref());
        if let Some(gid) = item
            .analysis
            .as_ref()
            .and_then(|a| a.burst_group_id.clone())
        {
            burst_buckets.entry(gid).or_default().push((item, eval_req));
        } else {
            standalone.push((item, eval_req));
        }
    }

    // Single-photo bursts in the current selection get evaluated alongside standalone photos.
    let mut burst_units: Vec<CullingWorkUnit> = Vec::new();
    for (gid, members) in burst_buckets {
        if members.len() >= 2 {
            burst_units.push(CullingWorkUnit {
                burst_group_id: Some(gid),
                members,
            });
        } else {
            standalone.extend(members);
        }
    }

    let standalone_units: Vec<CullingWorkUnit> = standalone
        .chunks(STANDALONE_AI_BATCH_SIZE)
        .map(|chunk| CullingWorkUnit {
            burst_group_id: None,
            members: chunk.to_vec(),
        })
        .collect();

    let total_to_evaluate: usize = burst_units.iter().map(|u| u.members.len()).sum::<usize>()
        + standalone_units
            .iter()
            .map(|u| u.members.len())
            .sum::<usize>();

    let provider_id = provider.provider_id().to_string();
    let model_id = provider.model_id();
    let concurrency = if provider.provider_id() == "gemini" {
        GEMINI_AI_CONCURRENCY
    } else {
        1
    };

    let acc = Mutex::new(CullingAccumulator::default());

    if let Some(cb) = on_progress {
        let evt = acc
            .lock()
            .unwrap()
            .snapshot_event("running", total_to_evaluate, skipped_count, None);
        cb(evt);
    }

    let process_phase = |units: &[CullingWorkUnit]| {
        if units.is_empty() || cancel_flag.load(Ordering::SeqCst) || fatal_abort.load(Ordering::SeqCst)
        {
            return;
        }
        let worker_count = concurrency.min(units.len()).max(1);
        let next_idx = AtomicUsize::new(0);

        std::thread::scope(|scope| {
            for _ in 0..worker_count {
                scope.spawn(|| loop {
                    if cancel_flag.load(Ordering::SeqCst) || fatal_abort.load(Ordering::SeqCst) {
                        break;
                    }
                    let idx = next_idx.fetch_add(1, Ordering::SeqCst);
                    if idx >= units.len() {
                        break;
                    }
                    let unit = &units[idx];
                    let unit_len = unit.members.len();
                    let is_burst = unit.burst_group_id.is_some();
                    let reqs: Vec<AiEvaluationRequest> =
                        unit.members.iter().map(|(_, r)| r.clone()).collect();
                    let batch_req = AiBatchEvaluationRequest {
                        items: reqs,
                        burst_group_id: unit.burst_group_id.clone(),
                        intent_prompt: intent_prompt.clone(),
                    };

                    let mut attempt = 0usize;
                    let mut was_cancelled_during_retry = false;
                    let batch_outcome = loop {
                        if cancel_flag.load(Ordering::SeqCst) || fatal_abort.load(Ordering::SeqCst)
                        {
                            was_cancelled_during_retry = true;
                            break Err(TriageError::Internal("cancelled".to_string()));
                        }
                        match provider.evaluate_batch(&batch_req) {
                            Ok(res) => break Ok(res),
                            Err(err) => {
                                if is_retryable_ai_error(&err) && attempt < AI_MAX_RETRIES {
                                    let exp = 1u64 << attempt;
                                    let delay_ms = retry_base_delay_ms
                                        .saturating_mul(exp)
                                        .min(MAX_RETRY_DELAY_MS);
                                    attempt += 1;
                                    if let Some(cb) = on_progress {
                                        let delay_label = if delay_ms >= 1000 {
                                            format!("{:.0}s", (delay_ms as f64 / 1000.0).ceil())
                                        } else {
                                            format!("{delay_ms}ms")
                                        };
                                        let note = format!(
                                            "Rate limit / transient error — retrying in {delay_label} (attempt {attempt}/{AI_MAX_RETRIES})…"
                                        );
                                        let evt = acc.lock().unwrap().snapshot_event(
                                            "rate_limited",
                                            total_to_evaluate,
                                            skipped_count,
                                            Some(note),
                                        );
                                        cb(evt);
                                    }
                                    if sleep_with_cancel(delay_ms, cancel_flag, &fatal_abort) {
                                        was_cancelled_during_retry = true;
                                        break Err(TriageError::Internal("cancelled".to_string()));
                                    }
                                    continue;
                                }
                                break Err(err);
                            }
                        }
                    };

                    if was_cancelled_during_retry {
                        break;
                    }

                    match batch_outcome {
                        Ok(batch_res) => {
                            let eval_count = batch_res.evaluations.len();
                            let batch_usage = batch_res.usage;
                            let batch_cost =
                                estimate_ai_cost_usd(&provider_id, &model_id, batch_usage);
                            let mut applied_now = 0usize;
                            let mut persist_err: Option<String> = None;

                            if let Err(err) = state.repo.upsert_ai_evaluations(&batch_res.evaluations)
                            {
                                persist_err = Some(err.to_string());
                            } else {
                                if auto_apply {
                                    for eval in &batch_res.evaluations {
                                        if let Some((item, _)) = unit
                                            .members
                                            .iter()
                                            .find(|(p, _)| p.asset.id == eval.photo_id)
                                        {
                                            if item.asset.pick_flag == PickFlag::Unflagged
                                                && item.asset.rating == 0
                                            {
                                                match state.repo.update_culling(&UpdateCullingInput {
                                                    photo_id: eval.photo_id.clone(),
                                                    pick_flag: Some(eval.suggested_pick),
                                                    rating: Some(eval.suggested_rating),
                                                    color_label: None,
                                                }) {
                                                    Ok(_) => applied_now += 1,
                                                    Err(err) => {
                                                        persist_err = Some(err.to_string());
                                                        break;
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                                let _ = state.repo.record_ai_usage(
                                    1,
                                    eval_count as u64,
                                    0,
                                    batch_usage,
                                    batch_cost,
                                );
                            }

                            let evt = {
                                let mut guard = acc.lock().unwrap();
                                guard.completed_photos += unit_len;
                                guard.api_calls += 1;
                                guard.usage.add_assign(batch_usage);
                                guard.estimated_cost_usd += batch_cost;
                                if let Some(msg) = persist_err {
                                    guard.errors.push(msg);
                                } else {
                                    guard.evaluated_count += eval_count;
                                    if is_burst {
                                        guard.bursts_evaluated += 1;
                                    }
                                    guard.auto_applied_count += applied_now;
                                }
                                let stage = if cancel_flag.load(Ordering::SeqCst) {
                                    "cancelling"
                                } else {
                                    "running"
                                };
                                guard.snapshot_event(stage, total_to_evaluate, skipped_count, None)
                            };
                            if let Some(cb) = on_progress {
                                cb(evt);
                            }
                        }
                        Err(err) => {
                            let fatal = is_fatal_ai_error(&err);
                            if fatal {
                                fatal_abort.store(true, Ordering::SeqCst);
                            }
                            let label = match &unit.burst_group_id {
                                Some(gid) => format!("Burst {gid}: {err}"),
                                None => format!("Batch evaluation failed: {err}"),
                            };
                            let evt = {
                                let mut guard = acc.lock().unwrap();
                                guard.completed_photos += unit_len;
                                guard.errors.push(label);
                                guard.snapshot_event(
                                    "running",
                                    total_to_evaluate,
                                    skipped_count,
                                    None,
                                )
                            };
                            if let Some(cb) = on_progress {
                                cb(evt);
                            }
                            if fatal {
                                break;
                            }
                        }
                    }
                });
            }
        });
    };

    // 1. Evaluate multi-image bursts first (side-by-side per burst), then 2. standalone batches.
    process_phase(&burst_units);
    process_phase(&standalone_units);

    let cancelled = cancel_flag.load(Ordering::SeqCst);
    let final_acc = acc.into_inner().unwrap();

    if let Some(cb) = on_progress {
        let stage = if cancelled { "cancelled" } else { "completed" };
        cb(final_acc.snapshot_event(stage, total_to_evaluate, skipped_count, None));
    }

    Ok(RunAiCullingReport {
        provider_id,
        model_id,
        evaluated_count: final_acc.evaluated_count,
        skipped_count,
        bursts_evaluated: final_acc.bursts_evaluated,
        auto_applied_count: final_acc.auto_applied_count,
        errors: final_acc.errors,
        cancelled,
        api_calls: final_acc.api_calls,
        input_tokens: final_acc.usage.input_tokens,
        output_tokens: final_acc.usage.output_tokens,
        total_tokens: final_acc.usage.total_tokens,
        estimated_cost_usd: final_acc.estimated_cost_usd,
    })
}

pub fn cancel_ai_culling_impl(state: &AppState) -> bool {
    state.request_cancel_ai_culling()
}

pub fn get_ai_usage_impl(state: &AppState) -> Result<AiUsageSummary, TriageError> {
    state.repo.get_ai_usage()
}

pub fn reset_ai_usage_impl(state: &AppState) -> Result<AiUsageSummary, TriageError> {
    state.repo.reset_ai_usage()
}

pub fn apply_ai_suggestions_impl(
    state: &AppState,
    request: ApplyAiSuggestionsRequest,
) -> Result<ApplyAiSuggestionsReport, TriageError> {
    let items = state.repo.list_all_items()?;
    let id_filter: Option<HashSet<String>> = request
        .photo_ids
        .as_ref()
        .filter(|ids| !ids.is_empty())
        .map(|ids| ids.iter().cloned().collect());

    let mut updated_count = 0usize;
    let mut skipped_count = 0usize;

    for item in items {
        if let Some(ref ids) = id_filter {
            if !ids.contains(&item.asset.id) {
                continue;
            }
        }
        let Some(ref eval) = item.ai_evaluation else {
            skipped_count += 1;
            continue;
        };

        let is_touched = item.asset.pick_flag != PickFlag::Unflagged || item.asset.rating > 0;
        if is_touched && !request.overwrite_existing {
            skipped_count += 1;
            continue;
        }

        let target_pick = if request.reject_blinks && eval.eyes_closed {
            PickFlag::Reject
        } else {
            eval.suggested_pick
        };

        state.repo.update_culling(&UpdateCullingInput {
            photo_id: item.asset.id.clone(),
            pick_flag: Some(target_pick),
            rating: Some(eval.suggested_rating),
            color_label: None,
        })?;
        updated_count += 1;
    }

    Ok(ApplyAiSuggestionsReport {
        updated_count,
        skipped_count,
    })
}

pub fn save_edit_recipe_impl(
    state: &AppState,
    input: SaveEditRecipeInput,
) -> Result<PhotoItem, TriageError> {
    state.repo.upsert_edit_recipe(&input.photo_id, &input.recipe)
}

pub fn reset_edit_recipe_impl(
    state: &AppState,
    photo_id: String,
) -> Result<PhotoItem, TriageError> {
    state.repo.delete_edit_recipe(&photo_id)
}

pub fn propose_moods_impl(
    state: &AppState,
    request: ProposeMoodsRequest,
) -> Result<AiMoodResponse, TriageError> {
    let all_items = state.repo.list_all_items()?;
    let item = all_items
        .into_iter()
        .find(|p| p.asset.id == request.photo_id)
        .ok_or_else(|| {
            TriageError::NotFound(format!("photo asset not found: {}", request.photo_id))
        })?;

    let force_refresh = request.force_refresh.unwrap_or(false);
    let clean_prompt = request
        .mood_prompt
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    if !force_refresh && clean_prompt.is_none() {
        if let Some(cached) = state.repo.get_mood_proposals(&request.photo_id)? {
            if !cached.moods.is_empty() {
                return Ok(cached);
            }
        }
    }

    let provider = state.current_ai_provider()?;
    if !provider.is_configured() {
        return Err(TriageError::NotConfigured(unconfigured_provider_message(&provider)));
    }

    let preview_path = resolve_ai_preview_path(&item).ok_or_else(|| {
        TriageError::NotFound(format!(
            "No cached preview or raster image found for photo {}",
            request.photo_id
        ))
    })?;

    let eval_req = build_eval_request(&item, preview_path, None);
    let response = provider.propose_moods(&AiMoodRequest {
        photo_id: request.photo_id,
        preview_path: eval_req.preview_path,
        metadata: eval_req.metadata,
        mood_prompt: clean_prompt,
    })?;

    state.repo.upsert_mood_proposals(&response)?;
    let mood_cost = estimate_ai_cost_usd(&response.provider_id, &response.model_id, response.usage);
    let _ = state
        .repo
        .record_ai_usage(1, 0, 1, response.usage, mood_cost);
    Ok(response)
}

fn decode_item_rgb_for_luma(item: &PhotoItem) -> Option<image::RgbImage> {
    let path = resolve_ai_preview_path(item)?;
    image::open(path).ok().map(|img| img.to_rgb8())
}

pub fn sync_look_impl(
    state: &AppState,
    request: SyncLookRequest,
) -> Result<SyncLookReport, TriageError> {
    let all_items = state.repo.list_all_items()?;
    let source_item = all_items
        .iter()
        .find(|p| p.asset.id == request.source_photo_id)
        .cloned()
        .ok_or_else(|| {
            TriageError::NotFound(format!(
                "source photo asset not found: {}",
                request.source_photo_id
            ))
        })?;

    let source_recipe = source_item
        .edit_recipe
        .clone()
        .unwrap_or_default()
        .sanitized();

    let burst_scope = request
        .burst_group_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    let id_filter: Option<HashSet<String>> = if burst_scope.is_none() {
        match request.target_photo_ids.as_ref() {
            Some(ids) if ids.is_empty() => {
                return Ok(SyncLookReport {
                    updated_count: 0,
                    skipped_count: 0,
                    target_photo_ids: Vec::new(),
                });
            }
            Some(ids) => Some(ids.iter().cloned().collect()),
            None => None,
        }
    } else {
        None
    };

    let mut targets: Vec<PhotoItem> = Vec::new();
    for item in all_items {
        if item.asset.id == request.source_photo_id {
            continue;
        }
        if let Some(ref gid) = burst_scope {
            if item
                .analysis
                .as_ref()
                .and_then(|a| a.burst_group_id.as_deref())
                != Some(gid.as_str())
            {
                continue;
            }
        } else if let Some(ref ids) = id_filter {
            if !ids.contains(&item.asset.id) {
                continue;
            }
        }
        targets.push(item);
    }

    let missing_requested = if let Some(ref ids) = id_filter {
        let matched: HashSet<&str> = targets.iter().map(|t| t.asset.id.as_str()).collect();
        ids.iter()
            .filter(|id| id.as_str() != request.source_photo_id && !matched.contains(id.as_str()))
            .count()
    } else {
        0
    };

    let source_mean_luma = if request.normalize_exposure {
        decode_item_rgb_for_luma(&source_item).map(|img| compute_mean_linear_luma(&img))
    } else {
        None
    };

    let mut updated_count = 0usize;
    let mut target_photo_ids = Vec::with_capacity(targets.len());

    for target in &targets {
        let mut next_recipe = source_recipe.clone();
        if !request.include_crop {
            next_recipe.crop = target
                .edit_recipe
                .as_ref()
                .map(|r| r.crop.clone())
                .unwrap_or_default();
        }
        if request.normalize_exposure {
            if let Some(target_img) = decode_item_rgb_for_luma(target) {
                let target_luma = compute_mean_linear_luma(&target_img);
                next_recipe.exposure = compute_auto_exposure_ev(
                    source_mean_luma,
                    source_recipe.exposure,
                    target_luma,
                );
            }
        }

        state
            .repo
            .upsert_edit_recipe(&target.asset.id, &next_recipe)?;
        target_photo_ids.push(target.asset.id.clone());
        updated_count += 1;
    }

    Ok(SyncLookReport {
        updated_count,
        skipped_count: missing_requested,
        target_photo_ids,
    })
}

pub fn export_cube_lut_impl(
    state: &AppState,
    request: ExportLutRequest,
) -> Result<ExportLutReport, TriageError> {
    crate::export::cube_lut::export_cube_lut_for_photo(&state.repo, &request)
}

pub fn export_tiff16_impl(
    state: &AppState,
    request: ExportTiffRequest,
) -> Result<ExportTiffReport, TriageError> {
    crate::export::tiff16::export_tiff16_batch(&state.repo, &state.heic_decoder, &request)
}

pub fn batch_export_jpeg_impl(
    state: &AppState,
    request: BatchExportJpegRequest,
) -> Result<BatchExportJpegReport, TriageError> {
    crate::export::jpeg_batch::batch_export_jpeg(&state.repo, &state.heic_decoder, &request)
}

#[tauri::command]
pub async fn import_folder(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    request: ImportFolderRequest,
) -> Result<ImportFolderReport, TriageError> {
    use tauri::Emitter;

    let app_state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let emit_cb = move |evt: ImportProgressEvent| {
            let _ = app.emit("triage://import-progress", &evt);
        };
        import_folder_with_progress(&app_state, request, Some(&emit_cb))
    })
    .await
    .map_err(|err| TriageError::Internal(format!("Import task failed: {err}")))?
}

#[tauri::command]
pub fn get_catalog(
    state: tauri::State<'_, AppState>,
    filter: Option<FilterQuery>,
) -> Result<CatalogSnapshot, TriageError> {
    get_catalog_impl(&state, filter)
}

#[tauri::command]
pub fn update_culling(
    state: tauri::State<'_, AppState>,
    input: UpdateCullingInput,
) -> Result<PhotoItem, TriageError> {
    update_culling_impl(&state, input)
}

#[tauri::command]
pub fn export_xmp(
    state: tauri::State<'_, AppState>,
    request: ExportXmpRequest,
) -> Result<ExportXmpReport, TriageError> {
    export_xmp_impl(&state, request)
}

#[tauri::command]
pub fn get_ai_settings(state: tauri::State<'_, AppState>) -> Result<AiSettingsView, TriageError> {
    get_ai_settings_impl(&state)
}

#[tauri::command]
pub fn save_ai_settings(
    state: tauri::State<'_, AppState>,
    input: UpdateAiSettingsInput,
) -> Result<AiSettingsView, TriageError> {
    save_ai_settings_impl(&state, input)
}

#[tauri::command]
pub async fn run_ai_culling(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    request: RunAiCullingRequest,
) -> Result<RunAiCullingReport, TriageError> {
    use tauri::Emitter;

    let app_state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let emit_cb = move |evt: AiCullingProgressEvent| {
            let _ = app.emit("triage://ai-culling-progress", &evt);
        };
        run_ai_culling_with_progress(&app_state, request, Some(&emit_cb))
    })
    .await
    .map_err(|err| TriageError::Internal(format!("AI culling task failed: {err}")))?
}

#[tauri::command]
pub fn cancel_ai_culling(state: tauri::State<'_, AppState>) -> bool {
    cancel_ai_culling_impl(&state)
}

#[tauri::command]
pub fn get_ai_usage(state: tauri::State<'_, AppState>) -> Result<AiUsageSummary, TriageError> {
    get_ai_usage_impl(&state)
}

#[tauri::command]
pub fn reset_ai_usage(state: tauri::State<'_, AppState>) -> Result<AiUsageSummary, TriageError> {
    reset_ai_usage_impl(&state)
}

#[tauri::command]
pub fn apply_ai_suggestions(
    state: tauri::State<'_, AppState>,
    request: ApplyAiSuggestionsRequest,
) -> Result<ApplyAiSuggestionsReport, TriageError> {
    apply_ai_suggestions_impl(&state, request)
}

#[tauri::command]
pub fn save_edit_recipe(
    state: tauri::State<'_, AppState>,
    input: SaveEditRecipeInput,
) -> Result<PhotoItem, TriageError> {
    save_edit_recipe_impl(&state, input)
}

#[tauri::command]
pub fn reset_edit_recipe(
    state: tauri::State<'_, AppState>,
    photo_id: String,
) -> Result<PhotoItem, TriageError> {
    reset_edit_recipe_impl(&state, photo_id)
}

#[tauri::command]
pub async fn propose_moods(
    state: tauri::State<'_, AppState>,
    request: ProposeMoodsRequest,
) -> Result<AiMoodResponse, TriageError> {
    let app_state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || propose_moods_impl(&app_state, request))
        .await
        .map_err(|err| TriageError::Internal(format!("Mood proposal task failed: {err}")))?
}

#[tauri::command]
pub fn sync_look(
    state: tauri::State<'_, AppState>,
    request: SyncLookRequest,
) -> Result<SyncLookReport, TriageError> {
    sync_look_impl(&state, request)
}

#[tauri::command]
pub fn export_cube_lut(
    state: tauri::State<'_, AppState>,
    request: ExportLutRequest,
) -> Result<ExportLutReport, TriageError> {
    export_cube_lut_impl(&state, request)
}

#[tauri::command]
pub async fn export_tiff16(
    state: tauri::State<'_, AppState>,
    request: ExportTiffRequest,
) -> Result<ExportTiffReport, TriageError> {
    let app_state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || export_tiff16_impl(&app_state, request))
        .await
        .map_err(|err| TriageError::Internal(format!("16-bit TIFF export task failed: {err}")))?
}

#[tauri::command]
pub async fn batch_export_jpeg(
    state: tauri::State<'_, AppState>,
    request: BatchExportJpegRequest,
) -> Result<BatchExportJpegReport, TriageError> {
    let app_state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || batch_export_jpeg_impl(&app_state, request))
        .await
        .map_err(|err| TriageError::Internal(format!("Batch JPEG export task failed: {err}")))?
}

#[tauri::command]
pub async fn pick_folder_dialog(app: tauri::AppHandle) -> Result<Option<String>, TriageError> {
    use tauri_plugin_dialog::DialogExt;

    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog().file().pick_folder(move |folder| {
        let mapped = folder.map(|fp| {
            let fallback = fp.to_string();
            match fp.into_path() {
                Ok(path) => normalize_path_str(&path),
                Err(_) => normalize_path_str(Path::new(&fallback)),
            }
        });
        let _ = tx.send(mapped);
    });

    rx.await
        .map_err(|_| TriageError::Internal("Folder picker dialog closed unexpectedly".to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit_recipe::{CropSettings, EditRecipe};
    use crate::ingest::heic::MissingCodecHeicDecoder;
    use crate::models::{AiMoodProposal, CaptureFormat, PairStatus};
    use crate::test_fixtures::build_synthetic_jpeg;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tempfile::tempdir;

    struct CountingMoodProvider {
        calls: AtomicUsize,
    }

    impl CountingMoodProvider {
        fn new() -> Self {
            Self {
                calls: AtomicUsize::new(0),
            }
        }
    }

    impl AiProvider for CountingMoodProvider {
        fn provider_id(&self) -> &'static str {
            "ollama"
        }

        fn model_id(&self) -> String {
            "llama3.2-vision".to_string()
        }

        fn is_configured(&self) -> bool {
            true
        }

        fn evaluate(
            &self,
            request: &AiEvaluationRequest,
        ) -> Result<crate::models::AiEvaluationResult, TriageError> {
            Err(TriageError::NotConfigured(request.photo_id.clone()))
        }

        fn propose_moods(&self, request: &AiMoodRequest) -> Result<AiMoodResponse, TriageError> {
            let n = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
            let mut r1 = EditRecipe::default();
            r1.temp = 15.0;
            r1.preset_name = Some(format!("Mood A #{n}"));
            let mut r2 = EditRecipe::default();
            r2.contrast = 15.0;
            r2.preset_name = Some(format!("Mood B #{n}"));
            let mut r3 = EditRecipe::default();
            r3.saturation = -100.0;
            r3.preset_name = Some(format!("Mood C #{n}"));
            Ok(AiMoodResponse {
                photo_id: request.photo_id.clone(),
                provider_id: self.provider_id().to_string(),
                model_id: self.model_id(),
                moods: vec![
                    AiMoodProposal {
                        id: "m1".to_string(),
                        name: format!("Warm #{n}"),
                        description: "Warm look".to_string(),
                        recipe: r1,
                    },
                    AiMoodProposal {
                        id: "m2".to_string(),
                        name: format!("Crisp #{n}"),
                        description: "Crisp look".to_string(),
                        recipe: r2,
                    },
                    AiMoodProposal {
                        id: "m3".to_string(),
                        name: format!("Mono #{n}"),
                        description: "Mono look".to_string(),
                        recipe: r3,
                    },
                ],
                generated_at_ms: now_epoch_ms(),
                usage: AiTokenUsage::default(),
            })
        }
    }

    fn make_test_asset(
        id: &str,
        file_name: &str,
        preview_path: &Path,
    ) -> PhotoAsset {
        PhotoAsset {
            id: id.to_string(),
            stem_key: format!("e:/shoot/{id}"),
            file_name: file_name.to_string(),
            primary_path: preview_path.to_string_lossy().to_string(),
            raw_path: None,
            raster_path: Some(preview_path.to_string_lossy().to_string()),
            raw_format: None,
            raster_format: Some(CaptureFormat::Jpg),
            pair_status: PairStatus::RasterOnly,
            camera_make: Some("SONY".to_string()),
            camera_model: Some("ILCE-6700".to_string()),
            capture_time_ms: Some(1_750_000_000_000),
            capture_time_iso: None,
            width: Some(64),
            height: Some(64),
            orientation: 1,
            iso: Some(200),
            shutter_speed: Some("1/250".to_string()),
            aperture: Some(2.8),
            focal_length_mm: Some(35.0),
            thumb_path: Some(preview_path.to_string_lossy().to_string()),
            preview_path: Some(preview_path.to_string_lossy().to_string()),
            preview_status: PreviewStatus::Ready,
            preview_note: None,
            pick_flag: PickFlag::Unflagged,
            rating: 0,
            color_label: crate::models::ColorLabel::None,
            xmp_synced_at_ms: None,
            file_size_bytes: 1024,
            modified_time_ms: 1_750_000_000_000,
            imported_at_ms: 1_750_000_000_000,
        }
    }

    #[test]
    fn switching_between_gemini_and_ollama_preserves_both_models_and_allows_ollama_without_key() {
        let dir = tempdir().unwrap();
        let repo = CatalogRepository::open_in_memory().unwrap();
        let state = AppState::new(
            repo,
            dir.path().to_path_buf(),
            Arc::new(MissingCodecHeicDecoder),
        );

        // Configure Gemini model without any API key initially
        let g1 = save_ai_settings_impl(
            &state,
            UpdateAiSettingsInput {
                provider: Some("gemini".to_string()),
                model: Some("gemini-2.5-pro".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(g1.provider, "gemini");
        assert_eq!(g1.model, "gemini-2.5-pro");
        assert_eq!(g1.ollama_endpoint, DEFAULT_OLLAMA_ENDPOINT);
        assert_eq!(g1.ollama_model, DEFAULT_OLLAMA_MODEL);

        // Switch to Ollama with custom endpoint & model -> must not clobber gemini model
        let o1 = save_ai_settings_impl(
            &state,
            UpdateAiSettingsInput {
                provider: Some("ollama".to_string()),
                model: Some("qwen2.5vl:7b".to_string()),
                ollama_endpoint: Some("http://127.0.0.1:11435/".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(o1.provider, "ollama");
        assert_eq!(o1.model, "qwen2.5vl:7b");
        assert_eq!(o1.ollama_endpoint, "http://127.0.0.1:11435");
        assert_eq!(o1.ollama_model, "qwen2.5vl:7b");

        let active_provider = state.current_ai_provider().unwrap();
        assert_eq!(active_provider.provider_id(), "ollama");
        assert_eq!(active_provider.model_id(), "qwen2.5vl:7b");
        // Ollama must be considered configured even when Gemini API key is absent!
        assert!(active_provider.is_configured());

        // Switch back to Gemini without specifying model -> preserves "gemini-2.5-pro" and ollama model
        let g2 = save_ai_settings_impl(
            &state,
            UpdateAiSettingsInput {
                provider: Some("gemini".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(g2.provider, "gemini");
        assert_eq!(g2.model, "gemini-2.5-pro");
        assert_eq!(g2.ollama_model, "qwen2.5vl:7b");
        assert_eq!(g2.ollama_endpoint, "http://127.0.0.1:11435");
    }

    #[test]
    fn propose_moods_caches_unless_forced_or_prompted() {
        let dir = tempdir().unwrap();
        let preview = dir.path().join("p1.jpg");
        std::fs::write(
            &preview,
            build_synthetic_jpeg(64, 64, |_, _| [120, 120, 120], None),
        )
        .unwrap();

        let repo = CatalogRepository::open_in_memory().unwrap();
        repo.upsert_assets(&[make_test_asset("p1", "p1.jpg", &preview)])
            .unwrap();

        let provider = Arc::new(CountingMoodProvider::new());
        let state = AppState::new(
            repo,
            dir.path().to_path_buf(),
            Arc::new(MissingCodecHeicDecoder),
        )
        .with_ai_provider(provider.clone());

        // 1st call hits provider
        let r1 = propose_moods_impl(
            &state,
            ProposeMoodsRequest {
                photo_id: "p1".to_string(),
                mood_prompt: None,
                force_refresh: None,
            },
        )
        .unwrap();
        assert_eq!(provider.calls.load(Ordering::SeqCst), 1);
        assert_eq!(r1.moods[0].name, "Warm #1");

        // 2nd call without prompt or force_refresh uses SQLite cache
        let r2 = propose_moods_impl(
            &state,
            ProposeMoodsRequest {
                photo_id: "p1".to_string(),
                mood_prompt: None,
                force_refresh: Some(false),
            },
        )
        .unwrap();
        assert_eq!(provider.calls.load(Ordering::SeqCst), 1);
        assert_eq!(r2.moods[0].name, "Warm #1");

        // Call with mood_prompt bypasses cache
        let r3 = propose_moods_impl(
            &state,
            ProposeMoodsRequest {
                photo_id: "p1".to_string(),
                mood_prompt: Some("kodak portra".to_string()),
                force_refresh: Some(false),
            },
        )
        .unwrap();
        assert_eq!(provider.calls.load(Ordering::SeqCst), 2);
        assert_eq!(r3.moods[0].name, "Warm #2");

        // Call with force_refresh: true bypasses cache and updates it
        let r4 = propose_moods_impl(
            &state,
            ProposeMoodsRequest {
                photo_id: "p1".to_string(),
                mood_prompt: None,
                force_refresh: Some(true),
            },
        )
        .unwrap();
        assert_eq!(provider.calls.load(Ordering::SeqCst), 3);
        assert_eq!(r4.moods[0].name, "Warm #3");
    }

    #[test]
    fn sync_look_normalizes_exposure_without_double_counting_and_preserves_crops() {
        let dir = tempdir().unwrap();
        let src_p = dir.path().join("src.jpg");
        let dark_p = dir.path().join("dark.jpg");
        let bright_p = dir.path().join("bright.jpg");
        std::fs::write(&src_p, build_synthetic_jpeg(32, 32, |_, _| [118, 118, 118], None))
            .unwrap();
        std::fs::write(&dark_p, build_synthetic_jpeg(32, 32, |_, _| [35, 35, 35], None))
            .unwrap();
        std::fs::write(&bright_p, build_synthetic_jpeg(32, 32, |_, _| [225, 225, 225], None))
            .unwrap();

        let repo = CatalogRepository::open_in_memory().unwrap();
        repo.upsert_assets(&[
            make_test_asset("src", "src.jpg", &src_p),
            make_test_asset("dark", "dark.jpg", &dark_p),
            make_test_asset("bright", "bright.jpg", &bright_p),
        ])
        .unwrap();

        let mut source_recipe = EditRecipe::default();
        source_recipe.preset_name = Some("Warm Editorial".to_string());
        source_recipe.exposure = 0.4;
        source_recipe.temp = 16.0;
        source_recipe.contrast = 18.0;
        source_recipe.crop = CropSettings {
            top: 0.1,
            left: 0.1,
            bottom: 0.9,
            right: 0.9,
            angle: 2.0,
            aspect_ratio: Some("4:5".to_string()),
        };
        repo.upsert_edit_recipe("src", &source_recipe).unwrap();

        let dark_crop = CropSettings {
            top: 0.05,
            left: 0.2,
            bottom: 0.95,
            right: 0.8,
            angle: -1.5,
            aspect_ratio: Some("1:1".to_string()),
        };
        let mut dark_existing = EditRecipe::default();
        dark_existing.crop = dark_crop.clone();
        repo.upsert_edit_recipe("dark", &dark_existing).unwrap();

        let state = AppState::new(
            repo,
            dir.path().to_path_buf(),
            Arc::new(MissingCodecHeicDecoder),
        );

        let report = sync_look_impl(
            &state,
            SyncLookRequest {
                source_photo_id: "src".to_string(),
                target_photo_ids: Some(vec![
                    "src".to_string(),
                    "dark".to_string(),
                    "bright".to_string(),
                ]),
                burst_group_id: None,
                normalize_exposure: true,
                include_crop: false,
            },
        )
        .unwrap();

        assert_eq!(report.updated_count, 2);
        assert_eq!(report.skipped_count, 0);
        assert!(!report.target_photo_ids.contains(&"src".to_string()));

        let snap = get_catalog_impl(&state, None).unwrap();
        let src_after = snap
            .photos
            .iter()
            .find(|p| p.asset.id == "src")
            .unwrap()
            .edit_recipe
            .as_ref()
            .unwrap();
        assert_eq!(src_after, &source_recipe);

        let dark_after = snap
            .photos
            .iter()
            .find(|p| p.asset.id == "dark")
            .unwrap()
            .edit_recipe
            .as_ref()
            .unwrap();
        let bright_after = snap
            .photos
            .iter()
            .find(|p| p.asset.id == "bright")
            .unwrap()
            .edit_recipe
            .as_ref()
            .unwrap();

        assert_eq!(dark_after.temp, 16.0);
        assert_eq!(dark_after.contrast, 18.0);
        assert_eq!(dark_after.preset_name.as_deref(), Some("Warm Editorial"));
        // Target crop preserved when include_crop == false
        assert_eq!(dark_after.crop, dark_crop);
        // Dark frame gets positive EV, bright frame gets negative EV
        assert!(dark_after.exposure > 1.0);
        assert!(bright_after.exposure < -0.5);
    }

    #[test]
    fn sync_look_with_empty_target_photo_ids_updates_nothing() {
        let dir = tempdir().unwrap();
        let src_p = dir.path().join("src.jpg");
        let other_p = dir.path().join("other.jpg");
        std::fs::write(&src_p, build_synthetic_jpeg(32, 32, |_, _| [120, 120, 120], None))
            .unwrap();
        std::fs::write(&other_p, build_synthetic_jpeg(32, 32, |_, _| [120, 120, 120], None))
            .unwrap();

        let repo = CatalogRepository::open_in_memory().unwrap();
        repo.upsert_assets(&[
            make_test_asset("src", "src.jpg", &src_p),
            make_test_asset("other", "other.jpg", &other_p),
        ])
        .unwrap();

        let mut source_recipe = EditRecipe::default();
        source_recipe.temp = 24.0;
        repo.upsert_edit_recipe("src", &source_recipe).unwrap();

        let state = AppState::new(
            repo,
            dir.path().to_path_buf(),
            Arc::new(MissingCodecHeicDecoder),
        );

        let report = sync_look_impl(
            &state,
            SyncLookRequest {
                source_photo_id: "src".to_string(),
                target_photo_ids: Some(Vec::new()),
                burst_group_id: None,
                normalize_exposure: true,
                include_crop: false,
            },
        )
        .unwrap();

        assert_eq!(report.updated_count, 0);
        assert_eq!(report.skipped_count, 0);
        assert!(report.target_photo_ids.is_empty());

        let snap = get_catalog_impl(&state, None).unwrap();
        let other = snap
            .photos
            .iter()
            .find(|p| p.asset.id == "other")
            .unwrap();
        assert!(other.edit_recipe.is_none());
    }

    fn make_eval_for(photo_id: &str, score: f32) -> crate::models::AiEvaluationResult {
        crate::models::AiEvaluationResult {
            photo_id: photo_id.to_string(),
            provider_id: "gemini".to_string(),
            model_id: "gemini-3.5-flash-lite".to_string(),
            aesthetic_score: score,
            focus_subject_ok: true,
            suggested_pick: PickFlag::Pick,
            suggested_rating: 4,
            has_faces: false,
            face_count: 0,
            eyes_closed: false,
            smile_quality: crate::models::SmileQuality::None,
            gaze_direction: crate::models::GazeDirection::None,
            head_angle: crate::models::HeadAngle::None,
            framing_notes: String::new(),
            rationale: "Sharp test frame".to_string(),
            tags: vec!["sharp".to_string()],
            burst_ai_rank: None,
            evaluated_at_ms: now_epoch_ms(),
        }
    }

    #[test]
    fn ai_culling_retries_429_persists_usage_and_resets_cleanly() {
        struct RetryOnceProvider {
            attempts: AtomicUsize,
        }

        impl AiProvider for RetryOnceProvider {
            fn provider_id(&self) -> &'static str {
                "gemini"
            }
            fn model_id(&self) -> String {
                "gemini-3.5-flash-lite".to_string()
            }
            fn is_configured(&self) -> bool {
                true
            }
            fn evaluate(
                &self,
                request: &AiEvaluationRequest,
            ) -> Result<crate::models::AiEvaluationResult, TriageError> {
                Ok(make_eval_for(&request.photo_id, 8.2))
            }
            fn evaluate_batch(
                &self,
                request: &AiBatchEvaluationRequest,
            ) -> Result<crate::analysis::AiBatchEvaluationResult, TriageError> {
                let n = self.attempts.fetch_add(1, Ordering::SeqCst);
                if n == 0 {
                    return Err(TriageError::AiProvider(
                        "Gemini rate limit exceeded (HTTP 429): wait a moment and retry."
                            .to_string(),
                    ));
                }
                Ok(crate::analysis::AiBatchEvaluationResult {
                    evaluations: request
                        .items
                        .iter()
                        .map(|i| make_eval_for(&i.photo_id, 8.5))
                        .collect(),
                    burst_winner_photo_id: None,
                    usage: AiTokenUsage {
                        input_tokens: 1_200,
                        output_tokens: 300,
                        total_tokens: 1_500,
                    },
                })
            }
        }

        let dir = tempdir().unwrap();
        let p1 = dir.path().join("p1.jpg");
        std::fs::write(&p1, build_synthetic_jpeg(32, 32, |_, _| [120, 120, 120], None)).unwrap();

        let repo = CatalogRepository::open_in_memory().unwrap();
        repo.upsert_assets(&[make_test_asset("p1", "p1.jpg", &p1)])
            .unwrap();

        let provider = Arc::new(RetryOnceProvider {
            attempts: AtomicUsize::new(0),
        });
        let state = AppState::new(
            repo,
            dir.path().to_path_buf(),
            Arc::new(MissingCodecHeicDecoder),
        )
        .with_ai_provider(provider.clone());

        let events = Mutex::new(Vec::<AiCullingProgressEvent>::new());
        let cb = |e: AiCullingProgressEvent| events.lock().unwrap().push(e);

        let report = run_ai_culling_internal(
            &state,
            RunAiCullingRequest {
                skip_already_evaluated: Some(true),
                ..Default::default()
            },
            Some(&cb),
            5,
        )
        .unwrap();

        assert_eq!(provider.attempts.load(Ordering::SeqCst), 2);
        assert!(!report.cancelled);
        assert_eq!(report.evaluated_count, 1);
        assert_eq!(report.api_calls, 1);
        assert_eq!(report.input_tokens, 1_200);
        assert_eq!(report.output_tokens, 300);
        assert_eq!(report.total_tokens, 1_500);
        assert!(report.estimated_cost_usd > 0.0);
        assert!(events
            .lock()
            .unwrap()
            .iter()
            .any(|e| e.stage == "rate_limited"));

        let usage = get_ai_usage_impl(&state).unwrap();
        assert_eq!(usage.total_requests, 1);
        assert_eq!(usage.total_photos_evaluated, 1);
        assert_eq!(usage.total_tokens, 1_500);

        let reset = reset_ai_usage_impl(&state).unwrap();
        assert_eq!(reset.total_requests, 0);
        assert_eq!(reset.total_tokens, 0);
        assert_eq!(reset.estimated_cost_usd, 0.0);
    }

    #[test]
    fn ai_culling_runs_concurrently_cancels_cleanly_and_resumes_skipping_evaluated() {
        struct ConcurrentCancelProvider {
            in_flight: AtomicUsize,
            max_in_flight: AtomicUsize,
            completed_calls: AtomicUsize,
            state_cancel: Arc<AtomicBool>,
        }

        impl AiProvider for ConcurrentCancelProvider {
            fn provider_id(&self) -> &'static str {
                "gemini"
            }
            fn model_id(&self) -> String {
                "gemini-3.5-flash-lite".to_string()
            }
            fn is_configured(&self) -> bool {
                true
            }
            fn evaluate(
                &self,
                request: &AiEvaluationRequest,
            ) -> Result<crate::models::AiEvaluationResult, TriageError> {
                Ok(make_eval_for(&request.photo_id, 7.0))
            }
            fn evaluate_batch(
                &self,
                request: &AiBatchEvaluationRequest,
            ) -> Result<crate::analysis::AiBatchEvaluationResult, TriageError> {
                let now_in = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                self.max_in_flight.fetch_max(now_in, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(60));
                self.in_flight.fetch_sub(1, Ordering::SeqCst);
                let done = self.completed_calls.fetch_add(1, Ordering::SeqCst) + 1;
                if done == 1 {
                    self.state_cancel.store(true, Ordering::SeqCst);
                }
                Ok(crate::analysis::AiBatchEvaluationResult {
                    evaluations: request
                        .items
                        .iter()
                        .map(|i| make_eval_for(&i.photo_id, 8.0))
                        .collect(),
                    burst_winner_photo_id: None,
                    usage: AiTokenUsage {
                        input_tokens: 100 * request.items.len() as u64,
                        output_tokens: 20 * request.items.len() as u64,
                        total_tokens: 120 * request.items.len() as u64,
                    },
                })
            }
        }

        let dir = tempdir().unwrap();
        // 30 standalone photos => 5 batches of 6
        let mut assets = Vec::new();
        for i in 0..30 {
            let p = dir.path().join(format!("img_{i:02}.jpg"));
            std::fs::write(&p, build_synthetic_jpeg(16, 16, |_, _| [100, 100, 100], None)).unwrap();
            assets.push(make_test_asset(&format!("p{i:02}"), &format!("img_{i:02}.jpg"), &p));
        }

        let repo = CatalogRepository::open_in_memory().unwrap();
        repo.upsert_assets(&assets).unwrap();

        let state = AppState::new(
            repo,
            dir.path().to_path_buf(),
            Arc::new(MissingCodecHeicDecoder),
        );
        let provider = Arc::new(ConcurrentCancelProvider {
            in_flight: AtomicUsize::new(0),
            max_in_flight: AtomicUsize::new(0),
            completed_calls: AtomicUsize::new(0),
            state_cancel: Arc::clone(&state.ai_culling_cancel),
        });
        let state = state.with_ai_provider(provider.clone());

        let first = run_ai_culling_impl(
            &state,
            RunAiCullingRequest {
                skip_already_evaluated: Some(true),
                ..Default::default()
            },
        )
        .unwrap();

        assert!(first.cancelled);
        assert!(provider.max_in_flight.load(Ordering::SeqCst) >= 2);
        assert!(first.evaluated_count >= 6);
        assert!(first.evaluated_count < 30);

        // Resume with skip_already_evaluated: true — should skip already saved photos
        let second = run_ai_culling_impl(
            &state,
            RunAiCullingRequest {
                skip_already_evaluated: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(!second.cancelled);
        assert_eq!(second.skipped_count, first.evaluated_count);
        assert_eq!(first.evaluated_count + second.evaluated_count, 30);
    }

    #[test]
    fn ai_culling_aborts_early_on_fatal_401() {
        struct AuthFailProvider {
            calls: AtomicUsize,
        }

        impl AiProvider for AuthFailProvider {
            fn provider_id(&self) -> &'static str {
                "ollama" // concurrency=1 makes exact call count deterministic
            }
            fn model_id(&self) -> String {
                "llama3.2-vision".to_string()
            }
            fn is_configured(&self) -> bool {
                true
            }
            fn evaluate(
                &self,
                request: &AiEvaluationRequest,
            ) -> Result<crate::models::AiEvaluationResult, TriageError> {
                Err(TriageError::AiProvider(format!(
                    "Gemini authentication failed (HTTP 401): {}",
                    request.photo_id
                )))
            }
            fn evaluate_batch(
                &self,
                _request: &AiBatchEvaluationRequest,
            ) -> Result<crate::analysis::AiBatchEvaluationResult, TriageError> {
                self.calls.fetch_add(1, Ordering::SeqCst);
                Err(TriageError::AiProvider(
                    "Gemini authentication failed (HTTP 401): check your API key.".to_string(),
                ))
            }
        }

        let dir = tempdir().unwrap();
        let mut assets = Vec::new();
        for i in 0..18 {
            let p = dir.path().join(format!("a_{i:02}.jpg"));
            std::fs::write(&p, build_synthetic_jpeg(16, 16, |_, _| [100, 100, 100], None)).unwrap();
            assets.push(make_test_asset(&format!("a{i:02}"), &format!("a_{i:02}.jpg"), &p));
        }

        let repo = CatalogRepository::open_in_memory().unwrap();
        repo.upsert_assets(&assets).unwrap();

        let provider = Arc::new(AuthFailProvider {
            calls: AtomicUsize::new(0),
        });
        let state = AppState::new(
            repo,
            dir.path().to_path_buf(),
            Arc::new(MissingCodecHeicDecoder),
        )
        .with_ai_provider(provider.clone());

        let report = run_ai_culling_impl(&state, RunAiCullingRequest::default()).unwrap();
        assert_eq!(provider.calls.load(Ordering::SeqCst), 1);
        assert_eq!(report.evaluated_count, 0);
        assert_eq!(report.errors.len(), 1);
        assert!(report.errors[0].contains("401"));
    }
}
