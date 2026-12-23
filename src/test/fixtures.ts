import type { BurstGroup, PhotoAsset, PhotoItem } from "../types/triage";

export function makePhotoItem(
  id: string,
  overrides: Partial<PhotoAsset> = {},
  analysisOverrides: Partial<NonNullable<PhotoItem["analysis"]>> | null = {},
  aiEvaluationOverrides: Partial<NonNullable<PhotoItem["aiEvaluation"]>> | null = null,
): PhotoItem {
  const baseAsset: PhotoAsset = {
    id,
    stemKey: `d:/shoots/${id}`,
    fileName: `${id.toUpperCase()}.ARW + .JPG`,
    primaryPath: `D:\\Shoots\\${id}.ARW`,
    rawPath: `D:\\Shoots\\${id}.ARW`,
    rasterPath: `D:\\Shoots\\${id}.JPG`,
    rawFormat: "arw",
    rasterFormat: "jpg",
    pairStatus: "paired",
    cameraMake: "Sony",
    cameraModel: "ILCE-6700",
    captureTimeMs: 1_730_000_000_000,
    captureTimeIso: "2024-10-27T02:13:20.000Z",
    width: 6192,
    height: 4128,
    orientation: 1,
    iso: 400,
    shutterSpeed: "1/1000",
    aperture: 2.8,
    focalLengthMm: 50,
    thumbPath: `data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg' width='320' height='213'/>`,
    previewPath: `data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg' width='1600' height='1066'/>`,
    previewStatus: "ready",
    previewNote: null,
    pickFlag: "unflagged",
    rating: 0,
    colorLabel: "none",
    xmpSyncedAtMs: null,
    fileSizeBytes: 24_500_000,
    modifiedTimeMs: 1_730_000_000_000,
    importedAtMs: 1_730_000_100_000,
    ...overrides,
  };

  const baseAnalysis =
    analysisOverrides === null
      ? null
      : {
          photoId: id,
          phashHex: "0123456789abcdef",
          sharpnessScore: 420.5,
          laplacianVariance: 420.5,
          tenengradScore: 1850.0,
          highlightClippingPct: 1.2,
          shadowClippingPct: 0.4,
          burstGroupId: null,
          burstRank: null,
          isBurstRepresentative: false,
          analyzedAtMs: 1_730_000_100_500,
          ...analysisOverrides,
        };

  const baseAiEvaluation =
    aiEvaluationOverrides === null
      ? null
      : {
          photoId: id,
          providerId: "gemini",
          modelId: "gemini-2.5-flash",
          aestheticScore: 8.2,
          focusSubjectOk: true,
          suggestedPick: "pick" as const,
          suggestedRating: 4,
          hasFaces: true,
          faceCount: 1,
          eyesClosed: false,
          smileQuality: "natural" as const,
          gazeDirection: "camera" as const,
          headAngle: "front" as const,
          framingNotes: "Clean framing",
          rationale: "Sharp focus and flattering expression",
          tags: ["natural smile", "sharp eyes"],
          burstAiRank: null,
          evaluatedAtMs: 1_730_000_200_000,
          ...aiEvaluationOverrides,
        };

  return {
    asset: baseAsset,
    analysis: baseAnalysis,
    aiEvaluation: baseAiEvaluation,
  };
}

export function createSampleCatalog(): {
  photos: PhotoItem[];
  burstGroups: BurstGroup[];
} {
  const burstId = "burst-sony-1";

  const b1 = makePhotoItem(
    "b1",
    {
      fileName: "DSC0001.ARW + .JPG",
      captureTimeMs: 1_730_000_000_000,
      captureTimeIso: "2024-10-27T02:13:20.000Z",
    },
    {
      sharpnessScore: 310.0,
      laplacianVariance: 310.0,
      highlightClippingPct: 2.5,
      shadowClippingPct: 1.0,
      burstGroupId: burstId,
      burstRank: 2,
      isBurstRepresentative: false,
    },
  );

  const b2 = makePhotoItem(
    "b2",
    {
      fileName: "DSC0002.ARW + .JPG",
      captureTimeMs: 1_730_000_000_400,
      captureTimeIso: "2024-10-27T02:13:20.400Z",
      pickFlag: "pick",
      rating: 4,
      colorLabel: "green",
    },
    {
      sharpnessScore: 890.4,
      laplacianVariance: 890.4,
      highlightClippingPct: 0.3,
      shadowClippingPct: 0.2,
      burstGroupId: burstId,
      burstRank: 1,
      isBurstRepresentative: true,
    },
  );

  const b3 = makePhotoItem(
    "b3",
    {
      fileName: "DSC0003.ARW + .JPG",
      captureTimeMs: 1_730_000_000_800,
      captureTimeIso: "2024-10-27T02:13:20.800Z",
    },
    {
      sharpnessScore: 195.2,
      laplacianVariance: 195.2,
      highlightClippingPct: 4.1,
      shadowClippingPct: 0.8,
      burstGroupId: burstId,
      burstRank: 3,
      isBurstRepresentative: false,
    },
  );

  const dngHeic = makePhotoItem(
    "s25-1",
    {
      fileName: "20241027_1001.DNG + .HEIC",
      primaryPath: "D:\\Shoots\\20241027_1001.DNG",
      rawPath: "D:\\Shoots\\20241027_1001.DNG",
      rasterPath: "D:\\Shoots\\20241027_1001.HEIC",
      rawFormat: "dng",
      rasterFormat: "heic",
      pairStatus: "paired",
      cameraMake: "Samsung",
      cameraModel: "Galaxy S25 Ultra",
      captureTimeMs: 1_730_000_010_000,
      captureTimeIso: "2024-10-27T02:13:30.000Z",
      rating: 3,
      colorLabel: "blue",
    },
    {
      sharpnessScore: 540.0,
      laplacianVariance: 540.0,
      highlightClippingPct: 0.8,
      shadowClippingPct: 1.5,
    },
  );

  const heicMissing = makePhotoItem(
    "heic-missing",
    {
      fileName: "IMG_HEIC_ONLY.HEIC",
      primaryPath: "D:\\Shoots\\IMG_HEIC_ONLY.HEIC",
      rawPath: null,
      rasterPath: "D:\\Shoots\\IMG_HEIC_ONLY.HEIC",
      rawFormat: null,
      rasterFormat: "heic",
      pairStatus: "rasterOnly",
      cameraMake: "Samsung",
      cameraModel: "Galaxy S25 Ultra",
      captureTimeMs: 1_730_000_020_000,
      captureTimeIso: "2024-10-27T02:13:40.000Z",
      thumbPath: null,
      previewPath: null,
      previewStatus: "missingCodec",
      previewNote: "Windows HEVC/HEIF WIC codec not installed",
      pickFlag: "reject",
      rating: 1,
    },
    null,
  );

  const burstGroups: BurstGroup[] = [
    {
      id: burstId,
      representativePhotoId: "b2",
      photoIds: ["b1", "b2", "b3"],
      count: 3,
      startTimeMs: 1_730_000_000_000,
      endTimeMs: 1_730_000_000_800,
      bestSharpnessPhotoId: "b2",
    },
  ];

  return {
    photos: [b1, b2, b3, dngHeic, heicMissing],
    burstGroups,
  };
}
