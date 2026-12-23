import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { InMemoryTriageTransport } from "../api/triageClient";
import App from "../App";
import { createSampleCatalog, makePhotoItem } from "./fixtures";

describe("Challenger Frontend & Store Edge Cases", () => {
  it("handles empty catalog gracefully across shortcuts and disabled controls", async () => {
    const transport = new InMemoryTriageTransport({ photos: [], burstGroups: [] });
    render(<App transport={transport} />);

    await waitFor(() => {
      expect(screen.getByTestId("photo-grid-empty")).toBeInTheDocument();
    });

    expect(screen.getByTestId("catalog-summary")).toHaveTextContent(
      "0/0 shown · 0 picks · 0 rejects · 0 bursts",
    );
    expect(screen.getByTestId("toolbar-export-xmp")).toBeDisabled();

    // Culling and navigation shortcuts must be safe no-ops on an empty catalog
    fireEvent.keyDown(window, { key: "p" });
    fireEvent.keyDown(window, { key: "x" });
    fireEvent.keyDown(window, { key: "3" });
    fireEvent.keyDown(window, { key: "ArrowRight" });
    fireEvent.keyDown(window, { key: "ArrowLeft" });
    fireEvent.keyDown(window, { key: "c" });

    expect(screen.getByTestId("photo-grid-empty")).toBeInTheDocument();
    expect(screen.queryByTestId("compare-view")).not.toBeInTheDocument();

    // Space in empty catalog opens loupe-empty cleanly and Escape returns to grid
    fireEvent.keyDown(window, { key: " ", code: "Space" });
    await waitFor(() => {
      expect(screen.getByTestId("loupe-empty")).toBeInTheDocument();
    });
    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => {
      expect(screen.getByTestId("photo-grid-empty")).toBeInTheDocument();
    });
  });

  it("handles single-photo C compare and Space zoom toggle in all 3 views", async () => {
    const solo = makePhotoItem("solo-1", {
      fileName: "SOLO_001.ARW + .JPG",
      pickFlag: "unflagged",
      rating: 0,
    });
    const transport = new InMemoryTriageTransport({
      photos: [solo],
      burstGroups: [],
    });

    render(<App transport={transport} />);

    await waitFor(() => {
      expect(screen.getByTestId("photo-card-solo-1")).toBeInTheDocument();
    });

    // View 1 (Grid): Space opens Loupe at 100%
    fireEvent.keyDown(window, { key: " ", code: "Space" });
    await waitFor(() => {
      expect(screen.getByTestId("loupe-view")).toHaveAttribute(
        "data-zoom-mode",
        "100",
      );
    });

    // View 2 (Loupe): Space toggles 100% <-> fit
    fireEvent.keyDown(window, { key: " ", code: "Space" });
    await waitFor(() => {
      expect(screen.getByTestId("loupe-view")).toHaveAttribute(
        "data-zoom-mode",
        "fit",
      );
    });

    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => {
      expect(screen.getByTestId("photo-grid")).toBeInTheDocument();
    });

    // Single-photo Compare via C: left pane has solo-1, right pane is Empty Slot
    fireEvent.keyDown(window, { key: "c" });
    await waitFor(() => {
      expect(screen.getByTestId("compare-view")).toBeInTheDocument();
    });
    expect(screen.getByTestId("compare-pane-left")).toHaveTextContent(
      "SOLO_001.ARW + .JPG",
    );
    expect(screen.getByTestId("compare-pane-right")).toHaveTextContent(
      "Empty Slot",
    );

    // View 3 (Compare): Space toggles synced fit <-> 100%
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

    // C again toggles back to Grid
    fireEvent.keyDown(window, { key: "c" });
    await waitFor(() => {
      expect(screen.getByTestId("photo-grid")).toBeInTheDocument();
    });
  });

  it("evaluates combined filter queries (onlyBurstRepresentatives + minRating + pickFlags + searchText)", async () => {
    const sample = createSampleCatalog();
    const transport = new InMemoryTriageTransport(sample);

    render(<App transport={transport} />);

    await waitFor(() => {
      expect(screen.getByTestId("photo-card-b2")).toBeInTheDocument();
    });

    // Default collapsed: 3 items shown (b2, s25-1, heic-missing)
    expect(screen.getByTestId("catalog-summary")).toHaveTextContent(
      "3/5 shown",
    );

    // Combine: Pick + MinRating 4 + Search "DSC" + onlyBurstRepresentatives=true -> b2
    fireEvent.click(screen.getByRole("button", { name: "Pick" }));
    fireEvent.change(screen.getByLabelText("Minimum rating"), {
      target: { value: "4" },
    });
    fireEvent.change(screen.getByLabelText("Search catalog"), {
      target: { value: "DSC" },
    });

    await waitFor(() => {
      expect(screen.getByTestId("catalog-summary")).toHaveTextContent(
        "1/1 shown",
      );
      expect(screen.getByTestId("photo-card-b2")).toBeInTheDocument();
    });

    // Narrow search to "S25" (which has rating=3, pickFlag=unflagged) -> empty
    fireEvent.change(screen.getByLabelText("Search catalog"), {
      target: { value: "S25" },
    });
    await waitFor(() => {
      expect(screen.getByTestId("photo-grid-empty")).toBeInTheDocument();
    });

    // Clear Pick & lower MinRating to 3 -> S25 reappears
    fireEvent.click(screen.getByRole("button", { name: "Pick" }));
    fireEvent.change(screen.getByLabelText("Minimum rating"), {
      target: { value: "3" },
    });
    await waitFor(() => {
      expect(screen.getByTestId("photo-card-s25-1")).toBeInTheDocument();
    });

    // Also test expanding bursts via Collapse Bursts toggle when search cleared
    fireEvent.change(screen.getByLabelText("Search catalog"), {
      target: { value: "" },
    });
    fireEvent.change(screen.getByLabelText("Minimum rating"), {
      target: { value: "0" },
    });
    await waitFor(() => {
      expect(screen.getByTestId("catalog-summary")).toHaveTextContent(
        "3/5 shown",
      );
    });

    fireEvent.click(screen.getByTestId("toggle-collapse-bursts"));
    await waitFor(() => {
      expect(screen.getByTestId("catalog-summary")).toHaveTextContent(
        "5/5 shown",
      );
      expect(screen.getByTestId("photo-card-b1")).toBeInTheDocument();
      expect(screen.getByTestId("photo-card-b3")).toBeInTheDocument();
    });
  });
});
