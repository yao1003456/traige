import React, { useEffect, useMemo, useRef, useState } from "react";
import {
  observeElementRect,
  useVirtualizer,
  type Rect,
  type Virtualizer,
} from "@tanstack/react-virtual";
import {
  AlertTriangle,
  Check,
  ChevronDown,
  ChevronRight,
  EyeOff,
  FolderOpen,
  Layers,
  X,
} from "lucide-react";
import { pickBurstCoverPhoto } from "../state/useTriageStore";
import type { BurstGroup, PhotoAsset, PhotoItem, SortField } from "../types/triage";

export interface PhotoGridProps {
  photos: PhotoItem[];
  burstGroups: BurstGroup[];
  expandedBurstIds: string[];
  activePhotoId: string | null;
  selectedPhotoIds?: string[];
  onlyBurstRepresentatives: boolean;
  sortBy?: SortField;
  burstMatchingCounts?: Record<string, number>;
  resolveImageUrl: (path: string | null) => string | null;
  onSelectPhoto: (
    photoId: string,
    modifiers?: { shiftKey?: boolean; ctrlKey?: boolean; metaKey?: boolean },
  ) => void;
  onOpenLoupe: (photoId: string) => void;
  onToggleBurstExpand: (groupId: string) => void;
  onColumnsChange?: (columns: number) => void;
  onPickFolder?: () => void;
  totalCatalogCount?: number;
}

const FALLBACK_VIEWPORT_WIDTH = 1024;
const FALLBACK_VIEWPORT_HEIGHT = 768;
const CARD_MIN_WIDTH = 220;
const GRID_GAP = 14;
const ROW_HEIGHT = 276;

export function formatPairBadge(asset: PhotoAsset): string {
  const raw = asset.rawFormat ? `.${asset.rawFormat.toUpperCase()}` : null;
  const raster = asset.rasterFormat
    ? `.${asset.rasterFormat.toUpperCase()}`
    : null;
  if (raw && raster) {
    return `${raw} + ${raster}`;
  }
  return raw ?? raster ?? "";
}

