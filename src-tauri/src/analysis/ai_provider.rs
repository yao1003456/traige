use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::error::TriageError;
pub use crate::models::{
    AiEvaluationResult, AiMoodProposal, AiMoodResponse, AiTokenUsage, GazeDirection, HeadAngle,
    PickFlag, SmileQuality,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiMetadataSummary {
    pub file_name: Option<String>,
    pub camera_model: Option<String>,
    pub iso: Option<u32>,
    pub shutter_speed: Option<String>,
    pub aperture: Option<f64>,
    pub sharpness_score: Option<f64>,
    pub laplacian_variance: Option<f64>,
    pub tenengrad_score: Option<f64>,
    pub highlight_clipping_pct: Option<f64>,
    pub shadow_clipping_pct: Option<f64>,
    pub burst_group_id: Option<String>,
    pub local_burst_rank: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiEvaluationRequest {
    pub photo_id: String,
    pub preview_path: PathBuf,
    pub metadata: AiMetadataSummary,
    pub prompt_profile: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiBatchEvaluationRequest {
    pub items: Vec<AiEvaluationRequest>,
    pub burst_group_id: Option<String>,
    pub intent_prompt: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiBatchEvaluationResult {
    pub evaluations: Vec<AiEvaluationResult>,
    pub burst_winner_photo_id: Option<String>,
    #[serde(default)]
    pub usage: AiTokenUsage,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiMoodRequest {
    pub photo_id: String,
    pub preview_path: PathBuf,
    pub metadata: AiMetadataSummary,
    pub mood_prompt: Option<String>,
}

pub trait AiProvider: Send + Sync {
    fn provider_id(&self) -> &'static str;
    fn model_id(&self) -> String;
    fn is_configured(&self) -> bool;

    fn evaluate(&self, request: &AiEvaluationRequest) -> Result<AiEvaluationResult, TriageError>;

    /// Evaluate a group of photos (typically a burst stack) together.
    /// Providers that support multi-image comparison (such as `GeminiProvider`) override this
    /// to send all frames side-by-side in a single multimodal request.
    fn evaluate_batch(
        &self,
        request: &AiBatchEvaluationRequest,
    ) -> Result<AiBatchEvaluationResult, TriageError> {
        let mut evaluations = Vec::with_capacity(request.items.len());
        for item in &request.items {
            let mut single = item.clone();
            if single.prompt_profile.is_none() {
                single.prompt_profile = request.intent_prompt.clone();
            }
            evaluations.push(self.evaluate(&single)?);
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
            usage: AiTokenUsage::default(),
        })
    }

    /// Inspect lighting, skin tones, and scene to propose 3–4 tailored mood cards,
    /// each with a valid, sanitized `EditRecipe`.
    fn propose_moods(&self, request: &AiMoodRequest) -> Result<AiMoodResponse, TriageError> {
        Err(TriageError::NotConfigured(format!(
            "AI mood proposals are not supported or configured for provider '{}' (photo {})",
            self.provider_id(),
            request.photo_id
        )))
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct NoopAiProvider;

impl AiProvider for NoopAiProvider {
    fn provider_id(&self) -> &'static str {
        "noop"
    }

    fn model_id(&self) -> String {
        "none".to_string()
    }

    fn is_configured(&self) -> bool {
        false
    }

    fn evaluate(&self, request: &AiEvaluationRequest) -> Result<AiEvaluationResult, TriageError> {
        Err(TriageError::NotConfigured(format!(
            "AI provider '{}' is not configured for photo {}",
            self.provider_id(),
            request.photo_id
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn noop_ai_provider_is_object_safe_and_returns_not_configured() {
        let provider: Arc<dyn AiProvider> = Arc::new(NoopAiProvider);
        assert_eq!(provider.provider_id(), "noop");
        assert_eq!(provider.model_id(), "none");
        assert!(!provider.is_configured());

        let req = AiEvaluationRequest {
            photo_id: "photo_1".to_string(),
            preview_path: PathBuf::from("preview.jpg"),
            metadata: AiMetadataSummary {
                file_name: Some("DSC0001.ARW".to_string()),
                camera_model: Some("ILCE-6700".to_string()),
                iso: Some(400),
                shutter_speed: Some("1/500".to_string()),
                aperture: Some(2.8),
                sharpness_score: Some(120.0),
                laplacian_variance: Some(115.0),
                tenengrad_score: Some(180.0),
                highlight_clipping_pct: Some(0.5),
                shadow_clipping_pct: Some(0.1),
                burst_group_id: None,
                local_burst_rank: None,
            },
            prompt_profile: None,
        };

        let err = provider
            .evaluate(&req)
            .expect_err("NoopAiProvider should return NotConfigured");
        assert!(matches!(err, TriageError::NotConfigured(_)));
    }
}
