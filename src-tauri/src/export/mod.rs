use std::fs;
use std::path::Path;

use image::{ImageFormat, RgbImage};

use crate::error::TriageError;
use crate::ingest::heic::HeicDecoder;
use crate::models::{CaptureFormat, PhotoAsset};
use crate::preview::{apply_exif_orientation, extract_source_rgb};

pub mod cube_lut;
pub mod jpeg_batch;
pub mod tiff16;
pub mod xmp;

pub use cube_lut::{bake_cube_lut_string, export_cube_lut_for_photo, CUBE_LUT_SIZE};
pub use jpeg_batch::{batch_export_jpeg, DEFAULT_BATCH_JPEG_QUALITY};
pub use tiff16::{encode_tiff16_rgb, export_tiff16_batch};
pub use xmp::{
    build_xmp_xml, build_xmp_xml_with_recipe, escape_xml, export_xmp_batch,
    export_xmp_batch_with_embedder, write_xmp_sidecar, write_xmp_sidecar_with_recipe,
    xmp_sidecar_path, ExifToolXmpEmbedder, XmpEmbedder,
};

/// Decode full-resolution RGB image for export with preference:
/// 1. Full-res `.JPG` (`raster_path` when `raster_format == Some(CaptureFormat::Jpg)`)
/// 2. `extract_source_rgb` (embedded RAW JPEG or HEIC via `HeicDecoder`)
/// 3. Cached `preview_path` fallback
pub(crate) fn decode_fullres_source_rgb(
    asset: &PhotoAsset,
    heic_decoder: &dyn HeicDecoder,
) -> Result<RgbImage, TriageError> {
    if asset.raster_format == Some(CaptureFormat::Jpg) {
        if let Some(ref jpg_path) = asset.raster_path {
            let p = Path::new(jpg_path);
            if p.exists() {
                if let Ok(bytes) = fs::read(p) {
                    if let Ok(dyn_img) = image::load_from_memory_with_format(&bytes, ImageFormat::Jpeg)
                    {
                        return Ok(apply_exif_orientation(dyn_img, asset.orientation));
                    }
                }
            }
        }
    }

    match extract_source_rgb(asset, heic_decoder) {
        Ok(rgb) => Ok(rgb),
        Err(extract_err) => {
            if let Some(ref preview_path) = asset.preview_path {
                let p = Path::new(preview_path);
                if p.exists() {
                    if let Ok(img) = image::open(p) {
                        return Ok(img.to_rgb8());
                    }
                }
            }
            Err(TriageError::InvalidInput(format!(
                "unable to decode source image for '{}': {extract_err}",
                asset.file_name
            )))
        }
    }
}
