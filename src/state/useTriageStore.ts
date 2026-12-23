import { useCallback, useEffect, useMemo, useReducer, useRef } from "react";
import type { TriageTransport } from "../api/triageClient";
import {
  createDefaultEditRecipe,
  sanitizeEditRecipe,
  type AiCullingProgressEvent,
  type AiMoodResponse,
  type AiSettingsView,
  type AiUsageSummary,
  type ApplyAiSuggestionsRequest,
  type BatchExportJpegRequest,
  type BurstGroup,
  type ColorLabel,
  type EditRecipe,
  type ExportLutRequest,
  type ExportTiffRequest,
  type ExportXmpReport,
  type ExportXmpRequest,
  type FilterQuery,
  type ImportFolderReport,
  type ImportProgressEvent,
  type PhotoItem,
  type PickFlag,
  type ProposeMoodsRequest,
  type RunAiCullingReport,
  type RunAiCullingRequest,
  type SortField,
  type SyncLookRequest,
  type UpdateAiSettingsInput,
  type UpdateCullingInput,
} from "../types/triage";

export type ViewMode = "grid" | "compare" | "loupe" | "develop";
export type CompareSide = "left" | "right";
export type ZoomMode = "fit" | "100";

export function isAiProviderConfigured(settings: AiSettingsView | null): boolean {
  if (!settings) {
    return false;
  }
  if (settings.provider === "ollama") {
    return (
      Boolean(settings.ollamaEndpoint?.trim()) &&
      Boolean((settings.ollamaModel ?? settings.model)?.trim())
    );
  }
  return Boolean(settings.apiKeyConfigured);
}

export interface PanOffset {
  x: number;
  y: number;
}

export interface TriageState {
  photos: PhotoItem[];
  burstGroups: BurstGroup[];
  filter: FilterQuery;
  expandedBurstIds: string[];
  viewMode: ViewMode;
  activePhotoId: string | null;
  selectedPhotoIds: string[];
  selectionAnchorId: string | null;
  compareLeftId: string | null;
  compareRightId: string | null;
  activeCompareSide: CompareSide;
  zoomMode: ZoomMode;
  zoomScale: number;
  pan: PanOffset;
  busy: boolean;
  statusMessage: string | null;
  error: string | null;
  importProgress: ImportProgressEvent | null;
  lastImportReport: ImportFolderReport | null;
  lastExportReport: ExportXmpReport | null;
  aiSettings: AiSettingsView | null;
  aiSettingsOpen: boolean;
  aiCullingActive: boolean;
  aiCancelling: boolean;
  aiCullingProgress: AiCullingProgressEvent | null;
  aiUsage: AiUsageSummary | null;
  lastAiReport: RunAiCullingReport | null;
  copiedRecipe: EditRecipe | null;
  moodsByPhotoId: Record<string, AiMoodResponse>;
  proposingMoods: boolean;
}

export const DEFAULT_FILTER: FilterQuery = {
  pickFlags: [],
  minRating: 0,
  colorLabels: [],
  pairStatuses: [],
  searchText: "",
  onlyBurstRepresentatives: true,
  excludeEyesClosed: false,
  smileQualities: [],
  headAngles: [],
  gazeDirections: [],
  onlyAiEvaluated: false,
  onlyAiBestInBurst: false,
  minAestheticScore: 0,
  sortBy: "captureTime",
  sortDir: "asc",
};

export function createInitialTriageState(
  initialFilter?: Partial<FilterQuery>,
): TriageState {
  return {
    photos: [],
    burstGroups: [],
    filter: {
      ...DEFAULT_FILTER,
      ...initialFilter,
    },
    expandedBurstIds: [],
    viewMode: "grid",
    activePhotoId: null,
    selectedPhotoIds: [],
    selectionAnchorId: null,
    compareLeftId: null,
    compareRightId: null,
    activeCompareSide: "left",
    zoomMode: "fit",
    zoomScale: 1.0,
    pan: { x: 0, y: 0 },
    busy: false,
    statusMessage: null,
    error: null,
    importProgress: null,
    lastImportReport: null,
    lastExportReport: null,
    aiSettings: null,
    aiSettingsOpen: false,
    aiCullingActive: false,
    aiCancelling: false,
    aiCullingProgress: null,
    aiUsage: null,
    lastAiReport: null,
    copiedRecipe: null,
    moodsByPhotoId: {},
    proposingMoods: false,
  };
}

export type TriageAction =
  | { type: "SET_BUSY"; busy: boolean; statusMessage?: string | null }
  | { type: "SET_ERROR"; error: string | null }
  | { type: "SET_STATUS"; statusMessage: string | null }
  | { type: "SET_IMPORT_PROGRESS"; progress: ImportProgressEvent | null }
  | {
      type: "CATALOG_LOADED";
      photos: PhotoItem[];
      burstGroups: BurstGroup[];
    }
  | { type: "SET_FILTER"; filter: FilterQuery }
  | { type: "TOGGLE_BURST_EXPANDED"; groupId: string }
  | { type: "SET_ACTIVE_PHOTO"; photoId: string | null }
  | {
      type: "SET_SELECTION";
      activePhotoId: string | null;
      selectedPhotoIds: string[];
      selectionAnchorId: string | null;
    }
  | { type: "SET_VIEW_MODE"; viewMode: ViewMode }
  | {
      type: "ENTER_COMPARE";
      leftId: string | null;
      rightId: string | null;
    }
  | { type: "SET_COMPARE_SIDE"; side: CompareSide }
  | { type: "SET_COMPARE_SLOT"; side: CompareSide; photoId: string }
  | { type: "SET_ZOOM_MODE"; zoomMode: ZoomMode }
  | { type: "SET_ZOOM_SCALE"; zoomScale: number }
  | { type: "SET_PAN"; pan: PanOffset }
  | {
      type: "OPTIMISTIC_CULLING";
      input: UpdateCullingInput;
    }
  | { type: "PHOTO_UPDATED"; item: PhotoItem }
  | { type: "IMPORT_COMPLETED"; report: ImportFolderReport }
  | { type: "EXPORT_COMPLETED"; report: ExportXmpReport; exportedIds: string[] }
  | { type: "AI_SETTINGS_LOADED"; settings: AiSettingsView }
  | { type: "SET_AI_SETTINGS_OPEN"; open: boolean }
  | { type: "SET_AI_CULLING_STARTED"; statusMessage: string }
  | { type: "SET_AI_CANCELLING" }
  | {
      type: "SET_AI_CULLING_PROGRESS";
      progress: AiCullingProgressEvent | null;
    }
  | { type: "AI_USAGE_LOADED"; usage: AiUsageSummary }
  | { type: "AI_CULLING_COMPLETED"; report: RunAiCullingReport }
  | { type: "SET_COPIED_RECIPE"; recipe: EditRecipe | null }
  | { type: "SET_PROPOSING_MOODS"; busy: boolean }
  | { type: "MOODS_LOADED"; response: AiMoodResponse };

function clampZoomScale(scale: number): number {
  if (!Number.isFinite(scale)) {
    return 1.0;
  }
  return Math.max(1.0, Math.min(4.0, Math.round(scale * 100) / 100));
}

export function pickBurstCoverPhoto(
  groupMembers: PhotoItem[],
  sortBy?: SortField,
): PhotoItem {
  if (
    sortBy === "aestheticScore" ||
    sortBy === "rating" ||
    sortBy === "sharpness"
  ) {
    return groupMembers[0];
  }
  return (
    groupMembers.find((m) => m.aiEvaluation?.burstAiRank === 1) ??
    groupMembers.find((m) => m.analysis?.isBurstRepresentative) ??
    groupMembers[0]
  );
}

