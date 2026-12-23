import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowLeft,
  ChevronLeft,
  ChevronRight,
  ClipboardCopy,
  ClipboardPaste,
  Crop,
  Download,
  FileOutput,
  FolderOpen,
  ImageDown,
  Palette,
  RefreshCw,
  RotateCcw,
  Save,
  Sliders,
  SplitSquareHorizontal,
  SunMedium,
} from "lucide-react";
import {
  HSL_BAND_KEYS,
  createDefaultEditRecipe,
  isIdentityEditRecipe,
  sanitizeEditRecipe,
  type AiMoodProposal,
  type AiMoodResponse,
  type BatchExportJpegReport,
  type BatchExportJpegRequest,
  type BurstGroup,
  type ColorGrading3Way,
  type CurvePoint,
  type EditRecipe,
  type ExportLutReport,
  type ExportLutRequest,
  type ExportTiffReport,
  type ExportTiffRequest,
  type HslBandKey,
  type PhotoItem,
  type ProposeMoodsRequest,
  type SyncLookReport,
  type SyncLookRequest,
  type ToneCurveChannel,
} from "../types/triage";
import {
  WebGLEditorRenderer,
  loadImageForEditor,
  type ActiveRendererBackend,
} from "../rendering/webglEditor";

export interface DevelopViewProps {
  photo: PhotoItem | null;
  photos: PhotoItem[];
  visiblePhotos: PhotoItem[];
  burstGroups: BurstGroup[];
  busy: boolean;
  proposingMoods: boolean;
  copiedRecipe: EditRecipe | null;
  moodResponse: AiMoodResponse | null;
  aiConfigured: boolean;
  resolveImageUrl: (path: string | null) => string | null;
  onSelectPhoto: (photoId: string) => void;
  onExitDevelop: () => void;
  onSaveRecipe: (photoId: string, recipe: EditRecipe) => Promise<PhotoItem | null>;
  onResetRecipe: (photoId: string) => Promise<PhotoItem | null>;
  onProposeMoods: (request: ProposeMoodsRequest) => Promise<AiMoodResponse | null>;
  onCopyRecipe: (recipe: EditRecipe) => void;
  onPasteRecipe: (photoId: string) => Promise<PhotoItem | null>;
  onSyncLook: (request: SyncLookRequest) => Promise<SyncLookReport | null>;
  onExportXmp: (photoId: string) => void;
  onExportCubeLut: (request: ExportLutRequest) => Promise<ExportLutReport | null>;
  onExportTiff16: (request: ExportTiffRequest) => Promise<ExportTiffReport | null>;
  onBatchExportJpeg: (
    request: BatchExportJpegRequest,
  ) => Promise<BatchExportJpegReport | null>;
  onPickFolder: () => Promise<string | null>;
  onOpenAiSettings: () => void;
}

type DevelopSectionTab =
  | "basic"
  | "curve"
  | "hsl"
  | "grading"
  | "effects"
  | "crop"
  | "moods"
  | "syncExport";

const SECTION_TABS: { id: DevelopSectionTab; label: string }[] = [
  { id: "moods", label: "Looks" },
  { id: "basic", label: "Light & WB" },
  { id: "curve", label: "Curve" },
  { id: "hsl", label: "HSL" },
  { id: "grading", label: "3-Way" },
  { id: "effects", label: "Effects" },
  { id: "crop", label: "Crop" },
  { id: "syncExport", label: "Sync & Export" },
];

const HSL_SWATCHES: Record<HslBandKey, string> = {
  red: "#ef4444",
  orange: "#f97316",
  yellow: "#eab308",
  green: "#22c55e",
  aqua: "#06b6d4",
  blue: "#3b82f6",
  purple: "#a855f7",
  magenta: "#ec4899",
};

const CURVE_CHANNELS: { id: ToneCurveChannel; label: string; stroke: string }[] = [
  { id: "rgb", label: "RGB", stroke: "#eef1f5" },
  { id: "red", label: "Red", stroke: "#ef4444" },
  { id: "green", label: "Green", stroke: "#22c55e" },
  { id: "blue", label: "Blue", stroke: "#3b82f6" },
];

const ASPECT_PRESETS: { id: string; label: string; ratio: number | null }[] = [
  { id: "original", label: "Original", ratio: null },
  { id: "1:1", label: "1:1", ratio: 1 },
  { id: "4:5", label: "4:5", ratio: 4 / 5 },
  { id: "3:2", label: "3:2", ratio: 3 / 2 },
  { id: "16:9", label: "16:9", ratio: 16 / 9 },
  { id: "9:16", label: "9:16", ratio: 9 / 16 },
];

interface SliderRowProps {
  label: string;
  value: number;
  min: number;
  max: number;
  step?: number;
  defaultValue?: number;
  unit?: string;
  ariaLabel?: string;
  onChange: (value: number) => void;
}

const SliderRow: React.FC<SliderRowProps> = ({
  label,
  value,
  min,
  max,
  step = 1,
  defaultValue = 0,
  unit = "",
  ariaLabel,
  onChange,
}) => {
  const formatted =
    step < 1
      ? `${value > 0 ? "+" : ""}${value.toFixed(2)}${unit}`
      : `${value > 0 && min < 0 ? "+" : ""}${Math.round(value)}${unit}`;

  return (
    <div className="develop-slider-row">
      <div className="develop-slider-header">
        <button
          type="button"
          className="develop-slider-label-btn"
          title="Click to reset slider"
          onClick={() => onChange(defaultValue)}
        >
          {label}
        </button>
        <span className="develop-slider-value">{formatted}</span>
      </div>
      <input
        type="range"
        className="develop-range"
        aria-label={ariaLabel ?? label}
        min={min}
        max={max}
        step={step}
        value={value}
        onChange={(e) => onChange(Number(e.target.value))}
      />
    </div>
  );
};

interface ToneCurveEditorProps {
  channel: ToneCurveChannel;
  points: CurvePoint[];
  stroke: string;
  onChangePoints: (next: CurvePoint[]) => void;
  onResetChannel: () => void;
}

