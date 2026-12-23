import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { InMemoryTriageTransport } from "../api/triageClient";
import App from "../App";
import { createSampleCatalog, makePhotoItem } from "./fixtures";

describe("Keyboard Shortcuts", () => {
  it("handles P, X, 0-5, Arrows, Space, C, Escape, and Compare focused-pane culling", async () => {
    const sample = createSampleCatalog();
    const transport = new InMemoryTriageTransport(sample);

    render(<App transport={transport} />);

    await waitFor(() => {
      expect(screen.getByTestId("photo-card-b2")).toBeInTheDocument();
    });

    // Initially b2 is active (pickFlag="pick", rating=4). Move right to s25-1.
    const arrowRight = new KeyboardEvent("keydown", {
      key: "ArrowRight",
      bubbles: true,
      cancelable: true,
    });
    act(() => {
      window.dispatchEvent(arrowRight);
    });
    expect(arrowRight.defaultPrevented).toBe(true);

    await waitFor(() => {
      expect(screen.getByTestId("photo-card-s25-1")).toHaveAttribute(
        "data-selected",
        "true",
      );
    });

    // P toggles pick on s25-1, then toggles back to unflagged
    fireEvent.keyDown(window, { key: "p" });
    await waitFor(() => {
      expect(screen.getByTestId("photo-card-s25-1")).toHaveAttribute(
        "data-pick-flag",
        "pick",
      );
    });

    fireEvent.keyDown(window, { key: "P" });
    await waitFor(() => {
      expect(screen.getByTestId("photo-card-s25-1")).toHaveAttribute(
        "data-pick-flag",
        "unflagged",
      );
    });

    // X toggles reject on s25-1
    fireEvent.keyDown(window, { key: "x" });
    await waitFor(() => {
      expect(screen.getByTestId("photo-card-s25-1")).toHaveAttribute(
        "data-pick-flag",
        "reject",
      );
    });

    // 5 sets rating 5, 0 clears rating
    fireEvent.keyDown(window, { key: "5" });
    await waitFor(() => {
      expect(screen.getByTestId("photo-card-s25-1")).toHaveTextContent(
        "★★★★★",
      );
    });

    fireEvent.keyDown(window, { key: "0" });
    await waitFor(() => {
      expect(screen.getByTestId("photo-card-s25-1")).toHaveTextContent("☆ 0");
    });

    // Space in grid opens Loupe at 100% zoom and prevents default
    const spaceEvent = new KeyboardEvent("keydown", {
      key: " ",
      code: "Space",
      bubbles: true,
      cancelable: true,
    });
    act(() => {
      window.dispatchEvent(spaceEvent);
    });
    expect(spaceEvent.defaultPrevented).toBe(true);

    await waitFor(() => {
      expect(screen.getByTestId("loupe-view")).toHaveAttribute(
        "data-zoom-mode",
        "100",
      );
    });

    // Space in Loupe toggles back to Fit
    fireEvent.keyDown(window, { key: " ", code: "Space" });
    await waitFor(() => {
      expect(screen.getByTestId("loupe-view")).toHaveAttribute(
        "data-zoom-mode",
        "fit",
      );
    });

    // Escape returns to Grid
    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => {
      expect(screen.getByTestId("photo-grid")).toBeInTheDocument();
    });

    // ArrowLeft selects b2 (burst representative), C opens CompareView (b2 vs b1)
    fireEvent.keyDown(window, { key: "ArrowLeft" });
    fireEvent.keyDown(window, { key: "c" });

    await waitFor(() => {
      expect(screen.getByTestId("compare-view")).toBeInTheDocument();
    });

    // Click right pane (b1) and press P + 2 -> updates b1, not b2
    fireEvent.click(screen.getByTestId("compare-pane-right"));
    fireEvent.keyDown(window, { key: "p" });
    fireEvent.keyDown(window, { key: "2" });

    await waitFor(() => {
      const rightPane = screen.getByTestId("compare-pane-right");
      expect(rightPane).toHaveTextContent("PICK");
      expect(rightPane).toHaveTextContent("★★");
    });

    // Space in Compare toggles synced 100% zoom
    fireEvent.keyDown(window, { key: " ", code: "Space" });
    await waitFor(() => {
      expect(screen.getByTestId("compare-pane-left")).toHaveAttribute(
        "data-zoom-mode",
        "100",
      );
      expect(screen.getByTestId("compare-pane-right")).toHaveAttribute(
        "data-zoom-mode",
        "100",
      );
    });

    // Escape from Compare returns to Grid
    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => {
      expect(screen.getByTestId("photo-grid")).toBeInTheDocument();
    });
  });

  it("ignores shortcuts when modifier keys are held or when typing in inputs (except Escape)", async () => {
    const sample = createSampleCatalog();
    const transport = new InMemoryTriageTransport(sample);

    render(<App transport={transport} />);

    await waitFor(() => {
      expect(screen.getByTestId("photo-card-b2")).toBeInTheDocument();
    });

    // Modifier keys ignored
    fireEvent.keyDown(window, { key: "x", ctrlKey: true });
    fireEvent.keyDown(window, { key: "c", metaKey: true });
    fireEvent.keyDown(window, { key: "p", altKey: true });
    expect(screen.getByTestId("photo-card-b2")).toHaveAttribute(
      "data-pick-flag",
      "pick",
    );
    expect(screen.queryByTestId("compare-view")).not.toBeInTheDocument();

    // Typing inside search input ignored
    const searchInput = screen.getByLabelText("Search catalog");
    fireEvent.keyDown(searchInput, { key: "x" });
    fireEvent.keyDown(searchInput, { key: "c" });
    expect(screen.getByTestId("photo-card-b2")).toHaveAttribute(
      "data-pick-flag",
      "pick",
    );
    expect(screen.queryByTestId("compare-view")).not.toBeInTheDocument();

    // Escape still returns from Loupe even if dispatched on an input
    fireEvent.keyDown(window, { key: " ", code: "Space" });
    await waitFor(() => {
      expect(screen.getByTestId("loupe-view")).toBeInTheDocument();
    });
    fireEvent.keyDown(searchInput, { key: "Escape" });
    await waitFor(() => {
      expect(screen.getByTestId("photo-grid")).toBeInTheDocument();
    });
  });

  it("does not mutate left pane or first photo when CompareView right slot is empty and focused", async () => {
    const solo = makePhotoItem("solo-empty-right", {
      fileName: "SOLO.ARW + .JPG",
      pickFlag: "unflagged",
      rating: 0,
    });
    const transport = new InMemoryTriageTransport({
      photos: [solo],
      burstGroups: [],
    });

    render(<App transport={transport} />);

    await waitFor(() => {
      expect(screen.getByTestId("photo-card-solo-empty-right")).toBeInTheDocument();
    });

    fireEvent.keyDown(window, { key: "c" });
    await waitFor(() => {
      expect(screen.getByTestId("compare-view")).toBeInTheDocument();
    });

    const rightPane = screen.getByTestId("compare-pane-right");
    expect(rightPane).toHaveTextContent("Empty Slot");
    fireEvent.click(rightPane);
    expect(rightPane).toHaveAttribute("data-active", "true");

    // Shortcuts targeting the empty right pane must be safe no-ops without mutating left pane
    fireEvent.keyDown(window, { key: "p" });
    fireEvent.keyDown(window, { key: "x" });
    fireEvent.keyDown(window, { key: "5" });

    const leftPane = screen.getByTestId("compare-pane-left");
    expect(leftPane).not.toHaveTextContent("PICK");
    expect(leftPane).not.toHaveTextContent("REJECT");
    expect(leftPane).toHaveTextContent("0★");
  });
});