export function computeVisiblePhotos(
  photos: PhotoItem[],
  filter: FilterQuery,
  expandedBurstIds: string[],
): PhotoItem[] {
  if (!filter.onlyBurstRepresentatives) {
    return photos;
  }

  const expandedSet = new Set(expandedBurstIds);
  const byGroup = new Map<string, PhotoItem[]>();
  for (const item of photos) {
    const groupId = item.analysis?.burstGroupId;
    if (groupId) {
      const list = byGroup.get(groupId);
      if (list) {
        list.push(item);
      } else {
        byGroup.set(groupId, [item]);
      }
    }
  }

  const emittedIds = new Set<string>();
  const result: PhotoItem[] = [];

  for (const item of photos) {
    if (emittedIds.has(item.asset.id)) {
      continue;
    }
    const groupId = item.analysis?.burstGroupId;
    if (!groupId) {
      emittedIds.add(item.asset.id);
      result.push(item);
      continue;
    }

    const groupMembers = byGroup.get(groupId) ?? [item];
    const rep = pickBurstCoverPhoto(groupMembers, filter.sortBy);

    if (expandedSet.has(groupId)) {
      if (!emittedIds.has(rep.asset.id)) {
        emittedIds.add(rep.asset.id);
        result.push(rep);
      }
      for (const member of groupMembers) {
        if (!emittedIds.has(member.asset.id)) {
          emittedIds.add(member.asset.id);
          result.push(member);
        }
      }
    } else {
      if (!emittedIds.has(rep.asset.id)) {
        emittedIds.add(rep.asset.id);
        result.push(rep);
      }
      for (const member of groupMembers) {
        emittedIds.add(member.asset.id);
      }
    }
  }

  return result;
}

export function expandSelectionForCollapsedBursts(
  selectedIds: string[],
  photos: PhotoItem[],
  onlyBurstRepresentatives: boolean,
  expandedBurstIds: string[],
): string[] {
  const uniqueSelected: string[] = [];
  const seen = new Set<string>();
  const photoById = new Map<string, PhotoItem>();
  for (const item of photos) {
    photoById.set(item.asset.id, item);
  }
  const expandedSet = new Set(expandedBurstIds);

  const pushUnique = (id: string) => {
    if (!seen.has(id)) {
      seen.add(id);
      uniqueSelected.push(id);
    }
  };

  for (const id of selectedIds) {
    pushUnique(id);
    if (!onlyBurstRepresentatives) {
      continue;
    }
    const item = photoById.get(id);
    const gid = item?.analysis?.burstGroupId;
    if (!gid || expandedSet.has(gid)) {
      continue;
    }
    for (const member of photos) {
      if (member.analysis?.burstGroupId === gid) {
        pushUnique(member.asset.id);
      }
    }
  }

  return uniqueSelected;
}

export function resolveComparePair(
  photos: PhotoItem[],
  visiblePhotos: PhotoItem[],
  burstGroups: BurstGroup[],
  activePhotoId: string | null,
): { leftId: string | null; rightId: string | null } {
  const pool = visiblePhotos.length > 0 ? visiblePhotos : photos;
  if (pool.length === 0) {
    return { leftId: null, rightId: null };
  }

  const activeItem =
    photos.find((p) => p.asset.id === activePhotoId) ??
    pool.find((p) => p.asset.id === activePhotoId) ??
    pool[0];

  const groupId = activeItem.analysis?.burstGroupId;
  if (groupId) {
    const group = burstGroups.find((g) => g.id === groupId);
    const memberIds =
      group && group.photoIds.length >= 2
        ? group.photoIds.filter((id) => photos.some((p) => p.asset.id === id))
        : photos
            .filter((p) => p.analysis?.burstGroupId === groupId)
            .map((p) => p.asset.id);

    if (memberIds.length >= 2) {
      const aiWinnerId = photos.find(
        (p) =>
          memberIds.includes(p.asset.id) &&
          p.aiEvaluation?.burstAiRank === 1,
      )?.asset.id;
      const repId =
        aiWinnerId ??
        (group && memberIds.includes(group.representativePhotoId)
          ? group.representativePhotoId
          : memberIds[0]);
      const rightId =
        activeItem.asset.id !== repId
          ? activeItem.asset.id
          : (memberIds.find((id) => id !== repId) ?? memberIds[1] ?? null);
      return { leftId: repId, rightId };
    }
  }

  const idx = pool.findIndex((p) => p.asset.id === activeItem.asset.id);
  const nextItem =
    idx >= 0 && idx + 1 < pool.length
      ? pool[idx + 1]
      : idx > 0
        ? pool[idx - 1]
        : null;

  return {
    leftId: activeItem.asset.id,
    rightId: nextItem ? nextItem.asset.id : null,
  };
}

function formatTokens(n: number): string {
  if (!Number.isFinite(n) || n <= 0) {
    return "0";
  }
  if (n >= 1_000_000) {
    return `${(n / 1_000_000).toFixed(2)}M`;
  }
  if (n >= 1_000) {
    return `${(n / 1_000).toFixed(1)}K`;
  }
  return `${Math.round(n)}`;
}

export function formatEstimatedUsd(cost: number): string {
  if (!Number.isFinite(cost) || cost <= 0) {
    return "$0.00";
  }
  if (cost < 0.01) {
    return "<$0.01";
  }
  return `~$${cost.toFixed(2)}`;
}

function formatAiProgressMessage(p: AiCullingProgressEvent): string {
  const skippedPart = p.skippedCount > 0 ? ` (${p.skippedCount} skipped)` : "";
  const tokenPart =
    p.totalTokens > 0
      ? ` · ${formatTokens(p.totalTokens)} tok · est. ${formatEstimatedUsd(p.estimatedCostUsd)}`
      : "";
  if (p.stage === "rate_limited" && p.currentNote) {
    return `Reviewing photos: ${p.completed} / ${p.total}${skippedPart}${tokenPart} — ${p.currentNote}`;
  }
  if (p.stage === "cancelling") {
    return `Stopping auto-culling — saving ${p.evaluatedCount} completed…`;
  }
  return `Reviewing photos: ${p.completed} / ${p.total}${skippedPart}${tokenPart}`;
}

