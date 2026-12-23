use std::collections::HashMap;
use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;

use base64::Engine as _;
use image::codecs::jpeg::JpegEncoder;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::analysis::ai_provider::{
    AiBatchEvaluationRequest, AiBatchEvaluationResult, AiEvaluationRequest, AiMoodRequest,
    AiProvider,
};
use crate::edit_recipe::EditRecipe;
use crate::error::TriageError;
use crate::models::{
    now_epoch_ms, AiEvaluationResult, AiMoodProposal, AiMoodResponse, AiTokenUsage, GazeDirection,
    HeadAngle, PickFlag, SmileQuality,
};

pub const DEFAULT_GEMINI_MODEL: &str = "gemini-3.5-flash-lite";
pub const DEFAULT_GEMINI_BASE_URL: &str = "https://generativelanguage.googleapis.com/v1beta";
pub const DEFAULT_AI_MAX_IMAGE_EDGE: u32 = 896;
pub const MIN_AI_IMAGE_EDGE: u32 = 384;
pub const MAX_AI_IMAGE_EDGE: u32 = 1536;
pub const GEMINI_MAX_IMAGES_PER_REQUEST: usize = 12;

#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub body: String,
}

pub trait GeminiHttpTransport: Send + Sync {
    fn post_json(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        body: &str,
        timeout_ms: u32,
    ) -> Result<HttpResponse, TriageError>;
}

#[derive(Debug, Clone)]
pub struct GeminiConfig {
    pub api_key: String,
    pub model: String,
    pub base_url: String,
    pub max_image_edge: u32,
    pub timeout_ms: u32,
}

impl GeminiConfig {
    pub fn new(api_key: String, model: Option<String>, max_image_edge: Option<u32>) -> Self {
        let clean_model = model
            .map(|m| m.trim().to_string())
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| DEFAULT_GEMINI_MODEL.to_string());
        let edge = max_image_edge
            .unwrap_or(DEFAULT_AI_MAX_IMAGE_EDGE)
            .clamp(MIN_AI_IMAGE_EDGE, MAX_AI_IMAGE_EDGE);
        Self {
            api_key: api_key.trim().to_string(),
            model: clean_model,
            base_url: DEFAULT_GEMINI_BASE_URL.to_string(),
            max_image_edge: edge,
            timeout_ms: 90_000,
        }
    }

    pub fn generate_content_url(&self) -> String {
        let base = self.base_url.trim_end_matches('/');
        format!("{base}/models/{}:generateContent", self.model)
    }
}

pub struct GeminiProvider {
    config: GeminiConfig,
    transport: Arc<dyn GeminiHttpTransport>,
}

impl GeminiProvider {
    pub fn new(config: GeminiConfig) -> Self {
        Self {
            config,
            transport: Arc::new(WinHttpTransport),
        }
    }

    pub fn with_transport(config: GeminiConfig, transport: Arc<dyn GeminiHttpTransport>) -> Self {
        Self { config, transport }
    }

    pub fn config(&self) -> &GeminiConfig {
        &self.config
    }

    fn evaluate_chunk(
        &self,
        items: &[AiEvaluationRequest],
        is_burst: bool,
        intent_prompt: Option<&str>,
    ) -> Result<AiBatchEvaluationResult, TriageError> {
        if !self.is_configured() {
            return Err(TriageError::NotConfigured(
                "Gemini API key is not configured. Open AI Settings to add your key.".to_string(),
            ));
        }
        if items.is_empty() {
            return Ok(AiBatchEvaluationResult {
                evaluations: Vec::new(),
                burst_winner_photo_id: None,
                usage: AiTokenUsage::default(),
            });
        }

        let payload = build_gemini_request_body(
            items,
            is_burst,
            intent_prompt,
            self.config.max_image_edge,
        )?;
        let body_str = serde_json::to_string(&payload)?;
        let url = self.config.generate_content_url();

        let headers = [
            ("Content-Type", "application/json"),
            ("x-goog-api-key", self.config.api_key.as_str()),
        ];

        let response =
            self.transport
                .post_json(&url, &headers, &body_str, self.config.timeout_ms)?;

        if response.status == 401 || response.status == 403 {
            return Err(TriageError::AiProvider(format!(
                "Gemini authentication failed (HTTP {}): check your API key.",
                response.status
            )));
        }
        if response.status == 429 {
            return Err(TriageError::AiProvider(
                "Gemini rate limit exceeded (HTTP 429): wait a moment and retry.".to_string(),
            ));
        }
        if !(200..300).contains(&response.status) {
            let detail = extract_gemini_error_message(&response.body)
                .unwrap_or_else(|| truncate_str(&response.body, 280));
            let safe_detail = redact_secret(&detail, &self.config.api_key);
            return Err(TriageError::AiProvider(format!(
                "Gemini API error (HTTP {}): {}",
                response.status, safe_detail
            )));
        }

        let raw_text = extract_candidate_text(&response.body)
            .map_err(|err| redact_error(err, &self.config.api_key))?;
        let usage = extract_gemini_usage(&response.body);
        let mut result = parse_structured_culling_response(
            &raw_text,
            items,
            is_burst,
            self.provider_id(),
            &self.config.model,
        )?;
        result.usage = usage;
        Ok(result)
    }

    fn propose_moods_internal(&self, request: &AiMoodRequest) -> Result<AiMoodResponse, TriageError> {
        if !self.is_configured() {
            return Err(TriageError::NotConfigured(
                "Gemini API key is not configured. Open AI Settings to add your key.".to_string(),
            ));
        }

        let prompt = build_mood_prompt(request);
        let b64 = encode_preview_jpeg_base64(&request.preview_path, self.config.max_image_edge)?;
        let payload = json!({
            "contents": [
                {
                    "role": "user",
                    "parts": [
                        { "text": prompt },
                        {
                            "inlineData": {
                                "mimeType": "image/jpeg",
                                "data": b64
                            }
                        }
                    ]
                }
            ],
            "generationConfig": {
                "temperature": 0.35,
                "responseMimeType": "application/json"
            }
        });
        let body_str = serde_json::to_string(&payload)?;
        let url = self.config.generate_content_url();

        let headers = [
            ("Content-Type", "application/json"),
            ("x-goog-api-key", self.config.api_key.as_str()),
        ];

        let response = self
            .transport
            .post_json(&url, &headers, &body_str, self.config.timeout_ms)
            .map_err(|err| redact_error(err, &self.config.api_key))?;

        if response.status == 401 || response.status == 403 {
            return Err(TriageError::AiProvider(format!(
                "Gemini authentication failed (HTTP {}): check your API key.",
                response.status
            )));
        }
        if response.status == 429 {
            return Err(TriageError::AiProvider(
                "Gemini rate limit exceeded (HTTP 429): wait a moment and retry.".to_string(),
            ));
        }
        if !(200..300).contains(&response.status) {
            let detail = extract_gemini_error_message(&response.body)
                .unwrap_or_else(|| truncate_str(&response.body, 280));
            let safe_detail = redact_secret(&detail, &self.config.api_key);
            return Err(TriageError::AiProvider(format!(
                "Gemini API error (HTTP {}): {}",
                response.status, safe_detail
            )));
        }

        let raw_text = extract_candidate_text(&response.body)
            .map_err(|err| redact_error(err, &self.config.api_key))?;
        let usage = extract_gemini_usage(&response.body);
        let mut mood_res = parse_mood_proposals_response(
            &raw_text,
            &request.photo_id,
            self.provider_id(),
            &self.config.model,
        )?;
        mood_res.usage = usage;
        Ok(mood_res)
    }
}

