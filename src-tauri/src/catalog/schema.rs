use rusqlite::Connection;

use crate::error::TriageError;
use crate::models::now_epoch_ms;

pub const CURRENT_SCHEMA_VERSION: i64 = 3;

const MIGRATION_V1_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS burst_groups (
    id TEXT PRIMARY KEY,
    representative_photo_id TEXT NOT NULL,
    start_time_ms INTEGER,
    end_time_ms INTEGER,
    photo_count INTEGER NOT NULL,
    best_sharpness_photo_id TEXT,
    created_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS photo_assets (
    id TEXT PRIMARY KEY,
    stem_key TEXT UNIQUE NOT NULL,
    file_name TEXT NOT NULL,
    primary_path TEXT UNIQUE NOT NULL,
    raw_path TEXT,
    raster_path TEXT,
    raw_format TEXT CHECK (raw_format IS NULL OR raw_format IN ('arw', 'dng')),
    raster_format TEXT CHECK (raster_format IS NULL OR raster_format IN ('jpg', 'heic')),
    pair_status TEXT NOT NULL CHECK (pair_status IN ('paired', 'rawOnly', 'rasterOnly')),
    camera_make TEXT,
    camera_model TEXT,
    capture_time_ms INTEGER,
    capture_time_iso TEXT,
    width INTEGER,
    height INTEGER,
    orientation INTEGER NOT NULL DEFAULT 1,
    iso INTEGER,
    shutter_speed TEXT,
    aperture REAL,
    focal_length_mm REAL,
    thumb_path TEXT,
    preview_path TEXT,
    preview_status TEXT NOT NULL CHECK (preview_status IN ('ready', 'fallbackMetadataOnly', 'missingCodec', 'error')),
    preview_note TEXT,
    pick_flag TEXT NOT NULL DEFAULT 'unflagged' CHECK (pick_flag IN ('unflagged', 'pick', 'reject')),
    rating INTEGER NOT NULL DEFAULT 0 CHECK (rating BETWEEN 0 AND 5),
    color_label TEXT NOT NULL DEFAULT 'none' CHECK (color_label IN ('none', 'red', 'yellow', 'green', 'blue', 'purple')),
    xmp_synced_at_ms INTEGER,
    file_size_bytes INTEGER NOT NULL,
    modified_time_ms INTEGER NOT NULL,
    imported_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS analysis_results (
    photo_id TEXT PRIMARY KEY REFERENCES photo_assets(id) ON DELETE CASCADE,
    phash_hex TEXT,
    sharpness_score REAL,
    laplacian_variance REAL,
    tenengrad_score REAL,
    highlight_clipping_pct REAL,
    shadow_clipping_pct REAL,
    burst_group_id TEXT REFERENCES burst_groups(id) ON DELETE SET NULL,
    burst_rank INTEGER,
    is_burst_representative INTEGER NOT NULL DEFAULT 0,
    analyzed_at_ms INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_photo_assets_capture_time
    ON photo_assets(capture_time_ms);
CREATE INDEX IF NOT EXISTS idx_photo_assets_pick_flag
    ON photo_assets(pick_flag);
CREATE INDEX IF NOT EXISTS idx_photo_assets_rating
    ON photo_assets(rating);
CREATE INDEX IF NOT EXISTS idx_photo_assets_color_label
    ON photo_assets(color_label);
CREATE INDEX IF NOT EXISTS idx_analysis_results_burst_group
    ON analysis_results(burst_group_id);
"#;

const MIGRATION_V2_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS ai_evaluations (
    photo_id TEXT PRIMARY KEY REFERENCES photo_assets(id) ON DELETE CASCADE,
    provider_id TEXT NOT NULL,
    model_id TEXT NOT NULL,
    aesthetic_score REAL NOT NULL,
    focus_subject_ok INTEGER NOT NULL DEFAULT 1,
    suggested_pick TEXT NOT NULL DEFAULT 'unflagged' CHECK (suggested_pick IN ('unflagged', 'pick', 'reject')),
    suggested_rating INTEGER NOT NULL DEFAULT 0 CHECK (suggested_rating BETWEEN 0 AND 5),
    has_faces INTEGER NOT NULL DEFAULT 0,
    face_count INTEGER NOT NULL DEFAULT 0,
    eyes_closed INTEGER NOT NULL DEFAULT 0,
    smile_quality TEXT NOT NULL DEFAULT 'none' CHECK (smile_quality IN ('none', 'natural', 'candid', 'serious', 'awkward')),
    gaze_direction TEXT NOT NULL DEFAULT 'none' CHECK (gaze_direction IN ('none', 'camera', 'away', 'down', 'mixed')),
    head_angle TEXT NOT NULL DEFAULT 'none' CHECK (head_angle IN ('none', 'front', 'threeQuarter', 'profile', 'back')),
    framing_notes TEXT NOT NULL DEFAULT '',
    rationale TEXT NOT NULL DEFAULT '',
    tags_json TEXT NOT NULL DEFAULT '[]',
    burst_ai_rank INTEGER,
    evaluated_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS app_settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_ai_evaluations_eyes_closed
    ON ai_evaluations(eyes_closed);
CREATE INDEX IF NOT EXISTS idx_ai_evaluations_smile_quality
    ON ai_evaluations(smile_quality);
CREATE INDEX IF NOT EXISTS idx_ai_evaluations_head_angle
    ON ai_evaluations(head_angle);
CREATE INDEX IF NOT EXISTS idx_ai_evaluations_aesthetic_score
    ON ai_evaluations(aesthetic_score);
CREATE INDEX IF NOT EXISTS idx_ai_evaluations_burst_ai_rank
    ON ai_evaluations(burst_ai_rank);
"#;

const MIGRATION_V3_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS photo_edits (
    photo_id TEXT PRIMARY KEY REFERENCES photo_assets(id) ON DELETE CASCADE,
    recipe_json TEXT NOT NULL,
    recipe_version INTEGER NOT NULL DEFAULT 1,
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS ai_mood_proposals (
    photo_id TEXT PRIMARY KEY REFERENCES photo_assets(id) ON DELETE CASCADE,
    provider_id TEXT NOT NULL,
    model_id TEXT NOT NULL,
    moods_json TEXT NOT NULL,
    generated_at_ms INTEGER NOT NULL
);
"#;

pub fn configure_connection(conn: &Connection, is_file_db: bool) -> Result<(), TriageError> {
    if is_file_db {
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;",
        )?;
    } else {
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;",
        )?;
    }
    Ok(())
}

pub fn run_migrations(conn: &mut Connection) -> Result<(), TriageError> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version INTEGER PRIMARY KEY,
            applied_at_ms INTEGER NOT NULL
        );",
    )?;

    let current_version: i64 = conn
        .query_row("SELECT MAX(version) FROM schema_migrations", [], |row| {
            row.get::<_, Option<i64>>(0)
        })?
        .unwrap_or(0);

    if current_version < 1 {
        let tx = conn.transaction()?;
        tx.execute_batch(MIGRATION_V1_SQL)?;
        tx.execute(
            "INSERT OR IGNORE INTO schema_migrations (version, applied_at_ms) VALUES (?1, ?2)",
            rusqlite::params![1i64, now_epoch_ms()],
        )?;
        tx.commit()?;
    }

    if current_version < 2 {
        let tx = conn.transaction()?;
        tx.execute_batch(MIGRATION_V2_SQL)?;
        tx.execute(
            "INSERT OR IGNORE INTO schema_migrations (version, applied_at_ms) VALUES (?1, ?2)",
            rusqlite::params![2i64, now_epoch_ms()],
        )?;
        tx.commit()?;
    }

    if current_version < 3 {
        let tx = conn.transaction()?;
        tx.execute_batch(MIGRATION_V3_SQL)?;
        tx.execute(
            "INSERT OR IGNORE INTO schema_migrations (version, applied_at_ms) VALUES (?1, ?2)",
            rusqlite::params![3i64, now_epoch_ms()],
        )?;
        tx.commit()?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;

    fn seed_v1_data(conn: &Connection) {
        conn.execute(
            "INSERT INTO burst_groups (id, representative_photo_id, start_time_ms, end_time_ms, photo_count, best_sharpness_photo_id, created_at_ms)
             VALUES ('bg1', 'p1', 1000, 1200, 1, 'p1', 1000)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO photo_assets (id, stem_key, file_name, primary_path, pair_status, preview_status, pick_flag, rating, color_label, file_size_bytes, modified_time_ms, imported_at_ms)
             VALUES ('p1', 'e:/shoot/dsc0001', 'DSC0001.ARW', 'E:\\Shoot\\DSC0001.ARW', 'rawOnly', 'ready', 'pick', 4, 'green', 12345, 1000, 1001)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO analysis_results (photo_id, phash_hex, sharpness_score, burst_group_id, burst_rank, is_burst_representative, analyzed_at_ms)
             VALUES ('p1', '0123456789abcdef', 420.5, 'bg1', 1, 1, 1002)",
            [],
        )
        .unwrap();
    }

    #[test]
    fn migrate_v1_to_v3_preserves_data() {
        let mut conn = Connection::open_in_memory().unwrap();
        configure_connection(&conn, false).unwrap();

        conn.execute_batch(
            "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, applied_at_ms INTEGER NOT NULL);",
        )
        .unwrap();
        conn.execute_batch(MIGRATION_V1_SQL).unwrap();
        conn.execute(
            "INSERT INTO schema_migrations (version, applied_at_ms) VALUES (1, 1000)",
            [],
        )
        .unwrap();
        seed_v1_data(&conn);

        run_migrations(&mut conn).unwrap();

        let version: i64 = conn
            .query_row("SELECT MAX(version) FROM schema_migrations", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, CURRENT_SCHEMA_VERSION);
        assert_eq!(version, 3);

        let (file_name, rating): (String, i64) = conn
            .query_row(
                "SELECT file_name, rating FROM photo_assets WHERE id = 'p1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(file_name, "DSC0001.ARW");
        assert_eq!(rating, 4);

        let sharpness: f64 = conn
            .query_row(
                "SELECT sharpness_score FROM analysis_results WHERE photo_id = 'p1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!((sharpness - 420.5).abs() < 1e-6);

        // New v3 tables accept inserts referencing preserved photo_assets
        conn.execute(
            "INSERT INTO photo_edits (photo_id, recipe_json, recipe_version, updated_at_ms) VALUES ('p1', '{}', 1, 2000)",
            params![],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO ai_mood_proposals (photo_id, provider_id, model_id, moods_json, generated_at_ms) VALUES ('p1', 'gemini', 'gemini-2.5-flash', '[]', 2000)",
            params![],
        )
        .unwrap();
    }

    #[test]
    fn migrate_v2_to_v3_preserves_v1_and_v2_data() {
        let mut conn = Connection::open_in_memory().unwrap();
        configure_connection(&conn, false).unwrap();

        conn.execute_batch(
            "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, applied_at_ms INTEGER NOT NULL);",
        )
        .unwrap();
        conn.execute_batch(MIGRATION_V1_SQL).unwrap();
        conn.execute_batch(MIGRATION_V2_SQL).unwrap();
        conn.execute(
            "INSERT INTO schema_migrations (version, applied_at_ms) VALUES (1, 1000), (2, 1001)",
            [],
        )
        .unwrap();
        seed_v1_data(&conn);
        conn.execute(
            "INSERT INTO ai_evaluations (photo_id, provider_id, model_id, aesthetic_score, evaluated_at_ms)
             VALUES ('p1', 'gemini', 'gemini-2.5-flash', 8.7, 1500)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO app_settings (key, value, updated_at_ms) VALUES ('ai.provider', 'gemini', 1500)",
            [],
        )
        .unwrap();

        run_migrations(&mut conn).unwrap();

        let version: i64 = conn
            .query_row("SELECT MAX(version) FROM schema_migrations", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, 3);

        let aesthetic: f64 = conn
            .query_row(
                "SELECT aesthetic_score FROM ai_evaluations WHERE photo_id = 'p1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!((aesthetic - 8.7).abs() < 1e-5);

        let setting_val: String = conn
            .query_row(
                "SELECT value FROM app_settings WHERE key = 'ai.provider'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(setting_val, "gemini");
    }
}
