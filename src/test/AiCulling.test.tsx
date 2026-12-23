import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import App from "../App";
import { InMemoryTriageTransport } from "../api/triageClient";
import { createSampleCatalog, makePhotoItem } from "./fixtures";
import type { AiEvaluationResult, BurstGroup } from "../types/triage";

describe("Phase 2 Gemini AI Culling UI", () => {
  it("opens AI Settings when unconfigured, saves key, runs AI culling, and shows critique badges", async () => {
    const user = userEvent.setup();
    const { photos, burstGroups } = createSampleCatalog();

    let lastIntent: string | undefined;
    const transport = new InMemoryTriageTransport({
      photos,
      burstGroups,
      aiSettings: { apiKeyConfigured: false },
      onRunAiCulling: (req, currentPhotos) => {
        lastIntent = req.intentPrompt;
        const evals: AiEvaluationResult[] = currentPhotos
          .filter((p) => p.asset.previewStatus === "ready")
          .map((p) => {
            if (p.asset.id === "b2") {
              return {
                photoId: "b2",
                providerId: "gemini",
                modelId: "gemini-2.5-flash",
                aestheticScore: 9.4,
                focusSubjectOk: true,
                suggestedPick: "pick",
                suggestedRating: 5,
                hasFaces: true,
                faceCount: 1,
                eyesClosed: false,
                smileQuality: "natural",
                gazeDirection: "camera",
                headAngle: "threeQuarter",
                framingNotes: "Flattering 3/4 framing",
                rationale: "Crisp eye focus and warm natural smile",
                tags: ["natural smile", "golden hour"],
                burstAiRank: 1,
                evaluatedAtMs: Date.now(),
              };
            }
            return {
              photoId: p.asset.id,
              providerId: "gemini",
              modelId: "gemini-2.5-flash",
              aestheticScore: 4.1,
              focusSubjectOk: true,
              suggestedPick: "reject",
              suggestedRating: 1,
              hasFaces: true,
              faceCount: 1,
              eyesClosed: true,
              smileQuality: "awkward",
              gazeDirection: "down",
              headAngle: "front",
              framingNotes: "Blinked mid-shot",
              rationale: "Closed eyes detected",
              tags: ["eyes closed", "mid blink"],
              burstAiRank: p.analysis?.burstGroupId ? 2 : null,
              evaluatedAtMs: Date.now(),
            };
          });

        return {
          evaluations: evals,
          report: {
            providerId: "gemini",
            modelId: "gemini-2.5-flash",
            evaluatedCount: evals.length,
            skippedCount: 1,
            burstsEvaluated: 1,
            autoAppliedCount: 0,
            errors: [],
          },
        };
      },
    });

    render(<App transport={transport} />);
    await screen.findByTestId("photo-card-b2");

    // Clicking AI Cull when no API key is configured opens AI Settings modal
    await user.click(screen.getByTestId("toolbar-ai-cull"));
    expect(screen.getByTestId("ai-settings-modal")).toBeInTheDocument();

    // Enter API key & save
    await user.type(
      screen.getByLabelText(/Gemini API Key/i),
      "AIzaSyTestKey12345678",
    );
    await user.click(screen.getByTestId("save-ai-settings-btn"));

    await waitFor(() => {
      expect(screen.queryByTestId("ai-settings-modal")).not.toBeInTheDocument();
    });

    // Type an AI culling intent and run AI Cull
    await user.type(
      screen.getByLabelText("AI culling intent"),
      "natural smile looking at camera",
    );
    await user.click(screen.getByTestId("toolbar-ai-cull"));

    await waitFor(() => {
      expect(screen.getByTestId("ai-badges-b2")).toHaveTextContent("9.4");
    });
    expect(screen.getByTestId("ai-badges-b2")).toHaveTextContent("#1 AI");
    expect(lastIntent).toBe("natural smile looking at camera");

    // Select b2 and check Inspector AI Critique section
    await user.click(screen.getByTestId("photo-card-b2"));
    const aiSection = screen.getByTestId("inspector-ai-section");
    expect(aiSection).toHaveTextContent("9.4 / 10");
    expect(aiSection).toHaveTextContent("Crisp eye focus and warm natural smile");
    expect(aiSection).toHaveTextContent("golden hour");
  });

  it("filters by No Blinks, Smiling, Head Angle, AI Best, and applies AI suggestions", async () => {
    const user = userEvent.setup();
    const burstId = "burst-portrait";

    const blinkFrame = makePhotoItem(
      "blink-1",
      {
        fileName: "DSC1001.ARW",
        pickFlag: "unflagged",
        rating: 0,
      },
      {
        burstGroupId: burstId,
        burstRank: 2,
        isBurstRepresentative: false,
      },
      {
        aestheticScore: 4.5,
        eyesClosed: true,
        smileQuality: "awkward",
        headAngle: "front",
        suggestedPick: "reject",
        suggestedRating: 1,
        burstAiRank: 2,
        tags: ["eyes closed"],
      },
    );

    const winnerFrame = makePhotoItem(
      "win-1",
      {
        fileName: "DSC1002.ARW",
        pickFlag: "unflagged",
        rating: 0,
      },
      {
        burstGroupId: burstId,
        burstRank: 1,
        isBurstRepresentative: true,
      },
      {
        aestheticScore: 9.2,
        eyesClosed: false,
        smileQuality: "natural",
        headAngle: "threeQuarter",
        suggestedPick: "pick",
        suggestedRating: 5,
        burstAiRank: 1,
        tags: ["natural smile", "editorial"],
      },
    );

    const profileFrame = makePhotoItem(
      "prof-1",
      {
        fileName: "DSC2001.ARW",
        pickFlag: "pick",
        rating: 3,
      },
      {},
      {
        aestheticScore: 7.8,
        eyesClosed: false,
        smileQuality: "serious",
        headAngle: "profile",
        suggestedPick: "pick",
        suggestedRating: 5,
        burstAiRank: null,
        tags: ["side profile"],
      },
    );

    const burstGroups: BurstGroup[] = [
      {
        id: burstId,
        representativePhotoId: "win-1",
        photoIds: ["blink-1", "win-1"],
        count: 2,
        startTimeMs: 1_730_000_000_000,
        endTimeMs: 1_730_000_000_300,
        bestSharpnessPhotoId: "win-1",
      },
    ];

    const transport = new InMemoryTriageTransport({
      photos: [blinkFrame, winnerFrame, profileFrame],
      burstGroups,
      aiSettings: { apiKeyConfigured: true, apiKeyPreview: "AIza••••9999" },
    });

    render(<App transport={transport} />);
    await screen.findByTestId("photo-card-win-1");

    // Disable burst collapse so all 3 frames are visible
    await user.click(screen.getByTestId("toggle-collapse-bursts"));
    expect(screen.getByTestId("photo-card-blink-1")).toBeInTheDocument();
    expect(screen.getByTestId("photo-card-win-1")).toBeInTheDocument();
    expect(screen.getByTestId("photo-card-prof-1")).toBeInTheDocument();

    // Filter: No Blinks hides blink-1
    await user.click(screen.getByTestId("filter-no-blinks"));
    await waitFor(() => {
      expect(screen.queryByTestId("photo-card-blink-1")).not.toBeInTheDocument();
    });
    expect(screen.getByTestId("photo-card-win-1")).toBeInTheDocument();
    expect(screen.getByTestId("photo-card-prof-1")).toBeInTheDocument();

    // Filter: Smiling narrows down to win-1 (natural smile)
    await user.click(screen.getByTestId("filter-smiling"));
    await waitFor(() => {
      expect(screen.queryByTestId("photo-card-prof-1")).not.toBeInTheDocument();
    });
    expect(screen.getByTestId("photo-card-win-1")).toBeInTheDocument();

    // Clear Smiling & No Blinks, filter Head Angle -> profile
    await user.click(screen.getByTestId("filter-smiling"));
    await user.click(screen.getByTestId("filter-no-blinks"));
    await user.selectOptions(
      screen.getByLabelText("Head angle filter"),
      "profile",
    );
    await waitFor(() => {
      expect(screen.getByTestId("photo-card-prof-1")).toBeInTheDocument();
      expect(screen.queryByTestId("photo-card-win-1")).not.toBeInTheDocument();
    });

    // Clear Head Angle -> Apply AI Suggestions (preserves prof-1 rating 3, updates win-1 & blink-1)
    await user.selectOptions(
      screen.getByLabelText("Head angle filter"),
      "all",
    );
    await user.click(screen.getByTestId("toolbar-apply-ai"));
    await waitFor(() => {
      expect(screen.getByTestId("photo-card-win-1")).toHaveAttribute(
        "data-pick-flag",
        "pick",
      );
      expect(screen.getByTestId("photo-card-blink-1")).toHaveAttribute(
        "data-pick-flag",
        "reject",
      );
    });
  });

  it("skips evaluated photos on toolbar Auto-Cull, allows live cancel, and tracks/resets API usage", async () => {
    const user = userEvent.setup();
    const { photos, burstGroups } = createSampleCatalog();

    const seenSkipFlags: Array<boolean | undefined> = [];
    let cancelledCalled = false;
    let resolvePending:
      | ((val: {
          evaluations: AiEvaluationResult[];
          report: {
            providerId: string;
            modelId: string;
            evaluatedCount: number;
            skippedCount: number;
            burstsEvaluated: number;
            autoAppliedCount: number;
            errors: string[];
            cancelled: boolean;
            apiCalls: number;
            inputTokens: number;
            outputTokens: number;
            totalTokens: number;
            estimatedCostUsd: number;
          };
        }) => void)
      | null = null;

    const transport = new InMemoryTriageTransport({
      photos,
      burstGroups,
      aiSettings: {
        provider: "gemini",
        model: "gemini-3.5-flash-lite",
        apiKeyConfigured: true,
        apiKeyPreview: "AIza••••9999",
      },
      aiUsage: {
        totalRequests: 4,
        totalPhotosEvaluated: 20,
        totalMoodProposals: 1,
        inputTokens: 25_000,
        outputTokens: 4_000,
        totalTokens: 29_000,
        estimatedCostUsd: 0.0175,
        lastUpdatedAtMs: Date.now(),
      },
      onCancelAiCulling: () => {
        cancelledCalled = true;
        resolvePending?.({
          evaluations: [],
          report: {
            providerId: "gemini",
            modelId: "gemini-3.5-flash-lite",
            evaluatedCount: 6,
            skippedCount: 0,
            burstsEvaluated: 1,
            autoAppliedCount: 0,
            errors: [],
            cancelled: true,
            apiCalls: 1,
            inputTokens: 6_000,
            outputTokens: 1_000,
            totalTokens: 7_000,
            estimatedCostUsd: 0.0043,
          },
        });
        return true;
      },
      onRunAiCulling: (req) => {
        seenSkipFlags.push(req.skipAlreadyEvaluated);
        if (seenSkipFlags.length === 1) {
          return new Promise((resolve) => {
            resolvePending = resolve;
          });
        }
        return {
          evaluations: [],
          report: {
            providerId: "gemini",
            modelId: "gemini-3.5-flash-lite",
            evaluatedCount: 1,
            skippedCount: 0,
            burstsEvaluated: 0,
            autoAppliedCount: 0,
            errors: [],
            cancelled: false,
            apiCalls: 1,
            inputTokens: 1_000,
            outputTokens: 200,
            totalTokens: 1_200,
            estimatedCostUsd: 0.0008,
          },
        };
      },
    });

    render(<App transport={transport} />);
    await screen.findByTestId("photo-card-b2");

    // Toolbar Auto-Cull sends skipAlreadyEvaluated: true and displays live progress + Stop button
    await user.click(screen.getByTestId("toolbar-ai-cull"));
    const stopBtn = await screen.findByTestId("cancel-ai-culling-btn");
    expect(seenSkipFlags[0]).toBe(true);

    transport.emitAiCullingProgress({
      stage: "running",
      completed: 6,
      total: 30,
      evaluatedCount: 6,
      skippedCount: 2,
      burstsEvaluated: 1,
      errorCount: 0,
      apiCalls: 1,
      inputTokens: 6_000,
      outputTokens: 1_000,
      totalTokens: 7_000,
      estimatedCostUsd: 0.0043,
      currentNote: null,
    });

    await waitFor(() => {
      expect(screen.getByTestId("status-banner")).toHaveTextContent("6 / 30");
    });
    await user.click(stopBtn);

    await waitFor(() => {
      expect(cancelledCalled).toBe(true);
      expect(screen.getByTestId("status-banner")).toHaveTextContent(
        "Stopped auto-culling — saved 6 photos",
      );
    });

    // Inspector manual Evaluate Photo sends skipAlreadyEvaluated: false
    await user.click(screen.getByTestId("photo-card-b2"));
    await user.click(screen.getByTestId("inspector-analyze-photo"));
    await waitFor(() => {
      expect(seenSkipFlags[1]).toBe(false);
    });

    // AI Settings modal displays persisted usage totals and Reset zeroes them
    await user.click(screen.getByTestId("toolbar-ai-settings"));
    const usageSection = await screen.findByTestId("ai-usage-section");
    expect(usageSection).toHaveTextContent("6"); // 4 + 1 + 1 requests
    expect(usageSection).toHaveTextContent("27 (+1 moods)");
    expect(screen.getByTestId("ai-usage-cost")).toHaveTextContent("~$0.02");

    await user.click(screen.getByTestId("reset-ai-usage-btn"));
    await waitFor(() => {
      expect(screen.getByTestId("ai-usage-cost")).toHaveTextContent("$0.00");
    });
  });

  it("supports Shift+Click range, Ctrl+Click toggle, Ctrl+A, and scoped Auto-Cull expanding collapsed bursts", async () => {
    const user = userEvent.setup();
    const { photos, burstGroups } = createSampleCatalog();
    // Collapsed visible cards: b2 (burst-sony-1 with b1,b2,b3), s25-1, heic-missing
    const capturedPhotoIds: Array<string[] | undefined> = [];

    const transport = new InMemoryTriageTransport({
      photos,
      burstGroups,
      aiSettings: {
        provider: "gemini",
        model: "gemini-3.5-flash-lite",
        apiKeyConfigured: true,
        apiKeyPreview: "AIza••••9999",
      },
      onRunAiCulling: (req) => {
        capturedPhotoIds.push(req.photoIds);
        return {
          evaluations: [],
          report: {
            providerId: "gemini",
            modelId: "gemini-3.5-flash-lite",
            evaluatedCount: req.photoIds?.length ?? 0,
            skippedCount: 0,
            burstsEvaluated: 1,
            autoAppliedCount: 0,
            errors: [],
          },
        };
      },
    });

    render(<App transport={transport} />);
    const cardB2 = await screen.findByTestId("photo-card-b2");
    const cardS25 = screen.getByTestId("photo-card-s25-1");
    const cardHeic = screen.getByTestId("photo-card-heic-missing");

    // Plain click b2, then Shift+Click s25-1 -> selects 2 cards (expands collapsed burst to 4 photoIds)
    fireEvent.click(cardB2);
    fireEvent.click(cardS25, { shiftKey: true });

    expect(cardB2).toHaveAttribute("data-selected", "true");
    expect(cardS25).toHaveAttribute("data-selected", "true");
    expect(cardHeic).toHaveAttribute("data-selected", "false");
    expect(screen.getByTestId("toolbar-ai-cull")).toHaveTextContent(
      "Auto-Cull (4)",
    );
    expect(screen.getByTestId("clear-selection-btn")).toHaveTextContent(
      "Clear (2)",
    );

    // Run Auto-Cull -> sends only [b2, b1, b3, s25-1] (not heic-missing)
    await user.click(screen.getByTestId("toolbar-ai-cull"));
    await waitFor(() => {
      expect(capturedPhotoIds).toHaveLength(1);
    });
    expect(new Set(capturedPhotoIds[0])).toEqual(
      new Set(["b1", "b2", "b3", "s25-1"]),
    );

    // Ctrl+Click heic-missing adds it to selection (5 total photos)
    fireEvent.click(cardHeic, { ctrlKey: true });
    expect(cardHeic).toHaveAttribute("data-selected", "true");
    expect(screen.getByTestId("toolbar-ai-cull")).toHaveTextContent(
      "Auto-Cull (5)",
    );

    // Escape in Grid clears multi-selection back to single card
    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.getByTestId("toolbar-ai-cull")).toHaveTextContent("Auto-Cull");
    expect(screen.queryByTestId("clear-selection-btn")).not.toBeInTheDocument();

    // Ctrl+A selects all visible cards
    fireEvent.keyDown(window, { key: "a", ctrlKey: true });
    expect(cardB2).toHaveAttribute("data-selected", "true");
    expect(cardS25).toHaveAttribute("data-selected", "true");
    expect(cardHeic).toHaveAttribute("data-selected", "true");
    expect(screen.getByTestId("clear-selection-btn")).toHaveTextContent(
      "Clear (3)",
    );

    // Clear button collapses back to single selection
    await user.click(screen.getByTestId("clear-selection-btn"));
    expect(screen.queryByTestId("clear-selection-btn")).not.toBeInTheDocument();
  });

  it("filters by Min AI score, hides single-match burst badges, sorts AI Score DESC with winner cover, and resets filters", async () => {
    const user = userEvent.setup();
    const burstId = "burst-ai-rank";

    // Frame A has higher local sharpness (isBurstRepresentative: true) but blinked -> AI score 4.2
    const sharpBlink = makePhotoItem(
      "sharp-blink",
      {
        fileName: "DSC_1001.ARW",
        captureTimeMs: 1_730_000_000_100,
      },
      {
        burstGroupId: burstId,
        burstRank: 1,
        isBurstRepresentative: true,
        sharpnessScore: 800,
      },
      {
        aestheticScore: 4.2,
        eyesClosed: true,
        burstAiRank: 2,
      },
    );

    // Frame B is slightly softer locally but nailed the expression -> AI winner 9.2
    const aiWinner = makePhotoItem(
      "ai-winner",
      {
        fileName: "DSC_1002.ARW",
        captureTimeMs: 1_730_000_000_400,
      },
      {
        burstGroupId: burstId,
        burstRank: 2,
        isBurstRepresentative: false,
        sharpnessScore: 650,
      },
      {
        aestheticScore: 9.2,
        eyesClosed: false,
        burstAiRank: 1,
      },
    );

    const midSolo = makePhotoItem(
      "mid-solo",
      {
        fileName: "DSC_2001.ARW",
        captureTimeMs: 1_730_000_010_000,
      },
      {},
      { aestheticScore: 7.4 },
    );

    const unscoredSolo = makePhotoItem(
      "unscored-solo",
      {
        fileName: "DSC_3001.ARW",
        captureTimeMs: 1_730_000_020_000,
      },
      {},
      null,
    );

    const burstGroups: BurstGroup[] = [
      {
        id: burstId,
        representativePhotoId: "sharp-blink",
        photoIds: ["sharp-blink", "ai-winner"],
        count: 2,
        startTimeMs: 1_730_000_000_100,
        endTimeMs: 1_730_000_000_400,
        bestSharpnessPhotoId: "sharp-blink",
      },
    ];

    const transport = new InMemoryTriageTransport({
      photos: [sharpBlink, aiWinner, midSolo, unscoredSolo],
      burstGroups,
      aiSettings: { apiKeyConfigured: true, apiKeyPreview: "AIza••••9999" },
    });

    render(<App transport={transport} />);
    await screen.findByTestId("photo-card-ai-winner");

    // Collapsed burst promotes AI winner (9.2) instead of sharp blink (4.2)
    expect(screen.getByTestId("photo-card-ai-winner")).toBeInTheDocument();
    expect(screen.queryByTestId("photo-card-sharp-blink")).not.toBeInTheDocument();
    expect(screen.getByTestId("burst-badge-burst-ai-rank")).toHaveTextContent("2");

    // Switching Sort by -> AI Score auto-flips direction to DESC
    await user.selectOptions(
      screen.getByLabelText("Sort by"),
      "aestheticScore",
    );
    await waitFor(() => {
      expect(
        screen.getByRole("button", { name: "Toggle sort direction" }),
      ).toHaveTextContent("DESC");
    });

    const cards = Array.from(
      screen.getByTestId("photo-grid").querySelectorAll("[data-testid^='photo-card-']"),
    ).map((el) => el.getAttribute("data-testid"));
    expect(cards).toEqual([
      "photo-card-ai-winner",
      "photo-card-mid-solo",
      "photo-card-unscored-solo",
    ]);

    // Filter Min AI -> 8.0+ hides mid-solo, unscored-solo, sharp-blink, AND hides 1-item stack badge
    await user.selectOptions(screen.getByTestId("filter-min-ai-score"), "8");
    await waitFor(() => {
      expect(screen.getByTestId("photo-card-ai-winner")).toBeInTheDocument();
      expect(screen.queryByTestId("photo-card-mid-solo")).not.toBeInTheDocument();
      expect(
        screen.queryByTestId("photo-card-unscored-solo"),
      ).not.toBeInTheDocument();
    });
    expect(
      screen.queryByTestId("burst-badge-burst-ai-rank"),
    ).not.toBeInTheDocument();

    // Reset Filters restores all visible cards and burst badge
    await user.click(screen.getByTestId("reset-filters-btn"));
    await waitFor(() => {
      expect(screen.getByTestId("photo-card-mid-solo")).toBeInTheDocument();
      expect(
        screen.getByTestId("photo-card-unscored-solo"),
      ).toBeInTheDocument();
      expect(
        screen.getByTestId("burst-badge-burst-ai-rank"),
      ).toHaveTextContent("2");
    });
  });

  it("preserves error banner when Auto-Cull returns 0 evaluated photos with an error", async () => {
    const user = userEvent.setup();
    const { photos, burstGroups } = createSampleCatalog();

    const transport = new InMemoryTriageTransport({
      photos,
      burstGroups,
      aiSettings: {
        provider: "gemini",
        model: "gemini-3.5-flash-lite",
        apiKeyConfigured: true,
        apiKeyPreview: "AIza••••9999",
      },
      onRunAiCulling: () => ({
        evaluations: [],
        report: {
          providerId: "gemini",
          modelId: "gemini-3.5-flash-lite",
          evaluatedCount: 0,
          skippedCount: 0,
          burstsEvaluated: 0,
          autoAppliedCount: 0,
          errors: ["Gemini API error (HTTP 404): model not found"],
        },
      }),
    });

    render(<App transport={transport} />);
    await screen.findByTestId("photo-card-b2");

    await user.click(screen.getByTestId("toolbar-ai-cull"));
    await waitFor(() => {
      const banner = screen.getByTestId("status-banner");
      expect(banner).toHaveClass("is-error");
      expect(banner).toHaveTextContent("HTTP 404");
    });
  });
});
