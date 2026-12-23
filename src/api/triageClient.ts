import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  createDefaultEditRecipe,
  sanitizeEditRecipe,
  type AiCullingProgressEvent,
  type AiEvaluationResult,
  type AiMoodProposal,
  type AiMoodResponse,
  type AiSettingsView,
  type AiUsageSummary,
  type ApplyAiSuggestionsReport,
  type ApplyAiSuggestionsRequest,
  type BatchExportJpegReport,
  type BatchExportJpegRequest,
  type BurstGroup,
  type CatalogSnapshot,
  type EditRecipe,
  type ExportLutReport,
  type ExportLutRequest,
  type ExportTiffReport,
  type ExportTiffRequest,
  type ExportXmpReport,
  type ExportXmpRequest,
  type FilterQuery,
  type ImportFolderReport,
  type ImportFolderRequest,
  type ImportProgressEvent,
  type PhotoItem,
  type ProposeMoodsRequest,
  type RunAiCullingReport,
  type RunAiCullingRequest,
  type SaveEditRecipeInput,
  type SyncLookReport,
  type SyncLookRequest,
  type UpdateAiSettingsInput,
  type UpdateCullingInput,
} from "../types/triage";

export interface TriageTransport {
  importFolder(request: ImportFolderRequest): Promise<ImportFolderReport>;
  getCatalog(filter?: FilterQuery): Promise<CatalogSnapshot>;
  updateCulling(input: UpdateCullingInput): Promise<PhotoItem>;
  exportXmp(request: ExportXmpRequest): Promise<ExportXmpReport>;
  pickFolderDialog(): Promise<string | null>;
  getAiSettings(): Promise<AiSettingsView>;
  saveAiSettings(input: UpdateAiSettingsInput): Promise<AiSettingsView>;
  runAiCulling(request: RunAiCullingRequest): Promise<RunAiCullingReport>;
  cancelAiCulling(): Promise<boolean>;
  getAiUsage(): Promise<AiUsageSummary>;
  resetAiUsage(): Promise<AiUsageSummary>;
  applyAiSuggestions(
    request: ApplyAiSuggestionsRequest,
  ): Promise<ApplyAiSuggestionsReport>;
  saveEditRecipe(input: SaveEditRecipeInput): Promise<PhotoItem>;
  resetEditRecipe(photoId: string): Promise<PhotoItem>;
  proposeMoods(request: ProposeMoodsRequest): Promise<AiMoodResponse>;
  syncLook(request: SyncLookRequest): Promise<SyncLookReport>;
  exportCubeLut(request: ExportLutRequest): Promise<ExportLutReport>;
  exportTiff16(request: ExportTiffRequest): Promise<ExportTiffReport>;
  batchExportJpeg(
    request: BatchExportJpegRequest,
  ): Promise<BatchExportJpegReport>;
  resolveImageUrl(path: string | null): string | null;
  onImportProgress?(
    handler: (event: ImportProgressEvent) => void,
  ): Promise<() => void>;
  onAiCullingProgress?(
    handler: (event: AiCullingProgressEvent) => void,
  ): Promise<() => void>;
}

export function isTauriRuntime(): boolean {
  return (
    typeof window !== "undefined" &&
    ("__TAURI_INTERNALS__" in window || "__TAURI__" in window)
  );
}

export class TauriTransport implements TriageTransport {
  async importFolder(
    request: ImportFolderRequest,
  ): Promise<ImportFolderReport> {
    return invoke<ImportFolderReport>("import_folder", { request });
  }

  async getCatalog(filter?: FilterQuery): Promise<CatalogSnapshot> {
    return invoke<CatalogSnapshot>("get_catalog", {
      filter: filter ?? null,
    });
  }

  async updateCulling(input: UpdateCullingInput): Promise<PhotoItem> {
    return invoke<PhotoItem>("update_culling", { input });
  }

  async exportXmp(request: ExportXmpRequest): Promise<ExportXmpReport> {
    return invoke<ExportXmpReport>("export_xmp", { request });
  }

  async pickFolderDialog(): Promise<string | null> {
    return invoke<string | null>("pick_folder_dialog");
  }

  async onImportProgress(
    handler: (event: ImportProgressEvent) => void,
  ): Promise<() => void> {
    return listen<ImportProgressEvent>("triage://import-progress", (evt) => {
      handler(evt.payload);
    });
  }

  async onAiCullingProgress(
    handler: (event: AiCullingProgressEvent) => void,
  ): Promise<() => void> {
    return listen<AiCullingProgressEvent>(
      "triage://ai-culling-progress",
      (evt) => {
        handler(evt.payload);
      },
    );
  }

  async getAiSettings(): Promise<AiSettingsView> {
    return invoke<AiSettingsView>("get_ai_settings");
  }

  async saveAiSettings(input: UpdateAiSettingsInput): Promise<AiSettingsView> {
    return invoke<AiSettingsView>("save_ai_settings", { input });
  }

  async runAiCulling(
    request: RunAiCullingRequest,
  ): Promise<RunAiCullingReport> {
    return invoke<RunAiCullingReport>("run_ai_culling", { request });
  }

  async cancelAiCulling(): Promise<boolean> {
    return invoke<boolean>("cancel_ai_culling");
  }

  async getAiUsage(): Promise<AiUsageSummary> {
    return invoke<AiUsageSummary>("get_ai_usage");
  }