impl AiProvider for GeminiProvider {
    fn provider_id(&self) -> &'static str {
        "gemini"
    }

    fn model_id(&self) -> String {
        self.config.model.clone()
    }

    fn is_configured(&self) -> bool {
        !self.config.api_key.trim().is_empty()
    }

    fn evaluate(&self, request: &AiEvaluationRequest) -> Result<AiEvaluationResult, TriageError> {
        let batch = self.evaluate_chunk(
            std::slice::from_ref(request),
            false,
            request.prompt_profile.as_deref(),
        )?;
        batch.evaluations.into_iter().next().ok_or_else(|| {
            TriageError::AiProvider(format!(
                "Gemini returned no evaluation for photo {}",
                request.photo_id
            ))
        })
    }

    fn evaluate_batch(
        &self,
        request: &AiBatchEvaluationRequest,
    ) -> Result<AiBatchEvaluationResult, TriageError> {
        if request.items.is_empty() {
            return Ok(AiBatchEvaluationResult {
                evaluations: Vec::new(),
                burst_winner_photo_id: None,
                usage: AiTokenUsage::default(),
            });
        }

        let is_burst = request.burst_group_id.is_some() && request.items.len() > 1;
        if request.items.len() <= GEMINI_MAX_IMAGES_PER_REQUEST {
            return self.evaluate_chunk(
                &request.items,
                is_burst,
                request.intent_prompt.as_deref(),
            );
        }

        let mut all_evals = Vec::with_capacity(request.items.len());
        let mut total_usage = AiTokenUsage::default();
        for chunk in request.items.chunks(GEMINI_MAX_IMAGES_PER_REQUEST) {
            let res = self.evaluate_chunk(chunk, is_burst, request.intent_prompt.as_deref())?;
            all_evals.extend(res.evaluations);
            total_usage.add_assign(res.usage);
        }

        let burst_winner_photo_id = if is_burst && !all_evals.is_empty() {
            normalize_burst_ranks(&mut all_evals, None)
        } else {
            None
        };

        Ok(AiBatchEvaluationResult {
            evaluations: all_evals,
            burst_winner_photo_id,
            usage: total_usage,
        })
    }

    fn propose_moods(&self, request: &AiMoodRequest) -> Result<AiMoodResponse, TriageError> {
        self.propose_moods_internal(request)
    }
}

/// Downscale a cached preview image to fit within `max_edge_px` and encode as JPEG base64.
pub fn encode_preview_jpeg_base64(path: &Path, max_edge_px: u32) -> Result<String, TriageError> {
    let img = image::open(path)?;
    let resized = if img.width() > max_edge_px || img.height() > max_edge_px {
        img.thumbnail(max_edge_px, max_edge_px)
    } else {
        img
    };
    let rgb = resized.to_rgb8();
    let mut buf = Cursor::new(Vec::with_capacity(64 * 1024));
    let mut encoder = JpegEncoder::new_with_quality(&mut buf, 82);
    encoder.encode_image(&rgb)?;
    Ok(base64::engine::general_purpose::STANDARD.encode(buf.into_inner()))
}

pub(crate) fn build_culling_system_prompt(is_burst: bool, intent_prompt: Option<&str>) -> String {
    let mode_instruction = if is_burst {
        "You are evaluating a BURST SEQUENCE of near-duplicate photos taken moments apart. Compare every frame side-by-side, rank them from 1 (best keeper) to N (weakest) in `burstAiRank`, and identify `burstWinnerPhotoId`. Prefer frames with open eyes, flattering natural expressions, sharp subject focus (accounting for the local full-res sharpness metric provided alongside each frame), clean framing, and minimal clipping."
    } else {
        "You are evaluating individual photos for photography culling. Score each frame carefully for subject sharpness (using the local full-res sharpness metric alongside the preview), facial expression, blinks/closed eyes, gaze direction, head angle, framing, and overall aesthetic strength."
    };

    let intent_section = intent_prompt
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|intent| {
            format!(
                "\nUser culling intent / preference to prioritize: \"{intent}\". Weight `aestheticScore`, `suggestedPick`, `suggestedRating`, and `burstAiRank` toward frames that best satisfy this intent."
            )
        })
        .unwrap_or_default();

    format!(
        "You are an expert professional photography culling assistant inside Triage.\n\
         {mode_instruction}{intent_section}\n\n\
         IMPORTANT RULES:\n\
         - Return ONLY valid JSON matching the schema below.\n\
         - Include exactly ONE object in `evaluations` for every `photoId` supplied.\n\
         - Previews are downscaled to save bandwidth; trust the provided local full-resolution `sharpnessScore` and clipping % when deciding subtle focus differences.\n\
         - Enum values MUST be exact:\n\
           * `suggestedPick`: \"pick\" | \"reject\" | \"unflagged\"\n\
           * `smileQuality`: \"none\" | \"natural\" | \"candid\" | \"serious\" | \"awkward\"\n\
           * `gazeDirection`: \"none\" | \"camera\" | \"away\" | \"down\" | \"mixed\"\n\
           * `headAngle`: \"none\" | \"front\" | \"threeQuarter\" | \"profile\" | \"back\"\n\
         - `aestheticScore`: number 0.0 to 10.0.\n\
         - `suggestedRating`: integer 0 to 5.\n\
         - `tags`: 2 to 6 short lowercase descriptive phrases (e.g. \"natural smile\", \"eyes closed\", \"golden hour\", \"3/4 portrait\", \"sharp focus\").\n\n\
         Required JSON shape:\n\
         {{\n\
           \"burstWinnerPhotoId\": string | null,\n\
           \"evaluations\": [\n\
             {{\n\
               \"photoId\": string,\n\
               \"aestheticScore\": number,\n\
               \"focusSubjectOk\": boolean,\n\
               \"suggestedPick\": \"pick\" | \"reject\" | \"unflagged\",\n\
               \"suggestedRating\": integer,\n\
               \"hasFaces\": boolean,\n\
               \"faceCount\": integer,\n\
               \"eyesClosed\": boolean,\n\
               \"smileQuality\": \"none\" | \"natural\" | \"candid\" | \"serious\" | \"awkward\",\n\
               \"gazeDirection\": \"none\" | \"camera\" | \"away\" | \"down\" | \"mixed\",\n\
               \"headAngle\": \"none\" | \"front\" | \"threeQuarter\" | \"profile\" | \"back\",\n\
               \"framingNotes\": string,\n\
               \"rationale\": string,\n\
               \"tags\": [string],\n\
               \"burstAiRank\": integer | null\n\
             }}\n\
           ]\n\
         }}"
    )
}

pub(crate) fn format_frame_metadata_line(
    idx: usize,
    total: usize,
    item: &AiEvaluationRequest,
) -> String {
    let m = &item.metadata;
    format!(
        "Frame {} of {} — photoId: \"{}\" | file: {} | camera: {} | ISO: {} | aperture: {} | shutter: {} | localSharpness: {} | laplacian: {} | tenengrad: {} | highlightClipPct: {} | shadowClipPct: {} | localBurstRank: {}",
        idx + 1,
        total,
        item.photo_id,
        m.file_name.as_deref().unwrap_or("unknown"),
        m.camera_model.as_deref().unwrap_or("unknown"),
        m.iso.map(|v| v.to_string()).unwrap_or_else(|| "n/a".to_string()),
        m.aperture
            .map(|v| format!("f/{v:.1}"))
            .unwrap_or_else(|| "n/a".to_string()),
        m.shutter_speed.as_deref().unwrap_or("n/a"),
        m.sharpness_score
            .map(|v| format!("{v:.1}"))
            .unwrap_or_else(|| "n/a".to_string()),
        m.laplacian_variance
            .map(|v| format!("{v:.1}"))
            .unwrap_or_else(|| "n/a".to_string()),
        m.tenengrad_score
            .map(|v| format!("{v:.1}"))
            .unwrap_or_else(|| "n/a".to_string()),
        m.highlight_clipping_pct
            .map(|v| format!("{v:.2}%"))
            .unwrap_or_else(|| "n/a".to_string()),
        m.shadow_clipping_pct
            .map(|v| format!("{v:.2}%"))
            .unwrap_or_else(|| "n/a".to_string()),
        m.local_burst_rank
            .map(|v| format!("#{v}"))
            .unwrap_or_else(|| "n/a".to_string()),
    )
}

