use std::fs;
use std::path::{Path, PathBuf};

use image::codecs::jpeg::JpegEncoder;
use image::{Rgb, RgbImage};

#[derive(Debug, Clone, Default)]
pub struct ExifFixtureOptions {
    pub make: Option<String>,
    pub model: Option<String>,
    pub datetime_original: Option<String>,
    pub subsec_time_original: Option<String>,
    pub iso: Option<u16>,
    pub fnumber: Option<(u32, u32)>,
    pub exposure_time: Option<(u32, u32)>,
    pub focal_length: Option<(u32, u32)>,
    pub orientation: Option<u16>,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

impl ExifFixtureOptions {
    pub fn sony_a6700(datetime_original: &str, subsec: Option<&str>) -> Self {
        Self {
            make: Some("SONY".to_string()),
            model: Some("ILCE-6700".to_string()),
            datetime_original: Some(datetime_original.to_string()),
            subsec_time_original: subsec.map(ToString::to_string),
            iso: Some(400),
            fnumber: Some((28, 10)),
            exposure_time: Some((1, 500)),
            focal_length: Some((35, 1)),
            orientation: Some(1),
            width: None,
            height: None,
        }
    }

    pub fn samsung_s25_ultra(datetime_original: &str, subsec: Option<&str>) -> Self {
        Self {
            make: Some("SAMSUNG".to_string()),
            model: Some("SM-S938B".to_string()),
            datetime_original: Some(datetime_original.to_string()),
            subsec_time_original: subsec.map(ToString::to_string),
            iso: Some(100),
            fnumber: Some((17, 10)),
            exposure_time: Some((1, 1000)),
            focal_length: Some((23, 1)),
            orientation: Some(1),
            width: None,
            height: None,
        }
    }
}

const TIFF_TYPE_BYTE: u16 = 1;
const TIFF_TYPE_ASCII: u16 = 2;
const TIFF_TYPE_SHORT: u16 = 3;
const TIFF_TYPE_LONG: u16 = 4;
const TIFF_TYPE_RATIONAL: u16 = 5;

enum TagValue {
    Inline {
        field_type: u16,
        count: u32,
        bytes: [u8; 4],
    },
    OutOfLine {
        field_type: u16,
        count: u32,
        data: Vec<u8>,
    },
    IfdRef {
        target_ifd: usize,
    },
    BlobRef {
        target_blob: usize,
    },
}

struct TagEntry {
    tag: u16,
    value: TagValue,
}

struct IfdSpec {
    entries: Vec<TagEntry>,
    next_ifd: Option<usize>,
}

struct TiffBuilder {
    ifds: Vec<IfdSpec>,
    blobs: Vec<Vec<u8>>,
}

impl TiffBuilder {
    fn new() -> Self {
        Self {
            ifds: Vec::new(),
            blobs: Vec::new(),
        }
    }

    fn add_ifd(&mut self) -> usize {
        let idx = self.ifds.len();
        self.ifds.push(IfdSpec {
            entries: Vec::new(),
            next_ifd: None,
        });
        idx
    }

    fn add_blob(&mut self, data: Vec<u8>) -> usize {
        let idx = self.blobs.len();
        self.blobs.push(data);
        idx
    }

    fn set_next_ifd(&mut self, ifd_idx: usize, next: usize) {
        self.ifds[ifd_idx].next_ifd = Some(next);
    }

    fn push_short(&mut self, ifd_idx: usize, tag: u16, val: u16) {
        let mut bytes = [0u8; 4];
        bytes[0..2].copy_from_slice(&val.to_le_bytes());
        self.ifds[ifd_idx].entries.push(TagEntry {
            tag,
            value: TagValue::Inline {
                field_type: TIFF_TYPE_SHORT,
                count: 1,
                bytes,
            },
        });
    }

    fn push_long(&mut self, ifd_idx: usize, tag: u16, val: u32) {
        self.ifds[ifd_idx].entries.push(TagEntry {
            tag,
            value: TagValue::Inline {
                field_type: TIFF_TYPE_LONG,
                count: 1,
                bytes: val.to_le_bytes(),
            },
        });
    }

    fn push_bytes4(&mut self, ifd_idx: usize, tag: u16, bytes: [u8; 4]) {
        self.ifds[ifd_idx].entries.push(TagEntry {
            tag,
            value: TagValue::Inline {
                field_type: TIFF_TYPE_BYTE,
                count: 4,
                bytes,
            },
        });
    }

