import { act, renderHook, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { InMemoryTriageTransport } from "../api/triageClient";
import { resolveComparePair, useTriageStore } from "../state/useTriageStore";
import { createSampleCatalog } from "./fixtures";

describe("InMemoryTriageTransport & useTriageStore", () => {
  it("loads catalog, collapses bursts by default, and expands/collapses stacks cleanly", async () => {
    const sample = createSampleCatalog();
    const transport = new InMemoryTriageTransport(sample);

    const { result } = renderHook(() => useTriageStore({ transport }));

    await waitFor(() => {
      expect(result.current.state.photos).toHaveLength(5);
    });

    // Collapsed bursts: rep b2 + s25-1 + heic-missing = 3 visible items
    expect(result.current.visiblePhotos.map((p) => p.asset.id)).toEqual([
      "b2",
      "s25-1",
      "heic-missing",
    ]);

    // Expanding burst-sony-1 reveals all 3 burst members inline
    act(() => {
      result.current.toggleBurstExpanded("burst-sony-1");
    });

    expect(result.current.visiblePhotos.map((p) => p.asset.id)).toEqual([
      "b2",
      "b1",
      "b3",
      "s25-1",
      "heic-missing",
    ]);

    // Collapsing restores representative-only view
    act(() => {
      result.current.toggleBurstExpanded("burst-sony-1");
    });

    expect(result.current.visiblePhotos.map((p) => p.asset.id)).toEqual([
      "b2",
      "s25-1",
      "heic-missing",
    ]);
  });

  it("filters by pickFlags, minRating, colorLabels, pairStatuses, searchText, and sorting", async () => {
    const sample = createSampleCatalog();
    const transport = new InMemoryTriageTransport(sample);

    const { result } = renderHook(() => useTriageStore({ transport }));
    await waitFor(() => {
      expect(result.current.state.photos).toHaveLength(5);
    });

    await act(async () => {
      await result.current.setFilter({
        onlyBurstRepresentatives: false,
        minRating: 3,
        sortBy: "sharpness",
        sortDir: "desc",
      });
    });

    expect(result.current.visiblePhotos.map((p) => p.asset.id)).toEqual([
      "b2",
      "s25-1",
    ]);

    await act(async () => {
      await result.current.setFilter({
        minRating: 0,
        pickFlags: ["reject"],
        pairStatuses: ["rasterOnly"],
        searchText: "HEIC_ONLY",
      });
    });

    expect(result.current.visiblePhotos.map((p) => p.asset.id)).toEqual([
      "heic-missing",
    ]);
  });

  it("persists culling updates and stamps xmpSyncedAtMs only on exported photos", async () => {
    const sample = createSampleCatalog();
    const transport = new InMemoryTriageTransport(sample);

    const { result } = renderHook(() => useTriageStore({ transport }));
    await waitFor(() => {
      expect(result.current.state.photos).toHaveLength(5);
    });

    await act(async () => {
      await result.current.updateCulling({
        photoId: "s25-1",
        pickFlag: "pick",
        rating: 5,
        colorLabel: "purple",
      });
    });

    const updated = result.current.state.photos.find(
      (p) => p.asset.id === "s25-1",
    );
    expect(updated?.asset.pickFlag).toBe("pick");
    expect(updated?.asset.rating).toBe(5);
    expect(updated?.asset.colorLabel).toBe("purple");

    await act(async () => {
      const report = await result.current.exportXmp({
        onlyRatedOrFlagged: true,
      });
      expect(report?.exportedCount).toBe(3);
      expect(report?.skippedCount).toBe(2);
    });

    const synced = result.current.state.photos.find(
      (p) => p.asset.id === "s25-1",
    );
    expect(synced?.asset.xmpSyncedAtMs).not.toBeNull();

    // Unflagged/unrated burst frames b1 and b3 were skipped and MUST NOT have xmpSyncedAtMs stamped
    const skippedB1 = result.current.state.photos.find(
      (p) => p.asset.id === "b1",
    );
    const skippedB3 = result.current.state.photos.find(
      (p) => p.asset.id === "b3",
    );
    expect(skippedB1?.asset.xmpSyncedAtMs).toBeNull();
    expect(skippedB3?.asset.xmpSyncedAtMs).toBeNull();
  });

  it("retains matching non-representative burst frame when collapsed and representative is filtered out", async () => {
    const sample = createSampleCatalog();
    // Pick b1 (non-rep) while b2 (rep) has pickFlag="pick" -> test filtering by pickFlag="unflagged" or rating=0:
    // b1 and b3 have rating=0, pickFlag="unflagged"; b2 has pickFlag="pick", rating=4.
    const transport = new InMemoryTriageTransport(sample);
    const { result } = renderHook(() => useTriageStore({ transport }));

    await waitFor(() => {
      expect(result.current.state.photos).toHaveLength(5);
    });

    await act(async () => {
      await result.current.setFilter({
        pickFlags: ["unflagged"],
        onlyBurstRepresentatives: true,
      });
    });

    // b2 is filtered out, so collapsed burst falls back to first matching member (b1) rather than hiding the burst
    expect(result.current.visiblePhotos.map((p) => p.asset.id)).toEqual([
      "b1",
      "s25-1",
    ]);
  });

  it("does not stamp xmpSyncedAtMs on photos whose sidecar write failed", async () => {
    const sample = createSampleCatalog();
    const transport = new InMemoryTriageTransport(sample);
    transport.exportXmp = async () => ({
      exportedCount: 1,
      skippedCount: 0,
      writtenPaths: ["D:\\Shoots\\b2.xmp"],
      errors: ["Permission denied for s25-1.xmp"],
    });

    const { result } = renderHook(() => useTriageStore({ transport }));
    await waitFor(() => {
      expect(result.current.state.photos).toHaveLength(5);
    });

    await act(async () => {
      await result.current.exportXmp({ onlyRatedOrFlagged: true });
    });

    expect(
      result.current.state.photos.find((p) => p.asset.id === "b2")?.asset
        .xmpSyncedAtMs,
    ).not.toBeNull();
    expect(
      result.current.state.photos.find((p) => p.asset.id === "s25-1")?.asset
        .xmpSyncedAtMs,
    ).toBeNull();
  });

  it("resolves compare pairs for burst and non-burst photos deterministically", () => {
    const sample = createSampleCatalog();
    const collapsed = [
      sample.photos[1], // b2 (rep)
      sample.photos[3], // s25-1
      sample.photos[4], // heic-missing
    ];

    const burstPair = resolveComparePair(
      sample.photos,
      collapsed,
      sample.burstGroups,
      "b2",
    );
    expect(burstPair).toEqual({ leftId: "b2", rightId: "b1" });

    const nonBurstPair = resolveComparePair(
      sample.photos,
      collapsed,
      sample.burstGroups,
      "s25-1",
    );
    expect(nonBurstPair).toEqual({ leftId: "s25-1", rightId: "heic-missing" });
  });
});
