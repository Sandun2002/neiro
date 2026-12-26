use serde_json::{Map, Value};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;

use crate::audio_cache::DiskAudioCache;
use crate::db::Database;
use crate::downloads::{self, DownloadManager};
use crate::error::{AppError, AppResult};
use crate::local;
use crate::lyrics;
use crate::media_protocol::AudioBufferCache;
use crate::models::{
    AlbumDetail, AppInfo, AppSettings, ArtistDetail, AudioCacheStats, DownloadItem, HistoryEntry,
    HomeFeed, HomeShelf, LibrarySearchResult, LocalFolder, LoudnessRecord, LyricsResult,
    NetworkStatus, PlaylistDetail, PlaylistPage, PlaylistSummary, PresencePayload, QueueSnapshot,
    RemotePlaylistDetail, RemotePlaylistSummary, ScanSummary, SearchResults, StreamMeta,
    ToolDiagnostics, ToolsUpdateResult, Track, WindowRuntimeState, YtmAccountStatus,
};
use crate::presence::PresenceManager;
use crate::window::{self, WindowManager};
use crate::ytmusic::{auth, signin, YtMusicService};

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
pub async fn settings_update(
    app: AppHandle,
    db: State<'_, Database>,
    patch: Map<String, Value>,
) -> AppResult<AppSettings> {
    let mica_changed = patch.get("mica").and_then(|v| v.as_bool());
    let cache_cap_changed = patch.get("audioCacheMaxMb").is_some();
    let quality_changed =
        patch.contains_key("ytmAudioQuality") || patch.contains_key("ytmStreamWithAccount");
    let updated = db.update_settings(patch)?;
    if let Some(mica) = mica_changed {
        if let Some(win) = app.get_webview_window("main") {
            window::apply_mica(&win, mica);
        }
    }
    if cache_cap_changed {
        if let Some(disk_cache) = app.try_state::<DiskAudioCache>() {
            disk_cache.enforce_cap(updated.audio_cache_max_mb).await;
        }
    }
    if quality_changed {
        if let Some(buffer_cache) = app.try_state::<AudioBufferCache>() {
            buffer_cache.clear().await;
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
pub async fn library_liked(app: AppHandle) -> AppResult<Vec<Track>> {
    tokio::task::spawn_blocking(move || app.state::<Database>().list_liked_tracks())
        .await
        .map_err(|e| AppError::Internal(format!("library_liked task failed: {e}")))?
}

fn sync_like_to_ytm(app: &AppHandle, db: &Database, track: &Track, liked: bool) {
    if track.provider == "ytmusic" && !track.provider_id.is_empty() {
        let should_sync = db
            .get_settings()
            .map(|s| s.ytm_sync_likes)
            .unwrap_or(false)
            && db
                .get_ytm_account_status()
                .map(|a| a.signed_in)
                .unwrap_or(false);
        if should_sync {
            let video_id = track.provider_id.clone();
            let app_clone = app.clone();
            tauri::async_runtime::spawn(async move {
                let db_state = app_clone.state::<Database>();
                let ytm_state = app_clone.state::<YtMusicService>();
                let _ = ytm_state.set_like(&db_state, &video_id, liked).await;
            });
        }
    }
}

#[tauri::command]
pub fn library_toggle_like(
    app: AppHandle,
    db: State<'_, Database>,
    track: Track,
) -> AppResult<bool> {
    let liked = db.toggle_like(&track)?;
    sync_like_to_ytm(&app, &db, &track, liked);
    Ok(liked)
}

#[tauri::command]
pub fn library_set_like(
    app: AppHandle,
    db: State<'_, Database>,
    track: Track,
    liked: bool,
) -> AppResult<bool> {
    let saved = db.set_like(&track, liked)?;
    sync_like_to_ytm(&app, &db, &track, saved);
    Ok(saved)
}

#[tauri::command]
pub async fn library_history(app: AppHandle, limit: Option<i64>) -> AppResult<Vec<HistoryEntry>> {
    let lim = limit.unwrap_or(50);
    tokio::task::spawn_blocking(move || app.state::<Database>().list_history(lim))
        .await
        .map_err(|e| AppError::Internal(format!("library_history task failed: {e}")))?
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
pub async fn library_search(app: AppHandle, query: String) -> AppResult<LibrarySearchResult> {
    tokio::task::spawn_blocking(move || app.state::<Database>().search_local_library(&query))
        .await
        .map_err(|e| AppError::Internal(format!("library_search task failed: {e}")))?
}

#[tauri::command]
pub async fn provider_home(
    db: State<'_, Database>,
    ytm: State<'_, YtMusicService>,
) -> AppResult<Vec<HomeShelf>> {
    ytm.home(&db).await
}

#[tauri::command]
pub async fn ytm_get_home_feed(
    db: State<'_, Database>,
    ytm: State<'_, YtMusicService>,
    params: Option<String>,
) -> AppResult<HomeFeed> {
    ytm.home_feed(&db, params.as_deref()).await
}

#[tauri::command]
pub async fn ytm_get_home_continuation(
    db: State<'_, Database>,
    ytm: State<'_, YtMusicService>,
    continuation: String,
) -> AppResult<HomeFeed> {
    ytm.home_continuation(&db, &continuation).await
}

#[tauri::command]
pub async fn provider_search(
    db: State<'_, Database>,
    ytm: State<'_, YtMusicService>,
    query: String,
    filter: Option<String>,
) -> AppResult<SearchResults> {
    ytm.search(&db, &query, filter.as_deref()).await
}

#[tauri::command]
pub async fn provider_suggest(
    db: State<'_, Database>,
    ytm: State<'_, YtMusicService>,
    query: String,
) -> AppResult<Vec<String>> {
    ytm.suggest(&db, &query).await
}

#[tauri::command]
pub async fn provider_album(
    db: State<'_, Database>,
    ytm: State<'_, YtMusicService>,
    browse_id: String,
) -> AppResult<AlbumDetail> {
    ytm.album(&db, &browse_id).await
}

#[tauri::command]
pub async fn provider_artist(
    db: State<'_, Database>,
    ytm: State<'_, YtMusicService>,
    browse_id: String,
) -> AppResult<ArtistDetail> {
    ytm.artist(&db, &browse_id).await
}

#[tauri::command]
pub async fn provider_playlist(
    db: State<'_, Database>,
    ytm: State<'_, YtMusicService>,
    browse_id: String,
) -> AppResult<RemotePlaylistDetail> {
    ytm.playlist(&db, &browse_id).await
}

#[tauri::command]
pub async fn provider_playlist_continuation(
    db: State<'_, Database>,
    ytm: State<'_, YtMusicService>,
    continuation: String,
    fallback_cover: Option<String>,
) -> AppResult<PlaylistPage> {
    ytm.playlist_continuation(&db, &continuation, fallback_cover.as_deref())
        .await
}

#[tauri::command]
pub async fn provider_library_playlists(
    db: State<'_, Database>,
    ytm: State<'_, YtMusicService>,
) -> AppResult<Vec<RemotePlaylistSummary>> {
    ytm.library_playlists(&db).await
}

#[tauri::command]
pub async fn provider_radio(
    db: State<'_, Database>,
    ytm: State<'_, YtMusicService>,
    video_id: String,
) -> AppResult<Vec<Track>> {
    ytm.radio(&db, &video_id).await
}

fn mime_for_audio_path(path: &std::path::Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("mp3") => "audio/mpeg",
        Some("flac") => "audio/flac",
        Some("webm") | Some("opus") => "audio/webm",
        Some("ogg") => "audio/ogg",
        Some("wav") => "audio/wav",
        Some("m4a") | Some("mp4") | Some("aac") => "audio/mp4",
        _ => "application/octet-stream",
    }
}

#[tauri::command]
pub async fn player_resolve_stream(
    db: State<'_, Database>,
    ytm: State<'_, YtMusicService>,
    disk_cache: State<'_, DiskAudioCache>,
    buffer_cache: State<'_, crate::media_protocol::AudioBufferCache>,
    video_id: String,
    quality_override: Option<String>,
) -> AppResult<StreamMeta> {
    if let Ok(Some(local_path)) = db.resolve_media_path(&video_id) {
        if local_path.exists() {
            return Ok(StreamMeta {
                video_id: video_id.clone(),
                stream_url: crate::media_protocol::media_url("local", &video_id),
                mime: mime_for_audio_path(&local_path).to_string(),
                bitrate_kbps: None,
                codec: Some("offline".to_string()),
                format_id: None,
                is_premium_stream: false,
                duration_ms: None,
                loudness_db: None,
                resolved_quality: None,
            });
        }
    }

    buffer_cache.pin_video(&video_id).await;

    let settings = db.get_settings()?;
    let account = db.get_ytm_account_status().unwrap_or_default();
    let allow_premium =
        settings.ytm_stream_with_account && account.signed_in && account.is_premium;
    let is_auto = settings.ytm_audio_quality == "auto";
    let explicit_tier = quality_override
        .as_deref()
        .and_then(crate::media_protocol::normalize_quality_tier);

    // Check disk cache: in auto mode without an explicit override, accept best cached tier first.
    if is_auto && explicit_tier.is_none() {
        for &tier in crate::media_protocol::auto_disk_cache_tiers(allow_premium) {
            let tier_premium = tier == "best_premium" && allow_premium;
            if let Some((_, cached)) = disk_cache.lookup(&video_id, tier, tier_premium).await {
                let base_url = crate::media_protocol::media_url("stream", &cached.video_id);
                return Ok(StreamMeta {
                    video_id: cached.video_id,
                    stream_url: format!("{base_url}?q={tier}"),
                    mime: cached.mime,
                    bitrate_kbps: cached.bitrate_kbps,
                    codec: cached.codec,
                    format_id: cached.format_id,
                    is_premium_stream: cached.is_premium_stream,
                    duration_ms: cached.duration_ms,
                    loudness_db: cached.loudness_db,
                    resolved_quality: Some(tier.to_string()),
                });
            }
        }
    } else {
        let lookup_tier = explicit_tier
            .or_else(|| crate::media_protocol::normalize_quality_tier(&settings.ytm_audio_quality))
            .unwrap_or("best_premium");
        let lookup_premium = lookup_tier == "best_premium" && allow_premium;
        if let Some((_, cached)) = disk_cache
            .lookup(&video_id, lookup_tier, lookup_premium)
            .await
        {
            let base_url = crate::media_protocol::media_url("stream", &cached.video_id);
            let stream_url = if explicit_tier.is_some() {
                format!("{base_url}?q={lookup_tier}")
            } else {
                base_url
            };
            return Ok(StreamMeta {
                video_id: cached.video_id,
                stream_url,
                mime: cached.mime,
                bitrate_kbps: cached.bitrate_kbps,
                codec: cached.codec,
                format_id: cached.format_id,
                is_premium_stream: cached.is_premium_stream,
                duration_ms: cached.duration_ms,
                loudness_db: cached.loudness_db,
                resolved_quality: Some(lookup_tier.to_string()),
            });
        }
    }

    let effective_tier = explicit_tier.unwrap_or_else(|| {
        if is_auto {
            crate::media_protocol::recommended_abr_quality(allow_premium)
        } else {
            crate::media_protocol::normalize_quality_tier(&settings.ytm_audio_quality)
                .unwrap_or("best_premium")
        }
    });

    let info = ytm
        .resolve_stream_with_quality(&video_id, &settings, &db, Some(effective_tier))
        .await?;
    let base_url = crate::media_protocol::media_url("stream", &info.video_id);
    let stream_url = if is_auto || explicit_tier.is_some() {
        format!("{base_url}?q={effective_tier}")
    } else {
        base_url
    };
    Ok(StreamMeta {
        video_id: info.video_id,
        stream_url,
        mime: info.mime,
        bitrate_kbps: info.bitrate_kbps,
        codec: info.codec,
        format_id: info.format_id,
        is_premium_stream: info.is_premium_stream,
        duration_ms: info.duration_ms,
        loudness_db: info.loudness_db,
        resolved_quality: Some(effective_tier.to_string()),
    })
}

#[tauri::command]
pub fn player_get_network_status(db: State<'_, Database>) -> NetworkStatus {
    let settings = db.get_settings().unwrap_or_default();
    let account = db.get_ytm_account_status().unwrap_or_default();
    let allow_premium =
        settings.ytm_stream_with_account && account.signed_in && account.is_premium;
    let (bytes_per_sec, recommended_quality, sample_count) =
        crate::media_protocol::bandwidth_status(allow_premium);
    NetworkStatus {
        bytes_per_sec,
        recommended_quality: recommended_quality.to_string(),
        sample_count,
    }
}

#[tauri::command]
pub async fn player_warm_stream(app: AppHandle, video_id: String) -> AppResult<()> {
    crate::media_protocol::warm_first_chunk(&app, &video_id).await;
    Ok(())
}

#[tauri::command]
pub fn cache_get_stats(disk_cache: State<'_, DiskAudioCache>) -> AudioCacheStats {
    disk_cache.stats()
}

#[tauri::command]
pub async fn cache_clear(disk_cache: State<'_, DiskAudioCache>) -> AppResult<AudioCacheStats> {
    disk_cache.clear().await
}

#[tauri::command]
pub async fn cache_check_available(
    db: State<'_, Database>,
    disk_cache: State<'_, DiskAudioCache>,
    buffer_cache: State<'_, crate::media_protocol::AudioBufferCache>,
    video_ids: Vec<String>,
) -> AppResult<Vec<String>> {
    let settings = db.get_settings().unwrap_or_default();
    let account = db.get_ytm_account_status().unwrap_or_default();
    let expect_premium = crate::audio_cache::expects_premium_stream(&settings, &account);
    let mut available = Vec::new();
    for id in video_ids {
        if id.is_empty() {
            continue;
        }
        if let Ok(Some(local_path)) = db.resolve_media_path(&id) {
            if local_path.exists() {
                available.push(id);
                continue;
            }
        }
        if buffer_cache.has_complete_video(&id).await {
            available.push(id);
            continue;
        }
        if settings.ytm_audio_quality == "auto" {
            let allow_premium =
                settings.ytm_stream_with_account && account.signed_in && account.is_premium;
            let mut found = false;
            for &tier in crate::media_protocol::auto_disk_cache_tiers(allow_premium) {
                let tier_premium = tier == "best_premium" && allow_premium;
                if disk_cache.lookup(&id, tier, tier_premium).await.is_some() {
                    found = true;
                    break;
                }
            }
            if found {
                available.push(id);
            }
        } else if disk_cache
            .lookup(&id, &settings.ytm_audio_quality, expect_premium)
            .await
            .is_some()
        {
            available.push(id);
        }
    }
    Ok(available)
}

#[tauri::command]
pub async fn ytm_report_playback(
    db: State<'_, Database>,
    ytm: State<'_, YtMusicService>,
    video_id: String,
    event: String,
    elapsed_secs: f64,
    cpn: String,
) -> AppResult<()> {
    ytm.report_playback(&db, &video_id, &event, elapsed_secs, &cpn)
        .await
}

#[tauri::command]
pub fn ytm_account_status(db: State<'_, Database>) -> AppResult<YtmAccountStatus> {
    db.get_ytm_account_status()
}

#[tauri::command]
pub async fn ytm_open_signin(app: AppHandle) -> AppResult<()> {
    signin::open_signin_window(app).await
}

#[tauri::command]
pub async fn ytm_finish_signin(app: AppHandle) -> AppResult<YtmAccountStatus> {
    signin::capture_and_finish_signin(&app).await
}

#[tauri::command]
pub async fn ytm_import_cookies(
    app: AppHandle,
    db: State<'_, Database>,
    ytm: State<'_, YtMusicService>,
    raw_text: String,
) -> AppResult<YtmAccountStatus> {
    let cookies = auth::parse_cookies_input(&raw_text);
    let status = ytm.verify_and_save_cookies(&db, cookies).await?;
    if let Some(buffer_cache) = app.try_state::<AudioBufferCache>() {
        buffer_cache.clear().await;
    }
    if status.is_premium {
        if let Some(disk_cache) = app.try_state::<DiskAudioCache>() {
            disk_cache.purge_non_premium_best().await;
        }
    }
    let _ = app.emit("neiro:ytm-account", &status);
    Ok(status)
}

#[tauri::command]
pub async fn ytm_refresh_account(
    app: AppHandle,
    db: State<'_, Database>,
    ytm: State<'_, YtMusicService>,
) -> AppResult<YtmAccountStatus> {
    let was_premium = db
        .get_ytm_account_status()
        .map(|a| a.is_premium)
        .unwrap_or(false);
    let status = ytm.refresh_account(&db).await?;
    if status.is_premium && !was_premium {
        ytm.stream_cache.clear().await;
        if let Some(buffer_cache) = app.try_state::<AudioBufferCache>() {
            buffer_cache.clear().await;
        }
        if let Some(disk_cache) = app.try_state::<DiskAudioCache>() {
            disk_cache.purge_non_premium_best().await;
        }
    }
    let _ = app.emit("neiro:ytm-account", &status);
    Ok(status)
}

#[tauri::command]
pub async fn ytm_account_disconnect(
    app: AppHandle,
    db: State<'_, Database>,
    ytm: State<'_, YtMusicService>,
) -> AppResult<YtmAccountStatus> {
    ytm.stream_cache.clear().await;
    if let Some(buffer_cache) = app.try_state::<AudioBufferCache>() {
        buffer_cache.clear().await;
    }
    let status = db.clear_ytm_account()?;
    let _ = app.emit("neiro:ytm-account", &status);
    Ok(status)
}

#[tauri::command]
pub async fn lyrics_get(
    db: State<'_, Database>,
    ytm: State<'_, YtMusicService>,
    track: Track,
    force_refresh: Option<bool>,
) -> AppResult<LyricsResult> {
    lyrics::fetch_lyrics(&ytm.client, &db, &track, force_refresh.unwrap_or(false)).await
}

#[tauri::command]
pub fn lyrics_set_offset(
    db: State<'_, Database>,
    track_id: String,
    offset_ms: i64,
) -> AppResult<i64> {
    lyrics::set_offset(&db, &track_id, offset_ms)
}

#[tauri::command]
pub fn local_folders(db: State<'_, Database>) -> AppResult<Vec<LocalFolder>> {
    db.list_local_folders()
}

#[tauri::command]
pub async fn local_pick_folder(app: AppHandle) -> AppResult<Option<String>> {
    let picked = tokio::task::spawn_blocking(move || {
        app.dialog()
            .file()
            .set_title("Choose a music folder")
            .blocking_pick_folder()
    })
    .await
    .map_err(|e| AppError::Internal(format!("folder picker task failed: {e}")))?;

    Ok(picked.and_then(|fp| fp.into_path().ok()).map(|p| p.to_string_lossy().into_owned()))
}

#[tauri::command]
pub async fn local_add_folder(app: AppHandle, path: String) -> AppResult<ScanSummary> {
    let clean = local::normalize_folder_path(&path);
    if clean.is_empty() {
        return Err(AppError::InvalidInput("folder path cannot be empty".into()));
    }
    if !std::path::Path::new(&clean).is_dir() {
        return Err(AppError::InvalidInput(format!("not a directory: {clean}")));
    }

    let scan_lock = app.state::<local::LocalScanLock>();
    let _guard = scan_lock.0.lock().await;

    let app_clone = app.clone();
    let summary = tokio::task::spawn_blocking(move || {
        let db = app_clone.state::<Database>();
        let existing = db.list_local_folders()?;
        let mut target = clean.clone();
        let mut child_folders_to_remove: Vec<String> = Vec::new();
        for f in &existing {
            let f_norm = local::normalize_folder_path(&f.path);
            let same = if cfg!(windows) {
                f_norm.eq_ignore_ascii_case(&clean)
            } else {
                f_norm == clean
            };
            if same {
                target = f.path.clone();
                break;
            }
            if local::is_subpath_of(&clean, &f.path) {
                return Err(AppError::InvalidInput(
                    "Folder is already covered by an existing music folder".into(),
                ));
            }
            if local::is_subpath_of(&f.path, &clean) {
                child_folders_to_remove.push(f.path.clone());
            }
        }
        let app_data = app_clone
            .path()
            .app_data_dir()
            .map_err(|e| AppError::Internal(format!("app_data_dir unavailable: {e}")))?;
        for child in child_folders_to_remove {
            if let Ok((_, covers)) = db.remove_local_folder(&child) {
                if !covers.is_empty() {
                    local::remove_cover_files(&app_data, &covers);
                }
            }
        }
        db.add_local_folder(&target)?;
        local::scan_folder(&db, &app_data, &target)
    })
    .await
    .map_err(|e| AppError::Internal(format!("scan task failed: {e}")))??;

    let _ = app.emit("neiro:local-library", &summary);
    Ok(summary)
}

#[tauri::command]
pub async fn local_remove_folder(app: AppHandle, path: String) -> AppResult<usize> {
    let scan_lock = app.state::<local::LocalScanLock>();
    let _guard = scan_lock.0.lock().await;
    let app_clone = app.clone();
    tokio::task::spawn_blocking(move || {
        let db = app_clone.state::<Database>();
        let mut target = path.clone();
        if let Ok(folders) = db.list_local_folders() {
            let clean = local::normalize_folder_path(&path);
            if let Some(matched) = folders.into_iter().find(|f| {
                let f_norm = local::normalize_folder_path(&f.path);
                if cfg!(windows) {
                    f.path.eq_ignore_ascii_case(&path) || f_norm.eq_ignore_ascii_case(&clean)
                } else {
                    f.path == path || f_norm == clean
                }
            }) {
                target = matched.path;
            }
        }
        let (removed, covers) = db.remove_local_folder(&target)?;
        if !covers.is_empty() {
            if let Ok(app_data) = app_clone.path().app_data_dir() {
                local::remove_cover_files(&app_data, &covers);
            }
        }
        Ok::<usize, AppError>(removed)
    })
    .await
    .map_err(|e| AppError::Internal(format!("remove folder task failed: {e}")))?
}

#[tauri::command]
pub async fn local_rescan(app: AppHandle) -> AppResult<ScanSummary> {
    let scan_lock = app.state::<local::LocalScanLock>();
    let _guard = scan_lock.0.lock().await;
    let app_clone = app.clone();
    let summary = tokio::task::spawn_blocking(move || {
        let db = app_clone.state::<Database>();
        let app_data = app_clone
            .path()
            .app_data_dir()
            .map_err(|e| AppError::Internal(format!("app_data_dir unavailable: {e}")))?;
        local::scan_all_folders(&db, &app_data)
    })
    .await
    .map_err(|e| AppError::Internal(format!("rescan task failed: {e}")))??;

    let _ = app.emit("neiro:local-library", &summary);
    Ok(summary)
}

#[tauri::command]
pub fn local_tracks(db: State<'_, Database>) -> AppResult<Vec<Track>> {
    db.list_local_tracks()
}

#[tauri::command]
pub fn downloads_list(db: State<'_, Database>) -> AppResult<Vec<DownloadItem>> {
    db.list_downloads()
}

#[tauri::command]
pub async fn downloads_start(
    app: AppHandle,
    track: Track,
    format: Option<String>,
) -> AppResult<DownloadItem> {
    downloads::start_download(app, track, format).await
}

#[tauri::command]
pub fn downloads_cancel(mgr: State<'_, DownloadManager>, id: String) {
    mgr.cancel(&id);
}

#[tauri::command]
pub fn downloads_remove(
    db: State<'_, Database>,
    mgr: State<'_, DownloadManager>,
    id: String,
    delete_file: Option<bool>,
) -> AppResult<()> {
    mgr.cancel(&id);
    if let Some(path) = db.delete_download(&id)? {
        if delete_file.unwrap_or(false) {
            let _ = std::fs::remove_file(path);
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn downloads_choose_folder(app: AppHandle) -> AppResult<Option<String>> {
    let picked = tokio::task::spawn_blocking(move || {
        app.dialog()
            .file()
            .set_title("Choose offline downloads folder")
            .blocking_pick_folder()
    })
    .await
    .map_err(|e| AppError::Internal(format!("folder picker failed: {e}")))?;

    Ok(picked
        .and_then(|fp| fp.into_path().ok())
        .map(|p| p.to_string_lossy().into_owned()))
}

#[tauri::command]
pub fn loudness_get(db: State<'_, Database>, track_id: String) -> AppResult<Option<LoudnessRecord>> {
    db.get_loudness(&track_id)
}

#[tauri::command]
pub fn loudness_save(db: State<'_, Database>, rec: LoudnessRecord) -> AppResult<()> {
    db.save_loudness(&rec)
}

#[tauri::command]
pub async fn presence_update(
    app: AppHandle,
    db: State<'_, Database>,
    payload: Option<PresencePayload>,
) -> AppResult<()> {
    let enabled = db.get_settings().map(|s| s.discord_rpc).unwrap_or(false);
    let _ = tokio::task::spawn_blocking(move || {
        let mgr = app.state::<PresenceManager>();
        mgr.update_sync(payload, enabled);
    })
    .await;
    Ok(())
}

#[tauri::command]
pub fn queue_get(db: State<'_, Database>) -> AppResult<Option<QueueSnapshot>> {
    db.get_queue_state()
}

#[tauri::command]
pub fn queue_save(db: State<'_, Database>, snapshot: QueueSnapshot) -> AppResult<()> {
    db.save_queue_state(&snapshot)
}

async fn probe_tool(binary: &std::path::Path, arg: &str) -> (bool, Option<String>) {
    let mut cmd = tokio::process::Command::new(binary);
    cmd.kill_on_drop(true);
    #[cfg(target_os = "windows")]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.arg(arg);

    match tokio::time::timeout(std::time::Duration::from_secs(3), cmd.output()).await {
        Ok(Ok(out)) if out.status.success() => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let first_line = stdout
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .map(str::to_string);
            (true, first_line)
        }
        _ => (false, None),
    }
}

#[tauri::command]
pub async fn app_check_tools() -> ToolDiagnostics {
    let ytdlp_bin = crate::tools::ytdlp_binary();
    let ffmpeg_bin = crate::tools::ffmpeg_binary();
    let ytdlp_src = if crate::tools::is_managed_binary(&ytdlp_bin) {
        " (managed)"
    } else {
        " (PATH)"
    };
    let ffmpeg_src = if crate::tools::is_managed_binary(&ffmpeg_bin) {
        " (managed)"
    } else {
        " (PATH)"
    };

    let (
        (ytdlp_available, ytdlp_ver),
        (ffmpeg_available, ffmpeg_ver),
        (deno_available, deno_ver),
        (node_available, node_ver),
        (qjs_available, qjs_ver),
    ) = tokio::join!(
        probe_tool(&ytdlp_bin, "--version"),
        probe_tool(&ffmpeg_bin, "-version"),
        probe_tool(std::path::Path::new("deno"), "--version"),
        probe_tool(std::path::Path::new("node"), "--version"),
        probe_tool(std::path::Path::new("qjs"), "--version"),
    );

    let js_note = if deno_available {
        deno_ver
            .map(|v| format!(" · JS: {v}"))
            .unwrap_or_else(|| " · JS: deno".to_string())
    } else if node_available {
        node_ver
            .map(|v| format!(" · JS: node {v}"))
            .unwrap_or_else(|| " · JS: node".to_string())
    } else if qjs_available {
        qjs_ver
            .map(|v| format!(" · JS: quickjs {v}"))
            .unwrap_or_else(|| " · JS: quickjs".to_string())
    } else {
        " · JS runtime missing (install deno/node)".to_string()
    };

    let ytdlp_version = if ytdlp_available {
        Some(format!(
            "{}{}{}",
            ytdlp_ver.unwrap_or_else(|| "unknown".to_string()),
            ytdlp_src,
            js_note
        ))
    } else {
        None
    };

    let ffmpeg_version = if ffmpeg_available {
        Some(format!(
            "{}{}",
            ffmpeg_ver.unwrap_or_else(|| "unknown".to_string()),
            ffmpeg_src
        ))
    } else {
        None
    };

    ToolDiagnostics {
        ytdlp_available,
        ytdlp_version,
        ffmpeg_available,
        ffmpeg_version,
    }
}

#[tauri::command]
pub async fn app_update_tools(
    app: AppHandle,
    force: Option<bool>,
) -> AppResult<ToolsUpdateResult> {
    crate::tools::check_and_update_tools(&app, force.unwrap_or(true)).await
}

#[tauri::command]
pub fn set_taskbar_playback_state(app: AppHandle, is_playing: bool, has_track: bool) {
    crate::taskbar::update_taskbar_playback_state(&app, is_playing, has_track);
}