    fn push_ascii(&mut self, ifd_idx: usize, tag: u16, text: &str) {
        let mut data = text.as_bytes().to_vec();
        data.push(0);
        let count = data.len() as u32;
        if data.len() <= 4 {
            let mut bytes = [0u8; 4];
            bytes[..data.len()].copy_from_slice(&data);
            self.ifds[ifd_idx].entries.push(TagEntry {
                tag,
                value: TagValue::Inline {
                    field_type: TIFF_TYPE_ASCII,
                    count,
                    bytes,
                },
            });
        } else {
            self.ifds[ifd_idx].entries.push(TagEntry {
                tag,
                value: TagValue::OutOfLine {
                    field_type: TIFF_TYPE_ASCII,
                    count,
                    data,
                },
            });
        }
    }

    fn push_rational(&mut self, ifd_idx: usize, tag: u16, num: u32, den: u32) {
        let mut data = Vec::with_capacity(8);
        data.extend_from_slice(&num.to_le_bytes());
        data.extend_from_slice(&den.to_le_bytes());
        self.ifds[ifd_idx].entries.push(TagEntry {
            tag,
            value: TagValue::OutOfLine {
                field_type: TIFF_TYPE_RATIONAL,
                count: 1,
                data,
            },
        });
    }

    fn push_ifd_ref(&mut self, ifd_idx: usize, tag: u16, target_ifd: usize) {
        self.ifds[ifd_idx].entries.push(TagEntry {
            tag,
            value: TagValue::IfdRef { target_ifd },
        });
    }

    fn push_blob_ref(&mut self, ifd_idx: usize, tag: u16, target_blob: usize) {
        self.ifds[ifd_idx].entries.push(TagEntry {
            tag,
            value: TagValue::BlobRef { target_blob },
        });
    }

