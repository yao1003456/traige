import React, { useEffect, useMemo } from "react";
import { Square } from "lucide-react";
import { createDefaultTransport, type TriageTransport } from "./api/triageClient";
import { AiSettingsModal } from "./components/AiSettingsModal";
import { CompareView } from "./components/CompareView";
import { DevelopView } from "./components/DevelopView";
import { InspectorPanel } from "./components/InspectorPanel";
import { LoupeView } from "./components/LoupeView";
import { PhotoGrid } from "./components/PhotoGrid";
import { Toolbar } from "./components/Toolbar";
import { isAiProviderConfigured, useTriageStore } from "./state/useTriageStore";

export interface AppProps {
  transport?: TriageTransport;
}

export const App: React.FC<AppProps> = ({ transport: providedTransport }) => {
  const transport = useMemo(
    () => providedTransport ?? createDefaultTransport(),
    [providedTransport],
  );

  const store = useTriageStore({ transport });

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      store.handleKeyDown(e);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [store.handleKeyDown]);

  const resolveImageUrl = (path: string | null) =>
    transport.resolveImageUrl(path);

  const inspectorPhoto =
    store.state.viewMode === "compare"
      ? store.state.activeCompareSide === "left"
        ? store.compareLeftPhoto
        : store.compareRightPhoto
      : store.activePhoto;

  const aiConfigured = isAiProviderConfigured(store.state.aiSettings);
  const isDevelopMode = store.state.viewMode === "develop";
  const hasMultiSelection = store.state.selectedPhotoIds.length > 1;
  const burstMatchingCounts = useMemo(() => {
    const counts: Record<string, number> = {};
    for (const item of store.state.photos) {
      const gid = item.analysis?.burstGroupId;
      if (gid) {
        counts[gid] = (counts[gid] ?? 0) + 1;
      }
    }
    return counts;
  }, [store.state.photos]);
  const activeProgress =
    store.state.importProgress && store.state.importProgress.total > 0
      ? store.state.importProgress
      : store.state.aiCullingProgress && store.state.aiCullingProgress.total > 0
        ? store.state.aiCullingProgress
        : null;

  return (
    <div className="triage-app" data-testid="triage-app">
      <Toolbar
        filter={store.state.filter}
        viewMode={store.state.viewMode}
        photos={store.state.photos}
        visibleCount={store.visiblePhotos.length}
        burstCount={store.state.burstGroups.length}
        selectedCardCount={store.state.selectedPhotoIds.length}
        selectedScopeCount={store.effectiveSelectedPhotoIds.length}
        busy={store.state.busy}
        aiSettings={store.state.aiSettings}
        onChangeFilter={(patch) => void store.setFilter(patch)}
        onChangeViewMode={store.setViewMode}
        onImportFolder={(folderPath) => void store.importFolder(folderPath)}
        onPickFolder={() => void store.pickAndImportFolder()}
        onExportXmp={() => void store.exportXmp({ onlyRatedOrFlagged: false })}
        onRunAiCulling={(intentPrompt) =>
          void store.runAiCulling({
            photoIds: hasMultiSelection
              ? store.effectiveSelectedPhotoIds
              : undefined,
            intentPrompt,
            skipAlreadyEvaluated: true,
          })
        }
        onApplyAiSuggestions={() =>
          void store.applyAiSuggestions({
            photoIds: hasMultiSelection
              ? store.effectiveSelectedPhotoIds
              : undefined,
            overwriteExisting: false,
            rejectBlinks: true,
          })
        }
        onClearSelection={store.clearSelection}
        onOpenAiSettings={store.openAiSettings}
      />

      {(store.state.error ||
        store.state.statusMessage ||
        store.state.aiCullingActive) && (
        <div
          className={`status-banner ${store.state.error ? "is-error" : "is-info"}`}
          data-testid="status-banner"
        >
          <div className="status-banner-content">
            <span>{store.state.error ?? store.state.statusMessage}</span>
            {store.state.aiCullingActive && (
              <button
                type="button"
                className="btn btn-secondary btn-sm status-cancel-btn"
                onClick={() => void store.cancelAiCulling()}
                disabled={store.state.aiCancelling}
                data-testid="cancel-ai-culling-btn"
              >
                <Square size={11} />
                <span>{store.state.aiCancelling ? "Stopping…" : "Stop"}</span>
              </button>
            )}
          </div>
          {activeProgress && (
            <div className="status-progress-track" aria-hidden="true">
              <div
                className="status-progress-fill"
                style={{
                  width: `${Math.min(
                    100,
                    Math.round(
                      (activeProgress.completed / activeProgress.total) * 100,
                    ),
                  )}%`,
                }}
              />
            </div>
          )}
        </div>
      )}

      <main className={`triage-workspace ${isDevelopMode ? "is-develop" : ""}`}>
        <section className="stage-pane">
          {store.state.viewMode === "grid" && (
            <PhotoGrid
              photos={store.visiblePhotos}
              burstGroups={store.state.burstGroups}
              expandedBurstIds={store.state.expandedBurstIds}
              activePhotoId={store.state.activePhotoId}
              selectedPhotoIds={store.state.selectedPhotoIds}
              onlyBurstRepresentatives={Boolean(
                store.state.filter.onlyBurstRepresentatives,
              )}
              sortBy={store.state.filter.sortBy}
              burstMatchingCounts={burstMatchingCounts}
              resolveImageUrl={resolveImageUrl}
              onSelectPhoto={store.selectPhoto}
              onOpenLoupe={(photoId) => {
                store.setActivePhotoId(photoId);
                store.setViewMode("loupe");
              }}
              onToggleBurstExpand={store.toggleBurstExpanded}
              onColumnsChange={store.setGridColumns}
              onPickFolder={() => void store.pickAndImportFolder()}
              totalCatalogCount={store.state.photos.length}
            />
          )}

          {store.state.viewMode === "compare" && (
            <CompareView
              leftPhoto={store.compareLeftPhoto}
              rightPhoto={store.compareRightPhoto}
              activeCompareSide={store.state.activeCompareSide}
              zoomMode={store.state.zoomMode}
              zoomScale={store.state.zoomScale}
              pan={store.state.pan}
              photos={store.state.photos}
              burstGroups={store.state.burstGroups}
              resolveImageUrl={resolveImageUrl}
              onSelectSide={store.setActiveCompareSide}
              onAssignCompareSlot={store.setCompareSlot}
              onToggleZoomMode={store.toggleZoom}
              onChangeZoomScale={store.setZoomScale}
              onChangePan={store.setPan}
              onExitCompare={() => store.setViewMode("grid")}
            />
          )}

          {store.state.viewMode === "loupe" && (
            <LoupeView
              photo={store.activePhoto}
              zoomMode={store.state.zoomMode}
              zoomScale={store.state.zoomScale}
              pan={store.state.pan}
              resolveImageUrl={resolveImageUrl}
              onToggleZoomMode={store.toggleZoom}
              onChangeZoomScale={store.setZoomScale}
              onChangePan={store.setPan}
              onExitLoupe={() => store.setViewMode("grid")}
            />
          )}

          {isDevelopMode && (
            <DevelopView
              photo={store.activePhoto}
              photos={store.state.photos}
              visiblePhotos={store.visiblePhotos}
              burstGroups={store.state.burstGroups}
              busy={store.state.busy}
              proposingMoods={store.state.proposingMoods}
              copiedRecipe={store.state.copiedRecipe}
              moodResponse={
                store.activePhoto
                  ? (store.state.moodsByPhotoId[store.activePhoto.asset.id] ??
                    null)
                  : null
              }
              aiConfigured={aiConfigured}
              resolveImageUrl={resolveImageUrl}
              onSelectPhoto={store.setActivePhotoId}
              onExitDevelop={() => store.setViewMode("grid")}
              onSaveRecipe={store.saveEditRecipe}
              onResetRecipe={store.resetEditRecipe}
              onProposeMoods={store.proposeMoods}
              onCopyRecipe={store.copyRecipe}
              onPasteRecipe={store.pasteRecipe}
              onSyncLook={store.syncLook}
              onExportXmp={(photoId) =>
                void store.exportXmp({ photoIds: [photoId] })
              }
              onExportCubeLut={store.exportCubeLut}
              onExportTiff16={store.exportTiff16}
              onBatchExportJpeg={store.batchExportJpeg}
              onPickFolder={() => transport.pickFolderDialog()}
              onOpenAiSettings={store.openAiSettings}
            />
          )}
        </section>

        {!isDevelopMode && (
          <InspectorPanel
            photo={inspectorPhoto}
            busy={store.state.busy}
            aiConfigured={aiConfigured}
            onSetPickFlag={(photoId, pickFlag) =>
              void store.updateCulling({ photoId, pickFlag })
            }
            onSetRating={(photoId, rating) =>
              void store.updateCulling({ photoId, rating })
            }
            onSetColorLabel={(photoId, colorLabel) =>
              void store.updateCulling({ photoId, colorLabel })
            }
            onExportSelectedXmp={(photoId) =>
              void store.exportXmp({ photoIds: [photoId] })
            }
            onExportAllXmp={() =>
              void store.exportXmp({ onlyRatedOrFlagged: false })
            }
            onAnalyzePhoto={(photoId) => {
              if (!aiConfigured) {
                store.openAiSettings();
                return;
              }
              void store.runAiCulling({
                photoIds: [photoId],
                skipAlreadyEvaluated: false,
              });
            }}
            onAnalyzeBurst={(burstGroupId) => {
              if (!aiConfigured) {
                store.openAiSettings();
                return;
              }
              void store.runAiCulling({
                burstGroupId,
                skipAlreadyEvaluated: false,
              });
            }}
            onAcceptAiSuggestion={(photoId) =>
              void store.applyAiSuggestions({
                photoIds: [photoId],
                overwriteExisting: true,
                rejectBlinks: true,
              })
            }
            onSelectAiTag={(tag) => void store.setFilter({ searchText: tag })}
          />
        )}
      </main>

      <AiSettingsModal
        open={store.state.aiSettingsOpen}
        settings={store.state.aiSettings}
        usage={store.state.aiUsage}
        busy={store.state.busy}
        onClose={store.closeAiSettings}
        onSave={store.saveAiSettings}
        onResetUsage={store.resetAiUsage}
      />
    </div>
  );
};

export default App;
