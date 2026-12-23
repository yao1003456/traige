use std::fmt::Write as _;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use tempfile::{Builder, NamedTempFile};

use crate::catalog::CatalogRepository;
use crate::edit_recipe::{CurvePoint, EditRecipe};
use crate::error::TriageError;
use crate::models::{
    normalize_path_str, now_epoch_ms, CaptureFormat, ExportXmpReport, ExportXmpRequest, PhotoAsset,
    PickFlag,
};

static EXIFTOOL_AVAILABLE: OnceLock<bool> = OnceLock::new();

pub trait XmpEmbedder: Send + Sync {
    fn is_available(&self) -> bool;
    fn embed_xmp(&self, target_path: &Path, xmp_xml: &str) -> Result<(), TriageError>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct ExifToolXmpEmbedder;

impl ExifToolXmpEmbedder {
    fn probe_exiftool() -> bool {
        *EXIFTOOL_AVAILABLE.get_or_init(|| {
            Command::new("exiftool")
                .arg("-ver")
                .output()
                .map(|out| out.status.success())
                .unwrap_or(false)
        })
    }
}

impl XmpEmbedder for ExifToolXmpEmbedder {
    fn is_available(&self) -> bool {
        Self::probe_exiftool()
    }

    fn embed_xmp(&self, target_path: &Path, xmp_xml: &str) -> Result<(), TriageError> {
        if !self.is_available() {
            return Err(TriageError::NotConfigured(
                "exiftool is not available on PATH".to_string(),
            ));
        }
        if !target_path.exists() {
            return Err(TriageError::NotFound(format!(
                "target file does not exist for XMP embedding: {}",
                target_path.display()
            )));
        }

        let parent = target_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));

        let mut temp = Builder::new()
            .prefix("triage_xmp_")
            .suffix(".xmp")
            .tempfile_in(parent)?;
        temp.write_all(xmp_xml.as_bytes())?;
        temp.flush()?;
        let temp_path = temp.into_temp_path();

        let output = Command::new("exiftool")
            .arg("-overwrite_original")
            .arg("-tagsfromfile")
            .arg(temp_path.as_os_str())
            .arg("-all:all")
            .arg(target_path)
            .output()?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(TriageError::Internal(format!(
                "exiftool failed embedding XMP into '{}': {}",
                target_path.display(),
                if stderr.is_empty() {
                    format!("exit status {}", output.status)
                } else {
                    stderr
                }
            )));
        }

        Ok(())
    }
}

pub fn xmp_sidecar_path(asset: &PhotoAsset) -> Result<PathBuf, TriageError> {
    let primary = Path::new(&asset.primary_path);
    let stem = primary.file_stem().ok_or_else(|| {
        TriageError::InvalidInput(format!(
            "cannot determine file stem from primaryPath '{}'",
            asset.primary_path
        ))
    })?;

    let parent = match primary.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };

    let mut file_name = stem.to_os_string();
    file_name.push(".xmp");
    Ok(parent.join(file_name))
}

pub fn escape_xml(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn fmt_f32(value: f32, decimals: usize) -> String {
    let clean = if !value.is_finite() || value.abs() < 1e-6 {
        0.0
    } else {
        value
    };
    format!("{clean:.decimals$}")
}

fn fmt_num(value: f32) -> String {
    let clean = if !value.is_finite() || value.abs() < 1e-6 {
        0.0
    } else {
        value
    };
    if (clean - clean.round()).abs() < 1e-3 {
        format!("{}", clean.round() as i32)
    } else {
        format!("{clean:.2}")
    }
}

fn format_tone_curve_xml(tag_name: &str, points: &[CurvePoint]) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "      <{tag_name}>");
    let _ = writeln!(out, "        <rdf:Seq>");
    for pt in points {
        let x = (pt.x.clamp(0.0, 1.0) * 255.0).round().clamp(0.0, 255.0) as u8;
        let y = (pt.y.clamp(0.0, 1.0) * 255.0).round().clamp(0.0, 255.0) as u8;
        let _ = writeln!(out, "          <rdf:li>{x}, {y}</rdf:li>");
    }
    let _ = writeln!(out, "        </rdf:Seq>");
    let _ = write!(out, "      </{tag_name}>");
    out
}