fn build_gemini_request_body(
    items: &[AiEvaluationRequest],
    is_burst: bool,
    intent_prompt: Option<&str>,
    max_image_edge: u32,
) -> Result<Value, TriageError> {
    let mut parts: Vec<Value> = Vec::with_capacity(items.len() * 2 + 2);
    let system_prompt = build_culling_system_prompt(is_burst, intent_prompt);

    parts.push(json!({ "text": system_prompt }));

    for (idx, item) in items.iter().enumerate() {
        let frame_desc = format_frame_metadata_line(idx, items.len(), item);
        parts.push(json!({ "text": frame_desc }));

        let b64 = encode_preview_jpeg_base64(&item.preview_path, max_image_edge)?;
        parts.push(json!({
            "inlineData": {
                "mimeType": "image/jpeg",
                "data": b64
            }
        }));
    }

    Ok(json!({
        "contents": [
            {
                "role": "user",
                "parts": parts
            }
        ],
        "generationConfig": {
            "temperature": 0.2,
            "responseMimeType": "application/json"
        }
    }))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawBatchResponse {
    #[serde(default)]
    burst_winner_photo_id: Option<String>,
    #[serde(default)]
    evaluations: Vec<RawEvalItem>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct RawEvalItem {
    photo_id: String,
    #[serde(default)]
    aesthetic_score: f32,
    #[serde(default = "default_true")]
    focus_subject_ok: bool,
    #[serde(default)]
    suggested_pick: Option<String>,
    #[serde(default)]
    suggested_rating: u8,
    #[serde(default)]
    has_faces: bool,
    #[serde(default)]
    face_count: u32,
    #[serde(default)]
    eyes_closed: bool,
    #[serde(default)]
    smile_quality: Option<String>,
    #[serde(default)]
    gaze_direction: Option<String>,
    #[serde(default)]
    head_angle: Option<String>,
    #[serde(default)]
    framing_notes: String,
    #[serde(default)]
    rationale: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    burst_ai_rank: Option<u32>,
}

fn default_true() -> bool {
    true
}

fn extract_candidate_text(response_body: &str) -> Result<String, TriageError> {
    let parsed: Value = serde_json::from_str(response_body).map_err(|err| {
        TriageError::AiProvider(format!("Failed parsing Gemini response JSON: {err}"))
    })?;

    if let Some(err_obj) = parsed.get("error") {
        let msg = err_obj
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("Unknown Gemini API error");
        return Err(TriageError::AiProvider(msg.to_string()));
    }

    let candidates = parsed
        .get("candidates")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            TriageError::AiProvider("Gemini response contained no candidates.".to_string())
        })?;

    for candidate in candidates {
        if let Some(parts) = candidate
            .get("content")
            .and_then(|c| c.get("parts"))
            .and_then(Value::as_array)
        {
            let mut combined = String::new();
            for part in parts {
                if let Some(text) = part.get("text").and_then(Value::as_str) {
                    combined.push_str(text);
                }
            }
            if !combined.trim().is_empty() {
                return Ok(combined);
            }
        }
    }

    let finish_reason = candidates
        .first()
        .and_then(|c| c.get("finishReason"))
        .and_then(Value::as_str)
        .unwrap_or("UNKNOWN");
    Err(TriageError::AiProvider(format!(
        "Gemini returned empty candidate text (finishReason: {finish_reason})."
    )))
}

pub(crate) fn extract_gemini_usage(response_body: &str) -> AiTokenUsage {
    let Ok(parsed) = serde_json::from_str::<Value>(response_body) else {
        return AiTokenUsage::default();
    };
    let Some(meta) = parsed.get("usageMetadata") else {
        return AiTokenUsage::default();
    };
    let input_tokens = meta
        .get("promptTokenCount")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let candidate_tokens = meta
        .get("candidatesTokenCount")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let thoughts_tokens = meta
        .get("thoughtsTokenCount")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let output_tokens = candidate_tokens.saturating_add(thoughts_tokens);
    let total_tokens = meta
        .get("totalTokenCount")
        .and_then(Value::as_u64)
        .unwrap_or_else(|| input_tokens.saturating_add(output_tokens));
    AiTokenUsage {
        input_tokens,
        output_tokens,
        total_tokens,
    }
}

pub(crate) fn strip_markdown_fences(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("```") {
        let after_lang = rest
            .find('\n')
            .map(|idx| &rest[idx + 1..])
            .unwrap_or(rest);
        if let Some(stripped) = after_lang.strip_suffix("```") {
            return stripped.trim();
        }
        return after_lang.trim();
    }
    trimmed
}

pub(crate) fn parse_structured_culling_response(
    raw_text: &str,
    items: &[AiEvaluationRequest],
    is_burst: bool,
    provider_id: &str,
    model_id: &str,
) -> Result<AiBatchEvaluationResult, TriageError> {
    let cleaned = strip_markdown_fences(raw_text);
    let parsed: RawBatchResponse = serde_json::from_str(cleaned).map_err(|err| {
        TriageError::AiProvider(format!(
            "Failed decoding Gemini culling JSON payload: {err}. Raw snippet: {}",
            truncate_str(cleaned, 200)
        ))
    })?;

    let valid_ids: HashMap<&str, usize> = items
        .iter()
        .enumerate()
        .map(|(i, item)| (item.photo_id.as_str(), i))
        .collect();

    let evaluated_at_ms = now_epoch_ms();
    let mut by_photo_id: HashMap<String, AiEvaluationResult> = HashMap::new();

    for raw in parsed.evaluations {
        let target_id = if valid_ids.contains_key(raw.photo_id.as_str()) {
            raw.photo_id
        } else if items.len() == 1 {
            items[0].photo_id.clone()
        } else {
            continue;
        };

        let suggested_pick = raw
            .suggested_pick
            .as_deref()
            .and_then(|s| s.parse::<PickFlag>().ok())
            .unwrap_or(PickFlag::Unflagged);
        let smile_quality = raw
            .smile_quality
            .as_deref()
            .and_then(|s| s.parse::<SmileQuality>().ok())
            .unwrap_or(SmileQuality::None);
        let gaze_direction = raw
            .gaze_direction
            .as_deref()
            .and_then(|s| s.parse::<GazeDirection>().ok())
            .unwrap_or(GazeDirection::None);
        let head_angle = raw
            .head_angle
            .as_deref()
            .and_then(|s| s.parse::<HeadAngle>().ok())
            .unwrap_or(HeadAngle::None);

        let mut tags: Vec<String> = raw
            .tags
            .into_iter()
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .collect();
        tags.truncate(10);

        let score = if raw.aesthetic_score.is_finite() {
            (raw.aesthetic_score.clamp(0.0, 10.0) * 10.0).round() / 10.0
        } else {
            0.0
        };

        by_photo_id.insert(
            target_id.clone(),
            AiEvaluationResult {
                photo_id: target_id,
                provider_id: provider_id.to_string(),
                model_id: model_id.to_string(),
                aesthetic_score: score,
                focus_subject_ok: raw.focus_subject_ok,
                suggested_pick,
                suggested_rating: raw.suggested_rating.min(5),
                has_faces: raw.has_faces || raw.face_count > 0,
                face_count: if raw.face_count > 0 {
                    raw.face_count
                } else if raw.has_faces {
                    1
                } else {
                    0
                },
                eyes_closed: raw.eyes_closed,
                smile_quality,
                gaze_direction,
                head_angle,
                framing_notes: raw.framing_notes.trim().to_string(),
                rationale: raw.rationale.trim().to_string(),
                tags,
                burst_ai_rank: if is_burst { raw.burst_ai_rank } else { None },
                evaluated_at_ms,
            },
        );
    }

    if by_photo_id.is_empty() {
        return Err(TriageError::AiProvider(
            "Gemini returned no matching evaluations for requested photo IDs.".to_string(),
        ));
    }

    let mut evaluations: Vec<AiEvaluationResult> = items
        .iter()
        .filter_map(|req| by_photo_id.remove(&req.photo_id))
        .collect();

    let burst_winner_photo_id = if is_burst {
        let preferred_winner = parsed
            .burst_winner_photo_id
            .filter(|id| evaluations.iter().any(|e| &e.photo_id == id));
        normalize_burst_ranks(&mut evaluations, preferred_winner.as_deref())
    } else {
        None
    };

    Ok(AiBatchEvaluationResult {
        evaluations,
        burst_winner_photo_id,
        usage: AiTokenUsage::default(),
    })
}