    fn build(mut self) -> Vec<u8> {
        for ifd in &mut self.ifds {
            ifd.entries.sort_by_key(|e| e.tag);
        }

        let mut cursor: usize = 8; // TIFF header is 8 bytes
        let mut ifd_offsets = vec![0u32; self.ifds.len()];
        for (idx, ifd) in self.ifds.iter().enumerate() {
            if cursor % 2 == 1 {
                cursor += 1;
            }
            ifd_offsets[idx] = cursor as u32;
            cursor += 2 + ifd.entries.len() * 12 + 4;
        }

        let mut out_of_line_offsets: Vec<Vec<Option<u32>>> = Vec::with_capacity(self.ifds.len());
        for ifd in &self.ifds {
            let mut row = Vec::with_capacity(ifd.entries.len());
            for entry in &ifd.entries {
                match &entry.value {
                    TagValue::OutOfLine { data, .. } => {
                        if cursor % 2 == 1 {
                            cursor += 1;
                        }
                        row.push(Some(cursor as u32));
                        cursor += data.len();
                    }
                    _ => row.push(None),
                }
            }
            out_of_line_offsets.push(row);
        }

        let mut blob_offsets = vec![0u32; self.blobs.len()];
        for (idx, blob) in self.blobs.iter().enumerate() {
            if cursor % 2 == 1 {
                cursor += 1;
            }
            blob_offsets[idx] = cursor as u32;
            cursor += blob.len();
        }

        let mut out = Vec::with_capacity(cursor);
        // Little-endian TIFF header
        out.extend_from_slice(b"II");
        out.extend_from_slice(&42u16.to_le_bytes());
        out.extend_from_slice(&ifd_offsets.first().copied().unwrap_or(0).to_le_bytes());

        // Write IFDs
        for (ifd_idx, ifd) in self.ifds.iter().enumerate() {
            while out.len() < ifd_offsets[ifd_idx] as usize {
                out.push(0);
            }
            out.extend_from_slice(&(ifd.entries.len() as u16).to_le_bytes());
            for (entry_idx, entry) in ifd.entries.iter().enumerate() {
                out.extend_from_slice(&entry.tag.to_le_bytes());
                match &entry.value {
                    TagValue::Inline {
                        field_type,
                        count,
                        bytes,
                    } => {
                        out.extend_from_slice(&field_type.to_le_bytes());
                        out.extend_from_slice(&count.to_le_bytes());
                        out.extend_from_slice(bytes);
                    }
                    TagValue::OutOfLine {
                        field_type, count, ..
                    } => {
                        let offset = out_of_line_offsets[ifd_idx][entry_idx].unwrap();
                        out.extend_from_slice(&field_type.to_le_bytes());
                        out.extend_from_slice(&count.to_le_bytes());
                        out.extend_from_slice(&offset.to_le_bytes());
                    }
                    TagValue::IfdRef { target_ifd } => {
                        out.extend_from_slice(&TIFF_TYPE_LONG.to_le_bytes());
                        out.extend_from_slice(&1u32.to_le_bytes());
                        out.extend_from_slice(&ifd_offsets[*target_ifd].to_le_bytes());
                    }
                    TagValue::BlobRef { target_blob } => {
                        out.extend_from_slice(&TIFF_TYPE_LONG.to_le_bytes());
                        out.extend_from_slice(&1u32.to_le_bytes());
                        out.extend_from_slice(&blob_offsets[*target_blob].to_le_bytes());
                    }
                }
            }
            let next = ifd.next_ifd.map(|n| ifd_offsets[n]).unwrap_or(0);
            out.extend_from_slice(&next.to_le_bytes());
        }

        // Write out-of-line data
        for (ifd_idx, ifd) in self.ifds.iter().enumerate() {
            for (entry_idx, entry) in ifd.entries.iter().enumerate() {
                if let TagValue::OutOfLine { data, .. } = &entry.value {
                    let target = out_of_line_offsets[ifd_idx][entry_idx].unwrap() as usize;
                    while out.len() < target {
                        out.push(0);
                    }
                    out.extend_from_slice(data);
                }
            }
        }

        // Write blobs
        for (idx, blob) in self.blobs.iter().enumerate() {
            let target = blob_offsets[idx] as usize;
            while out.len() < target {
                out.push(0);
            }
            out.extend_from_slice(blob);
        }

        out
    }
}

fn populate_ifd0_and_exif(
    builder: &mut TiffBuilder,
    ifd0: usize,
    exif_ifd: usize,
    opts: &ExifFixtureOptions,
) {
    if let Some(w) = opts.width {
        builder.push_long(ifd0, 0x0100, w);
        builder.push_long(exif_ifd, 0xA002, w);
    }
    if let Some(h) = opts.height {
        builder.push_long(ifd0, 0x0101, h);
        builder.push_long(exif_ifd, 0xA003, h);
    }
    if let Some(make) = &opts.make {
        builder.push_ascii(ifd0, 0x010F, make);
    }
    if let Some(model) = &opts.model {
        builder.push_ascii(ifd0, 0x0110, model);
    }
    builder.push_short(ifd0, 0x0112, opts.orientation.unwrap_or(1));
    builder.push_ifd_ref(ifd0, 0x8769, exif_ifd);

    if let Some((num, den)) = opts.exposure_time {
        builder.push_rational(exif_ifd, 0x829A, num, den);
    }
    if let Some((num, den)) = opts.fnumber {
        builder.push_rational(exif_ifd, 0x829D, num, den);
    }
    if let Some(iso) = opts.iso {
        builder.push_short(exif_ifd, 0x8827, iso);
    }
    if let Some(dt) = &opts.datetime_original {
        builder.push_ascii(exif_ifd, 0x9003, dt);
    }
    if let Some((num, den)) = opts.focal_length {
        builder.push_rational(exif_ifd, 0x920A, num, den);
    }
    if let Some(subsec) = &opts.subsec_time_original {
        builder.push_ascii(exif_ifd, 0x9291, subsec);
    }
}

pub fn build_exif_tiff_bytes(opts: &ExifFixtureOptions) -> Vec<u8> {
    let mut builder = TiffBuilder::new();
    let ifd0 = builder.add_ifd();
    let exif_ifd = builder.add_ifd();
    populate_ifd0_and_exif(&mut builder, ifd0, exif_ifd, opts);
    builder.build()
}

/// Build a valid JPEG buffer (quality 96) with an optional `APP1 Exif` TIFF payload
/// injected immediately after the JPEG `SOI` (`0xFF 0xD8`) marker.
pub fn build_synthetic_jpeg<F>(
    width: u32,
    height: u32,
    mut rgb_fn: F,
    exif_opts: Option<&ExifFixtureOptions>,
) -> Vec<u8>
where
    F: FnMut(u32, u32) -> [u8; 3],
{
    let img = RgbImage::from_fn(width, height, |x, y| Rgb(rgb_fn(x, y)));
    let mut jpeg_buf = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut jpeg_buf, 96);
    encoder
        .encode_image(&img)
        .expect("synthetic JPEG encoding should never fail");

