import React from "react";
import { Check, EyeOff, FileOutput, Flag, Layers, ScanSearch, Star, X } from "lucide-react";
import type { ColorLabel, PhotoItem, PickFlag } from "../types/triage";
import { formatPairBadge } from "./PhotoGrid";

export interface InspectorPanelProps {
  photo: PhotoItem | null;
  busy: boolean;
  aiConfigured?: boolean;
  onSetPickFlag: (photoId: string, pickFlag: PickFlag) => void;
  onSetRating: (photoId: string, rating: number) => void;
  onSetColorLabel: (photoId: string, colorLabel: ColorLabel) => void;
  onExportSelectedXmp: (photoId: string) => void;
  onExportAllXmp: () => void;
  onAnalyzePhoto?: (photoId: string) => void;
  onAnalyzeBurst?: (burstGroupId: string) => void;
  onAcceptAiSuggestion?: (photoId: string) => void;
  onSelectAiTag?: (tag: string) => void;
}

const COLOR_OPTIONS: ColorLabel[] = [
  "none",
  "red",
  "yellow",
  "green",
  "blue",
  "purple",
];

function formatBytes(bytes: number): string {
  if (bytes < 1024) {
    return `${bytes} B`;
  }
  if (bytes < 1024 * 1024) {
    return `${(bytes / 1024).toFixed(1)} KB`;
  }
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

export const InspectorPanel: React.FC<InspectorPanelProps> = ({
  photo,
  busy,
  aiConfigured = false,
  onSetPickFlag,
  onSetRating,
  onSetColorLabel,
  onExportSelectedXmp,
  onExportAllXmp,
  onAnalyzePhoto,
  onAnalyzeBurst,
  onAcceptAiSuggestion,
  onSelectAiTag,
}) => {
  if (!photo) {
    return (
      <aside className="inspector-panel" data-testid="inspector-panel">
        <div className="inspector-empty">
          <p className="inspector-heading">Inspector</p>
          <p className="muted-copy">Select a photo to inspect metadata and culling controls.</p>
          <button
            type="button"
            className="btn btn-secondary btn-full"
            onClick={onExportAllXmp}
            disabled={busy}
          >
            <FileOutput size={15} />
            <span>Export Catalog XMP</span>
          </button>
        </div>
      </aside>
    );
  }

  const { asset, analysis, aiEvaluation } = photo;

  return (
    <aside className="inspector-panel" data-testid="inspector-panel">
      <div className="inspector-section">
        <h2 className="inspector-heading">{asset.fileName}</h2>
        <div className="inspector-subline">
          <span className="pair-badge">{formatPairBadge(asset) || asset.pairStatus}</span>
          <span className="muted-copy">{asset.pairStatus}</span>
        </div>
      </div>

      <div className="inspector-section">
        <span className="section-label">Pick Flag</span>
        <div className="culling-btn-row">
          <button
            type="button"
            className={`btn btn-sm ${asset.pickFlag === "pick" ? "btn-pick-active" : "btn-secondary"}`}
            onClick={() =>
              onSetPickFlag(
                asset.id,
                asset.pickFlag === "pick" ? "unflagged" : "pick",
              )
            }
          >
            <Check size={14} /> Pick (P)
          </button>
          <button
            type="button"
            className={`btn btn-sm ${asset.pickFlag === "unflagged" ? "btn-accent" : "btn-secondary"}`}
            onClick={() => onSetPickFlag(asset.id, "unflagged")}
          >
            <Flag size={14} /> Unflag
          </button>
          <button
            type="button"
            className={`btn btn-sm ${asset.pickFlag === "reject" ? "btn-reject-active" : "btn-secondary"}`}
            onClick={() =>
              onSetPickFlag(
                asset.id,
                asset.pickFlag === "reject" ? "unflagged" : "reject",
              )
            }
          >
            <X size={14} /> Reject (X)
          </button>
        </div>
      </div>

      <div className="inspector-section">
        <span className="section-label">Rating (0–5)</span>
        <div className="rating-btn-row">
          {[0, 1, 2, 3, 4, 5].map((value) => (
            <button
              key={value}
              type="button"
              className={`btn btn-sm ${asset.rating === value ? "btn-star-active" : "btn-secondary"}`}
              aria-label={`Set rating ${value}`}
              onClick={() => onSetRating(asset.id, value)}
            >
              {value === 0 ? "0" : <><Star size={12} /> {value}</>}
            </button>
          ))}
        </div>
      </div>

      <div className="inspector-section">
        <span className="section-label">Color Label</span>
        <div className="color-btn-row">
          {COLOR_OPTIONS.map((color) => (
            <button
              key={color}
              type="button"
              className={`color-choice-btn dot-${color} ${asset.colorLabel === color ? "is-active" : ""}`}
              aria-label={`Label ${color}`}
              aria-pressed={asset.colorLabel === color}
              onClick={() => onSetColorLabel(asset.id, color)}
            >
              {color === "none" ? "None" : ""}
            </button>
          ))}
        </div>
      </div>

      <div className="inspector-section">
        <span className="section-label">EXIF &amp; Capture</span>
        <dl className="meta-grid">
          <dt>Camera</dt>
          <dd>{[asset.cameraMake, asset.cameraModel].filter(Boolean).join(" ") || "—"}</dd>
          <dt>Captured</dt>
          <dd>{asset.captureTimeIso ?? "—"}</dd>
          <dt>Dimensions</dt>
          <dd>
            {asset.width && asset.height
              ? `${asset.width} × ${asset.height}`
              : "—"}
          </dd>
          <dt>Exposure</dt>
          <dd>
            {[
              asset.focalLengthMm != null ? `${asset.focalLengthMm}mm` : null,
              asset.aperture != null ? `f/${asset.aperture}` : null,
              asset.shutterSpeed ? `${asset.shutterSpeed}s` : null,
              asset.iso != null ? `ISO ${asset.iso}` : null,
            ]
              .filter(Boolean)
              .join(" · ") || "—"}
          </dd>
          <dt>Size</dt>
          <dd>{formatBytes(asset.fileSizeBytes)}</dd>
        </dl>
      </div>

      <div className="inspector-section">
        <span className="section-label">Pre-Pass Analysis</span>
        <dl className="meta-grid">
          <dt>Sharpness</dt>
          <dd>
            {analysis?.sharpnessScore != null
              ? analysis.sharpnessScore.toFixed(2)
              : "—"}
          </dd>
          <dt>Tenengrad</dt>
          <dd>
            {analysis?.tenengradScore != null
              ? analysis.tenengradScore.toFixed(2)
              : "—"}
          </dd>
          <dt>Highlight Clip</dt>
          <dd>
            {analysis?.highlightClippingPct != null
              ? `${analysis.highlightClippingPct.toFixed(2)}%`
              : "—"}
          </dd>
          <dt>Shadow Clip</dt>
          <dd>
            {analysis?.shadowClippingPct != null
              ? `${analysis.shadowClippingPct.toFixed(2)}%`
              : "—"}
          </dd>
          <dt>Burst Rank</dt>
          <dd>
            {analysis?.burstRank != null
              ? `#${analysis.burstRank}${analysis.isBurstRepresentative ? " (Rep)" : ""}`
              : "Standalone"}
          </dd>
        </dl>
      </div>

      <div className="inspector-section" data-testid="inspector-ai-section">
        <span className="section-label">Review &amp; Critique</span>
        {aiEvaluation ? (
          <>
            <dl className="meta-grid">
              <dt>Score</dt>
              <dd>
                <strong>{aiEvaluation.aestheticScore.toFixed(1)}</strong> / 10
                {aiEvaluation.burstAiRank != null
                  ? ` · #${aiEvaluation.burstAiRank}`
                  : ""}
              </dd>
              <dt>Suggestion</dt>
              <dd>
                {aiEvaluation.suggestedPick.toUpperCase()} ·{" "}
                {aiEvaluation.suggestedRating}★
              </dd>
              <dt>Eyes</dt>
              <dd>
                {aiEvaluation.eyesClosed ? (
                  <span className="text-danger">
                    <EyeOff size={12} /> Blink / Closed
                  </span>
                ) : aiEvaluation.hasFaces ? (
                  "Open"
                ) : (
                  "No face"
                )}
              </dd>
              <dt>Expression</dt>
              <dd>{aiEvaluation.smileQuality}</dd>
              <dt>Gaze / Angle</dt>
              <dd>
                {aiEvaluation.gazeDirection} · {aiEvaluation.headAngle}
              </dd>
            </dl>
            {aiEvaluation.rationale && (
              <p className="ai-rationale">{aiEvaluation.rationale}</p>
            )}
            {aiEvaluation.framingNotes && (
              <p className="muted-copy">{aiEvaluation.framingNotes}</p>
            )}
            {aiEvaluation.tags.length > 0 && (
              <div className="ai-tag-list">
                {aiEvaluation.tags.map((tag) => (
                  <button
                    key={tag}
                    type="button"
                    className="ai-tag-pill"
                    onClick={() => onSelectAiTag?.(tag)}
                    title={`Filter catalog by "${tag}"`}
                  >
                    {tag}
                  </button>
                ))}
              </div>
            )}
            <div className="inspector-actions">
              {onAcceptAiSuggestion && (
                <button
                  type="button"
                  className="btn btn-ai btn-sm btn-full"
                  disabled={busy}
                  onClick={() => onAcceptAiSuggestion(asset.id)}
                  data-testid="inspector-accept-ai"
                >
                  <Check size={13} />
                  <span>Apply Suggestion</span>
                </button>
              )}
              {onAnalyzePhoto && (
                <button
                  type="button"
                  className="btn btn-secondary btn-sm btn-full"
                  disabled={busy}
                  onClick={() => onAnalyzePhoto(asset.id)}
                >
                  <ScanSearch size={13} />
                  <span>Re-evaluate Photo</span>
                </button>
              )}
            </div>
          </>
        ) : (
          <div className="inspector-ai-empty">
            <p className="muted-copy">
              {aiConfigured
                ? "Not evaluated yet."
                : "Configure Gemini or Ollama in Settings to evaluate expressions and burst rankings."}
            </p>
            <div className="inspector-actions">
              {onAnalyzePhoto && (
                <button
                  type="button"
                  className="btn btn-ai btn-sm btn-full"
                  disabled={busy}
                  onClick={() => onAnalyzePhoto(asset.id)}
                  data-testid="inspector-analyze-photo"
                >
                  <ScanSearch size={13} />
                  <span>Evaluate Photo</span>
                </button>
              )}
              {analysis?.burstGroupId && onAnalyzeBurst && (
                <button
                  type="button"
                  className="btn btn-secondary btn-sm btn-full"
                  disabled={busy}
                  onClick={() => onAnalyzeBurst(analysis.burstGroupId!)}
                  data-testid="inspector-analyze-burst"
                >
                  <Layers size={13} />
                  <span>Rank Entire Burst</span>
                </button>
              )}
            </div>
          </div>
        )}
      </div>

      <div className="inspector-section">
        <span className="section-label">Files &amp; XMP</span>
        <p className="path-line" title={asset.primaryPath}>
          {asset.primaryPath}
        </p>
        {asset.rasterPath && asset.rasterPath !== asset.primaryPath && (
          <p className="path-line" title={asset.rasterPath}>
            + {asset.rasterPath}
          </p>
        )}
        <p className="muted-copy">
          Preview: {asset.previewStatus}
          {asset.previewNote ? ` (${asset.previewNote})` : ""}
        </p>
        <p className="muted-copy">
          XMP Synced:{" "}
          {asset.xmpSyncedAtMs
            ? new Date(asset.xmpSyncedAtMs).toLocaleTimeString()
            : "Not yet"}
        </p>
        <div className="inspector-actions">
          <button
            type="button"
            className="btn btn-accent btn-full"
            disabled={busy}
            onClick={() => onExportSelectedXmp(asset.id)}
            data-testid="inspector-export-selected"
          >
            <FileOutput size={15} />
            <span>Export Selected XMP</span>
          </button>
          <button
            type="button"
            className="btn btn-secondary btn-full"
            disabled={busy}
            onClick={onExportAllXmp}
            data-testid="inspector-export-all"
          >
            <FileOutput size={15} />
            <span>Export All XMP</span>
          </button>
        </div>
      </div>

      <div className="shortcut-legend">
        <span><kbd>P</kbd> Pick</span>
        <span><kbd>X</kbd> Reject</span>
        <span><kbd>0</kbd>–<kbd>5</kbd> Stars</span>
        <span><kbd>C</kbd> Compare</span>
        <span><kbd>Space</kbd> 100%</span>
        <span><kbd>Esc</kbd> Grid</span>
      </div>
    </aside>
  );
};
