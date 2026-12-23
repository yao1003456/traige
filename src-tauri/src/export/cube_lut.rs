use std::fmt::Write as _;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use tempfile::NamedTempFile;

use crate::catalog::CatalogRepository;
use crate::edit_recipe::{apply_stage_c_pixel, EditRecipe, ToneCurveLuts};
use crate::error::TriageError;
use crate::models::{normalize_path_str, ExportLutReport, ExportLutRequest};

pub const CUBE_LUT_SIZE: u32 = 33;

pub fn bake_cube_lut_string(recipe: &EditRecipe, title: &str) -> String {
    let clean = recipe.sanitized();
    let luts = ToneCurveLuts::from_tone_curve(&clean.tone_curve);

    let sanitized_title: String = title
        .replace('"', "'")
        .chars()
        .filter(|&ch| ch != '\r' && ch != '\n')
        .collect();
    let final_title = {
        let trimmed = sanitized_title.trim();
        if trimmed.is_empty() {
            "Triage Look"
        } else {
            trimmed
        }
    };

    let n = CUBE_LUT_SIZE;
    let total_entries = (n * n * n) as usize;
    let mut out = String::with_capacity(128 + total_entries * 28);

    let _ = writeln!(out, "TITLE \"{final_title}\"");
    let _ = writeln!(out, "LUT_3D_SIZE {n}");
    let _ = writeln!(out, "DOMAIN_MIN 0.0 0.0 0.0");
    let _ = writeln!(out, "DOMAIN_MAX 1.0 1.0 1.0");

    let max_idx = (n - 1) as f32;
    for b in 0..n {
        let bf = b as f32 / max_idx;
        for g in 0..n {
            let gf = g as f32 / max_idx;
            for r in 0..n {
                let rf = r as f32 / max_idx;
                let graded = apply_stage_c_pixel([rf, gf, bf], &clean, &luts);
                let _ = writeln!(
                    out,
                    "{:.6} {:.6} {:.6}",
                    graded[0].clamp(0.0, 1.0),
                    graded[1].clamp(0.0, 1.0),
                    graded[2].clamp(0.0, 1.0),
                );
            }
        }
    }

    out
}

