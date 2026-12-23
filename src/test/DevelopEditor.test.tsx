import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import App from "../App";
import { InMemoryTriageTransport } from "../api/triageClient";
import { renderCanvas2DFallback } from "../rendering/colorMath";
import { WebGLEditorRenderer } from "../rendering/webglEditor";
import { createDefaultEditRecipe } from "../types/triage";
import { createSampleCatalog } from "./fixtures";

describe("Develop Editor, AI Moods, Look Sync, Pro Exports & Ollama Settings", () => {
  it("switches to Develop via Toolbar/D key, falls back gracefully to Canvas 2D, and supports Before/After split + all manual panels", async () => {
    const user = userEvent.setup();
    const { photos, burstGroups } = createSampleCatalog();
    // Give s25-1 a pre-existing 1:1 crop so Copy & Paste verifies target crop preservation
    const s25Photo = photos.find((p) => p.asset.id === "s25-1");
    if (s25Photo) {
      s25Photo.editRecipe = {
        ...createDefaultEditRecipe(),
        crop: {
          top: 0,
          left: 0.125,
          bottom: 1,
          right: 0.875,
          angle: 0,
          aspectRatio: "1:1",
        },
      };
    }
    const transport = new InMemoryTriageTransport({
      photos,
      burstGroups,
      aiSettings: { apiKeyConfigured: true, apiKeyPreview: "AIza••••1234" },
    });

    render(<App transport={transport} />);
    await screen.findByTestId("photo-card-b2");

    // Enter Develop view via keyboard shortcut 'd'
    fireEvent.keyDown(window, { key: "d" });
    await waitFor(() => {
      expect(screen.getByTestId("develop-view")).toBeInTheDocument();
    });

    // Headless jsdom has no WebGL2 -> gracefully falls back to Canvas 2D without throwing
    expect(screen.getByTestId("develop-canvas")).toHaveAttribute(
      "data-renderer",
      "canvas2d",
    );
    expect(screen.getByTestId("develop-renderer-badge")).toHaveTextContent(
      "Engine: Canvas 2D",
    );

    // Exit via Escape back to Grid, then re-enter via Toolbar Develop button
    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => {
      expect(screen.getByTestId("photo-grid")).toBeInTheDocument();
    });

    await user.click(screen.getByTestId("view-mode-develop"));
    await screen.findByTestId("develop-view");

    // Before/After split view toggle & divider slider
    expect(screen.getByTestId("develop-canvas")).toHaveAttribute(
      "data-split-enabled",
      "false",
    );
    await user.click(screen.getByTestId("develop-split-toggle"));
    expect(screen.getByTestId("develop-canvas")).toHaveAttribute(
      "data-split-enabled",
      "true",
    );
    expect(screen.getByTestId("develop-split-divider")).toBeInTheDocument();

    const splitSlider = screen.getByLabelText("Before/After split ratio");
    fireEvent.change(splitSlider, { target: { value: "68" } });
    expect(screen.getByTestId("develop-canvas")).toHaveAttribute(
      "data-split-ratio",
      "0.68",
    );

    // Manual Light & WB sliders
    await user.click(screen.getByTestId("develop-tab-basic"));
    fireEvent.change(screen.getByLabelText("Exposure"), {
      target: { value: "0.75" },
    });
    fireEvent.change(screen.getByLabelText("Contrast"), {
      target: { value: "24" },
    });
    fireEvent.change(screen.getByLabelText("Temp"), {
      target: { value: "15" },
    });
    expect(screen.getByTestId("develop-edited-badge")).toHaveTextContent(
      "Modified",
    );

    // Tone Curve tab: switch channel, add point, and reset channel
    await user.click(screen.getByTestId("develop-tab-curve"));
    expect(screen.getByTestId("tone-curve-editor")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Red" }));
    const curveSvg = screen.getByLabelText("RED tone curve graph");
    vi.spyOn(curveSvg, "getBoundingClientRect").mockReturnValue({
      left: 0,
      top: 0,
      right: 200,
      bottom: 200,
      width: 200,
      height: 200,
      x: 0,
      y: 0,
      toJSON: () => ({}),
    });
    fireEvent.pointerDown(curveSvg, { clientX: 100, clientY: 60 });
    expect(curveSvg.querySelectorAll("circle").length).toBe(3);
    await user.click(screen.getByTestId("reset-curve-channel-btn"));
    expect(curveSvg.querySelectorAll("circle").length).toBe(2);

    // 8-band HSL tab
    await user.click(screen.getByTestId("develop-tab-hsl"));
    await user.click(screen.getByRole("button", { name: "orange" }));
    fireEvent.change(screen.getByLabelText("orange Hue"), {
      target: { value: "-8" },
    });
    fireEvent.change(screen.getByLabelText("orange Saturation"), {
      target: { value: "16" },
    });

    // 3-Way Color Grading tab
    await user.click(screen.getByTestId("develop-tab-grading"));
    await user.click(screen.getByRole("button", { name: "shadows" }));
    fireEvent.change(screen.getByLabelText("shadows Hue"), {
      target: { value: "215" },
    });
    fireEvent.change(screen.getByLabelText("shadows Saturation"), {
      target: { value: "22" },
    });
    fireEvent.change(screen.getByLabelText("Balance"), {
      target: { value: "-10" },
    });

    // Effects tab (Vignette & Grain)
    await user.click(screen.getByTestId("develop-tab-effects"));
    fireEvent.change(screen.getByLabelText("Vignette Amount"), {
      target: { value: "-22" },
    });
    fireEvent.change(screen.getByLabelText("Grain Amount"), {
      target: { value: "18" },
    });

    // Crop & Straighten tab
    await user.click(screen.getByTestId("develop-tab-crop"));
    await user.click(screen.getByRole("button", { name: "4:5" }));
    fireEvent.change(screen.getByLabelText("Straighten Angle"), {
      target: { value: "2.5" },
    });

    // Save recipe and verify persisted in transport
    await user.click(screen.getByTestId("develop-save-recipe"));
    await waitFor(() => {
      expect(screen.getByTestId("develop-edited-badge")).toHaveTextContent(
        "Edited",
      );
    });

    const cat = await transport.getCatalog();
    const savedB2 = cat.photos.find((p) => p.asset.id === "b2")?.editRecipe;
    expect(savedB2).toBeTruthy();
    expect(savedB2?.exposure).toBe(0.75);
    expect(savedB2?.contrast).toBe(24);
    expect(savedB2?.hsl.orange.hue).toBe(-8);
    expect(savedB2?.colorGrading.shadows.hue).toBe(215);
    expect(savedB2?.vignette.amount).toBe(-22);
    expect(savedB2?.grain.amount).toBe(18);
    expect(savedB2?.crop.aspectRatio).toBe("4:5");
    expect(savedB2?.crop.angle).toBe(2.5);

    // Copy & Paste look onto s25-1 (preserving s25-1's existing 1:1 crop)
    await user.click(screen.getByTestId("develop-copy-look"));
    await user.click(screen.getByLabelText("Next photo"));
    await waitFor(() => {
      expect(screen.getByTestId("develop-view")).toHaveTextContent(
        "20241027_1001.DNG",
      );
    });
    await user.click(screen.getByTestId("develop-paste-look"));
    await waitFor(async () => {
      const nextCat = await transport.getCatalog();
      const s25 = nextCat.photos.find((p) => p.asset.id === "s25-1")?.editRecipe;
      expect(s25?.exposure).toBe(0.75);
      expect(s25?.crop.aspectRatio).toBe("1:1");
    });

    // Reset edits on s25-1
    await user.click(screen.getByTestId("develop-reset-recipe"));
    await waitFor(async () => {
      const resetCat = await transport.getCatalog();
      expect(
        resetCat.photos.find((p) => p.asset.id === "s25-1")?.editRecipe,
      ).toBeNull();
    });
  });

  it("proposes AI mood cards, applies and tweaks a mood, runs Look Sync, and triggers Pro Exports", async () => {
    const user = userEvent.setup();
    const { photos, burstGroups } = createSampleCatalog();
    const transport = new InMemoryTriageTransport({
      photos,
      burstGroups,
      pickedFolderPath: "E:\\Exports\\Session01",
      aiSettings: { apiKeyConfigured: true, apiKeyPreview: "AIza••••5678" },
    });

    const spyLut = vi.spyOn(transport, "exportCubeLut");
    const spyTiff = vi.spyOn(transport, "exportTiff16");
    const spyBatchJpeg = vi.spyOn(transport, "batchExportJpeg");
    const spyXmp = vi.spyOn(transport, "exportXmp");

    render(<App transport={transport} />);
    await screen.findByTestId("photo-card-b2");
    await user.click(screen.getByTestId("view-mode-develop"));
    await screen.findByTestId("develop-view");

    // Generate AI Mood proposals
    await user.type(
      screen.getByLabelText("Mood suggestion prompt"),
      "editorial film",
    );
    await user.click(screen.getByTestId("develop-propose-moods"));

    await screen.findByTestId("mood-card-list");
    expect(screen.getByTestId("mood-card-editorial-film")).toBeInTheDocument();
    expect(screen.getByTestId("mood-card-clean-commercial")).toBeInTheDocument();
    expect(screen.getByTestId("mood-card-golden-nostalgia")).toBeInTheDocument();
    expect(screen.getByTestId("mood-card-monochrome-silver")).toBeInTheDocument();

    // Apply Editorial Film mood card
    await user.click(screen.getByTestId("mood-card-editorial-film"));
    await waitFor(() => {
      expect(screen.getByTestId("develop-view")).toHaveTextContent(
        "Editorial Film",
      );
    });

    // Tweak a slider on top of the applied mood and save
    await user.click(screen.getByTestId("develop-tab-basic"));
    fireEvent.change(screen.getByLabelText("Exposure"), {
      target: { value: "0.45" },
    });
    await user.click(screen.getByTestId("develop-save-recipe"));

    // Look Sync across burst & Pro Exports
    await user.click(screen.getByTestId("develop-tab-syncExport"));
    expect(screen.getByLabelText("Look sync scope")).toHaveValue("burst");
    await user.click(screen.getByTestId("develop-sync-look"));

    await waitFor(async () => {
      const cat = await transport.getCatalog();
      const b1 = cat.photos.find((p) => p.asset.id === "b1")?.editRecipe;
      const b3 = cat.photos.find((p) => p.asset.id === "b3")?.editRecipe;
      expect(b1?.presetName).toBe("Editorial Film");
      expect(b3?.presetName).toBe("Editorial Film");
    });

    // Pro Exports: XMP, .cube LUT, 16-bit TIFF, Batch JPEG
    await user.click(screen.getByTestId("develop-export-xmp"));
    await waitFor(() => {
      expect(spyXmp).toHaveBeenCalledWith({ photoIds: ["b2"] });
    });

    await user.click(screen.getByTestId("develop-export-lut"));
    await waitFor(() => {
      expect(spyLut).toHaveBeenCalledWith({ photoId: "b2" });
    });

    await user.click(screen.getByTestId("develop-export-tiff"));
    await waitFor(() => {
      expect(spyTiff).toHaveBeenCalledWith({ photoIds: ["b2"] });
    });

    // Pick output folder for Batch JPEG & run export
    await user.click(screen.getByTitle("Pick output folder"));
    await waitFor(() => {
      expect(screen.getByLabelText("Batch JPEG output folder")).toHaveValue(
        "E:\\Exports\\Session01",
      );
    });
    await user.click(screen.getByTestId("develop-batch-jpeg"));
    await waitFor(() => {
      expect(spyBatchJpeg).toHaveBeenCalledWith(
        expect.objectContaining({
          outputDir: "E:\\Exports\\Session01",
          quality: 92,
        }),
      );
    });
  });

  it("switches AI Settings between Gemini and Ollama without requiring an API key for Ollama", async () => {
    const user = userEvent.setup();
    const { photos, burstGroups } = createSampleCatalog();
    const transport = new InMemoryTriageTransport({
      photos,
      burstGroups,
      aiSettings: {
        provider: "gemini",
        model: "gemini-2.5-pro",
        apiKeyConfigured: false,
      },
    });

    render(<App transport={transport} />);
    await screen.findByTestId("photo-card-b2");

    // Open AI Settings and switch to Ollama
    await user.click(screen.getByTestId("toolbar-ai-settings"));
    await screen.findByTestId("ai-settings-modal");

    await user.selectOptions(
      screen.getByTestId("ai-provider-select"),
      "ollama",
    );
    const endpointInput = screen.getByTestId("ollama-endpoint-input");
    expect(endpointInput).toHaveValue("http://127.0.0.1:11434");

    await user.selectOptions(
      screen.getByTestId("ollama-model-select"),
      "qwen2.5vl",
    );
    await user.click(screen.getByTestId("save-ai-settings-btn"));

    await waitFor(() => {
      expect(screen.queryByTestId("ai-settings-modal")).not.toBeInTheDocument();
    });

    const afterOllamaSave = await transport.getAiSettings();
    expect(afterOllamaSave.provider).toBe("ollama");
    expect(afterOllamaSave.ollamaEndpoint).toBe("http://127.0.0.1:11434");
    expect(afterOllamaSave.model).toBe("qwen2.5vl");

    // Ollama is ready without a Gemini key -> clicking AI Cull runs Ollama directly instead of opening modal
    await user.click(screen.getByTestId("toolbar-ai-cull"));
    await waitFor(() => {
      expect(screen.getByTestId("status-banner")).toHaveTextContent("qwen2.5vl");
    });
    expect(screen.queryByTestId("ai-settings-modal")).not.toBeInTheDocument();

    // Re-open AI Settings and switch back to Gemini -> Gemini & Ollama models remain preserved
    await user.click(screen.getByTestId("toolbar-ai-settings"));
    await user.selectOptions(
      screen.getByTestId("ai-provider-select"),
      "gemini",
    );
    await user.click(screen.getByTestId("save-ai-settings-btn"));

    await waitFor(async () => {
      const settings = await transport.getAiSettings();
      expect(settings.provider).toBe("gemini");
      expect(settings.ollamaModel).toBe("qwen2.5vl");
    });
  });

  it("executes Canvas 2D Stage A-D fallback renderer and Before/After split cleanly without WebGL2", () => {
    const outPixels = new Uint8ClampedArray(4 * 4 * 4);
    const srcPixels = new Uint8ClampedArray(4 * 4 * 4);
    for (let i = 0; i < srcPixels.length; i += 4) {
      srcPixels[i] = 110;
      srcPixels[i + 1] = 120;
      srcPixels[i + 2] = 130;
      srcPixels[i + 3] = 255;
    }

    const fakeCtx = {
      drawImage: vi.fn(),
      getImageData: vi.fn(() => ({
        data: srcPixels,
        width: 4,
        height: 4,
      })),
      createImageData: vi.fn((w: number, h: number) => ({
        data: outPixels,
        width: w,
        height: h,
      })),
      putImageData: vi.fn(),
    };

    const canvas = document.createElement("canvas");
    vi.spyOn(canvas, "getContext").mockImplementation(((kind: string) =>
      kind === "2d" ? fakeCtx : null) as unknown as typeof canvas.getContext);

    const origCreateElement = document.createElement.bind(document);
    const createSpy = vi
      .spyOn(document, "createElement")
      .mockImplementation(((tag: string) => {
        const el = origCreateElement(tag);
        if (tag.toLowerCase() === "canvas") {
          vi.spyOn(el as HTMLCanvasElement, "getContext").mockImplementation(
            ((kind: string) =>
              kind === "2d" ? fakeCtx : null) as unknown as typeof canvas.getContext,
          );
        }
        return el;
      }) as typeof document.createElement);

    try {
      const srcCanvas = origCreateElement("canvas");
      srcCanvas.width = 4;
      srcCanvas.height = 4;

      const recipe = createDefaultEditRecipe();
      recipe.exposure = 1.2;
      recipe.contrast = 20;
      recipe.vignette.amount = -25;

      const renderer = new WebGLEditorRenderer(canvas);
      expect(renderer.isWebGL2Active()).toBe(false);

      const res = renderer.render(srcCanvas, recipe, 0.5);
      expect(res.backend).toBe("canvas2d");
      expect(fakeCtx.putImageData).toHaveBeenCalledTimes(1);

      // Before side (x=0 -> u=0 < 0.5) stays near source [110,120,130], After side (x=3 -> u=1) is brightened
      const beforeR = outPixels[0];
      const afterR = outPixels[(3 * 4 + 3) * 4];
      expect(beforeR).toBe(110);
      expect(afterR).toBeGreaterThan(beforeR);

      // Direct renderCanvas2DFallback call also succeeds
      expect(renderCanvas2DFallback(canvas, srcCanvas, recipe, null)).toBe(
        true,
      );
      renderer.dispose();
    } finally {
      createSpy.mockRestore();
    }
  });

  it("handles empty targetPhotoIds and single-visible-photo Look Sync without mutating other catalog photos", async () => {
    const user = userEvent.setup();
    const { photos, burstGroups } = createSampleCatalog();
    const sourceB2 = photos.find((p) => p.asset.id === "b2")!;
    sourceB2.editRecipe = {
      ...createDefaultEditRecipe(),
      presetName: "Warm Source",
      exposure: 0.6,
      contrast: 20,
    };

    const transport = new InMemoryTriageTransport({
      photos,
      burstGroups,
      aiSettings: { apiKeyConfigured: true, apiKeyPreview: "AIza••••1234" },
    });

    // 1. Direct transport regression: targetPhotoIds: [] must be a no-op (updatedCount === 0)
    const emptyReport = await transport.syncLook({
      sourcePhotoId: "b2",
      targetPhotoIds: [],
      normalizeExposure: true,
      includeCrop: false,
    });
    expect(emptyReport.updatedCount).toBe(0);
    expect(emptyReport.targetPhotoIds).toEqual([]);

    const afterEmptySync = await transport.getCatalog();
    for (const item of afterEmptySync.photos) {
      if (item.asset.id !== "b2") {
        expect(item.editRecipe).toBeNull();
      }
    }

    // 2. UI regression: filter catalog so only b2 is visible, switch to Develop, select "visible" scope, click Sync Look
    const spySyncLook = vi.spyOn(transport, "syncLook");
    render(<App transport={transport} />);
    await screen.findByTestId("photo-card-b2");

    await user.type(screen.getByLabelText("Search catalog"), "DSC0002");
    await waitFor(() => {
      expect(screen.queryByTestId("photo-card-s25-1")).not.toBeInTheDocument();
      expect(screen.getByTestId("photo-card-b2")).toBeInTheDocument();
    });

    await user.click(screen.getByTestId("view-mode-develop"));
    await screen.findByTestId("develop-view");
    await user.click(screen.getByTestId("develop-tab-syncExport"));

    await user.selectOptions(screen.getByLabelText("Look sync scope"), "visible");
    await user.click(screen.getByTestId("develop-sync-look"));

    const notice = await screen.findByTestId("develop-sync-notice");
    expect(notice).toHaveTextContent("No other visible photos to sync to.");
    expect(spySyncLook).not.toHaveBeenCalled();

    const afterUiSync = await transport.getCatalog();
    for (const item of afterUiSync.photos) {
      if (item.asset.id !== "b2") {
        expect(item.editRecipe).toBeNull();
      }
    }
  });
});
