use image::{Rgb, RgbImage};
use serde::{Deserialize, Serialize};

pub const MIN_CROP_SPAN: f32 = 0.05;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct CurvePoint {
    pub x: f32,
    pub y: f32,
}

fn default_curve_points() -> Vec<CurvePoint> {
    vec![
        CurvePoint { x: 0.0, y: 0.0 },
        CurvePoint { x: 1.0, y: 1.0 },
    ]
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ToneCurve {
    pub rgb: Vec<CurvePoint>,
    pub red: Vec<CurvePoint>,
    pub green: Vec<CurvePoint>,
    pub blue: Vec<CurvePoint>,
}

impl Default for ToneCurve {
    fn default() -> Self {
        Self {
            rgb: default_curve_points(),
            red: default_curve_points(),
            green: default_curve_points(),
            blue: default_curve_points(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct HslBand {
    pub hue: f32,
    pub saturation: f32,
    pub luminance: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct HslAdjustments {
    pub red: HslBand,
    pub orange: HslBand,
    pub yellow: HslBand,
    pub green: HslBand,
    pub aqua: HslBand,
    pub blue: HslBand,
    pub purple: HslBand,
    pub magenta: HslBand,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct ColorWheel {
    pub hue: f32,
    pub saturation: f32,
    pub luminance: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ColorGrading3Way {
    pub shadows: ColorWheel,
    pub midtones: ColorWheel,
    pub highlights: ColorWheel,
    pub blending: f32,
    pub balance: f32,
}

impl Default for ColorGrading3Way {
    fn default() -> Self {
        Self {
            shadows: ColorWheel::default(),
            midtones: ColorWheel::default(),
            highlights: ColorWheel::default(),
            blending: 50.0,
            balance: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct VignetteSettings {
    pub amount: f32,
    pub midpoint: f32,
    pub feather: f32,
}

impl Default for VignetteSettings {
    fn default() -> Self {
        Self {
            amount: 0.0,
            midpoint: 50.0,
            feather: 50.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GrainSettings {
    pub amount: f32,
    pub size: f32,
    pub roughness: f32,
}

impl Default for GrainSettings {
    fn default() -> Self {
        Self {
            amount: 0.0,
            size: 25.0,
            roughness: 50.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CropSettings {
    pub top: f32,
    pub left: f32,
    pub bottom: f32,
    pub right: f32,
    pub angle: f32,
    pub aspect_ratio: Option<String>,
}

impl Default for CropSettings {
    fn default() -> Self {
        Self {
            top: 0.0,
            left: 0.0,
            bottom: 1.0,
            right: 1.0,
            angle: 0.0,
            aspect_ratio: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct EditRecipe {
    pub version: u32,
    pub preset_name: Option<String>,
    pub exposure: f32,
    pub contrast: f32,
    pub highlights: f32,
    pub shadows: f32,
    pub whites: f32,
    pub blacks: f32,
    pub temp: f32,
    pub tint: f32,
    pub vibrance: f32,
    pub saturation: f32,
    pub tone_curve: ToneCurve,
    pub hsl: HslAdjustments,
    pub color_grading: ColorGrading3Way,
    pub vignette: VignetteSettings,
    pub grain: GrainSettings,
    pub crop: CropSettings,
}

impl Default for EditRecipe {
    fn default() -> Self {
        Self {
            version: 1,
            preset_name: None,
            exposure: 0.0,
            contrast: 0.0,
            highlights: 0.0,
            shadows: 0.0,
            whites: 0.0,
            blacks: 0.0,
            temp: 0.0,
            tint: 0.0,
            vibrance: 0.0,
            saturation: 0.0,
            tone_curve: ToneCurve::default(),
            hsl: HslAdjustments::default(),
            color_grading: ColorGrading3Way::default(),
            vignette: VignetteSettings::default(),
            grain: GrainSettings::default(),
            crop: CropSettings::default(),
        }
    }
}

fn clamp_finite(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

fn approx_eq(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1e-5
}

fn sanitize_hsl_band(band: HslBand) -> HslBand {
    HslBand {
        hue: clamp_finite(band.hue, -100.0, 100.0, 0.0),
        saturation: clamp_finite(band.saturation, -100.0, 100.0, 0.0),
        luminance: clamp_finite(band.luminance, -100.0, 100.0, 0.0),
    }
}

fn sanitize_color_wheel(wheel: ColorWheel) -> ColorWheel {
    ColorWheel {
        hue: clamp_finite(wheel.hue, 0.0, 360.0, 0.0),
        saturation: clamp_finite(wheel.saturation, 0.0, 100.0, 0.0),
        luminance: clamp_finite(wheel.luminance, -100.0, 100.0, 0.0),
    }
}

fn sanitize_curve_channel(points: &[CurvePoint]) -> Vec<CurvePoint> {
    let mut cleaned: Vec<CurvePoint> = points
        .iter()
        .filter(|pt| pt.x.is_finite() && pt.y.is_finite())
        .map(|pt| CurvePoint {
            x: pt.x.clamp(0.0, 1.0),
            y: pt.y.clamp(0.0, 1.0),
        })
        .collect();

    if cleaned.is_empty() {
        return default_curve_points();
    }

    cleaned.sort_by(|a, b| a.x.total_cmp(&b.x));

    let mut deduped: Vec<CurvePoint> = Vec::with_capacity(cleaned.len());
    for pt in cleaned {
        if let Some(last) = deduped.last_mut() {
            if (pt.x - last.x).abs() < 1e-5 {
                last.y = pt.y;
                continue;
            }
        }
        deduped.push(pt);
    }

    if deduped.len() == 1 {
        let only = deduped[0];
        let mut out = Vec::with_capacity(3);
        if only.x > 1e-4 {
            out.push(CurvePoint { x: 0.0, y: 0.0 });
        }
        out.push(only);
        if only.x < 1.0 - 1e-4 {
            out.push(CurvePoint { x: 1.0, y: 1.0 });
        }
        return out;
    }

    deduped
}

fn sanitize_span(start: f32, end: f32, default_start: f32, default_end: f32) -> (f32, f32) {
    let mut a = clamp_finite(start, 0.0, 1.0, default_start);
    let mut b = clamp_finite(end, 0.0, 1.0, default_end);
    if a > b {
        std::mem::swap(&mut a, &mut b);
    }
    if b - a < MIN_CROP_SPAN {
        if a <= 1.0 - MIN_CROP_SPAN {
            b = (a + MIN_CROP_SPAN).min(1.0);
        } else {
            a = (b - MIN_CROP_SPAN).max(0.0);
            if b - a < MIN_CROP_SPAN {
                a = 1.0 - MIN_CROP_SPAN;
                b = 1.0;
            }
        }
    }
    (a, b)
}

fn is_band_identity(b: &HslBand) -> bool {
    approx_eq(b.hue, 0.0) && approx_eq(b.saturation, 0.0) && approx_eq(b.luminance, 0.0)
}

fn is_wheel_identity(w: &ColorWheel) -> bool {
    approx_eq(w.hue, 0.0) && approx_eq(w.saturation, 0.0) && approx_eq(w.luminance, 0.0)
}

fn is_curve_identity(points: &[CurvePoint]) -> bool {
    if points.len() < 2 {
        return true;
    }
    points
        .iter()
        .all(|p| p.x.is_finite() && p.y.is_finite() && approx_eq(p.x, p.y))
        && approx_eq(points[0].x, 0.0)
        && approx_eq(points[points.len() - 1].x, 1.0)
}

impl EditRecipe {
    pub fn sanitized(&self) -> Self {
        let preset_name = self
            .preset_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);

        let (left, right) = sanitize_span(self.crop.left, self.crop.right, 0.0, 1.0);
        let (top, bottom) = sanitize_span(self.crop.top, self.crop.bottom, 0.0, 1.0);
        let aspect_ratio = self
            .crop
            .aspect_ratio
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);

        Self {
            version: if self.version == 0 { 1 } else { self.version },
            preset_name,
            exposure: clamp_finite(self.exposure, -5.0, 5.0, 0.0),
            contrast: clamp_finite(self.contrast, -100.0, 100.0, 0.0),
            highlights: clamp_finite(self.highlights, -100.0, 100.0, 0.0),
            shadows: clamp_finite(self.shadows, -100.0, 100.0, 0.0),
            whites: clamp_finite(self.whites, -100.0, 100.0, 0.0),
            blacks: clamp_finite(self.blacks, -100.0, 100.0, 0.0),
            temp: clamp_finite(self.temp, -100.0, 100.0, 0.0),
            tint: clamp_finite(self.tint, -100.0, 100.0, 0.0),
            vibrance: clamp_finite(self.vibrance, -100.0, 100.0, 0.0),
            saturation: clamp_finite(self.saturation, -100.0, 100.0, 0.0),
            tone_curve: ToneCurve {
                rgb: sanitize_curve_channel(&self.tone_curve.rgb),
                red: sanitize_curve_channel(&self.tone_curve.red),
                green: sanitize_curve_channel(&self.tone_curve.green),
                blue: sanitize_curve_channel(&self.tone_curve.blue),
            },
            hsl: HslAdjustments {
                red: sanitize_hsl_band(self.hsl.red),
                orange: sanitize_hsl_band(self.hsl.orange),
                yellow: sanitize_hsl_band(self.hsl.yellow),
                green: sanitize_hsl_band(self.hsl.green),
                aqua: sanitize_hsl_band(self.hsl.aqua),
                blue: sanitize_hsl_band(self.hsl.blue),
                purple: sanitize_hsl_band(self.hsl.purple),
                magenta: sanitize_hsl_band(self.hsl.magenta),
            },
            color_grading: ColorGrading3Way {
                shadows: sanitize_color_wheel(self.color_grading.shadows),
                midtones: sanitize_color_wheel(self.color_grading.midtones),
                highlights: sanitize_color_wheel(self.color_grading.highlights),
                blending: clamp_finite(self.color_grading.blending, 0.0, 100.0, 50.0),
                balance: clamp_finite(self.color_grading.balance, -100.0, 100.0, 0.0),
            },
            vignette: VignetteSettings {
                amount: clamp_finite(self.vignette.amount, -100.0, 100.0, 0.0),
                midpoint: clamp_finite(self.vignette.midpoint, 0.0, 100.0, 50.0),
                feather: clamp_finite(self.vignette.feather, 0.0, 100.0, 50.0),
            },
            grain: GrainSettings {
                amount: clamp_finite(self.grain.amount, 0.0, 100.0, 0.0),
                size: clamp_finite(self.grain.size, 0.0, 100.0, 25.0),
                roughness: clamp_finite(self.grain.roughness, 0.0, 100.0, 50.0),
            },
            crop: CropSettings {
                top,
                left,
                bottom,
                right,
                angle: clamp_finite(self.crop.angle, -45.0, 45.0, 0.0),
                aspect_ratio,
            },
        }
    }

    pub fn is_identity(&self) -> bool {
        approx_eq(self.exposure, 0.0)
            && approx_eq(self.contrast, 0.0)
            && approx_eq(self.highlights, 0.0)
            && approx_eq(self.shadows, 0.0)
            && approx_eq(self.whites, 0.0)
            && approx_eq(self.blacks, 0.0)
            && approx_eq(self.temp, 0.0)
            && approx_eq(self.tint, 0.0)
            && approx_eq(self.vibrance, 0.0)
            && approx_eq(self.saturation, 0.0)
            && is_curve_identity(&self.tone_curve.rgb)
            && is_curve_identity(&self.tone_curve.red)
            && is_curve_identity(&self.tone_curve.green)
            && is_curve_identity(&self.tone_curve.blue)
            && is_band_identity(&self.hsl.red)
            && is_band_identity(&self.hsl.orange)
            && is_band_identity(&self.hsl.yellow)
            && is_band_identity(&self.hsl.green)
            && is_band_identity(&self.hsl.aqua)
            && is_band_identity(&self.hsl.blue)
            && is_band_identity(&self.hsl.purple)
            && is_band_identity(&self.hsl.magenta)
            && is_wheel_identity(&self.color_grading.shadows)
            && is_wheel_identity(&self.color_grading.midtones)
            && is_wheel_identity(&self.color_grading.highlights)
            && approx_eq(self.color_grading.blending, 50.0)
            && approx_eq(self.color_grading.balance, 0.0)
            && approx_eq(self.vignette.amount, 0.0)
            && approx_eq(self.vignette.midpoint, 50.0)
            && approx_eq(self.vignette.feather, 50.0)
            && approx_eq(self.grain.amount, 0.0)
            && approx_eq(self.grain.size, 25.0)
            && approx_eq(self.grain.roughness, 50.0)
            && approx_eq(self.crop.top, 0.0)
            && approx_eq(self.crop.left, 0.0)
            && approx_eq(self.crop.bottom, 1.0)
            && approx_eq(self.crop.right, 1.0)
            && approx_eq(self.crop.angle, 0.0)
    }

    pub fn is_crop_identity(&self) -> bool {
        approx_eq(self.crop.top, 0.0)
            && approx_eq(self.crop.left, 0.0)
            && approx_eq(self.crop.bottom, 1.0)
            && approx_eq(self.crop.right, 1.0)
            && approx_eq(self.crop.angle, 0.0)
    }
}

#[derive(Debug, Clone)]
pub struct ToneCurveLuts {
    pub rgb: [f32; 256],
    pub red: [f32; 256],
    pub green: [f32; 256],
    pub blue: [f32; 256],
}

impl ToneCurveLuts {
    pub fn from_tone_curve(curve: &ToneCurve) -> Self {
        Self {
            rgb: sample_tone_curve_lut_256(&curve.rgb),
            red: sample_tone_curve_lut_256(&curve.red),
            green: sample_tone_curve_lut_256(&curve.green),
            blue: sample_tone_curve_lut_256(&curve.blue),
        }
    }
}

pub fn sample_tone_curve_lut_256(points: &[CurvePoint]) -> [f32; 256] {
    let sanitized = sanitize_curve_channel(points);
    let mut lut = [0.0_f32; 256];
    let last_idx = sanitized.len() - 1;

    for (i, slot) in lut.iter_mut().enumerate() {
        let x = i as f32 / 255.0;
        let y = if x <= sanitized[0].x {
            sanitized[0].y
        } else if x >= sanitized[last_idx].x {
            sanitized[last_idx].y
        } else {
            let mut sampled = sanitized[last_idx].y;
            for pair in sanitized.windows(2) {
                let p0 = pair[0];
                let p1 = pair[1];
                if x >= p0.x && x <= p1.x {
                    let span = (p1.x - p0.x).max(1e-6);
                    let t = ((x - p0.x) / span).clamp(0.0, 1.0);
                    sampled = p0.y * (1.0 - t) + p1.y * t;
                    break;
                }
            }
            sampled
        };
        *slot = y.clamp(0.0, 1.0);
    }

    lut
}

fn lookup_lut_256(lut: &[f32; 256], value: f32) -> f32 {
    let pos = value.clamp(0.0, 1.0) * 255.0;
    let idx0 = (pos.floor() as usize).min(255);
    let idx1 = (idx0 + 1).min(255);
    let frac = pos - idx0 as f32;
    (lut[idx0] * (1.0 - frac) + lut[idx1] * frac).clamp(0.0, 1.0)
}

#[inline]
pub fn srgb_to_linear(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
pub fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.0031308 {
        12.92 * c
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

#[inline]
fn rec709_luma(rgb: [f32; 3]) -> f32 {
    0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let span = (edge1 - edge0).max(1e-6);
    let t = ((x - edge0) / span).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub fn rgb_to_hsl(rgb: [f32; 3]) -> [f32; 3] {
    let r = rgb[0].clamp(0.0, 1.0);
    let g = rgb[1].clamp(0.0, 1.0);
    let b = rgb[2].clamp(0.0, 1.0);

    let max_c = r.max(g).max(b);
    let min_c = r.min(g).min(b);
    let delta = max_c - min_c;
    let l = 0.5 * (max_c + min_c);

    if delta <= 1e-6 {
        return [0.0, 0.0, l];
    }

    let denom = (1.0 - (2.0 * l - 1.0).abs()).max(1e-6);
    let s = (delta / denom).clamp(0.0, 1.0);

    let mut h = if (max_c - r).abs() <= 1e-7 {
        60.0 * (((g - b) / delta) % 6.0)
    } else if (max_c - g).abs() <= 1e-7 {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    if h < 0.0 {
        h += 360.0;
    }

    [h.rem_euclid(360.0), s, l]
}

pub fn hsl_to_rgb(h_deg: f32, s: f32, l: f32) -> [f32; 3] {
    let h = h_deg.rem_euclid(360.0);
    let s = s.clamp(0.0, 1.0);
    let l = l.clamp(0.0, 1.0);

    if s <= 1e-6 {
        return [l, l, l];
    }

    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - 0.5 * c;

    let (r1, g1, b1) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };

    [
        (r1 + m).clamp(0.0, 1.0),
        (g1 + m).clamp(0.0, 1.0),
        (b1 + m).clamp(0.0, 1.0),
    ]
}

/// Stage A: Crop & Straighten (bilinear sampling with edge clamping).
pub fn apply_stage_a_crop_straighten(src: &RgbImage, crop: &CropSettings) -> RgbImage {
    let (w, h) = src.dimensions();
    if w == 0 || h == 0 {
        return src.clone();
    }

    let (left, right) = sanitize_span(crop.left, crop.right, 0.0, 1.0);
    let (top, bottom) = sanitize_span(crop.top, crop.bottom, 0.0, 1.0);
    let angle = clamp_finite(crop.angle, -45.0, 45.0, 0.0);

    if approx_eq(left, 0.0)
        && approx_eq(top, 0.0)
        && approx_eq(right, 1.0)
        && approx_eq(bottom, 1.0)
        && approx_eq(angle, 0.0)
    {
        return src.clone();
    }

    let out_w = ((w as f32 * (right - left)).round() as u32).max(1);
    let out_h = ((h as f32 * (bottom - top)).round() as u32).max(1);
    let aspect = w as f32 / h as f32;
    let rad = (-angle).to_radians();
    let cos_a = rad.cos();
    let sin_a = rad.sin();
    let max_x = (w - 1) as f32;
    let max_y = (h - 1) as f32;

    let mut out = RgbImage::new(out_w, out_h);
    for dy in 0..out_h {
        let v = (dy as f32 + 0.5) / out_h as f32;
        let cv = top + v * (bottom - top);
        let dy_c = cv - 0.5;
        for dx in 0..out_w {
            let u = (dx as f32 + 0.5) / out_w as f32;
            let cu = left + u * (right - left);
            let dx_c = (cu - 0.5) * aspect;

            let rx = dx_c * cos_a - dy_c * sin_a;
            let ry = dx_c * sin_a + dy_c * cos_a;
            let su = rx / aspect + 0.5;
            let sv = ry + 0.5;

            let sx = (su * w as f32 - 0.5).clamp(0.0, max_x);
            let sy = (sv * h as f32 - 0.5).clamp(0.0, max_y);

            let x0 = sx.floor() as u32;
            let y0 = sy.floor() as u32;
            let x1 = (x0 + 1).min(w - 1);
            let y1 = (y0 + 1).min(h - 1);
            let fx = sx - x0 as f32;
            let fy = sy - y0 as f32;

            let p00 = src.get_pixel(x0, y0).0;
            let p10 = src.get_pixel(x1, y0).0;
            let p01 = src.get_pixel(x0, y1).0;
            let p11 = src.get_pixel(x1, y1).0;

            let mut px = [0u8; 3];
            for ch in 0..3 {
                let top_val = p00[ch] as f32 * (1.0 - fx) + p10[ch] as f32 * fx;
                let bot_val = p01[ch] as f32 * (1.0 - fx) + p11[ch] as f32 * fx;
                let val = top_val * (1.0 - fy) + bot_val * fy;
                px[ch] = val.round().clamp(0.0, 255.0) as u8;
            }
            out.put_pixel(dx, dy, Rgb(px));
        }
    }
    out
}

/// Stage B: Base Exposure & White Balance (operates in linear RGB, returns sRGB [0, 1]).
pub fn apply_stage_b_pixel(rgb_srgb: [f32; 3], recipe: &EditRecipe) -> [f32; 3] {
    if approx_eq(recipe.exposure, 0.0) && approx_eq(recipe.temp, 0.0) && approx_eq(recipe.tint, 0.0)
    {
        return [
            rgb_srgb[0].clamp(0.0, 1.0),
            rgb_srgb[1].clamp(0.0, 1.0),
            rgb_srgb[2].clamp(0.0, 1.0),
        ];
    }

    let mut lin = [
        srgb_to_linear(rgb_srgb[0]),
        srgb_to_linear(rgb_srgb[1]),
        srgb_to_linear(rgb_srgb[2]),
    ];

    let exp_mult = 2.0_f32.powf(recipe.exposure);
    lin[0] *= exp_mult;
    lin[1] *= exp_mult;
    lin[2] *= exp_mult;

    let t = recipe.temp / 100.0;
    let g = recipe.tint / 100.0;
    let r_gain = (1.0 + 0.28 * t + 0.08 * g).clamp(0.1, 4.0);
    let g_gain = (1.0 - 0.22 * g).clamp(0.1, 4.0);
    let b_gain = (1.0 - 0.28 * t + 0.08 * g).clamp(0.1, 4.0);
    let luma_norm = (0.2126 * r_gain + 0.7152 * g_gain + 0.0722 * b_gain).max(1e-5);

    lin[0] = (lin[0] * (r_gain / luma_norm)).clamp(0.0, 1.0);
    lin[1] = (lin[1] * (g_gain / luma_norm)).clamp(0.0, 1.0);
    lin[2] = (lin[2] * (b_gain / luma_norm)).clamp(0.0, 1.0);

    [
        linear_to_srgb(lin[0]),
        linear_to_srgb(lin[1]),
        linear_to_srgb(lin[2]),
    ]
}

/// Stage C: Color Grade (Whites/Blacks -> Shadows/Highlights -> Contrast -> Tone Curve -> 8-Band HSL -> 3-Way Color Grading -> Vibrance/Saturation).
pub fn apply_stage_c_pixel(
    rgb_srgb: [f32; 3],
    recipe: &EditRecipe,
    luts: &ToneCurveLuts,
) -> [f32; 3] {
    let mut rgb = [
        rgb_srgb[0].clamp(0.0, 1.0),
        rgb_srgb[1].clamp(0.0, 1.0),
        rgb_srgb[2].clamp(0.0, 1.0),
    ];

    // C1. Whites & Blacks
    if !approx_eq(recipe.whites, 0.0) || !approx_eq(recipe.blacks, 0.0) {
        let b = recipe.blacks / 100.0 * 0.15;
        let w = recipe.whites / 100.0 * 0.15;
        let denom = (1.0 + b - w).max(0.05);
        for c in &mut rgb {
            *c = ((*c + b) / denom).clamp(0.0, 1.0);
        }
    }

    // C2. Shadows & Highlights
    if !approx_eq(recipe.shadows, 0.0) || !approx_eq(recipe.highlights, 0.0) {
        let y = rec709_luma(rgb);
        let shadow_w = (1.0 - y).clamp(0.0, 1.0).powi(2);
        let high_w = y.clamp(0.0, 1.0).powi(2);
        let delta = (recipe.shadows / 100.0) * 0.35 * shadow_w
            + (recipe.highlights / 100.0) * 0.35 * high_w;
        for c in &mut rgb {
            *c = (*c + delta).clamp(0.0, 1.0);
        }
    }

    // C3. Contrast
    if !approx_eq(recipe.contrast, 0.0) {
        let k = recipe.contrast / 100.0;
        let factor = 1.0 + k * 0.65;
        for c in &mut rgb {
            *c = ((*c - 0.5) * factor + 0.5).clamp(0.0, 1.0);
        }
    }

    // C4. Tone Curve (master RGB then R, G, B)
    for c in &mut rgb {
        *c = lookup_lut_256(&luts.rgb, *c);
    }
    rgb[0] = lookup_lut_256(&luts.red, rgb[0]);
    rgb[1] = lookup_lut_256(&luts.green, rgb[1]);
    rgb[2] = lookup_lut_256(&luts.blue, rgb[2]);

    // C5. 8-Band HSL
    let hsl_active = !is_band_identity(&recipe.hsl.red)
        || !is_band_identity(&recipe.hsl.orange)
        || !is_band_identity(&recipe.hsl.yellow)
        || !is_band_identity(&recipe.hsl.green)
        || !is_band_identity(&recipe.hsl.aqua)
        || !is_band_identity(&recipe.hsl.blue)
        || !is_band_identity(&recipe.hsl.purple)
        || !is_band_identity(&recipe.hsl.magenta);

    if hsl_active {
        let [mut h, mut s, mut l] = rgb_to_hsl(rgb);
        if s <= 1e-5 {
            let avg_dl = (recipe.hsl.red.luminance
                + recipe.hsl.orange.luminance
                + recipe.hsl.yellow.luminance
                + recipe.hsl.green.luminance
                + recipe.hsl.aqua.luminance
                + recipe.hsl.blue.luminance
                + recipe.hsl.purple.luminance
                + recipe.hsl.magenta.luminance)
                / 8.0;
            l = (l + (avg_dl / 100.0) * 0.25 * (1.0 - (2.0 * l - 1.0).abs())).clamp(0.0, 1.0);
            rgb = [l, l, l];
        } else {
            let centers: [(f32, HslBand); 9] = [
                (0.0, recipe.hsl.red),
                (30.0, recipe.hsl.orange),
                (60.0, recipe.hsl.yellow),
                (120.0, recipe.hsl.green),
                (180.0, recipe.hsl.aqua),
                (240.0, recipe.hsl.blue),
                (275.0, recipe.hsl.purple),
                (315.0, recipe.hsl.magenta),
                (360.0, recipe.hsl.red),
            ];
            let mut dh = 0.0_f32;
            let mut ds = 0.0_f32;
            let mut dl = 0.0_f32;
            for pair in centers.windows(2) {
                let (c0, b0) = pair[0];
                let (c1, b1) = pair[1];
                if h >= c0 && h <= c1 {
                    let t = ((h - c0) / (c1 - c0)).clamp(0.0, 1.0);
                    let w0 = 1.0 - t;
                    let w1 = t;
                    dh = w0 * b0.hue + w1 * b1.hue;
                    ds = w0 * b0.saturation + w1 * b1.saturation;
                    dl = w0 * b0.luminance + w1 * b1.luminance;
                    break;
                }
            }
            h = (h + (dh / 100.0) * 30.0).rem_euclid(360.0);
            s = (s * (1.0 + ds / 100.0)).clamp(0.0, 1.0);
            l = (l + (dl / 100.0) * 0.25 * (1.0 - (2.0 * l - 1.0).abs())).clamp(0.0, 1.0);
            rgb = hsl_to_rgb(h, s, l);
        }
    }

    // C6. 3-Way Color Grading
    if !is_wheel_identity(&recipe.color_grading.shadows)
        || !is_wheel_identity(&recipe.color_grading.midtones)
        || !is_wheel_identity(&recipe.color_grading.highlights)
    {
        let y = rec709_luma(rgb);
        let pivot = (0.5 - recipe.color_grading.balance / 200.0).clamp(0.1, 0.9);
        let half_w = (0.15 + 0.35 * (recipe.color_grading.blending / 100.0)).clamp(0.15, 0.50);

        let w_shad_raw = 1.0 - smoothstep(0.0, pivot + half_w * 0.5, y);
        let w_high_raw = smoothstep(pivot - half_w * 0.5, 1.0, y);
        let w_mid_raw = (1.0 - w_shad_raw - w_high_raw).max(0.0);
        let w_sum = (w_shad_raw + w_mid_raw + w_high_raw).max(1e-5);

        let w_shad = w_shad_raw / w_sum;
        let w_mid = w_mid_raw / w_sum;
        let w_high = w_high_raw / w_sum;

        let wheel_delta = |wheel: ColorWheel| -> [f32; 3] {
            let [tr, tg, tb] = hsl_to_rgb(wheel.hue, 1.0, 0.5);
            let m = 0.2126 * tr + 0.7152 * tg + 0.0722 * tb;
            let scale = (wheel.saturation / 100.0) * 0.35;
            let lum_off = (wheel.luminance / 100.0) * 0.18;
            [
                scale * (tr - m) + lum_off,
                scale * (tg - m) + lum_off,
                scale * (tb - m) + lum_off,
            ]
        };

        let ds = wheel_delta(recipe.color_grading.shadows);
        let dm = wheel_delta(recipe.color_grading.midtones);
        let dh = wheel_delta(recipe.color_grading.highlights);

        for ch in 0..3 {
            rgb[ch] = (rgb[ch] + w_shad * ds[ch] + w_mid * dm[ch] + w_high * dh[ch]).clamp(0.0, 1.0);
        }
    }

    // C7. Vibrance & Saturation
    if !approx_eq(recipe.vibrance, 0.0) || !approx_eq(recipe.saturation, 0.0) {
        let max_c = rgb[0].max(rgb[1]).max(rgb[2]);
        let min_c = rgb[0].min(rgb[1]).min(rgb[2]);
        let sat_est = max_c - min_c;
        let y = rec709_luma(rgb);
        let vib_amount = (recipe.vibrance / 100.0) * (1.0 - sat_est);
        let sat_mult = (1.0 + (recipe.saturation / 100.0) + vib_amount).clamp(0.0, 2.5);
        for c in &mut rgb {
            *c = (y + (*c - y) * sat_mult).clamp(0.0, 1.0);
        }
    }

    rgb
}

#[inline]
fn hash_coords_signed(x: u32, y: u32) -> f32 {
    let mut n = x.wrapping_mul(374_761_393).wrapping_add(y.wrapping_mul(668_265_263));
    n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
    let u = ((n ^ (n >> 16)) & 0x00ff_ffff) as f32 / 16_777_215.0;
    u * 2.0 - 1.0
}

/// Stage D: Post-Grade Spatial Effects (Vignette & Film Grain).
pub fn apply_stage_d_pixel(
    rgb_srgb: [f32; 3],
    px: u32,
    py: u32,
    width: u32,
    height: u32,
    recipe: &EditRecipe,
) -> [f32; 3] {
    let mut rgb = [
        rgb_srgb[0].clamp(0.0, 1.0),
        rgb_srgb[1].clamp(0.0, 1.0),
        rgb_srgb[2].clamp(0.0, 1.0),
    ];

    if !approx_eq(recipe.vignette.amount, 0.0) {
        let u = (px as f32 + 0.5) / (width.max(1) as f32);
        let v = (py as f32 + 0.5) / (height.max(1) as f32);
        let d = (((u - 0.5) * 2.0).powi(2) + ((v - 0.5) * 2.0).powi(2)).sqrt()
            / std::f32::consts::SQRT_2;
        let mid = recipe.vignette.midpoint / 100.0;
        let feather_w = (recipe.vignette.feather / 100.0 * 0.6).max(0.05);
        let mask = smoothstep(mid - feather_w * 0.5, mid + feather_w * 0.5, d);
        let gain = 1.0 + (recipe.vignette.amount / 100.0) * 0.75 * mask;
        for c in &mut rgb {
            *c = (*c * gain).clamp(0.0, 1.0);
        }
    }

    if recipe.grain.amount > 1e-5 {
        let size_px = (1.0 + (recipe.grain.size / 100.0) * 3.0).max(1.0);
        let gx = (px as f32 / size_px).floor() as u32;
        let gy = (py as f32 / size_px).floor() as u32;
        let coarse = hash_coords_signed(gx, gy);
        let fine = hash_coords_signed(px, py);
        let rough = (recipe.grain.roughness / 100.0).clamp(0.0, 1.0);
        let noise = coarse * (1.0 - 0.5 * rough) + fine * (0.5 * rough);

        let y = rec709_luma(rgb);
        let mid_weight = 4.0 * y * (1.0 - y);
        let delta = noise * mid_weight * (recipe.grain.amount / 100.0) * 0.12;
        for c in &mut rgb {
            *c = (*c + delta).clamp(0.0, 1.0);
        }
    }

    rgb
}

/// Apply the full Stage A -> B -> C -> D pipeline to an 8-bit sRGB image.
pub fn apply_full_recipe_image(src: &RgbImage, recipe: &EditRecipe) -> RgbImage {
    let clean = recipe.sanitized();
    if clean.is_identity() {
        return src.clone();
    }

    let cropped = apply_stage_a_crop_straighten(src, &clean.crop);
    let (w, h) = cropped.dimensions();
    let luts = ToneCurveLuts::from_tone_curve(&clean.tone_curve);
    let mut out = RgbImage::new(w, h);

    for py in 0..h {
        for px in 0..w {
            let p = cropped.get_pixel(px, py).0;
            let srgb = [p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0];
            let stage_b = apply_stage_b_pixel(srgb, &clean);
            let stage_c = apply_stage_c_pixel(stage_b, &clean, &luts);
            let stage_d = apply_stage_d_pixel(stage_c, px, py, w, h, &clean);
            out.put_pixel(
                px,
                py,
                Rgb([
                    (stage_d[0] * 255.0).round().clamp(0.0, 255.0) as u8,
                    (stage_d[1] * 255.0).round().clamp(0.0, 255.0) as u8,
                    (stage_d[2] * 255.0).round().clamp(0.0, 255.0) as u8,
                ]),
            );
        }
    }

    out
}

/// Compute mean Rec.709 linear luminance via piecewise sRGB -> Linear conversion.
pub fn compute_mean_linear_luma(img: &RgbImage) -> f32 {
    let (w, h) = img.dimensions();
    let total = (w as u64) * (h as u64);
    if total == 0 {
        return 0.18;
    }

    let mut lut = [0.0_f32; 256];
    for (i, slot) in lut.iter_mut().enumerate() {
        *slot = srgb_to_linear(i as f32 / 255.0);
    }

    let mut sum = 0.0_f64;
    for px in img.pixels() {
        let [r, g, b] = px.0;
        let lin_y = 0.2126 * f64::from(lut[r as usize])
            + 0.7152 * f64::from(lut[g as usize])
            + 0.0722 * f64::from(lut[b as usize]);
        sum += lin_y;
    }

    (sum / total as f64) as f32
}

/// Compute normalized target EV from source/target mean linear luminance without double-counting `source_exposure`.
pub fn compute_auto_exposure_ev(
    source_mean_linear_luma: Option<f32>,
    source_exposure: f32,
    target_mean_linear_luma: f32,
) -> f32 {
    let target_lin = match source_mean_linear_luma {
        Some(src_mean) if src_mean.is_finite() => {
            let exp = if source_exposure.is_finite() {
                source_exposure.clamp(-5.0, 5.0)
            } else {
                0.0
            };
            (src_mean * 2.0_f32.powf(exp)).clamp(0.04, 0.70)
        }
        _ => 0.18,
    };

    let mean_lin_i = if target_mean_linear_luma.is_finite() {
        target_mean_linear_luma.max(0.005)
    } else {
        0.18
    };

    (target_lin / mean_lin_i).log2().clamp(-5.0, 5.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_recipe_json_roundtrip_and_identity() {
        let default_recipe = EditRecipe::default();
        assert!(default_recipe.is_identity());

        let json = serde_json::to_string(&default_recipe).unwrap();
        let parsed: EditRecipe = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, default_recipe);
        assert!(parsed.is_identity());

        let mut edited = EditRecipe::default();
        edited.preset_name = Some("Warm Editorial".to_string());
        edited.exposure = 0.65;
        edited.contrast = 18.0;
        edited.temp = 12.0;
        edited.hsl.orange.saturation = 15.0;
        edited.color_grading.shadows = ColorWheel {
            hue: 210.0,
            saturation: 22.0,
            luminance: -5.0,
        };
        edited.vignette.amount = -20.0;
        edited.grain.amount = 18.0;
        edited.tone_curve.rgb = vec![
            CurvePoint { x: 0.0, y: 0.04 },
            CurvePoint { x: 0.5, y: 0.56 },
            CurvePoint { x: 1.0, y: 0.96 },
        ];
        edited.crop = CropSettings {
            top: 0.05,
            left: 0.1,
            bottom: 0.95,
            right: 0.9,
            angle: 2.5,
            aspect_ratio: Some("4:5".to_string()),
        };

        assert!(!edited.is_identity());
        let roundtrip: EditRecipe =
            serde_json::from_str(&serde_json::to_string(&edited).unwrap()).unwrap();
        assert_eq!(roundtrip, edited);

        // Partial JSON deserializes cleanly using defaults
        let partial: EditRecipe = serde_json::from_str(r#"{"exposure": 1.25}"#).unwrap();
        assert_eq!(partial.exposure, 1.25);
        assert_eq!(partial.color_grading.blending, 50.0);
        assert_eq!(partial.crop.right, 1.0);
    }

    #[test]
    fn sanitized_clamps_ranges_fixes_nan_crop_and_sorts_curves() {
        let mut dirty = EditRecipe::default();
        dirty.version = 0;
        dirty.preset_name = Some("   ".to_string());
        dirty.exposure = 99.0;
        dirty.contrast = f32::NAN;
        dirty.temp = -500.0;
        dirty.vibrance = f32::INFINITY;
        dirty.color_grading.shadows = ColorWheel {
            hue: 400.0,
            saturation: -10.0,
            luminance: 150.0,
        };
        dirty.vignette.midpoint = -5.0;
        dirty.grain.amount = 250.0;
        dirty.crop = CropSettings {
            top: 0.8,
            left: 0.98,
            bottom: 0.81, // span < 0.05
            right: 0.99,  // span < 0.05
            angle: -90.0,
            aspect_ratio: Some("  ".to_string()),
        };
        dirty.tone_curve.rgb = vec![
            CurvePoint { x: 0.8, y: 0.9 },
            CurvePoint {
                x: f32::NAN,
                y: 0.5,
            },
            CurvePoint { x: 0.2, y: 0.1 },
            CurvePoint { x: 0.2, y: 0.25 }, // duplicate x
            CurvePoint { x: 1.5, y: 1.2 },  // clamped to (1,1)
        ];

        let clean = dirty.sanitized();
        assert_eq!(clean.version, 1);
        assert_eq!(clean.preset_name, None);
        assert_eq!(clean.exposure, 5.0);
        assert_eq!(clean.contrast, 0.0);
        assert_eq!(clean.temp, -100.0);
        assert_eq!(clean.vibrance, 0.0);
        assert_eq!(clean.color_grading.shadows.hue, 360.0);
        assert_eq!(clean.color_grading.shadows.saturation, 0.0);
        assert_eq!(clean.color_grading.shadows.luminance, 100.0);
        assert_eq!(clean.vignette.midpoint, 0.0);
        assert_eq!(clean.grain.amount, 100.0);
        assert_eq!(clean.crop.angle, -45.0);
        assert_eq!(clean.crop.aspect_ratio, None);
        assert!(clean.crop.right - clean.crop.left >= MIN_CROP_SPAN - 1e-6);
        assert!(clean.crop.bottom - clean.crop.top >= MIN_CROP_SPAN - 1e-6);
        assert!(clean.crop.left >= 0.0 && clean.crop.right <= 1.0);
        assert!(clean.crop.top >= 0.0 && clean.crop.bottom <= 1.0);

        // Curve sorted, NaN removed, duplicate x deduplicated
        let xs: Vec<f32> = clean.tone_curve.rgb.iter().map(|p| p.x).collect();
        assert_eq!(xs, vec![0.2, 0.8, 1.0]);
        assert_eq!(clean.tone_curve.rgb[0].y, 0.25);
        assert_eq!(clean.tone_curve.rgb[2].y, 1.0);
    }

    #[test]
    fn stage_b_c_d_math_behaves_deterministically() {
        let identity = EditRecipe::default();
        let luts_id = ToneCurveLuts::from_tone_curve(&identity.tone_curve);
        let px = [0.42_f32, 0.58, 0.31];
        let b_id = apply_stage_b_pixel(px, &identity);
        let c_id = apply_stage_c_pixel(b_id, &identity, &luts_id);
        let d_id = apply_stage_d_pixel(c_id, 5, 5, 20, 20, &identity);
        for i in 0..3 {
            assert!((d_id[i] - px[i]).abs() < 1e-5);
        }

        // Exposure +1 EV brightens mid-gray in linear space; Temp +40 warms R over B
        let mut warm_bright = EditRecipe::default();
        warm_bright.exposure = 1.0;
        warm_bright.temp = 40.0;
        let out_b = apply_stage_b_pixel([0.4, 0.4, 0.4], &warm_bright);
        assert!(out_b[0] > out_b[1] && out_b[1] > out_b[2]);
        assert!(out_b[1] > 0.4);

        // Saturation -100 desaturates to Rec.709 gray
        let mut bw = EditRecipe::default();
        bw.saturation = -100.0;
        let luts_bw = ToneCurveLuts::from_tone_curve(&bw.tone_curve);
        let out_bw = apply_stage_c_pixel([0.8, 0.3, 0.1], &bw, &luts_bw);
        assert!((out_bw[0] - out_bw[1]).abs() < 1e-5);
        assert!((out_bw[1] - out_bw[2]).abs() < 1e-5);

        // Achromatic pixels with HSL adjustments must never produce NaN
        let mut hsl_recipe = EditRecipe::default();
        hsl_recipe.hsl.red = HslBand {
            hue: 50.0,
            saturation: 80.0,
            luminance: 40.0,
        };
        let luts_hsl = ToneCurveLuts::from_tone_curve(&hsl_recipe.tone_curve);
        let gray_hsl = apply_stage_c_pixel([0.5, 0.5, 0.5], &hsl_recipe, &luts_hsl);
        assert!(gray_hsl.iter().all(|c| c.is_finite()));

        // Negative vignette darkens corners more than center
        let mut vig = EditRecipe::default();
        vig.vignette.amount = -80.0;
        let center = apply_stage_d_pixel([0.6, 0.6, 0.6], 50, 50, 100, 100, &vig);
        let corner = apply_stage_d_pixel([0.6, 0.6, 0.6], 0, 0, 100, 100, &vig);
        assert!(center[0] > corner[0]);
    }

    #[test]
    fn auto_exposure_normalization_dark_and_bright_frames() {
        let dark = RgbImage::from_pixel(8, 8, Rgb([30, 30, 30]));
        let mid = RgbImage::from_pixel(8, 8, Rgb([118, 118, 118]));
        let bright = RgbImage::from_pixel(8, 8, Rgb([235, 235, 235]));

        let dark_luma = compute_mean_linear_luma(&dark);
        let mid_luma = compute_mean_linear_luma(&mid);
        let bright_luma = compute_mean_linear_luma(&bright);

        // Source is mid-gray with +0.5 EV; dark target gets positive EV, bright target gets negative EV
        let ev_dark = compute_auto_exposure_ev(Some(mid_luma), 0.5, dark_luma);
        let ev_bright = compute_auto_exposure_ev(Some(mid_luma), 0.5, bright_luma);
        assert!(ev_dark > 1.0, "expected positive EV for dark frame, got {ev_dark}");
        assert!(
            ev_bright < -0.5,
            "expected negative EV for bright frame, got {ev_bright}"
        );

        // No double-counting: if target == source and source_exposure == 0, EV is ~0
        let ev_same = compute_auto_exposure_ev(Some(mid_luma), 0.0, mid_luma);
        assert!(ev_same.abs() < 1e-4);

        // Fallback when source cannot be decoded uses 0.18 target luma
        let ev_fallback = compute_auto_exposure_ev(None, 2.0, dark_luma);
        assert!(ev_fallback > 1.0);
    }

    #[test]
    fn stage_a_crop_straighten_and_full_pipeline_work() {
        let mut src = RgbImage::new(20, 10);
        for y in 0..10 {
            for x in 0..20 {
                let c = if x < 10 { [200, 40, 40] } else { [40, 40, 200] };
                src.put_pixel(x, y, Rgb(c));
            }
        }

        // Identity returns exact clone
        let id_out = apply_full_recipe_image(&src, &EditRecipe::default());
        assert_eq!(id_out.dimensions(), (20, 10));
        assert_eq!(id_out.get_pixel(2, 5).0, [200, 40, 40]);

        // Crop right half [0.5..1.0, 0.0..1.0] -> 10x10 blue region
        let crop_right = CropSettings {
            top: 0.0,
            left: 0.5,
            bottom: 1.0,
            right: 1.0,
            angle: 0.0,
            aspect_ratio: Some("1:1".to_string()),
        };
        let cropped = apply_stage_a_crop_straighten(&src, &crop_right);
        assert_eq!(cropped.dimensions(), (10, 10));
        assert_eq!(cropped.get_pixel(5, 5).0, [40, 40, 200]);

        // Full recipe with crop + grade produces finite output of cropped dimensions
        let mut recipe = EditRecipe::default();
        recipe.crop = crop_right;
        recipe.exposure = 0.5;
        recipe.contrast = 15.0;
        let graded = apply_full_recipe_image(&src, &recipe);
        assert_eq!(graded.dimensions(), (10, 10));
        assert!(graded.get_pixel(5, 5).0[2] > graded.get_pixel(5, 5).0[0]);
    }
}
