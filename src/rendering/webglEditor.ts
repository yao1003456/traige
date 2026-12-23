import { sanitizeEditRecipe, type EditRecipe } from "../types/triage";
import {
  buildToneCurveRgba8Bytes,
  renderCanvas2DFallback,
  type CanvasSourceImage,
} from "./colorMath";

export type ActiveRendererBackend = "webgl2" | "canvas2d" | "previewFallback";

export interface RenderResult {
  backend: ActiveRendererBackend;
  width: number;
  height: number;
}

const VERTEX_SHADER_SOURCE = `#version 300 es
precision highp float;

layout(location = 0) in vec2 a_pos;
out vec2 v_uv;

void main() {
  v_uv = vec2(a_pos.x * 0.5 + 0.5, 0.5 - a_pos.y * 0.5);
  gl_Position = vec4(a_pos, 0.0, 1.0);
}
`;

const FRAGMENT_SHADER_SOURCE = `#version 300 es
precision highp float;

in vec2 v_uv;
out vec4 outColor;

uniform sampler2D u_image;
uniform sampler2D u_curveLut;

uniform vec4 u_cropRect; // left, top, right, bottom
uniform float u_cropAngleDeg;
uniform float u_srcAspect;
uniform float u_splitRatio; // < 0 means disabled
uniform vec2 u_outSize;

// Stage B
uniform float u_exposure;
uniform float u_temp;
uniform float u_tint;

// Stage C1..C3, C7
uniform float u_contrast;
uniform float u_highlights;
uniform float u_shadows;
uniform float u_whites;
uniform float u_blacks;
uniform float u_vibrance;
uniform float u_saturation;

// Stage C5: 8 bands (hue, sat, lum)
uniform vec3 u_hsl[8];

// Stage C6: 3-way color grading
uniform vec3 u_cgShadows;
uniform vec3 u_cgMidtones;
uniform vec3 u_cgHighlights;
uniform float u_cgBlending;
uniform float u_cgBalance;

// Stage D
uniform vec3 u_vignette; // amount, midpoint, feather
uniform vec3 u_grain;    // amount, size, roughness

float srgbToLinear(float c) {
  float x = clamp(c, 0.0, 1.0);
  return x <= 0.04045 ? x / 12.92 : pow((x + 0.055) / 1.055, 2.4);
}

float linearToSrgb(float c) {
  float x = clamp(c, 0.0, 1.0);
  return x <= 0.0031308 ? 12.92 * x : 1.055 * pow(x, 1.0 / 2.4) - 0.055;
}

vec3 rgbToHsl(vec3 c) {
  float maxC = max(c.r, max(c.g, c.b));
  float minC = min(c.r, min(c.g, c.b));
  float l = (maxC + minC) * 0.5;
  float d = maxC - minC;
  if (d <= 1e-6) {
    return vec3(0.0, 0.0, l);
  }
  float s = l > 0.5 ? d / max(1e-6, 2.0 - maxC - minC) : d / max(1e-6, maxC + minC);
  float h = 0.0;
  if (maxC == c.r) {
    h = (c.g - c.b) / d + (c.g < c.b ? 6.0 : 0.0);
  } else if (maxC == c.g) {
    h = (c.b - c.r) / d + 2.0;
  } else {
    h = (c.r - c.g) / d + 4.0;
  }
  h = mod(h * 60.0, 360.0);
  return vec3(h, clamp(s, 0.0, 1.0), clamp(l, 0.0, 1.0));
}

float hueToRgb(float p, float q, float t) {
  float tt = t;
  if (tt < 0.0) tt += 1.0;
  if (tt > 1.0) tt -= 1.0;
  if (tt < 1.0 / 6.0) return p + (q - p) * 6.0 * tt;
  if (tt < 0.5) return q;
  if (tt < 2.0 / 3.0) return p + (q - p) * (2.0 / 3.0 - tt) * 6.0;
  return p;
}

vec3 hslToRgb(float hDeg, float s, float l) {
  float ss = clamp(s, 0.0, 1.0);
  float ll = clamp(l, 0.0, 1.0);
  if (ss <= 1e-6) {
    return vec3(ll);
  }
  float h = mod(mod(hDeg, 360.0) + 360.0, 360.0) / 360.0;
  float q = ll < 0.5 ? ll * (1.0 + ss) : ll + ss - ll * ss;
  float p = 2.0 * ll - q;
  return clamp(vec3(
    hueToRgb(p, q, h + 1.0 / 3.0),
    hueToRgb(p, q, h),
    hueToRgb(p, q, h - 1.0 / 3.0)
  ), 0.0, 1.0);
}

vec3 wheelTint(vec3 wheel) {
  vec3 pureRgb = hslToRgb(wheel.x, 1.0, 0.5);
  float m = dot(pureRgb, vec3(0.2126, 0.7152, 0.0722));
  float scale = (wheel.y / 100.0) * 0.35;
  return (pureRgb - vec3(m)) * scale;
}

float hashGrain(vec2 p) {
  return fract(sin(dot(p, vec2(12.9898, 78.233))) * 43758.5453);
}

void main() {
  // Stage A: Crop & Straighten
  float cu = u_cropRect.x + v_uv.x * (u_cropRect.z - u_cropRect.x);
  float cv = u_cropRect.y + v_uv.y * (u_cropRect.w - u_cropRect.y);
  vec2 srcUv = vec2(cu, cv);
  if (abs(u_cropAngleDeg) >= 1e-4) {
    float rad = radians(-u_cropAngleDeg);
    float cosA = cos(rad);
    float sinA = sin(rad);
    vec2 d = vec2((cu - 0.5) * u_srcAspect, cv - 0.5);
    vec2 r = vec2(d.x * cosA - d.y * sinA, d.x * sinA + d.y * cosA);
    srcUv = vec2(r.x / u_srcAspect + 0.5, r.y + 0.5);
  }
  srcUv = clamp(srcUv, 0.0, 1.0);

  vec3 rgb = texture(u_image, srcUv).rgb;

  // Before/After split view
  if (u_splitRatio >= 0.0 && v_uv.x < u_splitRatio) {
    outColor = vec4(rgb, 1.0);
    return;
  }

  // Stage B: Base Exposure & WB
  float expMult = pow(2.0, u_exposure);
  float t = u_temp / 100.0;
  float g = u_tint / 100.0;
  vec3 rawGains = vec3(
    clamp(1.0 + 0.28 * t + 0.08 * g, 0.1, 4.0),
    clamp(1.0 - 0.22 * g, 0.1, 4.0),
    clamp(1.0 - 0.28 * t + 0.08 * g, 0.1, 4.0)
  );
  float lumaNorm = dot(rawGains, vec3(0.2126, 0.7152, 0.0722));
  vec3 lin = vec3(srgbToLinear(rgb.r), srgbToLinear(rgb.g), srgbToLinear(rgb.b));
  lin = clamp(lin * expMult * (rawGains / lumaNorm), 0.0, 1.0);
  rgb = vec3(linearToSrgb(lin.r), linearToSrgb(lin.g), linearToSrgb(lin.b));

  // Stage C1: Whites & Blacks
  float blk = (u_blacks / 100.0) * 0.15;
  float wht = (u_whites / 100.0) * 0.15;
  float wbDenom = max(0.05, 1.0 + blk - wht);
  rgb = clamp((rgb + blk) / wbDenom, 0.0, 1.0);

  // Stage C2: Shadows & Highlights
  float ySH = dot(rgb, vec3(0.2126, 0.7152, 0.0722));
  float shadowW = pow(clamp(1.0 - ySH, 0.0, 1.0), 2.0);
  float highW = pow(clamp(ySH, 0.0, 1.0), 2.0);
  float shDelta = (u_shadows / 100.0) * 0.35 * shadowW + (u_highlights / 100.0) * 0.35 * highW;
  rgb = clamp(rgb + shDelta, 0.0, 1.0);

  // Stage C3: Contrast
  float contrastFactor = 1.0 + (u_contrast / 100.0) * 0.65;
  rgb = clamp((rgb - 0.5) * contrastFactor + 0.5, 0.0, 1.0);

  // Stage C4: Tone Curve LUT (A = master rgb, R/G/B = channels)
  float mR = texture(u_curveLut, vec2((rgb.r * 255.0 + 0.5) / 256.0, 0.5)).a;
  float mG = texture(u_curveLut, vec2((rgb.g * 255.0 + 0.5) / 256.0, 0.5)).a;
  float mB = texture(u_curveLut, vec2((rgb.b * 255.0 + 0.5) / 256.0, 0.5)).a;
  rgb.r = texture(u_curveLut, vec2((mR * 255.0 + 0.5) / 256.0, 0.5)).r;
  rgb.g = texture(u_curveLut, vec2((mG * 255.0 + 0.5) / 256.0, 0.5)).g;
  rgb.b = texture(u_curveLut, vec2((mB * 255.0 + 0.5) / 256.0, 0.5)).b;

  // Stage C5: 8-Band HSL
  vec3 hsl = rgbToHsl(rgb);
  if (hsl.y <= 1e-5) {
    float dlAvg = 0.0;
    for (int i = 0; i < 8; i++) {
      dlAvg += u_hsl[i].z;
    }
    dlAvg /= 8.0;
    float nextL = clamp(hsl.z + (dlAvg / 100.0) * 0.25 * (1.0 - abs(2.0 * hsl.z - 1.0)), 0.0, 1.0);
    rgb = vec3(nextL);
  } else {
    float centers[9] = float[9](0.0, 30.0, 60.0, 120.0, 180.0, 240.0, 275.0, 315.0, 360.0);
    int idxMap[9] = int[9](0, 1, 2, 3, 4, 5, 6, 7, 0);
    vec3 shift = vec3(0.0);
    for (int i = 0; i < 8; i++) {
      if (hsl.x >= centers[i] && hsl.x <= centers[i + 1]) {
        float w = (hsl.x - centers[i]) / (centers[i + 1] - centers[i]);
        shift = mix(u_hsl[idxMap[i]], u_hsl[idxMap[i + 1]], w);
        break;
      }
    }
    float nextH = mod(mod(hsl.x + (shift.x / 100.0) * 30.0, 360.0) + 360.0, 360.0);
    float nextS = clamp(hsl.y * (1.0 + shift.y / 100.0), 0.0, 1.0);
    float nextL = clamp(hsl.z + (shift.z / 100.0) * 0.25 * (1.0 - abs(2.0 * hsl.z - 1.0)), 0.0, 1.0);
    rgb = hslToRgb(nextH, nextS, nextL);
  }

  // Stage C6: 3-Way Color Grading
  float yCG = dot(rgb, vec3(0.2126, 0.7152, 0.0722));
  float pivot = clamp(0.5 - u_cgBalance / 200.0, 0.1, 0.9);
  float halfW = clamp(0.15 + 0.35 * (u_cgBlending / 100.0), 0.15, 0.50);
  float wShad = 1.0 - smoothstep(0.0, pivot + halfW * 0.5, yCG);
  float wHigh = smoothstep(pivot - halfW * 0.5, 1.0, yCG);
  float wMid = max(0.0, 1.0 - wShad - wHigh);
  float wSum = max(1e-6, wShad + wMid + wHigh);
  wShad /= wSum;
  wMid /= wSum;
  wHigh /= wSum;

  vec3 cgDelta =
    wShad * (wheelTint(u_cgShadows) + vec3((u_cgShadows.z / 100.0) * 0.18)) +
    wMid * (wheelTint(u_cgMidtones) + vec3((u_cgMidtones.z / 100.0) * 0.18)) +
    wHigh * (wheelTint(u_cgHighlights) + vec3((u_cgHighlights.z / 100.0) * 0.18));
  rgb = clamp(rgb + cgDelta, 0.0, 1.0);

  // Stage C7: Vibrance & Saturation
  float maxC = max(rgb.r, max(rgb.g, rgb.b));
  float minC = min(rgb.r, min(rgb.g, rgb.b));
  float satEst = maxC - minC;
  float ySat = dot(rgb, vec3(0.2126, 0.7152, 0.0722));
  float vibAmount = (u_vibrance / 100.0) * (1.0 - satEst);
  float satMult = clamp(1.0 + (u_saturation / 100.0) + vibAmount, 0.0, 2.5);
  rgb = clamp(mix(vec3(ySat), rgb, satMult), 0.0, 1.0);

  // Stage D: Vignette
  if (abs(u_vignette.x) > 1e-4) {
    float dist = min(1.0, length(v_uv - vec2(0.5)) / 0.7071067811865476);
    float mid = u_vignette.y / 100.0;
    float featherW = max(0.05, (u_vignette.z / 100.0) * 0.6);
    float mask = smoothstep(mid - featherW * 0.5, mid + featherW * 0.5, dist);
    float vignMult = 1.0 + (u_vignette.x / 100.0) * 0.75 * mask;
    rgb = clamp(rgb * vignMult, 0.0, 1.0);
  }

  // Stage D: Grain
  if (u_grain.x > 1e-4) {
    float sizePx = 1.0 + (u_grain.y / 100.0) * 3.0;
    vec2 pxCoord = v_uv * max(u_outSize - vec2(1.0), vec2(1.0));
    vec2 gridCoord = floor(pxCoord / sizePx);
    float coarse = hashGrain(gridCoord) * 2.0 - 1.0;
    float fine = hashGrain(floor(pxCoord)) * 2.0 - 1.0;
    float roughMix = u_grain.z / 100.0;
    float noise = coarse * (1.0 - roughMix * 0.5) + fine * (roughMix * 0.5);
    float yGr = dot(rgb, vec3(0.2126, 0.7152, 0.0722));
    float midBell = 4.0 * yGr * (1.0 - yGr);
    float gDelta = noise * midBell * (u_grain.x / 100.0) * 0.12;
    rgb = clamp(rgb + gDelta, 0.0, 1.0);
  }

  outColor = vec4(rgb, 1.0);
}
`;

