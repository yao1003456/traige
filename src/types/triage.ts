export type PickFlag = "unflagged" | "pick" | "reject";

export type ColorLabel =
  | "none"
  | "red"
  | "yellow"
  | "green"
  | "blue"
  | "purple";

export type CaptureFormat = "arw" | "dng" | "jpg" | "heic";

export type PairStatus = "paired" | "rawOnly" | "rasterOnly";

export type PreviewStatus =
  | "ready"
  | "fallbackMetadataOnly"
  | "missingCodec"
  | "error";

export type SortField =
  | "captureTime"
  | "fileName"
  | "sharpness"
  | "rating"
  | "aestheticScore";

export type SortDirection = "asc" | "desc";

export type SmileQuality =
  | "none"
  | "natural"
  | "candid"
  | "serious"
  | "awkward";

export type GazeDirection = "none" | "camera" | "away" | "down" | "mixed";

export type HeadAngle = "none" | "front" | "threeQuarter" | "profile" | "back";

// === Phase 3 & 4: Canonical EditRecipe & Non-Destructive Develop Types ===

export interface CurvePoint {
  x: number;
  y: number;
}

export interface ToneCurve {
  rgb: CurvePoint[];
  red: CurvePoint[];
  green: CurvePoint[];
  blue: CurvePoint[];
}

export type ToneCurveChannel = keyof ToneCurve;

export interface HslBand {
  hue: number;
  saturation: number;
  luminance: number;
}

export interface HslAdjustments {
  red: HslBand;
  orange: HslBand;
  yellow: HslBand;
  green: HslBand;
  aqua: HslBand;
  blue: HslBand;
  purple: HslBand;
  magenta: HslBand;
}

export type HslBandKey = keyof HslAdjustments;

export const HSL_BAND_KEYS: HslBandKey[] = [
  "red",
  "orange",
  "yellow",
  "green",
  "aqua",
  "blue",
  "purple",
  "magenta",
];

export interface ColorWheel {
  hue: number;
  saturation: number;
  luminance: number;
}

export interface ColorGrading3Way {
  shadows: ColorWheel;
  midtones: ColorWheel;
  highlights: ColorWheel;
  blending: number;
  balance: number;
}

export interface VignetteSettings {
  amount: number;
  midpoint: number;
  feather: number;
}

export interface GrainSettings {
  amount: number;
  size: number;
  roughness: number;
}

export interface CropSettings {
  top: number;
  left: number;
  bottom: number;
  right: number;
  angle: number;
  aspectRatio: string | null;
}

export interface EditRecipe {
  version: number;
  presetName: string | null;
  exposure: number;
  contrast: number;
  highlights: number;
  shadows: number;
  whites: number;
  blacks: number;
  temp: number;
  tint: number;
  vibrance: number;
  saturation: number;
  toneCurve: ToneCurve;
  hsl: HslAdjustments;
  colorGrading: ColorGrading3Way;
  vignette: VignetteSettings;
  grain: GrainSettings;
  crop: CropSettings;
}

function clampFinite(value: number | undefined, min: number, max: number, fallback: number): number {
  if (typeof value !== "number" || !Number.isFinite(value)) {
    return fallback;
  }
  return Math.max(min, Math.min(max, value));
}

function createDefaultCurvePoints(): CurvePoint[] {
  return [
    { x: 0, y: 0 },
    { x: 1, y: 1 },
  ];
}

function createDefaultHslBand(): HslBand {
  return { hue: 0, saturation: 0, luminance: 0 };
}

function createDefaultColorWheel(): ColorWheel {
  return { hue: 0, saturation: 0, luminance: 0 };
}