  async resetAiUsage(): Promise<AiUsageSummary> {
    return invoke<AiUsageSummary>("reset_ai_usage");
  }

  async applyAiSuggestions(
    request: ApplyAiSuggestionsRequest,
  ): Promise<ApplyAiSuggestionsReport> {
    return invoke<ApplyAiSuggestionsReport>("apply_ai_suggestions", {
      request,
    });
  }

  async saveEditRecipe(input: SaveEditRecipeInput): Promise<PhotoItem> {
    return invoke<PhotoItem>("save_edit_recipe", { input });
  }

  async resetEditRecipe(photoId: string): Promise<PhotoItem> {
    return invoke<PhotoItem>("reset_edit_recipe", { photoId });
  }

  async proposeMoods(request: ProposeMoodsRequest): Promise<AiMoodResponse> {
    return invoke<AiMoodResponse>("propose_moods", { request });
  }

  async syncLook(request: SyncLookRequest): Promise<SyncLookReport> {
    return invoke<SyncLookReport>("sync_look", { request });
  }

  async exportCubeLut(request: ExportLutRequest): Promise<ExportLutReport> {
    return invoke<ExportLutReport>("export_cube_lut", { request });
  }

  async exportTiff16(request: ExportTiffRequest): Promise<ExportTiffReport> {
    return invoke<ExportTiffReport>("export_tiff16", { request });
  }

  async batchExportJpeg(
    request: BatchExportJpegRequest,
  ): Promise<BatchExportJpegReport> {
    return invoke<BatchExportJpegReport>("batch_export_jpeg", { request });
  }

  resolveImageUrl(path: string | null): string | null {
    if (!path) {
      return null;
    }
    if (
      path.startsWith("data:") ||
      path.startsWith("blob:") ||
      path.startsWith("http://") ||
      path.startsWith("https://") ||
      path.startsWith("asset:")
    ) {
      return path;
    }
    return convertFileSrc(path);
  }
}

export interface InMemoryTransportOptions {
  photos?: PhotoItem[];
  burstGroups?: BurstGroup[];
  pickedFolderPath?: string | null;
  aiSettings?: Partial<AiSettingsView>;
  aiUsage?: Partial<AiUsageSummary>;
  onCancelAiCulling?: () => boolean;
  onImportFolder?: (
    request: ImportFolderRequest,
    currentPhotos: PhotoItem[],
    currentBurstGroups: BurstGroup[],
  ) => {
    photos: PhotoItem[];
    burstGroups: BurstGroup[];
    report: ImportFolderReport;
  };
  onRunAiCulling?: (
    request: RunAiCullingRequest,
    currentPhotos: PhotoItem[],
  ) =>
    | {
        evaluations: AiEvaluationResult[];
        report: RunAiCullingReport;
      }
    | Promise<{
        evaluations: AiEvaluationResult[];
        report: RunAiCullingReport;
      }>;
  onProposeMoods?: (
    request: ProposeMoodsRequest,
    photo: PhotoItem,
  ) => AiMoodResponse;
}

function cloneEditRecipe(recipe: EditRecipe): EditRecipe {
  return sanitizeEditRecipe({
    ...recipe,
    toneCurve: {
      rgb: recipe.toneCurve.rgb.map((pt) => ({ ...pt })),
      red: recipe.toneCurve.red.map((pt) => ({ ...pt })),
      green: recipe.toneCurve.green.map((pt) => ({ ...pt })),
      blue: recipe.toneCurve.blue.map((pt) => ({ ...pt })),
    },
    hsl: {
      red: { ...recipe.hsl.red },
      orange: { ...recipe.hsl.orange },
      yellow: { ...recipe.hsl.yellow },
      green: { ...recipe.hsl.green },
      aqua: { ...recipe.hsl.aqua },
      blue: { ...recipe.hsl.blue },
      purple: { ...recipe.hsl.purple },
      magenta: { ...recipe.hsl.magenta },
    },
    colorGrading: {
      shadows: { ...recipe.colorGrading.shadows },
      midtones: { ...recipe.colorGrading.midtones },
      highlights: { ...recipe.colorGrading.highlights },
      blending: recipe.colorGrading.blending,
      balance: recipe.colorGrading.balance,
    },
    vignette: { ...recipe.vignette },
    grain: { ...recipe.grain },
    crop: { ...recipe.crop },
  });
}

function cloneMoodProposal(m: AiMoodProposal): AiMoodProposal {
  return {
    ...m,
    recipe: cloneEditRecipe(m.recipe),
  };
}

function clonePhotoItem(item: PhotoItem): PhotoItem {
  return {
    asset: { ...item.asset },
    analysis: item.analysis ? { ...item.analysis } : null,
    aiEvaluation: item.aiEvaluation
      ? { ...item.aiEvaluation, tags: [...item.aiEvaluation.tags] }
      : null,
    editRecipe: item.editRecipe ? cloneEditRecipe(item.editRecipe) : null,
    moodProposals: item.moodProposals
      ? item.moodProposals.map(cloneMoodProposal)
      : null,
  };
}

function cloneBurstGroup(group: BurstGroup): BurstGroup {
  return {
    ...group,
    photoIds: [...group.photoIds],
  };
}