export function loadImageForEditor(url: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.crossOrigin = "anonymous";
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error(`Failed to load preview image: ${url}`));
    img.src = url;
  });
}

function getSourceDims(source: CanvasSourceImage): { width: number; height: number } {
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

function compileShader(
  gl: WebGL2RenderingContext,
  type: number,
  source: string,
): WebGLShader | null {
  const shader = gl.createShader(type);
  if (!shader) {
    return null;
  }
  gl.shaderSource(shader, source);
  gl.compileShader(shader);
  if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
    gl.deleteShader(shader);
    return null;
  }
  return shader;
}

export class WebGLEditorRenderer {
  private canvas: HTMLCanvasElement;
  private gl: WebGL2RenderingContext | null = null;
  private program: WebGLProgram | null = null;
  private vao: WebGLVertexArrayObject | null = null;
  private vbo: WebGLBuffer | null = null;
  private imageTex: WebGLTexture | null = null;
  private curveTex: WebGLTexture | null = null;
  private uploadedSource: CanvasSourceImage | null = null;
  private webglDisabled = false;
  private uniforms: Record<string, WebGLUniformLocation | null> = {};

  constructor(canvas: HTMLCanvasElement, options?: { forceCanvas2D?: boolean }) {
    this.canvas = canvas;
    if (options?.forceCanvas2D) {
      this.webglDisabled = true;
      return;
    }
    this.initWebGL();
  }