pub fn build_xmp_xml(asset: &PhotoAsset) -> String {
    build_xmp_xml_with_recipe(asset, None)
}

pub fn build_xmp_xml_with_recipe(asset: &PhotoAsset, edit_recipe: Option<&EditRecipe>) -> String {
    let rating_str = if asset.pick_flag == PickFlag::Reject {
        "-1".to_string()
    } else {
        asset.rating.min(5).to_string()
    };

    let label_attr = match asset.color_label.as_xmp_label() {
        Some(label) => format!("\n      xmp:Label=\"{}\"", escape_xml(label)),
        None => String::new(),
    };

    let pick_str = escape_xml(asset.pick_flag.as_str());
    let source_file = escape_xml(&asset.file_name);

    let Some(raw_recipe) = edit_recipe else {
        return format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n\
  <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n\
    <rdf:Description\n\
      rdf:about=\"\"\n\
      xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\"\n\
      xmlns:triage=\"http://triage.app/ns/1.0/\"\n\
      xmlns:crs=\"http://ns.adobe.com/camera-raw-settings/1.0/\"\n\
      xmp:Rating=\"{rating_str}\"{label_attr}\n\
      triage:PickFlag=\"{pick_str}\"\n\
      triage:SourceFile=\"{source_file}\" />\n\
  </rdf:RDF>\n\
</x:xmpmeta>\n"
        );
    };

    let r = raw_recipe.sanitized();
    let abs_temp = (5500.0 + r.temp * 35.0).round() as i32;
    let has_crop = if r.is_crop_identity() { "False" } else { "True" };

    let mut crs_attrs = String::new();
    let _ = write!(
        crs_attrs,
        "\n      crs:HasSettings=\"True\"\
         \n      crs:Version=\"16.0\"\
         \n      crs:ProcessVersion=\"11.0\"\
         \n      crs:Temperature=\"{abs_temp}\"\
         \n      crs:Tint=\"{}\"\
         \n      crs:IncrementalTemperature=\"{}\"\
         \n      crs:IncrementalTint=\"{}\"\
         \n      crs:Exposure2012=\"{}\"\
         \n      crs:Contrast2012=\"{}\"\
         \n      crs:Highlights2012=\"{}\"\
         \n      crs:Shadows2012=\"{}\"\
         \n      crs:Whites2012=\"{}\"\
         \n      crs:Blacks2012=\"{}\"\
         \n      crs:Vibrance=\"{}\"\
         \n      crs:Saturation=\"{}\"",
        fmt_num(r.tint),
        fmt_num(r.temp),
        fmt_num(r.tint),
        fmt_f32(r.exposure, 2),
        fmt_num(r.contrast),
        fmt_num(r.highlights),
        fmt_num(r.shadows),
        fmt_num(r.whites),
        fmt_num(r.blacks),
        fmt_num(r.vibrance),
        fmt_num(r.saturation),
    );

    let hsl_bands = [
        ("Red", r.hsl.red),
        ("Orange", r.hsl.orange),
        ("Yellow", r.hsl.yellow),
        ("Green", r.hsl.green),
        ("Aqua", r.hsl.aqua),
        ("Blue", r.hsl.blue),
        ("Purple", r.hsl.purple),
        ("Magenta", r.hsl.magenta),
    ];
    for (name, band) in hsl_bands {
        let _ = write!(
            crs_attrs,
            "\n      crs:HueAdjustment{name}=\"{}\"\
             \n      crs:SaturationAdjustment{name}=\"{}\"\
             \n      crs:LuminanceAdjustment{name}=\"{}\"",
            fmt_num(band.hue),
            fmt_num(band.saturation),
            fmt_num(band.luminance),
        );
    }

    let _ = write!(
        crs_attrs,
        "\n      crs:ColorGradeShadowHue=\"{}\"\
         \n      crs:ColorGradeShadowSat=\"{}\"\
         \n      crs:ColorGradeShadowLum=\"{}\"\
         \n      crs:ColorGradeMidtoneHue=\"{}\"\
         \n      crs:ColorGradeMidtoneSat=\"{}\"\
         \n      crs:ColorGradeMidtoneLum=\"{}\"\
         \n      crs:ColorGradeHighlightHue=\"{}\"\
         \n      crs:ColorGradeHighlightSat=\"{}\"\
         \n      crs:ColorGradeHighlightLum=\"{}\"\
         \n      crs:ColorGradeBlending=\"{}\"\
         \n      crs:ColorGradeBalance=\"{}\"\
         \n      crs:PostCropVignetteAmount=\"{}\"\
         \n      crs:PostCropVignetteMidpoint=\"{}\"\
         \n      crs:PostCropVignetteFeather=\"{}\"\
         \n      crs:GrainAmount=\"{}\"\
         \n      crs:GrainSize=\"{}\"\
         \n      crs:GrainFrequency=\"{}\"\
         \n      crs:HasCrop=\"{has_crop}\"\
         \n      crs:CropTop=\"{}\"\
         \n      crs:CropLeft=\"{}\"\
         \n      crs:CropBottom=\"{}\"\
         \n      crs:CropRight=\"{}\"\
         \n      crs:CropAngle=\"{}\"",
        fmt_num(r.color_grading.shadows.hue),
        fmt_num(r.color_grading.shadows.saturation),
        fmt_num(r.color_grading.shadows.luminance),
        fmt_num(r.color_grading.midtones.hue),
        fmt_num(r.color_grading.midtones.saturation),
        fmt_num(r.color_grading.midtones.luminance),
        fmt_num(r.color_grading.highlights.hue),
        fmt_num(r.color_grading.highlights.saturation),
        fmt_num(r.color_grading.highlights.luminance),
        fmt_num(r.color_grading.blending),
        fmt_num(r.color_grading.balance),
        fmt_num(r.vignette.amount),
        fmt_num(r.vignette.midpoint),
        fmt_num(r.vignette.feather),
        fmt_num(r.grain.amount),
        fmt_num(r.grain.size),
        fmt_num(r.grain.roughness),
        fmt_f32(r.crop.top, 6),
        fmt_f32(r.crop.left, 6),
        fmt_f32(r.crop.bottom, 6),
        fmt_f32(r.crop.right, 6),
        fmt_f32(r.crop.angle, 2),
    );

    let curve_rgb = format_tone_curve_xml("crs:ToneCurvePV2012", &r.tone_curve.rgb);
    let curve_red = format_tone_curve_xml("crs:ToneCurvePV2012Red", &r.tone_curve.red);
    let curve_green = format_tone_curve_xml("crs:ToneCurvePV2012Green", &r.tone_curve.green);
    let curve_blue = format_tone_curve_xml("crs:ToneCurvePV2012Blue", &r.tone_curve.blue);

    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n\
  <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n\
    <rdf:Description\n\
      rdf:about=\"\"\n\
      xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\"\n\
      xmlns:triage=\"http://triage.app/ns/1.0/\"\n\
      xmlns:crs=\"http://ns.adobe.com/camera-raw-settings/1.0/\"\n\
      xmp:Rating=\"{rating_str}\"{label_attr}\n\
      triage:PickFlag=\"{pick_str}\"\n\
      triage:SourceFile=\"{source_file}\"{crs_attrs}>\n\
{curve_rgb}\n\
{curve_red}\n\
{curve_green}\n\
{curve_blue}\n\
    </rdf:Description>\n\
  </rdf:RDF>\n\
</x:xmpmeta>\n"
    )
}

