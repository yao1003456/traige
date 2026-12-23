use std::collections::VecDeque;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use serde_json::{json, Value};
use tempfile::tempdir;

use triage_lib::analysis::{
    GeminiConfig, GeminiHttpTransport, GeminiProvider, HttpResponse,
};
use triage_lib::catalog::CatalogRepository;
use triage_lib::commands::{
    batch_export_jpeg_impl, export_cube_lut_impl, export_tiff16_impl, export_xmp_impl,
    get_ai_settings_impl, get_catalog_impl, import_folder_impl, propose_moods_impl,
    run_ai_culling_impl, save_ai_settings_impl, save_edit_recipe_impl, sync_look_impl,
    update_culling_impl,
};
use triage_lib::edit_recipe::{
    apply_stage_b_pixel, apply_stage_c_pixel, ColorWheel, CropSettings, CurvePoint, EditRecipe,
    HslBand, ToneCurveLuts,
};
use triage_lib::error::TriageError;
use triage_lib::export::{export_xmp_batch_with_embedder, XmpEmbedder};
use triage_lib::ingest::heic::MissingCodecHeicDecoder;
use triage_lib::models::{
    BatchExportJpegRequest, ColorLabel, ExportLutRequest, ExportTiffRequest, ExportXmpRequest,
    ImportFolderRequest, PickFlag, ProposeMoodsRequest, RunAiCullingRequest, SaveEditRecipeInput,
    SyncLookRequest, UpdateAiSettingsInput, UpdateCullingInput,
};
use triage_lib::runtime::AppState;
use triage_lib::test_fixtures::{
    build_synthetic_arw, build_synthetic_dng, build_synthetic_heic_stub, build_synthetic_jpeg,
    sharp_checkerboard_pixel, ExifFixtureOptions,
};

struct MockGeminiTransport {
    responses: Mutex<VecDeque<HttpResponse>>,
    captured_urls: Mutex<Vec<String>>,
}

impl MockGeminiTransport {
    fn new(responses: Vec<HttpResponse>) -> Self {
        Self {
            responses: Mutex::new(VecDeque::from(responses)),
            captured_urls: Mutex::new(Vec::new()),
        }
    }
}

impl GeminiHttpTransport for MockGeminiTransport {
    fn post_json(
        &self,
        url: &str,
        _headers: &[(&str, &str)],
        _body: &str,
        _timeout_ms: u32,
    ) -> Result<HttpResponse, TriageError> {
        self.captured_urls.lock().unwrap().push(url.to_string());
        self.responses
            .lock()
            .unwrap()
            .pop_front()
            .ok_or_else(|| TriageError::Internal("No mock Gemini response queued".to_string()))
    }
}

struct MockExifToolEmbedder {
    available: bool,
    embedded_calls: Mutex<Vec<(PathBuf, String)>>,
}

impl MockExifToolEmbedder {
    fn new(available: bool) -> Self {
        Self {
            available,
            embedded_calls: Mutex::new(Vec::new()),
        }
    }
}

impl XmpEmbedder for MockExifToolEmbedder {
    fn is_available(&self) -> bool {
        self.available
    }

    fn embed_xmp(&self, target_path: &Path, xmp_xml: &str) -> Result<(), TriageError> {
        self.embedded_calls
            .lock()
            .unwrap()
            .push((target_path.to_path_buf(), xmp_xml.to_string()));
        Ok(())
    }
}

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

        let c00 = lerp(idx(r0, g0, b0), idx(r1, g0, b0), fr);
        let c10 = lerp(idx(r0, g1, b0), idx(r1, g1, b0), fr);
        let c01 = lerp(idx(r0, g0, b1), idx(r1, g0, b1), fr);
        let c11 = lerp(idx(r0, g1, b1), idx(r1, g1, b1), fr);

        let c0 = lerp(c00, c10, fg);
        let c1 = lerp(c01, c11, fg);
        lerp(c0, c1, fb)
    }
}