export function filterAndSortCatalog(
  photos: PhotoItem[],
  filter?: FilterQuery,
): PhotoItem[] {
  let result = photos.map(clonePhotoItem);

  if (filter) {
    if (filter.pickFlags && filter.pickFlags.length > 0) {
      const allowed = new Set(filter.pickFlags);
      result = result.filter((item) => allowed.has(item.asset.pickFlag));
    }

    if (typeof filter.minRating === "number" && filter.minRating > 0) {
      const minRating = filter.minRating;
      result = result.filter((item) => item.asset.rating >= minRating);
    }

    if (filter.colorLabels && filter.colorLabels.length > 0) {
      const allowedColors = new Set(filter.colorLabels);
      result = result.filter((item) =>
        allowedColors.has(item.asset.colorLabel),
      );
    }

    if (filter.pairStatuses && filter.pairStatuses.length > 0) {
      const allowedPairs = new Set(filter.pairStatuses);
      result = result.filter((item) =>
        allowedPairs.has(item.asset.pairStatus),
      );
    }

    if (filter.searchText && filter.searchText.trim().length > 0) {
      const query = filter.searchText.trim().toLowerCase();
      result = result.filter((item) => {
        const ai = item.aiEvaluation;
        const haystack = [
          item.asset.fileName,
          item.asset.primaryPath,
          item.asset.cameraMake ?? "",
          item.asset.cameraModel ?? "",
          ai ? ai.tags.join(" ") : "",
          ai?.rationale ?? "",
          ai?.framingNotes ?? "",
          ai?.smileQuality ?? "",
          ai?.headAngle ?? "",
        ]
          .join(" ")
          .toLowerCase();
        return haystack.includes(query);
      });
    }

    if (filter.onlyBurstRepresentatives) {
      result = result.filter(
        (item) =>
          !item.analysis?.burstGroupId || item.analysis.isBurstRepresentative,
      );
    }

    if (filter.excludeEyesClosed) {
      result = result.filter(
        (item) => !item.aiEvaluation || !item.aiEvaluation.eyesClosed,
      );
    }

    if (filter.smileQualities && filter.smileQualities.length > 0) {
      const allowedSmiles = new Set(filter.smileQualities);
      result = result.filter(
        (item) =>
          item.aiEvaluation != null &&
          allowedSmiles.has(item.aiEvaluation.smileQuality),
      );
    }

    if (filter.headAngles && filter.headAngles.length > 0) {
      const allowedAngles = new Set(filter.headAngles);
      result = result.filter(
        (item) =>
          item.aiEvaluation != null &&
          allowedAngles.has(item.aiEvaluation.headAngle),
      );
    }

    if (filter.gazeDirections && filter.gazeDirections.length > 0) {
      const allowedGaze = new Set(filter.gazeDirections);
      result = result.filter(
        (item) =>
          item.aiEvaluation != null &&
          allowedGaze.has(item.aiEvaluation.gazeDirection),
      );
    }

    if (filter.onlyAiEvaluated) {
      result = result.filter((item) => item.aiEvaluation != null);
    }

    if (filter.onlyAiBestInBurst) {
      result = result.filter(
        (item) =>
          !item.analysis?.burstGroupId ||
          item.aiEvaluation?.burstAiRank === 1 ||
          (item.aiEvaluation?.burstAiRank == null &&
            item.analysis.isBurstRepresentative),
      );
    }

    if (
      typeof filter.minAestheticScore === "number" &&
      filter.minAestheticScore > 0
    ) {
      const minScore = filter.minAestheticScore;
      result = result.filter(
        (item) => (item.aiEvaluation?.aestheticScore ?? -1) >= minScore,
      );
    }
  }

  const sortBy = filter?.sortBy ?? "captureTime";
  const sortDir = filter?.sortDir ?? "asc";
  const dirMultiplier = sortDir === "desc" ? -1 : 1;

  result.sort((a, b) => {
    let cmp = 0;
    if (sortBy === "captureTime") {
      const ta = a.asset.captureTimeMs;
      const tb = b.asset.captureTimeMs;
      if (ta === null && tb === null) {
        cmp = 0;
      } else if (ta === null) {
        return 1;
      } else if (tb === null) {
        return -1;
      } else {
        cmp = ta - tb;
      }
    } else if (sortBy === "fileName") {
      cmp = a.asset.fileName.localeCompare(b.asset.fileName);
    } else if (sortBy === "sharpness") {
      const sa = a.analysis?.sharpnessScore ?? null;
      const sb = b.analysis?.sharpnessScore ?? null;
      if (sa === null && sb === null) {
        cmp = 0;
      } else if (sa === null) {
        return 1;
      } else if (sb === null) {
        return -1;
      } else {
        cmp = sa - sb;
      }
    } else if (sortBy === "rating") {
      cmp = a.asset.rating - b.asset.rating;
    } else if (sortBy === "aestheticScore") {
      const sa = a.aiEvaluation?.aestheticScore ?? null;
      const sb = b.aiEvaluation?.aestheticScore ?? null;
      if (sa === null && sb === null) {
        cmp = 0;
      } else if (sa === null) {
        return 1;
      } else if (sb === null) {
        return -1;
      } else {
        cmp = sa - sb;
      }
    }

    if (cmp !== 0) {
      return cmp * dirMultiplier;
    }
    return a.asset.id.localeCompare(b.asset.id);
  });

  return result;
}