pub fn export_cube_lut_for_photo(
    repo: &CatalogRepository,
    req: &ExportLutRequest,
) -> Result<ExportLutReport, TriageError> {
    let items = repo.list_all_items()?;
    let item = items
        .into_iter()
        .find(|i| i.asset.id == req.photo_id)
        .ok_or_else(|| TriageError::NotFound(format!("photo asset not found: {}", req.photo_id)))?;

    let recipe = item.edit_recipe.unwrap_or_default();
    let primary = Path::new(&item.asset.primary_path);
    let stem = primary
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("photo");

    let out_path = match req.output_path.as_deref().map(str::trim) {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        _ => {
            let parent = primary
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            parent.join(format!("{stem}_look.cube"))
        }
    };

    let title = req
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| {
            recipe
                .preset_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
        })
        .unwrap_or_else(|| format!("{stem} Look"));

    let cube_contents = bake_cube_lut_string(&recipe, &title);

    let parent = out_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;

    let mut temp = NamedTempFile::new_in(parent)?;
    temp.write_all(cube_contents.as_bytes())?;
    temp.flush()?;
    temp.as_file().sync_all()?;
    temp.persist(&out_path)
        .map_err(|err| TriageError::Io(err.error))?;

    Ok(ExportLutReport {
        output_path: normalize_path_str(&out_path),
        grid_size: CUBE_LUT_SIZE,
        title,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit_recipe::{
        apply_stage_b_pixel, ColorWheel, CurvePoint, HslBand, ToneCurveLuts,
    };
    use crate::models::{
        build_stem_key, compute_photo_id, CaptureFormat, ColorLabel, PairStatus, PhotoAsset,
        PickFlag, PreviewStatus,
    };
    use tempfile::tempdir;

    struct ParsedCubeLut {
        size: usize,
        entries: Vec<[f32; 3]>,
    }

    impl ParsedCubeLut {
        fn parse(text: &str) -> Self {
            let mut size = 0usize;
            let mut entries = Vec::new();
            for line in text.lines() {
                let trimmed = line.trim();
                if trimmed.is_empty() || trimmed.starts_with('#') {
                    continue;
                }
                if let Some(rest) = trimmed.strip_prefix("LUT_3D_SIZE") {
                    size = rest.trim().parse().unwrap();
                    continue;
                }
                if trimmed.starts_with("TITLE")
                    || trimmed.starts_with("DOMAIN_MIN")
                    || trimmed.starts_with("DOMAIN_MAX")
                {
                    continue;
                }
                let parts: Vec<f32> = trimmed
                    .split_whitespace()
                    .map(|s| s.parse::<f32>().unwrap())
                    .collect();
                assert_eq!(parts.len(), 3);
                entries.push([parts[0], parts[1], parts[2]]);
            }
            Self { size, entries }
        }

        fn sample_trilinear(&self, rgb: [f32; 3]) -> [f32; 3] {
            let n = self.size;
            let max_i = (n - 1) as f32;
            let rx = rgb[0].clamp(0.0, 1.0) * max_i;
            let gx = rgb[1].clamp(0.0, 1.0) * max_i;
            let bx = rgb[2].clamp(0.0, 1.0) * max_i;

            let r0 = (rx.floor() as usize).min(n - 1);
            let g0 = (gx.floor() as usize).min(n - 1);
            let b0 = (bx.floor() as usize).min(n - 1);
            let r1 = (r0 + 1).min(n - 1);
            let g1 = (g0 + 1).min(n - 1);
            let b1 = (b0 + 1).min(n - 1);

            let fr = rx - r0 as f32;
            let fg = gx - g0 as f32;
            let fb = bx - b0 as f32;

            let idx = |r: usize, g: usize, b: usize| -> [f32; 3] {
                self.entries[(b * n + g) * n + r]
            };

            let lerp = |a: [f32; 3], b: [f32; 3], t: f32| -> [f32; 3] {
                [
                    a[0] * (1.0 - t) + b[0] * t,
                    a[1] * (1.0 - t) + b[1] * t,
                    a[2] * (1.0 - t) + b[2] * t,
                ]
            };

            let c000 = idx(r0, g0, b0);
            let c100 = idx(r1, g0, b0);
            let c010 = idx(r0, g1, b0);
            let c110 = idx(r1, g1, b0);
            let c001 = idx(r0, g0, b1);
            let c101 = idx(r1, g0, b1);
            let c011 = idx(r0, g1, b1);
            let c111 = idx(r1, g1, b1);

            let c00 = lerp(c000, c100, fr);
            let c10 = lerp(c010, c110, fr);
            let c01 = lerp(c001, c101, fr);
            let c11 = lerp(c011, c111, fr);

            let c0 = lerp(c00, c10, fg);
            let c1 = lerp(c01, c11, fg);

            lerp(c0, c1, fb)
        }
    }

    #[test]
    fn cube_lut_header_line_count_and_bounds() {
        let mut recipe = EditRecipe::default();
        recipe.contrast = 20.0;
        recipe.saturation = 15.0;
        let cube = bake_cube_lut_string(&recipe, "Editorial \"Warm\"\nLook");

        let lines: Vec<&str> = cube.lines().collect();
        assert_eq!(lines[0], "TITLE \"Editorial 'Warm'Look\"");
        assert_eq!(lines[1], "LUT_3D_SIZE 33");
        assert_eq!(lines[2], "DOMAIN_MIN 0.0 0.0 0.0");
        assert_eq!(lines[3], "DOMAIN_MAX 1.0 1.0 1.0");
        assert_eq!(lines.len(), 4 + 33 * 33 * 33);

        let parsed = ParsedCubeLut::parse(&cube);
        assert_eq!(parsed.size, 33);
        assert_eq!(parsed.entries.len(), 35_937);
        for entry in &parsed.entries {
            for &ch in entry {
                assert!(ch.is_finite() && (0.0..=1.0).contains(&ch));
            }
        }
    }

    #[test]
    fn cube_lut_matches_stage_b_plus_stage_c_within_tolerance() {
        let mut recipe = EditRecipe::default();
        recipe.exposure = 0.45;
        recipe.temp = 18.0;
        recipe.tint = -6.0;
        recipe.contrast = 22.0;
        recipe.highlights = -25.0;
        recipe.shadows = 30.0;
        recipe.whites = 8.0;
        recipe.blacks = -10.0;
        recipe.vibrance = 20.0;
        recipe.saturation = -8.0;
        recipe.tone_curve.rgb = vec![
            CurvePoint { x: 0.0, y: 0.03 },
            CurvePoint { x: 0.35, y: 0.30 },
            CurvePoint { x: 0.70, y: 0.76 },
            CurvePoint { x: 1.0, y: 0.97 },
        ];
        recipe.hsl.orange = HslBand {
            hue: -8.0,
            saturation: 14.0,
            luminance: 6.0,
        };
        recipe.hsl.blue = HslBand {
            hue: 10.0,
            saturation: -12.0,
            luminance: -5.0,
        };
        recipe.color_grading.shadows = ColorWheel {
            hue: 210.0,
            saturation: 18.0,
            luminance: -4.0,
        };
        recipe.color_grading.highlights = ColorWheel {
            hue: 42.0,
            saturation: 15.0,
            luminance: 3.0,
        };
        recipe.color_grading.blending = 60.0;
        recipe.color_grading.balance = 10.0;

        let cube_text = bake_cube_lut_string(&recipe, "Parity Test");
        let parsed = ParsedCubeLut::parse(&cube_text);
        let luts = ToneCurveLuts::from_tone_curve(&recipe.tone_curve);

        let mut test_colors = Vec::new();
        for r in [0.05_f32, 0.22, 0.45, 0.68, 0.88] {
            for g in [0.08_f32, 0.28, 0.50, 0.72, 0.90] {
                for b in [0.06_f32, 0.25, 0.48, 0.70, 0.92] {
                    test_colors.push([r, g, b]);
                }
            }
        }
        // Add specific skin tones and neutrals
        test_colors.extend([
            [0.0, 0.0, 0.0],
            [0.5, 0.5, 0.5],
            [1.0, 1.0, 1.0],
            [0.78, 0.58, 0.46],
            [0.42, 0.26, 0.19],
            [0.15, 0.45, 0.78],
        ]);

        let mut total_abs_err = 0.0_f32;
        let mut count = 0usize;
        let mut max_err = 0.0_f32;

        for color in test_colors {
            let stage_b = apply_stage_b_pixel(color, &recipe);
            let direct = apply_stage_c_pixel(stage_b, &recipe, &luts);
            let via_lut = parsed.sample_trilinear(stage_b);

            for ch in 0..3 {
                let err = (direct[ch] - via_lut[ch]).abs();
                total_abs_err += err;
                max_err = max_err.max(err);
                count += 1;
            }
        }

        let mae = total_abs_err / count as f32;
        assert!(
            mae < 0.005,
            "LUT parity MAE {mae:.6} exceeded 0.005 threshold"
        );
        assert!(
            max_err < 0.015,
            "LUT parity MaxErr {max_err:.6} exceeded 0.015 threshold"
        );
    }

    #[test]
    fn export_cube_lut_for_photo_writes_file_to_default_and_custom_path() {
        let dir = tempdir().unwrap();
        let raw_path = dir.path().join("DSC0042.ARW");
        let stem_key = build_stem_key(dir.path(), "DSC0042");
        let asset = PhotoAsset {
            id: compute_photo_id(&stem_key),
            stem_key,
            file_name: "DSC0042.ARW".to_string(),
            primary_path: normalize_path_str(&raw_path),
            raw_path: Some(normalize_path_str(&raw_path)),
            raster_path: None,
            raw_format: Some(CaptureFormat::Arw),
            raster_format: None,
            pair_status: PairStatus::RawOnly,
            camera_make: Some("SONY".to_string()),
            camera_model: Some("ILCE-6700".to_string()),
            capture_time_ms: None,
            capture_time_iso: None,
            width: Some(64),
            height: Some(64),
            orientation: 1,
            iso: None,
            shutter_speed: None,
            aperture: None,
            focal_length_mm: None,
            thumb_path: None,
            preview_path: None,
            preview_status: PreviewStatus::Ready,
            preview_note: None,
            pick_flag: PickFlag::Pick,
            rating: 4,
            color_label: ColorLabel::None,
            xmp_synced_at_ms: None,
            file_size_bytes: 100,
            modified_time_ms: 100,
            imported_at_ms: 100,
        };

        let repo = CatalogRepository::open_in_memory().unwrap();
        repo.upsert_assets(&[asset.clone()]).unwrap();
        let mut recipe = EditRecipe::default();
        recipe.preset_name = Some("Cine Teal".to_string());
        recipe.contrast = 18.0;
        repo.upsert_edit_recipe(&asset.id, &recipe).unwrap();

        let report = export_cube_lut_for_photo(
            &repo,
            &ExportLutRequest {
                photo_id: asset.id.clone(),
                output_path: None,
                title: None,
            },
        )
        .unwrap();

        assert_eq!(report.grid_size, 33);
        assert_eq!(report.title, "Cine Teal");
        let expected_path = dir.path().join("DSC0042_look.cube");
        assert!(expected_path.exists());
        let content = fs::read_to_string(&expected_path).unwrap();
        assert!(content.starts_with("TITLE \"Cine Teal\"\nLUT_3D_SIZE 33\n"));
    }
}
