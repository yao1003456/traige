import React, { useMemo, useRef } from "react";
import { ArrowLeft, Check, RotateCcw, X, ZoomIn } from "lucide-react";
import type { CompareSide, PanOffset, ZoomMode } from "../state/useTriageStore";
import type { BurstGroup, PhotoItem } from "../types/triage";

export interface CompareViewProps {
  leftPhoto: PhotoItem | null;
  rightPhoto: PhotoItem | null;
  activeCompareSide: CompareSide;
  zoomMode: ZoomMode;
  zoomScale: number;
  pan: PanOffset;
  photos: PhotoItem[];
  burstGroups: BurstGroup[];
  resolveImageUrl: (path: string | null) => string | null;
  onSelectSide: (side: CompareSide) => void;
  onAssignCompareSlot: (side: CompareSide, photoId: string) => void;
  onToggleZoomMode: () => void;
  onChangeZoomScale: (scale: number) => void;
  onChangePan: (pan: PanOffset) => void;
  onExitCompare: () => void;
}

export const CompareView: React.FC<CompareViewProps> = ({
  leftPhoto,
  rightPhoto,
  activeCompareSide,
  zoomMode,
  zoomScale,
  pan,
  photos,
  burstGroups,
  resolveImageUrl,
  onSelectSide,
  onAssignCompareSlot,
  onToggleZoomMode,
  onChangeZoomScale,
  onChangePan,
  onExitCompare,
}) => {
  const dragStateRef = useRef<{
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

  const stripPhotos = useMemo(() => {
    const groupId =
      leftPhoto?.analysis?.burstGroupId ??
      rightPhoto?.analysis?.burstGroupId ??
      null;
    if (groupId) {
      const group = burstGroups.find((g) => g.id === groupId);
      if (group) {
        const items = group.photoIds
          .map((id) => photos.find((p) => p.asset.id === id))
          .filter((p): p is PhotoItem => Boolean(p));
        if (items.length > 0) {
          return items;
        }
      }
      return photos.filter((p) => p.analysis?.burstGroupId === groupId);
    }
    return photos.slice(0, 12);
  }, [burstGroups, leftPhoto, photos, rightPhoto]);

  const handlePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (zoomMode !== "100") {
      return;
    }
    const clientX = Number.isFinite(e.clientX) ? e.clientX : 0;
    const clientY = Number.isFinite(e.clientY) ? e.clientY : 0;
    dragStateRef.current = {
      active: true,
      startX: clientX,
      startY: clientY,
      originX: pan.x,
      originY: pan.y,
    };
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!dragStateRef.current.active || zoomMode !== "100") {
      return;
    }
    const clientX = Number.isFinite(e.clientX) ? e.clientX : 0;
    const clientY = Number.isFinite(e.clientY) ? e.clientY : 0;
    const dx = clientX - dragStateRef.current.startX;
    const dy = clientY - dragStateRef.current.startY;
    onChangePan({
      x: dragStateRef.current.originX + dx,
      y: dragStateRef.current.originY + dy,
    });
  };

  const handlePointerUp = () => {
    dragStateRef.current.active = false;
  };

  const renderPane = (side: CompareSide, item: PhotoItem | null) => {
    const isActive = activeCompareSide === side;
    const imageUrl = item
      ? resolveImageUrl(item.asset.previewPath ?? item.asset.thumbPath)
      : null;

    const imageStyle: React.CSSProperties =
      zoomMode === "100"
        ? {
            transform: `translate(${pan.x}px, ${pan.y}px) scale(${zoomScale})`,
            transformOrigin: "center center",
          }
        : {};

    return (
      <section
        key={side}
        data-testid={`compare-pane-${side}`}
        data-active={isActive ? "true" : "false"}
        data-zoom-mode={zoomMode}
        data-pan-x={pan.x}
        data-pan-y={pan.y}
        className={`compare-pane ${isActive ? "is-active" : ""}`}
        onClick={() => onSelectSide(side)}
      >
        <div className="compare-pane-header">
          <div className="compare-pane-title">
            <span className="pane-side-tag">
              {side === "left" ? "LEFT" : "RIGHT"}
              {isActive ? " · FOCUS" : ""}
            </span>
            <span className="pane-filename">
              {item ? item.asset.fileName : "Empty Slot"}
            </span>
          </div>
          {item && (
            <div className="compare-pane-badges">
              {item.asset.pickFlag === "pick" && (
                <span className="flag-badge flag-pick">
                  <Check size={12} /> PICK
                </span>
              )}
              {item.asset.pickFlag === "reject" && (
                <span className="flag-badge flag-reject">
                  <X size={12} /> REJECT
                </span>
              )}
              <span className="star-pill">
                {item.asset.rating > 0 ? `${"★".repeat(item.asset.rating)}` : "0★"}
              </span>
            </div>
          )}
        </div>

        <div
          className={`compare-stage ${zoomMode === "100" ? "is-zoomed" : "is-fit"}`}
          data-testid={`compare-stage-${side}`}
          onPointerDown={handlePointerDown}
          onPointerMove={handlePointerMove}
          onPointerUp={handlePointerUp}
          onPointerCancel={handlePointerUp}
        >
          {item && imageUrl ? (
            <img
              src={imageUrl}
              alt={item.asset.fileName}
              data-testid={`compare-img-${side}`}
              className={`compare-image ${zoomMode === "100" ? "zoom-100" : "zoom-fit"}`}
              style={imageStyle}
              draggable={false}
            />
          ) : (
            <div className="thumb-fallback">
              {item?.asset.previewStatus === "missingCodec"
                ? "Missing Codec (.HEIC)"
                : "No photo selected"}
            </div>
          )}
        </div>

        {item && (
          <div className="compare-pane-metrics">
            <span>
              Sharpness:{" "}
              {item.analysis?.sharpnessScore != null
                ? item.analysis.sharpnessScore.toFixed(1)
                : "—"}
            </span>
            <span>
              Hi Clip:{" "}
              {item.analysis?.highlightClippingPct != null
                ? `${item.analysis.highlightClippingPct.toFixed(1)}%`
                : "—"}
            </span>
            <span>
              Sh Clip:{" "}
              {item.analysis?.shadowClippingPct != null
                ? `${item.analysis.shadowClippingPct.toFixed(1)}%`
                : "—"}
            </span>
            {item.analysis?.burstRank != null && (
              <span>Rank #{item.analysis.burstRank}</span>
            )}
            {item.aiEvaluation && (
              <>
                <span className="compare-ai-pill">
                  AI {item.aiEvaluation.aestheticScore.toFixed(1)}
                  {item.aiEvaluation.burstAiRank != null
                    ? ` (#${item.aiEvaluation.burstAiRank})`
                    : ""}
                </span>
                {item.aiEvaluation.eyesClosed && (
                  <span className="compare-blink-pill">Blink</span>
                )}
                {item.aiEvaluation.smileQuality !== "none" && (
                  <span>Smile: {item.aiEvaluation.smileQuality}</span>
                )}
              </>
            )}
          </div>
        )}
      </section>
    );
  };

  return (
    <div className="compare-view" data-testid="compare-view">
      <div className="subview-bar">
        <button
          type="button"
          className="btn btn-secondary"
          onClick={onExitCompare}
        >
          <ArrowLeft size={15} />
          <span>Back to Grid</span>
        </button>

        <div className="subview-controls">
          <button
            type="button"
            className={`btn ${zoomMode === "100" ? "btn-accent" : "btn-secondary"}`}
            onClick={onToggleZoomMode}
            data-testid="compare-zoom-toggle"
          >
            <ZoomIn size={15} />
            <span>{zoomMode === "100" ? "100% (Synced)" : "Fit"}</span>
          </button>

          <label className="zoom-slider-label">
            <span>Scale {zoomScale.toFixed(1)}x</span>
            <input
              type="range"
              aria-label="Synced zoom scale"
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

      <div className="compare-panes">
        {renderPane("left", leftPhoto)}
        {renderPane("right", rightPhoto)}
      </div>

      {stripPhotos.length > 0 && (
        <div className="compare-strip" data-testid="compare-strip">
          <span className="strip-hint">
            Assign to {activeCompareSide.toUpperCase()} pane:
          </span>
          <div className="strip-items">
            {stripPhotos.map((item) => {
              const thumbUrl = resolveImageUrl(
                item.asset.thumbPath ?? item.asset.previewPath,
              );
              const isLeft = item.asset.id === leftPhoto?.asset.id;
              const isRight = item.asset.id === rightPhoto?.asset.id;
              return (
                <button
                  key={item.asset.id}
                  type="button"
                  data-testid={`strip-item-${item.asset.id}`}
                  className={`strip-thumb-btn ${isLeft ? "is-left" : ""} ${isRight ? "is-right" : ""}`}
                  onClick={() =>
                    onAssignCompareSlot(activeCompareSide, item.asset.id)
                  }
                >
                  {thumbUrl ? (
                    <img src={thumbUrl} alt={item.asset.fileName} />
                  ) : (
                    <span>{item.asset.fileName}</span>
                  )}
                  <span className="strip-thumb-label">
                    {isLeft ? "L" : isRight ? "R" : item.asset.fileName}
                  </span>
                </button>
              );
            })}
          </div>
        </div>
      )}
    </div>
  );
};
