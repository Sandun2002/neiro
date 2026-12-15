use serde_json::{Map, Value};
use tauri::{AppHandle, Manager, State};

use crate::db::Database;
use crate::error::AppResult;
use crate::models::{
    AppInfo, AppSettings, HistoryEntry, LibrarySearchResult, PlaylistDetail, PlaylistSummary,
    Track, WindowRuntimeState, YtmAccountStatus,
};
use crate::window::{self, WindowManager};

pub fn suggested_performance_mode(threads: usize) -> String {
    if threads <= 4 {
        "low".to_string()
    } else {
        "balanced".to_string()
    }
}

#[tauri::command]
pub fn app_get_info(app: AppHandle, db: State<'_, Database>) -> AppInfo {
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    AppInfo {
        name: "Neiro".to_string(),
        version: app.package_info().version.to_string(),
        platform: std::env::consts::OS.to_string(),
        mica_supported: window::mica_supported(),
        cpu_threads: threads,
        suggested_performance: suggested_performance_mode(threads),
        db_path: db.path().display().to_string(),
    }
}

#[tauri::command]
pub fn settings_get(db: State<'_, Database>) -> AppResult<AppSettings> {
    db.get_settings()
}

#[tauri::command]
pub fn settings_update(
    app: AppHandle,
    db: State<'_, Database>,
    patch: Map<String, Value>,
) -> AppResult<AppSettings> {
    let mica_changed = patch.get("mica").and_then(|v| v.as_bool());
    let updated = db.update_settings(patch)?;
    if let Some(mica) = mica_changed {
        if let Some(win) = app.get_webview_window("main") {
            window::apply_mica(&win, mica);
        }
    }
    Ok(updated)
}

#[tauri::command]
pub fn window_set_mini_mode(app: AppHandle, enable: bool) -> AppResult<WindowRuntimeState> {
    window::set_mini_mode(&app, enable)
}

#[tauri::command]
pub fn window_get_state(mgr: State<'_, WindowManager>) -> WindowRuntimeState {
    mgr.state.lock().map(|g| g.clone()).unwrap_or_default()
}

#[tauri::command]
pub fn playlists_list(db: State<'_, Database>) -> AppResult<Vec<PlaylistSummary>> {
    db.list_playlists()
}

#[tauri::command]
pub fn playlist_get(db: State<'_, Database>, id: String) -> AppResult<PlaylistDetail> {
    db.get_playlist(&id)
}

#[tauri::command]
pub fn playlist_create(db: State<'_, Database>, name: String) -> AppResult<PlaylistSummary> {
    db.create_playlist(&name)
}

#[tauri::command]
pub fn playlist_rename(
    db: State<'_, Database>,
    id: String,
    name: String,
) -> AppResult<PlaylistSummary> {
    db.rename_playlist(&id, &name)
}

#[tauri::command]
pub fn playlist_delete(db: State<'_, Database>, id: String) -> AppResult<()> {
    db.delete_playlist(&id)
}

#[tauri::command]
pub fn playlist_add_track(
    db: State<'_, Database>,
    playlist_id: String,
    track: Track,
) -> AppResult<PlaylistDetail> {
    db.add_track_to_playlist(&playlist_id, &track)
}

#[tauri::command]
pub fn playlist_remove_track(
    db: State<'_, Database>,
    playlist_id: String,
    position: i64,
) -> AppResult<PlaylistDetail> {
    db.remove_track_from_playlist(&playlist_id, position)
}

#[tauri::command]
pub fn playlist_reorder_track(
    db: State<'_, Database>,
    playlist_id: String,
    from_pos: i64,
    to_pos: i64,
) -> AppResult<PlaylistDetail> {
    db.reorder_playlist_track(&playlist_id, from_pos, to_pos)
}

#[tauri::command]
pub fn library_liked_ids(db: State<'_, Database>) -> AppResult<Vec<String>> {
    db.get_liked_ids()
}

#[tauri::command]
pub fn library_liked(db: State<'_, Database>) -> AppResult<Vec<Track>> {
    db.list_liked_tracks()
}

#[tauri::command]
pub fn library_toggle_like(db: State<'_, Database>, track: Track) -> AppResult<bool> {
    db.toggle_like(&track)
}

#[tauri::command]
pub fn library_history(db: State<'_, Database>, limit: Option<i64>) -> AppResult<Vec<HistoryEntry>> {
    db.list_history(limit.unwrap_or(50))
}

#[tauri::command]
pub fn library_record_play(
    db: State<'_, Database>,
    track: Track,
    ms_played: i64,
    skipped: bool,
) -> AppResult<()> {
    db.record_play(&track, ms_played, skipped)
}

#[tauri::command]
pub fn library_clear_history(db: State<'_, Database>) -> AppResult<()> {
    db.clear_history()
}

#[tauri::command]
pub fn library_search(db: State<'_, Database>, query: String) -> AppResult<LibrarySearchResult> {
    db.search_local_library(&query)
}

#[tauri::command]
pub fn ytm_account_status(db: State<'_, Database>) -> AppResult<YtmAccountStatus> {
    db.get_ytm_account_status()
}

#[tauri::command]
pub fn ytm_account_disconnect(db: State<'_, Database>) -> AppResult<YtmAccountStatus> {
    db.clear_ytm_account()
}
