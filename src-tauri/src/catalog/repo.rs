use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::str::FromStr;
use std::sync::{Mutex, MutexGuard};

use rusqlite::types::Value;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension, Row};

use crate::catalog::schema::{configure_connection, run_migrations};
use crate::edit_recipe::EditRecipe;
use crate::error::TriageError;
use crate::models::{
    now_epoch_ms, AiEvaluationResult, AiMoodProposal, AiMoodResponse, AiTokenUsage,
    AiUsageSummary, AnalysisResult, BurstGroup, CaptureFormat, CatalogSnapshot, ColorLabel,
    ExportXmpRequest, FilterQuery, GazeDirection, HeadAngle, PairStatus, PhotoAsset, PhotoItem,
    PickFlag, PreviewStatus, SmileQuality, SortDirection, SortField, UpdateCullingInput,
};

const SETTING_AI_USAGE_TOTALS: &str = "ai.usage_totals";

const PHOTO_SELECT_COLUMNS: &str = "
    p.id, p.stem_key, p.file_name, p.primary_path, p.raw_path, p.raster_path,
    p.raw_format, p.raster_format, p.pair_status, p.camera_make, p.camera_model,
    p.capture_time_ms, p.capture_time_iso, p.width, p.height, p.orientation,
    p.iso, p.shutter_speed, p.aperture, p.focal_length_mm,
    p.thumb_path, p.preview_path, p.preview_status, p.preview_note,
    p.pick_flag, p.rating, p.color_label, p.xmp_synced_at_ms,
    p.file_size_bytes, p.modified_time_ms, p.imported_at_ms
";

const ANALYSIS_SELECT_COLUMNS: &str = "
    a.photo_id, a.phash_hex, a.sharpness_score, a.laplacian_variance,
    a.tenengrad_score, a.highlight_clipping_pct, a.shadow_clipping_pct,
    a.burst_group_id, a.burst_rank, a.is_burst_representative, a.analyzed_at_ms
";

const AI_SELECT_COLUMNS: &str = "
    ai.photo_id, ai.provider_id, ai.model_id, ai.aesthetic_score,
    ai.focus_subject_ok, ai.suggested_pick, ai.suggested_rating,
    ai.has_faces, ai.face_count, ai.eyes_closed, ai.smile_quality,
    ai.gaze_direction, ai.head_angle, ai.framing_notes, ai.rationale,
    ai.tags_json, ai.burst_ai_rank, ai.evaluated_at_ms
";

const EDIT_SELECT_COLUMNS: &str = "
    e.photo_id, e.recipe_json
";

const MOOD_SELECT_COLUMNS: &str = "
    m.photo_id, m.moods_json
";

pub struct CatalogRepository {
    conn: Mutex<Connection>,
}

impl CatalogRepository {
    pub fn open(db_path: &Path) -> Result<Self, TriageError> {
        if let Some(parent) = db_path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let mut conn = Connection::open(db_path)?;
        configure_connection(&conn, true)?;
        run_migrations(&mut conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub fn open_in_memory() -> Result<Self, TriageError> {
        let mut conn = Connection::open_in_memory()?;
        configure_connection(&conn, false)?;
        run_migrations(&mut conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn lock_conn(&self) -> Result<MutexGuard<'_, Connection>, TriageError> {
        self.conn
            .lock()
            .map_err(|_| TriageError::Internal("Catalog database mutex poisoned".to_string()))
    }

    /// Upsert photo assets by `stem_key`, preserving existing user culling state
    /// (`pick_flag`, `rating`, `color_label`, `xmp_synced_at_ms`) on conflict.
    pub fn upsert_assets(&self, assets: &[PhotoAsset]) -> Result<(), TriageError> {
        if assets.is_empty() {
            return Ok(());
        }
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction()?;

        {
            let mut stmt = tx.prepare(
                "INSERT INTO photo_assets (
                    id, stem_key, file_name, primary_path, raw_path, raster_path,
                    raw_format, raster_format, pair_status, camera_make, camera_model,
                    capture_time_ms, capture_time_iso, width, height, orientation,
                    iso, shutter_speed, aperture, focal_length_mm,
                    thumb_path, preview_path, preview_status, preview_note,
                    pick_flag, rating, color_label, xmp_synced_at_ms,
                    file_size_bytes, modified_time_ms, imported_at_ms
                ) VALUES (
                    ?1, ?2, ?3, ?4, ?5, ?6,
                    ?7, ?8, ?9, ?10, ?11,
                    ?12, ?13, ?14, ?15, ?16,
                    ?17, ?18, ?19, ?20,
                    ?21, ?22, ?23, ?24,
                    ?25, ?26, ?27, ?28,
                    ?29, ?30, ?31
                )
                ON CONFLICT(stem_key) DO UPDATE SET
                    file_name = excluded.file_name,
                    primary_path = excluded.primary_path,
                    raw_path = excluded.raw_path,
                    raster_path = excluded.raster_path,
                    raw_format = excluded.raw_format,
                    raster_format = excluded.raster_format,
                    pair_status = excluded.pair_status,
                    camera_make = excluded.camera_make,
                    camera_model = excluded.camera_model,
                    capture_time_ms = excluded.capture_time_ms,
                    capture_time_iso = excluded.capture_time_iso,
                    width = excluded.width,
                    height = excluded.height,
                    orientation = excluded.orientation,
                    iso = excluded.iso,
                    shutter_speed = excluded.shutter_speed,
                    aperture = excluded.aperture,
                    focal_length_mm = excluded.focal_length_mm,
                    thumb_path = excluded.thumb_path,
                    preview_path = excluded.preview_path,
                    preview_status = excluded.preview_status,
                    preview_note = excluded.preview_note,
                    file_size_bytes = excluded.file_size_bytes,
                    modified_time_ms = excluded.modified_time_ms,
                    imported_at_ms = excluded.imported_at_ms",
            )?;

            for asset in assets {
                if asset.rating > 5 {
                    return Err(TriageError::InvalidInput(format!(
                        "rating {} out of range 0..=5 for photo {}",
                        asset.rating, asset.id
                    )));
                }
                stmt.execute(params![
                    asset.id,
                    asset.stem_key,
                    asset.file_name,
                    asset.primary_path,
                    asset.raw_path,
                    asset.raster_path,
                    asset.raw_format.map(|f| f.as_str()),
                    asset.raster_format.map(|f| f.as_str()),
                    asset.pair_status.as_str(),
                    asset.camera_make,
                    asset.camera_model,
                    asset.capture_time_ms,
                    asset.capture_time_iso,
                    asset.width.map(i64::from),
                    asset.height.map(i64::from),
                    i64::from(asset.orientation),
                    asset.iso.map(i64::from),
                    asset.shutter_speed,
                    asset.aperture,
                    asset.focal_length_mm,
                    asset.thumb_path,
                    asset.preview_path,
                    asset.preview_status.as_str(),
                    asset.preview_note,
                    asset.pick_flag.as_str(),
                    i64::from(asset.rating),
                    asset.color_label.as_str(),
                    asset.xmp_synced_at_ms,
                    asset.file_size_bytes as i64,
                    asset.modified_time_ms,
                    asset.imported_at_ms,
                ])?;
            }
        }

        tx.commit()?;
        Ok(())
    }

    pub fn upsert_analyses(&self, analyses: &[AnalysisResult]) -> Result<(), TriageError> {
        if analyses.is_empty() {
            return Ok(());
        }
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction()?;

        {
            let mut stmt = tx.prepare(
                "INSERT INTO analysis_results (
                    photo_id, phash_hex, sharpness_score, laplacian_variance,
                    tenengrad_score, highlight_clipping_pct, shadow_clipping_pct,
                    burst_group_id, burst_rank, is_burst_representative, analyzed_at_ms
                ) VALUES (
                    ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11
                )
                ON CONFLICT(photo_id) DO UPDATE SET
                    phash_hex = excluded.phash_hex,
                    sharpness_score = excluded.sharpness_score,
                    laplacian_variance = excluded.laplacian_variance,
                    tenengrad_score = excluded.tenengrad_score,
                    highlight_clipping_pct = excluded.highlight_clipping_pct,
                    shadow_clipping_pct = excluded.shadow_clipping_pct,
                    burst_group_id = excluded.burst_group_id,
                    burst_rank = excluded.burst_rank,
                    is_burst_representative = excluded.is_burst_representative,
                    analyzed_at_ms = excluded.analyzed_at_ms",
            )?;

            for item in analyses {
                stmt.execute(params![
                    item.photo_id,
                    item.phash_hex,
                    item.sharpness_score,
                    item.laplacian_variance,
                    item.tenengrad_score,
                    item.highlight_clipping_pct,
                    item.shadow_clipping_pct,
                    item.burst_group_id,
                    item.burst_rank.map(i64::from),
                    if item.is_burst_representative { 1i64 } else { 0i64 },
                    item.analyzed_at_ms,
                ])?;
            }
        }

        tx.commit()?;
        Ok(())
    }

    /// Atomically replace burst group assignments across the catalog:
    /// 1. Clear stale burst fields on `analysis_results`
    /// 2. Upsert the new `burst_groups`
    /// 3. Apply `member_assignments` `(photo_id, burst_group_id, burst_rank, is_burst_representative)`
    /// 4. Prune orphaned/stale `burst_groups` rows
    pub fn replace_burst_groups(
        &self,
        groups: &[BurstGroup],
        member_assignments: &[(String, Option<String>, Option<u32>, bool)],
    ) -> Result<(), TriageError> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction()?;

        tx.execute(
            "UPDATE analysis_results
             SET burst_group_id = NULL, burst_rank = NULL, is_burst_representative = 0",
            [],
        )?;

        let created_at = now_epoch_ms();
        {
            let mut group_stmt = tx.prepare(
                "INSERT INTO burst_groups (
                    id, representative_photo_id, start_time_ms, end_time_ms,
                    photo_count, best_sharpness_photo_id, created_at_ms
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                ON CONFLICT(id) DO UPDATE SET
                    representative_photo_id = excluded.representative_photo_id,
                    start_time_ms = excluded.start_time_ms,
                    end_time_ms = excluded.end_time_ms,
                    photo_count = excluded.photo_count,
                    best_sharpness_photo_id = excluded.best_sharpness_photo_id",
            )?;

            for group in groups {
                group_stmt.execute(params![
                    group.id,
                    group.representative_photo_id,
                    group.start_time_ms,
                    group.end_time_ms,
                    group.count as i64,
                    group.best_sharpness_photo_id,
                    created_at,
                ])?;
            }
        }

        {
            let mut assign_stmt = tx.prepare(
                "UPDATE analysis_results
                 SET burst_group_id = ?2,
                     burst_rank = ?3,
                     is_burst_representative = ?4
                 WHERE photo_id = ?1",
            )?;

            for (photo_id, group_id, rank, is_rep) in member_assignments {
                assign_stmt.execute(params![
                    photo_id,
                    group_id,
                    rank.map(i64::from),
                    if *is_rep { 1i64 } else { 0i64 },
                ])?;
            }
        }

        tx.execute(
            "DELETE FROM burst_groups
             WHERE NOT EXISTS (
                 SELECT 1 FROM analysis_results a
                 WHERE a.burst_group_id = burst_groups.id
             )",
            [],
        )?;

        tx.commit()?;
        Ok(())
    }