fn normalize_burst_ranks(
    evaluations: &mut [AiEvaluationResult],
    preferred_winner_id: Option<&str>,
) -> Option<String> {
    if evaluations.is_empty() {
        return None;
    }

    let mut order: Vec<usize> = (0..evaluations.len()).collect();
    order.sort_by(|&a, &b| {
        let a_win = preferred_winner_id == Some(evaluations[a].photo_id.as_str());
        let b_win = preferred_winner_id == Some(evaluations[b].photo_id.as_str());
        b_win
            .cmp(&a_win)
            .then_with(|| {
                let ra = evaluations[a].burst_ai_rank.unwrap_or(u32::MAX);
                let rb = evaluations[b].burst_ai_rank.unwrap_or(u32::MAX);
                ra.cmp(&rb)
            })
            .then_with(|| {
                evaluations[b]
                    .aesthetic_score
                    .total_cmp(&evaluations[a].aesthetic_score)
            })
            .then_with(|| evaluations[a].eyes_closed.cmp(&evaluations[b].eyes_closed))
            .then_with(|| evaluations[a].photo_id.cmp(&evaluations[b].photo_id))
    });

    for (idx, eval_idx) in order.iter().enumerate() {
        evaluations[*eval_idx].burst_ai_rank = Some((idx + 1) as u32);
    }

    Some(evaluations[order[0]].photo_id.clone())
}

fn extract_gemini_error_message(body: &str) -> Option<String> {
    let val: Value = serde_json::from_str(body).ok()?;
    val.get("error")?
        .get("message")?
        .as_str()
        .map(ToOwned::to_owned)
}

pub(crate) fn truncate_str(s: &str, max_chars: usize) -> String {
    let mut out: String = s.chars().take(max_chars).collect();
    if s.chars().count() > max_chars {
        out.push_str("...");
    }
    out
}

pub(crate) fn redact_secret(text: &str, secret: &str) -> String {
    let trimmed = secret.trim();
    if trimmed.is_empty() {
        text.to_string()
    } else {
        text.replace(trimmed, "[REDACTED]")
    }
}

fn redact_error(err: TriageError, secret: &str) -> TriageError {
    match err {
        TriageError::AiProvider(msg) => TriageError::AiProvider(redact_secret(&msg, secret)),
        TriageError::Network(msg) => TriageError::Network(redact_secret(&msg, secret)),
        TriageError::NotConfigured(msg) => TriageError::NotConfigured(redact_secret(&msg, secret)),
        TriageError::InvalidInput(msg) => TriageError::InvalidInput(redact_secret(&msg, secret)),
        TriageError::Internal(msg) => TriageError::Internal(redact_secret(&msg, secret)),
        other => other,
    }
}

pub(crate) fn build_mood_prompt(request: &AiMoodRequest) -> String {
    let m = &request.metadata;
    let direction_section = request
        .mood_prompt
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|p| format!("\nUser creative direction: \"{p}\". Tailor the proposed moods strongly around this direction while keeping skin tones natural and highlights controlled."))
        .unwrap_or_default();

    format!(
        "You are an expert colorist and photo editor inside Triage.\n\
         Inspect this photograph's lighting, exposure balance, skin tones, white balance, color palette, and scene mood.{direction_section}\n\
         Propose 3 to 4 distinct, tasteful, non-destructive color grading mood cards tailored specifically to this image.\n\
         Each mood card outputs an Adobe Camera Raw style `EditRecipe` (auto base exposure/WB correction + creative tone & color grade).\n\n\
         Photo metadata — photoId: \"{}\" | file: {} | camera: {} | ISO: {} | aperture: {} | shutter: {} | highlightClipPct: {} | shadowClipPct: {}\n\n\
         IMPORTANT RULES:\n\
         - Return ONLY valid JSON matching the schema below.\n\
         - Output 3 or 4 objects in `moods`.\n\
         - Keep `exposure` in [-5.0, 5.0]; `contrast`, `highlights`, `shadows`, `whites`, `blacks`, `temp`, `tint`, `vibrance`, `saturation` in [-100.0, 100.0].\n\
         - Keep `hsl.<band>.{{hue,saturation,luminance}}` in [-100.0, 100.0] across `red`, `orange`, `yellow`, `green`, `aqua`, `blue`, `purple`, `magenta`.\n\
         - Keep `colorGrading.{{shadows,midtones,highlights}}` with `hue` in [0.0, 360.0], `saturation` in [0.0, 100.0], `luminance` in [-100.0, 100.0]; `blending` in [0.0, 100.0]; `balance` in [-100.0, 100.0].\n\
         - Keep `vignette.amount` in [-100.0, 100.0], `midpoint`/`feather` in [0.0, 100.0]; `grain.amount`/`size`/`roughness` in [0.0, 100.0].\n\
         - Keep `toneCurve.{{rgb,red,green,blue}}` as sorted `[ {{\"x\": 0.0..1.0, \"y\": 0.0..1.0}} ]` arrays with at least 2 points.\n\
         - Leave `crop` as default full-frame (`top: 0, left: 0, bottom: 1, right: 1, angle: 0`) unless a subtle straighten is clearly helpful.\n\n\
         Required JSON shape:\n\
         {{\n\
           \"moods\": [\n\
             {{\n\
               \"id\": \"warm-editorial\",\n\
               \"name\": \"Warm Editorial\",\n\
               \"description\": \"Balances highlights and warms skin tones with soft filmic contrast.\",\n\
               \"recipe\": {{\n\
                 \"version\": 1,\n\
                 \"presetName\": \"Warm Editorial\",\n\
                 \"exposure\": 0.2,\n\
                 \"contrast\": 14.0,\n\
                 \"highlights\": -25.0,\n\
                 \"shadows\": 18.0,\n\
                 \"whites\": 8.0,\n\
                 \"blacks\": -6.0,\n\
                 \"temp\": 10.0,\n\
                 \"tint\": 2.0,\n\
                 \"vibrance\": 12.0,\n\
                 \"saturation\": -2.0,\n\
                 \"toneCurve\": {{\n\
                   \"rgb\": [{{\"x\": 0.0, \"y\": 0.03}}, {{\"x\": 0.5, \"y\": 0.52}}, {{\"x\": 1.0, \"y\": 0.97}}],\n\
                   \"red\": [{{\"x\": 0.0, \"y\": 0.0}}, {{\"x\": 1.0, \"y\": 1.0}}],\n\
                   \"green\": [{{\"x\": 0.0, \"y\": 0.0}}, {{\"x\": 1.0, \"y\": 1.0}}],\n\
                   \"blue\": [{{\"x\": 0.0, \"y\": 0.0}}, {{\"x\": 1.0, \"y\": 1.0}}]\n\
                 }},\n\
                 \"hsl\": {{\n\
                   \"red\": {{\"hue\": 0, \"saturation\": 0, \"luminance\": 0}},\n\
                   \"orange\": {{\"hue\": 0, \"saturation\": 6, \"luminance\": 4}},\n\
                   \"yellow\": {{\"hue\": -6, \"saturation\": -4, \"luminance\": 0}},\n\
                   \"green\": {{\"hue\": -8, \"saturation\": -10, \"luminance\": -4}},\n\
                   \"aqua\": {{\"hue\": 0, \"saturation\": 0, \"luminance\": 0}},\n\
                   \"blue\": {{\"hue\": -4, \"saturation\": -8, \"luminance\": -6}},\n\
                   \"purple\": {{\"hue\": 0, \"saturation\": 0, \"luminance\": 0}},\n\
                   \"magenta\": {{\"hue\": 0, \"saturation\": 0, \"luminance\": 0}}\n\
                 }},\n\
                 \"colorGrading\": {{\n\
                   \"shadows\": {{\"hue\": 215, \"saturation\": 12, \"luminance\": -4}},\n\
                   \"midtones\": {{\"hue\": 35, \"saturation\": 6, \"luminance\": 0}},\n\
                   \"highlights\": {{\"hue\": 42, \"saturation\": 10, \"luminance\": 2}},\n\
                   \"blending\": 55.0,\n\
                   \"balance\": 0.0\n\
                 }},\n\
                 \"vignette\": {{\"amount\": -12.0, \"midpoint\": 50.0, \"feather\": 60.0}},\n\
                 \"grain\": {{\"amount\": 10.0, \"size\": 25.0, \"roughness\": 50.0}},\n\
                 \"crop\": {{\"top\": 0.0, \"left\": 0.0, \"bottom\": 1.0, \"right\": 1.0, \"angle\": 0.0, \"aspectRatio\": null}}\n\
               }}\n\
             }}\n\
           ]\n\
         }}",
        request.photo_id,
        m.file_name.as_deref().unwrap_or("unknown"),
        m.camera_model.as_deref().unwrap_or("unknown"),
        m.iso.map(|v| v.to_string()).unwrap_or_else(|| "n/a".to_string()),
        m.aperture
            .map(|v| format!("f/{v:.1}"))
            .unwrap_or_else(|| "n/a".to_string()),
        m.shutter_speed.as_deref().unwrap_or("n/a"),
        m.highlight_clipping_pct
            .map(|v| format!("{v:.2}%"))
            .unwrap_or_else(|| "n/a".to_string()),
        m.shadow_clipping_pct
            .map(|v| format!("{v:.2}%"))
            .unwrap_or_else(|| "n/a".to_string()),
    )
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawMoodEnvelope {
    #[serde(default)]
    moods: Vec<RawMoodItem>,
}