pub fn write_xmp_sidecar(asset: &PhotoAsset) -> Result<PathBuf, TriageError> {
    write_xmp_sidecar_with_recipe(asset, None)
}

pub fn write_xmp_sidecar_with_recipe(
    asset: &PhotoAsset,
    edit_recipe: Option<&EditRecipe>,
) -> Result<PathBuf, TriageError> {
    let sidecar_path = xmp_sidecar_path(asset)?;
    let parent = sidecar_path.parent().unwrap_or_else(|| Path::new("."));
    let xml = build_xmp_xml_with_recipe(asset, edit_recipe);

    let mut temp = NamedTempFile::new_in(parent)?;
    temp.write_all(xml.as_bytes())?;
    temp.flush()?;
    temp.as_file().sync_all()?;

    temp.persist(&sidecar_path)
        .map_err(|err| TriageError::Io(err.error))?;

    Ok(sidecar_path)
}

fn embed_target_for_asset(asset: &PhotoAsset) -> Option<PathBuf> {
    // .ARW (including paired .ARW+.JPG) always uses .xmp sidecar.
    if asset.raw_format == Some(CaptureFormat::Arw) {
        return None;
    }
    // Standalone .HEIC always uses .xmp sidecar.
    if asset.raw_path.is_none() && asset.raster_format == Some(CaptureFormat::Heic) {
        return None;
    }
    // .DNG (standalone or paired) embeds into the DNG file.
    if asset.raw_format == Some(CaptureFormat::Dng) {
        return asset
            .raw_path
            .as_deref()
            .or(Some(asset.primary_path.as_str()))
            .map(PathBuf::from);
    }
    // Standalone .JPG embeds into the JPG file.
    if asset.raster_format == Some(CaptureFormat::Jpg) {
        return asset
            .raster_path
            .as_deref()
            .or(Some(asset.primary_path.as_str()))
            .map(PathBuf::from);
    }
    None
}

