use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{Map, Value};
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::models::{
    AlbumRef, AppSettings, ArtistRef, AudioEffects, DownloadItem, HistoryEntry,
    LibrarySearchResult, LocalFolder, LocalTrackRecord, LoudnessRecord, LyricLine, LyricsResult,
    PlaylistDetail, PlaylistSummary, QueueSnapshot, Track, WindowBounds, YtmAccountStatus,
    YtmCookie,
};

const MIGRATION_1: &str = r#"
CREATE TABLE IF NOT EXISTS tracks (
    id          TEXT PRIMARY KEY,
    provider    TEXT NOT NULL DEFAULT 'ytmusic',
    provider_id TEXT NOT NULL,
    title       TEXT NOT NULL,
    artist      TEXT NOT NULL,
    album       TEXT,
    album_id    TEXT,
    duration_ms INTEGER,
    cover_url   TEXT,
    json        TEXT NOT NULL,
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS playlists (
    id         TEXT PRIMARY KEY,
    name       TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS playlist_tracks (
    playlist_id TEXT NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
    position    INTEGER NOT NULL,
    track_id    TEXT NOT NULL REFERENCES tracks(id),
    added_at    INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS playlist_tracks_order ON playlist_tracks(playlist_id, position);

CREATE TABLE IF NOT EXISTS likes (
    track_id TEXT PRIMARY KEY REFERENCES tracks(id),
    liked_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS history (
    id        INTEGER PRIMARY KEY AUTOINCREMENT,
    track_id  TEXT NOT NULL REFERENCES tracks(id),
    played_at INTEGER NOT NULL,
    ms_played INTEGER NOT NULL,
    source    TEXT NOT NULL DEFAULT 'neiro',
    skipped   INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS history_played_at ON history(played_at DESC);
CREATE INDEX IF NOT EXISTS history_track ON history(track_id);

CREATE TABLE IF NOT EXISTS lyrics_cache (
    track_id    TEXT PRIMARY KEY,
    source      TEXT,
    kind        TEXT NOT NULL,
    synced_json TEXT,
    plain       TEXT,
    word_level  INTEGER NOT NULL DEFAULT 0,
    fetched_at  INTEGER NOT NULL,
    offset_ms   INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS local_folders (
    path     TEXT PRIMARY KEY,
    added_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS local_tracks (
    id          TEXT PRIMARY KEY,
    path        TEXT NOT NULL UNIQUE,
    folder      TEXT NOT NULL,
    title       TEXT NOT NULL,
    artist      TEXT NOT NULL,
    album       TEXT,
    duration_ms INTEGER,
    cover       TEXT,
    format      TEXT NOT NULL,
    size        INTEGER NOT NULL,
    mtime       INTEGER NOT NULL,
    added_at    INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS local_tracks_folder ON local_tracks(folder);

CREATE TABLE IF NOT EXISTS downloads (
    id         TEXT PRIMARY KEY,
    track_json TEXT NOT NULL,
    format     TEXT NOT NULL,
    quality    TEXT NOT NULL,
    state      TEXT NOT NULL,
    progress   REAL NOT NULL DEFAULT 0,
    path       TEXT,
    error      TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS loudness (
    track_id    TEXT PRIMARY KEY,
    lufs        REAL NOT NULL,
    peak        REAL NOT NULL,
    measured_ms INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS queue_state (
    id         INTEGER PRIMARY KEY CHECK (id = 1),
    position   INTEGER NOT NULL,
    json       TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS window_state (
    id         INTEGER PRIMARY KEY CHECK (id = 1),
    x          INTEGER,
    y          INTEGER,
    width      INTEGER NOT NULL,
    height     INTEGER NOT NULL,
    maximized  INTEGER NOT NULL DEFAULT 0,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS ytm_account (
    id           INTEGER PRIMARY KEY CHECK (id = 1),
    signed_in    INTEGER NOT NULL DEFAULT 0,
    display_name TEXT,
    handle       TEXT,
    email        TEXT,
    avatar_url   TEXT,
    is_premium   INTEGER NOT NULL DEFAULT 0,
    channel_id   TEXT,
    data_sync_id TEXT,
    updated_at   INTEGER NOT NULL
);
"#;

const MIGRATION_2: &str = r#"
CREATE TABLE IF NOT EXISTS ytm_cookies (
    id           INTEGER PRIMARY KEY CHECK (id = 1),
    cookies_json TEXT NOT NULL,
    updated_at   INTEGER NOT NULL
);
"#;

const MIGRATIONS: &[(i64, &str)] = &[(1, MIGRATION_1), (2, MIGRATION_2)];

pub struct Database {
    conn: Mutex<Connection>,
    path: PathBuf,
}

impl Database {
    pub fn open(path: impl AsRef<Path>) -> AppResult<Self> {
        let path_buf = path.as_ref().to_path_buf();
        if let Some(parent) = path_buf.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let conn = Connection::open(&path_buf)?;
        Self::init_conn(conn, path_buf)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> AppResult<Self> {
        let conn = Connection::open_in_memory()?;
        Self::init_conn(conn, PathBuf::from(":memory:"))
    }

    fn init_conn(mut conn: Connection, path: PathBuf) -> AppResult<Self> {
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA foreign_keys = ON;
             PRAGMA synchronous = NORMAL;",
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS schema_migrations (
                version INTEGER PRIMARY KEY,
                applied_at INTEGER NOT NULL
            )",
            [],
        )?;

        for &(version, sql) in MIGRATIONS {
            let applied: Option<i64> = conn
                .query_row(
                    "SELECT version FROM schema_migrations WHERE version = ?",
                    params![version],
                    |row| row.get(0),
                )
                .optional()?;
            if applied.is_some() {
                continue;
            }
            let tx = conn.transaction()?;
            tx.execute_batch(sql)?;
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (?, ?)",
                params![version, Utc::now().timestamp_millis()],
            )?;
            tx.commit()?;
        }

        Ok(Self {
            conn: Mutex::new(conn),
            path,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn lock(&self) -> AppResult<std::sync::MutexGuard<'_, Connection>> {
        self.conn
            .lock()
            .map_err(|_| AppError::Internal("database lock poisoned".into()))
    }

    pub fn get_settings(&self) -> AppResult<AppSettings> {
        let conn = self.lock()?;
        Self::read_settings_from_conn(&conn)
    }

    fn read_settings_from_conn(conn: &Connection) -> AppResult<AppSettings> {
        let default_settings = AppSettings::default();
        let default_val = serde_json::to_value(&default_settings)?;
        let default_obj = default_val
            .as_object()
            .ok_or_else(|| AppError::Internal("default settings not an object".into()))?;
        let mut merged_obj = default_obj.clone();

        let mut stmt = conn.prepare("SELECT key, value FROM settings")?;
        let rows = stmt.query_map([], |row| {
            let k: String = row.get(0)?;
            let v: String = row.get(1)?;
            Ok((k, v))
        })?;

        for row in rows {
            let (k, v) = row?;
            let Ok(parsed) = serde_json::from_str::<Value>(&v) else {
                continue;
            };
            if !default_obj.contains_key(&k) {
                continue;
            }
            if k == "effects" {
                if let (Some(default_fx), Some(src_fx)) =
                    (default_obj.get("effects").and_then(|v| v.as_object()), parsed.as_object())
                {
                    let mut validated_fx = default_fx.clone();
                    for (fk, fv) in src_fx {
                        if !default_fx.contains_key(fk) {
                            continue;
                        }
                        let mut probe_fx = default_fx.clone();
                        probe_fx.insert(fk.clone(), fv.clone());
                        if serde_json::from_value::<AudioEffects>(Value::Object(probe_fx)).is_ok() {
                            validated_fx.insert(fk.clone(), fv.clone());
                        }
                    }
                    merged_obj.insert(k, Value::Object(validated_fx));
                    continue;
                }
            }
            let mut probe = default_obj.clone();
            probe.insert(k.clone(), parsed.clone());
            if serde_json::from_value::<AppSettings>(Value::Object(probe)).is_ok() {
                merged_obj.insert(k, parsed);
            }
        }

        Ok(serde_json::from_value::<AppSettings>(Value::Object(merged_obj))
            .unwrap_or(default_settings))
    }

    pub fn update_settings(&self, patch: Map<String, Value>) -> AppResult<AppSettings> {
        let default_val = serde_json::to_value(AppSettings::default())?;
        let default_obj = default_val
            .as_object()
            .ok_or_else(|| AppError::Internal("default settings not an object".into()))?;
        let default_fx = default_obj
            .get("effects")
            .and_then(|v| v.as_object())
            .ok_or_else(|| AppError::Internal("default effects not an object".into()))?;

        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO settings (key, value) VALUES (?, ?)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            )?;

            for (key, value) in patch {
                if !default_obj.contains_key(&key) {
                    return Err(AppError::InvalidInput(format!(
                        "unknown setting key: {key}"
                    )));
                }
                if value.is_null() && key != "accentHue" && key != "downloadDir" {
                    continue;
                }
                if key == "effects" && value.is_object() {
                    let current = Self::read_settings_from_conn(&tx)?;
                    let mut current_fx = serde_json::to_value(current.effects)?;
                    if let (Some(dst), Some(src)) =
                        (current_fx.as_object_mut(), value.as_object())
                    {
                        for (fk, fv) in src {
                            if !default_fx.contains_key(fk) {
                                return Err(AppError::InvalidInput(format!(
                                    "unknown effects key: {fk}"
                                )));
                            }
                            dst.insert(fk.clone(), fv.clone());
                        }
                    }
                    stmt.execute(params![key, serde_json::to_string(&current_fx)?])?;
                } else {
                    stmt.execute(params![key, serde_json::to_string(&value)?])?;
                }
            }
        }
        tx.commit()?;

        Self::read_settings_from_conn(&conn)
    }

    pub fn get_window_state(&self) -> AppResult<Option<WindowBounds>> {
        let conn = self.lock()?;
        conn.query_row(
            "SELECT x, y, width, height, maximized FROM window_state WHERE id = 1",
            [],
            |row| {
                let width: i64 = row.get(2)?;
                let height: i64 = row.get(3)?;
                let max: i64 = row.get(4)?;
                Ok(WindowBounds {
                    x: row.get(0)?,
                    y: row.get(1)?,
                    width: width.max(960) as u32,
                    height: height.max(600) as u32,
                    maximized: max != 0,
                })
            },
        )
        .optional()
        .map_err(AppError::from)
    }

    pub fn save_window_state(&self, bounds: &WindowBounds) -> AppResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO window_state (id, x, y, width, height, maximized, updated_at)
             VALUES (1, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(id) DO UPDATE SET
                x = CASE WHEN excluded.maximized = 1 THEN window_state.x ELSE excluded.x END,
                y = CASE WHEN excluded.maximized = 1 THEN window_state.y ELSE excluded.y END,
                width = CASE WHEN excluded.maximized = 1 THEN window_state.width ELSE excluded.width END,
                height = CASE WHEN excluded.maximized = 1 THEN window_state.height ELSE excluded.height END,
                maximized = excluded.maximized,
                updated_at = excluded.updated_at",
            params![
                bounds.x,
                bounds.y,
                bounds.width as i64,
                bounds.height as i64,
                if bounds.maximized { 1 } else { 0 },
                Utc::now().timestamp_millis(),
            ],
        )?;
        Ok(())
    }

    pub fn upsert_track_conn(conn: &Connection, track: &Track) -> AppResult<()> {
        let now = Utc::now().timestamp_millis();
        let artist_str = track
            .artists
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let json = serde_json::to_string(track)?;
        conn.execute(
            "INSERT INTO tracks (id, provider, provider_id, title, artist, album, album_id, duration_ms, cover_url, json, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(id) DO UPDATE SET
                title = excluded.title,
                artist = excluded.artist,
                album = excluded.album,
                album_id = excluded.album_id,
                duration_ms = excluded.duration_ms,
                cover_url = excluded.cover_url,
                json = excluded.json,
                updated_at = excluded.updated_at",
            params![
                track.id,
                track.provider,
                track.provider_id,
                track.title,
                artist_str,
                track.album.as_ref().map(|a| a.name.as_str()),
                track.album.as_ref().and_then(|a| a.id.as_deref()),
                track.duration_ms,
                track.cover_url.as_deref(),
                json,
                now,
                now,
            ],
        )?;
        Ok(())
    }

    pub fn list_playlists(&self) -> AppResult<Vec<PlaylistSummary>> {
        let conn = self.lock()?;
        Self::list_playlists_conn(&conn)
    }

    fn list_playlists_conn(conn: &Connection) -> AppResult<Vec<PlaylistSummary>> {
        let mut stmt = conn.prepare(
            "SELECT p.id, p.name, p.created_at, p.updated_at,
                    COUNT(pt.track_id) AS track_count,
                    COALESCE(SUM(COALESCE(t.duration_ms, 0)), 0) AS total_duration_ms
             FROM playlists p
             LEFT JOIN playlist_tracks pt ON pt.playlist_id = p.id
             LEFT JOIN tracks t ON t.id = pt.track_id
             GROUP BY p.id
             ORDER BY p.updated_at DESC",
        )?;

        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, i64>(5)?,
            ))
        })?;

        let mut list = Vec::new();
        let mut cover_stmt = conn.prepare(
            "SELECT DISTINCT t.cover_url
             FROM playlist_tracks pt
             JOIN tracks t ON t.id = pt.track_id
             WHERE pt.playlist_id = ? AND t.cover_url IS NOT NULL AND t.cover_url != ''
             ORDER BY pt.position ASC
             LIMIT 4",
        )?;

        for row in rows {
            let (id, name, created_at, updated_at, track_count, total_duration_ms) = row?;
            let covers = cover_stmt
                .query_map(params![id], |r| r.get::<_, String>(0))?
                .filter_map(|r| r.ok())
                .collect::<Vec<_>>();

            list.push(PlaylistSummary {
                id,
                name,
                track_count,
                total_duration_ms,
                cover_urls: covers,
                created_at,
                updated_at,
            });
        }

        Ok(list)
    }

    pub fn get_playlist(&self, id: &str) -> AppResult<PlaylistDetail> {
        let conn = self.lock()?;
        let (name, created_at, updated_at): (String, i64, i64) = conn
            .query_row(
                "SELECT name, created_at, updated_at FROM playlists WHERE id = ?",
                params![id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?
            .ok_or_else(|| AppError::NotFound(format!("playlist {id} not found")))?;

        let mut stmt = conn.prepare(
            "SELECT t.json
             FROM playlist_tracks pt
             JOIN tracks t ON t.id = pt.track_id
             WHERE pt.playlist_id = ?
             ORDER BY pt.position ASC",
        )?;

        let tracks = stmt
            .query_map(params![id], |row| row.get::<_, String>(0))?
            .filter_map(|r| r.ok())
            .filter_map(|json| serde_json::from_str::<Track>(&json).ok())
            .collect();

        Ok(PlaylistDetail {
            id: id.to_string(),
            name,
            tracks,
            created_at,
            updated_at,
        })
    }

    pub fn create_playlist(&self, name: &str) -> AppResult<PlaylistSummary> {
        let clean = name.trim();
        if clean.is_empty() {
            return Err(AppError::InvalidInput("playlist name cannot be empty".into()));
        }
        let id = Uuid::new_v4().to_string();
        let now = Utc::now().timestamp_millis();
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO playlists (id, name, created_at, updated_at) VALUES (?, ?, ?, ?)",
            params![id, clean, now, now],
        )?;
        Ok(PlaylistSummary {
            id,
            name: clean.to_string(),
            track_count: 0,
            total_duration_ms: 0,
            cover_urls: vec![],
            created_at: now,
            updated_at: now,
        })
    }

    pub fn rename_playlist(&self, id: &str, name: &str) -> AppResult<PlaylistSummary> {
        let clean = name.trim();
        if clean.is_empty() {
            return Err(AppError::InvalidInput("playlist name cannot be empty".into()));
        }
        let now = Utc::now().timestamp_millis();
        let conn = self.lock()?;
        let changed = conn.execute(
            "UPDATE playlists SET name = ?, updated_at = ? WHERE id = ?",
            params![clean, now, id],
        )?;
        if changed == 0 {
            return Err(AppError::NotFound(format!("playlist {id} not found")));
        }
        let all = Self::list_playlists_conn(&conn)?;
        all.into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| AppError::NotFound(format!("playlist {id} not found")))
    }

    pub fn delete_playlist(&self, id: &str) -> AppResult<()> {
        let conn = self.lock()?;
        let changed = conn.execute("DELETE FROM playlists WHERE id = ?", params![id])?;
        if changed == 0 {
            return Err(AppError::NotFound(format!("playlist {id} not found")));
        }
        Ok(())
    }

    pub fn add_track_to_playlist(&self, playlist_id: &str, track: &Track) -> AppResult<PlaylistDetail> {
        {
            let mut conn = self.lock()?;
            let tx = conn.transaction()?;
            let exists: Option<String> = tx
                .query_row(
                    "SELECT id FROM playlists WHERE id = ?",
                    params![playlist_id],
                    |row| row.get(0),
                )
                .optional()?;
            if exists.is_none() {
                return Err(AppError::NotFound(format!("playlist {playlist_id} not found")));
            }
            Self::upsert_track_conn(&tx, track)?;
            let next_pos: i64 = tx.query_row(
                "SELECT COALESCE(MAX(position), -1) + 1 FROM playlist_tracks WHERE playlist_id = ?",
                params![playlist_id],
                |row| row.get(0),
            )?;
            let now = Utc::now().timestamp_millis();
            tx.execute(
                "INSERT INTO playlist_tracks (playlist_id, position, track_id, added_at) VALUES (?, ?, ?, ?)",
                params![playlist_id, next_pos, track.id, now],
            )?;
            tx.execute(
                "UPDATE playlists SET updated_at = ? WHERE id = ?",
                params![now, playlist_id],
            )?;
            tx.commit()?;
        }
        self.get_playlist(playlist_id)
    }

    pub fn remove_track_from_playlist(
        &self,
        playlist_id: &str,
        position: i64,
    ) -> AppResult<PlaylistDetail> {
        {
            let mut conn = self.lock()?;
            let tx = conn.transaction()?;
            let deleted = tx.execute(
                "DELETE FROM playlist_tracks WHERE playlist_id = ? AND position = ?",
                params![playlist_id, position],
            )?;
            if deleted == 0 {
                return Err(AppError::NotFound("track position not found".into()));
            }
            tx.execute(
                "UPDATE playlist_tracks SET position = position - 1 WHERE playlist_id = ? AND position > ?",
                params![playlist_id, position],
            )?;
            tx.execute(
                "UPDATE playlists SET updated_at = ? WHERE id = ?",
                params![Utc::now().timestamp_millis(), playlist_id],
            )?;
            tx.commit()?;
        }
        self.get_playlist(playlist_id)
    }

    pub fn reorder_playlist_track(
        &self,
        playlist_id: &str,
        from_pos: i64,
        to_pos: i64,
    ) -> AppResult<PlaylistDetail> {
        {
            let mut conn = self.lock()?;
            let tx = conn.transaction()?;
            let len: i64 = tx.query_row(
                "SELECT COUNT(*) FROM playlist_tracks WHERE playlist_id = ?",
                params![playlist_id],
                |row| row.get(0),
            )?;
            if len == 0 {
                return Err(AppError::NotFound("source track position not found".into()));
            }
            let to_pos = to_pos.clamp(0, len - 1);
            if from_pos != to_pos {
                let rowid: i64 = tx
                    .query_row(
                        "SELECT rowid FROM playlist_tracks WHERE playlist_id = ? AND position = ? LIMIT 1",
                        params![playlist_id, from_pos],
                        |row| row.get(0),
                    )
                    .optional()?
                    .ok_or_else(|| AppError::NotFound("source track position not found".into()))?;

                if from_pos < to_pos {
                    tx.execute(
                        "UPDATE playlist_tracks SET position = position - 1
                         WHERE playlist_id = ? AND position > ? AND position <= ? AND rowid != ?",
                        params![playlist_id, from_pos, to_pos, rowid],
                    )?;
                } else {
                    tx.execute(
                        "UPDATE playlist_tracks SET position = position + 1
                         WHERE playlist_id = ? AND position >= ? AND position < ? AND rowid != ?",
                        params![playlist_id, to_pos, from_pos, rowid],
                    )?;
                }

                tx.execute(
                    "UPDATE playlist_tracks SET position = ? WHERE rowid = ?",
                    params![to_pos, rowid],
                )?;
                tx.execute(
                    "UPDATE playlists SET updated_at = ? WHERE id = ?",
                    params![Utc::now().timestamp_millis(), playlist_id],
                )?;
            }
            tx.commit()?;
        }
        self.get_playlist(playlist_id)
    }

    pub fn get_liked_ids(&self) -> AppResult<Vec<String>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare("SELECT track_id FROM likes ORDER BY liked_at DESC")?;
        let ids = stmt
            .query_map([], |row| row.get::<_, String>(0))?
            .filter_map(|r| r.ok())
            .collect();
        Ok(ids)
    }

    pub fn list_liked_tracks(&self) -> AppResult<Vec<Track>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT t.json FROM likes l JOIN tracks t ON t.id = l.track_id ORDER BY l.liked_at DESC",
        )?;
        let tracks = stmt
            .query_map([], |row| row.get::<_, String>(0))?
            .filter_map(|r| r.ok())
            .filter_map(|json| serde_json::from_str::<Track>(&json).ok())
            .collect();
        Ok(tracks)
    }

    pub fn toggle_like(&self, track: &Track) -> AppResult<bool> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        Self::upsert_track_conn(&tx, track)?;

        let existing: Option<String> = tx
            .query_row(
                "SELECT track_id FROM likes WHERE track_id = ?",
                params![track.id],
                |row| row.get(0),
            )
            .optional()?;

        let liked = if existing.is_some() {
            tx.execute("DELETE FROM likes WHERE track_id = ?", params![track.id])?;
            false
        } else {
            tx.execute(
                "INSERT INTO likes (track_id, liked_at) VALUES (?, ?)",
                params![track.id, Utc::now().timestamp_millis()],
            )?;
            true
        };

        tx.commit()?;
        Ok(liked)
    }

    pub fn set_like(&self, track: &Track, liked: bool) -> AppResult<bool> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        Self::upsert_track_conn(&tx, track)?;

        if liked {
            tx.execute(
                "INSERT OR IGNORE INTO likes (track_id, liked_at) VALUES (?, ?)",
                params![track.id, Utc::now().timestamp_millis()],
            )?;
        } else {
            tx.execute("DELETE FROM likes WHERE track_id = ?", params![track.id])?;
        }

        tx.commit()?;
        Ok(liked)
    }

    pub fn list_history(&self, limit: i64) -> AppResult<Vec<HistoryEntry>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT h.id, h.played_at, h.ms_played, h.source, h.skipped, t.json
             FROM history h
             JOIN tracks t ON t.id = h.track_id
             ORDER BY h.played_at DESC
             LIMIT ?",
        )?;

        let mut entries = Vec::new();
        let rows = stmt.query_map(params![limit.clamp(1, 250)], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, i64>(4)? != 0,
                row.get::<_, String>(5)?,
            ))
        })?;

        for row in rows {
            let (id, played_at, ms_played, source, skipped, json) = row?;
            if let Ok(track) = serde_json::from_str::<Track>(&json) {
                entries.push(HistoryEntry {
                    id,
                    track,
                    played_at,
                    ms_played,
                    source,
                    skipped,
                });
            }
        }
        Ok(entries)
    }

    pub fn record_play(&self, track: &Track, ms_played: i64, skipped: bool) -> AppResult<()> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        Self::upsert_track_conn(&tx, track)?;
        tx.execute(
            "INSERT INTO history (track_id, played_at, ms_played, source, skipped) VALUES (?, ?, ?, 'neiro', ?)",
            params![
                track.id,
                Utc::now().timestamp_millis(),
                ms_played.max(0),
                if skipped { 1 } else { 0 }
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn clear_history(&self) -> AppResult<()> {
        let conn = self.lock()?;
        conn.execute("DELETE FROM history", [])?;
        Ok(())
    }

    pub fn search_local_library(&self, query: &str) -> AppResult<LibrarySearchResult> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(LibrarySearchResult {
                tracks: vec![],
                playlists: self.list_playlists()?,
            });
        }
        let q_lower = q.to_lowercase();
        let conn = self.lock()?;

        let mut tracks = Vec::new();
        let mut track_stmt = conn.prepare(
            "SELECT title, artist, album, json FROM tracks ORDER BY updated_at DESC",
        )?;
        for row in track_stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, String>(3)?,
            ))
        })? {
            if let Ok((title, artist, album, json)) = row {
                let matched = title.to_lowercase().contains(&q_lower)
                    || artist.to_lowercase().contains(&q_lower)
                    || album
                        .as_deref()
                        .map(|a| a.to_lowercase().contains(&q_lower))
                        .unwrap_or(false);
                if matched {
                    if let Ok(t) = serde_json::from_str::<Track>(&json) {
                        tracks.push(t);
                        if tracks.len() >= 50 {
                            break;
                        }
                    }
                }
            }
        }

        let mut local_count = 0usize;
        let mut local_stmt = conn.prepare(
            "SELECT id, path, title, artist, album, duration_ms, cover
             FROM local_tracks
             ORDER BY added_at DESC",
        )?;
        for row in local_stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, Option<i64>>(5)?,
                r.get::<_, Option<String>>(6)?,
            ))
        })? {
            if let Ok((id, path, title, artist, album, duration_ms, cover)) = row {
                let matched = title.to_lowercase().contains(&q_lower)
                    || artist.to_lowercase().contains(&q_lower)
                    || album
                        .as_deref()
                        .map(|a| a.to_lowercase().contains(&q_lower))
                        .unwrap_or(false);
                if matched && !tracks.iter().any(|t| t.id == id) {
                    let cover_url = cover.map(|_| crate::media_protocol::media_url("cover", &id));
                    tracks.push(Track {
                        id: id.clone(),
                        provider: "local".to_string(),
                        provider_id: id,
                        title,
                        artists: vec![ArtistRef {
                            id: None,
                            name: artist,
                        }],
                        album: album.map(|name| AlbumRef { id: None, name }),
                        duration_ms,
                        cover_url,
                        is_local: true,
                        local_path: Some(path),
                    });
                    local_count += 1;
                    if local_count >= 50 {
                        break;
                    }
                }
            }
        }

        let playlists = Self::list_playlists_conn(&conn)?
            .into_iter()
            .filter(|p| p.name.to_lowercase().contains(&q_lower))
            .collect();

        Ok(LibrarySearchResult { tracks, playlists })
    }

    pub fn resolve_media_path(&self, id: &str) -> AppResult<Option<PathBuf>> {
        let conn = self.lock()?;
        if let Some(p) = conn
            .query_row(
                "SELECT path FROM local_tracks WHERE id = ?",
                params![id],
                |row| row.get::<_, String>(0),
            )
            .optional()?
        {
            return Ok(Some(PathBuf::from(p)));
        }

        if let Some(p) = conn
            .query_row(
                "SELECT path FROM downloads WHERE id = ? AND state = 'completed' AND path IS NOT NULL",
                params![id],
                |row| row.get::<_, String>(0),
            )
            .optional()?
        {
            return Ok(Some(PathBuf::from(p)));
        }

        Ok(None)
    }

    pub fn get_ytm_account_status(&self) -> AppResult<YtmAccountStatus> {
        let conn = self.lock()?;
        let row = conn
            .query_row(
                "SELECT signed_in, display_name, handle, email, avatar_url, is_premium, channel_id, data_sync_id
                 FROM ytm_account WHERE id = 1",
                [],
                |row| {
                    Ok(YtmAccountStatus {
                        signed_in: row.get::<_, i64>(0)? != 0,
                        display_name: row.get(1)?,
                        handle: row.get(2)?,
                        email: row.get(3)?,
                        avatar_url: row.get(4)?,
                        is_premium: row.get::<_, i64>(5)? != 0,
                        channel_id: row.get(6)?,
                        data_sync_id: row.get(7)?,
                    })
                },
            )
            .optional()?;
        Ok(row.unwrap_or_default())
    }

    pub fn save_ytm_account(&self, status: &YtmAccountStatus) -> AppResult<YtmAccountStatus> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO ytm_account (id, signed_in, display_name, handle, email, avatar_url, is_premium, channel_id, data_sync_id, updated_at)
             VALUES (1, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(id) DO UPDATE SET
                signed_in = excluded.signed_in,
                display_name = excluded.display_name,
                handle = excluded.handle,
                email = excluded.email,
                avatar_url = excluded.avatar_url,
                is_premium = excluded.is_premium,
                channel_id = excluded.channel_id,
                data_sync_id = excluded.data_sync_id,
                updated_at = excluded.updated_at",
            params![
                if status.signed_in { 1 } else { 0 },
                status.display_name.as_deref(),
                status.handle.as_deref(),
                status.email.as_deref(),
                status.avatar_url.as_deref(),
                if status.is_premium { 1 } else { 0 },
                status.channel_id.as_deref(),
                status.data_sync_id.as_deref(),
                Utc::now().timestamp_millis(),
            ],
        )?;
        Ok(status.clone())
    }

    pub fn save_ytm_cookies(&self, cookies: &[YtmCookie]) -> AppResult<()> {
        let conn = self.lock()?;
        let json = serde_json::to_string(cookies)?;
        let protected = crate::ytmusic::auth::protect_secret(json.as_bytes())?;
        let stored = String::from_utf8(protected)
            .map_err(|e| AppError::Internal(format!("protected cookie payload not utf-8: {e}")))?;
        conn.execute(
            "INSERT INTO ytm_cookies (id, cookies_json, updated_at)
             VALUES (1, ?, ?)
             ON CONFLICT(id) DO UPDATE SET cookies_json = excluded.cookies_json, updated_at = excluded.updated_at",
            params![stored, Utc::now().timestamp_millis()],
        )?;
        Ok(())
    }

    pub fn get_ytm_cookies(&self) -> AppResult<Vec<YtmCookie>> {
        let conn = self.lock()?;
        let stored: Option<String> = conn
            .query_row("SELECT cookies_json FROM ytm_cookies WHERE id = 1", [], |row| {
                row.get(0)
            })
            .optional()?;
        let Some(raw) = stored else {
            return Ok(Vec::new());
        };
        if raw.starts_with(crate::ytmusic::auth::DPAPI_PREFIX) {
            let decrypted = crate::ytmusic::auth::unprotect_secret(raw.as_bytes())?;
            let text = String::from_utf8(decrypted)
                .map_err(|e| AppError::Internal(format!("decrypted cookies not utf-8: {e}")))?;
            return Ok(serde_json::from_str::<Vec<YtmCookie>>(&text).unwrap_or_default());
        }
        if raw.trim_start().starts_with('[') {
            let cookies = serde_json::from_str::<Vec<YtmCookie>>(&raw).unwrap_or_default();
            #[cfg(target_os = "windows")]
            if !cookies.is_empty() {
                if let Ok(json) = serde_json::to_string(&cookies) {
                    if let Ok(protected) = crate::ytmusic::auth::protect_secret(json.as_bytes()) {
                        if let Ok(encrypted_str) = String::from_utf8(protected) {
                            let _ = conn.execute(
                                "UPDATE ytm_cookies SET cookies_json = ?, updated_at = ? WHERE id = 1",
                                params![encrypted_str, Utc::now().timestamp_millis()],
                            );
                        }
                    }
                }
            }
            return Ok(cookies);
        }
        Ok(Vec::new())
    }

    pub fn clear_ytm_account(&self) -> AppResult<YtmAccountStatus> {
        let conn = self.lock()?;
        conn.execute("DELETE FROM ytm_account WHERE id = 1", [])?;
        conn.execute("DELETE FROM ytm_cookies WHERE id = 1", [])?;
        Ok(YtmAccountStatus::default())
    }

    pub fn get_lyrics_cache(&self, track_id: &str) -> AppResult<Option<LyricsResult>> {
        let conn = self.lock()?;
        let row = conn
            .query_row(
                "SELECT track_id, source, kind, synced_json, plain, fetched_at, offset_ms
                 FROM lyrics_cache WHERE track_id = ?",
                params![track_id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, Option<String>>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, Option<String>>(3)?,
                        row.get::<_, Option<String>>(4)?,
                        row.get::<_, i64>(5)?,
                        row.get::<_, i64>(6)?,
                    ))
                },
            )
            .optional()?;

        Ok(row.map(
            |(track_id, source, kind, synced_json, plain, fetched_at, offset_ms)| {
                let lines = synced_json
                    .as_deref()
                    .and_then(|s| serde_json::from_str::<Vec<LyricLine>>(s).ok())
                    .unwrap_or_default();
                LyricsResult {
                    track_id,
                    source,
                    kind,
                    lines,
                    plain,
                    offset_ms,
                    fetched_at,
                }
            },
        ))
    }

    pub fn save_lyrics_cache(&self, lyrics: &LyricsResult) -> AppResult<()> {
        let conn = self.lock()?;
        let synced_json = if lyrics.lines.is_empty() {
            None
        } else {
            Some(serde_json::to_string(&lyrics.lines)?)
        };
        conn.execute(
            "INSERT INTO lyrics_cache (track_id, source, kind, synced_json, plain, word_level, fetched_at, offset_ms)
             VALUES (?, ?, ?, ?, ?, 0, ?, ?)
             ON CONFLICT(track_id) DO UPDATE SET
                source = excluded.source,
                kind = excluded.kind,
                synced_json = excluded.synced_json,
                plain = excluded.plain,
                fetched_at = excluded.fetched_at",
            params![
                lyrics.track_id,
                lyrics.source.as_deref(),
                lyrics.kind,
                synced_json.as_deref(),
                lyrics.plain.as_deref(),
                lyrics.fetched_at,
                lyrics.offset_ms,
            ],
        )?;
        Ok(())
    }

    pub fn set_lyrics_offset(&self, track_id: &str, offset_ms: i64) -> AppResult<i64> {
        let clamped = offset_ms.clamp(-30_000, 30_000);
        let conn = self.lock()?;
        let changed = conn.execute(
            "UPDATE lyrics_cache SET offset_ms = ? WHERE track_id = ?",
            params![clamped, track_id],
        )?;
        if changed == 0 {
            conn.execute(
                "INSERT INTO lyrics_cache (track_id, source, kind, synced_json, plain, word_level, fetched_at, offset_ms)
                 VALUES (?, NULL, 'none', NULL, NULL, 0, 0, ?)",
                params![track_id, clamped],
            )?;
        }
        Ok(clamped)
    }

    pub fn list_local_folders(&self) -> AppResult<Vec<LocalFolder>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT f.path, f.added_at, COUNT(t.id) AS track_count
             FROM local_folders f
             LEFT JOIN local_tracks t ON t.folder = f.path
             GROUP BY f.path
             ORDER BY f.added_at DESC",
        )?;
        let list = stmt
            .query_map([], |row| {
                Ok(LocalFolder {
                    path: row.get(0)?,
                    added_at: row.get(1)?,
                    track_count: row.get(2)?,
                })
            })?
            .filter_map(|r| r.ok())
            .collect();
        Ok(list)
    }

    pub fn add_local_folder(&self, path: &str) -> AppResult<LocalFolder> {
        let clean = path.trim();
        if clean.is_empty() {
            return Err(AppError::InvalidInput("folder path cannot be empty".into()));
        }
        let now = Utc::now().timestamp_millis();
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO local_folders (path, added_at) VALUES (?, ?)
             ON CONFLICT(path) DO NOTHING",
            params![clean, now],
        )?;
        conn.query_row(
            "SELECT f.path, f.added_at, COUNT(t.id)
             FROM local_folders f
             LEFT JOIN local_tracks t ON t.folder = f.path
             WHERE f.path = ?
             GROUP BY f.path",
            params![clean],
            |row| {
                Ok(LocalFolder {
                    path: row.get(0)?,
                    added_at: row.get(1)?,
                    track_count: row.get(2)?,
                })
            },
        )
        .map_err(AppError::from)
    }

    pub fn remove_local_folder(&self, path: &str) -> AppResult<(usize, Vec<String>)> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let covers: Vec<String> = {
            let mut stmt = tx.prepare(
                "SELECT cover FROM local_tracks WHERE folder = ? AND cover IS NOT NULL",
            )?;
            let rows = stmt.query_map(params![path], |r| r.get::<_, String>(0))?;
            rows.filter_map(|r| r.ok()).collect()
        };
        let removed_tracks = tx.execute("DELETE FROM local_tracks WHERE folder = ?", params![path])?;
        tx.execute("DELETE FROM local_folders WHERE path = ?", params![path])?;
        tx.commit()?;
        Ok((removed_tracks, covers))
    }

    pub fn list_local_tracks(&self) -> AppResult<Vec<Track>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, path, title, artist, album, duration_ms, cover
             FROM local_tracks
             ORDER BY lower(artist) ASC, lower(COALESCE(album, '')) ASC, lower(title) ASC",
        )?;
        let tracks = stmt
            .query_map([], |r| {
                let id: String = r.get(0)?;
                let path: String = r.get(1)?;
                let title: String = r.get(2)?;
                let artist: String = r.get(3)?;
                let album: Option<String> = r.get(4)?;
                let duration_ms: Option<i64> = r.get(5)?;
                let cover: Option<String> = r.get(6)?;
                let cover_url = cover.map(|_| crate::media_protocol::media_url("cover", &id));
                Ok(Track {
                    id: id.clone(),
                    provider: "local".to_string(),
                    provider_id: id,
                    title,
                    artists: vec![ArtistRef {
                        id: None,
                        name: artist,
                    }],
                    album: album.map(|name| AlbumRef { id: None, name }),
                    duration_ms,
                    cover_url,
                    is_local: true,
                    local_path: Some(path),
                })
            })?
            .filter_map(|r| r.ok())
            .collect();
        Ok(tracks)
    }

    pub fn local_track_fingerprints(
        &self,
        folder: &str,
    ) -> AppResult<HashMap<String, (String, i64, i64)>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT path, id, size, mtime FROM local_tracks WHERE folder = ?",
        )?;
        let mut map = HashMap::new();
        for row in stmt.query_map(params![folder], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
            ))
        })? {
            if let Ok((path, id, size, mtime)) = row {
                map.insert(path, (id, size, mtime));
            }
        }
        Ok(map)
    }

    pub fn upsert_local_track(&self, rec: &LocalTrackRecord) -> AppResult<Option<String>> {
        let conn = self.lock()?;
        let old_cover: Option<String> = conn
            .query_row(
                "SELECT cover FROM local_tracks WHERE path = ?",
                params![rec.path],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten();
        let now = Utc::now().timestamp_millis();
        conn.execute(
            "INSERT INTO local_tracks (id, path, folder, title, artist, album, duration_ms, cover, format, size, mtime, added_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(path) DO UPDATE SET
                folder = excluded.folder,
                title = excluded.title,
                artist = excluded.artist,
                album = excluded.album,
                duration_ms = excluded.duration_ms,
                cover = excluded.cover,
                format = excluded.format,
                size = excluded.size,
                mtime = excluded.mtime",
            params![
                rec.id,
                rec.path,
                rec.folder,
                rec.title,
                rec.artist,
                rec.album.as_deref(),
                rec.duration_ms,
                rec.cover.as_deref(),
                rec.format,
                rec.size,
                rec.mtime,
                now,
            ],
        )?;
        let stale_cover = old_cover.filter(|prev| rec.cover.as_ref() != Some(prev));
        Ok(stale_cover)
    }

    pub fn delete_local_tracks_by_paths(&self, paths: &[String]) -> AppResult<(usize, Vec<String>)> {
        if paths.is_empty() {
            return Ok((0, Vec::new()));
        }
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let mut count = 0usize;
        let mut covers = Vec::new();
        for p in paths {
            if let Some(cover) = tx
                .query_row(
                    "SELECT cover FROM local_tracks WHERE path = ? AND cover IS NOT NULL",
                    params![p],
                    |r| r.get::<_, String>(0),
                )
                .optional()?
            {
                covers.push(cover);
            }
            count += tx.execute("DELETE FROM local_tracks WHERE path = ?", params![p])?;
        }
        tx.commit()?;
        Ok((count, covers))
    }

    pub fn count_local_tracks(&self) -> AppResult<usize> {
        let conn = self.lock()?;
        let n: i64 = conn.query_row("SELECT COUNT(*) FROM local_tracks", [], |r| r.get(0))?;
        Ok(n.max(0) as usize)
    }

    pub fn resolve_cover_filename(&self, id: &str) -> AppResult<Option<String>> {
        let conn = self.lock()?;
        conn.query_row(
            "SELECT cover FROM local_tracks WHERE id = ?",
            params![id],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()
        .map(|opt| opt.flatten())
        .map_err(AppError::from)
    }

    pub fn list_downloads(&self) -> AppResult<Vec<DownloadItem>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, track_json, format, quality, state, progress, path, error, created_at, updated_at
             FROM downloads
             ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, f64>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, Option<String>>(7)?,
                row.get::<_, i64>(8)?,
                row.get::<_, i64>(9)?,
            ))
        })?;
        let mut items = Vec::new();
        for row in rows {
            let (id, track_json, format, quality, state, progress, path, error, created_at, updated_at) = row?;
            if let Ok(track) = serde_json::from_str::<Track>(&track_json) {
                items.push(DownloadItem {
                    id,
                    track,
                    format,
                    quality,
                    state,
                    progress,
                    path,
                    error,
                    created_at,
                    updated_at,
                });
            }
        }
        Ok(items)
    }

    pub fn upsert_download(&self, item: &DownloadItem) -> AppResult<()> {
        let conn = self.lock()?;
        let track_json = serde_json::to_string(&item.track)?;
        conn.execute(
            "INSERT INTO downloads (id, track_json, format, quality, state, progress, path, error, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(id) DO UPDATE SET
                track_json = excluded.track_json,
                format = excluded.format,
                quality = excluded.quality,
                state = excluded.state,
                progress = excluded.progress,
                path = excluded.path,
                error = excluded.error,
                updated_at = excluded.updated_at",
            params![
                item.id,
                track_json,
                item.format,
                item.quality,
                item.state,
                item.progress,
                item.path.as_deref(),
                item.error.as_deref(),
                item.created_at,
                item.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn update_download_if_exists(&self, item: &DownloadItem) -> AppResult<bool> {
        let conn = self.lock()?;
        let track_json = serde_json::to_string(&item.track)?;
        let rows = conn.execute(
            "UPDATE downloads SET
                track_json = ?,
                format = ?,
                quality = ?,
                state = ?,
                progress = ?,
                path = ?,
                error = ?,
                updated_at = ?
             WHERE id = ?",
            params![
                track_json,
                item.format,
                item.quality,
                item.state,
                item.progress,
                item.path.as_deref(),
                item.error.as_deref(),
                item.updated_at,
                item.id,
            ],
        )?;
        Ok(rows > 0)
    }

    pub fn delete_download(&self, id: &str) -> AppResult<Option<String>> {
        let conn = self.lock()?;
        let path: Option<String> = conn
            .query_row("SELECT path FROM downloads WHERE id = ?", params![id], |r| r.get(0))
            .optional()?
            .flatten();
        conn.execute("DELETE FROM downloads WHERE id = ?", params![id])?;
        Ok(path)
    }

    pub fn recover_interrupted_downloads(&self) -> AppResult<usize> {
        let conn = self.lock()?;
        let updated = conn.execute(
            "UPDATE downloads
             SET state = 'failed',
                 error = 'Interrupted before completion',
                 updated_at = ?
             WHERE state IN ('downloading', 'converting')",
            params![Utc::now().timestamp_millis()],
        )?;
        Ok(updated)
    }

    pub fn get_loudness(&self, track_id: &str) -> AppResult<Option<LoudnessRecord>> {
        let conn = self.lock()?;
        conn.query_row(
            "SELECT track_id, lufs, peak, measured_ms FROM loudness WHERE track_id = ?",
            params![track_id],
            |row| {
                Ok(LoudnessRecord {
                    track_id: row.get(0)?,
                    lufs: row.get(1)?,
                    peak: row.get(2)?,
                    measured_ms: row.get(3)?,
                })
            },
        )
        .optional()
        .map_err(AppError::from)
    }

    pub fn save_loudness(&self, rec: &LoudnessRecord) -> AppResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO loudness (track_id, lufs, peak, measured_ms, updated_at)
             VALUES (?, ?, ?, ?, ?)
             ON CONFLICT(track_id) DO UPDATE SET
                lufs = excluded.lufs,
                peak = excluded.peak,
                measured_ms = excluded.measured_ms,
                updated_at = excluded.updated_at",
            params![
                rec.track_id,
                rec.lufs,
                rec.peak,
                rec.measured_ms,
                Utc::now().timestamp_millis(),
            ],
        )?;
        Ok(())
    }

    pub fn get_queue_state(&self) -> AppResult<Option<QueueSnapshot>> {
        let conn = self.lock()?;
        let json: Option<String> = conn
            .query_row("SELECT json FROM queue_state WHERE id = 1", [], |row| {
                row.get(0)
            })
            .optional()?;
        match json {
            Some(raw) => Ok(serde_json::from_str::<QueueSnapshot>(&raw).ok()),
            None => Ok(None),
        }
    }

    pub fn save_queue_state(&self, snapshot: &QueueSnapshot) -> AppResult<()> {
        let conn = self.lock()?;
        let json = serde_json::to_string(snapshot)?;
        conn.execute(
            "INSERT INTO queue_state (id, position, json, updated_at)
             VALUES (1, ?, ?, ?)
             ON CONFLICT(id) DO UPDATE SET
                position = excluded.position,
                json = excluded.json,
                updated_at = excluded.updated_at",
            params![snapshot.queue_index, json, Utc::now().timestamp_millis()],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{AlbumRef, ArtistRef};

    fn sample_track(id: &str, title: &str, artist: &str) -> Track {
        Track {
            id: id.to_string(),
            provider: "ytmusic".to_string(),
            provider_id: id.to_string(),
            title: title.to_string(),
            artists: vec![ArtistRef {
                id: Some("art-1".into()),
                name: artist.to_string(),
            }],
            album: Some(AlbumRef {
                id: Some("alb-1".into()),
                name: "Night Drive".into(),
            }),
            duration_ms: Some(215_000),
            cover_url: None,
            is_local: false,
            local_path: None,
        }
    }

    #[test]
    fn migrations_are_idempotent() {
        let db = Database::open_in_memory().expect("open db");
        let conn = db.lock().unwrap();
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM schema_migrations", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, MIGRATIONS.len() as i64);
    }

    #[test]
    fn settings_defaults_and_partial_patch() {
        let db = Database::open_in_memory().expect("open db");
        let initial = db.get_settings().unwrap();
        assert_eq!(initial.theme_archetype, "nocturne");
        assert_eq!(initial.ytm_audio_quality, "best_premium");
        assert!(initial.ytm_stream_with_account);

        let mut patch = Map::new();
        patch.insert("themeArchetype".into(), Value::String("aurora".into()));
        patch.insert("mica".into(), Value::Bool(false));
        let mut fx_patch = Map::new();
        fx_patch.insert("preset".into(), Value::String("bass_boost".into()));
        patch.insert("effects".into(), Value::Object(fx_patch));

        let updated = db.update_settings(patch).unwrap();
        assert_eq!(updated.theme_archetype, "aurora");
        assert!(!updated.mica);
        assert_eq!(updated.effects.preset, "bass_boost");
        assert_eq!(updated.effects.speed, 1.0);
    }

    #[test]
    fn playlist_crud_and_cascade_delete() {
        let db = Database::open_in_memory().expect("open db");
        let created = db.create_playlist("Late Night Synth").unwrap();
        assert_eq!(created.name, "Late Night Synth");
        assert_eq!(created.track_count, 0);

        let t1 = sample_track("trk-1", "Midnight Signal", "Kairo");
        let t2 = sample_track("trk-2", "Glass Horizon", "Vesper");
        db.add_track_to_playlist(&created.id, &t1).unwrap();
        let detail = db.add_track_to_playlist(&created.id, &t2).unwrap();
        assert_eq!(detail.tracks.len(), 2);

        let renamed = db.rename_playlist(&created.id, "Neon Drive").unwrap();
        assert_eq!(renamed.name, "Neon Drive");
        assert_eq!(renamed.track_count, 2);

        let after_remove = db.remove_track_from_playlist(&created.id, 0).unwrap();
        assert_eq!(after_remove.tracks.len(), 1);
        assert_eq!(after_remove.tracks[0].id, "trk-2");

        db.delete_playlist(&created.id).unwrap();
        assert!(db.list_playlists().unwrap().is_empty());
    }

    #[test]
    fn likes_toggle_and_library_search() {
        let db = Database::open_in_memory().expect("open db");
        let track = sample_track("trk-99", "Prism Echo", "Aether");

        assert!(db.toggle_like(&track).unwrap());
        assert_eq!(db.get_liked_ids().unwrap(), vec!["trk-99"]);
        assert_eq!(db.list_liked_tracks().unwrap().len(), 1);

        let search = db.search_local_library("prism").unwrap();
        assert_eq!(search.tracks.len(), 1);
        assert_eq!(search.tracks[0].title, "Prism Echo");

        assert!(!db.toggle_like(&track).unwrap());
        assert!(db.get_liked_ids().unwrap().is_empty());
    }

    #[test]
    fn ytm_account_and_cookies_lifecycle() {
        let db = Database::open_in_memory().expect("open db");
        assert!(!db.get_ytm_account_status().unwrap().signed_in);
        assert!(db.get_ytm_cookies().unwrap().is_empty());

        let status = YtmAccountStatus {
            signed_in: true,
            display_name: Some("Alex".into()),
            handle: Some("@alex".into()),
            email: None,
            avatar_url: Some("https://example.com/av.jpg".into()),
            is_premium: true,
            channel_id: Some("UC123".into()),
            data_sync_id: None,
        };
        db.save_ytm_account(&status).unwrap();
        db.save_ytm_cookies(&[YtmCookie {
            name: "__Secure-3PAPISID".into(),
            value: "secret-hash".into(),
            domain: ".youtube.com".into(),
            path: "/".into(),
            secure: true,
            expires: None,
        }])
        .unwrap();

        let loaded = db.get_ytm_account_status().unwrap();
        assert!(loaded.signed_in);
        assert!(loaded.is_premium);
        assert_eq!(loaded.display_name.as_deref(), Some("Alex"));
        assert_eq!(db.get_ytm_cookies().unwrap().len(), 1);

        #[cfg(target_os = "windows")]
        {
            let stored_raw: String = db
                .lock()
                .unwrap()
                .query_row("SELECT cookies_json FROM ytm_cookies WHERE id = 1", [], |row| {
                    row.get(0)
                })
                .unwrap();
            assert!(stored_raw.starts_with(crate::ytmusic::auth::DPAPI_PREFIX));
        }

        // Legacy plaintext migration test
        let legacy_json = r#"[{"name":"SAPISID","value":"legacy-secret","domain":".youtube.com","path":"/","secure":true,"expires":null}]"#;
        db.lock()
            .unwrap()
            .execute(
                "INSERT OR REPLACE INTO ytm_cookies (id, cookies_json, updated_at) VALUES (1, ?, 1)",
                params![legacy_json],
            )
            .unwrap();
        let migrated = db.get_ytm_cookies().unwrap();
        assert_eq!(migrated.len(), 1);
        assert_eq!(migrated[0].value, "legacy-secret");
        #[cfg(target_os = "windows")]
        {
            let stored_after: String = db
                .lock()
                .unwrap()
                .query_row("SELECT cookies_json FROM ytm_cookies WHERE id = 1", [], |row| {
                    row.get(0)
                })
                .unwrap();
            assert!(stored_after.starts_with(crate::ytmusic::auth::DPAPI_PREFIX));
        }

        let cleared = db.clear_ytm_account().unwrap();
        assert!(!cleared.signed_in);
        assert!(db.get_ytm_cookies().unwrap().is_empty());
    }

    #[test]
    fn lyrics_cache_preserves_offset_and_local_folder_crud() {
        let db = Database::open_in_memory().expect("open db");

        let lyrics = LyricsResult {
            track_id: "trk-lrc-1".into(),
            source: Some("LRCLIB".into()),
            kind: "synced".into(),
            lines: vec![LyricLine {
                time_ms: 12_340,
                text: "Midnight signal".into(),
            }],
            plain: Some("Midnight signal".into()),
            offset_ms: 0,
            fetched_at: 1000,
        };
        db.save_lyrics_cache(&lyrics).unwrap();
        assert_eq!(db.set_lyrics_offset("trk-lrc-1", 400).unwrap(), 400);

        // Re-saving fetched lyrics preserves the user's timing offset
        db.save_lyrics_cache(&LyricsResult {
            fetched_at: 2000,
            ..lyrics
        })
        .unwrap();
        let cached = db.get_lyrics_cache("trk-lrc-1").unwrap().unwrap();
        assert_eq!(cached.offset_ms, 400);
        assert_eq!(cached.lines.len(), 1);

        let folder = db.add_local_folder(r"C:\Music\Synth").unwrap();
        assert_eq!(folder.track_count, 0);
        db.upsert_local_track(&LocalTrackRecord {
            id: "local-1".into(),
            path: r"C:\Music\Synth\track.flac".into(),
            folder: r"C:\Music\Synth".into(),
            title: "Neon".into(),
            artist: "Kairo".into(),
            album: Some("Night".into()),
            duration_ms: Some(180_000),
            cover: Some("local-1.jpg".into()),
            format: "flac".into(),
            size: 1024,
            mtime: 100,
        })
        .unwrap();

        let tracks = db.list_local_tracks().unwrap();
        assert_eq!(tracks.len(), 1);
        assert_eq!(
            tracks[0].cover_url.as_deref(),
            Some(crate::media_protocol::media_url("cover", "local-1").as_str())
        );
        assert_eq!(db.resolve_cover_filename("local-1").unwrap().as_deref(), Some("local-1.jpg"));

        let (removed, covers) = db.remove_local_folder(r"C:\Music\Synth").unwrap();
        assert_eq!(removed, 1);
        assert_eq!(covers, vec!["local-1.jpg"]);
        assert!(db.list_local_tracks().unwrap().is_empty());
    }

    #[test]
    fn corrupt_setting_row_falls_back_per_key_and_unknown_keys_rejected() {
        let db = Database::open_in_memory().expect("open db");
        let mut patch = Map::new();
        patch.insert("themeArchetype".into(), Value::String("aurora".into()));
        patch.insert("volume".into(), Value::Number(serde_json::Number::from_f64(0.5).unwrap()));
        db.update_settings(patch).unwrap();

        // Insert a corrupt value for volume directly in SQLite
        db.lock()
            .unwrap()
            .execute(
                "INSERT OR REPLACE INTO settings (key, value) VALUES ('volume', '\"not-a-number\"')",
                [],
            )
            .unwrap();

        let loaded = db.get_settings().unwrap();
        assert_eq!(loaded.theme_archetype, "aurora");
        assert!((loaded.volume - AppSettings::default().volume).abs() < 1e-6);

        let mut bad_patch = Map::new();
        bad_patch.insert("nonExistentKey".into(), Value::Bool(true));
        assert!(db.update_settings(bad_patch).is_err());
    }

    #[test]
    fn recover_interrupted_downloads_marks_active_jobs_failed() {
        let db = Database::open_in_memory().expect("open db");
        let t1 = sample_track("dl-1", "Track One", "Kairo");
        let t2 = sample_track("dl-2", "Track Two", "Kairo");
        let t3 = sample_track("dl-3", "Track Three", "Kairo");
        let mk = |track: Track, state: &str| DownloadItem {
            id: track.id.clone(),
            track,
            format: "mp3".into(),
            quality: "best_premium".into(),
            state: state.into(),
            progress: 0.5,
            path: None,
            error: None,
            created_at: 1000,
            updated_at: 1000,
        };
        db.upsert_download(&mk(t1, "downloading")).unwrap();
        db.upsert_download(&mk(t2, "converting")).unwrap();
        db.upsert_download(&mk(t3, "completed")).unwrap();

        let recovered = db.recover_interrupted_downloads().unwrap();
        assert_eq!(recovered, 2);

        let all = db.list_downloads().unwrap();
        let by_id: HashMap<_, _> = all.into_iter().map(|d| (d.id.clone(), d)).collect();
        assert_eq!(by_id["dl-1"].state, "failed");
        assert_eq!(
            by_id["dl-1"].error.as_deref(),
            Some("Interrupted before completion")
        );
        assert_eq!(by_id["dl-2"].state, "failed");
        assert_eq!(by_id["dl-3"].state, "completed");
    }

    #[test]
    fn downloads_and_loudness_crud() {
        let db = Database::open_in_memory().expect("open db");
        let track = sample_track("dl-vid-1", "Offline Echo", "Kairo");
        let item = DownloadItem {
            id: track.id.clone(),
            track: track.clone(),
            format: "original".into(),
            quality: "best_premium".into(),
            state: "completed".into(),
            progress: 1.0,
            path: Some(r"C:\Music\Offline Echo.m4a".into()),
            error: None,
            created_at: 1000,
            updated_at: 2000,
        };
        db.upsert_download(&item).unwrap();
        let list = db.list_downloads().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].state, "completed");

        let removed_path = db.delete_download("dl-vid-1").unwrap();
        assert_eq!(removed_path.as_deref(), Some(r"C:\Music\Offline Echo.m4a"));
        assert!(db.list_downloads().unwrap().is_empty());

        db.save_loudness(&LoudnessRecord {
            track_id: "dl-vid-1".into(),
            lufs: -12.4,
            peak: -0.5,
            measured_ms: 15_000,
        })
        .unwrap();
        let lufs = db.get_loudness("dl-vid-1").unwrap().unwrap();
        assert!((lufs.lufs - (-12.4)).abs() < 1e-6);
    }

    #[test]
    fn queue_state_save_and_restore_round_trip() {
        let db = Database::open_in_memory().expect("open db");
        assert!(db.get_queue_state().unwrap().is_none());

        let snapshot = QueueSnapshot {
            queue: vec![
                sample_track("q-1", "First", "Kairo"),
                sample_track("q-2", "Second", "Aether"),
            ],
            queue_index: 1,
            position_secs: 42.5,
            shuffle: true,
            repeat: "all".into(),
        };
        db.save_queue_state(&snapshot).unwrap();

        let restored = db.get_queue_state().unwrap().expect("queue snapshot");
        assert_eq!(restored.queue.len(), 2);
        assert_eq!(restored.queue[1].id, "q-2");
        assert_eq!(restored.queue_index, 1);
        assert!((restored.position_secs - 42.5).abs() < 1e-6);
        assert!(restored.shuffle);
        assert_eq!(restored.repeat, "all");
    }

    #[test]
    fn reorder_playlist_track_handles_duplicates_and_clamps_bounds() {
        let db = Database::open_in_memory().expect("open db");
        let pl = db.create_playlist("Dupes").unwrap();
        let trk_a = sample_track("trk-a", "Alpha", "Artist");
        let trk_b = sample_track("trk-b", "Beta", "Artist");

        db.add_track_to_playlist(&pl.id, &trk_a).unwrap();
        db.add_track_to_playlist(&pl.id, &trk_a).unwrap();
        db.add_track_to_playlist(&pl.id, &trk_b).unwrap();

        let reordered = db.reorder_playlist_track(&pl.id, 0, 1).unwrap();
        let ids: Vec<&str> = reordered.tracks.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, vec!["trk-a", "trk-a", "trk-b"]);

        let conn = db.lock().unwrap();
        let mut stmt = conn
            .prepare("SELECT position FROM playlist_tracks WHERE playlist_id = ? ORDER BY position ASC")
            .unwrap();
        let positions: Vec<i64> = stmt
            .query_map(params![pl.id], |r| r.get(0))
            .unwrap()
            .filter_map(|r| r.ok())
            .collect();
        assert_eq!(positions, vec![0, 1, 2]);
        drop(stmt);
        drop(conn);

        // Out-of-bounds target clamps cleanly to end
        let clamped = db.reorder_playlist_track(&pl.id, 0, 99).unwrap();
        let ids_clamped: Vec<&str> = clamped.tracks.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids_clamped, vec!["trk-a", "trk-b", "trk-a"]);
    }

    #[test]
    fn search_local_library_escapes_wildcards_and_folds_unicode() {
        let db = Database::open_in_memory().expect("open db");
        let t_pct = sample_track("t-pct", "100% Pure", "Artist");
        let t_other = sample_track("t-other", "1000 Pure", "Artist");
        let t_under = sample_track("t-under", "track_01", "Artist");
        let t_under_other = sample_track("t-under-2", "trackX01", "Artist");
        let t_unicode = sample_track("t-uni", "Été Indien", "Joe Dassin");

        for t in [&t_pct, &t_other, &t_under, &t_under_other, &t_unicode] {
            db.record_play(t, 10_000, false).unwrap();
        }

        let res_pct = db.search_local_library("100%").unwrap();
        assert_eq!(
            res_pct.tracks.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            vec!["t-pct"]
        );

        let res_under = db.search_local_library("track_01").unwrap();
        assert_eq!(
            res_under.tracks.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            vec!["t-under"]
        );

        let res_uni = db.search_local_library("été").unwrap();
        assert_eq!(
            res_uni.tracks.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            vec!["t-uni"]
        );
    }

    #[test]
    fn set_like_is_idempotent_across_both_states() {
        let db = Database::open_in_memory().expect("open db");
        let track = sample_track("trk-set-like", "Signal", "Kairo");

        assert!(!db.set_like(&track, false).unwrap());
        assert!(db.get_liked_ids().unwrap().is_empty());

        assert!(db.set_like(&track, true).unwrap());
        assert!(db.set_like(&track, true).unwrap());
        assert_eq!(db.get_liked_ids().unwrap(), vec!["trk-set-like"]);

        assert!(!db.set_like(&track, false).unwrap());
        assert!(db.get_liked_ids().unwrap().is_empty());
    }
}