function buildDefaultMoodProposals(moodPrompt?: string): AiMoodProposal[] {
  const promptSuffix = moodPrompt?.trim()
    ? ` (tuned for "${moodPrompt.trim()}")`
    : "";

  return [
    {
      id: "editorial-film",
      name: "Editorial Film",
      description: `Warm highlight roll-off, rich skin tones, and subtle lifted blacks${promptSuffix}.`,
      recipe: sanitizeEditRecipe({
        ...createDefaultEditRecipe(),
        presetName: "Editorial Film",
        exposure: 0.15,
        contrast: 14,
        highlights: -22,
        shadows: 18,
        whites: 8,
        blacks: -8,
        temp: 12,
        tint: 4,
        vibrance: 14,
        saturation: -6,
        toneCurve: {
          rgb: [
            { x: 0, y: 0.03 },
            { x: 0.25, y: 0.22 },
            { x: 0.75, y: 0.78 },
            { x: 1, y: 0.97 },
          ],
          red: [{ x: 0, y: 0 }, { x: 1, y: 1 }],
          green: [{ x: 0, y: 0 }, { x: 1, y: 1 }],
          blue: [{ x: 0, y: 0.02 }, { x: 1, y: 0.96 }],
        },
        colorGrading: {
          shadows: { hue: 215, saturation: 18, luminance: -4 },
          midtones: { hue: 36, saturation: 12, luminance: 2 },
          highlights: { hue: 42, saturation: 20, luminance: 0 },
          blending: 60,
          balance: 10,
        },
        vignette: { amount: -14, midpoint: 55, feather: 65 },
        grain: { amount: 18, size: 28, roughness: 50 },
      }),
    },
    {
      id: "clean-commercial",
      name: "Clean Commercial",
      description: `Neutral daylight white balance with crisp micro-contrast and true-to-life color${promptSuffix}.`,
      recipe: sanitizeEditRecipe({
        ...createDefaultEditRecipe(),
        presetName: "Clean Commercial",
        exposure: 0.2,
        contrast: 18,
        highlights: -15,
        shadows: 24,
        whites: 16,
        blacks: -10,
        temp: 2,
        tint: 0,
        vibrance: 18,
        saturation: 4,
      }),
    },
    {
      id: "golden-nostalgia",
      name: "Golden Nostalgia",
      description: `Sun-drenched amber highlights with soft teal shadows and gentle organic grain${promptSuffix}.`,
      recipe: sanitizeEditRecipe({
        ...createDefaultEditRecipe(),
        presetName: "Golden Nostalgia",
        exposure: 0.1,
        contrast: 10,
        highlights: -28,
        shadows: 22,
        temp: 26,
        tint: 8,
        vibrance: 10,
        saturation: -4,
        colorGrading: {
          shadows: { hue: 195, saturation: 22, luminance: -6 },
          midtones: { hue: 38, saturation: 18, luminance: 4 },
          highlights: { hue: 46, saturation: 30, luminance: 2 },
          blending: 55,
          balance: 15,
        },
        vignette: { amount: -20, midpoint: 50, feather: 70 },
        grain: { amount: 22, size: 32, roughness: 55 },
      }),
    },
    {
      id: "monochrome-silver",
      name: "Monochrome Silver",
      description: `Sculpted tonal contrast and classic silver-halide grain curve${promptSuffix}.`,
      recipe: sanitizeEditRecipe({
        ...createDefaultEditRecipe(),
        presetName: "Monochrome Silver",
        exposure: 0.15,
        contrast: 32,
        highlights: -18,
        shadows: 14,
        whites: 20,
        blacks: -20,
        saturation: -100,
        toneCurve: {
          rgb: [
            { x: 0, y: 0.02 },
            { x: 0.28, y: 0.2 },
            { x: 0.72, y: 0.8 },
            { x: 1, y: 0.98 },
          ],
          red: [{ x: 0, y: 0 }, { x: 1, y: 1 }],
          green: [{ x: 0, y: 0 }, { x: 1, y: 1 }],
          blue: [{ x: 0, y: 0 }, { x: 1, y: 1 }],
        },
        vignette: { amount: -24, midpoint: 48, feather: 60 },
        grain: { amount: 26, size: 30, roughness: 60 },
      }),
    },
  ];
}

export class InMemoryTriageTransport implements TriageTransport {
  private photos: PhotoItem[];
  private burstGroups: BurstGroup[];
  private pickedFolderPath: string | null;
  private aiSettings: AiSettingsView;
  private aiUsage: AiUsageSummary;
  private aiProgressListeners = new Set<
    (event: AiCullingProgressEvent) => void
  >();
  private onCancelAiCulling?: () => boolean;
  private geminiModel: string;
  private ollamaEndpoint: string;
  private ollamaModel: string;
  private onImportFolder?: InMemoryTransportOptions["onImportFolder"];
  private onRunAiCulling?: InMemoryTransportOptions["onRunAiCulling"];
  private onProposeMoods?: InMemoryTransportOptions["onProposeMoods"];