pub fn export_xmp_batch(
    repo: &CatalogRepository,
    req: &ExportXmpRequest,
) -> Result<ExportXmpReport, TriageError> {
    let embedder = ExifToolXmpEmbedder;
    export_xmp_batch_with_embedder(repo, req, &embedder)
}

pub fn export_xmp_batch_with_embedder(
    repo: &CatalogRepository,
    req: &ExportXmpRequest,
    embedder: &dyn XmpEmbedder,
) -> Result<ExportXmpReport, TriageError> {
    let total_in_scope = repo.count_photos_in_scope(req.photo_ids.as_deref())?;
    let assets = repo.get_photos_for_export(req)?;
    let skipped_count = total_in_scope.saturating_sub(assets.len());

    let mut written_paths = Vec::new();
    let mut synced_ids = Vec::new();
    let mut errors = Vec::new();
    let mut embedded_count = 0usize;
    let mut sidecar_count = 0usize;

    for asset in &assets {
        let edit_recipe = match repo.get_edit_recipe(&asset.id) {
            Ok(recipe) => recipe,
            Err(err) => {
                errors.push(format!("{}: {}", asset.primary_path, err));
                continue;
            }
        };

        let xml = build_xmp_xml_with_recipe(asset, edit_recipe.as_ref());

        if let Some(target_path) = embed_target_for_asset(asset) {
            if embedder.is_available() && embedder.embed_xmp(&target_path, &xml).is_ok() {
                written_paths.push(normalize_path_str(&target_path));
                synced_ids.push(asset.id.clone());
                embedded_count += 1;
                continue;
            }
        }

        match write_xmp_sidecar_with_recipe(asset, edit_recipe.as_ref()) {
            Ok(path) => {
                written_paths.push(normalize_path_str(&path));
                synced_ids.push(asset.id.clone());
                sidecar_count += 1;
            }
            Err(err) => {
                errors.push(format!("{}: {}", asset.primary_path, err));
            }
        }
    }

    if !synced_ids.is_empty() {
        repo.mark_xmp_synced(&synced_ids, now_epoch_ms())?;
    }

    Ok(ExportXmpReport {
        exported_count: written_paths.len(),
        skipped_count,
        written_paths,
        errors,
        embedded_count,
        sidecar_count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit_recipe::{ColorWheel, CropSettings, HslBand};
    use crate::models::{
        build_stem_key, compute_photo_id, ColorLabel, PairStatus, PreviewStatus,
    };
    use std::fs;
    use std::sync::Mutex;
    use tempfile::tempdir;

    fn sample_asset(primary_path: &Path, file_name: &str) -> PhotoAsset {
        let parent = primary_path.parent().unwrap();
        let stem = primary_path.file_stem().unwrap().to_str().unwrap();
        let stem_key = build_stem_key(parent, stem);
        PhotoAsset {
            id: compute_photo_id(&stem_key),
            stem_key,
            file_name: file_name.to_string(),
            primary_path: normalize_path_str(primary_path),
            raw_path: Some(normalize_path_str(primary_path)),
            raster_path: None,
            raw_format: Some(CaptureFormat::Arw),
            raster_format: None,
            pair_status: PairStatus::RawOnly,
            camera_make: Some("SONY".to_string()),
            camera_model: Some("ILCE-6700".to_string()),
            capture_time_ms: Some(1_750_000_000_000),
            capture_time_iso: Some("2025-06-15T10:00:00.000Z".to_string()),
            width: Some(6192),
            height: Some(4128),
            orientation: 1,
            iso: Some(400),
            shutter_speed: Some("1/500".to_string()),
            aperture: Some(2.8),
            focal_length_mm: Some(35.0),
            thumb_path: None,
            preview_path: None,
            preview_status: PreviewStatus::Ready,
            preview_note: None,
            pick_flag: PickFlag::Pick,
            rating: 4,
            color_label: ColorLabel::Green,
            xmp_synced_at_ms: None,
            file_size_bytes: 1024,
            modified_time_ms: 1_750_000_000_000,
            imported_at_ms: 1_750_000_001_000,
        }
    }

    struct MockEmbedder {
        available: bool,
        fail_embed: bool,
        calls: Mutex<Vec<(PathBuf, String)>>,
    }

    impl MockEmbedder {
        fn new(available: bool, fail_embed: bool) -> Self {
            Self {
                available,
                fail_embed,
                calls: Mutex::new(Vec::new()),
            }
        }
    }

    impl XmpEmbedder for MockEmbedder {
        fn is_available(&self) -> bool {
            self.available
        }

        fn embed_xmp(&self, target_path: &Path, xmp_xml: &str) -> Result<(), TriageError> {
            self.calls
                .lock()
                .unwrap()
                .push((target_path.to_path_buf(), xmp_xml.to_string()));
            if self.fail_embed {
                Err(TriageError::Internal("simulated exiftool failure".into()))
            } else {
                Ok(())
            }
        }
    }

    #[test]
    fn xmp_xml_formatting_reject_minus_one_and_escaping() {
        let dir = tempdir().unwrap();
        let p = dir.path().join("A&B <1>.ARW");
        let mut asset = sample_asset(&p, "A&B <\"1'>.ARW + .JPG");
        asset.pick_flag = PickFlag::Reject;
        asset.rating = 5;
        asset.color_label = ColorLabel::Purple;

        let xml = build_xmp_xml(&asset);
        assert!(xml.contains("xmlns:x=\"adobe:ns:meta/\""));
        assert!(xml.contains("xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\""));
        assert!(xml.contains("xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\""));
        assert!(xml.contains("xmlns:triage=\"http://triage.app/ns/1.0/\""));
        assert!(xml.contains("xmlns:crs=\"http://ns.adobe.com/camera-raw-settings/1.0/\""));
        assert!(xml.contains("xmp:Rating=\"-1\""));
        assert!(xml.contains("xmp:Label=\"Purple\""));
        assert!(xml.contains("triage:PickFlag=\"reject\""));
        assert!(xml.contains("triage:SourceFile=\"A&amp;B &lt;&quot;1&apos;&gt;.ARW + .JPG\""));

        // ColorLabel::None omits xmp:Label and Pick uses asset.rating
        asset.pick_flag = PickFlag::Pick;
        asset.rating = 3;
        asset.color_label = ColorLabel::None;
        let xml_no_label = build_xmp_xml(&asset);
        assert!(xml_no_label.contains("xmp:Rating=\"3\""));
        assert!(!xml_no_label.contains("xmp:Label="));
        assert!(xml_no_label.contains("triage:PickFlag=\"pick\""));
    }

    #[test]
    fn xmp_xml_with_recipe_serializes_full_crs_settings() {
        let dir = tempdir().unwrap();
        let p = dir.path().join("DSC0001.ARW");
        let asset = sample_asset(&p, "DSC0001.ARW");

        let mut recipe = EditRecipe::default();
        recipe.exposure = 0.75;
        recipe.contrast = 20.0;
        recipe.highlights = -35.0;
        recipe.shadows = 40.0;
        recipe.whites = 10.0;
        recipe.blacks = -15.0;
        recipe.temp = 20.0; // Temperature = 5500 + 20*35 = 6200
        recipe.tint = -8.0;
        recipe.vibrance = 18.0;
        recipe.saturation = 5.0;
        recipe.tone_curve.rgb = vec![
            CurvePoint { x: 0.0, y: 0.0 },
            CurvePoint { x: 0.5, y: 0.6 },
            CurvePoint { x: 1.0, y: 1.0 },
        ];
        recipe.hsl.orange = HslBand {
            hue: -6.0,
            saturation: 12.0,
            luminance: 8.0,
        };
        recipe.color_grading.shadows = ColorWheel {
            hue: 215.0,
            saturation: 24.0,
            luminance: -4.0,
        };
        recipe.color_grading.blending = 65.0;
        recipe.color_grading.balance = -15.0;
        recipe.vignette.amount = -25.0;
        recipe.vignette.midpoint = 45.0;
        recipe.vignette.feather = 70.0;
        recipe.grain.amount = 16.0;
        recipe.grain.size = 30.0;
        recipe.grain.roughness = 55.0;
        recipe.crop = CropSettings {
            top: 0.05,
            left: 0.10,
            bottom: 0.95,
            right: 0.90,
            angle: 1.5,
            aspect_ratio: Some("4:5".to_string()),
        };

        let xml = build_xmp_xml_with_recipe(&asset, Some(&recipe));
        assert!(xml.contains("xmlns:crs=\"http://ns.adobe.com/camera-raw-settings/1.0/\""));
        assert!(xml.contains("crs:HasSettings=\"True\""));
        assert!(xml.contains("crs:Version=\"16.0\""));
        assert!(xml.contains("crs:ProcessVersion=\"11.0\""));
        assert!(xml.contains("crs:Exposure2012=\"0.75\""));
        assert!(xml.contains("crs:Contrast2012=\"20\""));
        assert!(xml.contains("crs:Highlights2012=\"-35\""));
        assert!(xml.contains("crs:Shadows2012=\"40\""));
        assert!(xml.contains("crs:Whites2012=\"10\""));
        assert!(xml.contains("crs:Blacks2012=\"-15\""));
        assert!(xml.contains("crs:Temperature=\"6200\""));
        assert!(xml.contains("crs:IncrementalTemperature=\"20\""));
        assert!(xml.contains("crs:IncrementalTint=\"-8\""));
        assert!(xml.contains("crs:Vibrance=\"18\""));
        assert!(xml.contains("crs:Saturation=\"5\""));
        assert!(xml.contains("crs:HueAdjustmentOrange=\"-6\""));
        assert!(xml.contains("crs:SaturationAdjustmentOrange=\"12\""));
        assert!(xml.contains("crs:LuminanceAdjustmentOrange=\"8\""));
        assert!(xml.contains("crs:ColorGradeShadowHue=\"215\""));
        assert!(xml.contains("crs:ColorGradeShadowSat=\"24\""));
        assert!(xml.contains("crs:ColorGradeShadowLum=\"-4\""));
        assert!(xml.contains("crs:ColorGradeBlending=\"65\""));
        assert!(xml.contains("crs:ColorGradeBalance=\"-15\""));
        assert!(xml.contains("crs:PostCropVignetteAmount=\"-25\""));
        assert!(xml.contains("crs:PostCropVignetteMidpoint=\"45\""));
        assert!(xml.contains("crs:PostCropVignetteFeather=\"70\""));
        assert!(xml.contains("crs:GrainAmount=\"16\""));
        assert!(xml.contains("crs:GrainSize=\"30\""));
        assert!(xml.contains("crs:GrainFrequency=\"55\""));
        assert!(xml.contains("crs:HasCrop=\"True\""));
        assert!(xml.contains("crs:CropTop=\"0.050000\""));
        assert!(xml.contains("crs:CropAngle=\"1.50\""));
        assert!(xml.contains("<crs:ToneCurvePV2012>"));
        assert!(xml.contains("<rdf:li>128, 153</rdf:li>"));
        assert!(xml.contains("<crs:ToneCurvePV2012Red>"));
        assert!(xml.contains("<crs:ToneCurvePV2012Green>"));
        assert!(xml.contains("<crs:ToneCurvePV2012Blue>"));
    }

    #[test]
    fn atomic_sidecar_write_and_batch_export_handle_filters_and_errors() {
        let dir = tempdir().unwrap();
        let existing_a = dir.path().join("DSC0001.ARW");
        let existing_b = dir.path().join("DSC0002.JPG");
        let missing_dir_file = dir.path().join("nonexistent_dir").join("DSC0003.ARW");

        let mut a1 = sample_asset(&existing_a, "DSC0001.ARW + .JPG");
        a1.pick_flag = PickFlag::Pick;
        a1.rating = 5;
        a1.color_label = ColorLabel::Blue;

        let mut a2 = sample_asset(&existing_b, "DSC0002.JPG");
        a2.pair_status = PairStatus::RasterOnly;
        a2.raw_path = None;
        a2.raw_format = None;
        a2.raster_path = Some(normalize_path_str(&existing_b));
        a2.raster_format = Some(CaptureFormat::Jpg);
        a2.pick_flag = PickFlag::Unflagged;
        a2.rating = 0;
        a2.color_label = ColorLabel::None;

        let mut a3 = sample_asset(&missing_dir_file, "DSC0003.ARW");
        a3.pick_flag = PickFlag::Reject;
        a3.rating = 0;
        a3.color_label = ColorLabel::Red;

        // Pre-create stale sidecar to test atomic overwrite
        let sidecar_a = dir.path().join("DSC0001.xmp");
        fs::write(&sidecar_a, "stale content").unwrap();

        let repo = CatalogRepository::open_in_memory().unwrap();
        repo.upsert_assets(&[a1.clone(), a2.clone(), a3.clone()])
            .unwrap();

        let report = export_xmp_batch(
            &repo,
            &ExportXmpRequest {
                photo_ids: None,
                only_rated_or_flagged: true,
            },
        )
        .unwrap();

        assert_eq!(report.exported_count, 1);
        assert_eq!(report.sidecar_count, 1);
        assert_eq!(report.embedded_count, 0);
        assert_eq!(report.skipped_count, 1);
        assert_eq!(report.written_paths.len(), 1);
        assert_eq!(report.errors.len(), 1);
        assert!(sidecar_a.exists());
        assert!(!dir.path().join("DSC0002.xmp").exists());

        let written_xml = fs::read_to_string(&sidecar_a).unwrap();
        assert!(written_xml.contains("xmp:Rating=\"5\""));
        assert!(written_xml.contains("xmp:Label=\"Blue\""));
        assert!(written_xml.contains("triage:PickFlag=\"pick\""));

        // Verify xmp_synced_at_ms updated only for exported asset
        let snap = repo.query_catalog(None).unwrap();
        let p1 = snap.photos.iter().find(|p| p.asset.id == a1.id).unwrap();
        let p2 = snap.photos.iter().find(|p| p.asset.id == a2.id).unwrap();
        let p3 = snap.photos.iter().find(|p| p.asset.id == a3.id).unwrap();
        assert!(p1.asset.xmp_synced_at_ms.is_some());
        assert!(p2.asset.xmp_synced_at_ms.is_none());
        assert!(p3.asset.xmp_synced_at_ms.is_none());
    }

    #[test]
    fn routing_embeds_dng_and_jpg_when_available_and_falls_back_gracefully() {
        let dir = tempdir().unwrap();
        let arw_path = dir.path().join("A.ARW");
        let dng_path = dir.path().join("B.DNG");
        let jpg_path = dir.path().join("C.JPG");
        let heic_path = dir.path().join("D.HEIC");
        fs::write(&arw_path, b"arw").unwrap();
        fs::write(&dng_path, b"dng").unwrap();
        fs::write(&jpg_path, b"jpg").unwrap();
        fs::write(&heic_path, b"heic").unwrap();

        let arw_asset = sample_asset(&arw_path, "A.ARW");

        let mut dng_asset = sample_asset(&dng_path, "B.DNG");
        dng_asset.raw_format = Some(CaptureFormat::Dng);

        let mut jpg_asset = sample_asset(&jpg_path, "C.JPG");
        jpg_asset.pair_status = PairStatus::RasterOnly;
        jpg_asset.raw_path = None;
        jpg_asset.raw_format = None;
        jpg_asset.raster_path = Some(normalize_path_str(&jpg_path));
        jpg_asset.raster_format = Some(CaptureFormat::Jpg);

        let mut heic_asset = sample_asset(&heic_path, "D.HEIC");
        heic_asset.pair_status = PairStatus::RasterOnly;
        heic_asset.raw_path = None;
        heic_asset.raw_format = None;
        heic_asset.raster_path = Some(normalize_path_str(&heic_path));
        heic_asset.raster_format = Some(CaptureFormat::Heic);

        let repo = CatalogRepository::open_in_memory().unwrap();
        repo.upsert_assets(&[
            arw_asset.clone(),
            dng_asset.clone(),
            jpg_asset.clone(),
            heic_asset.clone(),
        ])
        .unwrap();

        let mut recipe = EditRecipe::default();
        recipe.exposure = 1.1;
        repo.upsert_edit_recipe(&dng_asset.id, &recipe).unwrap();

        // 1. Mock embedder available & succeeding: DNG + JPG embedded, ARW + HEIC sidecars
        let ok_embedder = MockEmbedder::new(true, false);
        let report_ok = export_xmp_batch_with_embedder(
            &repo,
            &ExportXmpRequest {
                photo_ids: None,
                only_rated_or_flagged: false,
            },
            &ok_embedder,
        )
        .unwrap();

        assert_eq!(report_ok.exported_count, 4);
        assert_eq!(report_ok.embedded_count, 2);
        assert_eq!(report_ok.sidecar_count, 2);
        assert!(report_ok.errors.is_empty());
        assert!(dir.path().join("A.xmp").exists());
        assert!(dir.path().join("D.xmp").exists());
        assert!(!dir.path().join("B.xmp").exists());
        assert!(!dir.path().join("C.xmp").exists());

        let calls = ok_embedder.calls.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert!(calls.iter().any(|(p, xml)| p == &dng_path && xml.contains("crs:Exposure2012=\"1.10\"")));
        assert!(calls.iter().any(|(p, _)| p == &jpg_path));

        // 2. Embedder fails -> falls back to sidecars for DNG + JPG
        let fail_embedder = MockEmbedder::new(true, true);
        let report_fail = export_xmp_batch_with_embedder(
            &repo,
            &ExportXmpRequest {
                photo_ids: None,
                only_rated_or_flagged: false,
            },
            &fail_embedder,
        )
        .unwrap();
        assert_eq!(report_fail.exported_count, 4);
        assert_eq!(report_fail.embedded_count, 0);
        assert_eq!(report_fail.sidecar_count, 4);
        assert!(dir.path().join("B.xmp").exists());
        assert!(dir.path().join("C.xmp").exists());

        // 3. Embedder unavailable -> falls back to sidecars without calling embed_xmp
        fs::remove_file(dir.path().join("B.xmp")).unwrap();
        let unavail_embedder = MockEmbedder::new(false, false);
        let report_unavail = export_xmp_batch_with_embedder(
            &repo,
            &ExportXmpRequest {
                photo_ids: Some(vec![dng_asset.id.clone()]),
                only_rated_or_flagged: false,
            },
            &unavail_embedder,
        )
        .unwrap();
        assert_eq!(report_unavail.exported_count, 1);
        assert_eq!(report_unavail.embedded_count, 0);
        assert_eq!(report_unavail.sidecar_count, 1);
        assert!(unavail_embedder.calls.lock().unwrap().is_empty());
        assert!(dir.path().join("B.xmp").exists());
    }
}
