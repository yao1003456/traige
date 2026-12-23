import {
  HSL_BAND_KEYS,
  sanitizeEditRecipe,
  type CurvePoint,
  type EditRecipe,
  type HslBand,
  type ToneCurve,
} from "../types/triage";

export type RgbTuple = [number, number, number];

export function clamp01(v: number): number {
  if (!Number.isFinite(v)) {
    return 0;
  }
  return v < 0 ? 0 : v > 1 ? 1 : v;
}

export function clampRange(v: number, min: number, max: number): number {
  if (!Number.isFinite(v)) {
    return min;
  }
  return v < min ? min : v > max ? max : v;
}

export function smoothstep(edge0: number, edge1: number, x: number): number {
  if (edge1 <= edge0) {
    return x < edge0 ? 0 : 1;
  }
  const t = clamp01((x - edge0) / (edge1 - edge0));
  return t * t * (3 - 2 * t);
}

export function srgbToLinear(c: number): number {
  const x = clamp01(c);
  return x <= 0.04045 ? x / 12.92 : Math.pow((x + 0.055) / 1.055, 2.4);
}

export function linearToSrgb(c: number): number {
  const x = clamp01(c);
  return x <= 0.0031308 ? 12.92 * x : 1.055 * Math.pow(x, 1 / 2.4) - 0.055;
}

export function rgbToHsl(r: number, g: number, b: number): [number, number, number] {
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const l = (max + min) * 0.5;
  const d = max - min;

  if (d <= 1e-6) {
    return [0, 0, l];
  }

  const s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
  let h = 0;
  if (max === r) {
    h = (g - b) / d + (g < b ? 6 : 0);
  } else if (max === g) {
    h = (b - r) / d + 2;
  } else {
    h = (r - g) / d + 4;
  }
  h *= 60;
  return [((h % 360) + 360) % 360, clamp01(s), clamp01(l)];
}

function hueToRgb(p: number, q: number, t: number): number {
  let tt = t;
  if (tt < 0) tt += 1;
  if (tt > 1) tt -= 1;
  if (tt < 1 / 6) return p + (q - p) * 6 * tt;
  if (tt < 1 / 2) return q;
  if (tt < 2 / 3) return p + (q - p) * (2 / 3 - tt) * 6;
  return p;
}

export function hslToRgb(hDeg: number, s: number, l: number): RgbTuple {
  const ss = clamp01(s);
  const ll = clamp01(l);
  if (ss <= 1e-6) {
    return [ll, ll, ll];
  }
  const h = (((hDeg % 360) + 360) % 360) / 360;
  const q = ll < 0.5 ? ll * (1 + ss) : ll + ss - ll * ss;
  const p = 2 * ll - q;
  return [
    clamp01(hueToRgb(p, q, h + 1 / 3)),
    clamp01(hueToRgb(p, q, h)),
    clamp01(hueToRgb(p, q, h - 1 / 3)),
  ];
}

export function sampleCurvePoints(points: CurvePoint[], x: number): number {
  const xx = clamp01(x);
  if (!points || points.length === 0) {
    return xx;
  }
  if (points.length === 1) {
    return clamp01(points[0].y);
  }
  if (xx <= points[0].x) {
    return clamp01(points[0].y);
  }
  const last = points[points.length - 1];
  if (xx >= last.x) {
    return clamp01(last.y);
  }
  for (let i = 0; i < points.length - 1; i++) {
    const p0 = points[i];
    const p1 = points[i + 1];
    if (xx >= p0.x && xx <= p1.x) {
      const span = p1.x - p0.x;
      if (span <= 1e-6) {
        return clamp01(p1.y);
      }
      const t = (xx - p0.x) / span;
      return clamp01(p0.y + (p1.y - p0.y) * t);
    }
  }
  return xx;
}

export function buildToneCurveLut256(points: CurvePoint[]): Float32Array {
  const lut = new Float32Array(256);
  for (let i = 0; i < 256; i++) {
    lut[i] = sampleCurvePoints(points, i / 255);
  }
  return lut;
}