export function createDefaultEditRecipe(): EditRecipe {
  return {
    version: 1,
    presetName: null,
    exposure: 0,
    contrast: 0,
    highlights: 0,
    shadows: 0,
    whites: 0,
    blacks: 0,
    temp: 0,
    tint: 0,
    vibrance: 0,
    saturation: 0,
    toneCurve: {
      rgb: createDefaultCurvePoints(),
      red: createDefaultCurvePoints(),
      green: createDefaultCurvePoints(),
      blue: createDefaultCurvePoints(),
    },
    hsl: {
      red: createDefaultHslBand(),
      orange: createDefaultHslBand(),
      yellow: createDefaultHslBand(),
      green: createDefaultHslBand(),
      aqua: createDefaultHslBand(),
      blue: createDefaultHslBand(),
      purple: createDefaultHslBand(),
      magenta: createDefaultHslBand(),
    },
    colorGrading: {
      shadows: createDefaultColorWheel(),
      midtones: createDefaultColorWheel(),
      highlights: createDefaultColorWheel(),
      blending: 50,
      balance: 0,
    },
    vignette: {
      amount: 0,
      midpoint: 50,
      feather: 50,
    },
    grain: {
      amount: 0,
      size: 25,
      roughness: 50,
    },
    crop: {
      top: 0,
      left: 0,
      bottom: 1,
      right: 1,
      angle: 0,
      aspectRatio: null,
    },
  };
}

function sanitizeCurveChannel(points?: CurvePoint[]): CurvePoint[] {
  if (!Array.isArray(points) || points.length === 0) {
    return createDefaultCurvePoints();
  }
  const cleaned = points
    .filter(
      (pt) =>
        pt != null &&
        typeof pt.x === "number" &&
        typeof pt.y === "number" &&
        Number.isFinite(pt.x) &&
        Number.isFinite(pt.y),
    )
    .map((pt) => ({
      x: Math.max(0, Math.min(1, pt.x)),
      y: Math.max(0, Math.min(1, pt.y)),
    }))
    .sort((a, b) => a.x - b.x);

  const deduped: CurvePoint[] = [];
  for (const pt of cleaned) {
    const prev = deduped[deduped.length - 1];
    if (prev && Math.abs(prev.x - pt.x) < 1e-4) {
      deduped[deduped.length - 1] = pt;
    } else {
      deduped.push(pt);
    }
  }

  if (deduped.length < 2) {
    return createDefaultCurvePoints();
  }
  return deduped;
}

function sanitizeHslBand(band?: Partial<HslBand>): HslBand {
  return {
    hue: clampFinite(band?.hue, -100, 100, 0),
    saturation: clampFinite(band?.saturation, -100, 100, 0),
    luminance: clampFinite(band?.luminance, -100, 100, 0),
  };
}

function sanitizeColorWheel(wheel?: Partial<ColorWheel>): ColorWheel {
  const rawHue =
    typeof wheel?.hue === "number" && Number.isFinite(wheel.hue)
      ? ((wheel.hue % 360) + 360) % 360
      : 0;
  return {
    hue: rawHue,
    saturation: clampFinite(wheel?.saturation, 0, 100, 0),
    luminance: clampFinite(wheel?.luminance, -100, 100, 0),
  };
}