fn read_tiff16_rgb_pixels(bytes: &[u8]) -> (u32, u32, Vec<[u16; 3]>) {
    assert_eq!(&bytes[0..2], b"II");
    assert_eq!(u16::from_le_bytes([bytes[2], bytes[3]]), 42);
    let ifd0_offset = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
    let entry_count =
        u16::from_le_bytes(bytes[ifd0_offset..ifd0_offset + 2].try_into().unwrap()) as usize;

    let mut width = 0u32;
    let mut height = 0u32;
    let mut strip_offset = 0usize;
    let mut strip_bytes = 0usize;
    let mut bits_offset = 0usize;
    let mut compression = 0u16;
    let mut samples_per_pixel = 0u16;

    for i in 0..entry_count {
        let base = ifd0_offset + 2 + i * 12;
        let tag = u16::from_le_bytes(bytes[base..base + 2].try_into().unwrap());
        let val = u32::from_le_bytes(bytes[base + 8..base + 12].try_into().unwrap());
        match tag {
            0x0100 => width = val,
            0x0101 => height = val,
            0x0102 => bits_offset = val as usize,
            0x0103 => compression = (val & 0xFFFF) as u16,
            0x0111 => strip_offset = val as usize,
            0x0115 => samples_per_pixel = (val & 0xFFFF) as u16,
            0x0117 => strip_bytes = val as usize,
            _ => {}
        }
    }

    assert_eq!(compression, 1);
    assert_eq!(samples_per_pixel, 3);
    assert_eq!(
        [
            u16::from_le_bytes(bytes[bits_offset..bits_offset + 2].try_into().unwrap()),
            u16::from_le_bytes(bytes[bits_offset + 2..bits_offset + 4].try_into().unwrap()),
            u16::from_le_bytes(bytes[bits_offset + 4..bits_offset + 6].try_into().unwrap()),
        ],
        [16, 16, 16]
    );
    assert_eq!(strip_bytes, (width as usize) * (height as usize) * 6);

    let mut pixels = Vec::with_capacity((width as usize) * (height as usize));
    for chunk in bytes[strip_offset..strip_offset + strip_bytes].chunks_exact(6) {
        let r = u16::from_le_bytes([chunk[0], chunk[1]]);
        let g = u16::from_le_bytes([chunk[2], chunk[3]]);
        let b = u16::from_le_bytes([chunk[4], chunk[5]]);
        pixels.push([r, g, b]);
    }
    (width, height, pixels)
}

fn read_http_request_body(stream: &mut std::net::TcpStream) -> String {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let mut content_len = 0usize;
    let mut header_end = None;

    loop {
        let n = stream.read(&mut tmp).unwrap_or(0);
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
        if header_end.is_none() {
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                let end = pos + 4;
                header_end = Some(end);
                let headers_str = String::from_utf8_lossy(&buf[..pos]);
                for line in headers_str.lines() {
                    if let Some((k, v)) = line.split_once(':') {
                        if k.trim().eq_ignore_ascii_case("content-length") {
                            content_len = v.trim().parse().unwrap_or(0);
                        }
                    }
                }
            }
        }
        if let Some(end) = header_end {
            if buf.len() >= end + content_len {
                break;
            }
        }
    }

    let start = header_end.unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[start..]).into_owned()
}