  constructor(options: InMemoryTransportOptions = {}) {
    this.photos = (options.photos ?? []).map(clonePhotoItem);
    this.burstGroups = (options.burstGroups ?? []).map(cloneBurstGroup);
    this.pickedFolderPath = options.pickedFolderPath ?? null;
    this.geminiModel =
      options.aiSettings?.provider === "ollama"
        ? "gemini-3.5-flash-lite"
        : (options.aiSettings?.model ?? "gemini-3.5-flash-lite");
    this.ollamaEndpoint =
      options.aiSettings?.ollamaEndpoint ?? "http://127.0.0.1:11434";
    this.ollamaModel =
      options.aiSettings?.ollamaModel ??
      (options.aiSettings?.provider === "ollama" && options.aiSettings?.model
        ? options.aiSettings.model
        : "llama3.2-vision");

    this.aiSettings = {
      provider: "gemini",
      model: this.geminiModel,
      apiKeyConfigured: false,
      apiKeyPreview: null,
      apiKeySource: "none",
      maxImageEdge: 896,
      autoApplySuggestions: false,
      ollamaEndpoint: this.ollamaEndpoint,
      ollamaModel: this.ollamaModel,
      ...options.aiSettings,
    };
    this.aiUsage = {
      totalRequests: 0,
      totalPhotosEvaluated: 0,
      totalMoodProposals: 0,
      inputTokens: 0,
      outputTokens: 0,
      totalTokens: 0,
      estimatedCostUsd: 0,
      lastUpdatedAtMs: null,
      ...options.aiUsage,
    };
    this.onCancelAiCulling = options.onCancelAiCulling;
    this.onImportFolder = options.onImportFolder;
    this.onRunAiCulling = options.onRunAiCulling;
    this.onProposeMoods = options.onProposeMoods;
  }

  async importFolder(
    request: ImportFolderRequest,
  ): Promise<ImportFolderReport> {
    if (this.onImportFolder) {
      const outcome = this.onImportFolder(
        request,
        this.photos.map(clonePhotoItem),
        this.burstGroups.map(cloneBurstGroup),
      );
      this.photos = outcome.photos.map(clonePhotoItem);
      this.burstGroups = outcome.burstGroups.map(cloneBurstGroup);
      return outcome.report;
    }

    const pairedCount = this.photos.filter(
      (p) => p.asset.pairStatus === "paired",
    ).length;
    const standaloneRawCount = this.photos.filter(
      (p) => p.asset.pairStatus === "rawOnly",
    ).length;
    const standaloneRasterCount = this.photos.filter(
      (p) => p.asset.pairStatus === "rasterOnly",
    ).length;
    const missingCodecCount = this.photos.filter(
      (p) => p.asset.previewStatus === "missingCodec",
    ).length;

    return {
      folderPath: request.folderPath,
      totalDiscoveredFiles: this.photos.length,
      importedPhotos: this.photos.length,
      pairedCount,
      standaloneRawCount,
      standaloneRasterCount,
      burstGroupCount: this.burstGroups.length,
      missingCodecCount,
      warnings: [],
    };
  }

  async getCatalog(filter?: FilterQuery): Promise<CatalogSnapshot> {
    const filteredPhotos = filterAndSortCatalog(this.photos, filter);
    return {
      photos: filteredPhotos,
      burstGroups: this.burstGroups.map(cloneBurstGroup),
    };
  }

  async updateCulling(input: UpdateCullingInput): Promise<PhotoItem> {
    const idx = this.photos.findIndex((p) => p.asset.id === input.photoId);
    if (idx === -1) {
      throw new Error(`Photo not found: ${input.photoId}`);
    }

    const existing = this.photos[idx];
    const nextRating =
      typeof input.rating === "number"
        ? Math.max(0, Math.min(5, Math.round(input.rating)))
        : existing.asset.rating;

    const updated: PhotoItem = {
      ...clonePhotoItem(existing),
      asset: {
        ...existing.asset,
        pickFlag: input.pickFlag ?? existing.asset.pickFlag,
        rating: nextRating,
        colorLabel: input.colorLabel ?? existing.asset.colorLabel,
      },
    };

    this.photos[idx] = updated;
    return clonePhotoItem(updated);
  }

  async exportXmp(request: ExportXmpRequest): Promise<ExportXmpReport> {
    const idSet =
      request.photoIds && request.photoIds.length > 0
        ? new Set(request.photoIds)
        : null;
    const onlyRatedOrFlagged = request.onlyRatedOrFlagged ?? false;
    const now = Date.now();

    let exportedCount = 0;
    let skippedCount = 0;
    const writtenPaths: string[] = [];

    this.photos = this.photos.map((item) => {
      if (idSet && !idSet.has(item.asset.id)) {
        return item;
      }

      const qualifies =
        !onlyRatedOrFlagged ||
        item.asset.rating > 0 ||
        item.asset.pickFlag !== "unflagged" ||
        item.asset.colorLabel !== "none" ||
        item.editRecipe != null;

      if (!qualifies) {
        skippedCount += 1;
        return item;
      }

      exportedCount += 1;
      const sidecar = item.asset.primaryPath.replace(/\.[^/.\\]+$/, ".xmp");
      writtenPaths.push(sidecar);
      return {
        ...item,
        asset: {
          ...item.asset,
          xmpSyncedAtMs: now,
        },
      };
    });

    return {
      exportedCount,
      skippedCount,
      writtenPaths,
      errors: [],
      sidecarCount: exportedCount,
      embeddedCount: 0,
    };
  }

  async pickFolderDialog(): Promise<string | null> {
    return this.pickedFolderPath;
  }

  async getAiSettings(): Promise<AiSettingsView> {
    return { ...this.aiSettings };
  }