export interface ToneCurveLuts {
  rgb: Float32Array;
  red: Float32Array;
  green: Float32Array;
  blue: Float32Array;
}

export function buildToneCurveLuts(toneCurve: ToneCurve): ToneCurveLuts {
  return {
    rgb: buildToneCurveLut256(toneCurve.rgb),
    red: buildToneCurveLut256(toneCurve.red),
    green: buildToneCurveLut256(toneCurve.green),
    blue: buildToneCurveLut256(toneCurve.blue),
  };
}

/**
 * Builds a 256x1 RGBA8 texture buffer matching WebGL2 LUT packing:
 * R = red curve, G = green curve, B = blue curve, A = master rgb curve.
 */
export function buildToneCurveRgba8Bytes(toneCurve: ToneCurve): Uint8Array {
  const luts = buildToneCurveLuts(toneCurve);
  const bytes = new Uint8Array(256 * 4);
  for (let i = 0; i < 256; i++) {
    bytes[i * 4] = Math.round(clamp01(luts.red[i]) * 255);
    bytes[i * 4 + 1] = Math.round(clamp01(luts.green[i]) * 255);
    bytes[i * 4 + 2] = Math.round(clamp01(luts.blue[i]) * 255);
    bytes[i * 4 + 3] = Math.round(clamp01(luts.rgb[i]) * 255);
  }
  return bytes;
}

function sampleLut256(lut: Float32Array, x: number): number {
  const pos = clamp01(x) * 255;
  const idx0 = Math.floor(pos);
  const idx1 = Math.min(255, idx0 + 1);
  const frac = pos - idx0;
  return lut[idx0] * (1 - frac) + lut[idx1] * frac;
}

/**
 * Stage B: Base Exposure & White Balance in piecewise linear sRGB.
 */
export function applyStageBBaseCorrection(
  rgbSrgb: RgbTuple,
  recipe: EditRecipe,
): RgbTuple {
  const expMult = Math.pow(2, recipe.exposure);
  const t = recipe.temp / 100;
  const g = recipe.tint / 100;

  const rawR = clampRange(1 + 0.28 * t + 0.08 * g, 0.1, 4.0);
  const rawG = clampRange(1 - 0.22 * g, 0.1, 4.0);
  const rawB = clampRange(1 - 0.28 * t + 0.08 * g, 0.1, 4.0);
  const lumaNorm = 0.2126 * rawR + 0.7152 * rawG + 0.0722 * rawB;

  const linR = clamp01(
    srgbToLinear(rgbSrgb[0]) * expMult * (rawR / lumaNorm),
  );
  const linG = clamp01(
    srgbToLinear(rgbSrgb[1]) * expMult * (rawG / lumaNorm),
  );
  const linB = clamp01(
    srgbToLinear(rgbSrgb[2]) * expMult * (rawB / lumaNorm),
  );

  return [linearToSrgb(linR), linearToSrgb(linG), linearToSrgb(linB)];
}

const HSL_CENTERS: { angle: number; key: (typeof HSL_BAND_KEYS)[number] }[] = [
  { angle: 0, key: "red" },
  { angle: 30, key: "orange" },
  { angle: 60, key: "yellow" },
  { angle: 120, key: "green" },
  { angle: 180, key: "aqua" },
  { angle: 240, key: "blue" },
  { angle: 275, key: "purple" },
  { angle: 315, key: "magenta" },
  { angle: 360, key: "red" },
];

function evaluateHslShifts(
  hDeg: number,
  s: number,
  recipe: EditRecipe,
): { dh: number; ds: number; dl: number } {
  if (s <= 1e-5) {
    let dlSum = 0;
    for (const k of HSL_BAND_KEYS) {
      dlSum += recipe.hsl[k].luminance;
    }
    return { dh: 0, ds: 0, dl: dlSum / HSL_BAND_KEYS.length };
  }

  const h = ((hDeg % 360) + 360) % 360;
  for (let i = 0; i < HSL_CENTERS.length - 1; i++) {
    const c0 = HSL_CENTERS[i];
    const c1 = HSL_CENTERS[i + 1];
    if (h >= c0.angle && h <= c1.angle) {
      const t = (h - c0.angle) / (c1.angle - c0.angle);
      const w0 = 1 - t;
      const w1 = t;
      const b0: HslBand = recipe.hsl[c0.key];
      const b1: HslBand = recipe.hsl[c1.key];
      return {
        dh: w0 * b0.hue + w1 * b1.hue,
        ds: w0 * b0.saturation + w1 * b1.saturation,
        dl: w0 * b0.luminance + w1 * b1.luminance,
      };
    }
  }
  return { dh: 0, ds: 0, dl: 0 };
}