    pub fn list_all_assets(&self) -> Result<Vec<PhotoAsset>, TriageError> {
        let conn = self.lock_conn()?;
        let sql = format!(
            "SELECT {PHOTO_SELECT_COLUMNS}
             FROM photo_assets p
             ORDER BY p.capture_time_ms ASC NULLS LAST, p.file_name ASC, p.id ASC"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map([], map_photo_asset_row)?;
        let mut assets = Vec::new();
        for row in rows {
            assets.push(row?);
        }
        Ok(assets)
    }

    pub fn list_all_items(&self) -> Result<Vec<PhotoItem>, TriageError> {
        let conn = self.lock_conn()?;
        let sql = format!(
            "SELECT {PHOTO_SELECT_COLUMNS}, {ANALYSIS_SELECT_COLUMNS}, {AI_SELECT_COLUMNS}, {EDIT_SELECT_COLUMNS}, {MOOD_SELECT_COLUMNS}
             FROM photo_assets p
             LEFT JOIN analysis_results a ON a.photo_id = p.id
             LEFT JOIN ai_evaluations ai ON ai.photo_id = p.id
             LEFT JOIN photo_edits e ON e.photo_id = p.id
             LEFT JOIN ai_mood_proposals m ON m.photo_id = p.id
             ORDER BY p.capture_time_ms ASC NULLS LAST, p.file_name ASC, p.id ASC"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map([], map_photo_item_row)?;
        let mut items = Vec::new();
        for row in rows {
            items.push(row?);
        }
        Ok(items)
    }

    pub fn upsert_ai_evaluations(&self, evaluations: &[AiEvaluationResult]) -> Result<(), TriageError> {
        if evaluations.is_empty() {
            return Ok(());
        }
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction()?;

        {
            let mut stmt = tx.prepare(
                "INSERT INTO ai_evaluations (
                    photo_id, provider_id, model_id, aesthetic_score, focus_subject_ok,
                    suggested_pick, suggested_rating, has_faces, face_count, eyes_closed,
                    smile_quality, gaze_direction, head_angle, framing_notes, rationale,
                    tags_json, burst_ai_rank, evaluated_at_ms
                ) VALUES (
                    ?1, ?2, ?3, ?4, ?5,
                    ?6, ?7, ?8, ?9, ?10,
                    ?11, ?12, ?13, ?14, ?15,
                    ?16, ?17, ?18
                )
                ON CONFLICT(photo_id) DO UPDATE SET
                    provider_id = excluded.provider_id,
                    model_id = excluded.model_id,
                    aesthetic_score = excluded.aesthetic_score,
                    focus_subject_ok = excluded.focus_subject_ok,
                    suggested_pick = excluded.suggested_pick,
                    suggested_rating = excluded.suggested_rating,
                    has_faces = excluded.has_faces,
                    face_count = excluded.face_count,
                    eyes_closed = excluded.eyes_closed,
                    smile_quality = excluded.smile_quality,
                    gaze_direction = excluded.gaze_direction,
                    head_angle = excluded.head_angle,
                    framing_notes = excluded.framing_notes,
                    rationale = excluded.rationale,
                    tags_json = excluded.tags_json,
                    burst_ai_rank = excluded.burst_ai_rank,
                    evaluated_at_ms = excluded.evaluated_at_ms",
            )?;

            for eval in evaluations {
                let rating = eval.suggested_rating.min(5);
                let tags_json = serde_json::to_string(&eval.tags)?;
                stmt.execute(params![
                    eval.photo_id,
                    eval.provider_id,
                    eval.model_id,
                    f64::from(eval.aesthetic_score.clamp(0.0, 10.0)),
                    if eval.focus_subject_ok { 1i64 } else { 0i64 },
                    eval.suggested_pick.as_str(),
                    i64::from(rating),
                    if eval.has_faces { 1i64 } else { 0i64 },
                    i64::from(eval.face_count),
                    if eval.eyes_closed { 1i64 } else { 0i64 },
                    eval.smile_quality.as_str(),
                    eval.gaze_direction.as_str(),
                    eval.head_angle.as_str(),
                    eval.framing_notes,
                    eval.rationale,
                    tags_json,
                    eval.burst_ai_rank.map(i64::from),
                    eval.evaluated_at_ms,
                ])?;
            }
        }

        tx.commit()?;
        Ok(())
    }

    pub fn get_setting(&self, key: &str) -> Result<Option<String>, TriageError> {
        let conn = self.lock_conn()?;
        let val = conn
            .query_row(
                "SELECT value FROM app_settings WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()?;
        Ok(val)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), TriageError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO app_settings (key, value, updated_at_ms)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET
                value = excluded.value,
                updated_at_ms = excluded.updated_at_ms",
            params![key, value, now_epoch_ms()],
        )?;
        Ok(())
    }