  async saveAiSettings(input: UpdateAiSettingsInput): Promise<AiSettingsView> {
    if (input.provider !== undefined) {
      this.aiSettings.provider = input.provider;
    }
    if (input.ollamaEndpoint !== undefined) {
      this.ollamaEndpoint =
        input.ollamaEndpoint.trim() || "http://127.0.0.1:11434";
      this.aiSettings.ollamaEndpoint = this.ollamaEndpoint;
    }
    if (input.ollamaModel !== undefined) {
      this.ollamaModel = input.ollamaModel.trim() || "llama3.2-vision";
      this.aiSettings.ollamaModel = this.ollamaModel;
    }

    if (input.model !== undefined) {
      const trimmed = input.model.trim();
      if (this.aiSettings.provider === "ollama") {
        if (trimmed) {
          this.ollamaModel = trimmed;
          this.aiSettings.ollamaModel = trimmed;
        }
      } else if (trimmed) {
        this.geminiModel = trimmed;
      }
    }

    this.aiSettings.model =
      this.aiSettings.provider === "ollama"
        ? this.ollamaModel
        : this.geminiModel;

    if (input.apiKey !== undefined) {
      const trimmed = input.apiKey.trim();
      if (trimmed.length === 0) {
        this.aiSettings.apiKeyConfigured = false;
        this.aiSettings.apiKeyPreview = null;
        this.aiSettings.apiKeySource = "none";
      } else {
        this.aiSettings.apiKeyConfigured = true;
        this.aiSettings.apiKeyPreview =
          trimmed.length <= 8
            ? "••••••••"
            : `${trimmed.slice(0, 4)}••••${trimmed.slice(-4)}`;
        this.aiSettings.apiKeySource = "settings";
      }
    }
    if (typeof input.maxImageEdge === "number") {
      this.aiSettings.maxImageEdge = Math.max(
        384,
        Math.min(1536, input.maxImageEdge),
      );
    }
    if (typeof input.autoApplySuggestions === "boolean") {
      this.aiSettings.autoApplySuggestions = input.autoApplySuggestions;
    }
    return { ...this.aiSettings };
  }

  private isProviderReady(): boolean {
    if (this.aiSettings.provider === "ollama") {
      return (
        Boolean(this.aiSettings.ollamaEndpoint?.trim()) &&
        Boolean((this.aiSettings.ollamaModel ?? this.aiSettings.model)?.trim())
      );
    }
    return this.aiSettings.apiKeyConfigured;
  }

  emitAiCullingProgress(event: AiCullingProgressEvent): void {
    for (const listener of this.aiProgressListeners) {
      listener(event);
    }
  }

  async onAiCullingProgress(
    handler: (event: AiCullingProgressEvent) => void,
  ): Promise<() => void> {
    this.aiProgressListeners.add(handler);
    return () => {
      this.aiProgressListeners.delete(handler);
    };
  }

  async cancelAiCulling(): Promise<boolean> {
    if (this.onCancelAiCulling) {
      return this.onCancelAiCulling();
    }
    return false;
  }

  async getAiUsage(): Promise<AiUsageSummary> {
    return { ...this.aiUsage };
  }

  async resetAiUsage(): Promise<AiUsageSummary> {
    this.aiUsage = {
      totalRequests: 0,
      totalPhotosEvaluated: 0,
      totalMoodProposals: 0,
      inputTokens: 0,
      outputTokens: 0,
      totalTokens: 0,
      estimatedCostUsd: 0,
      lastUpdatedAtMs: null,
    };
    return { ...this.aiUsage };
  }