#[derive(Debug, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct RawMoodItem {
    id: String,
    name: String,
    description: String,
    recipe: EditRecipe,
}

impl Default for RawMoodItem {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            description: String::new(),
            recipe: EditRecipe::default(),
        }
    }
}

fn slugify_mood_id(raw: &str, idx: usize) -> String {
    let mut slug = String::with_capacity(raw.len());
    let mut prev_dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
    }
    let trimmed = slug.trim_matches('-');
    if trimmed.is_empty() {
        format!("mood-{}", idx + 1)
    } else {
        trimmed.to_string()
    }
}

pub(crate) fn parse_mood_proposals_response(
    raw_text: &str,
    photo_id: &str,
    provider_id: &str,
    model_id: &str,
) -> Result<AiMoodResponse, TriageError> {
    let cleaned = strip_markdown_fences(raw_text);
    let raw_items: Vec<RawMoodItem> =
        if let Ok(envelope) = serde_json::from_str::<RawMoodEnvelope>(cleaned) {
            if !envelope.moods.is_empty() {
                envelope.moods
            } else {
                return Err(TriageError::AiProvider(format!(
                    "{provider_id} returned no mood proposals."
                )));
            }
        } else if let Ok(array) = serde_json::from_str::<Vec<RawMoodItem>>(cleaned) {
            array
        } else {
            return Err(TriageError::AiProvider(format!(
                "Failed decoding {provider_id} mood JSON payload. Raw snippet: {}",
                truncate_str(cleaned, 200)
            )));
        };

    if raw_items.is_empty() {
        return Err(TriageError::AiProvider(format!(
            "{provider_id} returned an empty mood proposal list."
        )));
    }

    let mut moods: Vec<AiMoodProposal> = Vec::with_capacity(4);
    for (idx, item) in raw_items.into_iter().take(4).enumerate() {
        let name = if item.name.trim().is_empty() {
            format!("Mood {}", idx + 1)
        } else {
            item.name.trim().to_string()
        };
        let base_id = if item.id.trim().is_empty() {
            slugify_mood_id(&name, idx)
        } else {
            slugify_mood_id(item.id.trim(), idx)
        };
        let id = if moods.iter().any(|m| m.id == base_id) {
            format!("{base_id}-{}", idx + 1)
        } else {
            base_id
        };
        let description = if item.description.trim().is_empty() {
            "AI-tailored color grade and base exposure correction.".to_string()
        } else {
            item.description.trim().to_string()
        };
        let mut recipe = item.recipe.sanitized();
        if recipe.preset_name.is_none() {
            recipe.preset_name = Some(name.clone());
        }
        moods.push(AiMoodProposal {
            id,
            name,
            description,
            recipe,
        });
    }

    // Enforce 3..=4 mood card count cleanly if a provider returns only 1 or 2 cards.
    let base_recipe = moods[0].recipe.clone();
    let fallback_variants = [
        (
            "clean-balanced",
            "Clean Balanced",
            "Neutral exposure and white balance correction preserving natural skin tones.",
            {
                let mut r = EditRecipe::default();
                r.preset_name = Some("Clean Balanced".to_string());
                r.exposure = base_recipe.exposure;
                r.temp = base_recipe.temp * 0.5;
                r.tint = base_recipe.tint * 0.5;
                r.highlights = -18.0;
                r.shadows = 15.0;
                r.vibrance = 8.0;
                r.sanitized()
            },
        ),
        (
            "warm-filmic",
            "Warm Filmic",
            "Gentle golden warmth with soft matte shadows and subtle grain.",
            {
                let mut r = base_recipe.clone();
                r.preset_name = Some("Warm Filmic".to_string());
                r.temp = (r.temp + 12.0).clamp(-100.0, 100.0);
                r.contrast = (r.contrast + 10.0).clamp(-100.0, 100.0);
                r.grain.amount = r.grain.amount.max(12.0);
                r.sanitized()
            },
        ),
        (
            "crisp-cool-editorial",
            "Crisp Editorial",
            "Clean cool shadow separation with punchy midtone clarity.",
            {
                let mut r = base_recipe;
                r.preset_name = Some("Crisp Editorial".to_string());
                r.temp = (r.temp - 8.0).clamp(-100.0, 100.0);
                r.contrast = (r.contrast + 16.0).clamp(-100.0, 100.0);
                r.color_grading.shadows.hue = 215.0;
                r.color_grading.shadows.saturation = 14.0;
                r.sanitized()
            },
        ),
    ];

    let mut variant_idx = 0usize;
    while moods.len() < 3 && variant_idx < fallback_variants.len() {
        let (vid, vname, vdesc, vrecipe) = &fallback_variants[variant_idx];
        variant_idx += 1;
        if moods.iter().any(|m| m.id == *vid || m.name.eq_ignore_ascii_case(vname)) {
            continue;
        }
        moods.push(AiMoodProposal {
            id: (*vid).to_string(),
            name: (*vname).to_string(),
            description: (*vdesc).to_string(),
            recipe: vrecipe.clone(),
        });
    }

    Ok(AiMoodResponse {
        photo_id: photo_id.to_string(),
        provider_id: provider_id.to_string(),
        model_id: model_id.to_string(),
        moods,
        generated_at_ms: now_epoch_ms(),
        usage: AiTokenUsage::default(),
    })
}

pub fn mask_api_key(key: &str) -> Option<String> {
    let trimmed = key.trim();
    if trimmed.is_empty() {
        return None;
    }
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() <= 8 {
        return Some("••••••••".to_string());
    }
    let prefix: String = chars[..4].iter().collect();
    let suffix: String = chars[chars.len() - 4..].iter().collect();
    Some(format!("{prefix}••••{suffix}"))
}

#[derive(Debug, Default, Clone, Copy)]
pub struct WinHttpTransport;

#[cfg(windows)]
mod winhttp_impl {
    use std::ffi::c_void;

    use windows::core::PCWSTR;
    use windows::Win32::Networking::WinHttp::{
        WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen,
        WinHttpOpenRequest, WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData,
        WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_ADDREQ_FLAG_REPLACE,
        WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS, WINHTTP_QUERY_FLAG_NUMBER,
        WINHTTP_QUERY_STATUS_CODE,
    };

    use super::{GeminiHttpTransport, HttpResponse, WinHttpTransport};
    use crate::error::TriageError;

    struct HInternetGuard(*mut c_void);