    pub fn delete_setting(&self, key: &str) -> Result<(), TriageError> {
        let conn = self.lock_conn()?;
        conn.execute("DELETE FROM app_settings WHERE key = ?1", params![key])?;
        Ok(())
    }

    pub fn get_ai_usage(&self) -> Result<AiUsageSummary, TriageError> {
        let conn = self.lock_conn()?;
        let raw: Option<String> = conn
            .query_row(
                "SELECT value FROM app_settings WHERE key = ?1",
                params![SETTING_AI_USAGE_TOTALS],
                |row| row.get(0),
            )
            .optional()?;
        Ok(raw
            .and_then(|s| serde_json::from_str::<AiUsageSummary>(&s).ok())
            .unwrap_or_default())
    }

    pub fn record_ai_usage(
        &self,
        requests_delta: u64,
        photos_delta: u64,
        moods_delta: u64,
        usage_delta: AiTokenUsage,
        cost_delta_usd: f64,
    ) -> Result<AiUsageSummary, TriageError> {
        let conn = self.lock_conn()?;
        let raw: Option<String> = conn
            .query_row(
                "SELECT value FROM app_settings WHERE key = ?1",
                params![SETTING_AI_USAGE_TOTALS],
                |row| row.get(0),
            )
            .optional()?;
        let mut current = raw
            .and_then(|s| serde_json::from_str::<AiUsageSummary>(&s).ok())
            .unwrap_or_default();

        current.total_requests = current.total_requests.saturating_add(requests_delta);
        current.total_photos_evaluated = current
            .total_photos_evaluated
            .saturating_add(photos_delta);
        current.total_mood_proposals = current.total_mood_proposals.saturating_add(moods_delta);
        current.input_tokens = current.input_tokens.saturating_add(usage_delta.input_tokens);
        current.output_tokens = current
            .output_tokens
            .saturating_add(usage_delta.output_tokens);
        current.total_tokens = current.total_tokens.saturating_add(usage_delta.total_tokens);
        if cost_delta_usd.is_finite() && cost_delta_usd > 0.0 {
            current.estimated_cost_usd += cost_delta_usd;
        }
        let now = now_epoch_ms();
        current.last_updated_at_ms = Some(now);

        let serialized = serde_json::to_string(&current)?;
        conn.execute(
            "INSERT INTO app_settings (key, value, updated_at_ms)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET
                value = excluded.value,
                updated_at_ms = excluded.updated_at_ms",
            params![SETTING_AI_USAGE_TOTALS, serialized, now],
        )?;
        Ok(current)
    }