  async runAiCulling(
    request: RunAiCullingRequest,
  ): Promise<RunAiCullingReport> {
    if (!this.isProviderReady() && !this.onRunAiCulling) {
      throw new Error(
        this.aiSettings.provider === "ollama"
          ? "Ollama endpoint/model is not configured. Open AI Settings."
          : "Gemini API key is not configured. Open AI Settings to enter your API key.",
      );
    }

    if (this.onRunAiCulling) {
      const outcome = await this.onRunAiCulling(
        request,
        this.photos.map(clonePhotoItem),
      );
      const byId = new Map(outcome.evaluations.map((e) => [e.photoId, e]));
      this.photos = this.photos.map((item) => {
        const evalRes = byId.get(item.asset.id);
        return evalRes ? { ...item, aiEvaluation: evalRes } : item;
      });
      const r = outcome.report;
      const inTok = r.inputTokens ?? 0;
      const outTok = r.outputTokens ?? 0;
      const totTok = r.totalTokens ?? inTok + outTok;
      this.aiUsage = {
        totalRequests: this.aiUsage.totalRequests + (r.apiCalls ?? 1),
        totalPhotosEvaluated:
          this.aiUsage.totalPhotosEvaluated + r.evaluatedCount,
        totalMoodProposals: this.aiUsage.totalMoodProposals,
        inputTokens: this.aiUsage.inputTokens + inTok,
        outputTokens: this.aiUsage.outputTokens + outTok,
        totalTokens: this.aiUsage.totalTokens + totTok,
        estimatedCostUsd:
          this.aiUsage.estimatedCostUsd + (r.estimatedCostUsd ?? 0),
        lastUpdatedAtMs: Date.now(),
      };
      return outcome.report;
    }

    const idSet =
      request.photoIds && request.photoIds.length > 0
        ? new Set(request.photoIds)
        : null;
    const now = Date.now();
    let evaluatedCount = 0;
    let skippedCount = 0;

    this.photos = this.photos.map((item) => {
      if (
        request.burstGroupId &&
        item.analysis?.burstGroupId !== request.burstGroupId
      ) {
        return item;
      }
      if (idSet && !idSet.has(item.asset.id)) {
        return item;
      }
      if (request.skipAlreadyEvaluated && item.aiEvaluation) {
        skippedCount += 1;
        return item;
      }
      if (item.asset.previewStatus !== "ready") {
        skippedCount += 1;
        return item;
      }
      evaluatedCount += 1;
      const sharpness = item.analysis?.sharpnessScore ?? 300;
      const score = Math.min(
        9.8,
        Math.max(4.5, Math.round((sharpness / 100) * 10) / 10),
      );
      const isBest =
        item.analysis?.burstRank === 1 || !item.analysis?.burstGroupId;
      return {
        ...item,
        aiEvaluation: {
          photoId: item.asset.id,
          providerId: this.aiSettings.provider,
          modelId: this.aiSettings.model,
          aestheticScore: score,
          focusSubjectOk: sharpness >= 250,
          suggestedPick: isBest ? "pick" : "unflagged",
          suggestedRating: isBest ? 4 : 2,
          hasFaces: true,
          faceCount: 1,
          eyesClosed: false,
          smileQuality: isBest ? "natural" : "serious",
          gazeDirection: "camera",
          headAngle: isBest ? "threeQuarter" : "front",
          framingNotes: "Balanced framing",
          rationale: request.intentPrompt
            ? `Matched intent: ${request.intentPrompt}`
            : "Clear subject focus and pleasing light",
          tags: isBest ? ["natural smile", "sharp focus"] : ["standard frame"],
          burstAiRank: item.analysis?.burstRank ?? null,
          evaluatedAtMs: now,
        },
      };
    });

    return {
      providerId: this.aiSettings.provider,
      modelId: this.aiSettings.model,
      evaluatedCount,
      skippedCount,
      burstsEvaluated: this.burstGroups.length,
      autoAppliedCount: 0,
      errors: [],
    };
  }

  async applyAiSuggestions(
    request: ApplyAiSuggestionsRequest,
  ): Promise<ApplyAiSuggestionsReport> {
    const idSet =
      request.photoIds && request.photoIds.length > 0
        ? new Set(request.photoIds)
        : null;
    const overwrite = request.overwriteExisting ?? false;
    const rejectBlinks = request.rejectBlinks ?? true;
    let updatedCount = 0;
    let skippedCount = 0;

    this.photos = this.photos.map((item) => {
      if (idSet && !idSet.has(item.asset.id)) {
        return item;
      }
      if (!item.aiEvaluation) {
        skippedCount += 1;
        return item;
      }
      const touched =
        item.asset.pickFlag !== "unflagged" || item.asset.rating > 0;
      if (touched && !overwrite) {
        skippedCount += 1;
        return item;
      }
      updatedCount += 1;
      const pickFlag =
        rejectBlinks && item.aiEvaluation.eyesClosed
          ? "reject"
          : item.aiEvaluation.suggestedPick;
      return {
        ...item,
        asset: {
          ...item.asset,
          pickFlag,
          rating: item.aiEvaluation.suggestedRating,
        },
      };
    });

    return { updatedCount, skippedCount };
  }

  async saveEditRecipe(input: SaveEditRecipeInput): Promise<PhotoItem> {
    const idx = this.photos.findIndex((p) => p.asset.id === input.photoId);
    if (idx === -1) {
      throw new Error(`Photo not found: ${input.photoId}`);
    }
    const sanitized = sanitizeEditRecipe(input.recipe);
    const updated: PhotoItem = {
      ...clonePhotoItem(this.photos[idx]),
      editRecipe: sanitized,
    };
    this.photos[idx] = updated;
    return clonePhotoItem(updated);
  }

  async resetEditRecipe(photoId: string): Promise<PhotoItem> {
    const idx = this.photos.findIndex((p) => p.asset.id === photoId);
    if (idx === -1) {
      throw new Error(`Photo not found: ${photoId}`);
    }
    const updated: PhotoItem = {
      ...clonePhotoItem(this.photos[idx]),
      editRecipe: null,
    };
    this.photos[idx] = updated;
    return clonePhotoItem(updated);
  }

  async proposeMoods(request: ProposeMoodsRequest): Promise<AiMoodResponse> {
    const idx = this.photos.findIndex((p) => p.asset.id === request.photoId);
    if (idx === -1) {
      throw new Error(`Photo not found: ${request.photoId}`);
    }
    const photo = this.photos[idx];
    if (
      !request.forceRefresh &&
      !request.moodPrompt &&
      photo.moodProposals &&
      photo.moodProposals.length > 0
    ) {
      return {
        photoId: photo.asset.id,
        providerId: this.aiSettings.provider,
        modelId: this.aiSettings.model,
        moods: photo.moodProposals.map(cloneMoodProposal),
        generatedAtMs: Date.now(),
      };
    }

    if (!this.isProviderReady() && !this.onProposeMoods) {
      throw new Error(
        this.aiSettings.provider === "ollama"
          ? "Ollama endpoint/model is not configured. Open AI Settings."
          : "Gemini API key is not configured. Open AI Settings to enter your API key.",
      );
    }

    const response: AiMoodResponse = this.onProposeMoods
      ? this.onProposeMoods(request, clonePhotoItem(photo))
      : {
          photoId: photo.asset.id,
          providerId: this.aiSettings.provider,
          modelId: this.aiSettings.model,
          moods: buildDefaultMoodProposals(request.moodPrompt),
          generatedAtMs: Date.now(),
        };

    this.photos[idx] = {
      ...clonePhotoItem(photo),
      moodProposals: response.moods.map(cloneMoodProposal),
    };
    return {
      ...response,
      moods: response.moods.map(cloneMoodProposal),
    };
  }

