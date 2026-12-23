pub mod exiftool;
pub mod heic;
pub mod scanner;
pub mod tiff_exif;

pub use exiftool::{ExifToolHook, FallbackExifMetadata, MetadataFallback};
pub use heic::{
    parse_heic_container, parse_heic_container_bytes, DecodedRaster, HeicContainerInfo,
    HeicDecodeError, HeicDecoder, MissingCodecHeicDecoder, WindowsWicHeicDecoder,
};
pub use scanner::{scan_folder, scan_folder_with_progress, ScanResult};
pub use tiff_exif::{
    extract_embedded_jpeg, extract_embedded_jpeg_from_file, parse_exif_from_file,
    parse_jpeg_exif, parse_tiff_exif, read_embedded_jpeg_range, EmbeddedJpegRange, ParsedExif,
};
