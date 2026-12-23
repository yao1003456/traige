use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeicContainerInfo {
    pub major_brand: String,
    pub minor_version: u32,
    pub compatible_brands: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedRaster {
    pub width: u32,
    pub height: u32,
    pub rgb8: Vec<u8>,
}

#[derive(Debug, thiserror::Error)]
pub enum HeicDecodeError {
    #[error("HEIC codec unavailable: {0}")]
    MissingCodec(String),

    #[error("Invalid HEIC ISO BMFF container: {0}")]
    InvalidContainer(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

pub trait HeicDecoder: Send + Sync {
    fn decode_to_rgb8(&self, path: &Path) -> Result<DecodedRaster, HeicDecodeError>;
}

const VALID_HEIC_BRANDS: [&str; 5] = ["heic", "heix", "hevc", "mif1", "msf1"];

/// Parse and validate an ISO BMFF `ftyp` box from a `.HEIC` file.
pub fn parse_heic_container(path: &Path) -> Result<HeicContainerInfo, HeicDecodeError> {
    let mut file = File::open(path)?;
    let mut header = vec![0u8; 4096];
    let n = file.read(&mut header)?;
    header.truncate(n);
    parse_heic_container_bytes(&header)
}

/// Parse and validate an ISO BMFF `ftyp` box from leading file bytes.
pub fn parse_heic_container_bytes(bytes: &[u8]) -> Result<HeicContainerInfo, HeicDecodeError> {
    if bytes.len() < 16 {
        return Err(HeicDecodeError::InvalidContainer(
            "file shorter than 16-byte ISO BMFF ftyp box".into(),
        ));
    }

    let box_size = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    if &bytes[4..8] != b"ftyp" {
        return Err(HeicDecodeError::InvalidContainer(
            "missing ISO BMFF 'ftyp' box at offset 4".into(),
        ));
    }

    let effective_end = if box_size == 0 {
        bytes.len()
    } else if box_size < 16 {
        return Err(HeicDecodeError::InvalidContainer(format!(
            "invalid 'ftyp' box size {box_size}"
        )));
    } else {
        box_size.min(bytes.len())
    };

    let major_brand = String::from_utf8_lossy(&bytes[8..12]).into_owned();
    let minor_version = u32::from_be_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);

    let mut compatible_brands = Vec::new();
    let mut pos = 16usize;
    while pos + 4 <= effective_end {
        compatible_brands.push(String::from_utf8_lossy(&bytes[pos..pos + 4]).into_owned());
        pos += 4;
    }

    let brand_matches = VALID_HEIC_BRANDS.contains(&major_brand.as_str())
        || compatible_brands
            .iter()
            .any(|b| VALID_HEIC_BRANDS.contains(&b.as_str()));

    if !brand_matches {
        return Err(HeicDecodeError::InvalidContainer(format!(
            "unsupported ISO BMFF brand '{major_brand}' (compat: {compatible_brands:?})"
        )));
    }

    Ok(HeicContainerInfo {
        major_brand,
        minor_version,
        compatible_brands,
    })
}

/// Deterministic stub decoder that always reports `MissingCodec` for valid HEIC containers.
#[derive(Debug, Default, Clone, Copy)]
pub struct MissingCodecHeicDecoder;

impl HeicDecoder for MissingCodecHeicDecoder {
    fn decode_to_rgb8(&self, path: &Path) -> Result<DecodedRaster, HeicDecodeError> {
        let _ = parse_heic_container(path)?;
        Err(HeicDecodeError::MissingCodec(
            "HEIC codec disabled or missing (stub decoder)".into(),
        ))
    }
}

/// Windows Imaging Component (WIC) HEIC decoder with graceful `MissingCodec` fallback.
#[derive(Debug, Default, Clone, Copy)]
pub struct WindowsWicHeicDecoder;

#[cfg(windows)]
mod win_wic {
    use super::*;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::{HRESULT, PCWSTR};
    use windows::Win32::Foundation::{GENERIC_READ, RPC_E_CHANGED_MODE, S_FALSE, S_OK};
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat24bppRGB, IWICImagingFactory,
        WICConvertBitmapSource, WICDecodeMetadataCacheOnDemand,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_MULTITHREADED,
    };

    const WINCODEC_ERR_UNKNOWNIMAGEFORMAT: HRESULT = HRESULT(0x88982F07u32 as i32);
    const WINCODEC_ERR_COMPONENTNOTFOUND: HRESULT = HRESULT(0x88982F50u32 as i32);
    const WINCODEC_ERR_COMPONENTINITIALIZEFAILURE: HRESULT = HRESULT(0x88982F8Bu32 as i32);
    const REGDB_E_CLASSNOTREG: HRESULT = HRESULT(0x80040154u32 as i32);

    struct ComGuard {
        should_uninit: bool,
    }

    impl ComGuard {
        fn init_multithreaded() -> Result<Self, HeicDecodeError> {
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            if hr == S_OK || hr == S_FALSE {
                Ok(Self {
                    should_uninit: true,
                })
            } else if hr == RPC_E_CHANGED_MODE {
                Ok(Self {
                    should_uninit: false,
                })
            } else {
                Err(HeicDecodeError::MissingCodec(format!(
                    "CoInitializeEx failed with HRESULT 0x{:08X}",
                    hr.0 as u32
                )))
            }
        }
    }

    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.should_uninit {
                unsafe { CoUninitialize() };
            }
        }
    }

    fn is_missing_codec_hr(hr: HRESULT) -> bool {
        hr == WINCODEC_ERR_COMPONENTNOTFOUND
            || hr == REGDB_E_CLASSNOTREG
            || hr == WINCODEC_ERR_COMPONENTINITIALIZEFAILURE
            || hr == WINCODEC_ERR_UNKNOWNIMAGEFORMAT
    }

    fn map_wic_err(context: &str, err: windows::core::Error) -> HeicDecodeError {
        let hr = err.code();
        if is_missing_codec_hr(hr) {
            HeicDecodeError::MissingCodec(format!(
                "{context}: HEIC/HEVC WIC codec not installed (HRESULT 0x{:08X})",
                hr.0 as u32
            ))
        } else {
            HeicDecodeError::InvalidContainer(format!(
                "{context} failed (HRESULT 0x{:08X}): {err}",
                hr.0 as u32
            ))
        }
    }

    pub fn decode_with_wic(path: &Path) -> Result<DecodedRaster, HeicDecodeError> {
        let _info = parse_heic_container(path)?;
        // Verify file exists/readable cleanly before COM calls.
        let _meta = fs::metadata(path)?;

        let _com = ComGuard::init_multithreaded()?;

        let wide_path: Vec<u16> = OsStr::new(path)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        unsafe {
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| map_wic_err("CoCreateInstance(CLSID_WICImagingFactory)", e))?;

            let decoder = factory
                .CreateDecoderFromFilename(
                    PCWSTR(wide_path.as_ptr()),
                    None,
                    GENERIC_READ,
                    WICDecodeMetadataCacheOnDemand,
                )
                .map_err(|e| map_wic_err("CreateDecoderFromFilename", e))?;

            let frame = decoder
                .GetFrame(0)
                .map_err(|e| map_wic_err("GetFrame(0)", e))?;

            let converted = WICConvertBitmapSource(&GUID_WICPixelFormat24bppRGB, &frame)
                .map_err(|e| map_wic_err("WICConvertBitmapSource", e))?;

            let mut width = 0u32;
            let mut height = 0u32;
            converted
                .GetSize(&mut width, &mut height)
                .map_err(|e| map_wic_err("GetSize", e))?;

            if width == 0 || height == 0 {
                return Err(HeicDecodeError::InvalidContainer(
                    "WIC decoded zero-sized HEIC frame".into(),
                ));
            }

            let stride = width.checked_mul(3).ok_or_else(|| {
                HeicDecodeError::InvalidContainer("HEIC width stride overflow".into())
            })?;
            let total_bytes = (stride as usize)
                .checked_mul(height as usize)
                .ok_or_else(|| {
                    HeicDecodeError::InvalidContainer("HEIC pixel buffer size overflow".into())
                })?;

            let mut rgb8 = vec![0u8; total_bytes];
            converted
                .CopyPixels(std::ptr::null(), stride, &mut rgb8)
                .map_err(|e| map_wic_err("CopyPixels", e))?;

            Ok(DecodedRaster {
                width,
                height,
                rgb8,
            })
        }
    }
}