    impl Drop for HInternetGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = WinHttpCloseHandle(self.0);
                }
            }
        }
    }

    fn to_wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    struct ParsedUrl {
        https: bool,
        host: String,
        port: u16,
        path_and_query: String,
    }

    fn parse_http_url(url: &str) -> Result<ParsedUrl, TriageError> {
        let (https, rest) = if let Some(r) = url.strip_prefix("https://") {
            (true, r)
        } else if let Some(r) = url.strip_prefix("http://") {
            (false, r)
        } else {
            return Err(TriageError::InvalidInput(format!(
                "Unsupported URL scheme: {url}"
            )));
        };

        let (authority, path_and_query) = match rest.find('/') {
            Some(idx) => (&rest[..idx], rest[idx..].to_string()),
            None => (rest, "/".to_string()),
        };

        let default_port = if https { 443 } else { 80 };
        let (host, port) = if let Some(colon_idx) = authority.rfind(':') {
            let h = &authority[..colon_idx];
            let p_str = &authority[colon_idx + 1..];
            let port = p_str.parse::<u16>().map_err(|_| {
                TriageError::InvalidInput(format!("Invalid port in URL: {url}"))
            })?;
            (h.to_string(), port)
        } else {
            (authority.to_string(), default_port)
        };

        if host.is_empty() {
            return Err(TriageError::InvalidInput(format!(
                "Missing host in URL: {url}"
            )));
        }

        Ok(ParsedUrl {
            https,
            host,
            port,
            path_and_query,
        })
    }

    impl GeminiHttpTransport for WinHttpTransport {
        fn post_json(
            &self,
            url: &str,
            headers: &[(&str, &str)],
            body: &str,
            timeout_ms: u32,
        ) -> Result<HttpResponse, TriageError> {
            let parsed = parse_http_url(url)?;
            let agent = to_wide_null("Triage/0.2");
            let host_w = to_wide_null(&parsed.host);
            let path_w = to_wide_null(&parsed.path_and_query);
            let method_w = to_wide_null("POST");

            unsafe {
                let session = WinHttpOpen(
                    PCWSTR(agent.as_ptr()),
                    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                    PCWSTR::null(),
                    PCWSTR::null(),
                    0,
                );
                if session.is_null() {
                    return Err(TriageError::Network(format!(
                        "WinHttpOpen failed: {}",
                        std::io::Error::last_os_error()
                    )));
                }
                let session = HInternetGuard(session);

                let receive_timeout = timeout_ms.min(i32::MAX as u32) as i32;
                let _ = WinHttpSetTimeouts(session.0, 15_000, 15_000, 30_000, receive_timeout);

                let connect = WinHttpConnect(session.0, PCWSTR(host_w.as_ptr()), parsed.port, 0);
                if connect.is_null() {
                    return Err(TriageError::Network(format!(
                        "WinHttpConnect failed for {}:{}: {}",
                        parsed.host,
                        parsed.port,
                        std::io::Error::last_os_error()
                    )));
                }
                let connect = HInternetGuard(connect);

                let flags = if parsed.https {
                    WINHTTP_FLAG_SECURE
                } else {
                    WINHTTP_OPEN_REQUEST_FLAGS(0)
                };
                let request = WinHttpOpenRequest(
                    connect.0,
                    PCWSTR(method_w.as_ptr()),
                    PCWSTR(path_w.as_ptr()),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    std::ptr::null(),
                    flags,
                );
                if request.is_null() {
                    return Err(TriageError::Network(format!(
                        "WinHttpOpenRequest failed: {}",
                        std::io::Error::last_os_error()
                    )));
                }
                let request = HInternetGuard(request);

                for (name, value) in headers {
                    let line = format!("{name}: {value}\r\n");
                    let line_w: Vec<u16> = line.encode_utf16().collect();
                    WinHttpAddRequestHeaders(
                        request.0,
                        &line_w,
                        WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
                    )
                    .map_err(|err| {
                        TriageError::Network(format!("WinHttpAddRequestHeaders failed: {err}"))
                    })?;
                }

                let body_bytes = body.as_bytes();
                let body_len = u32::try_from(body_bytes.len()).map_err(|_| {
                    TriageError::InvalidInput("Request body exceeds 4 GiB".to_string())
                })?;

                WinHttpSendRequest(
                    request.0,
                    None,
                    Some(body_bytes.as_ptr() as *const c_void),
                    body_len,
                    body_len,
                    0,
                )
                .map_err(|err| {
                    TriageError::Network(format!("WinHttpSendRequest failed: {err}"))
                })?;

                WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(|err| {
                    TriageError::Network(format!("WinHttpReceiveResponse failed: {err}"))
                })?;

                let mut status_code: u32 = 0;
                let mut status_size = std::mem::size_of::<u32>() as u32;
                WinHttpQueryHeaders(
                    request.0,
                    WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                    PCWSTR::null(),
                    Some(&mut status_code as *mut u32 as *mut c_void),
                    &mut status_size,
                    std::ptr::null_mut(),
                )
                .map_err(|err| {
                    TriageError::Network(format!("WinHttpQueryHeaders failed: {err}"))
                })?;

                let mut response_bytes = Vec::new();
                loop {
                    let mut available: u32 = 0;
                    WinHttpQueryDataAvailable(request.0, &mut available).map_err(|err| {
                        TriageError::Network(format!("WinHttpQueryDataAvailable failed: {err}"))
                    })?;
                    if available == 0 {
                        break;
                    }
                    let mut chunk = vec![0u8; available as usize];
                    let mut read: u32 = 0;
                    WinHttpReadData(
                        request.0,
                        chunk.as_mut_ptr() as *mut c_void,
                        available,
                        &mut read,
                    )
                    .map_err(|err| {
                        TriageError::Network(format!("WinHttpReadData failed: {err}"))
                    })?;
                    if read == 0 {
                        break;
                    }
                    response_bytes.extend_from_slice(&chunk[..read as usize]);
                }

                let body_text = String::from_utf8_lossy(&response_bytes).into_owned();
                Ok(HttpResponse {
                    status: status_code as u16,
                    body: body_text,
                })
            }
        }
    }
}

