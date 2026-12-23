use std::fmt;
use std::path::Path;
use std::str::FromStr;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::edit_recipe::EditRecipe;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum PickFlag {
    #[default]
    Unflagged,
    Pick,
    Reject,
}

impl PickFlag {
    pub fn as_str(self) -> &'static str {
        match self {
            PickFlag::Unflagged => "unflagged",
            PickFlag::Pick => "pick",
            PickFlag::Reject => "reject",
        }
    }
}

impl fmt::Display for PickFlag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for PickFlag {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "unflagged" => Ok(PickFlag::Unflagged),
            "pick" => Ok(PickFlag::Pick),
            "reject" => Ok(PickFlag::Reject),
            other => Err(format!("invalid PickFlag: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum ColorLabel {
    #[default]
    None,
    Red,
    Yellow,
    Green,
    Blue,
    Purple,
}

impl ColorLabel {
    pub fn as_str(self) -> &'static str {
        match self {
            ColorLabel::None => "none",
            ColorLabel::Red => "red",
            ColorLabel::Yellow => "yellow",
            ColorLabel::Green => "green",
            ColorLabel::Blue => "blue",
            ColorLabel::Purple => "purple",
        }
    }

    pub fn as_xmp_label(self) -> Option<&'static str> {
        match self {
            ColorLabel::None => None,
            ColorLabel::Red => Some("Red"),
            ColorLabel::Yellow => Some("Yellow"),
            ColorLabel::Green => Some("Green"),
            ColorLabel::Blue => Some("Blue"),
            ColorLabel::Purple => Some("Purple"),
        }
    }
}

impl fmt::Display for ColorLabel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ColorLabel {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "none" => Ok(ColorLabel::None),
            "red" => Ok(ColorLabel::Red),
            "yellow" => Ok(ColorLabel::Yellow),
            "green" => Ok(ColorLabel::Green),
            "blue" => Ok(ColorLabel::Blue),
            "purple" => Ok(ColorLabel::Purple),
            other => Err(format!("invalid ColorLabel: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CaptureFormat {
    Arw,
    Dng,
    Jpg,
    Heic,
}

impl CaptureFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            CaptureFormat::Arw => "arw",
            CaptureFormat::Dng => "dng",
            CaptureFormat::Jpg => "jpg",
            CaptureFormat::Heic => "heic",
        }
    }

    pub fn is_raw(self) -> bool {
        matches!(self, CaptureFormat::Arw | CaptureFormat::Dng)
    }

    pub fn is_raster(self) -> bool {
        matches!(self, CaptureFormat::Jpg | CaptureFormat::Heic)
    }
}

impl fmt::Display for CaptureFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for CaptureFormat {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "arw" => Ok(CaptureFormat::Arw),
            "dng" => Ok(CaptureFormat::Dng),
            "jpg" | "jpeg" => Ok(CaptureFormat::Jpg),
            "heic" => Ok(CaptureFormat::Heic),
            other => Err(format!("invalid CaptureFormat: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PairStatus {
    Paired,
    RawOnly,
    RasterOnly,
}

impl PairStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            PairStatus::Paired => "paired",
            PairStatus::RawOnly => "rawOnly",
            PairStatus::RasterOnly => "rasterOnly",
        }
    }
}

impl fmt::Display for PairStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for PairStatus {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "paired" => Ok(PairStatus::Paired),
            "rawOnly" => Ok(PairStatus::RawOnly),
            "rasterOnly" => Ok(PairStatus::RasterOnly),
            other => Err(format!("invalid PairStatus: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PreviewStatus {
    Ready,
    FallbackMetadataOnly,
    MissingCodec,
    Error,
}

impl PreviewStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            PreviewStatus::Ready => "ready",
            PreviewStatus::FallbackMetadataOnly => "fallbackMetadataOnly",
            PreviewStatus::MissingCodec => "missingCodec",
            PreviewStatus::Error => "error",
        }
    }
}