impl HeicDecoder for WindowsWicHeicDecoder {
    fn decode_to_rgb8(&self, path: &Path) -> Result<DecodedRaster, HeicDecodeError> {
        #[cfg(windows)]
        {
            win_wic::decode_with_wic(path)
        }
        #[cfg(not(windows))]
        {
            let _ = parse_heic_container(path)?;
            Err(HeicDecodeError::MissingCodec(
                "Windows WIC HEIC decoder is only available on Windows".into(),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::build_synthetic_heic_stub;
    use tempfile::tempdir;

    #[test]
    fn validates_iso_bmff_heic_container_and_rejects_invalid_bytes() {
        let valid = build_synthetic_heic_stub();
        let info = parse_heic_container_bytes(&valid).unwrap();
        assert_eq!(info.major_brand, "heic");
        assert!(info.compatible_brands.contains(&"mif1".to_string()));

        let invalid = b"not_a_heic_container_at_all";
        let err = parse_heic_container_bytes(invalid).unwrap_err();
        assert!(matches!(err, HeicDecodeError::InvalidContainer(_)));
    }

    #[test]
    fn missing_codec_stub_and_windows_wic_never_panic_on_heic_stub() {
        let dir = tempdir().unwrap();
        let heic_path = dir.path().join("IMG_001.HEIC");
        fs::write(&heic_path, build_synthetic_heic_stub()).unwrap();

        let stub = MissingCodecHeicDecoder;
        let stub_err = stub.decode_to_rgb8(&heic_path).unwrap_err();
        assert!(matches!(stub_err, HeicDecodeError::MissingCodec(_)));

        let wic = WindowsWicHeicDecoder;
        let wic_res = wic.decode_to_rgb8(&heic_path);
        // Synthetic stub has no image grid/HEVC bitstream, so WIC either reports MissingCodec
        // (when HEIF/HEVC extension is absent) or InvalidContainer (when extension rejects the stub).
        assert!(matches!(
            wic_res,
            Err(HeicDecodeError::MissingCodec(_)) | Err(HeicDecodeError::InvalidContainer(_))
        ));
    }
}