export function sanitizeEditRecipe(
  input?: Partial<EditRecipe> | null,
): EditRecipe {
  const def = createDefaultEditRecipe();
  if (!input) {
    return def;
  }

  let left = clampFinite(input.crop?.left, 0, 0.95, 0);
  let right = clampFinite(input.crop?.right, 0.05, 1, 1);
  if (right - left < 0.05) {
    if (left <= 0.95) {
      right = Math.min(1, left + 0.05);
    } else {
      left = 0.95;
      right = 1;
    }
  }

  let top = clampFinite(input.crop?.top, 0, 0.95, 0);
  let bottom = clampFinite(input.crop?.bottom, 0.05, 1, 1);
  if (bottom - top < 0.05) {
    if (top <= 0.95) {
      bottom = Math.min(1, top + 0.05);
    } else {
      top = 0.95;
      bottom = 1;
    }
  }

  return {
    version:
      typeof input.version === "number" && Number.isFinite(input.version)
        ? Math.max(1, Math.round(input.version))
        : 1,
    presetName:
      typeof input.presetName === "string" && input.presetName.trim().length > 0
        ? input.presetName.trim()
        : null,
    exposure: clampFinite(input.exposure, -5, 5, 0),
    contrast: clampFinite(input.contrast, -100, 100, 0),
    highlights: clampFinite(input.highlights, -100, 100, 0),
    shadows: clampFinite(input.shadows, -100, 100, 0),
    whites: clampFinite(input.whites, -100, 100, 0),
    blacks: clampFinite(input.blacks, -100, 100, 0),
    temp: clampFinite(input.temp, -100, 100, 0),
    tint: clampFinite(input.tint, -100, 100, 0),
    vibrance: clampFinite(input.vibrance, -100, 100, 0),
    saturation: clampFinite(input.saturation, -100, 100, 0),
    toneCurve: {
      rgb: sanitizeCurveChannel(input.toneCurve?.rgb),
      red: sanitizeCurveChannel(input.toneCurve?.red),
      green: sanitizeCurveChannel(input.toneCurve?.green),
      blue: sanitizeCurveChannel(input.toneCurve?.blue),
    },
    hsl: {
      red: sanitizeHslBand(input.hsl?.red),
      orange: sanitizeHslBand(input.hsl?.orange),
      yellow: sanitizeHslBand(input.hsl?.yellow),
      green: sanitizeHslBand(input.hsl?.green),
      aqua: sanitizeHslBand(input.hsl?.aqua),
      blue: sanitizeHslBand(input.hsl?.blue),
      purple: sanitizeHslBand(input.hsl?.purple),
      magenta: sanitizeHslBand(input.hsl?.magenta),
    },
    colorGrading: {
      shadows: sanitizeColorWheel(input.colorGrading?.shadows),
      midtones: sanitizeColorWheel(input.colorGrading?.midtones),
      highlights: sanitizeColorWheel(input.colorGrading?.highlights),
      blending: clampFinite(input.colorGrading?.blending, 0, 100, 50),
      balance: clampFinite(input.colorGrading?.balance, -100, 100, 0),
    },
    vignette: {
      amount: clampFinite(input.vignette?.amount, -100, 100, 0),
      midpoint: clampFinite(input.vignette?.midpoint, 0, 100, 50),
      feather: clampFinite(input.vignette?.feather, 0, 100, 50),
    },
    grain: {
      amount: clampFinite(input.grain?.amount, 0, 100, 0),
      size: clampFinite(input.grain?.size, 0, 100, 25),
      roughness: clampFinite(input.grain?.roughness, 0, 100, 50),
    },
    crop: {
      top,
      left,
      bottom,
      right,
      angle: clampFinite(input.crop?.angle, -45, 45, 0),
      aspectRatio: input.crop?.aspectRatio ?? null,
    },
  };
}

function isDefaultCurve(pts: CurvePoint[]): boolean {
  return (
    pts.length === 2 &&
    Math.abs(pts[0].x) < 1e-4 &&
    Math.abs(pts[0].y) < 1e-4 &&
    Math.abs(pts[1].x - 1) < 1e-4 &&
    Math.abs(pts[1].y - 1) < 1e-4
  );
}

export function isIdentityEditRecipe(recipe?: EditRecipe | null): boolean {
  if (!recipe) {
    return true;
  }
  const r = sanitizeEditRecipe(recipe);
  const eps = 1e-4;
  if (
    Math.abs(r.exposure) > eps ||
    Math.abs(r.contrast) > eps ||
    Math.abs(r.highlights) > eps ||
    Math.abs(r.shadows) > eps ||
    Math.abs(r.whites) > eps ||
    Math.abs(r.blacks) > eps ||
    Math.abs(r.temp) > eps ||
    Math.abs(r.tint) > eps ||
    Math.abs(r.vibrance) > eps ||
    Math.abs(r.saturation) > eps
  ) {
    return false;
  }
  if (
    !isDefaultCurve(r.toneCurve.rgb) ||
    !isDefaultCurve(r.toneCurve.red) ||
    !isDefaultCurve(r.toneCurve.green) ||
    !isDefaultCurve(r.toneCurve.blue)
  ) {
    return false;
  }
  for (const key of HSL_BAND_KEYS) {
    const band = r.hsl[key];
    if (
      Math.abs(band.hue) > eps ||
      Math.abs(band.saturation) > eps ||
      Math.abs(band.luminance) > eps
    ) {
      return false;
    }
  }
  for (const wheel of [
    r.colorGrading.shadows,
    r.colorGrading.midtones,
    r.colorGrading.highlights,
  ]) {
    if (
      Math.abs(wheel.saturation) > eps ||
      Math.abs(wheel.luminance) > eps
    ) {
      return false;
    }
  }
  if (
    Math.abs(r.vignette.amount) > eps ||
    Math.abs(r.grain.amount) > eps ||
    Math.abs(r.crop.top) > eps ||
    Math.abs(r.crop.left) > eps ||
    Math.abs(r.crop.bottom - 1) > eps ||
    Math.abs(r.crop.right - 1) > eps ||
    Math.abs(r.crop.angle) > eps
  ) {
    return false;
  }
  return true;
}

