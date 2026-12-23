use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;

use chrono::{DateTime, NaiveDateTime, SecondsFormat, Utc};
use serde::Deserialize;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct FallbackExifMetadata {
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub capture_time_ms: Option<i64>,
    pub capture_time_iso: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub orientation: Option<u16>,
    pub iso: Option<u32>,
    pub shutter_speed: Option<String>,
    pub aperture: Option<f64>,
    pub focal_length_mm: Option<f64>,
}

pub trait MetadataFallback: Send + Sync {
    fn is_available(&self) -> bool;
    fn extract_metadata(&self, path: &Path) -> Option<FallbackExifMetadata>;
}

/// Optional `exiftool` CLI fallback hook.
/// Degrades gracefully (`is_available() == false`, `extract_metadata() == None`) when `exiftool`
/// is not installed on `PATH`.
#[derive(Debug, Default)]
pub struct ExifToolHook {
    executable: String,
    available: OnceLock<bool>,
}

impl ExifToolHook {
    pub fn new() -> Self {
        Self {
            executable: "exiftool".to_string(),
            available: OnceLock::new(),
        }
    }

    pub fn with_executable(executable: impl Into<String>) -> Self {
        Self {
            executable: executable.into(),
            available: OnceLock::new(),
        }
    }

    fn probe_available(&self) -> bool {
        *self.available.get_or_init(|| {
            Command::new(&self.executable)
                .arg("-ver")
                .output()
                .map(|out| out.status.success())
                .unwrap_or(false)
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ExifToolJsonEntry {
    make: Option<String>,
    model: Option<String>,
    date_time_original: Option<String>,
    create_date: Option<String>,
    sub_sec_time_original: Option<serde_json::Value>,
    image_width: Option<u32>,
    image_height: Option<u32>,
    orientation: Option<u16>,
    #[serde(rename = "ISO")]
    iso: Option<u32>,
    exposure_time: Option<serde_json::Value>,
    f_number: Option<f64>,
    focal_length: Option<f64>,
}

impl MetadataFallback for ExifToolHook {
    fn is_available(&self) -> bool {
        self.probe_available()
    }

    fn extract_metadata(&self, path: &Path) -> Option<FallbackExifMetadata> {
        if !self.is_available() {
            return None;
        }

        let output = Command::new(&self.executable)
            .args([
                "-j",
                "-n",
                "-Make",
                "-Model",
                "-DateTimeOriginal",
                "-CreateDate",
                "-SubSecTimeOriginal",
                "-ImageWidth",
                "-ImageHeight",
                "-Orientation#",
                "-ISO",
                "-ExposureTime",
                "-FNumber",
                "-FocalLength",
            ])
            .arg(path)
            .output()
            .ok()?;

        if !output.status.success() {
            return None;
        }

        let entries: Vec<ExifToolJsonEntry> = serde_json::from_slice(&output.stdout).ok()?;
        let entry = entries.into_iter().next()?;

        let dt_raw = entry
            .date_time_original
            .as_deref()
            .or(entry.create_date.as_deref());
        let subsec_raw = entry.sub_sec_time_original.as_ref().map(|v| match v {
            serde_json::Value::String(s) => s.clone(),
            other => other.to_string(),
        });

        let (capture_time_ms, capture_time_iso) = dt_raw
            .and_then(|dt| parse_exiftool_datetime_utc(dt, subsec_raw.as_deref()))
            .map(|(ms, iso)| (Some(ms), Some(iso)))
            .unwrap_or((None, None));

        let shutter_speed = entry.exposure_time.and_then(|val| match val {
            serde_json::Value::Number(n) => n.as_f64().map(format_seconds_as_shutter),
            serde_json::Value::String(s) if !s.trim().is_empty() => Some(s),
            _ => None,
        });

        Some(FallbackExifMetadata {
            camera_make: entry.make.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
            camera_model: entry
                .model
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            capture_time_ms,
            capture_time_iso,
            width: entry.image_width,
            height: entry.image_height,
            orientation: entry.orientation.filter(|o| (1..=8).contains(o)),
            iso: entry.iso,
            shutter_speed,
            aperture: entry.f_number,
            focal_length_mm: entry.focal_length,
        })
    }
}

fn parse_exiftool_datetime_utc(dt: &str, subsec: Option<&str>) -> Option<(i64, String)> {
    let clean = dt.trim();
    let ndt = NaiveDateTime::parse_from_str(clean, "%Y:%m:%d %H:%M:%S")
        .or_else(|_| NaiveDateTime::parse_from_str(clean, "%Y-%m-%d %H:%M:%S"))
        .ok()?;
    let ms = subsec
        .map(|s| {
            let mut digits: String = s.chars().filter(|c| c.is_ascii_digit()).take(3).collect();
            if digits.is_empty() {
                return 0;
            }
            while digits.len() < 3 {
                digits.push('0');
            }
            digits.parse::<i64>().unwrap_or(0)
        })
        .unwrap_or(0);
    let epoch_ms = ndt.and_utc().timestamp_millis() + ms;
    let iso = DateTime::<Utc>::from_timestamp_millis(epoch_ms)?
        .to_rfc3339_opts(SecondsFormat::Millis, true);
    Some((epoch_ms, iso))
}

fn format_seconds_as_shutter(secs: f64) -> String {
    if secs <= 0.0 {
        return "0".to_string();
    }
    if secs < 1.0 {
        let denom = (1.0 / secs).round() as u64;
        format!("1/{}", denom.max(1))
    } else if (secs - secs.round()).abs() < 1e-3 {
        format!("{}", secs.round() as u64)
    } else {
        format!("{secs:.1}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn missing_exiftool_degrades_gracefully_without_error() {
        let hook = ExifToolHook::with_executable("__nonexistent_exiftool_binary_for_test__");
        assert!(!hook.is_available());
        assert!(hook
            .extract_metadata(&PathBuf::from("nonexistent.heic"))
            .is_none());

        // Host default hook also must never panic regardless of whether exiftool is installed
        let default_hook = ExifToolHook::new();
        let _ = default_hook.is_available();
    }
}