    pub fn reset_ai_usage(&self) -> Result<AiUsageSummary, TriageError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "DELETE FROM app_settings WHERE key = ?1",
            params![SETTING_AI_USAGE_TOTALS],
        )?;
        Ok(AiUsageSummary::default())
    }

    pub fn query_catalog(&self, filter: Option<&FilterQuery>) -> Result<CatalogSnapshot, TriageError> {
        let conn = self.lock_conn()?;
        let effective = filter.cloned().unwrap_or_default();

        let mut where_clauses: Vec<String> = Vec::new();
        let mut bind_values: Vec<Value> = Vec::new();

        if let Some(pick_flags) = &effective.pick_flags {
            if !pick_flags.is_empty() {
                let placeholders = vec!["?"; pick_flags.len()].join(", ");
                where_clauses.push(format!("p.pick_flag IN ({placeholders})"));
                for flag in pick_flags {
                    bind_values.push(Value::Text(flag.as_str().to_string()));
                }
            }
        }

        if let Some(min_rating) = effective.min_rating {
            where_clauses.push("p.rating >= ?".to_string());
            bind_values.push(Value::Integer(i64::from(min_rating)));
        }

        if let Some(color_labels) = &effective.color_labels {
            if !color_labels.is_empty() {
                let placeholders = vec!["?"; color_labels.len()].join(", ");
                where_clauses.push(format!("p.color_label IN ({placeholders})"));
                for label in color_labels {
                    bind_values.push(Value::Text(label.as_str().to_string()));
                }
            }
        }

        if let Some(pair_statuses) = &effective.pair_statuses {
            if !pair_statuses.is_empty() {
                let placeholders = vec!["?"; pair_statuses.len()].join(", ");
                where_clauses.push(format!("p.pair_status IN ({placeholders})"));
                for status in pair_statuses {
                    bind_values.push(Value::Text(status.as_str().to_string()));
                }
            }
        }

        if let Some(search) = &effective.search_text {
            let trimmed = search.trim();
            if !trimmed.is_empty() {
                let pattern = format!("%{}%", escape_like_pattern(&trimmed.to_lowercase()));
                where_clauses.push(
                    "(LOWER(p.file_name) LIKE ? ESCAPE '\\'
                      OR LOWER(p.primary_path) LIKE ? ESCAPE '\\'
                      OR LOWER(COALESCE(p.camera_make, '')) LIKE ? ESCAPE '\\'
                      OR LOWER(COALESCE(p.camera_model, '')) LIKE ? ESCAPE '\\'
                      OR LOWER(COALESCE(ai.tags_json, '')) LIKE ? ESCAPE '\\'
                      OR LOWER(COALESCE(ai.rationale, '')) LIKE ? ESCAPE '\\'
                      OR LOWER(COALESCE(ai.framing_notes, '')) LIKE ? ESCAPE '\\'
                      OR LOWER(COALESCE(ai.smile_quality, '')) LIKE ? ESCAPE '\\'
                      OR LOWER(COALESCE(ai.head_angle, '')) LIKE ? ESCAPE '\\')"
                        .to_string(),
                );
                for _ in 0..9 {
                    bind_values.push(Value::Text(pattern.clone()));
                }
            }
        }

        if effective.only_burst_representatives == Some(true) {
            where_clauses.push(
                "(a.burst_group_id IS NULL OR a.is_burst_representative = 1)".to_string(),
            );
        }

        if effective.exclude_eyes_closed == Some(true) {
            where_clauses.push("(ai.photo_id IS NULL OR ai.eyes_closed = 0)".to_string());
        }

        if let Some(smiles) = &effective.smile_qualities {
            if !smiles.is_empty() {
                let placeholders = vec!["?"; smiles.len()].join(", ");
                where_clauses.push(format!("ai.smile_quality IN ({placeholders})"));
                for s in smiles {
                    bind_values.push(Value::Text(s.as_str().to_string()));
                }
            }
        }

        if let Some(angles) = &effective.head_angles {
            if !angles.is_empty() {
                let placeholders = vec!["?"; angles.len()].join(", ");
                where_clauses.push(format!("ai.head_angle IN ({placeholders})"));
                for a in angles {
                    bind_values.push(Value::Text(a.as_str().to_string()));
                }
            }
        }

        if let Some(gazes) = &effective.gaze_directions {
            if !gazes.is_empty() {
                let placeholders = vec!["?"; gazes.len()].join(", ");
                where_clauses.push(format!("ai.gaze_direction IN ({placeholders})"));
                for g in gazes {
                    bind_values.push(Value::Text(g.as_str().to_string()));
                }
            }
        }

        if effective.only_ai_evaluated == Some(true) {
            where_clauses.push("ai.photo_id IS NOT NULL".to_string());
        }

        if effective.only_ai_best_in_burst == Some(true) {
            where_clauses.push(
                "(a.burst_group_id IS NULL OR ai.burst_ai_rank = 1 OR (ai.burst_ai_rank IS NULL AND a.is_burst_representative = 1))"
                    .to_string(),
            );
        }

        if let Some(min_score) = effective.min_aesthetic_score {
            if min_score > 0.0 {
                where_clauses.push("ai.aesthetic_score >= ?".to_string());
                bind_values.push(Value::Real(f64::from(min_score)));
            }
        }

        let where_sql = if where_clauses.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", where_clauses.join(" AND "))
        };

        let dir_sql = match effective.sort_dir.unwrap_or_default() {
            SortDirection::Asc => "ASC",
            SortDirection::Desc => "DESC",
        };

        let primary_order = match effective.sort_by.unwrap_or_default() {
            SortField::CaptureTime => format!("p.capture_time_ms {dir_sql} NULLS LAST"),
            SortField::FileName => format!("LOWER(p.file_name) {dir_sql}, p.file_name {dir_sql}"),
            SortField::Sharpness => format!("a.sharpness_score {dir_sql} NULLS LAST"),
            SortField::Rating => format!("p.rating {dir_sql}"),
            SortField::AestheticScore => format!("ai.aesthetic_score {dir_sql} NULLS LAST"),
        };

        let sql = format!(
            "SELECT {PHOTO_SELECT_COLUMNS}, {ANALYSIS_SELECT_COLUMNS}, {AI_SELECT_COLUMNS}, {EDIT_SELECT_COLUMNS}, {MOOD_SELECT_COLUMNS}
             FROM photo_assets p
             LEFT JOIN analysis_results a ON a.photo_id = p.id
             LEFT JOIN ai_evaluations ai ON ai.photo_id = p.id
             LEFT JOIN photo_edits e ON e.photo_id = p.id
             LEFT JOIN ai_mood_proposals m ON m.photo_id = p.id
             {where_sql}
             ORDER BY {primary_order}, p.capture_time_ms ASC NULLS LAST, p.file_name ASC, p.id ASC"
        );

        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(bind_values), map_photo_item_row)?;
        let mut photos = Vec::new();
        for row in rows {
            photos.push(row?);
        }

        let burst_groups = load_burst_groups(&conn)?;

        Ok(CatalogSnapshot {
            photos,
            burst_groups,
        })
    }

    pub fn update_culling(&self, input: &UpdateCullingInput) -> Result<PhotoItem, TriageError> {
        if let Some(rating) = input.rating {
            if rating > 5 {
                return Err(TriageError::InvalidInput(format!(
                    "rating must be between 0 and 5, got {rating}"
                )));
            }
        }

        let conn = self.lock_conn()?;
        let exists: Option<String> = conn
            .query_row(
                "SELECT id FROM photo_assets WHERE id = ?1",
                params![input.photo_id],
                |row| row.get(0),
            )
            .optional()?;

        if exists.is_none() {
            return Err(TriageError::NotFound(format!(
                "photo asset not found: {}",
                input.photo_id
            )));
        }

        let mut sets: Vec<&'static str> = Vec::new();
        let mut bind_values: Vec<Value> = Vec::new();

        if let Some(flag) = input.pick_flag {
            sets.push("pick_flag = ?");
            bind_values.push(Value::Text(flag.as_str().to_string()));
        }
        if let Some(rating) = input.rating {
            sets.push("rating = ?");
            bind_values.push(Value::Integer(i64::from(rating)));
        }
        if let Some(label) = input.color_label {
            sets.push("color_label = ?");
            bind_values.push(Value::Text(label.as_str().to_string()));
        }

        if !sets.is_empty() {
            bind_values.push(Value::Text(input.photo_id.clone()));
            let update_sql = format!("UPDATE photo_assets SET {} WHERE id = ?", sets.join(", "));
            conn.execute(&update_sql, params_from_iter(bind_values))?;
        }

        fetch_photo_item_conn(&conn, &input.photo_id)
    }

    pub fn get_edit_recipe(&self, photo_id: &str) -> Result<Option<EditRecipe>, TriageError> {
        let conn = self.lock_conn()?;
        let json: Option<String> = conn
            .query_row(
                "SELECT recipe_json FROM photo_edits WHERE photo_id = ?1",
                params![photo_id],
                |row| row.get(0),
            )
            .optional()?;
        match json {
            Some(raw) => {
                let recipe: EditRecipe = serde_json::from_str(&raw)?;
                Ok(Some(recipe.sanitized()))
            }
            None => Ok(None),
        }
    }

    pub fn upsert_edit_recipe(
        &self,
        photo_id: &str,
        recipe: &EditRecipe,
    ) -> Result<PhotoItem, TriageError> {
        let conn = self.lock_conn()?;
        ensure_photo_exists_conn(&conn, photo_id)?;

        let sanitized = recipe.sanitized();
        let recipe_json = serde_json::to_string(&sanitized)?;
        conn.execute(
            "INSERT INTO photo_edits (photo_id, recipe_json, recipe_version, updated_at_ms)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(photo_id) DO UPDATE SET
                recipe_json = excluded.recipe_json,
                recipe_version = excluded.recipe_version,
                updated_at_ms = excluded.updated_at_ms",
            params![
                photo_id,
                recipe_json,
                i64::from(sanitized.version),
                now_epoch_ms(),
            ],
        )?;

        fetch_photo_item_conn(&conn, photo_id)
    }

    pub fn delete_edit_recipe(&self, photo_id: &str) -> Result<PhotoItem, TriageError> {
        let conn = self.lock_conn()?;
        ensure_photo_exists_conn(&conn, photo_id)?;

        conn.execute("DELETE FROM photo_edits WHERE photo_id = ?1", params![photo_id])?;
        fetch_photo_item_conn(&conn, photo_id)
    }

    pub fn get_mood_proposals(&self, photo_id: &str) -> Result<Option<AiMoodResponse>, TriageError> {
        let conn = self.lock_conn()?;
        let row_opt: Option<(String, String, String, String, i64)> = conn
            .query_row(
                "SELECT photo_id, provider_id, model_id, moods_json, generated_at_ms
                 FROM ai_mood_proposals
                 WHERE photo_id = ?1",
                params![photo_id],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                },
            )
            .optional()?;

        match row_opt {
            Some((photo_id, provider_id, model_id, moods_json, generated_at_ms)) => {
                let mut moods: Vec<AiMoodProposal> = serde_json::from_str(&moods_json)?;
                for m in &mut moods {
                    m.recipe = m.recipe.sanitized();
                }
                Ok(Some(AiMoodResponse {
                    photo_id,
                    provider_id,
                    model_id,
                    moods,
                    generated_at_ms,
                    usage: AiTokenUsage::default(),
                }))
            }
            None => Ok(None),
        }
    }

    pub fn upsert_mood_proposals(&self, response: &AiMoodResponse) -> Result<(), TriageError> {
        let conn = self.lock_conn()?;
        ensure_photo_exists_conn(&conn, &response.photo_id)?;

        let mut sanitized_moods = response.moods.clone();
        for m in &mut sanitized_moods {
            m.recipe = m.recipe.sanitized();
        }
        let moods_json = serde_json::to_string(&sanitized_moods)?;

        conn.execute(
            "INSERT INTO ai_mood_proposals (
                photo_id, provider_id, model_id, moods_json, generated_at_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(photo_id) DO UPDATE SET
                provider_id = excluded.provider_id,
                model_id = excluded.model_id,
                moods_json = excluded.moods_json,
                generated_at_ms = excluded.generated_at_ms",
            params![
                response.photo_id,
                response.provider_id,
                response.model_id,
                moods_json,
                response.generated_at_ms,
            ],
        )?;

        Ok(())
    }

    pub fn get_photos_for_export(&self, req: &ExportXmpRequest) -> Result<Vec<PhotoAsset>, TriageError> {
        let conn = self.lock_conn()?;
        let (where_sql, bind_values) = build_export_where(req.photo_ids.as_deref(), req.only_rated_or_flagged);

        let sql = format!(
            "SELECT {PHOTO_SELECT_COLUMNS}
             FROM photo_assets p
             {where_sql}
             ORDER BY p.capture_time_ms ASC NULLS LAST, p.file_name ASC, p.id ASC"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(bind_values), map_photo_asset_row)?;
        let mut assets = Vec::new();
        for row in rows {
            assets.push(row?);
        }
        Ok(assets)
    }

    /// Count candidate photos matching `photo_ids` (or all catalog photos when empty/None).
    pub fn count_photos_in_scope(&self, photo_ids: Option<&[String]>) -> Result<usize, TriageError> {
        let conn = self.lock_conn()?;
        let (where_sql, bind_values) = build_export_where(photo_ids, false);
        let sql = format!("SELECT COUNT(*) FROM photo_assets p {where_sql}");
        let count: i64 = conn.query_row(&sql, params_from_iter(bind_values), |row| row.get(0))?;
        Ok(count.max(0) as usize)
    }

    pub fn mark_xmp_synced(&self, photo_ids: &[String], synced_at_ms: i64) -> Result<(), TriageError> {
        if photo_ids.is_empty() {
            return Ok(());
        }
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction()?;
        {
            let mut stmt =
                tx.prepare("UPDATE photo_assets SET xmp_synced_at_ms = ?1 WHERE id = ?2")?;
            for photo_id in photo_ids {
                stmt.execute(params![synced_at_ms, photo_id])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}

fn build_export_where(
    photo_ids: Option<&[String]>,
    only_rated_or_flagged: bool,
) -> (String, Vec<Value>) {
    let mut clauses: Vec<String> = Vec::new();
    let mut values: Vec<Value> = Vec::new();

    if let Some(ids) = photo_ids {
        let unique_ids: Vec<&String> = {
            let mut seen = HashSet::new();
            ids.iter().filter(|id| seen.insert((*id).as_str())).collect()
        };
        if !unique_ids.is_empty() {
            let placeholders = vec!["?"; unique_ids.len()].join(", ");
            clauses.push(format!("p.id IN ({placeholders})"));
            for id in unique_ids {
                values.push(Value::Text(id.clone()));
            }
        }
    }

    if only_rated_or_flagged {
        clauses.push(
            "(p.rating > 0 OR p.pick_flag != 'unflagged' OR p.color_label != 'none')".to_string(),
        );
    }

    let where_sql = if clauses.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", clauses.join(" AND "))
    };
    (where_sql, values)
}

fn load_burst_groups(conn: &Connection) -> Result<Vec<BurstGroup>, TriageError> {
    let mut members_by_group: HashMap<String, Vec<String>> = HashMap::new();
    {
        let mut member_stmt = conn.prepare(
            "SELECT a.burst_group_id, a.photo_id
             FROM analysis_results a
             JOIN photo_assets p ON p.id = a.photo_id
             WHERE a.burst_group_id IS NOT NULL
             ORDER BY p.capture_time_ms ASC NULLS LAST, p.file_name ASC, p.id ASC",
        )?;
        let member_rows = member_stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        for row in member_rows {
            let (group_id, photo_id) = row?;
            members_by_group.entry(group_id).or_default().push(photo_id);
        }
    }

    let mut group_stmt = conn.prepare(
        "SELECT id, representative_photo_id, start_time_ms, end_time_ms,
                photo_count, best_sharpness_photo_id
         FROM burst_groups
         ORDER BY start_time_ms ASC NULLS LAST, id ASC",
    )?;

    let group_rows = group_stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<i64>>(2)?,
            row.get::<_, Option<i64>>(3)?,
            row.get::<_, i64>(4)?,
            row.get::<_, Option<String>>(5)?,
        ))
    })?;

    let mut groups = Vec::new();
    for row in group_rows {
        let (id, representative_photo_id, start_time_ms, end_time_ms, photo_count, best_sharpness_photo_id) =
            row?;
        let photo_ids = members_by_group.remove(&id).unwrap_or_default();
        if photo_ids.is_empty() {
            continue;
        }
        let count = photo_ids.len().max(photo_count.max(0) as usize);
        groups.push(BurstGroup {
            id,
            representative_photo_id,
            count: photo_ids.len().min(count),
            photo_ids,
            start_time_ms,
            end_time_ms,
            best_sharpness_photo_id,
        });
    }

    Ok(groups)
}