export interface AiMoodProposal {
  id: string;
  name: string;
  description: string;
  recipe: EditRecipe;
}

export interface AiMoodResponse {
  photoId: string;
  providerId: string;
  modelId: string;
  moods: AiMoodProposal[];
  generatedAtMs: number;
}

export interface SaveEditRecipeInput {
  photoId: string;
  recipe: EditRecipe;
}

export interface ProposeMoodsRequest {
  photoId: string;
  moodPrompt?: string;
  forceRefresh?: boolean;
}

export interface SyncLookRequest {
  sourcePhotoId: string;
  targetPhotoIds?: string[];
  burstGroupId?: string;
  normalizeExposure: boolean;
  includeCrop: boolean;
}

export interface SyncLookReport {
  updatedCount: number;
  skippedCount: number;
  targetPhotoIds: string[];
}

export interface ExportLutRequest {
  photoId: string;
  outputPath?: string;
  title?: string;
}

export interface ExportLutReport {
  outputPath: string;
  gridSize: number;
  title: string;
}

export interface ExportTiffRequest {
  photoIds: string[];
  outputDir?: string;
}

export interface ExportTiffReport {
  exportedCount: number;
  writtenPaths: string[];
  errors: string[];
}

export interface BatchExportJpegRequest {
  photoIds?: string[];
  outputDir: string;
  quality?: number;
  maxEdge?: number;
}

export interface BatchExportJpegReport {
  exportedCount: number;
  skippedCount: number;
  writtenPaths: string[];
  errors: string[];
}

// === Phase 1 & 2 Types ===

export interface PhotoAsset {
  id: string;
  stemKey: string;
  fileName: string;
  primaryPath: string;
  rawPath: string | null;
  rasterPath: string | null;
  rawFormat: "arw" | "dng" | null;
  rasterFormat: "jpg" | "heic" | null;
  pairStatus: PairStatus;
  cameraMake: string | null;
  cameraModel: string | null;
  captureTimeMs: number | null;
  captureTimeIso: string | null;
  width: number | null;
  height: number | null;
  orientation: number;
  iso: number | null;
  shutterSpeed: string | null;
  aperture: number | null;
  focalLengthMm: number | null;
  thumbPath: string | null;
  previewPath: string | null;
  previewStatus: PreviewStatus;
  previewNote: string | null;
  pickFlag: PickFlag;
  rating: number;
  colorLabel: ColorLabel;
  xmpSyncedAtMs: number | null;
  fileSizeBytes: number;
  modifiedTimeMs: number;
  importedAtMs: number;
}

export interface AnalysisResult {
  photoId: string;
  phashHex: string | null;
  sharpnessScore: number | null;
  laplacianVariance: number | null;
  tenengradScore: number | null;
  highlightClippingPct: number | null;
  shadowClippingPct: number | null;
  burstGroupId: string | null;
  burstRank: number | null;
  isBurstRepresentative: boolean;
  analyzedAtMs: number;
}

export interface BurstGroup {
  id: string;
  representativePhotoId: string;
  photoIds: string[];
  count: number;
  startTimeMs: number | null;
  endTimeMs: number | null;
  bestSharpnessPhotoId: string | null;
}

export interface AiEvaluationResult {
  photoId: string;
  providerId: string;
  modelId: string;
  aestheticScore: number;
  focusSubjectOk: boolean;
  suggestedPick: PickFlag;
  suggestedRating: number;
  hasFaces: boolean;
  faceCount: number;
  eyesClosed: boolean;
  smileQuality: SmileQuality;
  gazeDirection: GazeDirection;
  headAngle: HeadAngle;
  framingNotes: string;
  rationale: string;
  tags: string[];
  burstAiRank: number | null;
  evaluatedAtMs: number;
}