  private initWebGL(): void {
    let gl: WebGL2RenderingContext | null = null;
    try {
      gl = this.canvas.getContext("webgl2", {
        alpha: false,
        antialias: false,
        premultipliedAlpha: false,
        preserveDrawingBuffer: true,
      });
    } catch {
      gl = null;
    }

    if (!gl) {
      this.webglDisabled = true;
      return;
    }

    const vs = compileShader(gl, gl.VERTEX_SHADER, VERTEX_SHADER_SOURCE);
    const fs = compileShader(gl, gl.FRAGMENT_SHADER, FRAGMENT_SHADER_SOURCE);
    if (!vs || !fs) {
      if (vs) gl.deleteShader(vs);
      if (fs) gl.deleteShader(fs);
      this.webglDisabled = true;
      return;
    }

    const program = gl.createProgram();
    if (!program) {
      gl.deleteShader(vs);
      gl.deleteShader(fs);
      this.webglDisabled = true;
      return;
    }
    gl.attachShader(program, vs);
    gl.attachShader(program, fs);
    gl.linkProgram(program);
    gl.deleteShader(vs);
    gl.deleteShader(fs);

    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
      gl.deleteProgram(program);
      this.webglDisabled = true;
      return;
    }

    const vao = gl.createVertexArray();
    const vbo = gl.createBuffer();
    if (!vao || !vbo) {
      gl.deleteProgram(program);
      this.webglDisabled = true;
      return;
    }

