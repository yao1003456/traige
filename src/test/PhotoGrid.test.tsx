import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { InMemoryTriageTransport } from "../api/triageClient";
import App from "../App";
import { PhotoGrid } from "../components/PhotoGrid";
import { createSampleCatalog, makePhotoItem } from "./fixtures";

describe("PhotoGrid & Collapsible Burst Stacks", () => {
  it("renders virtualized grid rows in jsdom and omits far-offscreen rows", () => {
    const manyPhotos = Array.from({ length: 60 }, (_, idx) =>
      makePhotoItem(`p-${idx}`, {
        fileName: `IMG_${String(idx).padStart(3, "0")}.ARW + .JPG`,
      }),
    );

    render(
      <PhotoGrid
        photos={manyPhotos}
        burstGroups={[]}
        expandedBurstIds={[]}
        activePhotoId="p-0"
        onlyBurstRepresentatives={true}
        resolveImageUrl={(p) => p}
        onSelectPhoto={vi.fn()}
        onOpenLoupe={vi.fn()}
        onToggleBurstExpand={vi.fn()}
      />,
    );

    expect(screen.getByTestId("photo-grid")).toBeInTheDocument();
    expect(screen.getByTestId("photo-card-p-0")).toHaveAttribute(
      "data-selected",
      "true",
    );
    expect(screen.getByTestId("photo-card-p-5")).toBeInTheDocument();
    // Virtualizer omits far-offscreen rows (768px viewport + 3 overscan rows < 15 rows total)
    expect(screen.queryByTestId("photo-card-p-59")).not.toBeInTheDocument();
  });

  it("displays pair badges, missing-codec indicator, expands/collapses burst stacks, and avoids duplicate badges when uncollapsed", async () => {
    const sample = createSampleCatalog();
    const transport = new InMemoryTriageTransport(sample);

    render(<App transport={transport} />);

    await waitFor(() => {
      expect(screen.getByTestId("photo-card-b2")).toBeInTheDocument();
    });

    // Non-representative burst frames are collapsed initially
    expect(screen.queryByTestId("photo-card-b1")).not.toBeInTheDocument();
    expect(screen.queryByTestId("photo-card-b3")).not.toBeInTheDocument();

    // Pair badges & missing-codec badge
    const grid = screen.getByTestId("photo-grid");
    expect(within(grid).getByText(".ARW + .JPG")).toBeInTheDocument();
    expect(within(grid).getByText(".DNG + .HEIC")).toBeInTheDocument();
    expect(screen.getByTestId("missing-codec-heic-missing")).toHaveTextContent(
      "Missing Codec",
    );

    // Burst stack badge shows count 3 and expands inline on click
    const burstBadge = screen.getByTestId("burst-badge-burst-sony-1");
    expect(burstBadge).toHaveAttribute("aria-expanded", "false");
    expect(burstBadge).toHaveTextContent("3");

    fireEvent.click(burstBadge);

    expect(screen.getByTestId("photo-card-b1")).toBeInTheDocument();
    expect(screen.getByTestId("photo-card-b3")).toBeInTheDocument();
    expect(burstBadge).toHaveAttribute("aria-expanded", "true");
    // Only 1 burst badge on the header card when expanded
    expect(screen.getAllByTestId("burst-badge-burst-sony-1")).toHaveLength(1);

    // Clicking again collapses back to representative
    fireEvent.click(burstBadge);
    expect(screen.queryByTestId("photo-card-b1")).not.toBeInTheDocument();

    // Toggling Collapse Bursts OFF shows all frames with no duplicate/inert badges
    fireEvent.click(screen.getByTestId("toggle-collapse-bursts"));
    await waitFor(() => {
      expect(screen.getByTestId("photo-card-b1")).toBeInTheDocument();
      expect(screen.getByTestId("photo-card-b3")).toBeInTheDocument();
    });
    expect(screen.queryAllByTestId("burst-badge-burst-sony-1")).toHaveLength(0);

    // Re-enable Collapse Bursts, then filter to Unflagged so representative b2 is excluded:
    // fallback header b1 stays visible and retains the burst badge
    fireEvent.click(screen.getByTestId("toggle-collapse-bursts"));
    fireEvent.click(screen.getByRole("button", { name: "Unflagged" }));
    await waitFor(() => {
      expect(screen.queryByTestId("photo-card-b2")).not.toBeInTheDocument();
      expect(screen.getByTestId("photo-card-b1")).toBeInTheDocument();
      expect(screen.getByTestId("burst-badge-burst-sony-1")).toBeInTheDocument();
    });
  });

  it("supports interactive Toolbar import/filters and InspectorPanel culling & XMP export controls", async () => {
    const sample = createSampleCatalog();
    const transport = new InMemoryTriageTransport({
      ...sample,
      onImportFolder: (req, currentPhotos, currentBurstGroups) => ({
        photos: currentPhotos,
        burstGroups: currentBurstGroups,
        report: {
          folderPath: req.folderPath,
          totalDiscoveredFiles: currentPhotos.length,
          importedPhotos: currentPhotos.length,
          pairedCount: 4,
          standaloneRawCount: 0,
          standaloneRasterCount: 1,
          burstGroupCount: currentBurstGroups.length,
          missingCodecCount: 1,
          warnings: [],
        },
      }),
    });

    render(<App transport={transport} />);

    await waitFor(() => {
      expect(screen.getByTestId("photo-card-s25-1")).toBeInTheDocument();
    });

    // Import via Toolbar input + Import button
    fireEvent.change(screen.getByLabelText("Folder path"), {
      target: { value: "D:\\Shoots\\TestRun" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Import" }));
    await waitFor(() => {
      expect(screen.getByTestId("status-banner")).toHaveTextContent(
        "Imported 5 photos (1 bursts)",
      );
    });

    // Select s25-1 and mutate via InspectorPanel controls
    fireEvent.click(screen.getByTestId("photo-card-s25-1"));
    const inspector = screen.getByTestId("inspector-panel");
    fireEvent.click(within(inspector).getByRole("button", { name: /Pick \(P\)/i }));
    fireEvent.click(within(inspector).getByLabelText("Set rating 5"));
    fireEvent.click(within(inspector).getByLabelText("Label purple"));

    await waitFor(() => {
      expect(screen.getByTestId("photo-card-s25-1")).toHaveAttribute(
        "data-pick-flag",
        "pick",
      );
      expect(screen.getByTestId("photo-card-s25-1")).toHaveTextContent("★★★★★");
    });

    // Export Selected XMP via InspectorPanel
    fireEvent.click(screen.getByTestId("inspector-export-selected"));
    await waitFor(() => {
      expect(screen.getByTestId("status-banner")).toHaveTextContent(
        "Exported 1 XMP sidecars",
      );
    });
  });
});