const ToneCurveEditor: React.FC<ToneCurveEditorProps> = ({
  channel,
  points,
  stroke,
  onChangePoints,
  onResetChannel,
}) => {
  const svgRef = useRef<SVGSVGElement | null>(null);
  const [dragIndex, setDragIndex] = useState<number | null>(null);

  const svgSize = 200;

  const clientToNormalized = (clientX: number, clientY: number): CurvePoint => {
    const svg = svgRef.current;
    if (!svg) {
      return { x: 0.5, y: 0.5 };
    }
    const rect = svg.getBoundingClientRect();
    const w = Math.max(1, rect.width);
    const h = Math.max(1, rect.height);
    const nx = Math.max(0, Math.min(1, (clientX - rect.left) / w));
    const ny = Math.max(0, Math.min(1, 1 - (clientY - rect.top) / h));
    return { x: Number(nx.toFixed(3)), y: Number(ny.toFixed(3)) };
  };

  const handlePointerDownSvg = (e: React.PointerEvent<SVGSVGElement>) => {
    if (
      e.target !== svgRef.current &&
      (e.target as Element).hasAttribute("data-point-idx")
    ) {
      return;
    }
    const pt = clientToNormalized(e.clientX, e.clientY);
    // Check if near an existing point
    const existingIdx = points.findIndex(
      (p) => Math.hypot(p.x - pt.x, p.y - pt.y) < 0.06,
    );
    if (existingIdx !== -1) {
      setDragIndex(existingIdx);
      return;
    }
    const next = [...points, pt].sort((a, b) => a.x - b.x);
    const insertedIdx = next.findIndex(
      (p) => Math.abs(p.x - pt.x) < 1e-4 && Math.abs(p.y - pt.y) < 1e-4,
    );
    onChangePoints(next);
    if (insertedIdx !== -1) {
      setDragIndex(insertedIdx);
    }
  };

  const handlePointerMoveSvg = (e: React.PointerEvent<SVGSVGElement>) => {
    if (dragIndex === null) {
      return;
    }
    const pt = clientToNormalized(e.clientX, e.clientY);
    const next = points.map((p) => ({ ...p }));
    if (dragIndex === 0) {
      next[0] = { x: 0, y: pt.y };
    } else if (dragIndex === next.length - 1) {
      next[next.length - 1] = { x: 1, y: pt.y };
    } else {
      const minX = next[dragIndex - 1].x + 0.02;
      const maxX = next[dragIndex + 1].x - 0.02;
      next[dragIndex] = {
        x: Math.max(minX, Math.min(maxX, pt.x)),
        y: pt.y,
      };
    }
    onChangePoints(next);
  };

  const handlePointerUpSvg = () => {
    setDragIndex(null);
  };

  const polylinePoints = points
    .map((p) => `${(p.x * svgSize).toFixed(1)},${((1 - p.y) * svgSize).toFixed(1)}`)
    .join(" ");

  return (
    <div className="tone-curve-editor" data-testid="tone-curve-editor">
      <svg
        ref={svgRef}
        viewBox={`0 0 ${svgSize} ${svgSize}`}
        className="tone-curve-svg"
        role="img"
        aria-label={`${channel.toUpperCase()} tone curve graph`}
        onPointerDown={handlePointerDownSvg}
        onPointerMove={handlePointerMoveSvg}
        onPointerUp={handlePointerUpSvg}
        onPointerLeave={handlePointerUpSvg}
      >
        {[0.25, 0.5, 0.75].map((t) => (
          <g key={t}>
            <line
              x1={t * svgSize}
              y1={0}
              x2={t * svgSize}
              y2={svgSize}
              stroke="#262b35"
              strokeWidth={1}
            />
            <line
              x1={0}
              y1={t * svgSize}
              x2={svgSize}
              y2={t * svgSize}
              stroke="#262b35"
              strokeWidth={1}
            />
          </g>
        ))}
        <line
          x1={0}
          y1={svgSize}
          x2={svgSize}
          y2={0}
          stroke="#37404f"
          strokeWidth={1}
          strokeDasharray="4 4"
        />
        <polyline
          fill="none"
          stroke={stroke}
          strokeWidth={2}
          points={polylinePoints}
        />
        {points.map((pt, idx) => (
          <circle
            key={`${idx}-${pt.x}`}
            data-point-idx={idx}
            cx={pt.x * svgSize}
            cy={(1 - pt.y) * svgSize}
            r={5}
            fill="#0d0f12"
            stroke={stroke}
            strokeWidth={2}
            className="tone-curve-handle"
            onPointerDown={(e) => {
              e.stopPropagation();
              setDragIndex(idx);
            }}
            onDoubleClick={(e) => {
              e.stopPropagation();
              if (idx > 0 && idx < points.length - 1) {
                onChangePoints(points.filter((_, i) => i !== idx));
              }
            }}
          />
        ))}
      </svg>
      <div className="tone-curve-footer">
        <span className="muted-copy">Click to add, drag to adjust, double-click to remove</span>
        <button
          type="button"
          className="btn btn-secondary btn-sm"
          onClick={onResetChannel}
          data-testid="reset-curve-channel-btn"
        >
          Reset {channel.toUpperCase()}
        </button>
      </div>
    </div>
  );
};