fn ensure_photo_exists_conn(conn: &Connection, photo_id: &str) -> Result<(), TriageError> {
    let exists: Option<String> = conn
        .query_row(
            "SELECT id FROM photo_assets WHERE id = ?1",
            params![photo_id],
            |row| row.get(0),
        )
        .optional()?;
    if exists.is_none() {
        return Err(TriageError::NotFound(format!(
            "photo asset not found: {photo_id}"
        )));
    }
    Ok(())
}

fn fetch_photo_item_conn(conn: &Connection, photo_id: &str) -> Result<PhotoItem, TriageError> {
    let fetch_sql = format!(
        "SELECT {PHOTO_SELECT_COLUMNS}, {ANALYSIS_SELECT_COLUMNS}, {AI_SELECT_COLUMNS}, {EDIT_SELECT_COLUMNS}, {MOOD_SELECT_COLUMNS}
         FROM photo_assets p
         LEFT JOIN analysis_results a ON a.photo_id = p.id
         LEFT JOIN ai_evaluations ai ON ai.photo_id = p.id
         LEFT JOIN photo_edits e ON e.photo_id = p.id
         LEFT JOIN ai_mood_proposals m ON m.photo_id = p.id
         WHERE p.id = ?1"
    );
    let item = conn.query_row(&fetch_sql, params![photo_id], map_photo_item_row)?;
    Ok(item)
}

fn escape_like_pattern(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\\' | '%' | '_' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

fn parse_enum<T>(raw: &str, col_idx: usize) -> rusqlite::Result<T>
where
    T: FromStr<Err = String>,
{
    raw.parse::<T>().map_err(|msg| {
        rusqlite::Error::FromSqlConversionFailure(
            col_idx,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(std::io::ErrorKind::InvalidData, msg)),
        )
    })
}

fn map_photo_asset_row(row: &Row<'_>) -> rusqlite::Result<PhotoAsset> {
    let raw_format_str: Option<String> = row.get(6)?;
    let raster_format_str: Option<String> = row.get(7)?;
    let pair_status_str: String = row.get(8)?;
    let preview_status_str: String = row.get(22)?;
    let pick_flag_str: String = row.get(24)?;
    let color_label_str: String = row.get(26)?;

    let raw_format = raw_format_str
        .as_deref()
        .map(|s| parse_enum::<CaptureFormat>(s, 6))
        .transpose()?;
    let raster_format = raster_format_str
        .as_deref()
        .map(|s| parse_enum::<CaptureFormat>(s, 7))
        .transpose()?;
    let pair_status = parse_enum::<PairStatus>(&pair_status_str, 8)?;
    let preview_status = parse_enum::<PreviewStatus>(&preview_status_str, 22)?;
    let pick_flag = parse_enum::<PickFlag>(&pick_flag_str, 24)?;
    let color_label = parse_enum::<ColorLabel>(&color_label_str, 26)?;

    let width: Option<i64> = row.get(13)?;
    let height: Option<i64> = row.get(14)?;
    let orientation: i64 = row.get(15)?;
    let iso: Option<i64> = row.get(16)?;
    let rating: i64 = row.get(25)?;
    let file_size_bytes: i64 = row.get(28)?;

    Ok(PhotoAsset {
        id: row.get(0)?,
        stem_key: row.get(1)?,
        file_name: row.get(2)?,
        primary_path: row.get(3)?,
        raw_path: row.get(4)?,
        raster_path: row.get(5)?,
        raw_format,
        raster_format,
        pair_status,
        camera_make: row.get(9)?,
        camera_model: row.get(10)?,
        capture_time_ms: row.get(11)?,
        capture_time_iso: row.get(12)?,
        width: width.and_then(|v| u32::try_from(v).ok()),
        height: height.and_then(|v| u32::try_from(v).ok()),
        orientation: u16::try_from(orientation).unwrap_or(1),
        iso: iso.and_then(|v| u32::try_from(v).ok()),
        shutter_speed: row.get(17)?,
        aperture: row.get(18)?,
        focal_length_mm: row.get(19)?,
        thumb_path: row.get(20)?,
        preview_path: row.get(21)?,
        preview_status,
        preview_note: row.get(23)?,
        pick_flag,
        rating: u8::try_from(rating).unwrap_or(0),
        color_label,
        xmp_synced_at_ms: row.get(27)?,
        file_size_bytes: file_size_bytes.max(0) as u64,
        modified_time_ms: row.get(29)?,
        imported_at_ms: row.get(30)?,
    })
}