function wheelTintAndLuma(
  hue: number,
  sat: number,
  lum: number,
): { tr: number; tg: number; tb: number; lumOff: number } {
  const [r, g, b] = hslToRgb(hue, 1.0, 0.5);
  const m = 0.2126 * r + 0.7152 * g + 0.0722 * b;
  const scale = (sat / 100) * 0.35;
  return {
    tr: (r - m) * scale,
    tg: (g - m) * scale,
    tb: (b - m) * scale,
    lumOff: (lum / 100) * 0.18,
  };
}

/**
 * Stage C: Full color grade (C1..C7).
 * Matches both Rust `.cube` LUT baker and WebGL2 shader.
 */
export function applyColorGradeStageC(
  rgbIn: RgbTuple,
  recipe: EditRecipe,
  luts: ToneCurveLuts = buildToneCurveLuts(recipe.toneCurve),
): RgbTuple {
  // C1. Whites & Blacks
  const blk = (recipe.blacks / 100) * 0.15;
  const wht = (recipe.whites / 100) * 0.15;
  const wbDenom = Math.max(0.05, 1 + blk - wht);
  let r = clamp01((rgbIn[0] + blk) / wbDenom);
  let g = clamp01((rgbIn[1] + blk) / wbDenom);
  let b = clamp01((rgbIn[2] + blk) / wbDenom);

  // C2. Shadows & Highlights
  const ySH = 0.2126 * r + 0.7152 * g + 0.0722 * b;
  const shadowW = Math.pow(clamp01(1 - ySH), 2);
  const highW = Math.pow(clamp01(ySH), 2);
  const delta =
    (recipe.shadows / 100) * 0.35 * shadowW +
    (recipe.highlights / 100) * 0.35 * highW;
  r = clamp01(r + delta);
  g = clamp01(g + delta);
  b = clamp01(b + delta);

  // C3. Contrast
  const contrastFactor = 1 + (recipe.contrast / 100) * 0.65;
  r = clamp01((r - 0.5) * contrastFactor + 0.5);
  g = clamp01((g - 0.5) * contrastFactor + 0.5);
  b = clamp01((b - 0.5) * contrastFactor + 0.5);

  // C4. Tone Curve (RGB master first, then R/G/B)
  r = sampleLut256(luts.red, sampleLut256(luts.rgb, r));
  g = sampleLut256(luts.green, sampleLut256(luts.rgb, g));
  b = sampleLut256(luts.blue, sampleLut256(luts.rgb, b));

  // C5. 8-Band HSL
  const [h, s, l] = rgbToHsl(r, g, b);
  const { dh, ds, dl } = evaluateHslShifts(h, s, recipe);
  if (s <= 1e-5) {
    const nextL = clamp01(
      l + (dl / 100) * 0.25 * (1 - Math.abs(2 * l - 1)),
    );
    r = nextL;
    g = nextL;
    b = nextL;
  } else {
    const nextH = (((h + (dh / 100) * 30) % 360) + 360) % 360;
    const nextS = clamp01(s * (1 + ds / 100));
    const nextL = clamp01(
      l + (dl / 100) * 0.25 * (1 - Math.abs(2 * l - 1)),
    );
    [r, g, b] = hslToRgb(nextH, nextS, nextL);
  }

  // C6. 3-Way Color Grading
  const yCG = 0.2126 * r + 0.7152 * g + 0.0722 * b;
  const pivot = clampRange(0.5 - recipe.colorGrading.balance / 200, 0.1, 0.9);
  const halfW = clampRange(
    0.15 + 0.35 * (recipe.colorGrading.blending / 100),
    0.15,
    0.5,
  );
  let wShad = 1 - smoothstep(0, pivot + halfW * 0.5, yCG);
  let wHigh = smoothstep(pivot - halfW * 0.5, 1, yCG);
  let wMid = Math.max(0, 1 - wShad - wHigh);
  const wSum = Math.max(1e-6, wShad + wMid + wHigh);
  wShad /= wSum;
  wMid /= wSum;
  wHigh /= wSum;

  const ts = wheelTintAndLuma(
    recipe.colorGrading.shadows.hue,
    recipe.colorGrading.shadows.saturation,
    recipe.colorGrading.shadows.luminance,
  );
  const tm = wheelTintAndLuma(
    recipe.colorGrading.midtones.hue,
    recipe.colorGrading.midtones.saturation,
    recipe.colorGrading.midtones.luminance,
  );
  const th = wheelTintAndLuma(
    recipe.colorGrading.highlights.hue,
    recipe.colorGrading.highlights.saturation,
    recipe.colorGrading.highlights.luminance,
  );

  r = clamp01(
    r +
      wShad * (ts.tr + ts.lumOff) +
      wMid * (tm.tr + tm.lumOff) +
      wHigh * (th.tr + th.lumOff),
  );
  g = clamp01(
    g +
      wShad * (ts.tg + ts.lumOff) +
      wMid * (tm.tg + tm.lumOff) +
      wHigh * (th.tg + th.lumOff),
  );
  b = clamp01(
    b +
      wShad * (ts.tb + ts.lumOff) +
      wMid * (tm.tb + tm.lumOff) +
      wHigh * (th.tb + th.lumOff),
  );

  // C7. Vibrance & Saturation
  const maxC = Math.max(r, g, b);
  const minC = Math.min(r, g, b);
  const satEst = maxC - minC;
  const ySat = 0.2126 * r + 0.7152 * g + 0.0722 * b;
  const vibAmount = (recipe.vibrance / 100) * (1 - satEst);
  const satMult = clampRange(
    1 + recipe.saturation / 100 + vibAmount,
    0,
    2.5,
  );
  r = clamp01(ySat + (r - ySat) * satMult);
  g = clamp01(ySat + (g - ySat) * satMult);
  b = clamp01(ySat + (b - ySat) * satMult);

  return [r, g, b];
}