export function triageReducer(
  state: TriageState,
  action: TriageAction,
): TriageState {
  switch (action.type) {
    case "SET_BUSY":
      return {
        ...state,
        busy: action.busy,
        statusMessage:
          action.statusMessage !== undefined
            ? action.statusMessage
            : state.statusMessage,
        error: action.busy ? null : state.error,
      };
    case "SET_ERROR":
      return {
        ...state,
        busy: false,
        aiCullingActive: false,
        aiCancelling: false,
        aiCullingProgress: null,
        importProgress: null,
        error: action.error,
      };
    case "SET_STATUS":
      return {
        ...state,
        statusMessage: action.statusMessage,
      };
    case "SET_IMPORT_PROGRESS": {
      const p = action.progress;
      if (!p) {
        return { ...state, importProgress: null };
      }
      let msg = state.statusMessage;
      if (p.stage === "scanning") {
        msg =
          p.total > 0
            ? `Scanning folder: ${p.completed} / ${p.total}`
            : "Scanning folder…";
      } else if (p.stage === "importing") {
        const filePart = p.currentFile ? ` — ${p.currentFile}` : "";
        msg = `Importing previews: ${p.completed} / ${p.total}${filePart}`;
      } else if (p.stage === "bursts") {
        msg = `Grouping bursts (${p.total} photos)…`;
      }
      return {
        ...state,
        importProgress: p,
        statusMessage: msg,
      };
    }
    case "CATALOG_LOADED": {
      const nextVisible = computeVisiblePhotos(
        action.photos,
        state.filter,
        state.expandedBurstIds,
      );
      const activeStillExists =
        state.activePhotoId !== null &&
        action.photos.some((p) => p.asset.id === state.activePhotoId);
      const nextActiveId = activeStillExists
        ? state.activePhotoId
        : (nextVisible[0]?.asset.id ?? action.photos[0]?.asset.id ?? null);

      const presentIds = new Set(action.photos.map((p) => p.asset.id));
      const prunedSelection = state.selectedPhotoIds.filter((id) =>
        presentIds.has(id),
      );
      const nextSelectedIds =
        prunedSelection.length > 0
          ? prunedSelection
          : nextActiveId
            ? [nextActiveId]
            : [];
      const nextAnchorId =
        state.selectionAnchorId && presentIds.has(state.selectionAnchorId)
          ? state.selectionAnchorId
          : nextActiveId;

      const leftExists =
        state.compareLeftId !== null &&
        action.photos.some((p) => p.asset.id === state.compareLeftId);
      const rightExists =
        state.compareRightId !== null &&
        action.photos.some((p) => p.asset.id === state.compareRightId);

      const nextMoods = { ...state.moodsByPhotoId };
      for (const item of action.photos) {
        if (item.moodProposals && item.moodProposals.length > 0 && !nextMoods[item.asset.id]) {
          nextMoods[item.asset.id] = {
            photoId: item.asset.id,
            providerId: state.aiSettings?.provider ?? "gemini",
            modelId: state.aiSettings?.model ?? "gemini-3.5-flash-lite",
            moods: item.moodProposals,
            generatedAtMs: Date.now(),
          };
        }
      }

      return {
        ...state,
        photos: action.photos,
        burstGroups: action.burstGroups,
        activePhotoId: nextActiveId,
        selectedPhotoIds: nextSelectedIds,
        selectionAnchorId: nextAnchorId,
        compareLeftId: leftExists ? state.compareLeftId : null,
        compareRightId: rightExists ? state.compareRightId : null,
        moodsByPhotoId: nextMoods,
        busy: false,
        error: null,
      };
    }
    case "SET_FILTER":
      return {
        ...state,
        filter: action.filter,
      };
    case "TOGGLE_BURST_EXPANDED": {
      const exists = state.expandedBurstIds.includes(action.groupId);
      const expandedBurstIds = exists
        ? state.expandedBurstIds.filter((id) => id !== action.groupId)
        : [...state.expandedBurstIds, action.groupId];
      return {
        ...state,
        expandedBurstIds,
      };
    }
    case "SET_ACTIVE_PHOTO":
      return {
        ...state,
        activePhotoId: action.photoId,
        selectedPhotoIds: action.photoId ? [action.photoId] : [],
        selectionAnchorId: action.photoId,
      };
    case "SET_SELECTION":
      return {
        ...state,
        activePhotoId: action.activePhotoId,
        selectedPhotoIds: action.selectedPhotoIds,
        selectionAnchorId: action.selectionAnchorId,
      };
    case "SET_VIEW_MODE":
      return {
        ...state,
        viewMode: action.viewMode,
        zoomMode: action.viewMode === "grid" ? "fit" : state.zoomMode,
        pan: action.viewMode === "grid" ? { x: 0, y: 0 } : state.pan,
      };
    case "ENTER_COMPARE":
      return {
        ...state,
        viewMode: "compare",
        compareLeftId: action.leftId,
        compareRightId: action.rightId,
        activeCompareSide: "left",
        zoomMode: "fit",
        pan: { x: 0, y: 0 },
      };
    case "SET_COMPARE_SIDE":
      return {
        ...state,
        activeCompareSide: action.side,
        activePhotoId:
          action.side === "left"
            ? (state.compareLeftId ?? state.activePhotoId)
            : (state.compareRightId ?? state.activePhotoId),
      };
    case "SET_COMPARE_SLOT":
      return {
        ...state,
        compareLeftId:
          action.side === "left" ? action.photoId : state.compareLeftId,
        compareRightId:
          action.side === "right" ? action.photoId : state.compareRightId,
        activePhotoId: action.photoId,
      };
    case "SET_ZOOM_MODE":
      return {
        ...state,
        zoomMode: action.zoomMode,
        pan: action.zoomMode === "fit" ? { x: 0, y: 0 } : state.pan,
      };
    case "SET_ZOOM_SCALE":
      return {
        ...state,
        zoomMode: state.zoomMode === "fit" ? "100" : state.zoomMode,
        zoomScale: clampZoomScale(action.zoomScale),
      };
    case "SET_PAN":
      return {
        ...state,
        pan: action.pan,
      };
    case "OPTIMISTIC_CULLING": {
      const { photoId, pickFlag, rating, colorLabel } = action.input;
      return {
        ...state,
        photos: state.photos.map((item) => {
          if (item.asset.id !== photoId) {
            return item;
          }
          const clampedRating =
            typeof rating === "number"
              ? Math.max(0, Math.min(5, Math.round(rating)))
              : item.asset.rating;
          return {
            ...item,
            asset: {
              ...item.asset,
              pickFlag: pickFlag ?? item.asset.pickFlag,
              rating: clampedRating,
              colorLabel: colorLabel ?? item.asset.colorLabel,
            },
          };
        }),
      };
    }
    case "PHOTO_UPDATED":
      return {
        ...state,
        photos: state.photos.map((item) =>
          item.asset.id === action.item.asset.id ? action.item : item,
        ),
      };
    case "IMPORT_COMPLETED":
      return {
        ...state,
        importProgress: null,
        lastImportReport: action.report,
        statusMessage: `Imported ${action.report.importedPhotos} photos (${action.report.burstGroupCount} bursts)`,
      };
    case "EXPORT_COMPLETED": {
      const idSet = new Set(action.exportedIds);
      const now = Date.now();
      return {
        ...state,
        busy: false,
        lastExportReport: action.report,
        photos:
          action.exportedIds.length === 0
            ? state.photos
            : state.photos.map((item) =>
                idSet.has(item.asset.id)
                  ? {
                      ...item,
                      asset: { ...item.asset, xmpSyncedAtMs: now },
                    }
                  : item,
              ),
        statusMessage:
          action.report.embeddedCount && action.report.embeddedCount > 0
            ? `Exported ${action.report.exportedCount} XMP (${action.report.embeddedCount} embedded, ${action.report.sidecarCount ?? 0} sidecar)`
            : `Exported ${action.report.exportedCount} XMP sidecars`,
      };
    }
    case "AI_SETTINGS_LOADED":
      return {
        ...state,
        aiSettings: action.settings,
      };
    case "SET_AI_SETTINGS_OPEN":
      return {
        ...state,
        aiSettingsOpen: action.open,
      };
    case "SET_AI_CULLING_STARTED":
      return {
        ...state,
        busy: true,
        error: null,
        aiCullingActive: true,
        aiCancelling: false,
        aiCullingProgress: null,
        statusMessage: action.statusMessage,
      };
    case "SET_AI_CANCELLING":
      return {
        ...state,
        aiCancelling: true,
        statusMessage: "Stopping after current batch…",
      };
    case "SET_AI_CULLING_PROGRESS": {
      const p = action.progress;
      if (!p) {
        return { ...state, aiCullingProgress: null };
      }
      if (p.stage === "completed" || p.stage === "cancelled") {
        return { ...state, aiCullingProgress: null };
      }
      return {
        ...state,
        aiCullingActive: true,
        aiCullingProgress: p,
        statusMessage: formatAiProgressMessage(p),
      };
    }
    case "AI_USAGE_LOADED":
      return {
        ...state,
        aiUsage: action.usage,
      };
    case "AI_CULLING_COMPLETED": {
      const r = action.report;
      const errSuffix =
        r.errors.length > 0
          ? r.evaluatedCount > 0
            ? `, ${r.errors.length} ${r.errors.length === 1 ? "error" : "errors"}: ${r.errors[0]}`
            : `, ${r.errors.length} ${r.errors.length === 1 ? "error" : "errors"}`
          : "";
      const appliedSuffix =
        r.autoAppliedCount > 0 ? `, ${r.autoAppliedCount} applied` : "";
      const photoWord = r.evaluatedCount === 1 ? "photo" : "photos";
      const burstWord = r.burstsEvaluated === 1 ? "burst" : "bursts";
      const tokenSuffix =
        r.totalTokens && r.totalTokens > 0
          ? ` · ${formatTokens(r.totalTokens)} tok · est. ${formatEstimatedUsd(r.estimatedCostUsd ?? 0)}`
          : "";
      let statusMessage: string;
      if (r.cancelled) {
        statusMessage = `Stopped auto-culling — saved ${r.evaluatedCount} ${photoWord} (${r.burstsEvaluated} ${burstWord})${tokenSuffix}`;
      } else if (
        r.evaluatedCount === 0 &&
        r.skippedCount > 0 &&
        r.errors.length === 0
      ) {
        statusMessage = `All ${r.skippedCount} photos already reviewed (skipped)`;
      } else {
        statusMessage = `Reviewed ${r.evaluatedCount} ${photoWord} (${r.burstsEvaluated} ${burstWord}) with ${r.modelId}${tokenSuffix}${appliedSuffix}${errSuffix}`;
      }
      return {
        ...state,
        busy: false,
        aiCullingActive: false,
        aiCancelling: false,
        aiCullingProgress: null,
        lastAiReport: r,
        statusMessage,
        error: r.errors.length > 0 && r.evaluatedCount === 0 ? r.errors[0] : null,
      };
    }
    case "SET_COPIED_RECIPE":
      return {
        ...state,
        copiedRecipe: action.recipe,
        statusMessage: action.recipe ? "Copied look recipe to clipboard" : state.statusMessage,
      };
    case "SET_PROPOSING_MOODS":
      return {
        ...state,
        proposingMoods: action.busy,
      };
    case "MOODS_LOADED":
      return {
        ...state,
        proposingMoods: false,
        moodsByPhotoId: {
          ...state.moodsByPhotoId,
          [action.response.photoId]: action.response,
        },
        photos: state.photos.map((item) =>
          item.asset.id === action.response.photoId
            ? { ...item, moodProposals: action.response.moods }
            : item,
        ),
        statusMessage: `Proposed ${action.response.moods.length} mood looks via ${action.response.modelId}`,
      };
    default:
      return state;
  }
}

