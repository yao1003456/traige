use serde_json::{json, Value};

use crate::analysis::ai_provider::{
    AiBatchEvaluationRequest, AiBatchEvaluationResult, AiEvaluationRequest, AiMoodRequest,
    AiProvider,
};
use crate::analysis::gemini::{
    build_culling_system_prompt, build_mood_prompt, encode_preview_jpeg_base64,
    format_frame_metadata_line, parse_mood_proposals_response, parse_structured_culling_response,
    truncate_str, GeminiHttpTransport, WinHttpTransport, DEFAULT_AI_MAX_IMAGE_EDGE,
    MAX_AI_IMAGE_EDGE, MIN_AI_IMAGE_EDGE,
};
use crate::error::TriageError;
use crate::models::{AiEvaluationResult, AiMoodResponse, AiTokenUsage};

pub const DEFAULT_OLLAMA_ENDPOINT: &str = "http://127.0.0.1:11434";
pub const DEFAULT_OLLAMA_MODEL: &str = "llama3.2-vision";

#[derive(Debug, Clone)]
pub struct OllamaConfig {
    pub endpoint: String,
    pub model: String,
    pub max_image_edge: u32,
    pub timeout_ms: u32,
}

impl Default for OllamaConfig {
    fn default() -> Self {
        Self {
            endpoint: DEFAULT_OLLAMA_ENDPOINT.to_string(),
            model: DEFAULT_OLLAMA_MODEL.to_string(),
            max_image_edge: DEFAULT_AI_MAX_IMAGE_EDGE,
            timeout_ms: 120_000,
        }
    }
}

impl OllamaConfig {
    pub fn new(
        endpoint: Option<String>,
        model: Option<String>,
        max_image_edge: Option<u32>,
    ) -> Self {
        let clean_endpoint = endpoint
            .map(|e| e.trim().trim_end_matches('/').to_string())
            .filter(|e| !e.is_empty())
            .unwrap_or_else(|| DEFAULT_OLLAMA_ENDPOINT.to_string());

        let clean_model = model
            .map(|m| m.trim().to_string())
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| DEFAULT_OLLAMA_MODEL.to_string());

        let edge = max_image_edge
            .unwrap_or(DEFAULT_AI_MAX_IMAGE_EDGE)
            .clamp(MIN_AI_IMAGE_EDGE, MAX_AI_IMAGE_EDGE);

        Self {
            endpoint: clean_endpoint,
            model: clean_model,
            max_image_edge: edge,
            timeout_ms: 120_000,
        }
    }

    pub fn chat_url(&self) -> String {
        let base = self.endpoint.trim().trim_end_matches('/');
        format!("{base}/api/chat")
    }
}

pub struct OllamaProvider<T: GeminiHttpTransport = WinHttpTransport> {
    config: OllamaConfig,
    transport: T,
}

impl OllamaProvider<WinHttpTransport> {
    pub fn new(config: OllamaConfig) -> Self {
        Self {
            config,
            transport: WinHttpTransport,
        }
    }
}

