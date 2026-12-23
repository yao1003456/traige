import React, { useState } from "react";
import {
  Award,
  CheckCheck,
  Columns2,
  EyeOff,
  FileOutput,
  FolderOpen,
  Grid2x2,
  Layers,
  Maximize2,
  ScanSearch,
  Search,
  Settings,
  Sliders,
  Smile,
} from "lucide-react";
import {
  isAiProviderConfigured,
  type ViewMode,
} from "../state/useTriageStore";
import type {
  AiSettingsView,
  ColorLabel,
  FilterQuery,
  HeadAngle,
  PairStatus,
  PhotoItem,
  PickFlag,
  SortDirection,
  SortField,
} from "../types/triage";

export interface ToolbarProps {
  filter: FilterQuery;
  viewMode: ViewMode;
  photos: PhotoItem[];
  visibleCount: number;
  burstCount: number;
  selectedCardCount?: number;
  selectedScopeCount?: number;
  busy: boolean;
  aiSettings: AiSettingsView | null;
  onChangeFilter: (patch: Partial<FilterQuery>) => void;
  onChangeViewMode: (mode: ViewMode) => void;
  onImportFolder: (folderPath: string) => void;
  onPickFolder: () => void;
  onExportXmp: () => void;
  onRunAiCulling: (intentPrompt?: string) => void;
  onApplyAiSuggestions: () => void;
  onClearSelection?: () => void;
  onOpenAiSettings: () => void;
}

const COLOR_FILTERS: ColorLabel[] = [
  "red",
  "yellow",
  "green",
  "blue",
  "purple",
];

const PICK_OPTIONS: { value: PickFlag; label: string }[] = [
  { value: "pick", label: "Pick" },
  { value: "reject", label: "Reject" },
  { value: "unflagged", label: "Unflagged" },
];