impl fmt::Display for PreviewStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for PreviewStatus {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "ready" => Ok(PreviewStatus::Ready),
            "fallbackMetadataOnly" => Ok(PreviewStatus::FallbackMetadataOnly),
            "missingCodec" => Ok(PreviewStatus::MissingCodec),
            "error" => Ok(PreviewStatus::Error),
            other => Err(format!("invalid PreviewStatus: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum SortField {
    #[default]
    CaptureTime,
    FileName,
    Sharpness,
    Rating,
    AestheticScore,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum SmileQuality {
    #[default]
    None,
    Natural,
    Candid,
    Serious,
    Awkward,
}

impl SmileQuality {
    pub fn as_str(self) -> &'static str {
        match self {
            SmileQuality::None => "none",
            SmileQuality::Natural => "natural",
            SmileQuality::Candid => "candid",
            SmileQuality::Serious => "serious",
            SmileQuality::Awkward => "awkward",
        }
    }
}

impl fmt::Display for SmileQuality {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for SmileQuality {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "none" | "n/a" | "no_face" => Ok(SmileQuality::None),
            "natural" | "smile" | "smiling" | "genuine" => Ok(SmileQuality::Natural),
            "candid" | "laughing" | "laugh" => Ok(SmileQuality::Candid),
            "serious" | "neutral" | "calm" => Ok(SmileQuality::Serious),
            "awkward" | "mid_speech" | "midspeech" | "forced" => Ok(SmileQuality::Awkward),
            other => Err(format!("invalid SmileQuality: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum GazeDirection {
    #[default]
    None,
    Camera,
    Away,
    Down,
    Mixed,
}

impl GazeDirection {
    pub fn as_str(self) -> &'static str {
        match self {
            GazeDirection::None => "none",
            GazeDirection::Camera => "camera",
            GazeDirection::Away => "away",
            GazeDirection::Down => "down",
            GazeDirection::Mixed => "mixed",
        }
    }
}

impl fmt::Display for GazeDirection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for GazeDirection {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "none" | "n/a" => Ok(GazeDirection::None),
            "camera" | "direct" | "lens" => Ok(GazeDirection::Camera),
            "away" | "off_camera" | "side" => Ok(GazeDirection::Away),
            "down" | "downward" => Ok(GazeDirection::Down),
            "mixed" => Ok(GazeDirection::Mixed),
            other => Err(format!("invalid GazeDirection: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum HeadAngle {
    #[default]
    None,
    Front,
    ThreeQuarter,
    Profile,
    Back,
}

impl HeadAngle {
    pub fn as_str(self) -> &'static str {
        match self {
            HeadAngle::None => "none",
            HeadAngle::Front => "front",
            HeadAngle::ThreeQuarter => "threeQuarter",
            HeadAngle::Profile => "profile",
            HeadAngle::Back => "back",
        }
    }
}

impl fmt::Display for HeadAngle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for HeadAngle {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "none" | "n/a" => Ok(HeadAngle::None),
            "front" | "frontal" | "straight" => Ok(HeadAngle::Front),
            "threequarter" | "three_quarter" | "3/4" | "angled" => Ok(HeadAngle::ThreeQuarter),
            "profile" | "side" => Ok(HeadAngle::Profile),
            "back" | "rear" => Ok(HeadAngle::Back),
            other => Err(format!("invalid HeadAngle: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum SortDirection {
    #[default]
    Asc,
    Desc,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhotoAsset {
    pub id: String,
    pub stem_key: String,
    pub file_name: String,
    pub primary_path: String,
    pub raw_path: Option<String>,
    pub raster_path: Option<String>,
    pub raw_format: Option<CaptureFormat>,
    pub raster_format: Option<CaptureFormat>,
    pub pair_status: PairStatus,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub capture_time_ms: Option<i64>,
    pub capture_time_iso: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub orientation: u16,
    pub iso: Option<u32>,
    pub shutter_speed: Option<String>,
    pub aperture: Option<f64>,
    pub focal_length_mm: Option<f64>,
    pub thumb_path: Option<String>,
    pub preview_path: Option<String>,
    pub preview_status: PreviewStatus,
    pub preview_note: Option<String>,
    pub pick_flag: PickFlag,
    pub rating: u8,
    pub color_label: ColorLabel,
    pub xmp_synced_at_ms: Option<i64>,
    pub file_size_bytes: u64,
    pub modified_time_ms: i64,
    pub imported_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisResult {
    pub photo_id: String,
    pub phash_hex: Option<String>,
    pub sharpness_score: Option<f64>,
    pub laplacian_variance: Option<f64>,
    pub tenengrad_score: Option<f64>,
    pub highlight_clipping_pct: Option<f64>,
    pub shadow_clipping_pct: Option<f64>,
    pub burst_group_id: Option<String>,
    pub burst_rank: Option<u32>,
    pub is_burst_representative: bool,
    pub analyzed_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BurstGroup {
    pub id: String,
    pub representative_photo_id: String,
    pub photo_ids: Vec<String>,
    pub count: usize,
    pub start_time_ms: Option<i64>,
    pub end_time_ms: Option<i64>,
    pub best_sharpness_photo_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiEvaluationResult {
    pub photo_id: String,
    pub provider_id: String,
    pub model_id: String,
    pub aesthetic_score: f32,
    pub focus_subject_ok: bool,
    pub suggested_pick: PickFlag,
    pub suggested_rating: u8,
    pub has_faces: bool,
    pub face_count: u32,
    pub eyes_closed: bool,
    pub smile_quality: SmileQuality,
    pub gaze_direction: GazeDirection,
    pub head_angle: HeadAngle,
    pub framing_notes: String,
    pub rationale: String,
    pub tags: Vec<String>,
    pub burst_ai_rank: Option<u32>,
    pub evaluated_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhotoItem {
    pub asset: PhotoAsset,
    pub analysis: Option<AnalysisResult>,
    pub ai_evaluation: Option<AiEvaluationResult>,
    #[serde(default)]
    pub edit_recipe: Option<EditRecipe>,
    #[serde(default)]
    pub mood_proposals: Option<Vec<AiMoodProposal>>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FilterQuery {
    pub pick_flags: Option<Vec<PickFlag>>,
    pub min_rating: Option<u8>,
    pub color_labels: Option<Vec<ColorLabel>>,
    pub pair_statuses: Option<Vec<PairStatus>>,
    pub search_text: Option<String>,
    pub only_burst_representatives: Option<bool>,
    pub exclude_eyes_closed: Option<bool>,
    pub smile_qualities: Option<Vec<SmileQuality>>,
    pub head_angles: Option<Vec<HeadAngle>>,
    pub gaze_directions: Option<Vec<GazeDirection>>,
    pub only_ai_evaluated: Option<bool>,
    pub only_ai_best_in_burst: Option<bool>,
    pub min_aesthetic_score: Option<f32>,
    pub sort_by: Option<SortField>,
    pub sort_dir: Option<SortDirection>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AiSettingsView {
    pub provider: String,
    pub model: String,
    pub api_key_configured: bool,
    pub api_key_preview: Option<String>,
    pub api_key_source: String,
    pub max_image_edge: u32,
    pub auto_apply_suggestions: bool,
    #[serde(default)]
    pub ollama_endpoint: String,
    #[serde(default)]
    pub ollama_model: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UpdateAiSettingsInput {
    pub provider: Option<String>,
    pub model: Option<String>,
    /// `Some("")` clears the stored API key; `None` leaves it unchanged.
    pub api_key: Option<String>,
    pub max_image_edge: Option<u32>,
    pub auto_apply_suggestions: Option<bool>,
    #[serde(default)]
    pub ollama_endpoint: Option<String>,
    #[serde(default)]
    pub ollama_model: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RunAiCullingRequest {
    pub photo_ids: Option<Vec<String>>,
    pub burst_group_id: Option<String>,
    pub intent_prompt: Option<String>,
    pub skip_already_evaluated: Option<bool>,
    pub auto_apply_suggestions: Option<bool>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AiTokenUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub total_tokens: u64,
}

impl AiTokenUsage {
    pub fn add_assign(&mut self, other: AiTokenUsage) {
        self.input_tokens = self.input_tokens.saturating_add(other.input_tokens);
        self.output_tokens = self.output_tokens.saturating_add(other.output_tokens);
        self.total_tokens = self.total_tokens.saturating_add(other.total_tokens);
    }
}

/// Estimate API cost in USD for a token usage delta based on standard paid-tier rates.
/// Local providers (e.g. Ollama) return `0.0`.
pub fn estimate_ai_cost_usd(provider_id: &str, model_id: &str, usage: AiTokenUsage) -> f64 {
    if !provider_id.eq_ignore_ascii_case("gemini") {
        return 0.0;
    }
    let m = model_id.to_ascii_lowercase();
    let (input_per_m, output_per_m) = if m.contains("3.5-flash-lite") {
        (0.30, 2.50)
    } else if m.contains("3.1-flash-lite") {
        (0.25, 1.50)
    } else if m.contains("2.5-flash-lite") {
        (0.10, 0.40)
    } else if m.contains("pro") {
        (1.25, 10.00)
    } else {
        (0.30, 2.50)
    };
    (usage.input_tokens as f64 / 1_000_000.0) * input_per_m
        + (usage.output_tokens as f64 / 1_000_000.0) * output_per_m
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AiUsageSummary {
    pub total_requests: u64,
    pub total_photos_evaluated: u64,
    pub total_mood_proposals: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub total_tokens: u64,
    pub estimated_cost_usd: f64,
    pub last_updated_at_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiCullingProgressEvent {
    pub stage: String,
    pub completed: usize,
    pub total: usize,
    pub evaluated_count: usize,
    pub skipped_count: usize,
    pub bursts_evaluated: usize,
    pub error_count: usize,
    pub api_calls: usize,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub total_tokens: u64,
    pub estimated_cost_usd: f64,
    pub current_note: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RunAiCullingReport {
    pub provider_id: String,
    pub model_id: String,
    pub evaluated_count: usize,
    pub skipped_count: usize,
    pub bursts_evaluated: usize,
    pub auto_applied_count: usize,
    pub errors: Vec<String>,
    pub cancelled: bool,
    pub api_calls: usize,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub total_tokens: u64,
    pub estimated_cost_usd: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ApplyAiSuggestionsRequest {
    pub photo_ids: Option<Vec<String>>,
    pub overwrite_existing: bool,
    pub reject_blinks: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyAiSuggestionsReport {
    pub updated_count: usize,
    pub skipped_count: usize,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportFolderRequest {
    pub folder_path: String,
    #[serde(default = "default_true")]
    pub recursive: bool,
    #[serde(default = "default_true")]
    pub run_analysis: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportFolderReport {
    pub folder_path: String,
    pub total_discovered_files: usize,
    pub imported_photos: usize,
    pub paired_count: usize,
    pub standalone_raw_count: usize,
    pub standalone_raster_count: usize,
    pub burst_group_count: usize,
    pub missing_codec_count: usize,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportProgressEvent {
    pub stage: String,
    pub completed: usize,
    pub total: usize,
    pub current_file: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCullingInput {
    pub photo_id: String,
    pub pick_flag: Option<PickFlag>,
    pub rating: Option<u8>,
    pub color_label: Option<ColorLabel>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ExportXmpRequest {
    pub photo_ids: Option<Vec<String>>,
    pub only_rated_or_flagged: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ExportXmpReport {
    pub exported_count: usize,
    pub skipped_count: usize,
    pub written_paths: Vec<String>,
    pub errors: Vec<String>,
    #[serde(default)]
    pub embedded_count: usize,
    #[serde(default)]
    pub sidecar_count: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveEditRecipeInput {
    pub photo_id: String,
    pub recipe: EditRecipe,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ProposeMoodsRequest {
    pub photo_id: String,
    pub mood_prompt: Option<String>,
    pub force_refresh: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AiMoodProposal {
    pub id: String,
    pub name: String,
    pub description: String,
    pub recipe: EditRecipe,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AiMoodResponse {
    pub photo_id: String,
    pub provider_id: String,
    pub model_id: String,
    pub moods: Vec<AiMoodProposal>,
    pub generated_at_ms: i64,
    #[serde(default)]
    pub usage: AiTokenUsage,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SyncLookRequest {
    pub source_photo_id: String,
    pub target_photo_ids: Option<Vec<String>>,
    pub burst_group_id: Option<String>,
    pub normalize_exposure: bool,
    pub include_crop: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SyncLookReport {
    pub updated_count: usize,
    pub skipped_count: usize,
    pub target_photo_ids: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ExportLutRequest {
    pub photo_id: String,
    pub output_path: Option<String>,
    pub title: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ExportLutReport {
    pub output_path: String,
    pub grid_size: u32,
    pub title: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ExportTiffRequest {
    pub photo_ids: Vec<String>,
    pub output_dir: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ExportTiffReport {
    pub exported_count: usize,
    pub written_paths: Vec<String>,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BatchExportJpegRequest {
    pub photo_ids: Option<Vec<String>>,
    pub output_dir: String,
    pub quality: Option<u8>,
    pub max_edge: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BatchExportJpegReport {
    pub exported_count: usize,
    pub skipped_count: usize,
    pub written_paths: Vec<String>,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogSnapshot {
    pub photos: Vec<PhotoItem>,
    pub burst_groups: Vec<BurstGroup>,
}

/// Normalize a path string, stripping Windows verbatim prefixes (`\\?\UNC\` -> `\\`, `\\?\` -> `""`).
pub fn normalize_path_str(path: &Path) -> String {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        s.into_owned()
    }
}

/// Build canonical lowercase `<parent_dir>/<stem>` key using `/` separators.
pub fn build_stem_key(parent_dir: &Path, stem: &str) -> String {
    let parent = normalize_path_str(parent_dir)
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_ascii_lowercase();
    let stem_lower = stem.to_ascii_lowercase();
    if parent.is_empty() {
        stem_lower
    } else {
        format!("{parent}/{stem_lower}")
    }
}

/// Deterministic 32-char lowercase SHA-256 hex prefix of `stem_key`.
pub fn compute_photo_id(stem_key: &str) -> String {
    let digest = Sha256::digest(stem_key.as_bytes());
    hex_lower(&digest)[..32].to_string()
}

/// Deterministic 32-char lowercase SHA-256 hex prefix from sorted member photo IDs.
pub fn compute_burst_id(member_photo_ids: &[String]) -> String {
    let mut sorted = member_photo_ids.to_vec();
    sorted.sort();
    let joined = sorted.join(",");
    let digest = Sha256::digest(joined.as_bytes());
    hex_lower(&digest)[..32].to_string()
}

pub fn now_epoch_ms() -> i64 {
    Utc::now().timestamp_millis()
}

fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_path_strips_windows_verbatim_prefixes() {
        assert_eq!(
            normalize_path_str(Path::new(r"\\?\E:\Photos\DSC0001.ARW")),
            r"E:\Photos\DSC0001.ARW"
        );
        assert_eq!(
            normalize_path_str(Path::new(r"\\?\UNC\server\share\img.jpg")),
            r"\\server\share\img.jpg"
        );
        assert_eq!(
            normalize_path_str(Path::new(r"E:\Photos\img.jpg")),
            r"E:\Photos\img.jpg"
        );
    }

    #[test]
    fn deterministic_ids_and_defaults() {
        let stem_key = build_stem_key(Path::new(r"\\?\E:\Shoot\Day1"), "DSC0001");
        assert_eq!(stem_key, "e:/shoot/day1/dsc0001");

        let id1 = compute_photo_id(&stem_key);
        let id2 = compute_photo_id(&stem_key);
        assert_eq!(id1, id2);
        assert_eq!(id1.len(), 32);

        let b1 = compute_burst_id(&["b".into(), "a".into()]);
        let b2 = compute_burst_id(&["a".into(), "b".into()]);
        assert_eq!(b1, b2);
        assert_eq!(b1.len(), 32);

        let import_req: ImportFolderRequest =
            serde_json::from_str(r#"{"folderPath":"E:\\Photos"}"#).unwrap();
        assert!(import_req.recursive);
        assert!(import_req.run_analysis);

        let xmp_req: ExportXmpRequest = serde_json::from_str("{}").unwrap();
        assert!(!xmp_req.only_rated_or_flagged);
        assert!(xmp_req.photo_ids.is_none());
    }
}