export interface PhotoItem {
  asset: PhotoAsset;
  analysis: AnalysisResult | null;
  aiEvaluation?: AiEvaluationResult | null;
  editRecipe?: EditRecipe | null;
  moodProposals?: AiMoodProposal[] | null;
}

export interface FilterQuery {
  pickFlags?: PickFlag[];
  minRating?: number;
  colorLabels?: ColorLabel[];
  pairStatuses?: PairStatus[];
  searchText?: string;
  onlyBurstRepresentatives?: boolean;
  excludeEyesClosed?: boolean;
  smileQualities?: SmileQuality[];
  headAngles?: HeadAngle[];
  gazeDirections?: GazeDirection[];
  onlyAiEvaluated?: boolean;
  onlyAiBestInBurst?: boolean;
  minAestheticScore?: number;
  sortBy?: SortField;
  sortDir?: SortDirection;
}

export interface AiSettingsView {
  provider: string;
  model: string;
  apiKeyConfigured: boolean;
  apiKeyPreview: string | null;
  apiKeySource: string;
  maxImageEdge: number;
  autoApplySuggestions: boolean;
  ollamaEndpoint?: string;
  ollamaModel?: string;
}

export interface UpdateAiSettingsInput {
  provider?: string;
  model?: string;
  apiKey?: string;
  maxImageEdge?: number;
  autoApplySuggestions?: boolean;
  ollamaEndpoint?: string;
  ollamaModel?: string;
}

export interface RunAiCullingRequest {
  photoIds?: string[];
  burstGroupId?: string;
  intentPrompt?: string;
  skipAlreadyEvaluated?: boolean;
  autoApplySuggestions?: boolean;
}

export interface AiTokenUsage {
  inputTokens: number;
  outputTokens: number;
  totalTokens: number;
}

export interface AiUsageSummary {
  totalRequests: number;
  totalPhotosEvaluated: number;
  totalMoodProposals: number;
  inputTokens: number;
  outputTokens: number;
  totalTokens: number;
  estimatedCostUsd: number;
  lastUpdatedAtMs: number | null;
}

export interface AiCullingProgressEvent {
  stage: "running" | "rate_limited" | "cancelling" | "completed" | "cancelled" | string;
  completed: number;
  total: number;
  evaluatedCount: number;
  skippedCount: number;
  burstsEvaluated: number;
  errorCount: number;
  apiCalls: number;
  inputTokens: number;
  outputTokens: number;
  totalTokens: number;
  estimatedCostUsd: number;
  currentNote: string | null;
}

export interface RunAiCullingReport {
  providerId: string;
  modelId: string;
  evaluatedCount: number;
  skippedCount: number;
  burstsEvaluated: number;
  autoAppliedCount: number;
  errors: string[];
  cancelled?: boolean;
  apiCalls?: number;
  inputTokens?: number;
  outputTokens?: number;
  totalTokens?: number;
  estimatedCostUsd?: number;
}

export interface ApplyAiSuggestionsRequest {
  photoIds?: string[];
  overwriteExisting?: boolean;
  rejectBlinks?: boolean;
}

export interface ApplyAiSuggestionsReport {
  updatedCount: number;
  skippedCount: number;
}

export interface ImportFolderRequest {
  folderPath: string;
  recursive?: boolean;
  runAnalysis?: boolean;
}

export interface ImportFolderReport {
  folderPath: string;
  totalDiscoveredFiles: number;
  importedPhotos: number;
  pairedCount: number;
  standaloneRawCount: number;
  standaloneRasterCount: number;
  burstGroupCount: number;
  missingCodecCount: number;
  warnings: string[];
}

export interface ImportProgressEvent {
  stage: string;
  completed: number;
  total: number;
  currentFile: string | null;
}

export interface UpdateCullingInput {
  photoId: string;
  pickFlag?: PickFlag;
  rating?: number;
  colorLabel?: ColorLabel;
}

export interface ExportXmpRequest {
  photoIds?: string[];
  onlyRatedOrFlagged?: boolean;
}

export interface ExportXmpReport {
  exportedCount: number;
  skippedCount: number;
  writtenPaths: string[];
  errors: string[];
  embeddedCount?: number;
  sidecarCount?: number;
}

export interface CatalogSnapshot {
  photos: PhotoItem[];
  burstGroups: BurstGroup[];
}