function hashGrain(gx: number, gy: number): number {
  const n = Math.sin(gx * 12.9898 + gy * 78.233) * 43758.5453;
  return n - Math.floor(n);
}

/**
 * Stage D: Vignette & Grain post-grade spatial effects.
 */
export function applyStageDEffects(
  rgbIn: RgbTuple,
  u: number,
  v: number,
  px: number,
  py: number,
  recipe: EditRecipe,
): RgbTuple {
  let [r, g, b] = rgbIn;

  // Vignette
  if (Math.abs(recipe.vignette.amount) > 1e-4) {
    const dist = Math.min(1, Math.hypot(u - 0.5, v - 0.5) / Math.SQRT1_2);
    const mid = recipe.vignette.midpoint / 100;
    const featherW = Math.max(0.05, (recipe.vignette.feather / 100) * 0.6);
    const mask = smoothstep(mid - featherW * 0.5, mid + featherW * 0.5, dist);
    const vignMult = 1 + (recipe.vignette.amount / 100) * 0.75 * mask;
    r = clamp01(r * vignMult);
    g = clamp01(g * vignMult);
    b = clamp01(b * vignMult);
  }

  // Grain
  if (recipe.grain.amount > 1e-4) {
    const sizePx = 1 + (recipe.grain.size / 100) * 3;
    const gx = Math.floor(px / sizePx);
    const gy = Math.floor(py / sizePx);
    const coarse = hashGrain(gx, gy) * 2 - 1;
    const fine = hashGrain(Math.floor(px), Math.floor(py)) * 2 - 1;
    const roughMix = recipe.grain.roughness / 100;
    const noise = coarse * (1 - roughMix * 0.5) + fine * (roughMix * 0.5);
    const y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    const midBell = 4 * y * (1 - y);
    const delta = noise * midBell * (recipe.grain.amount / 100) * 0.12;
    r = clamp01(r + delta);
    g = clamp01(g + delta);
    b = clamp01(b + delta);
  }

  return [r, g, b];
}