#[test]
fn phases_1_through_4_end_to_end_offline_verification() {
    let shoot_dir = tempdir().unwrap();
    let app_dir = tempdir().unwrap();
    let db_path = app_dir.path().join("triage.db");
    let cache_root = app_dir.path().join("cache");

    // 1. Build realistic Sony a6700 & Samsung S25 Ultra fixtures:
    //    - Sony paired DSC0001.ARW + DSC0001.JPG (color gradient for LUT parity & crop testing)
    //    - Sony 3-frame burst (BURST_001 dark, BURST_002 mid-tone winner, BURST_003 bright)
    //    - Samsung S25 Ultra paired S25_0001.DNG + S25_0001.JPG
    //    - Samsung S25 Ultra paired S25_0002.DNG + S25_0002.HEIC
    //    - Samsung S25 Ultra standalone S25_SOLO.HEIC (missing WIC codec)
    let sony_opts = ExifFixtureOptions::sony_a6700("2026:12:20 16:00:00", Some("100"));
    let sony_jpg = build_synthetic_jpeg(
        64,
        48,
        |x, y| {
            let r = ((x * 220) / 64 + 20) as u8;
            let g = ((y * 200) / 48 + 30) as u8;
            let b = if x < 32 { 60 } else { 195 };
            [r, g, b]
        },
        Some(&sony_opts),
    );
    let sony_arw = build_synthetic_arw(&sony_jpg, &sony_opts);
    fs::write(shoot_dir.path().join("DSC0001.ARW"), &sony_arw).unwrap();
    fs::write(shoot_dir.path().join("DSC0001.JPG"), &sony_jpg).unwrap();

    // 3-frame burst with identical checkerboard structure (same pHash) and different exposure levels
    let burst_dir = shoot_dir.path().join("burst");
    fs::create_dir_all(&burst_dir).unwrap();
    let burst_dark = build_synthetic_jpeg(
        64,
        64,
        |x, y| {
            let cell = ((x / 8) + (y / 8)) % 2 == 0;
            if cell { [52, 48, 44] } else { [20, 18, 16] }
        },
        Some(&ExifFixtureOptions::sony_a6700("2026:12:20 16:05:00", Some("000"))),
    );
    let burst_mid = build_synthetic_jpeg(
        64,
        64,
        |x, y| {
            let cell = ((x / 8) + (y / 8)) % 2 == 0;
            if cell { [165, 145, 125] } else { [42, 38, 36] }
        },
        Some(&ExifFixtureOptions::sony_a6700("2026:12:20 16:05:00", Some("350"))),
    );
    let burst_bright = build_synthetic_jpeg(
        64,
        64,
        |x, y| {
            let cell = ((x / 8) + (y / 8)) % 2 == 0;
            if cell { [248, 246, 242] } else { [185, 180, 175] }
        },
        Some(&ExifFixtureOptions::sony_a6700("2026:12:20 16:05:00", Some("700"))),
    );
    fs::write(burst_dir.join("BURST_001.JPG"), &burst_dark).unwrap();
    fs::write(burst_dir.join("BURST_002.JPG"), &burst_mid).unwrap();
    fs::write(burst_dir.join("BURST_003.JPG"), &burst_bright).unwrap();

    // Samsung S25 Ultra fixtures
    let s25_opts_1 = ExifFixtureOptions::samsung_s25_ultra("2026:12:20 16:10:00", Some("100"));
    let s25_jpg_1 = build_synthetic_jpeg(64, 64, sharp_checkerboard_pixel(6), Some(&s25_opts_1));
    let s25_dng_1 = build_synthetic_dng(&s25_jpg_1, &s25_opts_1);
    fs::write(shoot_dir.path().join("S25_0001.DNG"), &s25_dng_1).unwrap();
    fs::write(shoot_dir.path().join("S25_0001.JPG"), &s25_jpg_1).unwrap();

    let s25_opts_2 = ExifFixtureOptions::samsung_s25_ultra("2026:12:20 16:15:00", Some("200"));
    let s25_jpg_2 = build_synthetic_jpeg(64, 64, |x, y| [((x * 3) % 255) as u8, 120, ((y * 3) % 255) as u8], Some(&s25_opts_2));
    let s25_dng_2 = build_synthetic_dng(&s25_jpg_2, &s25_opts_2);
    let heic_stub = build_synthetic_heic_stub();
    fs::write(shoot_dir.path().join("S25_0002.DNG"), &s25_dng_2).unwrap();
    fs::write(shoot_dir.path().join("S25_0002.HEIC"), &heic_stub).unwrap();
    fs::write(shoot_dir.path().join("S25_SOLO.HEIC"), &heic_stub).unwrap();

    // Phase 1: Import folder -> preview & metrics -> burst grouping -> culling updates
    let repo = CatalogRepository::open(&db_path).unwrap();
    let state = AppState::new(repo, cache_root.clone(), Arc::new(MissingCodecHeicDecoder));

    let import_report = import_folder_impl(
        &state,
        ImportFolderRequest {
            folder_path: shoot_dir.path().to_string_lossy().to_string(),
            recursive: true,
            run_analysis: true,
        },
    )
    .unwrap();
    assert_eq!(import_report.imported_photos, 7);
    assert_eq!(import_report.paired_count, 3);
    assert_eq!(import_report.standalone_raster_count, 4); // 3 burst JPGs + 1 standalone HEIC
    assert_eq!(import_report.burst_group_count, 1);
    assert_eq!(import_report.missing_codec_count, 1);

    let catalog = get_catalog_impl(&state, None).unwrap();
    assert_eq!(catalog.photos.len(), 7);
    assert_eq!(catalog.burst_groups.len(), 1);
    let burst_id = catalog.burst_groups[0].id.clone();

    let find_id = |needle: &str| -> String {
        catalog
            .photos
            .iter()
            .find(|p| p.asset.file_name.contains(needle))
            .unwrap()
            .asset
            .id
            .clone()
    };

    let dsc_id = find_id("DSC0001");
    let b1_id = find_id("BURST_001");
    let b2_id = find_id("BURST_002");
    let b3_id = find_id("BURST_003");
    let s25_dng_jpg_id = find_id("S25_0001");
    let s25_heic_solo_id = find_id("S25_SOLO");

    update_culling_impl(
        &state,
        UpdateCullingInput {
            photo_id: dsc_id.clone(),
            pick_flag: Some(PickFlag::Pick),
            rating: Some(5),
            color_label: Some(ColorLabel::Green),
        },
    )
    .unwrap();
    update_culling_impl(
        &state,
        UpdateCullingInput {
            photo_id: s25_dng_jpg_id.clone(),
            pick_flag: Some(PickFlag::Pick),
            rating: Some(4),
            color_label: Some(ColorLabel::Blue),
        },
    )
    .unwrap();

    // Phase 2: AI Culling via GeminiProvider (MockTransport) on the 3-frame burst
    let gemini_cull_json = json!({
        "candidates": [{
            "content": {
                "parts": [{
                    "text": json!({
                        "burstWinnerPhotoId": b2_id,
                        "evaluations": [
                            {
                                "photoId": b1_id,
                                "aestheticScore": 5.0,
                                "focusSubjectOk": true,
                                "suggestedPick": "unflagged",
                                "suggestedRating": 2,
                                "hasFaces": true,
                                "faceCount": 1,
                                "eyesClosed": false,
                                "smileQuality": "serious",
                                "gazeDirection": "away",
                                "headAngle": "front",
                                "framingNotes": "Underexposed frame",
                                "rationale": "Darker exposure",
                                "tags": ["underexposed"],
                                "burstAiRank": 2
                            },
                            {
                                "photoId": b2_id,
                                "aestheticScore": 9.3,
                                "focusSubjectOk": true,
                                "suggestedPick": "pick",
                                "suggestedRating": 5,
                                "hasFaces": true,
                                "faceCount": 1,
                                "eyesClosed": false,
                                "smileQuality": "natural",
                                "gazeDirection": "camera",
                                "headAngle": "threeQuarter",
                                "framingNotes": "Balanced exposure and sharp eyes",
                                "rationale": "Best burst frame",
                                "tags": ["natural smile", "sharp eyes"],
                                "burstAiRank": 1
                            },
                            {
                                "photoId": b3_id,
                                "aestheticScore": 4.8,
                                "focusSubjectOk": true,
                                "suggestedPick": "reject",
                                "suggestedRating": 1,
                                "hasFaces": true,
                                "faceCount": 1,
                                "eyesClosed": true,
                                "smileQuality": "awkward",
                                "gazeDirection": "down",
                                "headAngle": "front",
                                "framingNotes": "Overexposed blink",
                                "rationale": "Clipped highlights and blink",
                                "tags": ["eyes closed"],
                                "burstAiRank": 3
                            }
                        ]
                    }).to_string()
                }]
            }
        }]
    });
    let gemini_mock = Arc::new(MockGeminiTransport::new(vec![HttpResponse {
        status: 200,
        body: gemini_cull_json.to_string(),
    }]));
    let gemini_provider = Arc::new(GeminiProvider::with_transport(
        GeminiConfig::new(
            "AIzaSyMockOfflineKey12345".to_string(),
            Some("gemini-2.5-flash".to_string()),
            Some(768),
        ),
        gemini_mock.clone(),
    ));
    let gemini_state = state.clone().with_ai_provider(gemini_provider);

    let gemini_report = run_ai_culling_impl(
        &gemini_state,
        RunAiCullingRequest {
            photo_ids: None,
            burst_group_id: Some(burst_id.clone()),
            intent_prompt: Some("well exposed natural smile".to_string()),
            skip_already_evaluated: Some(false),
            auto_apply_suggestions: Some(true),
        },
    )
    .unwrap();
    assert_eq!(gemini_report.provider_id, "gemini");
    assert_eq!(gemini_report.evaluated_count, 3);
    assert_eq!(gemini_report.bursts_evaluated, 1);
    assert_eq!(gemini_report.auto_applied_count, 3);
    assert_eq!(gemini_mock.captured_urls.lock().unwrap().len(), 1);

    // Phase 3 & 4: AI Settings switching (Gemini <-> Ollama without clobbering models)
    // + Local Ollama TcpListener server handling both culling & propose_moods
    let ollama_req_count = Arc::new(AtomicUsize::new(0));
    let ollama_req_count_srv = Arc::clone(&ollama_req_count);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let ollama_port = listener.local_addr().unwrap().port();
    let dsc_id_srv = dsc_id.clone();

    let server_handle = thread::spawn(move || {
        // Expect 2 HTTP requests:
        // 1) run_ai_culling_impl for standalone DSC0001
        // 2) propose_moods_impl for DSC0001 (subsequent unforced call must hit SQLite cache!)
        for idx in 0..2 {
            let (mut stream, _) = listener.accept().unwrap();
            let body = read_http_request_body(&mut stream);
            let parsed_req: Value = serde_json::from_str(&body).unwrap();
            assert_eq!(parsed_req["model"], "qwen2.5vl:7b");
            assert_eq!(parsed_req["stream"], false);
            assert_eq!(parsed_req["format"], "json");
            ollama_req_count_srv.fetch_add(1, Ordering::SeqCst);

            let resp_json = if idx == 0 {
                json!({
                    "message": {
                        "role": "assistant",
                        "content": json!({
                            "evaluations": [{
                                "photoId": dsc_id_srv,
                                "aestheticScore": 8.8,
                                "focusSubjectOk": true,
                                "suggestedPick": "pick",
                                "suggestedRating": 5,
                                "hasFaces": false,
                                "faceCount": 0,
                                "eyesClosed": false,
                                "smileQuality": "none",
                                "gazeDirection": "none",
                                "headAngle": "none",
                                "framingNotes": "Rich color gradient",
                                "rationale": "Sharp technical test chart",
                                "tags": ["sharp focus", "local ollama"]
                            }]
                        }).to_string()
                    }
                })
            } else {
                json!({
                    "message": {
                        "role": "assistant",
                        "content": json!({
                            "moods": [
                                {
                                    "id": "warm-editorial",
                                    "name": "Warm Editorial",
                                    "description": "Warm skin tones and gentle highlight roll-off.",
                                    "recipe": {
                                        "presetName": "Warm Editorial",
                                        "exposure": 0.30,
                                        "contrast": 16.0,
                                        "highlights": -22.0,
                                        "shadows": 20.0,
                                        "whites": 8.0,
                                        "blacks": -6.0,
                                        "temp": 14.0,
                                        "tint": -4.0,
                                        "vibrance": 14.0,
                                        "saturation": -4.0,
                                        "toneCurve": {
                                            "rgb": [
                                                {"x": 0.0, "y": 0.02},
                                                {"x": 0.5, "y": 0.54},
                                                {"x": 1.0, "y": 0.98}
                                            ]
                                        },
                                        "hsl": {
                                            "orange": {"hue": -5.0, "saturation": 10.0, "luminance": 6.0},
                                            "blue": {"hue": 8.0, "saturation": -10.0, "luminance": -4.0}
                                        },
                                        "colorGrading": {
                                            "shadows": {"hue": 215.0, "saturation": 16.0, "luminance": -3.0},
                                            "highlights": {"hue": 42.0, "saturation": 14.0, "luminance": 2.0},
                                            "blending": 60.0,
                                            "balance": 8.0
                                        },
                                        "vignette": {"amount": -15.0, "midpoint": 50.0, "feather": 65.0},
                                        "grain": {"amount": 12.0, "size": 28.0, "roughness": 50.0}
                                    }
                                },
                                {
                                    "id": "crisp-daylight",
                                    "name": "Crisp Daylight",
                                    "description": "Clean neutral daylight whites.",
                                    "recipe": {"exposure": 0.15, "contrast": 18.0}
                                },
                                {
                                    "id": "silver-mono",
                                    "name": "Silver Monochrome",
                                    "description": "Classic B&W contrast.",
                                    "recipe": {"saturation": -100.0, "contrast": 26.0}
                                }
                            ]
                        }).to_string()
                    }
                })
            };

            let resp_str = resp_json.to_string();
            let http = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                resp_str.len(),
                resp_str
            );
            stream.write_all(http.as_bytes()).unwrap();
        }
    });

    // Configure Gemini model first, then switch to Ollama without clobbering Gemini model
    save_ai_settings_impl(
        &state,
        UpdateAiSettingsInput {
            provider: Some("gemini".to_string()),
            model: Some("gemini-2.5-pro".to_string()),
            ..Default::default()
        },
    )
    .unwrap();

    let ollama_settings = save_ai_settings_impl(
        &state,
        UpdateAiSettingsInput {
            provider: Some("ollama".to_string()),
            model: Some("qwen2.5vl:7b".to_string()),
            ollama_endpoint: Some(format!("http://127.0.0.1:{ollama_port}")),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(ollama_settings.provider, "ollama");
    assert_eq!(ollama_settings.model, "qwen2.5vl:7b");
    assert_eq!(ollama_settings.ollama_model, "qwen2.5vl:7b");

    // Run Ollama AI culling on DSC0001 (works with zero Gemini API key!)
    let ollama_cull_report = run_ai_culling_impl(
        &state,
        RunAiCullingRequest {
            photo_ids: Some(vec![dsc_id.clone()]),
            burst_group_id: None,
            intent_prompt: None,
            skip_already_evaluated: Some(false),
            auto_apply_suggestions: Some(false),
        },
    )
    .unwrap();
    assert_eq!(ollama_cull_report.provider_id, "ollama");
    assert_eq!(ollama_cull_report.model_id, "qwen2.5vl:7b");
    assert_eq!(ollama_cull_report.evaluated_count, 1);

    // Propose moods via local Ollama TcpListener
    let moods_res = propose_moods_impl(
        &state,
        ProposeMoodsRequest {
            photo_id: dsc_id.clone(),
            mood_prompt: None,
            force_refresh: Some(false),
        },
    )
    .unwrap();
    assert_eq!(moods_res.provider_id, "ollama");
    assert!((3..=4).contains(&moods_res.moods.len()));

    // Second unforced call must serve from SQLite v3 cache (no extra HTTP call!)
    let cached_moods = propose_moods_impl(
        &state,
        ProposeMoodsRequest {
            photo_id: dsc_id.clone(),
            mood_prompt: None,
            force_refresh: Some(false),
        },
    )
    .unwrap();
    assert_eq!(cached_moods.moods.len(), moods_res.moods.len());
    assert_eq!(ollama_req_count.load(Ordering::SeqCst), 2);
    server_handle.join().unwrap();

    // Switch back to Gemini and verify neither model was clobbered
    let switched_back = save_ai_settings_impl(
        &state,
        UpdateAiSettingsInput {
            provider: Some("gemini".to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(switched_back.provider, "gemini");
    assert_eq!(switched_back.model, "gemini-2.5-pro");
    assert_eq!(switched_back.ollama_model, "qwen2.5vl:7b");

    // Apply mood #1, tweak sliders + crop, save EditRecipe, then reopen DB to verify lossless persistence
    let mut edited_recipe = moods_res.moods[0].recipe.clone();
    edited_recipe.exposure = 0.55;
    edited_recipe.contrast = 16.0;
    edited_recipe.temp = 18.0;
    edited_recipe.hsl.orange = HslBand {
        hue: -4.0,
        saturation: 10.0,
        luminance: 4.0,
    };
    edited_recipe.tone_curve.red = vec![
        CurvePoint { x: 0.0, y: 0.01 },
        CurvePoint { x: 0.5, y: 0.53 },
        CurvePoint { x: 1.0, y: 0.99 },
    ];
    edited_recipe.color_grading.midtones = ColorWheel {
        hue: 35.0,
        saturation: 14.0,
        luminance: 3.0,
    };
    edited_recipe.crop = CropSettings {
        top: 0.0,
        left: 0.5,
        bottom: 1.0,
        right: 1.0,
        angle: 0.0,
        aspect_ratio: Some("3:4".to_string()),
    };

    let saved_item = save_edit_recipe_impl(
        &state,
        SaveEditRecipeInput {
            photo_id: dsc_id.clone(),
            recipe: edited_recipe.clone(),
        },
    )
    .unwrap();
    assert_eq!(saved_item.edit_recipe.as_ref(), Some(&edited_recipe.sanitized()));

    // Reopen SQLite DB from disk and verify EditRecipe + mood proposals persisted losslessly
    drop(state);
    drop(gemini_state);
    let reopened_repo = CatalogRepository::open(&db_path).unwrap();
    let reopened_state = AppState::new(
        reopened_repo,
        cache_root.clone(),
        Arc::new(MissingCodecHeicDecoder),
    );
    let reopened_catalog = get_catalog_impl(&reopened_state, None).unwrap();
    let reopened_dsc = reopened_catalog
        .photos
        .iter()
        .find(|p| p.asset.id == dsc_id)
        .unwrap();
    assert_eq!(
        reopened_dsc.edit_recipe.as_ref(),
        Some(&edited_recipe.sanitized())
    );
    assert_eq!(
        reopened_dsc.mood_proposals.as_ref().map(|m| m.len()),
        Some(3)
    );
    let reloaded_settings = get_ai_settings_impl(&reopened_state).unwrap();
    assert_eq!(reloaded_settings.provider, "gemini");
    assert_eq!(reloaded_settings.model, "gemini-2.5-pro");
    assert_eq!(reloaded_settings.ollama_model, "qwen2.5vl:7b");

    // Look Sync across burst with normalize_exposure: true and include_crop: false
    let mut burst_source_recipe = EditRecipe::default();
    burst_source_recipe.preset_name = Some("Burst Look".to_string());
    burst_source_recipe.exposure = 0.25;
    burst_source_recipe.contrast = 16.0;
    burst_source_recipe.temp = 12.0;
    burst_source_recipe.crop = CropSettings {
        top: 0.1,
        left: 0.1,
        bottom: 0.9,
        right: 0.9,
        angle: 2.0,
        aspect_ratio: Some("1:1".to_string()),
    };
    save_edit_recipe_impl(
        &reopened_state,
        SaveEditRecipeInput {
            photo_id: b2_id.clone(),
            recipe: burst_source_recipe.clone(),
        },
    )
    .unwrap();

    // Give b1 a pre-existing custom crop that must be preserved when include_crop == false
    let b1_custom_crop = CropSettings {
        top: 0.05,
        left: 0.2,
        bottom: 0.95,
        right: 0.8,
        angle: -1.0,
        aspect_ratio: Some("4:5".to_string()),
    };
    let mut b1_initial = EditRecipe::default();
    b1_initial.crop = b1_custom_crop.clone();
    save_edit_recipe_impl(
        &reopened_state,
        SaveEditRecipeInput {
            photo_id: b1_id.clone(),
            recipe: b1_initial,
        },
    )
    .unwrap();

    let sync_report = sync_look_impl(
        &reopened_state,
        SyncLookRequest {
            source_photo_id: b2_id.clone(),
            target_photo_ids: None,
            burst_group_id: Some(burst_id.clone()),
            normalize_exposure: true,
            include_crop: false,
        },
    )
    .unwrap();
    assert_eq!(sync_report.updated_count, 2);
    assert!(!sync_report.target_photo_ids.contains(&b2_id));

    let after_sync = get_catalog_impl(&reopened_state, None).unwrap();
    let get_recipe = |id: &str| -> EditRecipe {
        after_sync
            .photos
            .iter()
            .find(|p| p.asset.id == id)
            .unwrap()
            .edit_recipe
            .clone()
            .unwrap()
    };
    let r_b2 = get_recipe(&b2_id);
    let r_b1 = get_recipe(&b1_id);
    let r_b3 = get_recipe(&b3_id);

    assert_eq!(r_b2, burst_source_recipe.sanitized());
    assert_eq!(r_b1.contrast, 16.0);
    assert_eq!(r_b1.temp, 12.0);
    assert_eq!(r_b1.crop, b1_custom_crop);
    assert!(
        r_b1.exposure > 1.0,
        "darker frame BURST_001 should get positive EV, got {}",
        r_b1.exposure
    );
    assert!(
        r_b3.exposure < -0.5,
        "brighter frame BURST_003 should get negative EV, got {}",
        r_b3.exposure
    );

    // Sync with include_crop: true overwrites target crops
    sync_look_impl(
        &reopened_state,
        SyncLookRequest {
            source_photo_id: b2_id.clone(),
            target_photo_ids: Some(vec![b1_id.clone()]),
            burst_group_id: None,
            normalize_exposure: false,
            include_crop: true,
        },
    )
    .unwrap();
    let after_crop_sync = get_catalog_impl(&reopened_state, None).unwrap();
    let b1_after_crop_sync = after_crop_sync
        .photos
        .iter()
        .find(|p| p.asset.id == b1_id)
        .unwrap()
        .edit_recipe
        .as_ref()
        .unwrap();
    assert_eq!(b1_after_crop_sync.crop, burst_source_recipe.crop);
    assert!((b1_after_crop_sync.exposure - burst_source_recipe.exposure).abs() < 1e-5);

    // Pro Handoff 1: XMP Export (sidecars for .ARW/.HEIC + mock exiftool embedded hook for .DNG/.JPG + fallback)
    let mock_embedder = MockExifToolEmbedder::new(true);
    let xmp_embedded_report = export_xmp_batch_with_embedder(
        &reopened_state.repo,
        &ExportXmpRequest {
            photo_ids: Some(vec![
                dsc_id.clone(),
                s25_dng_jpg_id.clone(),
                b2_id.clone(),
                s25_heic_solo_id.clone(),
            ]),
            only_rated_or_flagged: false,
        },
        &mock_embedder,
    )
    .unwrap();
    assert_eq!(xmp_embedded_report.exported_count, 4);
    assert_eq!(xmp_embedded_report.sidecar_count, 2); // DSC0001.ARW + S25_SOLO.HEIC
    assert_eq!(xmp_embedded_report.embedded_count, 2); // S25_0001.DNG + BURST_002.JPG
    assert!(xmp_embedded_report.errors.is_empty());

    let dsc_xmp_path = shoot_dir.path().join("DSC0001.xmp");
    assert!(dsc_xmp_path.exists());
    let dsc_xmp_xml = fs::read_to_string(&dsc_xmp_path).unwrap();
    assert!(dsc_xmp_xml.contains("xmp:Rating=\"5\""));
    assert!(dsc_xmp_xml.contains("xmp:Label=\"Green\""));
    assert!(dsc_xmp_xml.contains("crs:Exposure2012=\"0.55\""));
    assert!(dsc_xmp_xml.contains("crs:HueAdjustmentOrange=\"-4\""));
    assert!(dsc_xmp_xml.contains("crs:ColorGradeMidtoneHue=\"35\""));
    assert!(dsc_xmp_xml.contains("crs:PostCropVignetteAmount=\"-15\""));
    assert!(dsc_xmp_xml.contains("crs:GrainAmount=\"12\""));
    assert!(dsc_xmp_xml.contains("crs:HasCrop=\"True\""));
    assert!(dsc_xmp_xml.contains("<crs:ToneCurvePV2012>"));
    assert!(dsc_xmp_xml.contains("<crs:ToneCurvePV2012Red>"));

    let embed_calls = mock_embedder.embedded_calls.lock().unwrap();
    assert_eq!(embed_calls.len(), 2);
    assert!(embed_calls
        .iter()
        .any(|(p, xml)| p.ends_with("S25_0001.DNG") && xml.contains("xmp:Label=\"Blue\"")));
    assert!(embed_calls
        .iter()
        .any(|(p, xml)| p.ends_with("BURST_002.JPG") && xml.contains("crs:HasSettings=\"True\"")));

    // Also run export_xmp_impl (uses real ExifToolXmpEmbedder; gracefully falls back to sidecars when exiftool is absent)
    let fallback_report = export_xmp_impl(
        &reopened_state,
        ExportXmpRequest {
            photo_ids: Some(vec![s25_dng_jpg_id.clone()]),
            only_rated_or_flagged: false,
        },
    )
    .unwrap();
    assert_eq!(fallback_report.exported_count, 1);
    assert!(fallback_report.errors.is_empty());

    // Pro Handoff 2: DaVinci Resolve .cube 3D LUT + Stage B 16-bit TIFF numerical parity check
    let export_dir = app_dir.path().join("pro_exports");
    let lut_path = export_dir.join("DSC0001_look.cube");
    let lut_report = export_cube_lut_impl(
        &reopened_state,
        ExportLutRequest {
            photo_id: dsc_id.clone(),
            output_path: Some(lut_path.to_string_lossy().to_string()),
            title: Some("Sony E2E Grade".to_string()),
        },
    )
    .unwrap();
    assert_eq!(lut_report.grid_size, 33);
    assert!(lut_path.exists());
    let parsed_lut = ParsedCubeLut::parse(&fs::read_to_string(&lut_path).unwrap());
    assert_eq!(parsed_lut.size, 33);
    assert_eq!(parsed_lut.entries.len(), 35_937);

    let tiff_report = export_tiff16_impl(
        &reopened_state,
        ExportTiffRequest {
            photo_ids: vec![dsc_id.clone()],
            output_dir: Some(export_dir.to_string_lossy().to_string()),
        },
    )
    .unwrap();
    assert_eq!(tiff_report.exported_count, 1);
    assert!(tiff_report.errors.is_empty());

    let tiff_path = export_dir.join("DSC0001_base16.tif");
    assert!(tiff_path.exists());
    let tiff_bytes = fs::read(&tiff_path).unwrap();
    let (tw, th, tiff_pixels) = read_tiff16_rgb_pixels(&tiff_bytes);
    // Stage A crop is NOT applied to 16-bit TIFF -> full 64x48 dimensions preserved
    assert_eq!((tw, th), (64, 48));

    // Verify numerical parity: (Stage B TIFF16 -> trilinear .cube LUT) vs direct (Stage B -> Stage C)
    // Decode the exact JPEG source that decode_fullres_source_rgb used for DSC0001.JPG
    let src_img = image::load_from_memory(&sony_jpg).unwrap().to_rgb8();
    let clean_recipe = edited_recipe.sanitized();
    let curve_luts = ToneCurveLuts::from_tone_curve(&clean_recipe.tone_curve);

    let mut total_abs_err = 0.0_f32;
    let mut max_err = 0.0_f32;
    let mut sample_count = 0usize;

    for (idx, src_px) in src_img.pixels().enumerate() {
        let srgb = [
            src_px.0[0] as f32 / 255.0,
            src_px.0[1] as f32 / 255.0,
            src_px.0[2] as f32 / 255.0,
        ];
        let direct_b = apply_stage_b_pixel(srgb, &clean_recipe);
        let direct_bc = apply_stage_c_pixel(direct_b, &clean_recipe, &curve_luts);

        let tiff_px = tiff_pixels[idx];
        let tiff_norm = [
            tiff_px[0] as f32 / 65535.0,
            tiff_px[1] as f32 / 65535.0,
            tiff_px[2] as f32 / 65535.0,
        ];
        let via_tiff_lut = parsed_lut.sample_trilinear(tiff_norm);

        for ch in 0..3 {
            let err = (direct_bc[ch] - via_tiff_lut[ch]).abs();
            total_abs_err += err;
            max_err = max_err.max(err);
            sample_count += 1;
        }
    }
    let mae = total_abs_err / sample_count as f32;
    assert!(
        mae < 0.005,
        "TIFF16 + .cube LUT parity MAE {mae:.6} exceeded 0.005"
    );
    assert!(
        max_err < 0.015,
        "TIFF16 + .cube LUT parity MaxErr {max_err:.6} exceeded 0.015"
    );

    // Pro Handoff 3: Direct Batch JPEG Export (Stages A-D)
    let jpeg_out_dir = app_dir.path().join("batch_jpegs");
    let jpeg_report = batch_export_jpeg_impl(
        &reopened_state,
        BatchExportJpegRequest {
            photo_ids: Some(vec![dsc_id.clone(), s25_dng_jpg_id.clone()]),
            output_dir: jpeg_out_dir.to_string_lossy().to_string(),
            quality: Some(94),
            max_edge: None,
        },
    )
    .unwrap();
    assert_eq!(jpeg_report.exported_count, 2);
    assert_eq!(jpeg_report.skipped_count, 0);
    assert!(jpeg_report.errors.is_empty());

    let exported_dsc_jpg = jpeg_out_dir.join("DSC0001.jpg");
    assert!(exported_dsc_jpg.exists());
    let decoded_dsc = image::open(&exported_dsc_jpg).unwrap().to_rgb8();
    // DSC0001 was 64x48 and cropped to right half [0.5..1.0, 0.0..1.0] -> 32x48!
    assert_eq!(decoded_dsc.dimensions(), (32, 48));
    let px = decoded_dsc.get_pixel(16, 24).0;
    assert!(
        px[2] > 100 && px[0] > 100,
        "expected graded bright right-half crop pixel, got {px:?}"
    );
}
