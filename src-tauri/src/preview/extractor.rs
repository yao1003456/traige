use std::fs;
use std::path::Path;

use image::imageops::{flip_horizontal, flip_vertical, rotate180, rotate270, rotate90};
use image::{DynamicImage, ImageFormat, RgbImage};

use crate::ingest::heic::{HeicDecodeError, HeicDecoder};
use crate::ingest::tiff_exif::{
    extract_embedded_jpeg_from_file, read_embedded_jpeg_range, EmbeddedJpegRange,
};
use crate::models::{CaptureFormat, PhotoAsset};

#[derive(Debug, thiserror::Error)]
pub enum PreviewExtractError {
    #[error("HEIC codec unavailable: {0}")]
    MissingCodec(String),

    #[error("No embedded JPEG preview found in RAW file: {0}")]
    MissingEmbeddedPreview(String),

    #[error("Unsupported or missing source image path for '{0}'")]
    MissingSource(String),

    #[error("Image decode error: {0}")]
    Image(#[from] image::ImageError),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Preview extraction error: {0}")]
    Other(String),
}

/// Apply EXIF orientation (1..=8) so the returned `RgbImage` is upright.
pub fn apply_exif_orientation(img: DynamicImage, orientation: u16) -> RgbImage {
    let rgb = img.to_rgb8();
    match orientation {
        2 => flip_horizontal(&rgb),
        3 => rotate180(&rgb),
        4 => flip_vertical(&rgb),
        5 => {
            let rotated = rotate90(&rgb);
            flip_horizontal(&rotated)
        }
        6 => rotate90(&rgb),
        7 => {
            let rotated = rotate270(&rgb);
            flip_horizontal(&rotated)
        }
        8 => rotate270(&rgb),
        _ => rgb,
    }
}

/// Decode the source preview image for a `PhotoAsset` into an upright `RgbImage`:
/// 1. `.ARW`/`.DNG` -> extract largest embedded JPEG without RAW demosaicing; fallback to paired raster if lacking.
/// 2. `.JPG` -> decode JPEG directly.
/// 3. `.HEIC` -> decode via `HeicDecoder` (mapping missing codec to `PreviewExtractError::MissingCodec`).
pub fn extract_source_rgb(
    asset: &PhotoAsset,
    heic_decoder: &dyn HeicDecoder,
) -> Result<RgbImage, PreviewExtractError> {
    extract_source_rgb_with_hint(asset, heic_decoder, None)
}

/// Fast path that uses a pre-scanned `EmbeddedJpegRange` to seek straight to the
/// embedded JPEG bytes inside `.ARW`/`.DNG` without re-parsing TIFF headers.
pub fn extract_source_rgb_with_hint(
    asset: &PhotoAsset,
    heic_decoder: &dyn HeicDecoder,
    embedded_jpeg_hint: Option<EmbeddedJpegRange>,
) -> Result<RgbImage, PreviewExtractError> {
    if let Some(ref raw_path) = asset.raw_path {
        let path = Path::new(raw_path);
        let embedded_result = match embedded_jpeg_hint {
            Some(range) => match read_embedded_jpeg_range(path, range) {
                Ok(bytes) => Ok(Some(bytes)),
                Err(_) => extract_embedded_jpeg_from_file(path),
            },
            None => extract_embedded_jpeg_from_file(path),
        };
        match embedded_result {
            Ok(Some(jpeg_bytes)) => {
                let dyn_img = image::load_from_memory_with_format(&jpeg_bytes, ImageFormat::Jpeg)?;
                return Ok(apply_exif_orientation(dyn_img, asset.orientation));
            }
            Ok(None) => {
                if let (Some(ref raster_path), Some(raster_fmt)) =
                    (&asset.raster_path, asset.raster_format)
                {
                    return decode_raster_file(
                        Path::new(raster_path),
                        raster_fmt,
                        asset.orientation,
                        heic_decoder,
                    );
                }
                return Err(PreviewExtractError::MissingEmbeddedPreview(
                    raw_path.clone(),
                ));
            }
            Err(err) => {
                if let (Some(ref raster_path), Some(raster_fmt)) =
                    (&asset.raster_path, asset.raster_format)
                {
                    return decode_raster_file(
                        Path::new(raster_path),
                        raster_fmt,
                        asset.orientation,
                        heic_decoder,
                    );
                }
                return Err(PreviewExtractError::Other(err.to_string()));
            }
        }
    }

    if let (Some(ref raster_path), Some(raster_fmt)) = (&asset.raster_path, asset.raster_format) {
        return decode_raster_file(
            Path::new(raster_path),
            raster_fmt,
            asset.orientation,
            heic_decoder,
        );
    }

    Err(PreviewExtractError::MissingSource(asset.file_name.clone()))
}

fn decode_raster_file(
    path: &Path,
    format: CaptureFormat,
    orientation: u16,
    heic_decoder: &dyn HeicDecoder,
) -> Result<RgbImage, PreviewExtractError> {
    match format {
        CaptureFormat::Jpg => {
            let bytes = fs::read(path)?;
            let dyn_img = image::load_from_memory_with_format(&bytes, ImageFormat::Jpeg)?;
            Ok(apply_exif_orientation(dyn_img, orientation))
        }
        CaptureFormat::Heic => match heic_decoder.decode_to_rgb8(path) {
            Ok(raster) => {
                let rgb = RgbImage::from_raw(raster.width, raster.height, raster.rgb8).ok_or_else(
                    || {
                        PreviewExtractError::Other(
                            "decoded HEIC buffer length did not match dimensions".into(),
                        )
                    },
                )?;
                Ok(apply_exif_orientation(
                    DynamicImage::ImageRgb8(rgb),
                    orientation,
                ))
            }
            Err(HeicDecodeError::MissingCodec(msg)) => Err(PreviewExtractError::MissingCodec(msg)),
            Err(HeicDecodeError::InvalidContainer(msg)) => Err(PreviewExtractError::Other(msg)),
            Err(HeicDecodeError::Io(io_err)) => Err(PreviewExtractError::Io(io_err)),
        },
        CaptureFormat::Arw | CaptureFormat::Dng => {
            Err(PreviewExtractError::MissingSource(path.display().to_string()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ingest::heic::{DecodedRaster, MissingCodecHeicDecoder};
    use crate::ingest::scanner::scan_folder;
    use crate::test_fixtures::{
        build_synthetic_arw, build_synthetic_dng, build_synthetic_heic_stub,
        build_synthetic_jpeg, sharp_checkerboard_pixel, ExifFixtureOptions,
    };
    use tempfile::tempdir;

    struct MockSuccessHeicDecoder;
    impl HeicDecoder for MockSuccessHeicDecoder {
        fn decode_to_rgb8(&self, _path: &Path) -> Result<DecodedRaster, HeicDecodeError> {
            Ok(DecodedRaster {
                width: 4,
                height: 2,
                rgb8: vec![200u8; 4 * 2 * 3],
            })
        }
    }

    #[test]
    fn extracts_arw_and_dng_embedded_jpegs_and_handles_heic_missing_codec() {
        let dir = tempdir().unwrap();
        let opts = ExifFixtureOptions::sony_a6700("2025:06:15 10:00:00", Some("000"));
        let preview_jpg = build_synthetic_jpeg(48, 32, sharp_checkerboard_pixel(4), Some(&opts));

        fs::write(
            dir.path().join("A.ARW"),
            build_synthetic_arw(&preview_jpg, &opts),
        )
        .unwrap();
        fs::write(
            dir.path().join("B.DNG"),
            build_synthetic_dng(&preview_jpg, &opts),
        )
        .unwrap();
        fs::write(dir.path().join("C.HEIC"), build_synthetic_heic_stub()).unwrap();

        let scan = scan_folder(dir.path(), false, None).unwrap();
        let missing = MissingCodecHeicDecoder;

        for asset in &scan.assets {
            if asset.raster_format == Some(CaptureFormat::Heic) {
                let err = extract_source_rgb(asset, &missing).unwrap_err();
                assert!(matches!(err, PreviewExtractError::MissingCodec(_)));

                let ok_heic = extract_source_rgb(asset, &MockSuccessHeicDecoder).unwrap();
                assert_eq!(ok_heic.width(), 4);
                assert_eq!(ok_heic.height(), 2);
            } else {
                let rgb = extract_source_rgb(asset, &missing).unwrap();
                assert_eq!(rgb.width(), 48);
                assert_eq!(rgb.height(), 32);
            }
        }
    }

    #[test]
    fn orientation_rotates_non_square_image_accurately() {
        // 4x2 image with distinct top-left pixel [255, 0, 0]
        let mut img = RgbImage::new(4, 2);
        img.put_pixel(0, 0, image::Rgb([255, 0, 0]));
        img.put_pixel(3, 1, image::Rgb([0, 255, 0]));

        // Orientation 6 = 90 CW -> 2x4, old (0,0) moves to (1,0)
        let rot90 = apply_exif_orientation(DynamicImage::ImageRgb8(img.clone()), 6);
        assert_eq!(rot90.dimensions(), (2, 4));
        assert_eq!(rot90.get_pixel(1, 0).0, [255, 0, 0]);

        // Orientation 8 = 270 CW -> 2x4, old (0,0) moves to (0,3)
        let rot270 = apply_exif_orientation(DynamicImage::ImageRgb8(img), 8);
        assert_eq!(rot270.dimensions(), (2, 4));
        assert_eq!(rot270.get_pixel(0, 3).0, [255, 0, 0]);
    }
}