export interface UseTriageStoreOptions {
  transport: TriageTransport;
  initialFilter?: Partial<FilterQuery>;
  autoLoad?: boolean;
  gridColumns?: number;
}

export function useTriageStore({
  transport,
  initialFilter,
  autoLoad = true,
  gridColumns = 4,
}: UseTriageStoreOptions) {
  const [state, dispatch] = useReducer(
    triageReducer,
    initialFilter,
    createInitialTriageState,
  );

  const stateRef = useRef(state);
  stateRef.current = state;

  const gridColumnsRef = useRef(gridColumns);
  gridColumnsRef.current = gridColumns;

  const catalogRequestIdRef = useRef(0);

  const visiblePhotos = useMemo(
    () =>
      computeVisiblePhotos(
        state.photos,
        state.filter,
        state.expandedBurstIds,
      ),
    [state.photos, state.filter, state.expandedBurstIds],
  );

  const visiblePhotosRef = useRef(visiblePhotos);
  visiblePhotosRef.current = visiblePhotos;

  const loadCatalog = useCallback(
    async (overrideFilter?: FilterQuery) => {
      const activeFilter = overrideFilter ?? stateRef.current.filter;
      const reqId = ++catalogRequestIdRef.current;
      dispatch({ type: "SET_BUSY", busy: true });
      try {
        // Fetch all matching items so collapsible bursts and compare strips retain burst members.
        const snapshot = await transport.getCatalog({
          ...activeFilter,
          onlyBurstRepresentatives: false,
        });
        if (reqId !== catalogRequestIdRef.current) {
          return;
        }
        dispatch({
          type: "CATALOG_LOADED",
          photos: snapshot.photos,
          burstGroups: snapshot.burstGroups,
        });
      } catch (err) {
        if (reqId !== catalogRequestIdRef.current) {
          return;
        }
        dispatch({
          type: "SET_ERROR",
          error: err instanceof Error ? err.message : String(err),
        });
      }
    },
    [transport],
  );

  const loadAiSettings = useCallback(async () => {
    try {
      const settings = await transport.getAiSettings();
      dispatch({ type: "AI_SETTINGS_LOADED", settings });
      return settings;
    } catch {
      return null;
    }
  }, [transport]);

  const loadAiUsage = useCallback(async () => {
    try {
      const usage = await transport.getAiUsage();
      dispatch({ type: "AI_USAGE_LOADED", usage });
      return usage;
    } catch {
      return null;
    }
  }, [transport]);

  const resetAiUsage = useCallback(async () => {
    try {
      const usage = await transport.resetAiUsage();
      dispatch({ type: "AI_USAGE_LOADED", usage });
      return usage;
    } catch (err) {
      dispatch({
        type: "SET_ERROR",
        error: err instanceof Error ? err.message : String(err),
      });
      return null;
    }
  }, [transport]);

  useEffect(() => {
    if (autoLoad) {
      void loadCatalog();
      void loadAiSettings();
      void loadAiUsage();
    }
  }, [autoLoad, loadAiSettings, loadAiUsage, loadCatalog]);

  useEffect(() => {
    if (!transport.onImportProgress) {
      return;
    }
    let active = true;
    let unlisten: (() => void) | undefined;
    void transport
      .onImportProgress((evt) => {
        if (active) {
          dispatch({ type: "SET_IMPORT_PROGRESS", progress: evt });
        }
      })
      .then((fn) => {
        if (active) {
          unlisten = fn;
        } else {
          fn();
        }
      })
      .catch(() => {});
    return () => {
      active = false;
      unlisten?.();
    };
  }, [transport]);

  useEffect(() => {
    if (!transport.onAiCullingProgress) {
      return;
    }
    let active = true;
    let unlisten: (() => void) | undefined;
    void transport
      .onAiCullingProgress((evt) => {
        if (active) {
          dispatch({ type: "SET_AI_CULLING_PROGRESS", progress: evt });
        }
      })
      .then((fn) => {
        if (active) {
          unlisten = fn;
        } else {
          fn();
        }
      })
      .catch(() => {});
    return () => {
      active = false;
      unlisten?.();
    };
  }, [transport]);

  const setFilter = useCallback(
    async (patch: Partial<FilterQuery>) => {
      const nextFilter: FilterQuery = {
        ...stateRef.current.filter,
        ...patch,
      };
      dispatch({ type: "SET_FILTER", filter: nextFilter });
      // When only collapse/expand changes, client-side visiblePhotos updates immediately without refetch.
      const nonCollapseKeys = Object.keys(patch).filter(
        (key) => key !== "onlyBurstRepresentatives",
      );
      if (nonCollapseKeys.length > 0) {
        await loadCatalog(nextFilter);
      }
    },
    [loadCatalog],
  );

  const importFolder = useCallback(
    async (folderPath: string, recursive = true) => {
      const trimmed = folderPath.trim();
      if (!trimmed) {
        dispatch({ type: "SET_ERROR", error: "Please select or enter a folder path." });
        return null;
      }
      dispatch({
        type: "SET_BUSY",
        busy: true,
        statusMessage: `Importing ${trimmed}...`,
      });
      try {
        const report = await transport.importFolder({
          folderPath: trimmed,
          recursive,
          runAnalysis: true,
        });
        dispatch({ type: "IMPORT_COMPLETED", report });
        await loadCatalog(stateRef.current.filter);
        return report;
      } catch (err) {
        dispatch({
          type: "SET_ERROR",
          error: err instanceof Error ? err.message : String(err),
        });
        return null;
      }
    },
    [loadCatalog, transport],
  );

  const pickAndImportFolder = useCallback(async () => {
    try {
      const picked = await transport.pickFolderDialog();
      if (!picked) {
        return null;
      }
      return await importFolder(picked, true);
    } catch (err) {
      dispatch({
        type: "SET_ERROR",
        error: err instanceof Error ? err.message : String(err),
      });
      return null;
    }
  }, [importFolder, transport]);

  const updateCulling = useCallback(
    async (input: UpdateCullingInput) => {
      dispatch({ type: "OPTIMISTIC_CULLING", input });
      try {
        const updated = await transport.updateCulling(input);
        dispatch({ type: "PHOTO_UPDATED", item: updated });
        return updated;
      } catch (err) {
        dispatch({
          type: "SET_ERROR",
          error: err instanceof Error ? err.message : String(err),
        });
        return null;
      }
    },
    [transport],
  );

  const exportXmp = useCallback(
    async (request: ExportXmpRequest = {}) => {
      dispatch({
        type: "SET_BUSY",
        busy: true,
        statusMessage: "Exporting XMP sidecars...",
      });
      try {
        const idFilter =
          request.photoIds && request.photoIds.length > 0
            ? new Set(request.photoIds)
            : null;
        const onlyRatedOrFlagged = request.onlyRatedOrFlagged ?? false;
        const candidates = stateRef.current.photos.filter((p) => {
          if (idFilter && !idFilter.has(p.asset.id)) {
            return false;
          }
          if (!onlyRatedOrFlagged) {
            return true;
          }
          return (
            p.asset.rating > 0 ||
            p.asset.pickFlag !== "unflagged" ||
            p.asset.colorLabel !== "none" ||
            p.editRecipe != null
          );
        });

        const report = await transport.exportXmp(request);

        const toNormalizedPath = (path: string) =>
          path.replace(/\\/g, "/").toLowerCase();
        const toNormalizedSidecar = (path: string) =>
          toNormalizedPath(path).replace(/\.[^/.]+$/, ".xmp");

        let exportedIds: string[] = [];
        if (report.exportedCount > 0) {
          if (report.writtenPaths.length > 0) {
            const writtenSet = new Set(
              report.writtenPaths.map((w) => toNormalizedPath(w)),
            );
            exportedIds = candidates
              .filter(
                (p) =>
                  writtenSet.has(toNormalizedSidecar(p.asset.primaryPath)) ||
                  writtenSet.has(toNormalizedPath(p.asset.primaryPath)),
              )
              .map((p) => p.asset.id);
          } else if (report.errors.length === 0) {
            exportedIds = candidates.map((p) => p.asset.id);
          }
        }

        dispatch({ type: "EXPORT_COMPLETED", report, exportedIds });
        return report;
      } catch (err) {
        dispatch({
          type: "SET_ERROR",
          error: err instanceof Error ? err.message : String(err),
        });
        return null;
      }
    },
    [transport],
  );

  const openAiSettings = useCallback(() => {
    dispatch({ type: "SET_AI_SETTINGS_OPEN", open: true });
    void loadAiUsage();
  }, [loadAiUsage]);

  const closeAiSettings = useCallback(() => {
    dispatch({ type: "SET_AI_SETTINGS_OPEN", open: false });
  }, []);

  const saveAiSettings = useCallback(
    async (input: UpdateAiSettingsInput) => {
      dispatch({ type: "SET_BUSY", busy: true, statusMessage: "Saving AI settings..." });
      try {
        const settings = await transport.saveAiSettings(input);
        dispatch({ type: "AI_SETTINGS_LOADED", settings });
        dispatch({
          type: "SET_BUSY",
          busy: false,
          statusMessage: isAiProviderConfigured(settings)
            ? `AI configured (${settings.provider} · ${settings.model})`
            : "AI settings saved (no API key configured)",
        });
        return settings;
      } catch (err) {
        dispatch({
          type: "SET_ERROR",
          error: err instanceof Error ? err.message : String(err),
        });
        return null;
      }
    },
    [transport],
  );

  const runAiCulling = useCallback(
    async (request: RunAiCullingRequest = {}) => {
      dispatch({
        type: "SET_AI_CULLING_STARTED",
        statusMessage: request.intentPrompt
          ? `Reviewing photos ("${request.intentPrompt}")…`
          : "Reviewing photos…",
      });
      try {
        const report = await transport.runAiCulling(request);
        dispatch({ type: "AI_CULLING_COMPLETED", report });
        if (report.evaluatedCount > 0 || report.autoAppliedCount > 0) {
          await loadCatalog(stateRef.current.filter);
        }
        await loadAiUsage();
        return report;
      } catch (err) {
        dispatch({
          type: "SET_ERROR",
          error: err instanceof Error ? err.message : String(err),
        });
        return null;
      }
    },
    [loadAiUsage, loadCatalog, transport],
  );

  const cancelAiCulling = useCallback(async () => {
    dispatch({ type: "SET_AI_CANCELLING" });
    try {
      return await transport.cancelAiCulling();
    } catch {
      return false;
    }
  }, [transport]);

  const applyAiSuggestions = useCallback(
    async (request: ApplyAiSuggestionsRequest = {}) => {
      dispatch({
        type: "SET_BUSY",
        busy: true,
        statusMessage: "Applying suggestions…",
      });
      try {
        const report = await transport.applyAiSuggestions({
          overwriteExisting: false,
          rejectBlinks: true,
          ...request,
        });
        const photoWord = report.updatedCount === 1 ? "photo" : "photos";
        dispatch({
          type: "SET_BUSY",
          busy: false,
          statusMessage: `Applied suggestions to ${report.updatedCount} ${photoWord} (${report.skippedCount} skipped)`,
        });
        await loadCatalog(stateRef.current.filter);
        return report;
      } catch (err) {
        dispatch({
          type: "SET_ERROR",
          error: err instanceof Error ? err.message : String(err),
        });
        return null;
      }
    },
    [loadCatalog, transport],
  );

  const saveEditRecipe = useCallback(
    async (photoId: string, recipe: EditRecipe) => {
      const sanitized = sanitizeEditRecipe(recipe);
      try {
        const updated = await transport.saveEditRecipe({
          photoId,
          recipe: sanitized,
        });
        dispatch({ type: "PHOTO_UPDATED", item: updated });
        dispatch({
          type: "SET_STATUS",
          statusMessage: `Saved edit recipe for ${updated.asset.fileName}`,
        });
        return updated;
      } catch (err) {
        dispatch({
          type: "SET_ERROR",
          error: err instanceof Error ? err.message : String(err),
        });
        return null;
      }
    },
    [transport],
  );

  const resetEditRecipe = useCallback(
    async (photoId: string) => {
      try {
        const updated = await transport.resetEditRecipe(photoId);
        dispatch({ type: "PHOTO_UPDATED", item: updated });
        dispatch({
          type: "SET_STATUS",
          statusMessage: `Reset edits for ${updated.asset.fileName}`,
        });
        return updated;
      } catch (err) {
        dispatch({
          type: "SET_ERROR",
          error: err instanceof Error ? err.message : String(err),
        });
        return null;
      }
    },
    [transport],
  );

  const proposeMoods = useCallback(
    async (request: ProposeMoodsRequest) => {
      dispatch({ type: "SET_PROPOSING_MOODS", busy: true });
      dispatch({
        type: "SET_STATUS",
        statusMessage: "Generating look proposals…",
      });
      try {
        const response = await transport.proposeMoods(request);
        dispatch({ type: "MOODS_LOADED", response });
        void loadAiUsage();
        return response;
      } catch (err) {
        dispatch({ type: "SET_PROPOSING_MOODS", busy: false });
        dispatch({
          type: "SET_ERROR",
          error: err instanceof Error ? err.message : String(err),
        });
        return null;
      }
    },
    [loadAiUsage, transport],
  );

  const copyRecipe = useCallback((recipe: EditRecipe) => {
    dispatch({
      type: "SET_COPIED_RECIPE",
      recipe: sanitizeEditRecipe(recipe),
    });
  }, []);

  const pasteRecipe = useCallback(
    async (photoId: string) => {
      const copied = stateRef.current.copiedRecipe;
      if (!copied) {
        return null;
      }
      const existingCrop =
        stateRef.current.photos.find((p) => p.asset.id === photoId)?.editRecipe
          ?.crop ?? createDefaultEditRecipe().crop;
      return saveEditRecipe(photoId, {
        ...copied,
        crop: existingCrop,
      });
    },
    [saveEditRecipe],
  );

  const syncLook = useCallback(
    async (request: SyncLookRequest) => {
      dispatch({
        type: "SET_BUSY",
        busy: true,
        statusMessage: "Syncing look across selected photos...",
      });
      try {
        const report = await transport.syncLook(request);
        await loadCatalog(stateRef.current.filter);
        dispatch({
          type: "SET_BUSY",
          busy: false,
          statusMessage: `Synced look to ${report.updatedCount} photo(s) (${report.skippedCount} skipped)`,
        });
        return report;
      } catch (err) {
        dispatch({
          type: "SET_ERROR",
          error: err instanceof Error ? err.message : String(err),
        });
        return null;
      }
    },
    [loadCatalog, transport],
  );

  const exportCubeLut = useCallback(
    async (request: ExportLutRequest) => {
      dispatch({
        type: "SET_BUSY",
        busy: true,
        statusMessage: "Baking 33x33x33 .cube 3D LUT...",
      });
      try {
        const report = await transport.exportCubeLut(request);
        dispatch({
          type: "SET_BUSY",
          busy: false,
          statusMessage: `Exported .cube LUT (${report.gridSize}³): ${report.outputPath}`,
        });
        return report;
      } catch (err) {
        dispatch({
          type: "SET_ERROR",
          error: err instanceof Error ? err.message : String(err),
        });
        return null;
      }
    },
    [transport],
  );

  const exportTiff16 = useCallback(
    async (request: ExportTiffRequest) => {
      dispatch({
        type: "SET_BUSY",
        busy: true,
        statusMessage: "Exporting 16-bit base-corrected TIFF...",
      });
      try {
        const report = await transport.exportTiff16(request);
        dispatch({
          type: "SET_BUSY",
          busy: false,
          statusMessage: `Exported ${report.exportedCount} 16-bit TIFF file(s)`,
        });
        return report;
      } catch (err) {
        dispatch({
          type: "SET_ERROR",
          error: err instanceof Error ? err.message : String(err),
        });
        return null;
      }
    },
    [transport],
  );

  const batchExportJpeg = useCallback(
    async (request: BatchExportJpegRequest) => {
      dispatch({
        type: "SET_BUSY",
        busy: true,
        statusMessage: `Batch exporting JPEGs to ${request.outputDir}...`,
      });
      try {
        const report = await transport.batchExportJpeg(request);
        dispatch({
          type: "SET_BUSY",
          busy: false,
          statusMessage: `Exported ${report.exportedCount} JPEG(s) to ${request.outputDir}`,
        });
        return report;
      } catch (err) {
        dispatch({
          type: "SET_ERROR",
          error: err instanceof Error ? err.message : String(err),
        });
        return null;
      }
    },
    [transport],
  );

  const getShortcutTargetPhoto = useCallback((): PhotoItem | null => {
    const curr = stateRef.current;
    if (curr.viewMode === "compare") {
      const compareTargetId =
        curr.activeCompareSide === "left"
          ? curr.compareLeftId
          : curr.compareRightId;
      if (!compareTargetId) {
        return null;
      }
      return curr.photos.find((p) => p.asset.id === compareTargetId) ?? null;
    }

    const targetId = curr.activePhotoId;
    if (!targetId) {
      return visiblePhotosRef.current[0] ?? curr.photos[0] ?? null;
    }
    return curr.photos.find((p) => p.asset.id === targetId) ?? null;
  }, []);

  const togglePick = useCallback(
    async (photoId?: string) => {
      const curr = stateRef.current;
      const target = photoId
        ? curr.photos.find((p) => p.asset.id === photoId) ?? null
        : getShortcutTargetPhoto();
      if (!target) {
        return null;
      }
      const nextFlag: PickFlag =
        target.asset.pickFlag === "pick" ? "unflagged" : "pick";
      if (!photoId && curr.viewMode === "grid" && curr.selectedPhotoIds.length > 1) {
        const results = await Promise.all(
          curr.selectedPhotoIds.map((id) =>
            updateCulling({ photoId: id, pickFlag: nextFlag }),
          ),
        );
        return results[0] ?? null;
      }
      return updateCulling({ photoId: target.asset.id, pickFlag: nextFlag });
    },
    [getShortcutTargetPhoto, updateCulling],
  );

  const toggleReject = useCallback(
    async (photoId?: string) => {
      const curr = stateRef.current;
      const target = photoId
        ? curr.photos.find((p) => p.asset.id === photoId) ?? null
        : getShortcutTargetPhoto();
      if (!target) {
        return null;
      }
      const nextFlag: PickFlag =
        target.asset.pickFlag === "reject" ? "unflagged" : "reject";
      if (!photoId && curr.viewMode === "grid" && curr.selectedPhotoIds.length > 1) {
        const results = await Promise.all(
          curr.selectedPhotoIds.map((id) =>
            updateCulling({ photoId: id, pickFlag: nextFlag }),
          ),
        );
        return results[0] ?? null;
      }
      return updateCulling({ photoId: target.asset.id, pickFlag: nextFlag });
    },
    [getShortcutTargetPhoto, updateCulling],
  );

  const setRating = useCallback(
    async (rating: number, photoId?: string) => {
      const curr = stateRef.current;
      const target = photoId
        ? curr.photos.find((p) => p.asset.id === photoId) ?? null
        : getShortcutTargetPhoto();
      if (!target) {
        return null;
      }
      if (!photoId && curr.viewMode === "grid" && curr.selectedPhotoIds.length > 1) {
        const results = await Promise.all(
          curr.selectedPhotoIds.map((id) =>
            updateCulling({ photoId: id, rating }),
          ),
        );
        return results[0] ?? null;
      }
      return updateCulling({ photoId: target.asset.id, rating });
    },
    [getShortcutTargetPhoto, updateCulling],
  );

  const setColorLabel = useCallback(
    async (colorLabel: ColorLabel, photoId?: string) => {
      const curr = stateRef.current;
      const target = photoId
        ? curr.photos.find((p) => p.asset.id === photoId) ?? null
        : getShortcutTargetPhoto();
      if (!target) {
        return null;
      }
      return updateCulling({ photoId: target.asset.id, colorLabel });
    },
    [getShortcutTargetPhoto, updateCulling],
  );

  const toggleBurstExpanded = useCallback((groupId: string) => {
    dispatch({ type: "TOGGLE_BURST_EXPANDED", groupId });
  }, []);

  const setActivePhotoId = useCallback((photoId: string | null) => {
    dispatch({ type: "SET_ACTIVE_PHOTO", photoId });
  }, []);

  const selectPhoto = useCallback(
    (
      photoId: string,
      modifiers?: { shiftKey?: boolean; ctrlKey?: boolean; metaKey?: boolean },
    ) => {
      const curr = stateRef.current;
      const list = visiblePhotosRef.current;
      const shift = Boolean(modifiers?.shiftKey);
      const toggle = Boolean(modifiers?.ctrlKey || modifiers?.metaKey);

      if (shift) {
        const anchor = curr.selectionAnchorId ?? curr.activePhotoId ?? photoId;
        const startIdx = list.findIndex((p) => p.asset.id === anchor);
        const endIdx = list.findIndex((p) => p.asset.id === photoId);
        let rangeIds: string[];
        if (startIdx >= 0 && endIdx >= 0) {
          const lo = Math.min(startIdx, endIdx);
          const hi = Math.max(startIdx, endIdx);
          rangeIds = list.slice(lo, hi + 1).map((p) => p.asset.id);
        } else {
          rangeIds = [photoId];
        }
        const nextIds = toggle
          ? Array.from(new Set([...curr.selectedPhotoIds, ...rangeIds]))
          : rangeIds;
        dispatch({
          type: "SET_SELECTION",
          activePhotoId: photoId,
          selectedPhotoIds: nextIds,
          selectionAnchorId: anchor,
        });
        return;
      }

      if (toggle) {
        const base =
          curr.selectedPhotoIds.length > 0
            ? curr.selectedPhotoIds
            : curr.activePhotoId
              ? [curr.activePhotoId]
              : [];
        const exists = base.includes(photoId);
        if (exists) {
          const nextIds = base.filter((id) => id !== photoId);
          if (nextIds.length === 0) {
            dispatch({
              type: "SET_SELECTION",
              activePhotoId: photoId,
              selectedPhotoIds: [photoId],
              selectionAnchorId: photoId,
            });
            return;
          }
          const nextActive =
            curr.activePhotoId === photoId
              ? nextIds[nextIds.length - 1]
              : curr.activePhotoId;
          dispatch({
            type: "SET_SELECTION",
            activePhotoId: nextActive,
            selectedPhotoIds: nextIds,
            selectionAnchorId: nextActive,
          });
        } else {
          dispatch({
            type: "SET_SELECTION",
            activePhotoId: photoId,
            selectedPhotoIds: [...base, photoId],
            selectionAnchorId: photoId,
          });
        }
        return;
      }

      dispatch({
        type: "SET_SELECTION",
        activePhotoId: photoId,
        selectedPhotoIds: [photoId],
        selectionAnchorId: photoId,
      });
    },
    [],
  );

  const selectAllVisible = useCallback(() => {
    const curr = stateRef.current;
    const list = visiblePhotosRef.current;
    if (list.length === 0) {
      return;
    }
    const ids = list.map((p) => p.asset.id);
    const nextActive =
      curr.activePhotoId && ids.includes(curr.activePhotoId)
        ? curr.activePhotoId
        : ids[0];
    dispatch({
      type: "SET_SELECTION",
      activePhotoId: nextActive,
      selectedPhotoIds: ids,
      selectionAnchorId: nextActive,
    });
  }, []);

  const clearSelection = useCallback(() => {
    const curr = stateRef.current;
    dispatch({
      type: "SET_SELECTION",
      activePhotoId: curr.activePhotoId,
      selectedPhotoIds: curr.activePhotoId ? [curr.activePhotoId] : [],
      selectionAnchorId: curr.activePhotoId,
    });
  }, []);

  const setViewMode = useCallback((viewMode: ViewMode) => {
    if (viewMode === "compare") {
      const curr = stateRef.current;
      const pair = resolveComparePair(
        curr.photos,
        visiblePhotosRef.current,
        curr.burstGroups,
        curr.activePhotoId,
      );
      dispatch({
        type: "ENTER_COMPARE",
        leftId: pair.leftId,
        rightId: pair.rightId,
      });
      return;
    }
    dispatch({ type: "SET_VIEW_MODE", viewMode });
  }, []);

  const toggleCompareMode = useCallback(() => {
    const curr = stateRef.current;
    if (curr.viewMode === "compare") {
      dispatch({ type: "SET_VIEW_MODE", viewMode: "grid" });
      return;
    }
    const pair = resolveComparePair(
      curr.photos,
      visiblePhotosRef.current,
      curr.burstGroups,
      curr.activePhotoId,
    );
    if (!pair.leftId) {
      return;
    }
    dispatch({
      type: "ENTER_COMPARE",
      leftId: pair.leftId,
      rightId: pair.rightId,
    });
  }, []);

  const toggleZoom = useCallback(() => {
    const curr = stateRef.current;
    if (curr.viewMode === "grid") {
      if (!curr.activePhotoId && visiblePhotosRef.current.length > 0) {
        dispatch({
          type: "SET_ACTIVE_PHOTO",
          photoId: visiblePhotosRef.current[0].asset.id,
        });
      }
      dispatch({ type: "SET_VIEW_MODE", viewMode: "loupe" });
      dispatch({ type: "SET_ZOOM_MODE", zoomMode: "100" });
      dispatch({ type: "SET_PAN", pan: { x: 0, y: 0 } });
      return;
    }
    const nextMode = curr.zoomMode === "100" ? "fit" : "100";
    dispatch({ type: "SET_ZOOM_MODE", zoomMode: nextMode });
  }, []);

  const setActiveCompareSide = useCallback((side: CompareSide) => {
    dispatch({ type: "SET_COMPARE_SIDE", side });
  }, []);

  const setCompareSlot = useCallback((side: CompareSide, photoId: string) => {
    dispatch({ type: "SET_COMPARE_SLOT", side, photoId });
  }, []);

  const setZoomMode = useCallback((zoomMode: ZoomMode) => {
    dispatch({ type: "SET_ZOOM_MODE", zoomMode });
  }, []);

  const setZoomScale = useCallback((zoomScale: number) => {
    dispatch({ type: "SET_ZOOM_SCALE", zoomScale });
  }, []);

  const setPan = useCallback((pan: PanOffset) => {
    dispatch({ type: "SET_PAN", pan });
  }, []);

  const setGridColumns = useCallback((cols: number) => {
    gridColumnsRef.current = Math.max(1, cols);
  }, []);

  const moveSelection = useCallback(
    (direction: "left" | "right" | "up" | "down", extendRange = false) => {
      const curr = stateRef.current;
      const list = visiblePhotosRef.current;
      if (list.length === 0) {
        return;
      }

      if (curr.viewMode === "compare") {
        const focusedId =
          curr.activeCompareSide === "left"
            ? curr.compareLeftId
            : curr.compareRightId;
        const activeGroupId = curr.photos.find(
          (p) => p.asset.id === focusedId,
        )?.analysis?.burstGroupId;
        const pool = activeGroupId
          ? curr.photos.filter(
              (p) => p.analysis?.burstGroupId === activeGroupId,
            )
          : list;
        if (pool.length === 0) {
          return;
        }
        const idx = pool.findIndex((p) => p.asset.id === focusedId);
        const step = direction === "left" || direction === "up" ? -1 : 1;
        const nextIdx =
          idx === -1
            ? 0
            : Math.max(0, Math.min(pool.length - 1, idx + step));
        dispatch({
          type: "SET_COMPARE_SLOT",
          side: curr.activeCompareSide,
          photoId: pool[nextIdx].asset.id,
        });
        return;
      }

      const idx = list.findIndex((p) => p.asset.id === curr.activePhotoId);
      if (idx === -1) {
        dispatch({ type: "SET_ACTIVE_PHOTO", photoId: list[0].asset.id });
        return;
      }

      const cols = Math.max(1, gridColumnsRef.current);
      let delta = 0;
      if (direction === "left") {
        delta = -1;
      } else if (direction === "right") {
        delta = 1;
      } else if (direction === "up") {
        delta = curr.viewMode === "grid" ? -cols : -1;
      } else if (direction === "down") {
        delta = curr.viewMode === "grid" ? cols : 1;
      }

      const nextIdx = Math.max(0, Math.min(list.length - 1, idx + delta));
      const nextId = list[nextIdx].asset.id;

      if (extendRange && curr.viewMode === "grid") {
        const anchor = curr.selectionAnchorId ?? curr.activePhotoId ?? nextId;
        const anchorIdx = list.findIndex((p) => p.asset.id === anchor);
        if (anchorIdx >= 0) {
          const lo = Math.min(anchorIdx, nextIdx);
          const hi = Math.max(anchorIdx, nextIdx);
          dispatch({
            type: "SET_SELECTION",
            activePhotoId: nextId,
            selectedPhotoIds: list.slice(lo, hi + 1).map((p) => p.asset.id),
            selectionAnchorId: anchor,
          });
          return;
        }
      }

      dispatch({ type: "SET_ACTIVE_PHOTO", photoId: nextId });
    },
    [],
  );

  const handleKeyDown = useCallback(
    (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      const tagName = target?.tagName?.toUpperCase();
      const isTextTarget =
        tagName === "INPUT" ||
        tagName === "TEXTAREA" ||
        tagName === "SELECT" ||
        Boolean(target?.isContentEditable);

      if ((e.ctrlKey || e.metaKey) && !e.altKey) {
        if (
          e.key.toLowerCase() === "a" &&
          !stateRef.current.aiSettingsOpen &&
          !isTextTarget &&
          stateRef.current.viewMode === "grid"
        ) {
          e.preventDefault();
          selectAllVisible();
        }
        return;
      }

      if (e.altKey) {
        return;
      }

      if (e.key === "Escape") {
        if (stateRef.current.aiSettingsOpen) {
          e.preventDefault();
          dispatch({ type: "SET_AI_SETTINGS_OPEN", open: false });
          return;
        }
        if (stateRef.current.viewMode !== "grid") {
          e.preventDefault();
          dispatch({ type: "SET_VIEW_MODE", viewMode: "grid" });
          return;
        }
        if (stateRef.current.selectedPhotoIds.length > 1) {
          e.preventDefault();
          clearSelection();
        }
        return;
      }

      if (stateRef.current.aiSettingsOpen || isTextTarget) {
        return;
      }

      if (e.key === " " || e.code === "Space") {
        e.preventDefault();
        toggleZoom();
        return;
      }

      if (e.key === "ArrowLeft") {
        e.preventDefault();
        moveSelection("left", e.shiftKey);
        return;
      }
      if (e.key === "ArrowRight") {
        e.preventDefault();
        moveSelection("right", e.shiftKey);
        return;
      }
      if (e.key === "ArrowUp") {
        e.preventDefault();
        moveSelection("up", e.shiftKey);
        return;
      }
      if (e.key === "ArrowDown") {
        e.preventDefault();
        moveSelection("down", e.shiftKey);
        return;
      }

      const lower = e.key.toLowerCase();
      if (lower === "p") {
        e.preventDefault();
        void togglePick();
        return;
      }
      if (lower === "x") {
        e.preventDefault();
        void toggleReject();
        return;
      }
      if (lower === "c") {
        e.preventDefault();
        toggleCompareMode();
        return;
      }
      if (lower === "d") {
        const curr = stateRef.current;
        const fallbackId =
          curr.activePhotoId ??
          visiblePhotosRef.current[0]?.asset.id ??
          curr.photos[0]?.asset.id ??
          null;
        if (fallbackId) {
          e.preventDefault();
          if (!curr.activePhotoId) {
            dispatch({ type: "SET_ACTIVE_PHOTO", photoId: fallbackId });
          }
          dispatch({ type: "SET_VIEW_MODE", viewMode: "develop" });
        }
        return;
      }
      if (/^[0-5]$/.test(e.key)) {
        e.preventDefault();
        void setRating(Number(e.key));
      }
    },
    [
      clearSelection,
      moveSelection,
      selectAllVisible,
      setRating,
      toggleCompareMode,
      togglePick,
      toggleReject,
      toggleZoom,
    ],
  );

  const activePhoto = useMemo(
    () =>
      state.photos.find((p) => p.asset.id === state.activePhotoId) ?? null,
    [state.photos, state.activePhotoId],
  );

  const compareLeftPhoto = useMemo(
    () =>
      state.photos.find((p) => p.asset.id === state.compareLeftId) ?? null,
    [state.photos, state.compareLeftId],
  );

  const compareRightPhoto = useMemo(
    () =>
      state.photos.find((p) => p.asset.id === state.compareRightId) ?? null,
    [state.photos, state.compareRightId],
  );

  const effectiveSelectedPhotoIds = useMemo(
    () =>
      expandSelectionForCollapsedBursts(
        state.selectedPhotoIds,
        state.photos,
        Boolean(state.filter.onlyBurstRepresentatives),
        state.expandedBurstIds,
      ),
    [
      state.selectedPhotoIds,
      state.photos,
      state.filter.onlyBurstRepresentatives,
      state.expandedBurstIds,
    ],
  );

  return {
    state,
    visiblePhotos,
    effectiveSelectedPhotoIds,
    activePhoto,
    compareLeftPhoto,
    compareRightPhoto,
    loadCatalog,
    setFilter,
    importFolder,
    pickAndImportFolder,
    updateCulling,
    exportXmp,
    loadAiSettings,
    loadAiUsage,
    resetAiUsage,
    openAiSettings,
    closeAiSettings,
    saveAiSettings,
    runAiCulling,
    cancelAiCulling,
    applyAiSuggestions,
    saveEditRecipe,
    resetEditRecipe,
    proposeMoods,
    copyRecipe,
    pasteRecipe,
    syncLook,
    exportCubeLut,
    exportTiff16,
    batchExportJpeg,
    togglePick,
    toggleReject,
    setRating,
    setColorLabel,
    toggleBurstExpanded,
    setActivePhotoId,
    selectPhoto,
    selectAllVisible,
    clearSelection,
    setViewMode,
    toggleCompareMode,
    toggleZoom,
    setActiveCompareSide,
    setCompareSlot,
    setZoomMode,
    setZoomScale,
    setPan,
    setGridColumns,
    moveSelection,
    handleKeyDown,
  };
}

export type TriageStore = ReturnType<typeof useTriageStore>;