#[cfg(not(windows))]
impl GeminiHttpTransport for WinHttpTransport {
    fn post_json(
        &self,
        _url: &str,
        _headers: &[(&str, &str)],
        _body: &str,
        _timeout_ms: u32,
    ) -> Result<HttpResponse, TriageError> {
        Err(TriageError::NotConfigured(
            "WinHTTP transport is only supported on Windows".to_string(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::ai_provider::AiMetadataSummary;
    use crate::test_fixtures::{build_synthetic_jpeg, sharp_checkerboard_pixel};
    use std::path::PathBuf;
    use std::sync::Mutex;
    use tempfile::tempdir;

    struct MockTransport {
        response: HttpResponse,
        captured_urls: Mutex<Vec<String>>,
        captured_headers: Mutex<Vec<Vec<(String, String)>>>,
        captured_bodies: Mutex<Vec<String>>,
    }

    impl MockTransport {
        fn new(status: u16, body: String) -> Self {
            Self {
                response: HttpResponse { status, body },
                captured_urls: Mutex::new(Vec::new()),
                captured_headers: Mutex::new(Vec::new()),
                captured_bodies: Mutex::new(Vec::new()),
            }
        }
    }

    impl GeminiHttpTransport for MockTransport {
        fn post_json(
            &self,
            url: &str,
            headers: &[(&str, &str)],
            body: &str,
            _timeout_ms: u32,
        ) -> Result<HttpResponse, TriageError> {
            self.captured_urls.lock().unwrap().push(url.to_string());
            self.captured_headers.lock().unwrap().push(
                headers
                    .iter()
                    .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                    .collect(),
            );
            self.captured_bodies.lock().unwrap().push(body.to_string());
            Ok(self.response.clone())
        }
    }

    fn make_req(id: &str, preview_path: PathBuf, sharpness: f64) -> AiEvaluationRequest {
        AiEvaluationRequest {
            photo_id: id.to_string(),
            preview_path,
            metadata: AiMetadataSummary {
                file_name: Some(format!("{id}.ARW")),
                camera_model: Some("ILCE-6700".to_string()),
                iso: Some(400),
                shutter_speed: Some("1/500".to_string()),
                aperture: Some(1.8),
                sharpness_score: Some(sharpness),
                laplacian_variance: Some(sharpness),
                tenengrad_score: Some(sharpness * 1.4),
                highlight_clipping_pct: Some(0.2),
                shadow_clipping_pct: Some(0.4),
                burst_group_id: Some("burst-1".to_string()),
                local_burst_rank: Some(1),
            },
            prompt_profile: None,
        }
    }

    #[test]
    fn downscales_preview_within_max_edge_and_encodes_valid_jpeg() {
        let dir = tempdir().unwrap();
        let img_path = dir.path().join("wide.jpg");
        let bytes = build_synthetic_jpeg(1200, 800, sharp_checkerboard_pixel(8), None);
        std::fs::write(&img_path, bytes).unwrap();

        let b64 = encode_preview_jpeg_base64(&img_path, 512).unwrap();
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .unwrap();
        let img = image::load_from_memory(&decoded).unwrap();
        assert!(img.width() <= 512 && img.height() <= 512);
        assert_eq!(img.width(), 512);
    }

    #[test]
    fn multi_image_burst_evaluation_sends_all_frames_and_ranks_winner() {
        let dir = tempdir().unwrap();
        let p1 = dir.path().join("f1.jpg");
        let p2 = dir.path().join("f2.jpg");
        std::fs::write(&p1, build_synthetic_jpeg(128, 128, sharp_checkerboard_pixel(4), None))
            .unwrap();
        std::fs::write(&p2, build_synthetic_jpeg(128, 128, sharp_checkerboard_pixel(6), None))
            .unwrap();

        let candidate_json = json!({
            "burstWinnerPhotoId": "photo_2",
            "evaluations": [
                {
                    "photoId": "photo_1",
                    "aestheticScore": 5.4,
                    "focusSubjectOk": true,
                    "suggestedPick": "reject",
                    "suggestedRating": 2,
                    "hasFaces": true,
                    "faceCount": 1,
                    "eyesClosed": true,
                    "smileQuality": "awkward",
                    "gazeDirection": "down",
                    "headAngle": "front",
                    "framingNotes": "Slightly tight headroom",
                    "rationale": "Subject blinked mid-frame",
                    "tags": ["eyes closed", "mid blink"],
                    "burstAiRank": 2
                },
                {
                    "photoId": "photo_2",
                    "aestheticScore": 9.1,
                    "focusSubjectOk": true,
                    "suggestedPick": "pick",
                    "suggestedRating": 5,
                    "hasFaces": true,
                    "faceCount": 1,
                    "eyesClosed": false,
                    "smileQuality": "natural",
                    "gazeDirection": "camera",
                    "headAngle": "threeQuarter",
                    "framingNotes": "Clean rule-of-thirds portrait",
                    "rationale": "Crisp eyes and genuine warm smile",
                    "tags": ["natural smile", "sharp eyes", "3/4 portrait"],
                    "burstAiRank": 1
                }
            ]
        });

        let api_response = json!({
            "candidates": [{
                "content": {
                    "parts": [{ "text": format!("```json\n{}\n```", candidate_json) }]
                }
            }]
        });

        let mock = Arc::new(MockTransport::new(200, api_response.to_string()));
        let config = GeminiConfig::new(
            "AIzaSyTESTKEY1234567890".to_string(),
            Some("gemini-2.5-flash".to_string()),
            Some(768),
        );
        let provider = GeminiProvider::with_transport(config, mock.clone());

        let result = provider
            .evaluate_batch(&AiBatchEvaluationRequest {
                items: vec![
                    make_req("photo_1", p1, 120.5),
                    make_req("photo_2", p2, 345.0),
                ],
                burst_group_id: Some("burst-1".to_string()),
                intent_prompt: Some("natural smile looking at camera".to_string()),
            })
            .unwrap();

        assert_eq!(result.burst_winner_photo_id.as_deref(), Some("photo_2"));
        assert_eq!(result.evaluations.len(), 2);

        let e1 = &result.evaluations[0];
        assert_eq!(e1.photo_id, "photo_1");
        assert!(e1.eyes_closed);
        assert_eq!(e1.smile_quality, SmileQuality::Awkward);
        assert_eq!(e1.burst_ai_rank, Some(2));

        let e2 = &result.evaluations[1];
        assert_eq!(e2.photo_id, "photo_2");
        assert!(!e2.eyes_closed);
        assert_eq!(e2.smile_quality, SmileQuality::Natural);
        assert_eq!(e2.head_angle, HeadAngle::ThreeQuarter);
        assert_eq!(e2.gaze_direction, GazeDirection::Camera);
        assert_eq!(e2.suggested_pick, PickFlag::Pick);
        assert_eq!(e2.suggested_rating, 5);
        assert_eq!(e2.burst_ai_rank, Some(1));

        // Verify key sent in header (not URL) and both inlineData parts + metrics sent in one call
        let urls = mock.captured_urls.lock().unwrap();
        assert_eq!(urls.len(), 1);
        assert!(!urls[0].contains("AIzaSyTESTKEY"));
        assert!(urls[0].ends_with("/models/gemini-2.5-flash:generateContent"));

        let headers = &mock.captured_headers.lock().unwrap()[0];
        assert!(headers
            .iter()
            .any(|(k, v)| k == "x-goog-api-key" && v == "AIzaSyTESTKEY1234567890"));

        let sent_body: Value = serde_json::from_str(&mock.captured_bodies.lock().unwrap()[0]).unwrap();
        let parts = sent_body["contents"][0]["parts"].as_array().unwrap();
        let image_parts = parts.iter().filter(|p| p.get("inlineData").is_some()).count();
        assert_eq!(image_parts, 2);
        let body_str = sent_body.to_string();
        assert!(body_str.contains("345.0"));
        assert!(body_str.contains("natural smile looking at camera"));
    }

    #[test]
    fn auth_and_rate_limit_errors_surface_cleanly() {
        let dir = tempdir().unwrap();
        let p1 = dir.path().join("f1.jpg");
        std::fs::write(&p1, build_synthetic_jpeg(64, 64, sharp_checkerboard_pixel(4), None))
            .unwrap();

        let mock_401 = Arc::new(MockTransport::new(401, r#"{"error":{"message":"API key invalid"}}"#.to_string()));
        let provider_401 = GeminiProvider::with_transport(
            GeminiConfig::new("bad-key".to_string(), None, None),
            mock_401,
        );
        let err = provider_401.evaluate(&make_req("p1", p1.clone(), 100.0)).unwrap_err();
        assert!(err.to_string().contains("authentication failed"));

        let mock_429 = Arc::new(MockTransport::new(429, "quota exceeded".to_string()));
        let provider_429 = GeminiProvider::with_transport(
            GeminiConfig::new("rate-limited-key".to_string(), None, None),
            mock_429,
        );
        let err = provider_429.evaluate(&make_req("p1", p1, 100.0)).unwrap_err();
        assert!(err.to_string().contains("rate limit"));
    }

    #[test]
    fn propose_moods_returns_sanitized_mood_cards_without_exposing_key() {
        let dir = tempdir().unwrap();
        let p1 = dir.path().join("portrait.jpg");
        std::fs::write(&p1, build_synthetic_jpeg(128, 128, sharp_checkerboard_pixel(6), None))
            .unwrap();

        let mood_payload = json!({
            "moods": [
                {
                    "id": "golden-skin",
                    "name": "Golden Skin",
                    "description": "Warm golden hour skin tones with gentle highlight recovery.",
                    "recipe": {
                        "exposure": 9.5,
                        "contrast": 18.0,
                        "highlights": -32.0,
                        "shadows": 24.0,
                        "temp": 16.0,
                        "hsl": {
                            "orange": { "hue": -4.0, "saturation": 12.0, "luminance": 6.0 }
                        },
                        "colorGrading": {
                            "shadows": { "hue": 220.0, "saturation": 18.0, "luminance": -5.0 },
                            "highlights": { "hue": 45.0, "saturation": 14.0, "luminance": 3.0 }
                        },
                        "vignette": { "amount": -15.0, "midpoint": 50.0, "feather": 60.0 },
                        "grain": { "amount": 12.0, "size": 25.0, "roughness": 50.0 }
                    }
                },
                {
                    "id": "clean-editorial",
                    "name": "Clean Editorial",
                    "description": "Balanced contrast with neutral whites.",
                    "recipe": { "exposure": 0.25, "contrast": 12.0 }
                },
                {
                    "id": "cinematic-teal",
                    "name": "Cinematic Teal",
                    "description": "Cool shadows paired with warm midtones.",
                    "recipe": { "temp": -6.0, "vibrance": 15.0 }
                },
                {
                    "id": "soft-bw",
                    "name": "Soft Monochrome",
                    "description": "Filmic black and white conversion.",
                    "recipe": { "saturation": -100.0, "contrast": 24.0, "grain": { "amount": 25.0 } }
                },
                {
                    "id": "extra-fifth",
                    "name": "Extra Fifth",
                    "description": "Should be trimmed to keep 3..=4 bounds.",
                    "recipe": { "exposure": 0.1 }
                }
            ]
        });

        let api_response = json!({
            "candidates": [{
                "content": {
                    "parts": [{ "text": format!("```json\n{}\n```", mood_payload) }]
                }
            }]
        });

        let secret_key = "AIzaSySUPERSECRETKEY9999";
        let mock = Arc::new(MockTransport::new(200, api_response.to_string()));
        let provider = GeminiProvider::with_transport(
            GeminiConfig::new(secret_key.to_string(), Some("gemini-2.5-flash".to_string()), Some(768)),
            mock.clone(),
        );

        let mood_req = AiMoodRequest {
            photo_id: "photo_mood_1".to_string(),
            preview_path: p1,
            metadata: make_req("photo_mood_1", PathBuf::new(), 220.0).metadata,
            mood_prompt: Some("editorial skin tones".to_string()),
        };

        let result = provider.propose_moods(&mood_req).unwrap();
        assert_eq!(result.photo_id, "photo_mood_1");
        assert_eq!(result.provider_id, "gemini");
        assert_eq!(result.model_id, "gemini-2.5-flash");
        assert_eq!(result.moods.len(), 4);
        assert_eq!(result.moods[0].id, "golden-skin");
        // Out-of-range 9.5 EV must be clamped by EditRecipe::sanitized() to 5.0
        assert_eq!(result.moods[0].recipe.exposure, 5.0);
        assert_eq!(result.moods[0].recipe.preset_name.as_deref(), Some("Golden Skin"));
        assert_eq!(result.moods[3].recipe.saturation, -100.0);

        let urls = mock.captured_urls.lock().unwrap();
        assert!(!urls[0].contains(secret_key));
        let sent_body = &mock.captured_bodies.lock().unwrap()[0];
        assert!(sent_body.contains("editorial skin tones"));
    }

    #[test]
    fn propose_moods_pads_sparse_responses_and_rejects_bad_json_or_empty_moods_without_leaking_key() {
        let dir = tempdir().unwrap();
        let p1 = dir.path().join("p.jpg");
        std::fs::write(&p1, build_synthetic_jpeg(64, 64, sharp_checkerboard_pixel(4), None))
            .unwrap();

        let secret_key = "AIzaSyLEAKCHECKKEY1234";
        let req = AiMoodRequest {
            photo_id: "p1".to_string(),
            preview_path: p1,
            metadata: make_req("p1", PathBuf::new(), 100.0).metadata,
            mood_prompt: None,
        };

        // 1 mood returned -> padded cleanly to 3 moods
        let sparse_resp = json!({
            "candidates": [{
                "content": { "parts": [{ "text": r#"{"moods":[{"id":"one","name":"Solo Mood","description":"Single card","recipe":{"exposure":0.4}}]}"# }] }
            }]
        });
        let provider_sparse = GeminiProvider::with_transport(
            GeminiConfig::new(secret_key.to_string(), None, None),
            Arc::new(MockTransport::new(200, sparse_resp.to_string())),
        );
        let padded = provider_sparse.propose_moods(&req).unwrap();
        assert!((3..=4).contains(&padded.moods.len()));

        // Empty moods -> error
        let empty_resp = json!({
            "candidates": [{
                "content": { "parts": [{ "text": r#"{"moods":[]}"# }] }
            }]
        });
        let provider_empty = GeminiProvider::with_transport(
            GeminiConfig::new(secret_key.to_string(), None, None),
            Arc::new(MockTransport::new(200, empty_resp.to_string())),
        );
        let err_empty = provider_empty.propose_moods(&req).unwrap_err();
        assert!(!err_empty.to_string().contains(secret_key));

        // Bad JSON -> error
        let bad_resp = json!({
            "candidates": [{
                "content": { "parts": [{ "text": "not valid json {{" }] }
            }]
        });
        let provider_bad = GeminiProvider::with_transport(
            GeminiConfig::new(secret_key.to_string(), None, None),
            Arc::new(MockTransport::new(200, bad_resp.to_string())),
        );
        let err_bad = provider_bad.propose_moods(&req).unwrap_err();
        assert!(!err_bad.to_string().contains(secret_key));

        // Error body containing key gets redacted
        let leaky_error_body = format!(r#"{{"error":{{"message":"Bad request for key {secret_key}"}}}}"#);
        let provider_err = GeminiProvider::with_transport(
            GeminiConfig::new(secret_key.to_string(), None, None),
            Arc::new(MockTransport::new(400, leaky_error_body)),
        );
        let err_400 = provider_err.propose_moods(&req).unwrap_err();
        assert!(!err_400.to_string().contains(secret_key));
        assert!(err_400.to_string().contains("[REDACTED]"));
    }

    #[test]
    fn mask_api_key_hides_middle_characters() {
        assert_eq!(mask_api_key(""), None);
        assert_eq!(mask_api_key("short"), Some("••••••••".to_string()));
        assert_eq!(
            mask_api_key("AIzaSyABCDEF12345678"),
            Some("AIza••••5678".to_string())
        );
    }

    #[test]
    fn extracts_usage_metadata_including_thoughts_and_estimates_cost() {
        let body = json!({
            "usageMetadata": {
                "promptTokenCount": 2500,
                "candidatesTokenCount": 400,
                "thoughtsTokenCount": 100,
                "totalTokenCount": 3000
            }
        })
        .to_string();
        let usage = extract_gemini_usage(&body);
        assert_eq!(usage.input_tokens, 2500);
        assert_eq!(usage.output_tokens, 500);
        assert_eq!(usage.total_tokens, 3000);

        let cost = crate::models::estimate_ai_cost_usd("gemini", "gemini-3.5-flash-lite", usage);
        // 2500 * 0.30/1M + 500 * 2.50/1M = 0.00075 + 0.00125 = 0.00200
        assert!((cost - 0.002).abs() < 1e-9);

        let missing = extract_gemini_usage(r#"{"candidates":[]}"#);
        assert_eq!(missing, AiTokenUsage::default());
        assert_eq!(
            crate::models::estimate_ai_cost_usd("ollama", "llama3.2-vision", usage),
            0.0
        );
    }

    #[cfg(windows)]
    #[test]
    fn winhttp_transport_round_trips_local_http_post() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::thread;

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind localhost");
        let addr = listener.local_addr().unwrap();

        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req_text = String::from_utf8_lossy(&buf[..n]).to_string();
            let resp_body = r#"{"ok":true}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                resp_body.len(),
                resp_body
            );
            stream.write_all(resp.as_bytes()).unwrap();
            req_text
        });

        let transport = WinHttpTransport;
        let url = format!("http://127.0.0.1:{}/v1beta/test", addr.port());
        let resp = transport
            .post_json(
                &url,
                &[
                    ("Content-Type", "application/json"),
                    ("x-goog-api-key", "local-test-key"),
                ],
                r#"{"hello":"triage"}"#,
                5_000,
            )
            .expect("winhttp local request");

        let received_req = handle.join().unwrap();
        assert_eq!(resp.status, 200);
        assert_eq!(resp.body, r#"{"ok":true}"#);
        assert!(received_req.contains("POST /v1beta/test HTTP/1.1"));
        assert!(received_req.to_ascii_lowercase().contains("x-goog-api-key: local-test-key"));
    }
}