export const DevelopView: React.FC<DevelopViewProps> = ({
  photo,
  photos,
  visiblePhotos,
  burstGroups,
  busy,
  proposingMoods,
  copiedRecipe,
  moodResponse,
  aiConfigured,
  resolveImageUrl,
  onSelectPhoto,
  onExitDevelop,
  onSaveRecipe,
  onResetRecipe,
  onProposeMoods,
  onCopyRecipe,
  onPasteRecipe,
  onSyncLook,
  onExportXmp,
  onExportCubeLut,
  onExportTiff16,
  onBatchExportJpeg,
  onPickFolder,
  onOpenAiSettings,
}) => {
  const [recipe, setRecipe] = useState<EditRecipe>(() =>
    sanitizeEditRecipe(photo?.editRecipe ?? createDefaultEditRecipe()),
  );
  const [dirty, setDirty] = useState(false);
  const [activeTab, setActiveTab] = useState<DevelopSectionTab>("moods");
  const [curveChannel, setCurveChannel] = useState<ToneCurveChannel>("rgb");
  const [activeHslBand, setActiveHslBand] = useState<HslBandKey>("red");
  const [activeWheel, setActiveWheel] = useState<
    "shadows" | "midtones" | "highlights"
  >("midtones");

  const [splitEnabled, setSplitEnabled] = useState(false);
  const [splitRatio, setSplitRatio] = useState(0.5);
  const [draggingSplit, setDraggingSplit] = useState(false);

  const [moodPrompt, setMoodPrompt] = useState("");
  const [syncScope, setSyncScope] = useState<"burst" | "visible" | "all">("burst");
  const [normalizeExposure, setNormalizeExposure] = useState(true);
  const [includeCrop, setIncludeCrop] = useState(false);
  const [syncNotice, setSyncNotice] = useState<string | null>(null);

  const [batchOutDir, setBatchOutDir] = useState("");
  const [batchQuality, setBatchQuality] = useState(92);
  const [batchMaxEdge, setBatchMaxEdge] = useState<string>("");

  const [loadedImage, setLoadedImage] = useState<HTMLImageElement | null>(null);
  const [imageLoadError, setImageLoadError] = useState<string | null>(null);
  const [forceCanvas2D, setForceCanvas2D] = useState(false);
  const [rendererBackend, setRendererBackend] =
    useState<ActiveRendererBackend>("canvas2d");

  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const rendererRef = useRef<WebGLEditorRenderer | null>(null);
  const stageRef = useRef<HTMLDivElement | null>(null);

  const photoId = photo?.asset.id ?? null;
  const savedRecipeJson = useMemo(
    () =>
      JSON.stringify(
        sanitizeEditRecipe(photo?.editRecipe ?? createDefaultEditRecipe()),
      ),
    [photo?.editRecipe],
  );

  // Sync local editor recipe when switching photos or when saved recipe updates
  useEffect(() => {
    setRecipe(
      sanitizeEditRecipe(photo?.editRecipe ?? createDefaultEditRecipe()),
    );
    setDirty(false);
  }, [photoId, savedRecipeJson]);

  // Default sync scope based on whether photo belongs to a burst
  useEffect(() => {
    setSyncNotice(null);
    if (photo?.analysis?.burstGroupId) {
      setSyncScope("burst");
    } else {
      setSyncScope("visible");
    }
  }, [photoId, photo?.analysis?.burstGroupId]);

  const previewUrl = useMemo(() => {
    if (!photo) {
      return null;
    }
    return resolveImageUrl(
      photo.asset.previewPath ??
        photo.asset.thumbPath ??
        photo.asset.rasterPath,
    );
  }, [photo, resolveImageUrl]);

  // Load preview image with crossOrigin="anonymous" before src
  useEffect(() => {
    let cancelled = false;
    setLoadedImage(null);
    setImageLoadError(null);

    if (!previewUrl) {
      return;
    }

    loadImageForEditor(previewUrl)
      .then((img) => {
        if (!cancelled) {
          setLoadedImage(img);
        }
      })
      .catch((err) => {
        if (!cancelled) {
          setImageLoadError(
            err instanceof Error ? err.message : "Unable to load preview",
          );
        }
      });

    return () => {
      cancelled = true;
    };
  }, [previewUrl]);

  // Initialize WebGL2 / Canvas2D renderer on mount or fallback switch
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) {
      return;
    }
    const renderer = new WebGLEditorRenderer(canvas, { forceCanvas2D });
    rendererRef.current = renderer;
    setRendererBackend(renderer.isWebGL2Active() ? "webgl2" : "canvas2d");

    return () => {
      renderer.dispose();
      if (rendererRef.current === renderer) {
        rendererRef.current = null;
      }
    };
  }, [forceCanvas2D, photoId]);

  // Render live frame whenever recipe, split view, or source image updates
  useEffect(() => {
    const renderer = rendererRef.current;
    if (!renderer || !loadedImage) {
      return;
    }
    const frameId = window.requestAnimationFrame(() => {
      const result = renderer.render(
        loadedImage,
        recipe,
        splitEnabled ? splitRatio : null,
      );
      if (result.backend === "previewFallback" && !forceCanvas2D) {
        setForceCanvas2D(true);
        return;
      }
      setRendererBackend(result.backend);
    });
    return () => {
      window.cancelAnimationFrame(frameId);
    };
  }, [forceCanvas2D, loadedImage, recipe, splitEnabled, splitRatio]);

  const updateRecipe = useCallback(
    (updater: (prev: EditRecipe) => EditRecipe) => {
      setRecipe((prev) => sanitizeEditRecipe(updater(prev)));
      setDirty(true);
    },
    [],
  );

  const navPool = visiblePhotos.length > 0 ? visiblePhotos : photos;
  const currentIdx = navPool.findIndex((p) => p.asset.id === photoId);
  const prevPhoto = currentIdx > 0 ? navPool[currentIdx - 1] : null;
  const nextPhoto =
    currentIdx >= 0 && currentIdx + 1 < navPool.length
      ? navPool[currentIdx + 1]
      : null;

  const moodsList: AiMoodProposal[] = useMemo(() => {
    if (moodResponse && moodResponse.photoId === photoId) {
      return moodResponse.moods;
    }
    return photo?.moodProposals ?? [];
  }, [moodResponse, photo?.moodProposals, photoId]);

  const handleApplyMood = async (mood: AiMoodProposal) => {
    if (!photo) {
      return;
    }
    const nextRecipe = sanitizeEditRecipe({
      ...mood.recipe,
      presetName: mood.recipe.presetName ?? mood.name,
      crop: recipe.crop,
    });
    setRecipe(nextRecipe);
    setDirty(false);
    await onSaveRecipe(photo.asset.id, nextRecipe);
  };

  const handleSave = async () => {
    if (!photo) {
      return;
    }
    const saved = await onSaveRecipe(photo.asset.id, recipe);
    if (saved) {
      setDirty(false);
    }
  };

  const handleReset = async () => {
    if (!photo) {
      return;
    }
    const updated = await onResetRecipe(photo.asset.id);
    if (updated) {
      setRecipe(createDefaultEditRecipe());
      setDirty(false);
    }
  };

  const handleSyncLook = async () => {
    if (!photo) {
      return;
    }
    const otherVisibleIds = visiblePhotos
      .filter((p) => p.asset.id !== photo.asset.id)
      .map((p) => p.asset.id);
    if (syncScope === "visible" && otherVisibleIds.length === 0) {
      setSyncNotice("No other visible photos to sync to.");
      return;
    }
    setSyncNotice(null);
    if (dirty) {
      await onSaveRecipe(photo.asset.id, recipe);
      setDirty(false);
    }
    const burstGroupId =
      syncScope === "burst"
        ? (photo.analysis?.burstGroupId ?? undefined)
        : undefined;
    const targetPhotoIds =
      syncScope === "visible" ? otherVisibleIds : undefined;

    await onSyncLook({
      sourcePhotoId: photo.asset.id,
      burstGroupId,
      targetPhotoIds,
      normalizeExposure,
      includeCrop,
    });
  };

  const handleAspectPreset = (presetId: string, ratio: number | null) => {
    if (ratio === null) {
      updateRecipe((prev) => ({
        ...prev,
        crop: {
          ...prev.crop,
          top: 0,
          left: 0,
          bottom: 1,
          right: 1,
          aspectRatio: presetId === "original" ? null : presetId,
        },
      }));
      return;
    }
    const srcW = photo?.asset.width ?? loadedImage?.naturalWidth ?? 3;
    const srcH = photo?.asset.height ?? loadedImage?.naturalHeight ?? 2;
    const srcAspect = srcW / Math.max(1, srcH);

    let cropW = 1;
    let cropH = 1;
    if (ratio < srcAspect) {
      cropW = ratio / srcAspect;
    } else {
      cropH = srcAspect / ratio;
    }
    const left = (1 - cropW) / 2;
    const top = (1 - cropH) / 2;
    updateRecipe((prev) => ({
      ...prev,
      crop: {
        ...prev.crop,
        left,
        right: left + cropW,
        top,
        bottom: top + cropH,
        aspectRatio: presetId,
      },
    }));
  };

  const handleSplitPointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!draggingSplit || !stageRef.current) {
      return;
    }
    const rect = stageRef.current.getBoundingClientRect();
    const ratio = (e.clientX - rect.left) / Math.max(1, rect.width);
    setSplitRatio(Math.max(0.05, Math.min(0.95, ratio)));
  };

  if (!photo) {
    return (
      <div className="develop-empty" data-testid="develop-empty">
        <p className="empty-title">No photo selected for Develop</p>
        <p className="empty-subtitle">
          Select a photo in Grid or Loupe to adjust tone, color, and looks.
        </p>
        <button
          type="button"
          className="btn btn-secondary"
          onClick={onExitDevelop}
        >
          Back to Grid
        </button>
      </div>
    );
  }

  const activeBurst = photo.analysis?.burstGroupId
    ? burstGroups.find((b) => b.id === photo.analysis?.burstGroupId)
    : null;
  const activeWheelValue = recipe.colorGrading[activeWheel];
  const currentBand = recipe.hsl[activeHslBand];
  const currentCurveChannelMeta =
    CURVE_CHANNELS.find((c) => c.id === curveChannel) ?? CURVE_CHANNELS[0];

  return (
    <div className="develop-view" data-testid="develop-view">
      <div className="subview-bar develop-topbar">
        <div className="loupe-title-group">
          <button
            type="button"
            className="btn btn-secondary btn-sm"
            onClick={onExitDevelop}
          >
            <ArrowLeft size={14} />
            <span>Back to Grid (Esc)</span>
          </button>
          <button
            type="button"
            className="btn btn-secondary btn-compact"
            disabled={!prevPhoto}
            aria-label="Previous photo"
            onClick={() => prevPhoto && onSelectPhoto(prevPhoto.asset.id)}
          >
            <ChevronLeft size={14} />
          </button>
          <button
            type="button"
            className="btn btn-secondary btn-compact"
            disabled={!nextPhoto}
            aria-label="Next photo"
            onClick={() => nextPhoto && onSelectPhoto(nextPhoto.asset.id)}
          >
            <ChevronRight size={14} />
          </button>
          <strong>{photo.asset.fileName}</strong>
          {recipe.presetName && (
            <span className="pair-badge">{recipe.presetName}</span>
          )}
          {!isIdentityEditRecipe(recipe) && (
            <span className="badge-ok" data-testid="develop-edited-badge">
              {dirty ? "Modified" : "Edited"}
            </span>
          )}
          <span
            className="muted-copy"
            data-testid="develop-renderer-badge"
          >
            Engine: {rendererBackend === "webgl2" ? "WebGL2" : "Canvas 2D"}
          </span>
        </div>

        <div className="subview-controls">
          <button
            type="button"
            className={`btn btn-sm ${splitEnabled ? "btn-tab is-active" : "btn-secondary"}`}
            aria-pressed={splitEnabled}
            onClick={() => setSplitEnabled((prev) => !prev)}
            data-testid="develop-split-toggle"
          >
            <SplitSquareHorizontal size={14} />
            <span>Before / After</span>
          </button>
          {splitEnabled && (
            <label className="zoom-slider-label">
              <span>Split</span>
              <input
                type="range"
                min={5}
                max={95}
                value={Math.round(splitRatio * 100)}
                aria-label="Before/After split ratio"
                onChange={(e) => setSplitRatio(Number(e.target.value) / 100)}
              />
              <span>{Math.round(splitRatio * 100)}%</span>
            </label>
          )}
          <button
            type="button"
            className="btn btn-secondary btn-sm"
            onClick={() => onCopyRecipe(recipe)}
            data-testid="develop-copy-look"
          >
            <ClipboardCopy size={13} />
            <span>Copy</span>
          </button>
          <button
            type="button"
            className="btn btn-secondary btn-sm"
            disabled={!copiedRecipe || busy}
            onClick={() => void onPasteRecipe(photo.asset.id)}
            data-testid="develop-paste-look"
          >
            <ClipboardPaste size={13} />
            <span>Paste</span>
          </button>
          <button
            type="button"
            className="btn btn-secondary btn-sm"
            disabled={busy}
            onClick={() => void handleReset()}
            data-testid="develop-reset-recipe"
          >
            <RotateCcw size={13} />
            <span>Reset</span>
          </button>
          <button
            type="button"
            className="btn btn-primary btn-sm"
            disabled={busy}
            onClick={() => void handleSave()}
            data-testid="develop-save-recipe"
          >
            <Save size={13} />
            <span>Save</span>
          </button>
        </div>
      </div>

      <div className="develop-body">
        <div
          ref={stageRef}
          className="develop-stage"
          data-testid="develop-stage"
          onPointerMove={handleSplitPointerMove}
          onPointerUp={() => setDraggingSplit(false)}
          onPointerLeave={() => setDraggingSplit(false)}
        >
          {photo.asset.previewStatus === "missingCodec" ? (
            <div className="missing-codec-placeholder">
              <strong>HEIC Preview Unavailable</strong>
              <span>{photo.asset.previewNote ?? "Missing system codec"}</span>
            </div>
          ) : imageLoadError ? (
            <div className="thumb-fallback">
              <span>{imageLoadError}</span>
            </div>
          ) : (
            <div className="develop-canvas-wrap">
              <canvas
                key={`${photo.asset.id}-${forceCanvas2D ? "2d" : "gl"}`}
                ref={canvasRef}
                className="develop-canvas"
                data-testid="develop-canvas"
                data-renderer={rendererBackend}
                data-split-enabled={splitEnabled ? "true" : "false"}
                data-split-ratio={splitEnabled ? splitRatio.toFixed(2) : "off"}
              />
              {splitEnabled && (
                <>
                  <div
                    className="develop-split-divider"
                    style={{ left: `${splitRatio * 100}%` }}
                    onPointerDown={() => setDraggingSplit(true)}
                    data-testid="develop-split-divider"
                  >
                    <span className="split-pill split-pill-before">Before</span>
                    <span className="split-pill split-pill-after">After</span>
                  </div>
                </>
              )}
            </div>
          )}
        </div>

        <aside className="develop-controls-pane" data-testid="develop-controls">
          <div className="develop-section-tabs" role="tablist">
            {SECTION_TABS.map((tab) => (
              <button
                key={tab.id}
                type="button"
                role="tab"
                aria-selected={activeTab === tab.id}
                className={`chip-btn ${activeTab === tab.id ? "is-active" : ""}`}
                onClick={() => setActiveTab(tab.id)}
                data-testid={`develop-tab-${tab.id}`}
              >
                {tab.label}
              </button>
            ))}
          </div>

          <div className="develop-panel-scroll">
            {activeTab === "moods" && (
              <div className="develop-panel" data-testid="develop-panel-moods">
                <div className="develop-panel-header">
                  <span className="section-label">Look Proposals</span>
                  {!aiConfigured && (
                    <button
                      type="button"
                      className="btn btn-secondary btn-sm"
                      onClick={onOpenAiSettings}
                    >
                      Provider Settings
                    </button>
                  )}
                </div>

                <div className="mood-prompt-box">
                  <input
                    type="text"
                    className="text-input"
                    placeholder="Warm film, low contrast, soft highlights"
                    aria-label="Mood suggestion prompt"
                    value={moodPrompt}
                    onChange={(e) => setMoodPrompt(e.target.value)}
                  />
                  <div className="mood-action-row">
                    <button
                      type="button"
                      className="btn btn-ai btn-sm"
                      disabled={proposingMoods || busy}
                      onClick={() =>
                        void onProposeMoods({
                          photoId: photo.asset.id,
                          moodPrompt: moodPrompt.trim() || undefined,
                          forceRefresh: moodsList.length > 0,
                        })
                      }
                      data-testid="develop-propose-moods"
                    >
                      <Palette size={13} />
                      <span>
                        {proposingMoods
                          ? "Generating…"
                          : moodsList.length > 0
                            ? "Regenerate Looks"
                            : "Suggest Looks"}
                      </span>
                    </button>
                    {moodsList.length > 0 && (
                      <button
                        type="button"
                        className="btn btn-secondary btn-sm"
                        disabled={proposingMoods || busy}
                        onClick={() =>
                          void onProposeMoods({
                            photoId: photo.asset.id,
                            moodPrompt: moodPrompt.trim() || undefined,
                            forceRefresh: true,
                          })
                        }
                        title="Force regenerate moods"
                      >
                        <RefreshCw size={13} />
                      </button>
                    )}
                  </div>
                </div>

                {moodsList.length === 0 ? (
                  <p className="muted-copy">
                    Click <strong>Suggest Moods</strong> to inspect lighting and
                    propose 3–4 editable color recipes.
                  </p>
                ) : (
                  <div className="mood-card-list" data-testid="mood-card-list">
                    {moodsList.map((mood) => {
                      const isActive =
                        recipe.presetName === mood.name ||
                        recipe.presetName === mood.recipe.presetName;
                      return (
                        <button
                          key={mood.id}
                          type="button"
                          className={`mood-card ${isActive ? "is-active" : ""}`}
                          onClick={() => void handleApplyMood(mood)}
                          data-testid={`mood-card-${mood.id}`}
                        >
                          <div className="mood-card-title">
                            <strong>{mood.name}</strong>
                            <span className="mood-card-ev">
                              {mood.recipe.exposure >= 0 ? "+" : ""}
                              {mood.recipe.exposure.toFixed(2)} EV
                            </span>
                          </div>
                          <p className="mood-card-desc">{mood.description}</p>
                        </button>
                      );
                    })}
                  </div>
                )}
              </div>
            )}

            {activeTab === "basic" && (
              <div className="develop-panel" data-testid="develop-panel-basic">
                <span className="section-label">
                  <SunMedium size={12} /> White Balance &amp; Light
                </span>
                <SliderRow
                  label="Temp"
                  value={recipe.temp}
                  min={-100}
                  max={100}
                  onChange={(v) => updateRecipe((r) => ({ ...r, temp: v }))}
                />
                <SliderRow
                  label="Tint"
                  value={recipe.tint}
                  min={-100}
                  max={100}
                  onChange={(v) => updateRecipe((r) => ({ ...r, tint: v }))}
                />
                <SliderRow
                  label="Exposure"
                  value={recipe.exposure}
                  min={-5}
                  max={5}
                  step={0.05}
                  unit=" EV"
                  onChange={(v) => updateRecipe((r) => ({ ...r, exposure: v }))}
                />
                <SliderRow
                  label="Contrast"
                  value={recipe.contrast}
                  min={-100}
                  max={100}
                  onChange={(v) => updateRecipe((r) => ({ ...r, contrast: v }))}
                />
                <SliderRow
                  label="Highlights"
                  value={recipe.highlights}
                  min={-100}
                  max={100}
                  onChange={(v) =>
                    updateRecipe((r) => ({ ...r, highlights: v }))
                  }
                />
                <SliderRow
                  label="Shadows"
                  value={recipe.shadows}
                  min={-100}
                  max={100}
                  onChange={(v) => updateRecipe((r) => ({ ...r, shadows: v }))}
                />
                <SliderRow
                  label="Whites"
                  value={recipe.whites}
                  min={-100}
                  max={100}
                  onChange={(v) => updateRecipe((r) => ({ ...r, whites: v }))}
                />
                <SliderRow
                  label="Blacks"
                  value={recipe.blacks}
                  min={-100}
                  max={100}
                  onChange={(v) => updateRecipe((r) => ({ ...r, blacks: v }))}
                />
                <SliderRow
                  label="Vibrance"
                  value={recipe.vibrance}
                  min={-100}
                  max={100}
                  onChange={(v) => updateRecipe((r) => ({ ...r, vibrance: v }))}
                />
                <SliderRow
                  label="Saturation"
                  value={recipe.saturation}
                  min={-100}
                  max={100}
                  onChange={(v) =>
                    updateRecipe((r) => ({ ...r, saturation: v }))
                  }
                />
              </div>
            )}

            {activeTab === "curve" && (
              <div className="develop-panel" data-testid="develop-panel-curve">
                <span className="section-label">
                  <Sliders size={12} /> Parametric &amp; Point Tone Curve
                </span>
                <div className="filter-group">
                  {CURVE_CHANNELS.map((ch) => (
                    <button
                      key={ch.id}
                      type="button"
                      className={`chip-btn ${curveChannel === ch.id ? "is-active" : ""}`}
                      onClick={() => setCurveChannel(ch.id)}
                    >
                      {ch.label}
                    </button>
                  ))}
                </div>
                <ToneCurveEditor
                  channel={curveChannel}
                  points={recipe.toneCurve[curveChannel]}
                  stroke={currentCurveChannelMeta.stroke}
                  onChangePoints={(nextPts) =>
                    updateRecipe((r) => ({
                      ...r,
                      toneCurve: {
                        ...r.toneCurve,
                        [curveChannel]: nextPts,
                      },
                    }))
                  }
                  onResetChannel={() =>
                    updateRecipe((r) => ({
                      ...r,
                      toneCurve: {
                        ...r.toneCurve,
                        [curveChannel]: [
                          { x: 0, y: 0 },
                          { x: 1, y: 1 },
                        ],
                      },
                    }))
                  }
                />
              </div>
            )}

            {activeTab === "hsl" && (
              <div className="develop-panel" data-testid="develop-panel-hsl">
                <span className="section-label">
                  <Palette size={12} /> 8-Band HSL
                </span>
                <div className="hsl-band-grid">
                  {HSL_BAND_KEYS.map((bandKey) => (
                    <button
                      key={bandKey}
                      type="button"
                      className={`chip-btn ${activeHslBand === bandKey ? "is-active" : ""}`}
                      onClick={() => setActiveHslBand(bandKey)}
                    >
                      <span
                        className="label-dot"
                        style={{ backgroundColor: HSL_SWATCHES[bandKey] }}
                      />
                      <span>{bandKey}</span>
                    </button>
                  ))}
                </div>
                <SliderRow
                  label={`${activeHslBand} Hue`}
                  value={currentBand.hue}
                  min={-100}
                  max={100}
                  onChange={(v) =>
                    updateRecipe((r) => ({
                      ...r,
                      hsl: {
                        ...r.hsl,
                        [activeHslBand]: { ...r.hsl[activeHslBand], hue: v },
                      },
                    }))
                  }
                />
                <SliderRow
                  label={`${activeHslBand} Saturation`}
                  value={currentBand.saturation}
                  min={-100}
                  max={100}
                  onChange={(v) =>
                    updateRecipe((r) => ({
                      ...r,
                      hsl: {
                        ...r.hsl,
                        [activeHslBand]: {
                          ...r.hsl[activeHslBand],
                          saturation: v,
                        },
                      },
                    }))
                  }
                />
                <SliderRow
                  label={`${activeHslBand} Luminance`}
                  value={currentBand.luminance}
                  min={-100}
                  max={100}
                  onChange={(v) =>
                    updateRecipe((r) => ({
                      ...r,
                      hsl: {
                        ...r.hsl,
                        [activeHslBand]: {
                          ...r.hsl[activeHslBand],
                          luminance: v,
                        },
                      },
                    }))
                  }
                />
              </div>
            )}

            {activeTab === "grading" && (
              <div className="develop-panel" data-testid="develop-panel-grading">
                <span className="section-label">3-Way Color Grading</span>
                <div className="filter-group">
                  {(["shadows", "midtones", "highlights"] as const).map((w) => (
                    <button
                      key={w}
                      type="button"
                      className={`chip-btn ${activeWheel === w ? "is-active" : ""}`}
                      onClick={() => setActiveWheel(w)}
                    >
                      {w}
                    </button>
                  ))}
                </div>
                <SliderRow
                  label={`${activeWheel} Hue`}
                  value={activeWheelValue.hue}
                  min={0}
                  max={360}
                  unit="°"
                  onChange={(v) =>
                    updateRecipe((r) => ({
                      ...r,
                      colorGrading: {
                        ...r.colorGrading,
                        [activeWheel]: {
                          ...r.colorGrading[activeWheel],
                          hue: v,
                        },
                      } as ColorGrading3Way,
                    }))
                  }
                />
                <SliderRow
                  label={`${activeWheel} Saturation`}
                  value={activeWheelValue.saturation}
                  min={0}
                  max={100}
                  onChange={(v) =>
                    updateRecipe((r) => ({
                      ...r,
                      colorGrading: {
                        ...r.colorGrading,
                        [activeWheel]: {
                          ...r.colorGrading[activeWheel],
                          saturation: v,
                        },
                      } as ColorGrading3Way,
                    }))
                  }
                />
                <SliderRow
                  label={`${activeWheel} Luminance`}
                  value={activeWheelValue.luminance}
                  min={-100}
                  max={100}
                  onChange={(v) =>
                    updateRecipe((r) => ({
                      ...r,
                      colorGrading: {
                        ...r.colorGrading,
                        [activeWheel]: {
                          ...r.colorGrading[activeWheel],
                          luminance: v,
                        },
                      } as ColorGrading3Way,
                    }))
                  }
                />
                <SliderRow
                  label="Blending"
                  value={recipe.colorGrading.blending}
                  min={0}
                  max={100}
                  defaultValue={50}
                  onChange={(v) =>
                    updateRecipe((r) => ({
                      ...r,
                      colorGrading: { ...r.colorGrading, blending: v },
                    }))
                  }
                />
                <SliderRow
                  label="Balance"
                  value={recipe.colorGrading.balance}
                  min={-100}
                  max={100}
                  onChange={(v) =>
                    updateRecipe((r) => ({
                      ...r,
                      colorGrading: { ...r.colorGrading, balance: v },
                    }))
                  }
                />
              </div>
            )}

            {activeTab === "effects" && (
              <div className="develop-panel" data-testid="develop-panel-effects">
                <span className="section-label">Post-Crop Vignette</span>
                <SliderRow
                  label="Vignette Amount"
                  value={recipe.vignette.amount}
                  min={-100}
                  max={100}
                  onChange={(v) =>
                    updateRecipe((r) => ({
                      ...r,
                      vignette: { ...r.vignette, amount: v },
                    }))
                  }
                />
                <SliderRow
                  label="Vignette Midpoint"
                  value={recipe.vignette.midpoint}
                  min={0}
                  max={100}
                  defaultValue={50}
                  onChange={(v) =>
                    updateRecipe((r) => ({
                      ...r,
                      vignette: { ...r.vignette, midpoint: v },
                    }))
                  }
                />
                <SliderRow
                  label="Vignette Feather"
                  value={recipe.vignette.feather}
                  min={0}
                  max={100}
                  defaultValue={50}
                  onChange={(v) =>
                    updateRecipe((r) => ({
                      ...r,
                      vignette: { ...r.vignette, feather: v },
                    }))
                  }
                />

                <span className="section-label">Film Grain</span>
                <SliderRow
                  label="Grain Amount"
                  value={recipe.grain.amount}
                  min={0}
                  max={100}
                  onChange={(v) =>
                    updateRecipe((r) => ({
                      ...r,
                      grain: { ...r.grain, amount: v },
                    }))
                  }
                />
                <SliderRow
                  label="Grain Size"
                  value={recipe.grain.size}
                  min={0}
                  max={100}
                  defaultValue={25}
                  onChange={(v) =>
                    updateRecipe((r) => ({
                      ...r,
                      grain: { ...r.grain, size: v },
                    }))
                  }
                />
                <SliderRow
                  label="Grain Roughness"
                  value={recipe.grain.roughness}
                  min={0}
                  max={100}
                  defaultValue={50}
                  onChange={(v) =>
                    updateRecipe((r) => ({
                      ...r,
                      grain: { ...r.grain, roughness: v },
                    }))
                  }
                />
              </div>
            )}

            {activeTab === "crop" && (
              <div className="develop-panel" data-testid="develop-panel-crop">
                <span className="section-label">
                  <Crop size={12} /> Crop &amp; Straighten
                </span>
                <div className="filter-group">
                  {ASPECT_PRESETS.map((preset) => (
                    <button
                      key={preset.id}
                      type="button"
                      className={`chip-btn ${recipe.crop.aspectRatio === preset.id || (preset.id === "original" && !recipe.crop.aspectRatio) ? "is-active" : ""}`}
                      onClick={() => handleAspectPreset(preset.id, preset.ratio)}
                    >
                      {preset.label}
                    </button>
                  ))}
                </div>
                <SliderRow
                  label="Straighten Angle"
                  value={recipe.crop.angle}
                  min={-45}
                  max={45}
                  step={0.5}
                  unit="°"
                  onChange={(v) =>
                    updateRecipe((r) => ({
                      ...r,
                      crop: { ...r.crop, angle: v },
                    }))
                  }
                />
                <SliderRow
                  label="Crop Top"
                  value={recipe.crop.top}
                  min={0}
                  max={0.9}
                  step={0.01}
                  onChange={(v) =>
                    updateRecipe((r) => ({
                      ...r,
                      crop: { ...r.crop, top: v },
                    }))
                  }
                />
                <SliderRow
                  label="Crop Left"
                  value={recipe.crop.left}
                  min={0}
                  max={0.9}
                  step={0.01}
                  onChange={(v) =>
                    updateRecipe((r) => ({
                      ...r,
                      crop: { ...r.crop, left: v },
                    }))
                  }
                />
                <SliderRow
                  label="Crop Bottom"
                  value={recipe.crop.bottom}
                  min={0.1}
                  max={1}
                  step={0.01}
                  defaultValue={1}
                  onChange={(v) =>
                    updateRecipe((r) => ({
                      ...r,
                      crop: { ...r.crop, bottom: v },
                    }))
                  }
                />
                <SliderRow
                  label="Crop Right"
                  value={recipe.crop.right}
                  min={0.1}
                  max={1}
                  step={0.01}
                  defaultValue={1}
                  onChange={(v) =>
                    updateRecipe((r) => ({
                      ...r,
                      crop: { ...r.crop, right: v },
                    }))
                  }
                />
                <button
                  type="button"
                  className="btn btn-secondary btn-sm btn-full"
                  onClick={() =>
                    updateRecipe((r) => ({
                      ...r,
                      crop: createDefaultEditRecipe().crop,
                    }))
                  }
                >
                  Reset Crop &amp; Straighten
                </button>
              </div>
            )}

            {activeTab === "syncExport" && (
              <div
                className="develop-panel"
                data-testid="develop-panel-sync-export"
              >
                <span className="section-label">Look Sync</span>
                <label className="form-field">
                  <span>Target Scope</span>
                  <select
                    className="select-input"
                    aria-label="Look sync scope"
                    value={syncScope}
                    onChange={(e) => {
                      setSyncNotice(null);
                      setSyncScope(
                        e.target.value as "burst" | "visible" | "all",
                      );
                    }}
                  >
                    {activeBurst && (
                      <option value="burst">
                        Current Burst ({activeBurst.count} photos)
                      </option>
                    )}
                    <option value="visible">
                      Visible Shoot ({visiblePhotos.length} photos)
                    </option>
                    <option value="all">
                      Entire Catalog ({photos.length} photos)
                    </option>
                  </select>
                </label>

                <label className="checkbox-field">
                  <input
                    type="checkbox"
                    checked={normalizeExposure}
                    onChange={(e) => setNormalizeExposure(e.target.checked)}
                  />
                  <span>Per-photo auto-exposure normalization</span>
                </label>

                <label className="checkbox-field">
                  <input
                    type="checkbox"
                    checked={includeCrop}
                    onChange={(e) => setIncludeCrop(e.target.checked)}
                  />
                  <span>Include crop &amp; straighten</span>
                </label>

                <button
                  type="button"
                  className="btn btn-ai btn-sm btn-full"
                  disabled={busy}
                  onClick={() => void handleSyncLook()}
                  data-testid="develop-sync-look"
                >
                  <ClipboardCopy size={13} />
                  <span>Sync Look to Target Photos</span>
                </button>
                {syncNotice && (
                  <p className="muted-copy" data-testid="develop-sync-notice">
                    {syncNotice}
                  </p>
                )}

                <hr className="develop-divider" />

                <span className="section-label">Pro Handoff &amp; Export</span>
                <div className="develop-export-stack">
                  <button
                    type="button"
                    className="btn btn-accent btn-sm btn-full"
                    disabled={busy}
                    onClick={() => onExportXmp(photo.asset.id)}
                    data-testid="develop-export-xmp"
                  >
                    <FileOutput size={14} />
                    <span>Export Full crs: XMP</span>
                  </button>
                  <button
                    type="button"
                    className="btn btn-secondary btn-sm btn-full"
                    disabled={busy}
                    onClick={() =>
                      void onExportCubeLut({ photoId: photo.asset.id })
                    }
                    data-testid="develop-export-lut"
                  >
                    <Download size={14} />
                    <span>Export 33³ .cube 3D LUT</span>
                  </button>
                  <button
                    type="button"
                    className="btn btn-secondary btn-sm btn-full"
                    disabled={busy}
                    onClick={() =>
                      void onExportTiff16({ photoIds: [photo.asset.id] })
                    }
                    data-testid="develop-export-tiff"
                  >
                    <ImageDown size={14} />
                    <span>Export 16-bit TIFF (Base Corrected)</span>
                  </button>
                </div>

                <hr className="develop-divider" />

                <span className="section-label">Direct Batch JPEG Export</span>
                <div className="batch-export-box">
                  <div className="key-input-wrap">
                    <input
                      type="text"
                      className="text-input key-input"
                      placeholder="Output folder path..."
                      aria-label="Batch JPEG output folder"
                      value={batchOutDir}
                      onChange={(e) => setBatchOutDir(e.target.value)}
                    />
                    <button
                      type="button"
                      className="btn btn-secondary btn-compact"
                      title="Pick output folder"
                      onClick={async () => {
                        const picked = await onPickFolder();
                        if (picked) {
                          setBatchOutDir(picked);
                        }
                      }}
                    >
                      <FolderOpen size={14} />
                    </button>
                  </div>
                  <SliderRow
                    label="JPEG Quality"
                    value={batchQuality}
                    min={60}
                    max={100}
                    defaultValue={92}
                    unit="%"
                    onChange={setBatchQuality}
                  />
                  <label className="form-field">
                    <span>Max Long Edge (px, optional)</span>
                    <input
                      type="number"
                      className="text-input"
                      placeholder="Full resolution"
                      min={256}
                      max={12000}
                      value={batchMaxEdge}
                      onChange={(e) => setBatchMaxEdge(e.target.value)}
                    />
                  </label>
                  <button
                    type="button"
                    className="btn btn-primary btn-sm btn-full"
                    disabled={busy || batchOutDir.trim().length === 0}
                    onClick={() =>
                      void onBatchExportJpeg({
                        photoIds: visiblePhotos.map((p) => p.asset.id),
                        outputDir: batchOutDir.trim(),
                        quality: batchQuality,
                        maxEdge:
                          batchMaxEdge.trim() && Number(batchMaxEdge) > 0
                            ? Number(batchMaxEdge)
                            : undefined,
                      })
                    }
                    data-testid="develop-batch-jpeg"
                  >
                    <ImageDown size={14} />
                    <span>
                      Batch Export {visiblePhotos.length} Baked JPEG(s)
                    </span>
                  </button>
                </div>
              </div>
            )}
          </div>
        </aside>
      </div>
    </div>
  );
};