export const PhotoGrid: React.FC<PhotoGridProps> = ({
  photos,
  burstGroups,
  expandedBurstIds,
  activePhotoId,
  selectedPhotoIds,
  onlyBurstRepresentatives,
  sortBy,
  burstMatchingCounts,
  resolveImageUrl,
  onSelectPhoto,
  onOpenLoupe,
  onToggleBurstExpand,
  onColumnsChange,
  onPickFolder,
  totalCatalogCount = 0,
}) => {
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const [containerWidth, setContainerWidth] = useState(FALLBACK_VIEWPORT_WIDTH);

  useEffect(() => {
    const el = scrollRef.current;
    if (!el) {
      return;
    }

    const measure = () => {
      const nextWidth = el.clientWidth > 0 ? el.clientWidth : FALLBACK_VIEWPORT_WIDTH;
      setContainerWidth(nextWidth);
    };

    measure();

    if (typeof ResizeObserver !== "undefined") {
      const observer = new ResizeObserver(() => {
        measure();
      });
      observer.observe(el);
      return () => observer.disconnect();
    }
    return undefined;
  }, []);

  const columnCount = useMemo(() => {
    const usable = Math.max(CARD_MIN_WIDTH, containerWidth - 28);
    return Math.max(1, Math.floor((usable + GRID_GAP) / (CARD_MIN_WIDTH + GRID_GAP)));
  }, [containerWidth]);

  useEffect(() => {
    onColumnsChange?.(columnCount);
  }, [columnCount, onColumnsChange]);

  const rows = useMemo(() => {
    const chunked: PhotoItem[][] = [];
    for (let i = 0; i < photos.length; i += columnCount) {
      chunked.push(photos.slice(i, i + columnCount));
    }
    return chunked;
  }, [photos, columnCount]);

  const burstGroupMap = useMemo(() => {
    const map = new Map<string, BurstGroup>();
    for (const group of burstGroups) {
      map.set(group.id, group);
    }
    return map;
  }, [burstGroups]);

  const burstHeaderPhotoIdByGroup = useMemo(() => {
    const headerByGroup = new Map<string, string>();
    const membersByGroup = new Map<string, PhotoItem[]>();
    for (const item of photos) {
      const gId = item.analysis?.burstGroupId;
      if (!gId) {
        continue;
      }
      const list = membersByGroup.get(gId);
      if (list) {
        list.push(item);
      } else {
        membersByGroup.set(gId, [item]);
      }
    }
    for (const [gId, members] of membersByGroup.entries()) {
      const rep = pickBurstCoverPhoto(members, sortBy);
      headerByGroup.set(gId, rep.asset.id);
    }
    return headerByGroup;
  }, [photos, sortBy]);

  const expandedSet = useMemo(
    () => new Set(expandedBurstIds),
    [expandedBurstIds],
  );

  const selectedSet = useMemo(
    () =>
      new Set(
        selectedPhotoIds && selectedPhotoIds.length > 0
          ? selectedPhotoIds
          : activePhotoId
            ? [activePhotoId]
            : [],
      ),
    [selectedPhotoIds, activePhotoId],
  );

  const rowVirtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => ROW_HEIGHT,
    overscan: 3,
    initialRect: {
      width: FALLBACK_VIEWPORT_WIDTH,
      height: FALLBACK_VIEWPORT_HEIGHT,
    },
    observeElementRect: (
      instance: Virtualizer<HTMLDivElement, Element>,
      cb: (rect: Rect) => void,
    ) => {
      const el = instance.scrollElement;
      if (el) {
        const rect = el.getBoundingClientRect();
        cb({
          width: rect.width > 0 ? rect.width : FALLBACK_VIEWPORT_WIDTH,
          height: rect.height > 0 ? rect.height : FALLBACK_VIEWPORT_HEIGHT,
        });
      } else {
        cb({
          width: FALLBACK_VIEWPORT_WIDTH,
          height: FALLBACK_VIEWPORT_HEIGHT,
        });
      }
      return observeElementRect(
        instance as unknown as Virtualizer<Element, Element>,
        (rect) => {
          cb({
            width: rect.width > 0 ? rect.width : FALLBACK_VIEWPORT_WIDTH,
            height: rect.height > 0 ? rect.height : FALLBACK_VIEWPORT_HEIGHT,
          });
        },
      );
    },
  });

  if (photos.length === 0) {
    const isTrulyEmpty = totalCatalogCount === 0;
    return (
      <div className="empty-state" data-testid="photo-grid-empty">
        <FolderOpen size={24} className="empty-state-icon" />
        <p className="empty-title">
          {isTrulyEmpty ? "No photos imported" : "No matching photos"}
        </p>
        <p className="empty-subtitle">
          {isTrulyEmpty
            ? "Choose a folder of ARW, DNG, JPG, or HEIC images to start culling."
            : "Try clearing one of the active filters above."}
        </p>
        {isTrulyEmpty && onPickFolder && (
          <button
            type="button"
            className="btn btn-primary"
            onClick={onPickFolder}
          >
            <FolderOpen size={13} />
            <span>Open Folder…</span>
          </button>
        )}
      </div>
    );
  }

  const virtualRows = rowVirtualizer.getVirtualItems();

  return (
    <div
      ref={scrollRef}
      className="photo-grid-scroll"
      data-testid="photo-grid"
    >
      <div
        className="photo-grid-canvas"
        style={{
          height: `${rowVirtualizer.getTotalSize()}px`,
          position: "relative",
          width: "100%",
        }}
      >
        {virtualRows.map((virtualRow) => {
          const rowItems = rows[virtualRow.index] ?? [];
          return (
            <div
              key={virtualRow.key}
              data-index={virtualRow.index}
              className="photo-grid-row"
              style={{
                position: "absolute",
                top: 0,
                left: 0,
                width: "100%",
                transform: `translateY(${virtualRow.start}px)`,
                gridTemplateColumns: `repeat(${columnCount}, minmax(0, 1fr))`,
              }}
            >
              {rowItems.map((item) => {
                const { asset, analysis, aiEvaluation } = item;
                const isActive = asset.id === activePhotoId;
                const isSelected = isActive || selectedSet.has(asset.id);
                const isMultiSelected =
                  isSelected && selectedSet.size > 1 && !isActive;
                const thumbUrl = resolveImageUrl(
                  asset.thumbPath ?? asset.previewPath,
                );
                const pairBadge = formatPairBadge(asset);
                const groupId = analysis?.burstGroupId ?? null;
                const burstGroup = groupId ? burstGroupMap.get(groupId) : undefined;
                const headerPhotoId = groupId
                  ? burstHeaderPhotoIdByGroup.get(groupId)
                  : undefined;
                const isExpanded = groupId ? expandedSet.has(groupId) : false;
                const isBurstMember = Boolean(
                  groupId && headerPhotoId != null && headerPhotoId !== asset.id,
                );
                const stackCount = groupId
                  ? (burstMatchingCounts?.[groupId] ?? burstGroup?.count ?? 0)
                  : 0;
                const isBurstHeader = Boolean(
                  onlyBurstRepresentatives &&
                    groupId &&
                    burstGroup &&
                    stackCount >= 2 &&
                    headerPhotoId === asset.id,
                );

                return (
                  <article
                    key={asset.id}
                    data-testid={`photo-card-${asset.id}`}
                    data-selected={isSelected ? "true" : "false"}
                    data-active={isActive ? "true" : "false"}
                    data-pick-flag={asset.pickFlag}
                    data-burst-member={isBurstMember ? "true" : "false"}
                    className={[
                      "photo-card",
                      isActive ? "is-selected" : "",
                      isMultiSelected ? "is-multi-selected" : "",
                      asset.pickFlag === "pick" ? "is-pick" : "",
                      asset.pickFlag === "reject" ? "is-reject" : "",
                      isBurstMember ? "is-burst-member" : "",
                    ]
                      .filter(Boolean)
                      .join(" ")}
                    onClick={(e) =>
                      onSelectPhoto(asset.id, {
                        shiftKey: e.shiftKey,
                        ctrlKey: e.ctrlKey,
                        metaKey: e.metaKey,
                      })
                    }
                    onDoubleClick={() => {
                      onSelectPhoto(asset.id);
                      onOpenLoupe(asset.id);
                    }}
                  >
                    <div className="photo-thumb-frame">
                      {asset.previewStatus === "missingCodec" ? (
                        <div
                          className="missing-codec-placeholder"
                          data-testid={`missing-codec-${asset.id}`}
                        >
                          <AlertTriangle size={22} />
                          <span>Missing Codec</span>
                          <small>{asset.previewNote ?? "HEIC codec unavailable"}</small>
                        </div>
                      ) : thumbUrl ? (
                        <img
                          src={thumbUrl}
                          alt={asset.fileName}
                          className="photo-thumb-img"
                          loading="lazy"
                          draggable={false}
                        />
                      ) : (
                        <div className="thumb-fallback">No Preview</div>
                      )}

                      <div className="card-overlay-top">
                        {pairBadge && (
                          <span className="pair-badge">{pairBadge}</span>
                        )}

                        {asset.pickFlag === "pick" && (
                          <span className="flag-badge flag-pick" title="Picked">
                            <Check size={12} /> PICK
                          </span>
                        )}
                        {asset.pickFlag === "reject" && (
                          <span
                            className="flag-badge flag-reject"
                            title="Rejected"
                          >
                            <X size={12} /> REJECT
                          </span>
                        )}
                      </div>

                      {aiEvaluation && (
                        <div
                          className="card-overlay-bottom-left"
                          data-testid={`ai-badges-${asset.id}`}
                        >
                          <span className="ai-score-badge">
                            {aiEvaluation.aestheticScore.toFixed(1)}
                          </span>
                          {aiEvaluation.burstAiRank === 1 && (
                            <span className="ai-winner-badge">#1 AI</span>
                          )}
                          {aiEvaluation.eyesClosed && (
                            <span
                              className="ai-blink-badge"
                              title="Eyes closed / blink detected"
                            >
                              <EyeOff size={10} /> Blink
                            </span>
                          )}
                        </div>
                      )}

                      {isBurstHeader && groupId && burstGroup && (
                        <button
                          type="button"
                          className={`burst-stack-badge ${isExpanded ? "is-expanded" : ""}`}
                          data-testid={`burst-badge-${groupId}`}
                          aria-expanded={isExpanded}
                          title={
                            isExpanded
                              ? "Collapse burst stack"
                              : "Expand burst stack"
                          }
                          onClick={(e) => {
                            e.stopPropagation();
                            onToggleBurstExpand(groupId);
                          }}
                        >
                          <Layers size={12} />
                          <span>{stackCount}</span>
                          {isExpanded ? (
                            <ChevronDown size={12} />
                          ) : (
                            <ChevronRight size={12} />
                          )}
                        </button>
                      )}
                    </div>

                    <div className="photo-card-footer">
                      <div className="card-title-row">
                        <span className="card-filename" title={asset.fileName}>
                          {asset.fileName}
                        </span>
                        {asset.colorLabel !== "none" && (
                          <span
                            className={`label-dot dot-${asset.colorLabel}`}
                            title={`Label: ${asset.colorLabel}`}
                          />
                        )}
                      </div>

                      <div className="card-meta-row">
                        <span className="star-pill">
                          {asset.rating > 0 ? `${"★".repeat(asset.rating)}` : "☆ 0"}
                        </span>
                        <span className="sharpness-readout">
                          {analysis?.sharpnessScore != null
                            ? `Sharp ${analysis.sharpnessScore.toFixed(0)}`
                            : "—"}
                          {analysis?.burstRank != null
                            ? ` · #${analysis.burstRank}`
                            : ""}
                        </span>
                      </div>
                    </div>
                  </article>
                );
              })}
            </div>
          );
        })}
      </div>
    </div>
  );
};