export function applyFullRecipePixel(
  rgbSrgb: RgbTuple,
  u: number,
  v: number,
  px: number,
  py: number,
  recipe: EditRecipe,
  luts: ToneCurveLuts = buildToneCurveLuts(recipe.toneCurve),
): RgbTuple {
  const afterB = applyStageBBaseCorrection(rgbSrgb, recipe);
  const afterC = applyColorGradeStageC(afterB, recipe, luts);
  return applyStageDEffects(afterC, u, v, px, py, recipe);
}

/**
 * Maps output UV [0..1] through Stage A Crop & Straighten to source UV [0..1].
 */
export function mapCropUv(
  u: number,
  v: number,
  srcAspect: number,
  recipe: EditRecipe,
): [number, number] {
  const cu = recipe.crop.left + u * (recipe.crop.right - recipe.crop.left);
  const cv = recipe.crop.top + v * (recipe.crop.bottom - recipe.crop.top);
  if (Math.abs(recipe.crop.angle) < 1e-4) {
    return [clamp01(cu), clamp01(cv)];
  }
  const rad = (-recipe.crop.angle * Math.PI) / 180;
  const cosA = Math.cos(rad);
  const sinA = Math.sin(rad);
  const dx = (cu - 0.5) * srcAspect;
  const dy = cv - 0.5;
  const rx = dx * cosA - dy * sinA;
  const ry = dx * sinA + dy * cosA;
  return [clamp01(rx / srcAspect + 0.5), clamp01(ry + 0.5)];
}

function sampleBilinearRgba(
  srcData: Uint8ClampedArray,
  srcW: number,
  srcH: number,
  su: number,
  sv: number,
): RgbTuple {
  const x = clamp01(su) * (srcW - 1);
  const y = clamp01(sv) * (srcH - 1);
  const x0 = Math.floor(x);
  const y0 = Math.floor(y);
  const x1 = Math.min(srcW - 1, x0 + 1);
  const y1 = Math.min(srcH - 1, y0 + 1);
  const fx = x - x0;
  const fy = y - y0;

  const idx00 = (y0 * srcW + x0) * 4;
  const idx10 = (y0 * srcW + x1) * 4;
  const idx01 = (y1 * srcW + x0) * 4;
  const idx11 = (y1 * srcW + x1) * 4;

  const w00 = (1 - fx) * (1 - fy);
  const w10 = fx * (1 - fy);
  const w01 = (1 - fx) * fy;
  const w11 = fx * fy;

  return [
    (srcData[idx00] * w00 +
      srcData[idx10] * w10 +
      srcData[idx01] * w01 +
      srcData[idx11] * w11) /
      255,
    (srcData[idx00 + 1] * w00 +
      srcData[idx10 + 1] * w10 +
      srcData[idx01 + 1] * w01 +
      srcData[idx11 + 1] * w11) /
      255,
    (srcData[idx00 + 2] * w00 +
      srcData[idx10 + 2] * w10 +
      srcData[idx01 + 2] * w01 +
      srcData[idx11 + 2] * w11) /
      255,
  ];
}

export type CanvasSourceImage =
  | HTMLImageElement
  | HTMLCanvasElement
  | ImageBitmap;

function getSourceDimensions(source: CanvasSourceImage): {
  width: number;
  height: number;
} {
  if ("naturalWidth" in source) {
    return {
      width: source.naturalWidth || source.width || 1,
      height: source.naturalHeight || source.height || 1,
    };
  }
  return {
    width: source.width || 1,
    height: source.height || 1,
  };
}