  async syncLook(request: SyncLookRequest): Promise<SyncLookReport> {
    const source = this.photos.find((p) => p.asset.id === request.sourcePhotoId);
    if (!source) {
      throw new Error(`Source photo not found: ${request.sourcePhotoId}`);
    }
    const sourceRecipe = sanitizeEditRecipe(
      source.editRecipe ?? createDefaultEditRecipe(),
    );
    const idSet =
      request.targetPhotoIds !== undefined
        ? new Set(request.targetPhotoIds)
        : null;

    const targetPhotoIds: string[] = [];
    let skippedCount = 0;

    this.photos = this.photos.map((item) => {
      if (item.asset.id === request.sourcePhotoId) {
        return item;
      }
      if (request.burstGroupId) {
        if (item.analysis?.burstGroupId !== request.burstGroupId) {
          return item;
        }
      } else if (idSet !== null) {
        if (!idSet.has(item.asset.id)) {
          return item;
        }
      }

      if (item.asset.previewStatus === "missingCodec") {
        skippedCount += 1;
        return item;
      }

      const existingCrop = item.editRecipe?.crop ?? createDefaultEditRecipe().crop;
      // Deterministic lightweight exposure normalization heuristic in memory
      const sharpnessRatio =
        (source.analysis?.sharpnessScore ?? 400) /
        Math.max(100, item.analysis?.sharpnessScore ?? 400);
      const normalizedEv = request.normalizeExposure
        ? Math.max(
            -5,
            Math.min(
              5,
              Number((sourceRecipe.exposure + Math.log2(sharpnessRatio) * 0.1).toFixed(2)),
            ),
          )
        : sourceRecipe.exposure;

      const synced = cloneEditRecipe({
        ...sourceRecipe,
        exposure: normalizedEv,
        crop: request.includeCrop ? { ...sourceRecipe.crop } : { ...existingCrop },
      });
      targetPhotoIds.push(item.asset.id);
      return {
        ...clonePhotoItem(item),
        editRecipe: synced,
      };
    });

    return {
      updatedCount: targetPhotoIds.length,
      skippedCount,
      targetPhotoIds,
    };
  }

  async exportCubeLut(request: ExportLutRequest): Promise<ExportLutReport> {
    const photo = this.photos.find((p) => p.asset.id === request.photoId);
    if (!photo) {
      throw new Error(`Photo not found: ${request.photoId}`);
    }
    const outputPath =
      request.outputPath ??
      photo.asset.primaryPath.replace(/\.[^/.\\]+$/, "_look.cube");
    const title =
      request.title ??
      photo.editRecipe?.presetName ??
      `${photo.asset.fileName} Look`;
    return {
      outputPath,
      gridSize: 33,
      title,
    };
  }

  async exportTiff16(request: ExportTiffRequest): Promise<ExportTiffReport> {
    const writtenPaths: string[] = [];
    const errors: string[] = [];
    for (const id of request.photoIds) {
      const photo = this.photos.find((p) => p.asset.id === id);
      if (!photo) {
        errors.push(`Photo not found: ${id}`);
        continue;
      }
      const stem = photo.asset.primaryPath
        .replace(/^.*[/\\]/, "")
        .replace(/\.[^/.]+$/, "");
      const outPath = request.outputDir
        ? `${request.outputDir.replace(/[/\\]+$/, "")}\\${stem}_base16.tif`
        : photo.asset.primaryPath.replace(/\.[^/.\\]+$/, "_base16.tif");
      writtenPaths.push(outPath);
    }
    return {
      exportedCount: writtenPaths.length,
      writtenPaths,
      errors,
    };
  }

  async batchExportJpeg(
    request: BatchExportJpegRequest,
  ): Promise<BatchExportJpegReport> {
    const idSet =
      request.photoIds && request.photoIds.length > 0
        ? new Set(request.photoIds)
        : null;
    const writtenPaths: string[] = [];
    let skippedCount = 0;

    for (const photo of this.photos) {
      if (idSet && !idSet.has(photo.asset.id)) {
        continue;
      }
      if (photo.asset.previewStatus === "missingCodec") {
        skippedCount += 1;
        continue;
      }
      const stem = photo.asset.primaryPath
        .replace(/^.*[/\\]/, "")
        .replace(/\.[^/.]+$/, "");
      writtenPaths.push(
        `${request.outputDir.replace(/[/\\]+$/, "")}\\${stem}_edit.jpg`,
      );
    }

    return {
      exportedCount: writtenPaths.length,
      skippedCount,
      writtenPaths,
      errors: [],
    };
  }

  resolveImageUrl(path: string | null): string | null {
    return path;
  }
}

export function createDefaultTransport(): TriageTransport {
  if (isTauriRuntime()) {
    return new TauriTransport();
  }
  return new InMemoryTriageTransport();
}