export const Toolbar: React.FC<ToolbarProps> = ({
  filter,
  viewMode,
  photos,
  visibleCount,
  burstCount,
  selectedCardCount = 0,
  selectedScopeCount = 0,
  busy,
  aiSettings,
  onChangeFilter,
  onChangeViewMode,
  onImportFolder,
  onPickFolder,
  onExportXmp,
  onRunAiCulling,
  onApplyAiSuggestions,
  onClearSelection,
  onOpenAiSettings,
}) => {
  const [folderInput, setFolderInput] = useState("");
  const [intentInput, setIntentInput] = useState("");

  const pickCount = photos.filter((p) => p.asset.pickFlag === "pick").length;
  const rejectCount = photos.filter(
    (p) => p.asset.pickFlag === "reject",
  ).length;
  const aiEvaluatedCount = photos.filter((p) => p.aiEvaluation != null).length;

  const activePickFlags = filter.pickFlags ?? [];
  const activeColorLabels = filter.colorLabels ?? [];
  const activePairStatuses = filter.pairStatuses ?? [];
  const activeHeadAngles = filter.headAngles ?? [];
  const smileFilterActive = (filter.smileQualities ?? []).length > 0;

  const togglePickFilter = (flag: PickFlag) => {
    const exists = activePickFlags.includes(flag);
    const next = exists
      ? activePickFlags.filter((f) => f !== flag)
      : [...activePickFlags, flag];
    onChangeFilter({ pickFlags: next });
  };

  const toggleColorFilter = (color: ColorLabel) => {
    const exists = activeColorLabels.includes(color);
    const next = exists
      ? activeColorLabels.filter((c) => c !== color)
      : [...activeColorLabels, color];
    onChangeFilter({ colorLabels: next });
  };

  const handlePairFilterChange = (value: string) => {
    if (value === "all") {
      onChangeFilter({ pairStatuses: [] });
    } else {
      onChangeFilter({ pairStatuses: [value as PairStatus] });
    }
  };

  const handleHeadAngleChange = (value: string) => {
    if (value === "all") {
      onChangeFilter({ headAngles: [] });
    } else {
      onChangeFilter({ headAngles: [value as HeadAngle] });
    }
  };

  const aiReady = isAiProviderConfigured(aiSettings);
  const hasMultiSelection = selectedCardCount > 1 && selectedScopeCount > 1;

  const minAiSelectValue =
    (filter.minAestheticScore ?? 0) > 0
      ? String(filter.minAestheticScore)
      : filter.onlyAiEvaluated
        ? "reviewed"
        : "all";

  const hasActiveFilters =
    activePickFlags.length > 0 ||
    (filter.minRating ?? 0) > 0 ||
    activeColorLabels.length > 0 ||
    activePairStatuses.length > 0 ||
    activeHeadAngles.length > 0 ||
    Boolean(filter.searchText?.trim()) ||
    Boolean(filter.excludeEyesClosed) ||
    smileFilterActive ||
    Boolean(filter.onlyAiBestInBurst) ||
    Boolean(filter.onlyAiEvaluated) ||
    (filter.minAestheticScore ?? 0) > 0;

  const handleMinAiChange = (value: string) => {
    if (value === "all") {
      onChangeFilter({ minAestheticScore: 0, onlyAiEvaluated: false });
    } else if (value === "reviewed") {
      onChangeFilter({ minAestheticScore: 0, onlyAiEvaluated: true });
    } else {
      onChangeFilter({
        minAestheticScore: Number(value),
        onlyAiEvaluated: true,
      });
    }
  };

  const handleResetFilters = () => {
    onChangeFilter({
      pickFlags: [],
      minRating: 0,
      colorLabels: [],
      pairStatuses: [],
      headAngles: [],
      gazeDirections: [],
      searchText: "",
      excludeEyesClosed: false,
      smileQualities: [],
      onlyAiBestInBurst: false,
      onlyAiEvaluated: false,
      minAestheticScore: 0,
    });
  };

  const handleAiCullClick = () => {
    if (!aiReady) {
      onOpenAiSettings();
      return;
    }
    onRunAiCulling(intentInput.trim() || undefined);
  };

  const handleImportSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    if (folderInput.trim()) {
      onImportFolder(folderInput.trim());
    }
  };

  return (
    <header className="triage-toolbar" data-testid="triage-toolbar">
      <div className="toolbar-row toolbar-primary">
        <div className="brand-group">
          <span className="brand-mark">Triage</span>
          <span className="toolbar-sep" aria-hidden="true" />
          <span className="catalog-summary" data-testid="catalog-summary">
            {visibleCount}/{photos.length} shown · {pickCount} picks ·{" "}
            {rejectCount} rejects · {burstCount} bursts
          </span>
        </div>

        <div className="view-switcher" role="group" aria-label="View mode">
          <button
            type="button"
            className={`btn btn-tab ${viewMode === "grid" ? "is-active" : ""}`}
            onClick={() => onChangeViewMode("grid")}
            aria-pressed={viewMode === "grid"}
          >
            <Grid2x2 size={13} />
            <span>Grid</span>
          </button>
          <button
            type="button"
            className={`btn btn-tab ${viewMode === "compare" ? "is-active" : ""}`}
            onClick={() => onChangeViewMode("compare")}
            aria-pressed={viewMode === "compare"}
          >
            <Columns2 size={13} />
            <span>Compare</span>
          </button>
          <button
            type="button"
            className={`btn btn-tab ${viewMode === "loupe" ? "is-active" : ""}`}
            onClick={() => onChangeViewMode("loupe")}
            aria-pressed={viewMode === "loupe"}
          >
            <Maximize2 size={13} />
            <span>Loupe</span>
          </button>
          <button
            type="button"
            className={`btn btn-tab ${viewMode === "develop" ? "is-active" : ""}`}
            onClick={() => onChangeViewMode("develop")}
            aria-pressed={viewMode === "develop"}
            data-testid="view-mode-develop"
          >
            <Sliders size={13} />
            <span>Develop</span>
          </button>
        </div>

        <span className="toolbar-sep" aria-hidden="true" />

        <form className="import-form" onSubmit={handleImportSubmit}>
          <input
            type="text"
            className="text-input folder-input"
            placeholder="Folder path"
            aria-label="Folder path"
            value={folderInput}
            onChange={(e) => setFolderInput(e.target.value)}
          />
          <button
            type="button"
            className="btn btn-secondary"
            onClick={onPickFolder}
            disabled={busy}
            title="Choose folder"
          >
            <FolderOpen size={13} />
            <span>Browse</span>
          </button>
          <button
            type="submit"
            className="btn btn-primary"
            disabled={busy || folderInput.trim().length === 0}
          >
            Import
          </button>
        </form>

        <span className="toolbar-sep" aria-hidden="true" />

        <button
          type="button"
          className="btn btn-secondary"
          onClick={onExportXmp}
          disabled={busy || photos.length === 0}
          data-testid="toolbar-export-xmp"
        >
          <FileOutput size={13} />
          <span>Export XMP</span>
        </button>

        <button
          type="button"
          className="btn btn-secondary btn-compact"
          onClick={onOpenAiSettings}
          data-testid="toolbar-ai-settings"
          title="Review provider settings (Gemini / Ollama)"
        >
          <span
            className={`ai-status-dot ${aiReady ? "is-ready" : "is-missing"}`}
          />
          <Settings size={13} />
        </button>
      </div>

      <div className="toolbar-row toolbar-filters">
        <div className="filter-group" role="group" aria-label="Pick filter">
          {PICK_OPTIONS.map((opt) => {
            const active = activePickFlags.includes(opt.value);
            return (
              <button
                key={opt.value}
                type="button"
                className={`chip-btn chip-${opt.value} ${active ? "is-active" : ""}`}
                aria-pressed={active}
                onClick={() => togglePickFilter(opt.value)}
              >
                {opt.label}
              </button>
            );
          })}
        </div>

        <label className="filter-label">
          <span>Min ★</span>
          <select
            aria-label="Minimum rating"
            className="select-input"
            value={filter.minRating ?? 0}
            onChange={(e) =>
              onChangeFilter({ minRating: Number(e.target.value) })
            }
          >
            <option value={0}>All (0+)</option>
            <option value={1}>1★+</option>
            <option value={2}>2★+</option>
            <option value={3}>3★+</option>
            <option value={4}>4★+</option>
            <option value={5}>5★</option>
          </select>
        </label>

        <label className="filter-label">
          <span>Min AI</span>
          <select
            aria-label="Minimum AI score"
            data-testid="filter-min-ai-score"
            className="select-input"
            value={minAiSelectValue}
            onChange={(e) => handleMinAiChange(e.target.value)}
          >
            <option value="all">All</option>
            <option value="reviewed">Reviewed</option>
            <option value="5">5.0+</option>
            <option value="6">6.0+</option>
            <option value="7">7.0+</option>
            <option value="8">8.0+</option>
            <option value="9">9.0+</option>
          </select>
        </label>

        <div className="filter-group" role="group" aria-label="Color filter">
          {COLOR_FILTERS.map((color) => {
            const active = activeColorLabels.includes(color);
            return (
              <button
                key={color}
                type="button"
                className={`color-dot-btn dot-${color} ${active ? "is-active" : ""}`}
                aria-label={`Filter ${color}`}
                aria-pressed={active}
                title={`Filter ${color}`}
                onClick={() => toggleColorFilter(color)}
              />
            );
          })}
        </div>

        <span className="toolbar-sep" aria-hidden="true" />

        <label className="filter-label">
          <span>Pair</span>
          <select
            aria-label="Pair status filter"
            className="select-input"
            value={
              activePairStatuses.length === 1 ? activePairStatuses[0] : "all"
            }
            onChange={(e) => handlePairFilterChange(e.target.value)}
          >
            <option value="all">All</option>
            <option value="paired">RAW + Raster</option>
            <option value="rawOnly">RAW only</option>
            <option value="rasterOnly">Raster only</option>
          </select>
        </label>

        <label className="filter-label">
          <span>Angle</span>
          <select
            aria-label="Head angle filter"
            className="select-input"
            value={activeHeadAngles.length === 1 ? activeHeadAngles[0] : "all"}
            onChange={(e) => handleHeadAngleChange(e.target.value)}
          >
            <option value="all">All</option>
            <option value="front">Front</option>
            <option value="threeQuarter">3/4 Angle</option>
            <option value="profile">Profile</option>
          </select>
        </label>

        <div className="search-wrap">
          <Search size={13} className="search-icon" />
          <input
            type="search"
            className="text-input search-input"
            placeholder="Search photos, camera, tags"
            aria-label="Search catalog"
            value={filter.searchText ?? ""}
            onChange={(e) => onChangeFilter({ searchText: e.target.value })}
          />
        </div>

        <div className="filter-group" role="group" aria-label="AI smart filters">
          <button
            type="button"
            className={`chip-btn chip-ai ${filter.excludeEyesClosed ? "is-active" : ""}`}
            aria-pressed={Boolean(filter.excludeEyesClosed)}
            onClick={() =>
              onChangeFilter({
                excludeEyesClosed: !filter.excludeEyesClosed,
              })
            }
            data-testid="filter-no-blinks"
          >
            <EyeOff size={12} />
            <span>No Blinks</span>
          </button>

          <button
            type="button"
            className={`chip-btn chip-ai ${smileFilterActive ? "is-active" : ""}`}
            aria-pressed={smileFilterActive}
            onClick={() =>
              onChangeFilter({
                smileQualities: smileFilterActive ? [] : ["natural", "candid"],
              })
            }
            data-testid="filter-smiling"
          >
            <Smile size={12} />
            <span>Smiling</span>
          </button>

          <button
            type="button"
            className={`chip-btn chip-ai ${filter.onlyAiBestInBurst ? "is-active" : ""}`}
            aria-pressed={Boolean(filter.onlyAiBestInBurst)}
            onClick={() =>
              onChangeFilter({
                onlyAiBestInBurst: !filter.onlyAiBestInBurst,
              })
            }
            data-testid="filter-ai-best"
          >
            <Award size={12} />
            <span>Top Pick</span>
          </button>

          <button
            type="button"
            className={`chip-btn ${filter.onlyBurstRepresentatives ? "is-active" : ""}`}
            aria-pressed={Boolean(filter.onlyBurstRepresentatives)}
            onClick={() =>
              onChangeFilter({
                onlyBurstRepresentatives: !filter.onlyBurstRepresentatives,
              })
            }
            data-testid="toggle-collapse-bursts"
          >
            <Layers size={12} />
            <span>Stacks</span>
          </button>

          {hasActiveFilters && (
            <button
              type="button"
              className="chip-btn"
              onClick={handleResetFilters}
              data-testid="reset-filters-btn"
              title="Clear all active filters"
            >
              Reset
            </button>
          )}
        </div>

        <span className="toolbar-sep" aria-hidden="true" />

        <div className="ai-toolbar-group">
          <input
            type="text"
            className="text-input ai-intent-input"
            placeholder="Culling focus"
            aria-label="AI culling intent"
            value={intentInput}
            onChange={(e) => setIntentInput(e.target.value)}
          />
          <button
            type="button"
            className="btn btn-ai"
            onClick={handleAiCullClick}
            disabled={busy || photos.length === 0}
            data-testid="toolbar-ai-cull"
            title={
              aiReady
                ? hasMultiSelection
                  ? `Run automated review on ${selectedScopeCount} selected photos (${aiSettings?.provider ?? "model"} · ${aiSettings?.model ?? ""})`
                  : `Run automated review (${aiSettings?.provider ?? "model"} · ${aiSettings?.model ?? ""})`
                : "Configure review provider in settings"
            }
          >
            <ScanSearch size={13} />
            <span>
              {hasMultiSelection ? `Auto-Cull (${selectedScopeCount})` : "Auto-Cull"}
            </span>
          </button>
          {hasMultiSelection && onClearSelection && (
            <button
              type="button"
              className="btn btn-secondary selection-clear-btn"
              onClick={onClearSelection}
              disabled={busy}
              data-testid="clear-selection-btn"
              aria-label="Clear selection"
              title="Clear selection (Esc)"
            >
              Clear ({selectedCardCount})
            </button>
          )}
          <button
            type="button"
            className="btn btn-secondary"
            onClick={onApplyAiSuggestions}
            disabled={busy || aiEvaluatedCount === 0}
            data-testid="toolbar-apply-ai"
            title="Apply suggested picks & ratings to unflagged photos"
          >
            <CheckCheck size={13} />
            <span>Apply</span>
          </button>
        </div>

        <div className="sort-group">
          <select
            aria-label="Sort by"
            className="select-input"
            value={filter.sortBy ?? "captureTime"}
            onChange={(e) => {
              const nextSort = e.target.value as SortField;
              const defaultDir: SortDirection =
                nextSort === "aestheticScore" ||
                nextSort === "rating" ||
                nextSort === "sharpness"
                  ? "desc"
                  : "asc";
              onChangeFilter({ sortBy: nextSort, sortDir: defaultDir });
            }}
          >
            <option value="captureTime">Capture Time</option>
            <option value="fileName">File Name</option>
            <option value="sharpness">Sharpness</option>
            <option value="rating">Rating</option>
            <option value="aestheticScore">AI Score</option>
          </select>
          <button
            type="button"
            className="btn btn-secondary btn-compact"
            aria-label="Toggle sort direction"
            onClick={() =>
              onChangeFilter({
                sortDir:
                  (filter.sortDir ?? "asc") === "asc"
                    ? ("desc" as SortDirection)
                    : ("asc" as SortDirection),
              })
            }
          >
            {(filter.sortDir ?? "asc").toUpperCase()}
          </button>
        </div>
      </div>
    </header>
  );
};
