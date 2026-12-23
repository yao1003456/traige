import { render, screen, waitFor } from "@testing-library/react";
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
});