    assert!(
        jpeg_buf.starts_with(&[0xFF, 0xD8]),
        "encoded JPEG must start with SOI"
    );

    if let Some(opts) = exif_opts {
        let mut effective = opts.clone();
        if effective.width.is_none() {
            effective.width = Some(width);
        }
        if effective.height.is_none() {
            effective.height = Some(height);
        }
        let tiff = build_exif_tiff_bytes(&effective);
        let seg_len = (2 + 6 + tiff.len()) as u16;

        let mut out = Vec::with_capacity(jpeg_buf.len() + 4 + 6 + tiff.len());
        out.extend_from_slice(&[0xFF, 0xD8]);
        out.extend_from_slice(&[0xFF, 0xE1]);
        out.extend_from_slice(&seg_len.to_be_bytes());
        out.extend_from_slice(b"Exif\0\0");
        out.extend_from_slice(&tiff);
        out.extend_from_slice(&jpeg_buf[2..]);
        out
    } else {
        jpeg_buf
    }
}

/// Build a synthetic Sony `.ARW` little-endian TIFF container with IFD0 metadata,
/// `ExifIFD`, and IFD1 pointing via `JPEGInterchangeFormat` to `preview_jpeg`.
pub fn build_synthetic_arw(preview_jpeg: &[u8], exif_opts: &ExifFixtureOptions) -> Vec<u8> {
    let mut builder = TiffBuilder::new();
    let ifd0 = builder.add_ifd();
    let exif_ifd = builder.add_ifd();
    let ifd1 = builder.add_ifd();
    let preview_blob = builder.add_blob(preview_jpeg.to_vec());

    let mut effective = exif_opts.clone();
    if effective.make.is_none() {
        effective.make = Some("SONY".to_string());
    }
    if effective.model.is_none() {
        effective.model = Some("ILCE-6700".to_string());
    }

    populate_ifd0_and_exif(&mut builder, ifd0, exif_ifd, &effective);
    builder.set_next_ifd(ifd0, ifd1);

    // IFD1: JPEG preview (Compression=6 old-style JPEG + JPEGInterchangeFormat)
    builder.push_short(ifd1, 0x0103, 6);
    builder.push_blob_ref(ifd1, 0x0201, preview_blob);
    builder.push_long(ifd1, 0x0202, preview_jpeg.len() as u32);

    builder.build()
}

/// Build a synthetic Samsung S25 Ultra `.DNG` little-endian TIFF/EP container with
/// `DNGVersion` (`0xC612`), `ExifIFD`, and `SubIFDs` (`0x014A`) pointing to a preview IFD
/// with `Compression=7` + `StripOffsets` + `StripByteCounts`.
pub fn build_synthetic_dng(preview_jpeg: &[u8], exif_opts: &ExifFixtureOptions) -> Vec<u8> {
    let mut builder = TiffBuilder::new();
    let ifd0 = builder.add_ifd();
    let exif_ifd = builder.add_ifd();
    let preview_subifd = builder.add_ifd();
    let preview_blob = builder.add_blob(preview_jpeg.to_vec());

    let mut effective = exif_opts.clone();
    if effective.make.is_none() {
        effective.make = Some("SAMSUNG".to_string());
    }
    if effective.model.is_none() {
        effective.model = Some("SM-S938B".to_string());
    }

    populate_ifd0_and_exif(&mut builder, ifd0, exif_ifd, &effective);
    builder.push_bytes4(ifd0, 0xC612, [1, 6, 0, 0]);
    builder.push_ifd_ref(ifd0, 0x014A, preview_subifd);

    // SubIFD preview with Compression=7 (JPEG) + StripOffsets/StripByteCounts
    if let Some(w) = effective.width {
        builder.push_long(preview_subifd, 0x0100, w);
    }
    if let Some(h) = effective.height {
        builder.push_long(preview_subifd, 0x0101, h);
    }
    builder.push_short(preview_subifd, 0x0103, 7);
    builder.push_blob_ref(preview_subifd, 0x0111, preview_blob);
    builder.push_long(preview_subifd, 0x0117, preview_jpeg.len() as u32);

    builder.build()
}

