import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { InMemoryTriageTransport } from "../api/triageClient";
import App from "../App";
import { createSampleCatalog } from "./fixtures";

describe("CompareView & LoupeView", () => {
  it("supports active pane focus switching, burst strip assignment, synced zoom, and synced pan in CompareView", async () => {
    const sample = createSampleCatalog();
    const transport = new InMemoryTriageTransport(sample);

    render(<App transport={transport} />);

    await waitFor(() => {
      expect(screen.getByTestId("photo-card-b2")).toBeInTheDocument();
    });

    // Enter Compare mode via toolbar button (active photo is b2 in burst-sony-1)
    fireEvent.click(screen.getByRole("button", { name: /compare/i }));

    const leftPane = screen.getByTestId("compare-pane-left");
    const rightPane = screen.getByTestId("compare-pane-right");

    expect(leftPane).toHaveAttribute("data-active", "true");
    expect(rightPane).toHaveAttribute("data-active", "false");
    expect(leftPane).toHaveTextContent("DSC0002.ARW + .JPG");
    expect(rightPane).toHaveTextContent("DSC0001.ARW + .JPG");

    // Switch active focus to right pane and assign b3 from burst strip
    fireEvent.click(rightPane);
    expect(rightPane).toHaveAttribute("data-active", "true");
    expect(leftPane).toHaveAttribute("data-active", "false");

    fireEvent.click(screen.getByTestId("strip-item-b3"));
    expect(rightPane).toHaveTextContent("DSC0003.ARW + .JPG");

    // Toggle synced 100% zoom and drag to pan
    fireEvent.click(screen.getByTestId("compare-zoom-toggle"));
    expect(leftPane).toHaveAttribute("data-zoom-mode", "100");
    expect(rightPane).toHaveAttribute("data-zoom-mode", "100");

    const leftStage = screen.getByTestId("compare-stage-left");
    fireEvent.pointerDown(leftStage, { clientX: 100, clientY: 100 });
    fireEvent.pointerMove(leftStage, { clientX: 145, clientY: 75 });
    fireEvent.pointerUp(leftStage);

    // Synced pan applies identically to both panes
    expect(leftPane).toHaveAttribute("data-pan-x", "45");
    expect(leftPane).toHaveAttribute("data-pan-y", "-25");
    expect(rightPane).toHaveAttribute("data-pan-x", "45");
    expect(rightPane).toHaveAttribute("data-pan-y", "-25");
    expect(screen.getByTestId("compare-img-left").style.transform).toContain(
      "translate(45px, -25px)",
    );
    expect(screen.getByTestId("compare-img-right").style.transform).toContain(
      "translate(45px, -25px)",
    );
  });

  it("renders LoupeView HUD metrics, Fit vs 100% zoom toggle, and drag-to-pan", async () => {
    const sample = createSampleCatalog();
    const transport = new InMemoryTriageTransport(sample);

    render(<App transport={transport} />);

    await waitFor(() => {
      expect(screen.getByTestId("photo-card-s25-1")).toBeInTheDocument();
    });

    fireEvent.click(screen.getByTestId("photo-card-s25-1"));
    fireEvent.click(screen.getByRole("button", { name: /loupe/i }));

    const loupeView = screen.getByTestId("loupe-view");
    expect(loupeView).toHaveAttribute("data-zoom-mode", "fit");

    // HUD shows metrics, EXIF, and pair status
    expect(screen.getByTestId("hud-sharpness")).toHaveTextContent("540.0");
    expect(screen.getByTestId("hud-highlight-clip")).toHaveTextContent("0.8%");
    expect(screen.getByTestId("hud-shadow-clip")).toHaveTextContent("1.5%");
    expect(screen.getByTestId("hud-pair-status")).toHaveTextContent(
      "paired (.DNG + .HEIC)",
    );
    expect(screen.getByTestId("hud-exif")).toHaveTextContent(
      "Galaxy S25 Ultra",
    );

    // Toggle to 100% and pan
    fireEvent.click(screen.getByTestId("loupe-zoom-toggle"));
    expect(loupeView).toHaveAttribute("data-zoom-mode", "100");

    const loupeStage = screen.getByTestId("loupe-stage");
    fireEvent.pointerDown(loupeStage, { clientX: 50, clientY: 60 });
    fireEvent.pointerMove(loupeStage, { clientX: 80, clientY: 110 });
    fireEvent.pointerUp(loupeStage);

    expect(loupeView).toHaveAttribute("data-pan-x", "30");
    expect(loupeView).toHaveAttribute("data-pan-y", "50");
  });

  it("switches from Fit to 100% and scales visually when zoom scale slider is adjusted", async () => {
    const sample = createSampleCatalog();
    const transport = new InMemoryTriageTransport(sample);

    render(<App transport={transport} />);

    await waitFor(() => {
      expect(screen.getByTestId("photo-card-b2")).toBeInTheDocument();
    });

    // LoupeView starts in Fit mode; adjusting slider switches to 100% and applies scale transform
    fireEvent.click(screen.getByRole("button", { name: /loupe/i }));
    expect(screen.getByTestId("loupe-view")).toHaveAttribute(
      "data-zoom-mode",
      "fit",
    );

    fireEvent.change(screen.getByLabelText("Loupe zoom scale"), {
      target: { value: "2.5" },
    });

    expect(screen.getByTestId("loupe-view")).toHaveAttribute(
      "data-zoom-mode",
      "100",
    );
    expect(screen.getByTestId("loupe-image").style.transform).toContain(
      "scale(2.5)",
    );

    // Return to Grid, enter CompareView (resets to Fit), adjust synced slider -> switches both panes to 100%
    fireEvent.keyDown(window, { key: "Escape" });
    fireEvent.click(screen.getByRole("button", { name: /compare/i }));
    expect(screen.getByTestId("compare-pane-left")).toHaveAttribute(
      "data-zoom-mode",
      "fit",
    );

    fireEvent.change(screen.getByLabelText("Synced zoom scale"), {
      target: { value: "3" },
    });

    expect(screen.getByTestId("compare-pane-left")).toHaveAttribute(
      "data-zoom-mode",
      "100",
    );
    expect(screen.getByTestId("compare-pane-right")).toHaveAttribute(
      "data-zoom-mode",
      "100",
    );
    expect(screen.getByTestId("compare-img-left").style.transform).toContain(
      "scale(3)",
    );
    expect(screen.getByTestId("compare-img-right").style.transform).toContain(
      "scale(3)",
    );
  });
});