    gl.bindVertexArray(vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, vbo);
    gl.bufferData(
      gl.ARRAY_BUFFER,
      new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]),
      gl.STATIC_DRAW,
    );
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
    gl.bindVertexArray(null);

    const imageTex = gl.createTexture();
    const curveTex = gl.createTexture();
    if (!imageTex || !curveTex) {
      this.webglDisabled = true;
      return;
    }

    gl.bindTexture(gl.TEXTURE_2D, imageTex);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);

    gl.bindTexture(gl.TEXTURE_2D, curveTex);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);

    const uniformNames = [
      "u_image",
      "u_curveLut",
      "u_cropRect",
      "u_cropAngleDeg",
      "u_srcAspect",
      "u_splitRatio",
      "u_outSize",
      "u_exposure",
      "u_temp",
      "u_tint",
      "u_contrast",
      "u_highlights",
      "u_shadows",
      "u_whites",
      "u_blacks",
      "u_vibrance",
      "u_saturation",
      "u_hsl[0]",
      "u_hsl[1]",
      "u_hsl[2]",
      "u_hsl[3]",
      "u_hsl[4]",
      "u_hsl[5]",
      "u_hsl[6]",
      "u_hsl[7]",
      "u_cgShadows",
      "u_cgMidtones",
      "u_cgHighlights",
      "u_cgBlending",
      "u_cgBalance",
      "u_vignette",
      "u_grain",
    ];

    for (const name of uniformNames) {
      this.uniforms[name] = gl.getUniformLocation(program, name);
    }

    this.gl = gl;
    this.program = program;
    this.vao = vao;
    this.vbo = vbo;
    this.imageTex = imageTex;
    this.curveTex = curveTex;
  }

  public isWebGL2Active(): boolean {
    return !this.webglDisabled && this.gl !== null;
  }

  public render(
    sourceImage: CanvasSourceImage,
    rawRecipe: EditRecipe,
    splitRatio?: number | null,
  ): RenderResult {
    const recipe = sanitizeEditRecipe(rawRecipe);
    const { width: srcW, height: srcH } = getSourceDims(sourceImage);
    const cropWFrac = Math.max(0.05, recipe.crop.right - recipe.crop.left);
    const cropHFrac = Math.max(0.05, recipe.crop.bottom - recipe.crop.top);
    const targetW = Math.max(1, Math.round(srcW * cropWFrac));
    const targetH = Math.max(1, Math.round(srcH * cropHFrac));
    const maxEdge = 1600;
    const scale =
      Math.max(targetW, targetH) > maxEdge
        ? maxEdge / Math.max(targetW, targetH)
        : 1;
    const outW = Math.max(1, Math.round(targetW * scale));
    const outH = Math.max(1, Math.round(targetH * scale));

    if (this.webglDisabled || !this.gl || !this.program) {
      const ok = renderCanvas2DFallback(
        this.canvas,
        sourceImage,
        recipe,
        splitRatio,
      );
      return {
        backend: ok ? "canvas2d" : "previewFallback",
        width: this.canvas.width || outW,
        height: this.canvas.height || outH,
      };
    }

    const gl = this.gl;
    try {
      if (this.canvas.width !== outW) this.canvas.width = outW;
      if (this.canvas.height !== outH) this.canvas.height = outH;

      gl.viewport(0, 0, outW, outH);
      gl.useProgram(this.program);

      if (this.uploadedSource !== sourceImage) {
        gl.activeTexture(gl.TEXTURE0);
        gl.bindTexture(gl.TEXTURE_2D, this.imageTex);
        gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, 0);
        gl.texImage2D(
          gl.TEXTURE_2D,
          0,
          gl.RGBA,
          gl.RGBA,
          gl.UNSIGNED_BYTE,
          sourceImage,
        );
        this.uploadedSource = sourceImage;
      }

      const curveBytes = buildToneCurveRgba8Bytes(recipe.toneCurve);
      gl.activeTexture(gl.TEXTURE1);
      gl.bindTexture(gl.TEXTURE_2D, this.curveTex);
      gl.texImage2D(
        gl.TEXTURE_2D,
        0,
        gl.RGBA,
        256,
        1,
        0,
        gl.RGBA,
        gl.UNSIGNED_BYTE,
        curveBytes,
      );

      gl.uniform1i(this.uniforms.u_image, 0);
      gl.uniform1i(this.uniforms.u_curveLut, 1);

      gl.uniform4f(
        this.uniforms.u_cropRect,
        recipe.crop.left,
        recipe.crop.top,
        recipe.crop.right,
        recipe.crop.bottom,
      );
      gl.uniform1f(this.uniforms.u_cropAngleDeg, recipe.crop.angle);
      gl.uniform1f(this.uniforms.u_srcAspect, srcW / Math.max(1, srcH));
      gl.uniform1f(
        this.uniforms.u_splitRatio,
        typeof splitRatio === "number" && Number.isFinite(splitRatio)
          ? splitRatio
          : -1,
      );
      gl.uniform2f(this.uniforms.u_outSize, outW, outH);

      gl.uniform1f(this.uniforms.u_exposure, recipe.exposure);
      gl.uniform1f(this.uniforms.u_temp, recipe.temp);
      gl.uniform1f(this.uniforms.u_tint, recipe.tint);

      gl.uniform1f(this.uniforms.u_contrast, recipe.contrast);
      gl.uniform1f(this.uniforms.u_highlights, recipe.highlights);
      gl.uniform1f(this.uniforms.u_shadows, recipe.shadows);
      gl.uniform1f(this.uniforms.u_whites, recipe.whites);
      gl.uniform1f(this.uniforms.u_blacks, recipe.blacks);
      gl.uniform1f(this.uniforms.u_vibrance, recipe.vibrance);
      gl.uniform1f(this.uniforms.u_saturation, recipe.saturation);

      const bands = [
        recipe.hsl.red,
        recipe.hsl.orange,
        recipe.hsl.yellow,
        recipe.hsl.green,
        recipe.hsl.aqua,
        recipe.hsl.blue,
        recipe.hsl.purple,
        recipe.hsl.magenta,
      ];
      bands.forEach((b, i) => {
        gl.uniform3f(
          this.uniforms[`u_hsl[${i}]`],
          b.hue,
          b.saturation,
          b.luminance,
        );
      });

      gl.uniform3f(
        this.uniforms.u_cgShadows,
        recipe.colorGrading.shadows.hue,
        recipe.colorGrading.shadows.saturation,
        recipe.colorGrading.shadows.luminance,
      );
      gl.uniform3f(
        this.uniforms.u_cgMidtones,
        recipe.colorGrading.midtones.hue,
        recipe.colorGrading.midtones.saturation,
        recipe.colorGrading.midtones.luminance,
      );
      gl.uniform3f(
        this.uniforms.u_cgHighlights,
        recipe.colorGrading.highlights.hue,
        recipe.colorGrading.highlights.saturation,
        recipe.colorGrading.highlights.luminance,
      );
      gl.uniform1f(this.uniforms.u_cgBlending, recipe.colorGrading.blending);
      gl.uniform1f(this.uniforms.u_cgBalance, recipe.colorGrading.balance);

      gl.uniform3f(
        this.uniforms.u_vignette,
        recipe.vignette.amount,
        recipe.vignette.midpoint,
        recipe.vignette.feather,
      );
      gl.uniform3f(
        this.uniforms.u_grain,
        recipe.grain.amount,
        recipe.grain.size,
        recipe.grain.roughness,
      );

      gl.bindVertexArray(this.vao);
      gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
      gl.bindVertexArray(null);

      return { backend: "webgl2", width: outW, height: outH };
    } catch {
      // SecurityError on texImage2D or context loss -> fallback cleanly
      this.webglDisabled = true;
      return { backend: "previewFallback", width: outW, height: outH };
    }
  }

  public dispose(): void {
    const gl = this.gl;
    if (!gl) {
      return;
    }
    if (this.imageTex) gl.deleteTexture(this.imageTex);
    if (this.curveTex) gl.deleteTexture(this.curveTex);
    if (this.vbo) gl.deleteBuffer(this.vbo);
    if (this.vao) gl.deleteVertexArray(this.vao);
    if (this.program) gl.deleteProgram(this.program);
    this.gl = null;
    this.uploadedSource = null;
  }
}