/// Build a valid ISO BMFF `ftyp` (`heic`) + `meta` stub container.
/// Triggers `MissingCodec` when WIC HEIC codec is absent or mocked missing.
pub fn build_synthetic_heic_stub() -> Vec<u8> {
    let mut buf = Vec::with_capacity(36);
    // ftyp box: size=24, type="ftyp", major="heic", minor=0, compat=["mif1", "heic"]
    buf.extend_from_slice(&24u32.to_be_bytes());
    buf.extend_from_slice(b"ftyp");
    buf.extend_from_slice(b"heic");
    buf.extend_from_slice(&0u32.to_be_bytes());
    buf.extend_from_slice(b"mif1");
    buf.extend_from_slice(b"heic");

    // minimal meta box: size=12, type="meta", version+flags=0
    buf.extend_from_slice(&12u32.to_be_bytes());
    buf.extend_from_slice(b"meta");
    buf.extend_from_slice(&0u32.to_be_bytes());
    buf
}

/// High-frequency sharp checkerboard + diagonal accent pattern (`RGB8` pixel callback).
pub fn sharp_checkerboard_pixel(block_size: u32) -> impl FnMut(u32, u32) -> [u8; 3] {
    let block = block_size.max(1);
    move |x, y| {
        let cell = ((x / block) + (y / block)) % 2 == 0;
        let grad = ((x * 3 + y * 5) % 40) as u8;
        if cell {
            [215 + (grad / 2), 215 + (grad / 2), 220]
        } else {
            [20 + (grad / 2), 20 + (grad / 2), 28]
        }
    }
}

/// Smooth low-frequency flat/gradient pixel callback for blurred comparison fixtures.
pub fn blurred_flat_pixel() -> impl FnMut(u32, u32) -> [u8; 3] {
    move |x, y| {
        let v = 122u8.saturating_add(((x + y) / 64) as u8);
        [v, v, v.saturating_add(4)]
    }
}

/// Generate a raw `RGB8` buffer using a pixel callback.
pub fn generate_rgb_buffer<F>(width: u32, height: u32, mut rgb_fn: F) -> Vec<u8>
where
    F: FnMut(u32, u32) -> [u8; 3],
{
    let mut out = Vec::with_capacity((width * height * 3) as usize);
    for y in 0..height {
        for x in 0..width {
            out.extend_from_slice(&rgb_fn(x, y));
        }
    }
    out
}

/// Deterministic box blur on an `RGB8` buffer, useful for creating blurred siblings
/// with matching perceptual hash composition.
pub fn box_blur_rgb(width: u32, height: u32, src: &[u8], radius: u32) -> Vec<u8> {
    if radius == 0 || width == 0 || height == 0 {
        return src.to_vec();
    }
    let w = width as i32;
    let h = height as i32;
    let r = radius as i32;
    let mut out = vec![0u8; src.len()];

    for y in 0..h {
        for x in 0..w {
            let mut sum_r: u32 = 0;
            let mut sum_g: u32 = 0;
            let mut sum_b: u32 = 0;
            let mut count: u32 = 0;
            for dy in -r..=r {
                let yy = (y + dy).clamp(0, h - 1);
                for dx in -r..=r {
                    let xx = (x + dx).clamp(0, w - 1);
                    let idx = ((yy * w + xx) * 3) as usize;
                    sum_r += src[idx] as u32;
                    sum_g += src[idx + 1] as u32;
                    sum_b += src[idx + 2] as u32;
                    count += 1;
                }
            }
            let out_idx = ((y * w + x) * 3) as usize;
            out[out_idx] = (sum_r / count) as u8;
            out[out_idx + 1] = (sum_g / count) as u8;
            out[out_idx + 2] = (sum_b / count) as u8;
        }
    }
    out
}

/// Adapter closure to feed a precomputed `RGB8` buffer into `build_synthetic_jpeg`.
pub fn rgb_buffer_pixel(width: u32, src: &[u8]) -> impl FnMut(u32, u32) -> [u8; 3] + '_ {
    move |x, y| {
        let idx = ((y * width + x) * 3) as usize;
        [src[idx], src[idx + 1], src[idx + 2]]
    }
}