fn map_photo_item_row(row: &Row<'_>) -> rusqlite::Result<PhotoItem> {
    let asset = map_photo_asset_row(row)?;
    let photo_id: Option<String> = row.get(31)?;
    let analysis = match photo_id {
        Some(photo_id) => {
            let burst_rank: Option<i64> = row.get(39)?;
            let is_rep: i64 = row.get(40)?;
            Some(AnalysisResult {
                photo_id,
                phash_hex: row.get(32)?,
                sharpness_score: row.get(33)?,
                laplacian_variance: row.get(34)?,
                tenengrad_score: row.get(35)?,
                highlight_clipping_pct: row.get(36)?,
                shadow_clipping_pct: row.get(37)?,
                burst_group_id: row.get(38)?,
                burst_rank: burst_rank.and_then(|v| u32::try_from(v).ok()),
                is_burst_representative: is_rep != 0,
                analyzed_at_ms: row.get(41)?,
            })
        }
        None => None,
    };

    let ai_photo_id: Option<String> = row.get(42)?;
    let ai_evaluation = match ai_photo_id {
        Some(ai_photo_id) => {
            let aesthetic_score: f64 = row.get(45)?;
            let focus_subject_ok: i64 = row.get(46)?;
            let suggested_pick_str: String = row.get(47)?;
            let suggested_rating: i64 = row.get(48)?;
            let has_faces: i64 = row.get(49)?;
            let face_count: i64 = row.get(50)?;
            let eyes_closed: i64 = row.get(51)?;
            let smile_quality_str: String = row.get(52)?;
            let gaze_direction_str: String = row.get(53)?;
            let head_angle_str: String = row.get(54)?;
            let tags_json: String = row.get(57)?;
            let burst_ai_rank: Option<i64> = row.get(58)?;

            let suggested_pick = parse_enum::<PickFlag>(&suggested_pick_str, 47)?;
            let smile_quality = parse_enum::<SmileQuality>(&smile_quality_str, 52)?;
            let gaze_direction = parse_enum::<GazeDirection>(&gaze_direction_str, 53)?;
            let head_angle = parse_enum::<HeadAngle>(&head_angle_str, 54)?;
            let tags: Vec<String> = serde_json::from_str(&tags_json).unwrap_or_default();

            Some(AiEvaluationResult {
                photo_id: ai_photo_id,
                provider_id: row.get(43)?,
                model_id: row.get(44)?,
                aesthetic_score: aesthetic_score as f32,
                focus_subject_ok: focus_subject_ok != 0,
                suggested_pick,
                suggested_rating: u8::try_from(suggested_rating).unwrap_or(0),
                has_faces: has_faces != 0,
                face_count: u32::try_from(face_count).unwrap_or(0),
                eyes_closed: eyes_closed != 0,
                smile_quality,
                gaze_direction,
                head_angle,
                framing_notes: row.get(55)?,
                rationale: row.get(56)?,
                tags,
                burst_ai_rank: burst_ai_rank.and_then(|v| u32::try_from(v).ok()),
                evaluated_at_ms: row.get(59)?,
            })
        }
        None => None,
    };

    let edit_photo_id: Option<String> = row.get(60)?;
    let edit_recipe = match edit_photo_id {
        Some(_) => {
            let json: Option<String> = row.get(61)?;
            json.and_then(|s| serde_json::from_str::<EditRecipe>(&s).ok())
                .map(|r| r.sanitized())
        }
        None => None,
    };

    let mood_photo_id: Option<String> = row.get(62)?;
    let mood_proposals = match mood_photo_id {
        Some(_) => {
            let json: Option<String> = row.get(63)?;
            json.and_then(|s| serde_json::from_str::<Vec<AiMoodProposal>>(&s).ok())
                .map(|mut list| {
                    for m in &mut list {
                        m.recipe = m.recipe.sanitized();
                    }
                    list
                })
        }
        None => None,
    };

    Ok(PhotoItem {
        asset,
        analysis,
        ai_evaluation,
        edit_recipe,
        mood_proposals,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{build_stem_key, compute_burst_id, compute_photo_id};
    use tempfile::tempdir;

    fn make_asset(name: &str, stem: &str, capture_ms: Option<i64>, pair_status: PairStatus) -> PhotoAsset {
        let parent = Path::new("E:\\Shoot\\Day1");
        let stem_key = build_stem_key(parent, stem);
        let id = compute_photo_id(&stem_key);
        let primary_path = format!("E:\\Shoot\\Day1\\{name}");
        PhotoAsset {
            id,
            stem_key,
            file_name: name.to_string(),
            primary_path: primary_path.clone(),
            raw_path: if pair_status == PairStatus::RasterOnly {
                None
            } else {
                Some(primary_path.clone())
            },
            raster_path: if pair_status == PairStatus::RawOnly {
                None
            } else {
                Some(format!("E:\\Shoot\\Day1\\{stem}.JPG"))
            },
            raw_format: if pair_status == PairStatus::RasterOnly {
                None
            } else {
                Some(CaptureFormat::Arw)
            },
            raster_format: if pair_status == PairStatus::RawOnly {
                None
            } else {
                Some(CaptureFormat::Jpg)
            },
            pair_status,
            camera_make: Some("SONY".to_string()),
            camera_model: Some("ILCE-6700".to_string()),
            capture_time_ms: capture_ms,
            capture_time_iso: capture_ms.map(|ms| format!("iso-{ms}")),
            width: Some(6192),
            height: Some(4128),
            orientation: 1,
            iso: Some(400),
            shutter_speed: Some("1/500".to_string()),
            aperture: Some(2.8),
            focal_length_mm: Some(35.0),
            thumb_path: Some(format!("C:\\cache\\thumbs\\{stem}.jpg")),
            preview_path: Some(format!("C:\\cache\\previews\\{stem}.jpg")),
            preview_status: PreviewStatus::Ready,
            preview_note: None,
            pick_flag: PickFlag::Unflagged,
            rating: 0,
            color_label: ColorLabel::None,
            xmp_synced_at_ms: None,
            file_size_bytes: 25_000_000,
            modified_time_ms: 1_750_000_000_000,
            imported_at_ms: 1_750_000_001_000,
        }
    }

    fn make_analysis(photo_id: &str, sharpness: f64) -> AnalysisResult {
        AnalysisResult {
            photo_id: photo_id.to_string(),
            phash_hex: Some("0123456789abcdef".to_string()),
            sharpness_score: Some(sharpness),
            laplacian_variance: Some(sharpness),
            tenengrad_score: Some(sharpness * 1.5),
            highlight_clipping_pct: Some(1.2),
            shadow_clipping_pct: Some(0.5),
            burst_group_id: None,
            burst_rank: None,
            is_burst_representative: false,
            analyzed_at_ms: 1_750_000_002_000,
        }
    }

    #[test]
    fn reopen_file_catalog_persists_assets_analyses_and_bursts() {
        let dir = tempdir().unwrap();
        let db_path = dir.path().join("nested").join("triage.db");

        let a1 = make_asset("DSC0001.ARW + .JPG", "DSC0001", Some(1000), PairStatus::Paired);
        let a2 = make_asset("DSC0002.ARW + .JPG", "DSC0002", Some(1400), PairStatus::Paired);
        let solo = make_asset("SOLO.JPG", "SOLO", Some(5000), PairStatus::RasterOnly);

        let burst_id = compute_burst_id(&[a1.id.clone(), a2.id.clone()]);
        let group = BurstGroup {
            id: burst_id.clone(),
            representative_photo_id: a2.id.clone(),
            photo_ids: vec![a1.id.clone(), a2.id.clone()],
            count: 2,
            start_time_ms: Some(1000),
            end_time_ms: Some(1400),
            best_sharpness_photo_id: Some(a2.id.clone()),
        };

        {
            let repo = CatalogRepository::open(&db_path).unwrap();
            repo.upsert_assets(&[a1.clone(), a2.clone(), solo.clone()])
                .unwrap();
            repo.upsert_analyses(&[
                make_analysis(&a1.id, 120.0),
                make_analysis(&a2.id, 480.0),
                make_analysis(&solo.id, 300.0),
            ])
            .unwrap();
            repo.replace_burst_groups(
                &[group.clone()],
                &[
                    (a1.id.clone(), Some(burst_id.clone()), Some(2), false),
                    (a2.id.clone(), Some(burst_id.clone()), Some(1), true),
                ],
            )
            .unwrap();
            repo.update_culling(&UpdateCullingInput {
                photo_id: a2.id.clone(),
                pick_flag: Some(PickFlag::Pick),
                rating: Some(5),
                color_label: Some(ColorLabel::Green),
            })
            .unwrap();
        }

        // Reopen DB from disk and verify everything persisted
        let reopened = CatalogRepository::open(&db_path).unwrap();
        let snap = reopened.query_catalog(None).unwrap();
        assert_eq!(snap.photos.len(), 3);
        assert_eq!(snap.burst_groups.len(), 1);
        assert_eq!(snap.burst_groups[0].id, burst_id);
        assert_eq!(
            snap.burst_groups[0].photo_ids,
            vec![a1.id.clone(), a2.id.clone()]
        );

        let item2 = snap.photos.iter().find(|p| p.asset.id == a2.id).unwrap();
        assert_eq!(item2.asset.pick_flag, PickFlag::Pick);
        assert_eq!(item2.asset.rating, 5);
        assert_eq!(item2.asset.color_label, ColorLabel::Green);
        assert_eq!(
            item2.analysis.as_ref().unwrap().burst_group_id.as_deref(),
            Some(burst_id.as_str())
        );
        assert!(item2.analysis.as_ref().unwrap().is_burst_representative);
    }

    #[test]
    fn reimport_preserves_user_culling_state_and_xmp_sync() {
        let repo = CatalogRepository::open_in_memory().unwrap();
        let asset = make_asset("DSC0001.JPG", "DSC0001", Some(1000), PairStatus::RasterOnly);
        repo.upsert_assets(&[asset.clone()]).unwrap();

        repo.update_culling(&UpdateCullingInput {
            photo_id: asset.id.clone(),
            pick_flag: Some(PickFlag::Reject),
            rating: Some(2),
            color_label: Some(ColorLabel::Red),
        })
        .unwrap();
        repo.mark_xmp_synced(&[asset.id.clone()], 9_999_999).unwrap();

        // Re-import same stem_key with upgraded pairing & fresh default culling fields
        let mut reimported = make_asset("DSC0001.ARW + .JPG", "DSC0001", Some(1000), PairStatus::Paired);
        reimported.pick_flag = PickFlag::Unflagged;
        reimported.rating = 0;
        reimported.color_label = ColorLabel::None;
        reimported.xmp_synced_at_ms = None;
        reimported.preview_path = Some("C:\\cache\\previews\\updated.jpg".to_string());

        repo.upsert_assets(&[reimported]).unwrap();

        let snap = repo.query_catalog(None).unwrap();
        assert_eq!(snap.photos.len(), 1);
        let stored = &snap.photos[0].asset;
        assert_eq!(stored.pair_status, PairStatus::Paired);
        assert_eq!(stored.file_name, "DSC0001.ARW + .JPG");
        assert_eq!(
            stored.preview_path.as_deref(),
            Some("C:\\cache\\previews\\updated.jpg")
        );
        assert_eq!(stored.pick_flag, PickFlag::Reject);
        assert_eq!(stored.rating, 2);
        assert_eq!(stored.color_label, ColorLabel::Red);
        assert_eq!(stored.xmp_synced_at_ms, Some(9_999_999));
    }

    #[test]
    fn burst_collapse_keeps_standalone_and_prunes_stale_bursts() {
        let repo = CatalogRepository::open_in_memory().unwrap();
        let a1 = make_asset("B1.JPG", "B1", Some(1000), PairStatus::RasterOnly);
        let a2 = make_asset("B2.JPG", "B2", Some(1300), PairStatus::RasterOnly);
        let solo = make_asset("SOLO.JPG", "SOLO", Some(5000), PairStatus::RasterOnly);
        let unanalyzed = make_asset("HEIC_ONLY.HEIC", "HEIC_ONLY", None, PairStatus::RasterOnly);

        repo.upsert_assets(&[a1.clone(), a2.clone(), solo.clone(), unanalyzed.clone()])
            .unwrap();
        repo.upsert_analyses(&[
            make_analysis(&a1.id, 100.0),
            make_analysis(&a2.id, 300.0),
            make_analysis(&solo.id, 250.0),
        ])
        .unwrap();

        let stale_group_id = compute_burst_id(&[a1.id.clone(), solo.id.clone()]);
        let stale_group = BurstGroup {
            id: stale_group_id.clone(),
            representative_photo_id: solo.id.clone(),
            photo_ids: vec![a1.id.clone(), solo.id.clone()],
            count: 2,
            start_time_ms: Some(1000),
            end_time_ms: Some(5000),
            best_sharpness_photo_id: Some(solo.id.clone()),
        };
        repo.replace_burst_groups(
            &[stale_group],
            &[
                (a1.id.clone(), Some(stale_group_id.clone()), Some(2), false),
                (solo.id.clone(), Some(stale_group_id), Some(1), true),
            ],
        )
        .unwrap();

        // Replace with actual burst (a1, a2) and verify stale group is pruned
        let new_group_id = compute_burst_id(&[a1.id.clone(), a2.id.clone()]);
        let new_group = BurstGroup {
            id: new_group_id.clone(),
            representative_photo_id: a2.id.clone(),
            photo_ids: vec![a1.id.clone(), a2.id.clone()],
            count: 2,
            start_time_ms: Some(1000),
            end_time_ms: Some(1300),
            best_sharpness_photo_id: Some(a2.id.clone()),
        };
        repo.replace_burst_groups(
            &[new_group],
            &[
                (a1.id.clone(), Some(new_group_id.clone()), Some(2), false),
                (a2.id.clone(), Some(new_group_id.clone()), Some(1), true),
            ],
        )
        .unwrap();

        let collapsed = repo
            .query_catalog(Some(&FilterQuery {
                only_burst_representatives: Some(true),
                ..Default::default()
            }))
            .unwrap();

        let visible_ids: Vec<&str> = collapsed.photos.iter().map(|p| p.asset.id.as_str()).collect();
        assert_eq!(visible_ids, vec![a2.id.as_str(), solo.id.as_str(), unanalyzed.id.as_str()]);
        assert_eq!(collapsed.burst_groups.len(), 1);
        assert_eq!(collapsed.burst_groups[0].id, new_group_id);

        // Clearing all bursts prunes everything cleanly
        repo.replace_burst_groups(&[], &[]).unwrap();
        let after_clear = repo.query_catalog(None).unwrap();
        assert!(after_clear.burst_groups.is_empty());
        for item in &after_clear.photos {
            if let Some(a) = &item.analysis {
                assert!(a.burst_group_id.is_none());
                assert!(a.burst_rank.is_none());
                assert!(!a.is_burst_representative);
            }
        }
    }

    #[test]
    fn filtering_sorting_and_rating_validation_work() {
        let repo = CatalogRepository::open_in_memory().unwrap();
        let mut p1 = make_asset("A_IMG.JPG", "A_IMG", Some(3000), PairStatus::RasterOnly);
        p1.camera_model = Some("ILCE-6700".to_string());
        let mut p2 = make_asset("B_IMG.ARW", "B_IMG", Some(1000), PairStatus::RawOnly);
        p2.camera_model = Some("SM-S938B".to_string());
        let mut p3 = make_asset("C_IMG_100%.JPG", "C_IMG_100%", Some(2000), PairStatus::Paired);
        p3.camera_make = Some("SAMSUNG".to_string());

        repo.upsert_assets(&[p1.clone(), p2.clone(), p3.clone()])
            .unwrap();
        repo.upsert_analyses(&[
            make_analysis(&p1.id, 100.0),
            make_analysis(&p2.id, 500.0),
            make_analysis(&p3.id, 250.0),
        ])
        .unwrap();

        // Rating > 5 must be rejected
        let err = repo
            .update_culling(&UpdateCullingInput {
                photo_id: p1.id.clone(),
                pick_flag: None,
                rating: Some(6),
                color_label: None,
            })
            .unwrap_err();
        assert!(matches!(err, TriageError::InvalidInput(_)));

        // Nonexistent photoId returns NotFound
        let not_found = repo
            .update_culling(&UpdateCullingInput {
                photo_id: "missing-id".to_string(),
                pick_flag: Some(PickFlag::Pick),
                rating: None,
                color_label: None,
            })
            .unwrap_err();
        assert!(matches!(not_found, TriageError::NotFound(_)));

        repo.update_culling(&UpdateCullingInput {
            photo_id: p1.id.clone(),
            pick_flag: Some(PickFlag::Pick),
            rating: Some(4),
            color_label: Some(ColorLabel::Blue),
        })
        .unwrap();
        repo.update_culling(&UpdateCullingInput {
            photo_id: p2.id.clone(),
            pick_flag: Some(PickFlag::Pick),
            rating: Some(2),
            color_label: Some(ColorLabel::Green),
        })
        .unwrap();

        // Sort by sharpness descending
        let by_sharpness = repo
            .query_catalog(Some(&FilterQuery {
                sort_by: Some(SortField::Sharpness),
                sort_dir: Some(SortDirection::Desc),
                ..Default::default()
            }))
            .unwrap();
        assert_eq!(by_sharpness.photos[0].asset.id, p2.id);
        assert_eq!(by_sharpness.photos[1].asset.id, p3.id);
        assert_eq!(by_sharpness.photos[2].asset.id, p1.id);

        // Search LIKE wildcard '%' must be escaped cleanly
        let pct_search = repo
            .query_catalog(Some(&FilterQuery {
                search_text: Some("100%".to_string()),
                ..Default::default()
            }))
            .unwrap();
        assert_eq!(pct_search.photos.len(), 1);
        assert_eq!(pct_search.photos[0].asset.id, p3.id);

        // Combined pick + min_rating + color_label filter
        let filtered = repo
            .query_catalog(Some(&FilterQuery {
                pick_flags: Some(vec![PickFlag::Pick]),
                min_rating: Some(3),
                color_labels: Some(vec![ColorLabel::Blue]),
                ..Default::default()
            }))
            .unwrap();
        assert_eq!(filtered.photos.len(), 1);
        assert_eq!(filtered.photos[0].asset.id, p1.id);
    }

    #[test]
    fn edit_recipe_and_mood_proposals_roundtrip_across_reopen() {
        use crate::edit_recipe::{ColorWheel, CropSettings, CurvePoint};

        let dir = tempdir().unwrap();
        let db_path = dir.path().join("edits.db");
        let asset = make_asset("DSC0100.ARW", "DSC0100", Some(2000), PairStatus::RawOnly);

        let mut recipe = EditRecipe::default();
        recipe.preset_name = Some("Golden Film".to_string());
        recipe.exposure = 0.75;
        recipe.contrast = 22.0;
        recipe.highlights = -35.0;
        recipe.shadows = 28.0;
        recipe.whites = 10.0;
        recipe.blacks = -12.0;
        recipe.temp = 18.0;
        recipe.tint = -6.0;
        recipe.vibrance = 14.0;
        recipe.saturation = -4.0;
        recipe.tone_curve.rgb = vec![
            CurvePoint { x: 0.0, y: 0.05 },
            CurvePoint { x: 0.45, y: 0.5 },
            CurvePoint { x: 1.0, y: 0.95 },
        ];
        recipe.hsl.orange.saturation = 12.0;
        recipe.hsl.blue.luminance = -15.0;
        recipe.color_grading.shadows = ColorWheel {
            hue: 215.0,
            saturation: 24.0,
            luminance: -8.0,
        };
        recipe.color_grading.blending = 65.0;
        recipe.color_grading.balance = -12.0;
        recipe.vignette.amount = -25.0;
        recipe.grain.amount = 15.0;
        recipe.crop = CropSettings {
            top: 0.1,
            left: 0.05,
            bottom: 0.9,
            right: 0.95,
            angle: 1.5,
            aspect_ratio: Some("3:2".to_string()),
        };

        let mut dirty_recipe = recipe.clone();
        dirty_recipe.exposure = 99.0; // will be clamped to 5.0

        let mood_resp = AiMoodResponse {
            photo_id: asset.id.clone(),
            provider_id: "gemini".to_string(),
            model_id: "gemini-2.5-flash".to_string(),
            moods: vec![
                AiMoodProposal {
                    id: "mood-1".to_string(),
                    name: "Golden Film".to_string(),
                    description: "Warm sunset highlights with soft lifted shadows.".to_string(),
                    recipe: recipe.clone(),
                },
                AiMoodProposal {
                    id: "mood-2".to_string(),
                    name: "Crisp Editorial".to_string(),
                    description: "Neutral contrast with clean skin tones.".to_string(),
                    recipe: EditRecipe::default(),
                },
            ],
            generated_at_ms: 1_750_000_010_000,
            usage: AiTokenUsage::default(),
        };

        {
            let repo = CatalogRepository::open(&db_path).unwrap();
            repo.upsert_assets(&[asset.clone()]).unwrap();

            // Missing photo returns NotFound
            assert!(matches!(
                repo.upsert_edit_recipe("missing-photo", &recipe),
                Err(TriageError::NotFound(_))
            ));
            assert!(matches!(
                repo.delete_edit_recipe("missing-photo"),
                Err(TriageError::NotFound(_))
            ));
            assert!(matches!(
                repo.upsert_mood_proposals(&AiMoodResponse {
                    photo_id: "missing-photo".to_string(),
                    ..mood_resp.clone()
                }),
                Err(TriageError::NotFound(_))
            ));

            let saved_item = repo.upsert_edit_recipe(&asset.id, &dirty_recipe).unwrap();
            assert_eq!(saved_item.edit_recipe.as_ref().unwrap().exposure, 5.0);

            let saved_clean = repo.upsert_edit_recipe(&asset.id, &recipe).unwrap();
            assert_eq!(saved_clean.edit_recipe.as_ref(), Some(&recipe));

            repo.upsert_mood_proposals(&mood_resp).unwrap();
        }

        // Reopen from disk and confirm full round-trip via get_* and catalog queries
        let reopened = CatalogRepository::open(&db_path).unwrap();
        assert_eq!(reopened.get_edit_recipe(&asset.id).unwrap(), Some(recipe.clone()));
        assert_eq!(reopened.get_mood_proposals(&asset.id).unwrap(), Some(mood_resp.clone()));

        let snap = reopened.query_catalog(None).unwrap();
        assert_eq!(snap.photos.len(), 1);
        assert_eq!(snap.photos[0].edit_recipe.as_ref(), Some(&recipe));
        assert_eq!(
            snap.photos[0].mood_proposals.as_ref(),
            Some(&mood_resp.moods)
        );

        let all_items = reopened.list_all_items().unwrap();
        assert_eq!(all_items[0].edit_recipe.as_ref(), Some(&recipe));
        assert_eq!(all_items[0].mood_proposals.as_ref(), Some(&mood_resp.moods));

        // Delete edit recipe removes only photo_edits row and returns edit_recipe: None
        let after_delete = reopened.delete_edit_recipe(&asset.id).unwrap();
        assert!(after_delete.edit_recipe.is_none());
        assert_eq!(reopened.get_edit_recipe(&asset.id).unwrap(), None);
        assert_eq!(
            after_delete.mood_proposals.as_ref(),
            Some(&mood_resp.moods)
        );
    }
}
