use std::collections::{HashSet, VecDeque};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use chrono::{DateTime, NaiveDateTime, SecondsFormat, Utc};

use crate::error::TriageError;

const MAX_IFDS: usize = 64;
const MAX_ENTRIES_PER_IFD: usize = 4096;
const HEADER_PREFETCH_BYTES: usize = 64 * 1024;
const MAX_EXIF_SEGMENT_BYTES: usize = 512 * 1024;
const MAX_EMBEDDED_JPEG_BYTES: usize = 64 * 1024 * 1024;

const TAG_IMAGE_WIDTH: u16 = 0x0100;
const TAG_IMAGE_LENGTH: u16 = 0x0101;
const TAG_COMPRESSION: u16 = 0x0103;
const TAG_MAKE: u16 = 0x010F;
const TAG_MODEL: u16 = 0x0110;
const TAG_STRIP_OFFSETS: u16 = 0x0111;
const TAG_ORIENTATION: u16 = 0x0112;
const TAG_STRIP_BYTE_COUNTS: u16 = 0x0117;
const TAG_SUB_IFDS: u16 = 0x014A;
const TAG_JPEG_INTERCHANGE_FORMAT: u16 = 0x0201;
const TAG_JPEG_INTERCHANGE_FORMAT_LENGTH: u16 = 0x0202;
const TAG_EXPOSURE_TIME: u16 = 0x829A;
const TAG_FNUMBER: u16 = 0x829D;
const TAG_EXIF_IFD: u16 = 0x8769;
const TAG_ISO_SPEED_RATINGS: u16 = 0x8827;
const TAG_DATE_TIME_ORIGINAL: u16 = 0x9003;
const TAG_CREATE_DATE: u16 = 0x9004;
const TAG_FOCAL_LENGTH: u16 = 0x920A;
const TAG_SUBSEC_TIME: u16 = 0x9290;
const TAG_SUBSEC_TIME_ORIGINAL: u16 = 0x9291;
const TAG_SUBSEC_TIME_DIGITIZED: u16 = 0x9292;
const TAG_PIXEL_X_DIMENSION: u16 = 0xA002;
const TAG_PIXEL_Y_DIMENSION: u16 = 0xA003;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Endian {
    Little,
    Big,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmbeddedJpegRange {
    pub offset: usize,
    pub length: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedExif {
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub capture_time_ms: Option<i64>,
    pub capture_time_iso: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub orientation: u16,
    pub iso: Option<u32>,
    pub shutter_speed: Option<String>,
    pub aperture: Option<f64>,
    pub focal_length_mm: Option<f64>,
    pub embedded_jpeg: Option<EmbeddedJpegRange>,
}

impl Default for ParsedExif {
    fn default() -> Self {
        Self {
            camera_make: None,
            camera_model: None,
            capture_time_ms: None,
            capture_time_iso: None,
            width: None,
            height: None,
            orientation: 1,
            iso: None,
            shutter_speed: None,
            aperture: None,
            focal_length_mm: None,
            embedded_jpeg: None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum IfdKind {
    Primary,
    Secondary,
}

struct FileWindowReader {
    file: File,
    file_len: u64,
    prefetch: Vec<u8>,
}

impl FileWindowReader {
    fn open(path: &Path) -> Result<Self, TriageError> {
        let mut file = File::open(path)?;
        let file_len = file.metadata()?.len();
        let prefetch_len = (file_len as usize).min(HEADER_PREFETCH_BYTES);
        let mut prefetch = vec![0u8; prefetch_len];
        if prefetch_len > 0 {
            file.read_exact(&mut prefetch)?;
        }
        Ok(Self {
            file,
            file_len,
            prefetch,
        })
    }

    fn read_bytes(&mut self, offset: u64, len: usize) -> Option<Vec<u8>> {
        if len == 0 {
            return Some(Vec::new());
        }
        if len > MAX_EXIF_SEGMENT_BYTES {
            return None;
        }
        let end = offset.checked_add(len as u64)?;
        if end > self.file_len {
            return None;
        }
        if end <= self.prefetch.len() as u64 {
            let start = offset as usize;
            return Some(self.prefetch[start..start + len].to_vec());
        }
        self.file.seek(SeekFrom::Start(offset)).ok()?;
        let mut buf = vec![0u8; len];
        self.file.read_exact(&mut buf).ok()?;
        Some(buf)
    }

    fn read_u16_at(&mut self, offset: u64, endian: Endian) -> Option<u16> {
        let b = self.read_bytes(offset, 2)?;
        Some(match endian {
            Endian::Little => u16::from_le_bytes([b[0], b[1]]),
            Endian::Big => u16::from_be_bytes([b[0], b[1]]),
        })
    }

    fn is_valid_jpeg_range(&mut self, offset: usize, length: usize) -> bool {
        if length < 2 || length > MAX_EMBEDDED_JPEG_BYTES {
            return false;
        }
        let Some(end) = (offset as u64).checked_add(length as u64) else {
            return false;
        };
        if end > self.file_len {
            return false;
        }
        match self.read_bytes(offset as u64, 2) {
            Some(magic) => magic[0] == 0xFF && magic[1] == 0xD8,
            None => false,
        }
    }
}

/// Seek-based EXIF parser: reads only the file header (~64 KB) and targeted IFD/APP1
/// slices instead of loading 50+ MB RAW or 10+ MB JPEG files into memory.
pub fn parse_exif_from_file(path: &Path) -> Result<ParsedExif, TriageError> {
    let mut reader = FileWindowReader::open(path)?;
    if reader.prefetch.len() < 2 {
        return Ok(ParsedExif::default());
    }
    if reader.prefetch.starts_with(&[0xFF, 0xD8]) {
        parse_jpeg_exif_from_reader(&mut reader)
    } else if is_tiff_header(&reader.prefetch) {
        parse_tiff_exif_from_reader(&mut reader)
    } else {
        Ok(ParsedExif::default())
    }
}

pub fn extract_embedded_jpeg(data: &[u8]) -> Result<Option<&[u8]>, TriageError> {
    let parsed = parse_tiff_exif(data)?;
    Ok(parsed
        .embedded_jpeg
        .and_then(|range| data.get(range.offset..range.offset + range.length)))
}

/// Read only the embedded JPEG byte range from a RAW file using `seek` (avoids reading
/// tens of megabytes of RAW sensor data).
pub fn read_embedded_jpeg_range(
    path: &Path,
    range: EmbeddedJpegRange,
) -> Result<Vec<u8>, TriageError> {
    if range.length < 2 || range.length > MAX_EMBEDDED_JPEG_BYTES {
        return Err(TriageError::Parse(format!(
            "embedded JPEG length {} out of bounds",
            range.length
        )));
    }
    let mut file = File::open(path)?;
    let file_len = file.metadata()?.len();
    let end = (range.offset as u64)
        .checked_add(range.length as u64)
        .ok_or_else(|| TriageError::Parse("embedded JPEG offset overflow".into()))?;
    if end > file_len {
        return Err(TriageError::Parse(
            "embedded JPEG range exceeds file length".into(),
        ));
    }
    file.seek(SeekFrom::Start(range.offset as u64))?;
    let mut buf = vec![0u8; range.length];
    file.read_exact(&mut buf)?;
    if !buf.starts_with(&[0xFF, 0xD8]) {
        return Err(TriageError::Parse(
            "embedded JPEG range did not start with SOI marker".into(),
        ));
    }
    Ok(buf)
}

pub fn extract_embedded_jpeg_from_file(path: &Path) -> Result<Option<Vec<u8>>, TriageError> {
    let mut reader = FileWindowReader::open(path)?;
    if !is_tiff_header(&reader.prefetch) {
        return Err(TriageError::Parse("invalid TIFF byte order mark".into()));
    }
    let parsed = parse_tiff_exif_from_reader(&mut reader)?;
    let Some(range) = parsed.embedded_jpeg else {
        return Ok(None);
    };
    let end = (range.offset as u64)
        .checked_add(range.length as u64)
        .ok_or_else(|| TriageError::Parse("embedded JPEG offset overflow".into()))?;
    if end <= reader.prefetch.len() as u64 {
        return Ok(Some(
            reader.prefetch[range.offset..range.offset + range.length].to_vec(),
        ));
    }
    reader.file.seek(SeekFrom::Start(range.offset as u64))?;
    let mut buf = vec![0u8; range.length];
    reader.file.read_exact(&mut buf)?;
    Ok(Some(buf))
}

fn parse_jpeg_exif_from_reader(reader: &mut FileWindowReader) -> Result<ParsedExif, TriageError> {
    let mut pos = 2u64;
    let file_len = reader.file_len;

    // Limit segment walks so corrupt files cannot cause excessive seeks.
    for _ in 0..256 {
        if pos >= file_len {
            break;
        }
        // Fast path: scan inside prefetched header buffer without extra reads.
        if pos < reader.prefetch.len() as u64 {
            let mut p = pos as usize;
            let buf = &reader.prefetch;
            while p < buf.len() && buf[p] != 0xFF {
                p += 1;
            }
            while p < buf.len() && buf[p] == 0xFF {
                p += 1;
            }
            if p >= buf.len() {
                pos = p as u64;
                continue;
            }
            let marker = buf[p];
            pos = (p + 1) as u64;
            if marker == 0x00
                || marker == 0x01
                || (0xD0..=0xD7).contains(&marker)
                || marker == 0xD8
            {
                continue;
            }
            if marker == 0xD9 || marker == 0xDA {
                break;
            }
            let Some(len_bytes) = reader.read_bytes(pos, 2) else {
                break;
            };
            let seg_len = u16::from_be_bytes([len_bytes[0], len_bytes[1]]) as u64;
            if seg_len < 2 || pos.checked_add(seg_len).map_or(true, |e| e > file_len) {
                break;
            }
            if marker == 0xE1 {
                let payload_len = (seg_len - 2) as usize;
                if let Some(payload) = reader.read_bytes(pos + 2, payload_len) {
                    if let Some(tiff_payload) = payload.strip_prefix(b"Exif\0\0") {
                        return parse_tiff_exif(tiff_payload);
                    }
                }
            }
            pos += seg_len;
        } else {
            // Beyond initial 64 KB: read small marker window and skip over segments cleanly.
            let Some(hdr) = reader.read_bytes(pos, 4) else {
                break;
            };
            if hdr[0] != 0xFF {
                break;
            }
            let marker = hdr[1];
            if marker == 0xD9 || marker == 0xDA {
                break;
            }
            if marker == 0x00
                || marker == 0x01
                || (0xD0..=0xD7).contains(&marker)
                || marker == 0xD8
            {
                pos += 2;
                continue;
            }
            let seg_len = u16::from_be_bytes([hdr[2], hdr[3]]) as u64;
            if seg_len < 2 || pos + 2 + seg_len - 2 > file_len {
                break;
            }
            if marker == 0xE1 {
                let payload_len = (seg_len - 2) as usize;
                if let Some(payload) = reader.read_bytes(pos + 4, payload_len) {
                    if let Some(tiff_payload) = payload.strip_prefix(b"Exif\0\0") {
                        return parse_tiff_exif(tiff_payload);
                    }
                }
            }
            pos += 2 + seg_len;
        }
    }

    Ok(ParsedExif::default())
}

fn parse_tiff_exif_from_reader(reader: &mut FileWindowReader) -> Result<ParsedExif, TriageError> {
    if reader.file_len < 8 || reader.prefetch.len() < 8 {
        return Err(TriageError::Parse("TIFF buffer shorter than 8 bytes".into()));
    }

    let endian = match &reader.prefetch[0..2] {
        b"II" => Endian::Little,
        b"MM" => Endian::Big,
        _ => return Err(TriageError::Parse("invalid TIFF byte order mark".into())),
    };

    let magic = read_u16(&reader.prefetch, 2, endian)
        .ok_or_else(|| TriageError::Parse("truncated TIFF magic".into()))?;
    if magic != 42 {
        return Err(TriageError::Parse(format!("invalid TIFF magic: {magic}")));
    }

    let ifd0_offset = read_u32(&reader.prefetch, 4, endian)
        .ok_or_else(|| TriageError::Parse("truncated IFD0 offset".into()))? as u64;

    let mut out = ParsedExif::default();
    let mut visited: HashSet<u64> = HashSet::new();
    let mut queue: VecDeque<(u64, IfdKind)> = VecDeque::new();
    if ifd0_offset != 0 {
        queue.push_back((ifd0_offset, IfdKind::Primary));
    }

    let mut datetime_original: Option<String> = None;
    let mut create_date: Option<String> = None;
    let mut subsec_original: Option<String> = None;
    let mut subsec_digitized: Option<String> = None;
    let mut subsec_time: Option<String> = None;

    let mut pixel_x_dim: Option<u32> = None;
    let mut pixel_y_dim: Option<u32> = None;
    let mut primary_width: Option<u32> = None;
    let mut primary_height: Option<u32> = None;
    let mut fallback_width: Option<u32> = None;
    let mut fallback_height: Option<u32> = None;

    let mut jpeg_candidates: Vec<EmbeddedJpegRange> = Vec::new();

    while let Some((ifd_offset, kind)) = queue.pop_front() {
        if ifd_offset == 0 || !visited.insert(ifd_offset) {
            continue;
        }
        if visited.len() > MAX_IFDS {
            break;
        }

        let Some(entry_count_u16) = reader.read_u16_at(ifd_offset, endian) else {
            continue;
        };
        let entry_count = entry_count_u16 as usize;
        if entry_count > MAX_ENTRIES_PER_IFD {
            return Err(TriageError::Parse(format!(
                "IFD entry count {entry_count} exceeds limit {MAX_ENTRIES_PER_IFD}"
            )));
        }

        let Some(entries_bytes) = entry_count.checked_mul(12) else {
            continue;
        };
        let Some(ifd_body_len) = entries_bytes.checked_add(4) else {
            continue;
        };
        let Some(entries_start) = ifd_offset.checked_add(2) else {
            continue;
        };
        let Some(ifd_body) = reader.read_bytes(entries_start, ifd_body_len) else {
            continue;
        };

        let mut local_compression: Option<u16> = None;
        let mut local_jpeg_offset: Option<usize> = None;
        let mut local_jpeg_length: Option<usize> = None;
        let mut local_strip_offset: Option<usize> = None;
        let mut local_strip_byte_count: Option<usize> = None;

        for idx in 0..entry_count {
            let entry_off = idx * 12;
            let tag = read_u16(&ifd_body, entry_off, endian).unwrap();
            let field_type = read_u16(&ifd_body, entry_off + 2, endian).unwrap();
            let count = read_u32(&ifd_body, entry_off + 4, endian).unwrap();
            let inline_val: [u8; 4] = ifd_body[entry_off + 8..entry_off + 12].try_into().unwrap();

            match tag {
                TAG_MAKE => {
                    if out.camera_make.is_none() {
                        out.camera_make =
                            read_ascii_reader(reader, field_type, count, inline_val, endian);
                    }
                }
                TAG_MODEL => {
                    if out.camera_model.is_none() {
                        out.camera_model =
                            read_ascii_reader(reader, field_type, count, inline_val, endian);
                    }
                }
                TAG_ORIENTATION => {
                    if matches!(kind, IfdKind::Primary) || out.orientation == 1 {
                        if let Some(val) =
                            read_uint_first_reader(reader, field_type, count, inline_val, endian)
                        {
                            if (1..=8).contains(&val) {
                                out.orientation = val as u16;
                            }
                        }
                    }
                }
                TAG_IMAGE_WIDTH => {
                    if let Some(val) =
                        read_uint_first_reader(reader, field_type, count, inline_val, endian)
                    {
                        match kind {
                            IfdKind::Primary => {
                                if primary_width.is_none() {
                                    primary_width = Some(val);
                                }
                            }
                            IfdKind::Secondary => {
                                fallback_width =
                                    Some(fallback_width.map_or(val, |cur| cur.max(val)));
                            }
                        }
                    }
                }
                TAG_IMAGE_LENGTH => {
                    if let Some(val) =
                        read_uint_first_reader(reader, field_type, count, inline_val, endian)
                    {
                        match kind {
                            IfdKind::Primary => {
                                if primary_height.is_none() {
                                    primary_height = Some(val);
                                }
                            }
                            IfdKind::Secondary => {
                                fallback_height =
                                    Some(fallback_height.map_or(val, |cur| cur.max(val)));
                            }
                        }
                    }
                }
                TAG_PIXEL_X_DIMENSION => {
                    if pixel_x_dim.is_none() {
                        pixel_x_dim =
                            read_uint_first_reader(reader, field_type, count, inline_val, endian);
                    }
                }
                TAG_PIXEL_Y_DIMENSION => {
                    if pixel_y_dim.is_none() {
                        pixel_y_dim =
                            read_uint_first_reader(reader, field_type, count, inline_val, endian);
                    }
                }
                TAG_DATE_TIME_ORIGINAL => {
                    if datetime_original.is_none() {
                        datetime_original =
                            read_ascii_reader(reader, field_type, count, inline_val, endian);
                    }
                }
                TAG_CREATE_DATE => {
                    if create_date.is_none() {
                        create_date =
                            read_ascii_reader(reader, field_type, count, inline_val, endian);
                    }
                }
                TAG_SUBSEC_TIME_ORIGINAL => {
                    if subsec_original.is_none() {
                        subsec_original =
                            read_ascii_reader(reader, field_type, count, inline_val, endian);
                    }
                }
                TAG_SUBSEC_TIME_DIGITIZED => {
                    if subsec_digitized.is_none() {
                        subsec_digitized =
                            read_ascii_reader(reader, field_type, count, inline_val, endian);
                    }
                }
                TAG_SUBSEC_TIME => {
                    if subsec_time.is_none() {
                        subsec_time =
                            read_ascii_reader(reader, field_type, count, inline_val, endian);
                    }
                }
                TAG_EXPOSURE_TIME => {
                    if out.shutter_speed.is_none() {
                        if let Some((num, den)) = read_rational_first_reader(
                            reader, field_type, count, inline_val, endian,
                        ) {
                            out.shutter_speed = format_exposure_time(num, den);
                        }
                    }
                }
                TAG_FNUMBER => {
                    if out.aperture.is_none() {
                        if let Some((num, den)) = read_rational_first_reader(
                            reader, field_type, count, inline_val, endian,
                        ) {
                            if den != 0 {
                                out.aperture = Some(num as f64 / den as f64);
                            }
                        }
                    }
                }
                TAG_ISO_SPEED_RATINGS => {
                    if out.iso.is_none() {
                        out.iso =
                            read_uint_first_reader(reader, field_type, count, inline_val, endian);
                    }
                }
                TAG_FOCAL_LENGTH => {
                    if out.focal_length_mm.is_none() {
                        if let Some((num, den)) = read_rational_first_reader(
                            reader, field_type, count, inline_val, endian,
                        ) {
                            if den != 0 {
                                out.focal_length_mm = Some(num as f64 / den as f64);
                            }
                        }
                    }
                }
                TAG_EXIF_IFD => {
                    if let Some(sub_off) =
                        read_uint_first_reader(reader, field_type, count, inline_val, endian)
                    {
                        if sub_off != 0 {
                            queue.push_back((sub_off as u64, IfdKind::Secondary));
                        }
                    }
                }
                TAG_SUB_IFDS => {
                    for sub_off in
                        read_uint_all_reader(reader, field_type, count, inline_val, endian)
                    {
                        if sub_off != 0 {
                            queue.push_back((sub_off as u64, IfdKind::Secondary));
                        }
                    }
                }
                TAG_COMPRESSION => {
                    if let Some(val) =
                        read_uint_first_reader(reader, field_type, count, inline_val, endian)
                    {
                        local_compression = u16::try_from(val).ok();
                    }
                }
                TAG_JPEG_INTERCHANGE_FORMAT => {
                    if count == 1 {
                        if let Some(val) =
                            read_uint_first_reader(reader, field_type, count, inline_val, endian)
                        {
                            local_jpeg_offset = usize::try_from(val).ok();
                        }
                    }
                }
                TAG_JPEG_INTERCHANGE_FORMAT_LENGTH => {
                    if count == 1 {
                        if let Some(val) =
                            read_uint_first_reader(reader, field_type, count, inline_val, endian)
                        {
                            local_jpeg_length = usize::try_from(val).ok();
                        }
                    }
                }
                TAG_STRIP_OFFSETS => {
                    if count == 1 {
                        if let Some(val) =
                            read_uint_first_reader(reader, field_type, count, inline_val, endian)
                        {
                            local_strip_offset = usize::try_from(val).ok();
                        }
                    }
                }
                TAG_STRIP_BYTE_COUNTS => {
                    if count == 1 {
                        if let Some(val) =
                            read_uint_first_reader(reader, field_type, count, inline_val, endian)
                        {
                            local_strip_byte_count = usize::try_from(val).ok();
                        }
                    }
                }
                _ => {}
            }
        }

        if let (Some(offset), Some(length)) = (local_jpeg_offset, local_jpeg_length) {
            jpeg_candidates.push(EmbeddedJpegRange { offset, length });
        }
        if matches!(local_compression, Some(6) | Some(7)) {
            if let (Some(offset), Some(length)) = (local_strip_offset, local_strip_byte_count) {
                jpeg_candidates.push(EmbeddedJpegRange { offset, length });
            }
        }

        if let Some(next_ifd) = read_u32(&ifd_body, entries_bytes, endian) {
            if next_ifd != 0 {
                queue.push_back((next_ifd as u64, IfdKind::Secondary));
            }
        }
    }

    out.width = primary_width.or(pixel_x_dim).or(fallback_width);
    out.height = primary_height.or(pixel_y_dim).or(fallback_height);

    let dt_str = datetime_original.as_deref().or(create_date.as_deref());
    let subsec_str = subsec_original
        .as_deref()
        .or(subsec_digitized.as_deref())
        .or(subsec_time.as_deref());
    if let Some(dt) = dt_str {
        if let Some((ms, iso)) = parse_exif_datetime_utc(dt, subsec_str) {
            out.capture_time_ms = Some(ms);
            out.capture_time_iso = Some(iso);
        }
    }

    out.embedded_jpeg = jpeg_candidates
        .into_iter()
        .filter(|cand| reader.is_valid_jpeg_range(cand.offset, cand.length))
        .max_by_key(|cand| cand.length);

    Ok(out)
}

fn resolve_value_reader(
    reader: &mut FileWindowReader,
    field_type: u16,
    count: u32,
    inline_val: [u8; 4],
    endian: Endian,
) -> Option<Vec<u8>> {
    let elem_size = tiff_type_size(field_type)?;
    let total_bytes = (count as usize).checked_mul(elem_size)?;
    if total_bytes == 0 {
        return Some(Vec::new());
    }
    if total_bytes <= 4 {
        Some(inline_val[..total_bytes].to_vec())
    } else {
        let offset = match endian {
            Endian::Little => u32::from_le_bytes(inline_val),
            Endian::Big => u32::from_be_bytes(inline_val),
        } as u64;
        reader.read_bytes(offset, total_bytes)
    }
}

fn read_ascii_reader(
    reader: &mut FileWindowReader,
    field_type: u16,
    count: u32,
    inline_val: [u8; 4],
    endian: Endian,
) -> Option<String> {
    if field_type != 2 && field_type != 7 {
        return None;
    }
    let slice = resolve_value_reader(reader, field_type, count, inline_val, endian)?;
    let nul_pos = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    let s = String::from_utf8_lossy(&slice[..nul_pos]).trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

fn read_uint_first_reader(
    reader: &mut FileWindowReader,
    field_type: u16,
    count: u32,
    inline_val: [u8; 4],
    endian: Endian,
) -> Option<u32> {
    if count == 0 {
        return None;
    }
    let slice = resolve_value_reader(reader, field_type, count, inline_val, endian)?;
    match field_type {
        1 => slice.first().copied().map(u32::from),
        3 => read_u16(&slice, 0, endian).map(u32::from),
        4 | 13 => read_u32(&slice, 0, endian),
        _ => None,
    }
}

fn read_uint_all_reader(
    reader: &mut FileWindowReader,
    field_type: u16,
    count: u32,
    inline_val: [u8; 4],
    endian: Endian,
) -> Vec<u32> {
    if count == 0 {
        return Vec::new();
    }
    let capped_count = count.min(MAX_ENTRIES_PER_IFD as u32);
    let Some(slice) = resolve_value_reader(reader, field_type, capped_count, inline_val, endian)
    else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(capped_count as usize);
    match field_type {
        3 => {
            for i in 0..capped_count as usize {
                if let Some(v) = read_u16(&slice, i * 2, endian) {
                    out.push(v as u32);
                }
            }
        }
        4 | 13 => {
            for i in 0..capped_count as usize {
                if let Some(v) = read_u32(&slice, i * 4, endian) {
                    out.push(v);
                }
            }
        }
        _ => {}
    }
    out
}

fn read_rational_first_reader(
    reader: &mut FileWindowReader,
    field_type: u16,
    count: u32,
    inline_val: [u8; 4],
    endian: Endian,
) -> Option<(u32, u32)> {
    if count == 0 || field_type != 5 {
        return None;
    }
    let slice = resolve_value_reader(reader, field_type, count, inline_val, endian)?;
    let num = read_u32(&slice, 0, endian)?;
    let den = read_u32(&slice, 4, endian)?;
    Some((num, den))
}

pub fn is_tiff_header(data: &[u8]) -> bool {
    if data.len() < 8 {
        return false;
    }
    match &data[0..2] {
        b"II" => u16::from_le_bytes([data[2], data[3]]) == 42,
        b"MM" => u16::from_be_bytes([data[2], data[3]]) == 42,
        _ => false,
    }
}

/// Parse EXIF from a JPEG buffer by locating the `APP1` (`0xFF 0xE1` + `b"Exif\0\0"`) segment.
pub fn parse_jpeg_exif(data: &[u8]) -> Result<ParsedExif, TriageError> {
    if data.len() < 2 || data[0] != 0xFF || data[1] != 0xD8 {
        return Err(TriageError::Parse("not a valid JPEG SOI header".into()));
    }

    let mut pos = 2usize;
    while pos < data.len() {
        // Skip padding 0xFF bytes until marker byte.
        while pos < data.len() && data[pos] != 0xFF {
            pos += 1;
        }
        while pos < data.len() && data[pos] == 0xFF {
            pos += 1;
        }
        if pos >= data.len() {
            break;
        }
        let marker = data[pos];
        pos += 1;

        // Standalone markers (RSTn, TEM, SOI, EOI, SOS)
        if marker == 0x00 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) || marker == 0xD8 {
            continue;
        }
        if marker == 0xD9 || marker == 0xDA {
            // EOI or SOS (start of compressed scan data)
            break;
        }

        if pos + 2 > data.len() {
            break;
        }
        let seg_len = u16::from_be_bytes([data[pos], data[pos + 1]]) as usize;
        if seg_len < 2 || pos + seg_len > data.len() {
            break;
        }

        let payload_start = pos + 2;
        let payload_end = pos + seg_len;
        if marker == 0xE1 {
            let payload = &data[payload_start..payload_end];
            if let Some(tiff_payload) = payload.strip_prefix(b"Exif\0\0") {
                return parse_tiff_exif(tiff_payload);
            }
        }
        pos = payload_end;
    }

    Ok(ParsedExif::default())
}

/// Parse EXIF metadata and embedded JPEG range from a raw TIFF buffer (`.ARW`, `.DNG`, or APP1 TIFF payload).
pub fn parse_tiff_exif(data: &[u8]) -> Result<ParsedExif, TriageError> {
    if data.len() < 8 {
        return Err(TriageError::Parse("TIFF buffer shorter than 8 bytes".into()));
    }

    let endian = match &data[0..2] {
        b"II" => Endian::Little,
        b"MM" => Endian::Big,
        _ => return Err(TriageError::Parse("invalid TIFF byte order mark".into())),
    };

    let magic = read_u16(data, 2, endian)
        .ok_or_else(|| TriageError::Parse("truncated TIFF magic".into()))?;
    if magic != 42 {
        return Err(TriageError::Parse(format!("invalid TIFF magic: {magic}")));
    }

    let ifd0_offset = read_u32(data, 4, endian)
        .ok_or_else(|| TriageError::Parse("truncated IFD0 offset".into()))? as u64;

    let mut out = ParsedExif::default();
    let mut visited: HashSet<u64> = HashSet::new();
    let mut queue: VecDeque<(u64, IfdKind)> = VecDeque::new();
    if ifd0_offset != 0 {
        queue.push_back((ifd0_offset, IfdKind::Primary));
    }

    let mut datetime_original: Option<String> = None;
    let mut create_date: Option<String> = None;
    let mut subsec_original: Option<String> = None;
    let mut subsec_digitized: Option<String> = None;
    let mut subsec_time: Option<String> = None;

    let mut pixel_x_dim: Option<u32> = None;
    let mut pixel_y_dim: Option<u32> = None;
    let mut primary_width: Option<u32> = None;
    let mut primary_height: Option<u32> = None;
    let mut fallback_width: Option<u32> = None;
    let mut fallback_height: Option<u32> = None;

    let mut jpeg_candidates: Vec<EmbeddedJpegRange> = Vec::new();

    while let Some((ifd_offset, kind)) = queue.pop_front() {
        if ifd_offset == 0 || !visited.insert(ifd_offset) {
            continue;
        }
        if visited.len() > MAX_IFDS {
            break;
        }

        let Some(ifd_start) = usize::try_from(ifd_offset).ok() else {
            continue;
        };
        let Some(entry_count) = read_u16(data, ifd_start, endian) else {
            continue;
        };
        let entry_count = entry_count as usize;
        if entry_count > MAX_ENTRIES_PER_IFD {
            return Err(TriageError::Parse(format!(
                "IFD entry count {entry_count} exceeds limit {MAX_ENTRIES_PER_IFD}"
            )));
        }

        let entries_start = ifd_start + 2;
        let Some(entries_bytes) = entry_count.checked_mul(12) else {
            continue;
        };
        let Some(next_ifd_pos) = entries_start.checked_add(entries_bytes) else {
            continue;
        };
        if next_ifd_pos + 4 > data.len() {
            continue;
        }

        // Per-IFD embedded JPEG discovery fields
        let mut local_compression: Option<u16> = None;
        let mut local_jpeg_offset: Option<usize> = None;
        let mut local_jpeg_length: Option<usize> = None;
        let mut local_strip_offset: Option<usize> = None;
        let mut local_strip_byte_count: Option<usize> = None;

        for idx in 0..entry_count {
            let entry_off = entries_start + idx * 12;
            let tag = read_u16(data, entry_off, endian).unwrap();
            let field_type = read_u16(data, entry_off + 2, endian).unwrap();
            let count = read_u32(data, entry_off + 4, endian).unwrap();
            let value_field_off = entry_off + 8;

            match tag {
                TAG_MAKE => {
                    if out.camera_make.is_none() {
                        out.camera_make =
                            read_ascii(data, field_type, count, value_field_off, endian);
                    }
                }
                TAG_MODEL => {
                    if out.camera_model.is_none() {
                        out.camera_model =
                            read_ascii(data, field_type, count, value_field_off, endian);
                    }
                }
                TAG_ORIENTATION => {
                    if matches!(kind, IfdKind::Primary) || out.orientation == 1 {
                        if let Some(val) =
                            read_uint_first(data, field_type, count, value_field_off, endian)
                        {
                            if (1..=8).contains(&val) {
                                out.orientation = val as u16;
                            }
                        }
                    }
                }
                TAG_IMAGE_WIDTH => {
                    if let Some(val) =
                        read_uint_first(data, field_type, count, value_field_off, endian)
                    {
                        match kind {
                            IfdKind::Primary => {
                                if primary_width.is_none() {
                                    primary_width = Some(val);
                                }
                            }
                            IfdKind::Secondary => {
                                fallback_width =
                                    Some(fallback_width.map_or(val, |cur| cur.max(val)));
                            }
                        }
                    }
                }
                TAG_IMAGE_LENGTH => {
                    if let Some(val) =
                        read_uint_first(data, field_type, count, value_field_off, endian)
                    {
                        match kind {
                            IfdKind::Primary => {
                                if primary_height.is_none() {
                                    primary_height = Some(val);
                                }
                            }
                            IfdKind::Secondary => {
                                fallback_height =
                                    Some(fallback_height.map_or(val, |cur| cur.max(val)));
                            }
                        }
                    }
                }
                TAG_PIXEL_X_DIMENSION => {
                    if pixel_x_dim.is_none() {
                        pixel_x_dim =
                            read_uint_first(data, field_type, count, value_field_off, endian);
                    }
                }
                TAG_PIXEL_Y_DIMENSION => {
                    if pixel_y_dim.is_none() {
                        pixel_y_dim =
                            read_uint_first(data, field_type, count, value_field_off, endian);
                    }
                }
                TAG_DATE_TIME_ORIGINAL => {
                    if datetime_original.is_none() {
                        datetime_original =
                            read_ascii(data, field_type, count, value_field_off, endian);
                    }
                }
                TAG_CREATE_DATE => {
                    if create_date.is_none() {
                        create_date = read_ascii(data, field_type, count, value_field_off, endian);
                    }
                }
                TAG_SUBSEC_TIME_ORIGINAL => {
                    if subsec_original.is_none() {
                        subsec_original =
                            read_ascii(data, field_type, count, value_field_off, endian);
                    }
                }
                TAG_SUBSEC_TIME_DIGITIZED => {
                    if subsec_digitized.is_none() {
                        subsec_digitized =
                            read_ascii(data, field_type, count, value_field_off, endian);
                    }
                }
                TAG_SUBSEC_TIME => {
                    if subsec_time.is_none() {
                        subsec_time = read_ascii(data, field_type, count, value_field_off, endian);
                    }
                }
                TAG_EXPOSURE_TIME => {
                    if out.shutter_speed.is_none() {
                        if let Some((num, den)) =
                            read_rational_first(data, field_type, count, value_field_off, endian)
                        {
                            out.shutter_speed = format_exposure_time(num, den);
                        }
                    }
                }
                TAG_FNUMBER => {
                    if out.aperture.is_none() {
                        if let Some((num, den)) =
                            read_rational_first(data, field_type, count, value_field_off, endian)
                        {
                            if den != 0 {
                                out.aperture = Some(num as f64 / den as f64);
                            }
                        }
                    }
                }
                TAG_ISO_SPEED_RATINGS => {
                    if out.iso.is_none() {
                        out.iso = read_uint_first(data, field_type, count, value_field_off, endian);
                    }
                }
                TAG_FOCAL_LENGTH => {
                    if out.focal_length_mm.is_none() {
                        if let Some((num, den)) =
                            read_rational_first(data, field_type, count, value_field_off, endian)
                        {
                            if den != 0 {
                                out.focal_length_mm = Some(num as f64 / den as f64);
                            }
                        }
                    }
                }
                TAG_EXIF_IFD => {
                    if let Some(sub_off) =
                        read_uint_first(data, field_type, count, value_field_off, endian)
                    {
                        if sub_off != 0 {
                            queue.push_back((sub_off as u64, IfdKind::Secondary));
                        }
                    }
                }
                TAG_SUB_IFDS => {
                    for sub_off in read_uint_all(data, field_type, count, value_field_off, endian) {
                        if sub_off != 0 {
                            queue.push_back((sub_off as u64, IfdKind::Secondary));
                        }
                    }
                }
                TAG_COMPRESSION => {
                    if let Some(val) =
                        read_uint_first(data, field_type, count, value_field_off, endian)
                    {
                        local_compression = u16::try_from(val).ok();
                    }
                }
                TAG_JPEG_INTERCHANGE_FORMAT => {
                    if count == 1 {
                        if let Some(val) =
                            read_uint_first(data, field_type, count, value_field_off, endian)
                        {
                            local_jpeg_offset = usize::try_from(val).ok();
                        }
                    }
                }
                TAG_JPEG_INTERCHANGE_FORMAT_LENGTH => {
                    if count == 1 {
                        if let Some(val) =
                            read_uint_first(data, field_type, count, value_field_off, endian)
                        {
                            local_jpeg_length = usize::try_from(val).ok();
                        }
                    }
                }
                TAG_STRIP_OFFSETS => {
                    if count == 1 {
                        if let Some(val) =
                            read_uint_first(data, field_type, count, value_field_off, endian)
                        {
                            local_strip_offset = usize::try_from(val).ok();
                        }
                    }
                }
                TAG_STRIP_BYTE_COUNTS => {
                    if count == 1 {
                        if let Some(val) =
                            read_uint_first(data, field_type, count, value_field_off, endian)
                        {
                            local_strip_byte_count = usize::try_from(val).ok();
                        }
                    }
                }
                _ => {}
            }
        }

        if let (Some(offset), Some(length)) = (local_jpeg_offset, local_jpeg_length) {
            jpeg_candidates.push(EmbeddedJpegRange { offset, length });
        }
        if matches!(local_compression, Some(6) | Some(7)) {
            if let (Some(offset), Some(length)) = (local_strip_offset, local_strip_byte_count) {
                jpeg_candidates.push(EmbeddedJpegRange { offset, length });
            }
        }

        if let Some(next_ifd) = read_u32(data, next_ifd_pos, endian) {
            if next_ifd != 0 {
                queue.push_back((next_ifd as u64, IfdKind::Secondary));
            }
        }
    }

    out.width = primary_width.or(pixel_x_dim).or(fallback_width);
    out.height = primary_height.or(pixel_y_dim).or(fallback_height);

    let dt_str = datetime_original.as_deref().or(create_date.as_deref());
    let subsec_str = subsec_original
        .as_deref()
        .or(subsec_digitized.as_deref())
        .or(subsec_time.as_deref());
    if let Some(dt) = dt_str {
        if let Some((ms, iso)) = parse_exif_datetime_utc(dt, subsec_str) {
            out.capture_time_ms = Some(ms);
            out.capture_time_iso = Some(iso);
        }
    }

    out.embedded_jpeg = jpeg_candidates
        .into_iter()
        .filter(|cand| is_valid_jpeg_range(data, cand.offset, cand.length))
        .max_by_key(|cand| cand.length);

    Ok(out)
}

fn is_valid_jpeg_range(data: &[u8], offset: usize, length: usize) -> bool {
    if length < 2 {
        return false;
    }
    let Some(end) = offset.checked_add(length) else {
        return false;
    };
    if end > data.len() {
        return false;
    }
    data[offset] == 0xFF && data[offset + 1] == 0xD8
}

fn parse_exif_datetime_utc(dt: &str, subsec: Option<&str>) -> Option<(i64, String)> {
    let clean = dt.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    let ndt = NaiveDateTime::parse_from_str(clean, "%Y:%m:%d %H:%M:%S")
        .or_else(|_| NaiveDateTime::parse_from_str(clean, "%Y-%m-%d %H:%M:%S"))
        .ok()?;
    let ms_part = parse_subsec_millis(subsec);
    let epoch_ms = ndt.and_utc().timestamp_millis() + ms_part as i64;
    let dt_utc = DateTime::<Utc>::from_timestamp_millis(epoch_ms)?;
    let iso = dt_utc.to_rfc3339_opts(SecondsFormat::Millis, true);
    Some((epoch_ms, iso))
}

fn parse_subsec_millis(subsec: Option<&str>) -> u32 {
    let Some(raw) = subsec else {
        return 0;
    };
    let digits: String = raw
        .trim_matches(|c: char| c == '\0' || c.is_whitespace())
        .chars()
        .filter(|c| c.is_ascii_digit())
        .take(3)
        .collect();
    if digits.is_empty() {
        return 0;
    }
    let mut padded = digits;
    while padded.len() < 3 {
        padded.push('0');
    }
    padded.parse::<u32>().unwrap_or(0)
}

fn format_exposure_time(num: u32, den: u32) -> Option<String> {
    if num == 0 || den == 0 {
        return None;
    }
    let g = gcd(num, den);
    let n = num / g;
    let d = den / g;
    if d == 1 {
        Some(format!("{n}"))
    } else if n == 1 {
        Some(format!("1/{d}"))
    } else if n > d {
        let secs = n as f64 / d as f64;
        Some(format!("{secs:.1}"))
    } else {
        Some(format!("{n}/{d}"))
    }
}

fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a.max(1)
}

fn tiff_type_size(field_type: u16) -> Option<usize> {
    match field_type {
        1 | 2 | 6 | 7 => Some(1),
        3 | 8 => Some(2),
        4 | 9 | 11 | 13 => Some(4),
        5 | 10 | 12 => Some(8),
        _ => None,
    }
}

fn resolve_value_slice<'a>(
    data: &'a [u8],
    field_type: u16,
    count: u32,
    value_field_off: usize,
    endian: Endian,
) -> Option<&'a [u8]> {
    let elem_size = tiff_type_size(field_type)?;
    let total_bytes = (count as usize).checked_mul(elem_size)?;
    if total_bytes == 0 {
        return Some(&[]);
    }
    if total_bytes <= 4 {
        data.get(value_field_off..value_field_off + total_bytes)
    } else {
        let offset = read_u32(data, value_field_off, endian)? as usize;
        let end = offset.checked_add(total_bytes)?;
        data.get(offset..end)
    }
}

fn read_ascii(
    data: &[u8],
    field_type: u16,
    count: u32,
    value_field_off: usize,
    endian: Endian,
) -> Option<String> {
    if field_type != 2 && field_type != 7 {
        return None;
    }
    let slice = resolve_value_slice(data, field_type, count, value_field_off, endian)?;
    let nul_pos = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    let s = String::from_utf8_lossy(&slice[..nul_pos]).trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

fn read_uint_first(
    data: &[u8],
    field_type: u16,
    count: u32,
    value_field_off: usize,
    endian: Endian,
) -> Option<u32> {
    if count == 0 {
        return None;
    }
    let slice = resolve_value_slice(data, field_type, count, value_field_off, endian)?;
    match field_type {
        1 => slice.first().copied().map(u32::from),
        3 => read_u16(slice, 0, endian).map(u32::from),
        4 | 13 => read_u32(slice, 0, endian),
        _ => None,
    }
}

fn read_uint_all(
    data: &[u8],
    field_type: u16,
    count: u32,
    value_field_off: usize,
    endian: Endian,
) -> Vec<u32> {
    if count == 0 {
        return Vec::new();
    }
    let capped_count = count.min(MAX_ENTRIES_PER_IFD as u32);
    let Some(slice) = resolve_value_slice(data, field_type, capped_count, value_field_off, endian)
    else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(capped_count as usize);
    match field_type {
        3 => {
            for i in 0..capped_count as usize {
                if let Some(v) = read_u16(slice, i * 2, endian) {
                    out.push(v as u32);
                }
            }
        }
        4 | 13 => {
            for i in 0..capped_count as usize {
                if let Some(v) = read_u32(slice, i * 4, endian) {
                    out.push(v);
                }
            }
        }
        _ => {}
    }
    out
}

fn read_rational_first(
    data: &[u8],
    field_type: u16,
    count: u32,
    value_field_off: usize,
    endian: Endian,
) -> Option<(u32, u32)> {
    if count == 0 || field_type != 5 {
        return None;
    }
    let slice = resolve_value_slice(data, field_type, count, value_field_off, endian)?;
    let num = read_u32(slice, 0, endian)?;
    let den = read_u32(slice, 4, endian)?;
    Some((num, den))
}

fn read_u16(data: &[u8], offset: usize, endian: Endian) -> Option<u16> {
    let bytes: [u8; 2] = data.get(offset..offset + 2)?.try_into().ok()?;
    Some(match endian {
        Endian::Little => u16::from_le_bytes(bytes),
        Endian::Big => u16::from_be_bytes(bytes),
    })
}

fn read_u32(data: &[u8], offset: usize, endian: Endian) -> Option<u32> {
    let bytes: [u8; 4] = data.get(offset..offset + 4)?.try_into().ok()?;
    Some(match endian {
        Endian::Little => u32::from_le_bytes(bytes),
        Endian::Big => u32::from_be_bytes(bytes),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::{
        build_synthetic_arw, build_synthetic_dng, build_synthetic_jpeg, sharp_checkerboard_pixel,
        ExifFixtureOptions,
    };

    #[test]
    fn parses_little_and_big_endian_tiff_headers_and_subsec_precision() {
        // Test subsec padding & truncation ("4" -> 400ms, "04" -> 40ms, "1234" -> 123ms)
        assert_eq!(parse_subsec_millis(Some("4")), 400);
        assert_eq!(parse_subsec_millis(Some("04")), 40);
        assert_eq!(parse_subsec_millis(Some("400")), 400);
        assert_eq!(parse_subsec_millis(Some("1234\0")), 123);

        let (ms, iso) = parse_exif_datetime_utc("2025:06:15 10:30:00", Some("4")).unwrap();
        assert_eq!(iso, "2025-06-15T10:30:00.400Z");
        assert_eq!(ms % 1000, 400);

        // Minimal big-endian (MM) TIFF with Make="CANON", Orientation=6
        let mut mm = Vec::new();
        mm.extend_from_slice(b"MM");
        mm.extend_from_slice(&42u16.to_be_bytes());
        mm.extend_from_slice(&8u32.to_be_bytes());
        // IFD0 at 8: 2 entries
        mm.extend_from_slice(&2u16.to_be_bytes());
        // Make (0x010F), ASCII, count=6, offset = 8 + 2 + 24 + 4 = 38
        mm.extend_from_slice(&0x010Fu16.to_be_bytes());
        mm.extend_from_slice(&2u16.to_be_bytes());
        mm.extend_from_slice(&6u32.to_be_bytes());
        mm.extend_from_slice(&38u32.to_be_bytes());
        // Orientation (0x0112), SHORT, count=1, inline 6
        mm.extend_from_slice(&0x0112u16.to_be_bytes());
        mm.extend_from_slice(&3u16.to_be_bytes());
        mm.extend_from_slice(&1u32.to_be_bytes());
        mm.extend_from_slice(&6u16.to_be_bytes());
        mm.extend_from_slice(&0u16.to_be_bytes());
        // next_ifd = 0
        mm.extend_from_slice(&0u32.to_be_bytes());
        // Out of line string at 38
        mm.extend_from_slice(b"CANON\0");

        let parsed = parse_tiff_exif(&mm).unwrap();
        assert_eq!(parsed.camera_make.as_deref(), Some("CANON"));
        assert_eq!(parsed.orientation, 6);
    }

    #[test]
    fn parses_jpeg_app1_exif_and_arw_and_dng_embedded_jpegs() {
        let sony_opts = ExifFixtureOptions::sony_a6700("2025:06:15 10:30:00", Some("250"));
        let jpeg = build_synthetic_jpeg(64, 48, sharp_checkerboard_pixel(4), Some(&sony_opts));

        let jpeg_exif = parse_jpeg_exif(&jpeg).unwrap();
        assert_eq!(jpeg_exif.camera_make.as_deref(), Some("SONY"));
        assert_eq!(jpeg_exif.camera_model.as_deref(), Some("ILCE-6700"));
        assert_eq!(jpeg_exif.width, Some(64));
        assert_eq!(jpeg_exif.height, Some(48));
        assert_eq!(jpeg_exif.iso, Some(400));
        assert_eq!(jpeg_exif.shutter_speed.as_deref(), Some("1/500"));
        assert_eq!(jpeg_exif.aperture, Some(2.8));
        assert_eq!(jpeg_exif.focal_length_mm, Some(35.0));
        assert_eq!(
            jpeg_exif.capture_time_iso.as_deref(),
            Some("2025-06-15T10:30:00.250Z")
        );

        let arw = build_synthetic_arw(&jpeg, &sony_opts);
        let arw_exif = parse_tiff_exif(&arw).unwrap();
        let extracted_arw = extract_embedded_jpeg(&arw).unwrap().unwrap();
        assert_eq!(extracted_arw, jpeg.as_slice());
        assert!(arw_exif.embedded_jpeg.is_some());

        let dng_opts = ExifFixtureOptions::samsung_s25_ultra("2025:06:15 11:00:00", Some("04"));
        let dng = build_synthetic_dng(&jpeg, &dng_opts);
        let dng_exif = parse_tiff_exif(&dng).unwrap();
        assert_eq!(dng_exif.camera_make.as_deref(), Some("SAMSUNG"));
        assert_eq!(dng_exif.camera_model.as_deref(), Some("SM-S938B"));
        assert_eq!(
            dng_exif.capture_time_iso.as_deref(),
            Some("2025-06-15T11:00:00.040Z")
        );
        let extracted_dng = extract_embedded_jpeg(&dng).unwrap().unwrap();
        assert_eq!(extracted_dng, jpeg.as_slice());
    }

    #[test]
    fn subifds_array_count_gt_1_and_compression_6_7_picks_largest_jpeg() {
        let small_jpeg = build_synthetic_jpeg(16, 16, sharp_checkerboard_pixel(2), None);
        let large_jpeg = build_synthetic_jpeg(64, 64, sharp_checkerboard_pixel(4), None);
        assert!(large_jpeg.len() > small_jpeg.len());

        // Construct LE TIFF with IFD0 -> SubIFDs count=2 [subifd1, subifd2]
        // subifd1 uses Compression=6 + StripOffsets + StripByteCounts -> small_jpeg
        // subifd2 uses Compression=7 + StripOffsets + StripByteCounts -> large_jpeg
        let ifd0_off = 8usize;
        let subifd_array_off = ifd0_off + 2 + 12 + 4; // 26
        let subifd1_off = subifd_array_off + 8; // 34
        let subifd2_off = subifd1_off + 2 + 3 * 12 + 4; // 76
        let small_off = subifd2_off + 2 + 3 * 12 + 4; // 118
        let large_off = small_off + small_jpeg.len();

        let mut buf = Vec::new();
        buf.extend_from_slice(b"II");
        buf.extend_from_slice(&42u16.to_le_bytes());
        buf.extend_from_slice(&(ifd0_off as u32).to_le_bytes());

        // IFD0: 1 entry (SubIFDs, LONG, count=2)
        buf.extend_from_slice(&1u16.to_le_bytes());
        buf.extend_from_slice(&0x014Au16.to_le_bytes());
        buf.extend_from_slice(&4u16.to_le_bytes());
        buf.extend_from_slice(&2u32.to_le_bytes());
        buf.extend_from_slice(&(subifd_array_off as u32).to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());

        // SubIFDs array
        buf.extend_from_slice(&(subifd1_off as u32).to_le_bytes());
        buf.extend_from_slice(&(subifd2_off as u32).to_le_bytes());

        // SubIFD1 (Compression=6)
        buf.extend_from_slice(&3u16.to_le_bytes());
        buf.extend_from_slice(&0x0103u16.to_le_bytes());
        buf.extend_from_slice(&3u16.to_le_bytes());
        buf.extend_from_slice(&1u32.to_le_bytes());
        buf.extend_from_slice(&6u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0x0111u16.to_le_bytes());
        buf.extend_from_slice(&4u16.to_le_bytes());
        buf.extend_from_slice(&1u32.to_le_bytes());
        buf.extend_from_slice(&(small_off as u32).to_le_bytes());
        buf.extend_from_slice(&0x0117u16.to_le_bytes());
        buf.extend_from_slice(&4u16.to_le_bytes());
        buf.extend_from_slice(&1u32.to_le_bytes());
        buf.extend_from_slice(&(small_jpeg.len() as u32).to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());

        // SubIFD2 (Compression=7)
        buf.extend_from_slice(&3u16.to_le_bytes());
        buf.extend_from_slice(&0x0103u16.to_le_bytes());
        buf.extend_from_slice(&3u16.to_le_bytes());
        buf.extend_from_slice(&1u32.to_le_bytes());
        buf.extend_from_slice(&7u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0x0111u16.to_le_bytes());
        buf.extend_from_slice(&4u16.to_le_bytes());
        buf.extend_from_slice(&1u32.to_le_bytes());
        buf.extend_from_slice(&(large_off as u32).to_le_bytes());
        buf.extend_from_slice(&0x0117u16.to_le_bytes());
        buf.extend_from_slice(&4u16.to_le_bytes());
        buf.extend_from_slice(&1u32.to_le_bytes());
        buf.extend_from_slice(&(large_jpeg.len() as u32).to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());

        buf.extend_from_slice(&small_jpeg);
        buf.extend_from_slice(&large_jpeg);

        let extracted = extract_embedded_jpeg(&buf).unwrap().unwrap();
        assert_eq!(extracted, large_jpeg.as_slice());
    }

    #[test]
    fn protects_against_ifd_cycles_and_out_of_bounds_offsets() {
        // Self-referencing IFD0 next_ifd -> 8
        let mut cyc = Vec::new();
        cyc.extend_from_slice(b"II");
        cyc.extend_from_slice(&42u16.to_le_bytes());
        cyc.extend_from_slice(&8u32.to_le_bytes());
        cyc.extend_from_slice(&0u16.to_le_bytes());
        cyc.extend_from_slice(&8u32.to_le_bytes()); // cycle back to IFD0
        let parsed = parse_tiff_exif(&cyc).unwrap();
        assert!(parsed.embedded_jpeg.is_none());

        // Out-of-bounds JPEGInterchangeFormat
        let mut oob = Vec::new();
        oob.extend_from_slice(b"II");
        oob.extend_from_slice(&42u16.to_le_bytes());
        oob.extend_from_slice(&8u32.to_le_bytes());
        oob.extend_from_slice(&2u16.to_le_bytes());
        oob.extend_from_slice(&0x0201u16.to_le_bytes());
        oob.extend_from_slice(&4u16.to_le_bytes());
        oob.extend_from_slice(&1u32.to_le_bytes());
        oob.extend_from_slice(&99999u32.to_le_bytes());
        oob.extend_from_slice(&0x0202u16.to_le_bytes());
        oob.extend_from_slice(&4u16.to_le_bytes());
        oob.extend_from_slice(&1u32.to_le_bytes());
        oob.extend_from_slice(&100u32.to_le_bytes());
        oob.extend_from_slice(&0u32.to_le_bytes());
        let parsed_oob = parse_tiff_exif(&oob).unwrap();
        assert!(parsed_oob.embedded_jpeg.is_none());
    }

    #[test]
    fn seek_reader_extracts_embedded_jpeg_beyond_64kb_header_window() {
        let dir = tempfile::tempdir().unwrap();
        let sony_opts = ExifFixtureOptions::sony_a6700("2025:06:15 10:30:00", Some("500"));
        let jpeg = build_synthetic_jpeg(48, 32, sharp_checkerboard_pixel(4), Some(&sony_opts));

        // Build a synthetic LE TIFF where the embedded JPEG sits at offset 200 KB (well past 64 KB prefetch)
        let jpeg_offset: u32 = 200 * 1024;
        let ifd0_off: u32 = 8;
        let mut buf = Vec::with_capacity(jpeg_offset as usize + jpeg.len() + 65_536);
        buf.extend_from_slice(b"II");
        buf.extend_from_slice(&42u16.to_le_bytes());
        buf.extend_from_slice(&ifd0_off.to_le_bytes());

        // IFD0: 2 entries (JPEGInterchangeFormat, JPEGInterchangeFormatLength)
        buf.extend_from_slice(&2u16.to_le_bytes());
        buf.extend_from_slice(&TAG_JPEG_INTERCHANGE_FORMAT.to_le_bytes());
        buf.extend_from_slice(&4u16.to_le_bytes());
        buf.extend_from_slice(&1u32.to_le_bytes());
        buf.extend_from_slice(&jpeg_offset.to_le_bytes());

        buf.extend_from_slice(&TAG_JPEG_INTERCHANGE_FORMAT_LENGTH.to_le_bytes());
        buf.extend_from_slice(&4u16.to_le_bytes());
        buf.extend_from_slice(&1u32.to_le_bytes());
        buf.extend_from_slice(&(jpeg.len() as u32).to_le_bytes());

        buf.extend_from_slice(&0u32.to_le_bytes()); // next_ifd = 0
        buf.resize(jpeg_offset as usize, 0u8);
        buf.extend_from_slice(&jpeg);
        // Trailing dummy RAW sensor bytes after embedded JPEG
        buf.resize(buf.len() + 256 * 1024, 0xAA);

        let raw_path = dir.path().join("BIG_SEEK.ARW");
        std::fs::write(&raw_path, &buf).unwrap();

        let parsed = parse_exif_from_file(&raw_path).unwrap();
        let range = parsed.embedded_jpeg.expect("embedded jpeg range found");
        assert_eq!(range.offset, jpeg_offset as usize);
        assert_eq!(range.length, jpeg.len());

        let ranged = read_embedded_jpeg_range(&raw_path, range).unwrap();
        assert_eq!(ranged, jpeg);

        let extracted = extract_embedded_jpeg_from_file(&raw_path).unwrap().unwrap();
        assert_eq!(extracted, jpeg);
    }
}