/// Known clipping test image (use dimensions divisible by 16 for 8x8 JPEG MCU alignment):
/// - 50% pure white `[255, 255, 255]` (top half)
/// - 25% pure black `[0, 0, 0]` (bottom-left)
/// - 25% mid-gray `[128, 128, 128]` (bottom-right)
pub fn clipping_test_pixel(width: u32, height: u32) -> impl FnMut(u32, u32) -> [u8; 3] {
    let half_h = height / 2;
    let half_w = width / 2;
    move |x, y| {
        if y < half_h {
            [255, 255, 255]
        } else if x < half_w {
            [0, 0, 0]
        } else {
            [128, 128, 128]
        }
    }
}

/// Distinct scene pattern for separating non-burst singletons by perceptual hash.
pub fn distinct_scene_pixel(seed: u8) -> impl FnMut(u32, u32) -> [u8; 3] {
    move |x, y| match seed % 3 {
        0 => {
            // Vertical gradient bright-left -> dark-right + top bright bar
            let r = (255u32.saturating_sub(x * 3)).min(255) as u8;
            let g = if y < 32 { 220 } else { 40 };
            [r, g, 90]
        }
        1 => {
            // Horizontal dark-top -> bright-bottom + right bright column
            let b = ((y * 4) % 256) as u8;
            let r = if x > 48 { 240 } else { 20 };
            [r, 60, b]
        }
        _ => {
            // Diagonal dark-to-bright wedge
            let v = if x > y { 230 } else { 25 };
            [v, 255 - v, 140]
        }
    }
}

#[derive(Debug, Clone)]
pub struct BurstSequenceFixturePaths {
    pub burst_files: Vec<PathBuf>,
    pub singleton_file: PathBuf,
}

/// Write a deterministic 4-frame sequence:
/// - 3 burst `.JPG` frames 400ms apart (`SubSecTimeOriginal`: `"000"`, `"400"`, `"800"`)
///   with matching scene composition (frame 2 is crisp, frames 1 & 3 are blurred)
/// - 1 singleton `.JPG` frame 5 seconds later with a distinct scene pattern.
pub fn write_burst_sequence_fixture(dir: &Path) -> std::io::Result<BurstSequenceFixturePaths> {
    fs::create_dir_all(dir)?;

    let w = 64;
    let h = 64;
    let sharp_buf = generate_rgb_buffer(w, h, sharp_checkerboard_pixel(4));
    let soft_buf = box_blur_rgb(w, h, &sharp_buf, 2);

    let frames = [
        ("BURST_001.JPG", &soft_buf, "2025:06:15 10:30:00", "000"),
        ("BURST_002.JPG", &sharp_buf, "2025:06:15 10:30:00", "400"),
        ("BURST_003.JPG", &soft_buf, "2025:06:15 10:30:00", "800"),
    ];

    let mut burst_files = Vec::with_capacity(frames.len());
    for (name, buf, dt, subsec) in frames {
        let exif = ExifFixtureOptions::sony_a6700(dt, Some(subsec));
        let jpeg = build_synthetic_jpeg(w, h, rgb_buffer_pixel(w, buf), Some(&exif));
        let path = dir.join(name);
        fs::write(&path, jpeg)?;
        burst_files.push(path);
    }

    let singleton_exif = ExifFixtureOptions::sony_a6700("2025:06:15 10:30:05", Some("000"));
    let singleton_jpeg =
        build_synthetic_jpeg(w, h, distinct_scene_pixel(1), Some(&singleton_exif));
    let singleton_file = dir.join("SINGLETON_004.JPG");
    fs::write(&singleton_file, singleton_jpeg)?;

    Ok(BurstSequenceFixturePaths {
        burst_files,
        singleton_file,
    })
}

#[derive(Debug, Clone)]
pub struct RealisticFolderFixture {
    pub root: PathBuf,
    pub sony_paired_stem: String,
    pub s25_paired_dng_jpg_stem: String,
    pub s25_paired_dng_heic_stem: String,
    pub standalone_arw_stem: String,
    pub standalone_dng_stem: String,
    pub standalone_jpg_stem: String,
    pub standalone_heic_stem: String,
    pub burst_stems: Vec<String>,
    pub singleton_stem: String,
}