impl<T: GeminiHttpTransport + 'static> OllamaProvider<T> {
    pub fn with_transport(config: OllamaConfig, transport: T) -> Self {
        Self { config, transport }
    }

    pub fn config(&self) -> &OllamaConfig {
        &self.config
    }

    fn post_chat_json(
        &self,
        prompt: &str,
        image_b64: String,
        temperature: f32,
    ) -> Result<(String, AiTokenUsage), TriageError> {
        if !self.is_configured() {
            return Err(TriageError::NotConfigured(
                "Ollama endpoint and model must be configured in AI Settings.".to_string(),
            ));
        }

        let payload = json!({
            "model": self.config.model,
            "stream": false,
            "format": "json",
            "options": {
                "temperature": temperature
            },
            "messages": [
                {
                    "role": "user",
                    "content": prompt,
                    "images": [image_b64]
                }
            ]
        });

        let body_str = serde_json::to_string(&payload)?;
        let url = self.config.chat_url();
        let headers = [("Content-Type", "application/json")];

        let response =
            self.transport
                .post_json(&url, &headers, &body_str, self.config.timeout_ms)?;

        if !(200..300).contains(&response.status) {
            let detail = extract_ollama_error(&response.body)
                .unwrap_or_else(|| truncate_str(&response.body, 280));
            return Err(TriageError::AiProvider(format!(
                "Ollama API error (HTTP {}): {}",
                response.status, detail
            )));
        }

        let usage = extract_ollama_usage(&response.body);
        let content = extract_ollama_message_content(&response.body)?;
        Ok((content, usage))
    }

    fn evaluate_with_usage(
        &self,
        request: &AiEvaluationRequest,
    ) -> Result<(AiEvaluationResult, AiTokenUsage), TriageError> {
        let system_prompt =
            build_culling_system_prompt(false, request.prompt_profile.as_deref());
        let frame_desc = format_frame_metadata_line(0, 1, request);
        let prompt = format!("{system_prompt}\n\n{frame_desc}");
        let b64 = encode_preview_jpeg_base64(&request.preview_path, self.config.max_image_edge)?;

        let (raw_text, usage) = self.post_chat_json(&prompt, b64, 0.2)?;
        let batch = parse_structured_culling_response(
            &raw_text,
            std::slice::from_ref(request),
            false,
            self.provider_id(),
            &self.config.model,
        )?;
        let eval = batch.evaluations.into_iter().next().ok_or_else(|| {
            TriageError::AiProvider(format!(
                "Ollama returned no evaluation for photo {}",
                request.photo_id
            ))
        })?;
        Ok((eval, usage))
    }
}

