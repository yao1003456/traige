import React, { useRef } from "react";
import { ArrowLeft, Check, RotateCcw, X, ZoomIn } from "lucide-react";
import type { PanOffset, ZoomMode } from "../state/useTriageStore";
import type { PhotoItem } from "../types/triage";
import { formatPairBadge } from "./PhotoGrid";

export interface LoupeViewProps {
  photo: PhotoItem | null;
  zoomMode: ZoomMode;
  zoomScale: number;
  pan: PanOffset;
  resolveImageUrl: (path: string | null) => string | null;
  onToggleZoomMode: () => void;
  onChangeZoomScale: (scale: number) => void;
  onChangePan: (pan: PanOffset) => void;
  onExitLoupe: () => void;
}

export const LoupeView: React.FC<LoupeViewProps> = ({
  photo,
  zoomMode,
  zoomScale,
  pan,
  resolveImageUrl,
  onToggleZoomMode,
  onChangeZoomScale,
  onChangePan,
  onExitLoupe,
}) => {
  const dragRef = useRef<{
    active: boolean;
    startX: number;
    startY: number;
    originX: number;
    originY: number;
  }>({
    active: false,
    startX: 0,
    startY: 0,
    originX: 0,
    originY: 0,
  });

  if (!photo) {
    return (
      <div className="empty-state" data-testid="loupe-empty">
        <p className="empty-title">No photo selected for Loupe view.</p>
        <button type="button" className="btn btn-secondary" onClick={onExitLoupe}>
          Back to Grid
        </button>
      </div>
    );
  }

  const { asset, analysis } = photo;
  const imageUrl = resolveImageUrl(asset.previewPath ?? asset.thumbPath);

  const handlePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (zoomMode !== "100") {
      return;
    }
    const clientX = Number.isFinite(e.clientX) ? e.clientX : 0;
    const clientY = Number.isFinite(e.clientY) ? e.clientY : 0;
    dragRef.current = {
      active: true,
      startX: clientX,
      startY: clientY,
      originX: pan.x,
      originY: pan.y,
    };
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!dragRef.current.active || zoomMode !== "100") {
      return;
    }
    const clientX = Number.isFinite(e.clientX) ? e.clientX : 0;
    const clientY = Number.isFinite(e.clientY) ? e.clientY : 0;
    const dx = clientX - dragRef.current.startX;
    const dy = clientY - dragRef.current.startY;
    onChangePan({
      x: dragRef.current.originX + dx,
      y: dragRef.current.originY + dy,
    });
  };

  const handlePointerUp = () => {
    dragRef.current.active = false;
  };

  const imageStyle: React.CSSProperties =
    zoomMode === "100"
      ? {
          transform: `translate(${pan.x}px, ${pan.y}px) scale(${zoomScale})`,
          transformOrigin: "center center",
        }
      : {};

  const exifSummaryParts = [
    asset.cameraModel ?? asset.cameraMake ?? null,
    asset.focalLengthMm != null ? `${asset.focalLengthMm}mm` : null,
    asset.aperture != null ? `f/${asset.aperture}` : null,
    asset.shutterSpeed ? `${asset.shutterSpeed}s` : null,
    asset.iso != null ? `ISO ${asset.iso}` : null,
  ].filter(Boolean);

  return (
    <div
      className="loupe-view"
      data-testid="loupe-view"
      data-zoom-mode={zoomMode}
      data-pan-x={pan.x}
      data-pan-y={pan.y}
    >
      <div className="subview-bar">
        <button
          type="button"
          className="btn btn-secondary"
          onClick={onExitLoupe}
        >
          <ArrowLeft size={15} />
          <span>Back to Grid</span>
        </button>

        <div className="loupe-title-group">
          <span className="loupe-filename">{asset.fileName}</span>
          {asset.pickFlag === "pick" && (
            <span className="flag-badge flag-pick">
              <Check size={12} /> PICK
            </span>
          )}
          {asset.pickFlag === "reject" && (
            <span className="flag-badge flag-reject">
              <X size={12} /> REJECT
            </span>
          )}
          <span className="star-pill">
            {asset.rating > 0 ? `${"★".repeat(asset.rating)}` : "0★"}
          </span>
        </div>

        <div className="subview-controls">
          <button
            type="button"
            className={`btn ${zoomMode === "100" ? "btn-accent" : "btn-secondary"}`}
            onClick={onToggleZoomMode}
            data-testid="loupe-zoom-toggle"
          >
            <ZoomIn size={15} />
            <span>{zoomMode === "100" ? "100%" : "Fit"}</span>
          </button>

          <label className="zoom-slider-label">
            <span>Scale {zoomScale.toFixed(1)}x</span>
            <input
              type="range"
              aria-label="Loupe zoom scale"
              min={1}
              max={4}
              step={0.25}
              value={zoomScale}
              onChange={(e) => onChangeZoomScale(Number(e.target.value))}
            />
          </label>

          <button
            type="button"
            className="btn btn-secondary"
            onClick={() => onChangePan({ x: 0, y: 0 })}
            disabled={pan.x === 0 && pan.y === 0}
          >
            <RotateCcw size={14} />
            <span>Reset Pan</span>
          </button>
        </div>
      </div>

      <div
        className={`loupe-stage ${zoomMode === "100" ? "is-zoomed" : "is-fit"}`}
        data-testid="loupe-stage"
        onPointerDown={handlePointerDown}
        onPointerMove={handlePointerMove}
        onPointerUp={handlePointerUp}
        onPointerCancel={handlePointerUp}
      >
        {imageUrl ? (
          <img
            src={imageUrl}
            alt={asset.fileName}
            data-testid="loupe-image"
            className={`loupe-image ${zoomMode === "100" ? "zoom-100" : "zoom-fit"}`}
            style={imageStyle}
            draggable={false}
          />
        ) : (
          <div className="thumb-fallback">
            {asset.previewStatus === "missingCodec"
              ? `Missing Codec: ${asset.previewNote ?? "HEIC codec unavailable"}`
              : "Preview unavailable"}
          </div>
        )}

        <aside className="loupe-hud" data-testid="loupe-hud">
          <div className="hud-item">
            <span className="hud-label">Sharpness</span>
            <span className="hud-value" data-testid="hud-sharpness">
              {analysis?.sharpnessScore != null
                ? analysis.sharpnessScore.toFixed(1)
                : "—"}
            </span>
          </div>
          <div className="hud-item">
            <span className="hud-label">Highlight Clip</span>
            <span className="hud-value" data-testid="hud-highlight-clip">
              {analysis?.highlightClippingPct != null
                ? `${analysis.highlightClippingPct.toFixed(1)}%`
                : "—"}
            </span>
          </div>
          <div className="hud-item">
            <span className="hud-label">Shadow Clip</span>
            <span className="hud-value" data-testid="hud-shadow-clip">
              {analysis?.shadowClippingPct != null
                ? `${analysis.shadowClippingPct.toFixed(1)}%`
                : "—"}
            </span>
          </div>
          <div className="hud-item">
            <span className="hud-label">Pair Status</span>
            <span className="hud-value" data-testid="hud-pair-status">
              {asset.pairStatus} ({formatPairBadge(asset) || "—"})
            </span>
          </div>
          <div className="hud-item hud-exif">
            <span className="hud-label">EXIF</span>
            <span className="hud-value" data-testid="hud-exif">
              {exifSummaryParts.length > 0 ? exifSummaryParts.join(" · ") : "—"}
            </span>
          </div>
        </aside>
      </div>
    </div>
  );
};