/// Write a realistic mixed camera folder containing:
/// - Sony a6700 paired `.ARW` + `.JPG`
/// - Samsung S25 Ultra paired `.DNG` + `.JPG` and `.DNG` + `.HEIC`
/// - Standalone `.ARW`, `.DNG`, `.JPG`, and `.HEIC`
/// - 3-frame 400ms burst + 1 singleton 5s later (in a `burst` subdirectory)
pub fn write_realistic_folder_fixture(root: &Path) -> std::io::Result<RealisticFolderFixture> {
    fs::create_dir_all(root)?;
    let w = 64;
    let h = 64;

    // 1. Sony a6700 paired .ARW + .JPG
    let sony_opts = ExifFixtureOptions::sony_a6700("2025:06:15 09:00:00", Some("100"));
    let sony_jpg = build_synthetic_jpeg(w, h, sharp_checkerboard_pixel(4), Some(&sony_opts));
    let sony_arw = build_synthetic_arw(&sony_jpg, &sony_opts);
    fs::write(root.join("DSC0001.JPG"), &sony_jpg)?;
    fs::write(root.join("DSC0001.ARW"), &sony_arw)?;

    // 2. Samsung S25 Ultra paired .DNG + .JPG
    let s25_jpg_opts = ExifFixtureOptions::samsung_s25_ultra("2025:06:15 09:05:00", Some("200"));
    let s25_jpg = build_synthetic_jpeg(w, h, distinct_scene_pixel(0), Some(&s25_jpg_opts));
    let s25_dng = build_synthetic_dng(&s25_jpg, &s25_jpg_opts);
    fs::write(root.join("S25_0001.JPG"), &s25_jpg)?;
    fs::write(root.join("S25_0001.DNG"), &s25_dng)?;

    // 3. Samsung S25 Ultra paired .DNG + .HEIC
    let s25_heic_opts = ExifFixtureOptions::samsung_s25_ultra("2025:06:15 09:10:00", Some("300"));
    let s25_preview = build_synthetic_jpeg(w, h, distinct_scene_pixel(2), Some(&s25_heic_opts));
    let s25_heic_dng = build_synthetic_dng(&s25_preview, &s25_heic_opts);
    let heic_stub = build_synthetic_heic_stub();
    fs::write(root.join("S25_0002.DNG"), &s25_heic_dng)?;
    fs::write(root.join("S25_0002.HEIC"), &heic_stub)?;

    // 4. Standalone .ARW
    let solo_arw_opts = ExifFixtureOptions::sony_a6700("2025:06:15 09:15:00", Some("000"));
    let solo_arw_preview =
        build_synthetic_jpeg(w, h, sharp_checkerboard_pixel(8), Some(&solo_arw_opts));
    let solo_arw = build_synthetic_arw(&solo_arw_preview, &solo_arw_opts);
    fs::write(root.join("SOLO_ARW.ARW"), &solo_arw)?;

    // 5. Standalone .DNG
    let solo_dng_opts = ExifFixtureOptions::samsung_s25_ultra("2025:06:15 09:20:00", Some("000"));
    let solo_dng_preview = build_synthetic_jpeg(w, h, distinct_scene_pixel(1), Some(&solo_dng_opts));
    let solo_dng = build_synthetic_dng(&solo_dng_preview, &solo_dng_opts);
    fs::write(root.join("SOLO_DNG.DNG"), &solo_dng)?;

    // 6. Standalone .JPG
    let solo_jpg_opts = ExifFixtureOptions::sony_a6700("2025:06:15 09:25:00", Some("000"));
    let solo_jpg = build_synthetic_jpeg(w, h, clipping_test_pixel(w, h), Some(&solo_jpg_opts));
    fs::write(root.join("SOLO_JPG.JPG"), &solo_jpg)?;

    // 7. Standalone .HEIC
    fs::write(root.join("SOLO_HEIC.HEIC"), &heic_stub)?;

    // 8. Burst sequence in subdirectory
    let burst_dir = root.join("burst");
    write_burst_sequence_fixture(&burst_dir)?;

    Ok(RealisticFolderFixture {
        root: root.to_path_buf(),
        sony_paired_stem: "DSC0001".to_string(),
        s25_paired_dng_jpg_stem: "S25_0001".to_string(),
        s25_paired_dng_heic_stem: "S25_0002".to_string(),
        standalone_arw_stem: "SOLO_ARW".to_string(),
        standalone_dng_stem: "SOLO_DNG".to_string(),
        standalone_jpg_stem: "SOLO_JPG".to_string(),
        standalone_heic_stem: "SOLO_HEIC".to_string(),
        burst_stems: vec![
            "BURST_001".to_string(),
            "BURST_002".to_string(),
            "BURST_003".to_string(),
        ],
        singleton_stem: "SINGLETON_004".to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn synthetic_jpeg_has_valid_soi_and_app1_exif() {
        let opts = ExifFixtureOptions::sony_a6700("2025:06:15 10:30:00", Some("400"));
        let jpeg = build_synthetic_jpeg(64, 64, sharp_checkerboard_pixel(4), Some(&opts));
        assert!(jpeg.starts_with(&[0xFF, 0xD8, 0xFF, 0xE1]));
        assert_eq!(&jpeg[6..12], b"Exif\0\0");
        assert_eq!(&jpeg[12..16], b"II\x2a\x00");

        let decoded = image::load_from_memory(&jpeg).expect("synthetic JPEG should decode");
        assert_eq!(decoded.width(), 64);
        assert_eq!(decoded.height(), 64);
    }

    #[test]
    fn synthetic_arw_and_dng_have_valid_tiff_headers_and_embedded_jpeg() {
        let opts = ExifFixtureOptions::sony_a6700("2025:06:15 10:30:00", Some("250"));
        let preview = build_synthetic_jpeg(64, 64, sharp_checkerboard_pixel(4), Some(&opts));

        let arw = build_synthetic_arw(&preview, &opts);
        assert_eq!(&arw[0..4], b"II\x2a\x00");
        assert!(arw.windows(preview.len()).any(|w| w == preview.as_slice()));

        let dng_opts = ExifFixtureOptions::samsung_s25_ultra("2025:06:15 10:30:00", Some("500"));
        let dng = build_synthetic_dng(&preview, &dng_opts);
        assert_eq!(&dng[0..4], b"II\x2a\x00");
        assert!(dng.windows(preview.len()).any(|w| w == preview.as_slice()));
    }

    #[test]
    fn synthetic_heic_stub_has_iso_bmff_ftyp_heic_and_meta() {
        let heic = build_synthetic_heic_stub();
        assert_eq!(&heic[4..12], b"ftypheic");
        assert_eq!(&heic[28..32], b"meta");
    }

    #[test]
    fn clipping_and_blur_patterns_and_realistic_folder_fixture() {
        let w = 64;
        let h = 64;
        let clip_buf = generate_rgb_buffer(w, h, clipping_test_pixel(w, h));
        let mut white = 0usize;
        let mut black = 0usize;
        for px in clip_buf.chunks_exact(3) {
            if px == [255, 255, 255] {
                white += 1;
            } else if px == [0, 0, 0] {
                black += 1;
            }
        }
        assert_eq!(white, 2048);
        assert_eq!(black, 1024);

        let sharp = generate_rgb_buffer(w, h, sharp_checkerboard_pixel(4));
        let blurred = box_blur_rgb(w, h, &sharp, 2);
        assert_ne!(sharp, blurred);

        let tmp = tempdir().unwrap();
        let fixture = write_realistic_folder_fixture(tmp.path()).unwrap();
        assert!(fixture.root.join("DSC0001.ARW").exists());
        assert!(fixture.root.join("DSC0001.JPG").exists());
        assert!(fixture.root.join("S25_0001.DNG").exists());
        assert!(fixture.root.join("S25_0001.JPG").exists());
        assert!(fixture.root.join("S25_0002.DNG").exists());
        assert!(fixture.root.join("S25_0002.HEIC").exists());
        assert!(fixture.root.join("SOLO_ARW.ARW").exists());
        assert!(fixture.root.join("SOLO_DNG.DNG").exists());
        assert!(fixture.root.join("SOLO_JPG.JPG").exists());
        assert!(fixture.root.join("SOLO_HEIC.HEIC").exists());
        assert!(fixture.root.join("burst").join("BURST_002.JPG").exists());
        assert!(fixture.root.join("burst").join("SINGLETON_004.JPG").exists());
    }
}