/**
 * Deterministic Canvas 2D fallback renderer executing Stages A-D.
 * Used when WebGL2 is unavailable (e.g., jsdom/headless) or texture upload hits CORS.
 */
export function renderCanvas2DFallback(
  canvas: HTMLCanvasElement,
  sourceImage: CanvasSourceImage,
  rawRecipe: EditRecipe,
  splitRatio?: number | null,
): boolean {
  const recipe = sanitizeEditRecipe(rawRecipe);
  const ctx = canvas.getContext("2d", { willReadFrequently: true });
  if (!ctx) {
    return false;
  }

  const { width: srcW, height: srcH } = getSourceDimensions(sourceImage);
  const cropWFrac = Math.max(0.05, recipe.crop.right - recipe.crop.left);
  const cropHFrac = Math.max(0.05, recipe.crop.bottom - recipe.crop.top);
  const targetW = Math.max(1, Math.round(srcW * cropWFrac));
  const targetH = Math.max(1, Math.round(srcH * cropHFrac));

  const maxRenderEdge = 1600;
  const scale =
    Math.max(targetW, targetH) > maxRenderEdge
      ? maxRenderEdge / Math.max(targetW, targetH)
      : 1;
  const outW = Math.max(1, Math.round(targetW * scale));
  const outH = Math.max(1, Math.round(targetH * scale));

  if (canvas.width !== outW) canvas.width = outW;
  if (canvas.height !== outH) canvas.height = outH;

  // Draw source to an offscreen canvas to read pixels reliably
  const srcCanvas = document.createElement("canvas");
  const srcScaledW = Math.max(1, Math.round(srcW * scale));
  const srcScaledH = Math.max(1, Math.round(srcH * scale));
  srcCanvas.width = srcScaledW;
  srcCanvas.height = srcScaledH;
  const srcCtx = srcCanvas.getContext("2d", { willReadFrequently: true });
  if (!srcCtx) {
    ctx.drawImage(sourceImage, 0, 0, outW, outH);
    return true;
  }

  srcCtx.drawImage(sourceImage, 0, 0, srcScaledW, srcScaledH);

  let srcImageData: ImageData;
  try {
    srcImageData = srcCtx.getImageData(0, 0, srcScaledW, srcScaledH);
  } catch {
    // Tainted canvas fallback: draw source cleanly without throwing
    ctx.drawImage(
      sourceImage,
      recipe.crop.left * srcW,
      recipe.crop.top * srcH,
      cropWFrac * srcW,
      cropHFrac * srcH,
      0,
      0,
      outW,
      outH,
    );
    return true;
  }

  const outImageData = ctx.createImageData(outW, outH);
  const srcPixels = srcImageData.data;
  const outPixels = outImageData.data;
  const srcAspect = srcScaledW / srcScaledH;
  const luts = buildToneCurveLuts(recipe.toneCurve);
  const hasSplit =
    typeof splitRatio === "number" &&
    Number.isFinite(splitRatio) &&
    splitRatio >= 0 &&
    splitRatio <= 1;

  for (let y = 0; y < outH; y++) {
    const v = outH > 1 ? y / (outH - 1) : 0;
    for (let x = 0; x < outW; x++) {
      const u = outW > 1 ? x / (outW - 1) : 0;
      const [su, sv] = mapCropUv(u, v, srcAspect, recipe);
      const baseRgb = sampleBilinearRgba(
        srcPixels,
        srcScaledW,
        srcScaledH,
        su,
        sv,
      );

      const isBeforeSide = hasSplit && u < (splitRatio as number);
      const [r, g, b] = isBeforeSide
        ? baseRgb
        : applyFullRecipePixel(baseRgb, u, v, x, y, recipe, luts);

      const outIdx = (y * outW + x) * 4;
      outPixels[outIdx] = Math.round(clamp01(r) * 255);
      outPixels[outIdx + 1] = Math.round(clamp01(g) * 255);
      outPixels[outIdx + 2] = Math.round(clamp01(b) * 255);
      outPixels[outIdx + 3] = 255;
    }
  }

  ctx.putImageData(outImageData, 0, 0);
  return true;
}