impl<T: GeminiHttpTransport + 'static> AiProvider for OllamaProvider<T> {
    fn provider_id(&self) -> &'static str {
        "ollama"
    }

    fn model_id(&self) -> String {
        self.config.model.clone()
    }

    fn is_configured(&self) -> bool {
        !self.config.endpoint.trim().is_empty() && !self.config.model.trim().is_empty()
    }

    fn evaluate(&self, request: &AiEvaluationRequest) -> Result<AiEvaluationResult, TriageError> {
        let (eval, _usage) = self.evaluate_with_usage(request)?;
        Ok(eval)
    }

    fn evaluate_batch(
        &self,
        request: &AiBatchEvaluationRequest,
    ) -> Result<AiBatchEvaluationResult, TriageError> {
        let mut evaluations = Vec::with_capacity(request.items.len());
        let mut total_usage = AiTokenUsage::default();
        for item in &request.items {
            let mut single = item.clone();
            if single.prompt_profile.is_none() {
                single.prompt_profile = request.intent_prompt.clone();
            }
            let (eval, usage) = self.evaluate_with_usage(&single)?;
            evaluations.push(eval);
            total_usage.add_assign(usage);
        }

        let burst_winner_photo_id = if request.burst_group_id.is_some() && !evaluations.is_empty() {
            let mut indices: Vec<usize> = (0..evaluations.len()).collect();
            indices.sort_by(|&a, &b| {
                evaluations[b]
                    .aesthetic_score
                    .total_cmp(&evaluations[a].aesthetic_score)
                    .then_with(|| evaluations[a].eyes_closed.cmp(&evaluations[b].eyes_closed))
                    .then_with(|| evaluations[a].photo_id.cmp(&evaluations[b].photo_id))
            });
            for (rank_idx, eval_idx) in indices.iter().enumerate() {
                evaluations[*eval_idx].burst_ai_rank = Some((rank_idx + 1) as u32);
            }
            Some(evaluations[indices[0]].photo_id.clone())
        } else {
            None
        };

        Ok(AiBatchEvaluationResult {
            evaluations,
            burst_winner_photo_id,
            usage: total_usage,
        })
    }

    fn propose_moods(&self, request: &AiMoodRequest) -> Result<AiMoodResponse, TriageError> {
        let prompt = build_mood_prompt(request);
        let b64 = encode_preview_jpeg_base64(&request.preview_path, self.config.max_image_edge)?;
        let (raw_text, usage) = self.post_chat_json(&prompt, b64, 0.35)?;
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

fn extract_ollama_usage(response_body: &str) -> AiTokenUsage {
    let Ok(parsed) = serde_json::from_str::<Value>(response_body) else {
        return AiTokenUsage::default();
    };
    let input_tokens = parsed
        .get("prompt_eval_count")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let output_tokens = parsed
        .get("eval_count")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    AiTokenUsage {
        input_tokens,
        output_tokens,
        total_tokens: input_tokens.saturating_add(output_tokens),
    }
}

fn extract_ollama_error(body: &str) -> Option<String> {
    let val: Value = serde_json::from_str(body).ok()?;
    val.get("error").and_then(Value::as_str).map(ToOwned::to_owned)
}

fn extract_ollama_message_content(response_body: &str) -> Result<String, TriageError> {
    let parsed: Value = serde_json::from_str(response_body).map_err(|err| {
        TriageError::AiProvider(format!("Failed parsing Ollama response JSON: {err}"))
    })?;

    if let Some(err_msg) = parsed.get("error").and_then(Value::as_str) {
        return Err(TriageError::AiProvider(format!(
            "Ollama error: {err_msg}"
        )));
    }

    if let Some(content) = parsed
        .get("message")
        .and_then(|m| m.get("content"))
        .and_then(Value::as_str)
    {
        if !content.trim().is_empty() {
            return Ok(content.to_string());
        }
    }

    if let Some(resp) = parsed.get("response").and_then(Value::as_str) {
        if !resp.trim().is_empty() {
            return Ok(resp.to_string());
        }
    }

    Err(TriageError::AiProvider(
        "Ollama returned empty message content.".to_string(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::ai_provider::{AiBatchEvaluationRequest, AiMetadataSummary};
    use crate::analysis::gemini::HttpResponse;
    use crate::models::{GazeDirection, HeadAngle, PickFlag, SmileQuality};
    use crate::test_fixtures::{build_synthetic_jpeg, sharp_checkerboard_pixel};
    use std::collections::VecDeque;
    use std::sync::Mutex;
    use tempfile::tempdir;

    struct QueuedMockTransport {
        responses: Mutex<VecDeque<HttpResponse>>,
        captured_urls: Mutex<Vec<String>>,
        captured_bodies: Mutex<Vec<String>>,
    }

    impl QueuedMockTransport {
        fn new(responses: Vec<HttpResponse>) -> Self {
            Self {
                responses: Mutex::new(VecDeque::from(responses)),
                captured_urls: Mutex::new(Vec::new()),
                captured_bodies: Mutex::new(Vec::new()),
            }
        }
    }

    impl GeminiHttpTransport for QueuedMockTransport {
        fn post_json(
            &self,
            url: &str,
            _headers: &[(&str, &str)],
            body: &str,
            _timeout_ms: u32,
        ) -> Result<HttpResponse, TriageError> {
            self.captured_urls.lock().unwrap().push(url.to_string());
            self.captured_bodies.lock().unwrap().push(body.to_string());
            self.responses
                .lock()
                .unwrap()
                .pop_front()
                .ok_or_else(|| TriageError::Internal("No mock response queued".to_string()))
        }
    }

    fn make_meta(id: &str, sharpness: f64) -> AiMetadataSummary {
        AiMetadataSummary {
            file_name: Some(format!("{id}.JPG")),
            camera_model: Some("SM-S938B".to_string()),
            iso: Some(200),
            shutter_speed: Some("1/250".to_string()),
            aperture: Some(1.7),
            sharpness_score: Some(sharpness),
            laplacian_variance: Some(sharpness),
            tenengrad_score: Some(sharpness * 1.2),
            highlight_clipping_pct: Some(0.1),
            shadow_clipping_pct: Some(0.2),
            burst_group_id: Some("burst-ollama".to_string()),
            local_burst_rank: Some(1),
        }
    }

    #[test]
    fn ollama_config_defaults_and_is_configured_checks() {
        let def = OllamaConfig::default();
        assert_eq!(def.endpoint, DEFAULT_OLLAMA_ENDPOINT);
        assert_eq!(def.model, DEFAULT_OLLAMA_MODEL);
        assert_eq!(def.chat_url(), "http://127.0.0.1:11434/api/chat");

        let provider = OllamaProvider::new(OllamaConfig::new(
            Some("http://127.0.0.1:11434/".to_string()),
            Some("qwen2.5vl:7b".to_string()),
            Some(640),
        ));
        assert_eq!(provider.provider_id(), "ollama");
        assert_eq!(provider.model_id(), "qwen2.5vl:7b");
        assert!(provider.is_configured());
        assert_eq!(provider.config().chat_url(), "http://127.0.0.1:11434/api/chat");

        let unconfigured = OllamaProvider::new(OllamaConfig {
            endpoint: "   ".to_string(),
            model: "llama3.2-vision".to_string(),
            max_image_edge: 896,
            timeout_ms: 5_000,
        });
        assert!(!unconfigured.is_configured());
    }

    #[test]
    fn ollama_mock_evaluate_batch_and_propose_moods_work() {
        let dir = tempdir().unwrap();
        let p1 = dir.path().join("f1.jpg");
        let p2 = dir.path().join("f2.jpg");
        std::fs::write(&p1, build_synthetic_jpeg(96, 96, sharp_checkerboard_pixel(4), None))
            .unwrap();
        std::fs::write(&p2, build_synthetic_jpeg(96, 96, sharp_checkerboard_pixel(6), None))
            .unwrap();

        let eval1 = json!({
            "message": {
                "role": "assistant",
                "content": json!({
                    "burstWinnerPhotoId": null,
                    "evaluations": [{
                        "photoId": "p1",
                        "aestheticScore": 5.2,
                        "focusSubjectOk": true,
                        "suggestedPick": "reject",
                        "suggestedRating": 2,
                        "hasFaces": true,
                        "faceCount": 1,
                        "eyesClosed": true,
                        "smileQuality": "awkward",
                        "gazeDirection": "down",
                        "headAngle": "front",
                        "framingNotes": "Blink",
                        "rationale": "Eyes closed",
                        "tags": ["eyes closed"]
                    }]
                }).to_string()
            }
        });
        let eval2 = json!({
            "message": {
                "role": "assistant",
                "content": json!({
                    "burstWinnerPhotoId": null,
                    "evaluations": [{
                        "photoId": "p2",
                        "aestheticScore": 8.9,
                        "focusSubjectOk": true,
                        "suggestedPick": "pick",
                        "suggestedRating": 5,
                        "hasFaces": true,
                        "faceCount": 1,
                        "eyesClosed": false,
                        "smileQuality": "natural",
                        "gazeDirection": "camera",
                        "headAngle": "threeQuarter",
                        "framingNotes": "Clean portrait",
                        "rationale": "Sharp eyes and smile",
                        "tags": ["natural smile", "sharp eyes"]
                    }]
                }).to_string()
            }
        });
        let moods_resp = json!({
            "message": {
                "role": "assistant",
                "content": json!({
                    "moods": [
                        {
                            "id": "amber-glow",
                            "name": "Amber Glow",
                            "description": "Warm golden highlight roll-off",
                            "recipe": { "exposure": 0.3, "temp": 14.0, "contrast": 12.0 }
                        },
                        {
                            "id": "clean-daylight",
                            "name": "Clean Daylight",
                            "description": "Neutral daylight whites",
                            "recipe": { "exposure": 0.1, "highlights": -20.0 }
                        },
                        {
                            "id": "slate-film",
                            "name": "Slate Film",
                            "description": "Cool shadows with subtle grain",
                            "recipe": { "temp": -8.0, "grain": { "amount": 16.0 } }
                        }
                    ]
                }).to_string()
            }
        });

        let transport = QueuedMockTransport::new(vec![
            HttpResponse { status: 200, body: eval1.to_string() },
            HttpResponse { status: 200, body: eval2.to_string() },
            HttpResponse { status: 200, body: moods_resp.to_string() },
        ]);

        let provider = OllamaProvider::with_transport(
            OllamaConfig::new(None, Some("llama3.2-vision".to_string()), Some(512)),
            transport,
        );

        let batch = provider
            .evaluate_batch(&AiBatchEvaluationRequest {
                items: vec![
                    AiEvaluationRequest {
                        photo_id: "p1".to_string(),
                        preview_path: p1.clone(),
                        metadata: make_meta("p1", 110.0),
                        prompt_profile: None,
                    },
                    AiEvaluationRequest {
                        photo_id: "p2".to_string(),
                        preview_path: p2.clone(),
                        metadata: make_meta("p2", 320.0),
                        prompt_profile: None,
                    },
                ],
                burst_group_id: Some("burst-ollama".to_string()),
                intent_prompt: Some("open eyes".to_string()),
            })
            .unwrap();

        assert_eq!(batch.burst_winner_photo_id.as_deref(), Some("p2"));
        assert_eq!(batch.evaluations.len(), 2);
        assert_eq!(batch.usage.total_tokens, 0);

        // Verify prompt_eval_count / eval_count extraction
        let parsed_usage = extract_ollama_usage(
            r#"{"prompt_eval_count": 900, "eval_count": 210, "message": {"content": "{}"}}"#,
        );
        assert_eq!(parsed_usage.input_tokens, 900);
        assert_eq!(parsed_usage.output_tokens, 210);
        assert_eq!(parsed_usage.total_tokens, 1110);
        assert_eq!(
            crate::models::estimate_ai_cost_usd("ollama", "llama3.2-vision", parsed_usage),
            0.0
        );
        assert_eq!(batch.evaluations[0].provider_id, "ollama");
        assert_eq!(batch.evaluations[0].burst_ai_rank, Some(2));
        assert_eq!(batch.evaluations[1].burst_ai_rank, Some(1));
        assert_eq!(batch.evaluations[1].suggested_pick, PickFlag::Pick);
        assert_eq!(batch.evaluations[1].smile_quality, SmileQuality::Natural);
        assert_eq!(batch.evaluations[1].gaze_direction, GazeDirection::Camera);
        assert_eq!(batch.evaluations[1].head_angle, HeadAngle::ThreeQuarter);

        let mood_res = provider
            .propose_moods(&AiMoodRequest {
                photo_id: "p2".to_string(),
                preview_path: p2,
                metadata: make_meta("p2", 320.0),
                mood_prompt: Some("warm film".to_string()),
            })
            .unwrap();
        assert_eq!(mood_res.provider_id, "ollama");
        assert_eq!(mood_res.model_id, "llama3.2-vision");
        assert_eq!(mood_res.moods.len(), 3);
        assert_eq!(mood_res.moods[0].id, "amber-glow");

        // Verify Ollama API request format
        let urls = provider.transport.captured_urls.lock().unwrap();
        assert_eq!(urls.len(), 3);
        assert!(urls.iter().all(|u| u == "http://127.0.0.1:11434/api/chat"));

        let sent_body: Value =
            serde_json::from_str(&provider.transport.captured_bodies.lock().unwrap()[0]).unwrap();
        assert_eq!(sent_body["model"], "llama3.2-vision");
        assert_eq!(sent_body["stream"], false);
        assert_eq!(sent_body["format"], "json");
        assert!(sent_body["messages"][0]["images"][0]
            .as_str()
            .is_some_and(|s| !s.is_empty()));
    }

    #[cfg(windows)]
    #[test]
    fn ollama_local_http_roundtrip_evaluate_batch_and_propose_moods() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::thread;

        let dir = tempdir().unwrap();
        let p1 = dir.path().join("r1.jpg");
        let p2 = dir.path().join("r2.jpg");
        std::fs::write(&p1, build_synthetic_jpeg(64, 64, sharp_checkerboard_pixel(4), None))
            .unwrap();
        std::fs::write(&p2, build_synthetic_jpeg(64, 64, sharp_checkerboard_pixel(6), None))
            .unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind localhost");
        let addr = listener.local_addr().unwrap();

        let server = thread::spawn(move || {
            let mut captured_paths = Vec::new();
            // Handle 4 sequential requests: evaluate(p1), evaluate_batch(p1,p2) -> 2 calls, propose_moods(p2) -> 1 call
            for req_idx in 0..4 {
                let (mut stream, _) = listener.accept().expect("accept");
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                // Read headers + Content-Length body
                let mut content_len = 0usize;
                let mut header_end = None;
                loop {
                    let n = stream.read(&mut tmp).unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if header_end.is_none() {
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            let end = pos + 4;
                            header_end = Some(end);
                            let headers_str = String::from_utf8_lossy(&buf[..pos]);
                            for line in headers_str.lines() {
                                if let Some((k, v)) = line.split_once(':') {
                                    if k.trim().eq_ignore_ascii_case("content-length") {
                                        content_len = v.trim().parse().unwrap_or(0);
                                    }
                                }
                            }
                        }
                    }
                    if let Some(end) = header_end {
                        if buf.len() >= end + content_len {
                            break;
                        }
                    }
                }
                let req_head = String::from_utf8_lossy(&buf[..header_end.unwrap_or(buf.len())]);
                let first_line = req_head.lines().next().unwrap_or("").to_string();
                captured_paths.push(first_line);

                let resp_json = match req_idx {
                    0 | 1 => json!({
                        "message": {
                            "content": json!({
                                "evaluations": [{
                                    "photoId": "p1",
                                    "aestheticScore": 6.0,
                                    "focusSubjectOk": true,
                                    "suggestedPick": "unflagged",
                                    "suggestedRating": 3,
                                    "hasFaces": false,
                                    "faceCount": 0,
                                    "eyesClosed": false,
                                    "smileQuality": "none",
                                    "gazeDirection": "none",
                                    "headAngle": "none",
                                    "framingNotes": "Frame 1",
                                    "rationale": "Solid baseline",
                                    "tags": ["clean frame"]
                                }]
                            }).to_string()
                        }
                    }),
                    2 => json!({
                        "message": {
                            "content": json!({
                                "evaluations": [{
                                    "photoId": "p2",
                                    "aestheticScore": 8.7,
                                    "focusSubjectOk": true,
                                    "suggestedPick": "pick",
                                    "suggestedRating": 5,
                                    "hasFaces": false,
                                    "faceCount": 0,
                                    "eyesClosed": false,
                                    "smileQuality": "none",
                                    "gazeDirection": "none",
                                    "headAngle": "none",
                                    "framingNotes": "Frame 2",
                                    "rationale": "Sharpest frame",
                                    "tags": ["sharp focus"]
                                }]
                            }).to_string()
                        }
                    }),
                    _ => json!({
                        "message": {
                            "content": json!({
                                "moods": [
                                    { "id": "m1", "name": "Warm", "description": "Warm", "recipe": { "temp": 12.0 } },
                                    { "id": "m2", "name": "Cool", "description": "Cool", "recipe": { "temp": -10.0 } },
                                    { "id": "m3", "name": "Neutral", "description": "Neutral", "recipe": { "contrast": 10.0 } }
                                ]
                            }).to_string()
                        }
                    }),
                };

                let body_str = resp_json.to_string();
                let http_resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body_str.len(),
                    body_str
                );
                stream.write_all(http_resp.as_bytes()).unwrap();
            }
            captured_paths
        });

        let provider = OllamaProvider::new(OllamaConfig::new(
            Some(format!("http://127.0.0.1:{}", addr.port())),
            Some("llama3.2-vision".to_string()),
            Some(512),
        ));

        let single = provider
            .evaluate(&AiEvaluationRequest {
                photo_id: "p1".to_string(),
                preview_path: p1.clone(),
                metadata: make_meta("p1", 100.0),
                prompt_profile: None,
            })
            .unwrap();
        assert_eq!(single.photo_id, "p1");
        assert_eq!(single.provider_id, "ollama");

        let batch = provider
            .evaluate_batch(&AiBatchEvaluationRequest {
                items: vec![
                    AiEvaluationRequest {
                        photo_id: "p1".to_string(),
                        preview_path: p1,
                        metadata: make_meta("p1", 100.0),
                        prompt_profile: None,
                    },
                    AiEvaluationRequest {
                        photo_id: "p2".to_string(),
                        preview_path: p2.clone(),
                        metadata: make_meta("p2", 250.0),
                        prompt_profile: None,
                    },
                ],
                burst_group_id: Some("b-local".to_string()),
                intent_prompt: None,
            })
            .unwrap();
        assert_eq!(batch.burst_winner_photo_id.as_deref(), Some("p2"));

        let moods = provider
            .propose_moods(&AiMoodRequest {
                photo_id: "p2".to_string(),
                preview_path: p2,
                metadata: make_meta("p2", 250.0),
                mood_prompt: None,
            })
            .unwrap();
        assert_eq!(moods.moods.len(), 3);
        assert_eq!(moods.provider_id, "ollama");

        let captured = server.join().unwrap();
        assert_eq!(captured.len(), 4);
        assert!(captured.iter().all(|line| line.starts_with("POST /api/chat HTTP/1.1")));
    }
}
