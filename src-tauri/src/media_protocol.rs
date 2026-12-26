use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use tauri::http::{header, Method, Request, Response, StatusCode};
use tauri::{AppHandle, Manager, UriSchemeResponder};
use tokio::sync::{Notify, RwLock};

use crate::audio_cache::{expects_premium_stream, CachedTrackMeta, DiskAudioCache};
use crate::db::Database;
use crate::local;
use crate::models::{AppSettings, StreamInfo};
use crate::ytmusic::YtMusicService;

const ACTIVATION_WINDOW_MS: i64 = 4_500;
const INITIAL_CHUNK_BYTES: u64 = 64 * 1024;
const MIN_BG_CHUNK_BYTES: u64 = 64 * 1024;
const DEFAULT_BG_CHUNK_BYTES: u64 = 256 * 1024;
const MAX_BG_CHUNK_BYTES: u64 = 512 * 1024;
const MAX_CHUNK_BYTES: u64 = 2 * 1024 * 1024;

fn next_adaptive_chunk_bytes(current: u64, elapsed_ms: u64, succeeded: bool) -> u64 {
    if !succeeded || elapsed_ms > 4_000 {
        (current / 2).max(MIN_BG_CHUNK_BYTES)
    } else if elapsed_ms < 1_500 {
        (current * 2).min(MAX_BG_CHUNK_BYTES)
    } else {
        current.clamp(MIN_BG_CHUNK_BYTES, MAX_BG_CHUNK_BYTES)
    }
}
const MAX_CACHED_TRACKS: usize = 8;
const MAX_RAM_BUFFER_BYTES: u64 = 64 * 1024 * 1024;
const MAX_SEEK_CACHE_CHUNKS: usize = 4;
const MAX_SEEK_CACHE_BYTES: usize = 8 * 1024 * 1024;
const SHORT_SEEK_WAIT_WINDOW_BYTES: u64 = 384 * 1024;
const SHORT_SEEK_WAIT_DEADLINE_MS: u64 = 4_000;
const MEDIA_CACHE_CONTROL: &str = "private, max-age=3600";
const ABR_STALE_MS: i64 = 10 * 60 * 1000;
const ABR_MIN_SAMPLE_BYTES: u64 = 16 * 1024;
const ABR_EWMA_ALPHA: f64 = 0.3;

#[derive(Default)]
struct BandwidthState {
    ewma_bps: f64,
    sample_count: u32,
    last_updated_ms: i64,
}

static BANDWIDTH_ESTIMATOR: std::sync::OnceLock<std::sync::Mutex<BandwidthState>> =
    std::sync::OnceLock::new();

fn bandwidth_state() -> &'static std::sync::Mutex<BandwidthState> {
    BANDWIDTH_ESTIMATOR.get_or_init(|| std::sync::Mutex::new(BandwidthState::default()))
}

pub(crate) fn normalize_quality_tier(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "low" => Some("low"),
        "normal" => Some("normal"),
        "high" => Some("high"),
        "best_premium" | "premium" => Some("best_premium"),
        _ => None,
    }
}

pub fn record_bandwidth_sample(bytes: u64, elapsed_ms: u64) {
    if bytes < ABR_MIN_SAMPLE_BYTES || elapsed_ms == 0 {
        return;
    }
    let rate = ((bytes as f64) / (elapsed_ms as f64 / 1000.0)).clamp(1_000.0, 50_000_000.0);
    let now = Utc::now().timestamp_millis();
    if let Ok(mut st) = bandwidth_state().lock() {
        let stale = st.sample_count == 0 || now.saturating_sub(st.last_updated_ms) > ABR_STALE_MS;
        st.ewma_bps = if stale {
            rate
        } else {
            ABR_EWMA_ALPHA * rate + (1.0 - ABR_EWMA_ALPHA) * st.ewma_bps
        };
        st.sample_count = st.sample_count.saturating_add(1);
        st.last_updated_ms = now;
    }
}

pub fn bandwidth_status(allow_premium: bool) -> (f64, &'static str, u32) {
    let now = Utc::now().timestamp_millis();
    let (bps, count, stale) = match bandwidth_state().lock() {
        Ok(st) => (
            st.ewma_bps,
            st.sample_count,
            st.sample_count == 0 || now.saturating_sub(st.last_updated_ms) > ABR_STALE_MS,
        ),
        Err(_) => (0.0, 0, true),
    };
    let quality = select_abr_quality_for_bps(if stale { None } else { Some(bps) }, allow_premium);
    (if stale { 0.0 } else { bps }, quality, count)
}

pub fn select_abr_quality_for_bps(ewma_bps: Option<f64>, allow_premium: bool) -> &'static str {
    let Some(bps) = ewma_bps else {
        return if allow_premium {
            "best_premium"
        } else {
            "high"
        };
    };
    if bps < 22_000.0 {
        "low"
    } else if bps < 48_000.0 {
        "normal"
    } else if bps < 90_000.0 {
        "high"
    } else if allow_premium {
        "best_premium"
    } else {
        "high"
    }
}

pub fn recommended_abr_quality(allow_premium: bool) -> &'static str {
    bandwidth_status(allow_premium).1
}

pub fn auto_disk_cache_tiers(allow_premium: bool) -> &'static [&'static str] {
    if allow_premium {
        &["best_premium", "high", "normal", "low"]
    } else {
        &["high", "normal", "low"]
    }
}

pub struct SeekCacheEntry {
    pub content_type: String,
    pub total_size: Option<u64>,
    pub bytes: Vec<u8>,
}

pub struct TrackBufferState {
    pub video_id: String,
    pub data: Vec<u8>,
    pub total_size: Option<u64>,
    pub mime: String,
    pub complete: bool,
    pub failed: bool,
    pub downloading: bool,
    pub seek_cache: HashMap<u64, SeekCacheEntry>,
    pub seek_cache_order: VecDeque<u64>,
}

impl TrackBufferState {
    fn insert_seek_chunk(
        &mut self,
        offset: u64,
        content_type: String,
        total_size: Option<u64>,
        bytes: Vec<u8>,
    ) {
        if bytes.is_empty() || bytes.len() > MAX_SEEK_CACHE_BYTES {
            return;
        }
        self.seek_cache.insert(
            offset,
            SeekCacheEntry {
                content_type,
                total_size,
                bytes,
            },
        );
        self.seek_cache_order.retain(|&k| k != offset);
        self.seek_cache_order.push_back(offset);

        while self.seek_cache.len() > MAX_SEEK_CACHE_CHUNKS
            || self
                .seek_cache
                .values()
                .map(|e| e.bytes.len())
                .sum::<usize>()
                > MAX_SEEK_CACHE_BYTES
        {
            if let Some(oldest) = self.seek_cache_order.pop_front() {
                self.seek_cache.remove(&oldest);
            } else {
                break;
            }
        }
    }
}

pub struct TrackBuffer {
    pub inner: RwLock<TrackBufferState>,
    pub init_lock: tokio::sync::Mutex<()>,
    pub notify: Notify,
    pub cancelled: AtomicBool,
}

impl TrackBuffer {
    fn new(video_id: String, mime: String) -> Self {
        Self {
            inner: RwLock::new(TrackBufferState {
                video_id,
                data: Vec::new(),
                total_size: None,
                mime,
                complete: false,
                failed: false,
                downloading: false,
                seek_cache: HashMap::new(),
                seek_cache_order: VecDeque::new(),
            }),
            init_lock: tokio::sync::Mutex::new(()),
            notify: Notify::new(),
            cancelled: AtomicBool::new(false),
        }
    }
}

fn key_matches_video(key: &str, video_id: &str) -> bool {
    key == video_id
        || key
            .strip_prefix(video_id)
            .is_some_and(|rest| rest.starts_with(':'))
}

fn video_id_from_key(key: &str) -> &str {
    key.split_once(':').map(|(id, _)| id).unwrap_or(key)
}

fn make_etag(id: &str, total_size: Option<u64>) -> String {
    format!("\"neiro-{id}-{}\"", total_size.unwrap_or(0))
}

type BufferCacheMap = (HashMap<String, Arc<TrackBuffer>>, VecDeque<String>);

#[derive(Default)]
pub struct AudioBufferCache {
    entries: RwLock<BufferCacheMap>,
    pinned_video_id: RwLock<Option<String>>,
    retry_tokens: RwLock<HashMap<String, String>>,
}

impl AudioBufferCache {
    pub async fn pin_video(&self, video_id: &str) {
        let mut guard = self.pinned_video_id.write().await;
        *guard = Some(video_id.to_string());
    }

    pub async fn get_or_create(&self, key: &str, mime: &str) -> Arc<TrackBuffer> {
        {
            let mut guard = self.entries.write().await;
            if let Some(buf) = guard.0.get(key).map(Arc::clone) {
                if guard.1.back().map(String::as_str) != Some(key) {
                    guard.1.retain(|k| k != key);
                    guard.1.push_back(key.to_string());
                }
                return buf;
            }
            let pinned = self.pinned_video_id.read().await.clone();
            while guard.1.len() >= MAX_CACHED_TRACKS {
                let evict_idx = guard.1.iter().position(|k| {
                    pinned
                        .as_deref()
                        .map(|p| !key_matches_video(k, p))
                        .unwrap_or(true)
                });
                let Some(idx) = evict_idx else {
                    // Do not evict the currently pinned active track.
                    break;
                };
                if let Some(oldest) = guard.1.remove(idx) {
                    if let Some(evicted) = guard.0.remove(&oldest) {
                        evicted.cancelled.store(true, Ordering::Relaxed);
                        evicted.notify.notify_waiters();
                    }
                }
            }
            let vid = video_id_from_key(key).to_string();
            let buf = Arc::new(TrackBuffer::new(vid, mime.to_string()));
            guard.0.insert(key.to_string(), Arc::clone(&buf));
            guard.1.push_back(key.to_string());
            buf
        }
    }

    pub async fn get(&self, key: &str) -> Option<Arc<TrackBuffer>> {
        {
            let guard = self.entries.read().await;
            if !guard.0.contains_key(key) {
                return None;
            }
            if guard.1.back().map(String::as_str) == Some(key) {
                return guard.0.get(key).map(Arc::clone);
            }
        }
        let mut guard = self.entries.write().await;
        let buf = guard.0.get(key).map(Arc::clone)?;
        if guard.1.back().map(String::as_str) != Some(key) {
            guard.1.retain(|k| k != key);
            guard.1.push_back(key.to_string());
        }
        Some(buf)
    }

    pub async fn reset_failed_for_video(&self, video_id: &str) -> bool {
        let guard = self.entries.read().await;
        let mut has_incomplete = false;
        for (k, buf) in &guard.0 {
            if key_matches_video(k, video_id) {
                let mut state = buf.inner.write().await;
                if !state.complete {
                    has_incomplete = true;
                    state.failed = false;
                }
            }
        }
        has_incomplete
    }

    pub async fn has_complete_video(&self, video_id: &str) -> bool {
        let guard = self.entries.read().await;
        for (k, buf) in &guard.0 {
            if key_matches_video(k, video_id) {
                let state = buf.inner.read().await;
                if state.complete && !state.data.is_empty() {
                    return true;
                }
            }
        }
        false
    }

    pub async fn remove(&self, key: &str) {
        let mut guard = self.entries.write().await;
        if let Some(removed) = guard.0.remove(key) {
            removed.cancelled.store(true, Ordering::Relaxed);
            removed.notify.notify_waiters();
        }
        guard.1.retain(|k| k != key);
    }

    pub async fn remove_video(&self, video_id: &str) {
        let mut guard = self.entries.write().await;
        let keys: Vec<String> = guard
            .0
            .keys()
            .filter(|k| key_matches_video(k, video_id))
            .cloned()
            .collect();
        for key in &keys {
            if let Some(removed) = guard.0.remove(key) {
                removed.cancelled.store(true, Ordering::Relaxed);
                removed.notify.notify_waiters();
            }
        }
        guard.1.retain(|k| !key_matches_video(k, video_id));
    }

    pub async fn claim_retry_token(&self, video_id: &str, token: &str) -> bool {
        let mut guard = self.retry_tokens.write().await;
        if guard.get(video_id).map(String::as_str) == Some(token) {
            return false;
        }
        if guard.len() >= 64 {
            guard.clear();
        }
        guard.insert(video_id.to_string(), token.to_string());
        true
    }

    pub async fn clear(&self) {
        let mut guard = self.entries.write().await;
        for buf in guard.0.values() {
            buf.cancelled.store(true, Ordering::Relaxed);
            buf.notify.notify_waiters();
        }
        guard.0.clear();
        guard.1.clear();
        drop(guard);
        self.retry_tokens.write().await.clear();
    }
}

pub fn media_url(kind: &str, id: &str) -> String {
    #[cfg(target_os = "windows")]
    {
        format!("http://neiro-media.localhost/{kind}/{id}")
    }
    #[cfg(not(target_os = "windows"))]
    {
        format!("neiro-media://localhost/{kind}/{id}")
    }
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_media_route(uri: &str) -> Option<(String, String)> {
    let parsed = url::Url::parse(uri).ok()?;
    let host = parsed.host_str().unwrap_or_default();
    let path = parsed.path().trim_start_matches('/');
    let (kind, raw_id) = if host == "localhost" || host == "neiro-media.localhost" {
        match path.split_once('/') {
            Some((k, rest)) => (k.to_string(), rest.to_string()),
            None => (path.to_string(), String::new()),
        }
    } else {
        (host.to_string(), path.to_string())
    };
    Some((kind, percent_decode(&raw_id)))
}

pub fn handle_media_request_async(
    app: AppHandle,
    request: Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    tauri::async_runtime::spawn(async move {
        let response = dispatch_media_request(&app, request).await;
        responder.respond(response);
    });
}

async fn dispatch_media_request(app: &AppHandle, request: Request<Vec<u8>>) -> Response<Vec<u8>> {
    let is_head = request.method() == Method::HEAD;
    let resp = dispatch_media_request_inner(app, request).await;
    if is_head {
        strip_body_for_head(resp)
    } else {
        resp
    }
}

fn strip_body_for_head(resp: Response<Vec<u8>>) -> Response<Vec<u8>> {
    let (parts, _) = resp.into_parts();
    Response::from_parts(parts, Vec::new())
}

async fn dispatch_media_request_inner(
    app: &AppHandle,
    request: Request<Vec<u8>>,
) -> Response<Vec<u8>> {
    let cors_origin = allowed_origin(
        request
            .headers()
            .get(header::ORIGIN)
            .and_then(|v| v.to_str().ok()),
    );

    if request.method() == Method::OPTIONS {
        return Response::builder()
            .status(StatusCode::NO_CONTENT)
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, cors_origin)
            .header(header::ACCESS_CONTROL_ALLOW_METHODS, "GET, HEAD, OPTIONS")
            .header(header::ACCESS_CONTROL_ALLOW_HEADERS, "Range, Content-Type")
            .header(
                header::ACCESS_CONTROL_EXPOSE_HEADERS,
                "Content-Length, Content-Range, Accept-Ranges",
            )
            .header(header::ACCESS_CONTROL_MAX_AGE, "86400")
            .body(Vec::new())
            .unwrap_or_default();
    }

    let uri = request.uri().to_string();
    let Some((kind, id)) = parse_media_route(&uri) else {
        return json_error_with_origin(StatusCode::BAD_REQUEST, "invalid uri", cors_origin);
    };

    if kind == "health" {
        return json_response_with_origin(
            StatusCode::OK,
            r#"{"ok":true,"scheme":"neiro-media"}"#,
            cors_origin,
        );
    }

    let range_header = request
        .headers()
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());

    if kind == "local" {
        if id.is_empty() {
            return json_error_with_origin(StatusCode::BAD_REQUEST, "missing track id", cors_origin);
        }
        let Some(db) = app.try_state::<Database>() else {
            return json_error_with_origin(
                StatusCode::INTERNAL_SERVER_ERROR,
                "db unavailable",
                cors_origin,
            );
        };
        let path = match db.resolve_media_path(&id) {
            Ok(Some(p)) => p,
            Ok(None) => {
                return json_error_with_origin(StatusCode::NOT_FOUND, "media not found", cors_origin)
            }
            Err(e) => {
                return json_error_with_origin(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    e.to_string(),
                    cors_origin,
                )
            }
        };
        return serve_file_with_range(&path, Some(&id), range_header.as_deref(), cors_origin).await;
    }

    if kind == "stream" {
        let parsed_url = url::Url::parse(&uri).ok();
        let hard_retry_token = parsed_url.as_ref().and_then(|p| {
            p.query_pairs()
                .find(|(k, _)| k == "hard_retry")
                .map(|(_, v)| v.into_owned())
                .filter(|v| !v.is_empty())
        });
        let soft_retry_token = parsed_url.as_ref().and_then(|p| {
            p.query_pairs()
                .find(|(k, _)| k == "retry")
                .map(|(_, v)| v.into_owned())
                .filter(|v| !v.is_empty())
        });

        let mut prefer_fresh = false;
        if let Some(tok) = hard_retry_token {
            prefer_fresh = true;
            let scoped_tok = format!("hard:{tok}");
            let should_invalidate = if let Some(cache) = app.try_state::<AudioBufferCache>() {
                cache.claim_retry_token(&id, &scoped_tok).await
            } else {
                true
            };
            if should_invalidate {
                if let Some(cache) = app.try_state::<AudioBufferCache>() {
                    cache.remove_video(&id).await;
                }
                if let Some(disk_cache) = app.try_state::<DiskAudioCache>() {
                    disk_cache.remove(&id).await;
                }
                if let Some(ytm) = app.try_state::<YtMusicService>() {
                    ytm.invalidate_stream(&id).await;
                }
            }
        } else if let Some(tok) = soft_retry_token {
            // Soft retry preserves DiskAudioCache and completed RAM buffers.
            prefer_fresh = true;
            let scoped_tok = format!("soft:{tok}");
            let should_process = if let Some(cache) = app.try_state::<AudioBufferCache>() {
                cache.claim_retry_token(&id, &scoped_tok).await
            } else {
                true
            };
            if should_process {
                let is_complete = if let Some(cache) = app.try_state::<AudioBufferCache>() {
                    let _ = cache.reset_failed_for_video(&id).await;
                    cache.has_complete_video(&id).await
                } else {
                    false
                };
                if !is_complete {
                    if let Some(ytm) = app.try_state::<YtMusicService>() {
                        ytm.invalidate_stream(&id).await;
                    }
                }
            }
        }
        let low_bw = parsed_url
            .as_ref()
            .is_some_and(|p| p.query_pairs().any(|(k, v)| k == "low_bw" && v == "1"));
        let explicit_q = parsed_url.as_ref().and_then(|p| {
            p.query_pairs()
                .find(|(k, _)| k == "q")
                .and_then(|(_, v)| normalize_quality_tier(&v))
        });
        let quality_override = if low_bw { Some("low") } else { explicit_q };
        return serve_remote_stream(
            app,
            &id,
            range_header.as_deref(),
            cors_origin,
            quality_override,
            prefer_fresh,
        )
        .await;
    }

    if kind == "cover" {
        if id.is_empty() {
            return json_error_with_origin(StatusCode::BAD_REQUEST, "missing track id", cors_origin);
        }
        let Some(db) = app.try_state::<Database>() else {
            return json_error_with_origin(
                StatusCode::INTERNAL_SERVER_ERROR,
                "db unavailable",
                cors_origin,
            );
        };
        let Ok(app_data) = app.path().app_data_dir() else {
            return json_error_with_origin(
                StatusCode::INTERNAL_SERVER_ERROR,
                "app_data_dir unavailable",
                cors_origin,
            );
        };
        let filename = match db.resolve_cover_filename(&id) {
            Ok(Some(f)) => f,
            Ok(None) => {
                return json_error_with_origin(StatusCode::NOT_FOUND, "cover not found", cors_origin)
            }
            Err(e) => {
                return json_error_with_origin(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    e.to_string(),
                    cors_origin,
                )
            }
        };
        let cover_path = local::covers_dir(&app_data).join(filename);
        let cover_read_path = cover_path.clone();
        let Ok(Ok(bytes)) = tokio::task::spawn_blocking(move || std::fs::read(&cover_read_path)).await
        else {
            return json_error_with_origin(
                StatusCode::NOT_FOUND,
                "cover file missing",
                cors_origin,
            );
        };
        let mime = guess_mime(&cover_path);
        return Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, mime)
            .header(header::CONTENT_LENGTH, bytes.len().to_string())
            .header(header::CACHE_CONTROL, "public, max-age=86400")
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, cors_origin)
            .body(bytes)
            .unwrap_or_else(|_| {
                json_error_with_origin(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "response build",
                    cors_origin,
                )
            });
    }

    json_error_with_origin(StatusCode::NOT_FOUND, "unknown media host", cors_origin)
}

async fn serve_remote_stream(
    app: &AppHandle,
    video_id: &str,
    range_header: Option<&str>,
    cors_origin: &'static str,
    quality_override: Option<&str>,
    prefer_fresh: bool,
) -> Response<Vec<u8>> {
    let Some(db) = app.try_state::<Database>() else {
        return json_error_with_origin(
            StatusCode::INTERNAL_SERVER_ERROR,
            "db unavailable",
            cors_origin,
        );
    };
    let settings = match db.get_settings() {
        Ok(s) => s,
        Err(e) => {
            return json_error_with_origin(
                StatusCode::INTERNAL_SERVER_ERROR,
                e.to_string(),
                cors_origin,
            )
        }
    };
    let account = db.get_ytm_account_status().unwrap_or_default();
    let allow_premium =
        settings.ytm_stream_with_account && account.signed_in && account.is_premium;
    let is_auto_mode = settings.ytm_audio_quality == "auto";
    let temp_low_stepdown = quality_override == Some("low") && settings.ytm_audio_quality != "low";

    // Pin active track so pre-warming never evicts the currently playing buffer.
    if let Some(buffer_cache) = app.try_state::<AudioBufferCache>() {
        buffer_cache.pin_video(video_id).await;
    }

    // 0. Instant Spotify-style bounded disk cache hit (0 network, < 1ms)
    if let Some(disk_cache) = app.try_state::<DiskAudioCache>() {
        if is_auto_mode && quality_override.is_none() {
            for &tier in auto_disk_cache_tiers(allow_premium) {
                let tier_premium = tier == "best_premium" && allow_premium;
                if let Some((audio_path, meta)) =
                    disk_cache.lookup(video_id, tier, tier_premium).await
                {
                    return serve_file_with_range_inner(
                        &audio_path,
                        Some(&meta.mime),
                        Some(video_id),
                        range_header,
                        cors_origin,
                    )
                    .await;
                }
            }
        } else {
            let lookup_quality = quality_override.unwrap_or(settings.ytm_audio_quality.as_str());
            let lookup_premium = lookup_quality == "best_premium" && allow_premium;
            if let Some((audio_path, meta)) = disk_cache
                .lookup(video_id, lookup_quality, lookup_premium)
                .await
            {
                return serve_file_with_range_inner(
                    &audio_path,
                    Some(&meta.mime),
                    Some(video_id),
                    range_header,
                    cors_origin,
                )
                .await;
            }
        }
    }

    let effective_quality: &'static str = if let Some(q) = quality_override {
        normalize_quality_tier(q).unwrap_or("high")
    } else if is_auto_mode {
        recommended_abr_quality(allow_premium)
    } else {
        normalize_quality_tier(&settings.ytm_audio_quality).unwrap_or("best_premium")
    };
    let effective_premium = effective_quality == "best_premium" && allow_premium;
    let commit_to_disk = !temp_low_stepdown;

    let Some(ytm) = app.try_state::<YtMusicService>() else {
        return json_error_with_origin(
            StatusCode::INTERNAL_SERVER_ERROR,
            "ytmusic service unavailable",
            cors_origin,
        );
    };
    let Some(buffer_cache) = app.try_state::<AudioBufferCache>() else {
        return json_error_with_origin(
            StatusCode::INTERNAL_SERVER_ERROR,
            "audio buffer cache unavailable",
            cors_origin,
        );
    };

    let buffer_key = format!("{video_id}:{effective_quality}:{effective_premium}");

    // 1. Fast path: serve directly from progressive RAM buffer if requested start is buffered.
    if let Some(buf) = buffer_cache.get(&buffer_key).await {
        let mut need_bg = false;
        let mut wait_for_bg = false;
        let resolved_range;
        {
            let mut state = buf.inner.write().await;
            let known_total = state
                .total_size
                .or_else(|| state.complete.then_some(state.data.len() as u64));
            resolved_range = match range_header {
                None => Some((0, None)),
                Some(hdr) => parse_requested_range(Some(hdr)).or_else(|| {
                    known_total.and_then(|total| parse_range(hdr, total).map(|(s, e)| (s, Some(e))))
                }),
            };
            if let Some((req_start, req_end_opt)) = resolved_range {
                let buffered_len = state.data.len() as u64;
                if state.complete || buffered_len > req_start {
                    let slice_resp = build_buffered_response(
                        &state,
                        req_start,
                        req_end_opt,
                        range_header.is_some(),
                        cors_origin,
                    );
                    if !state.complete && !state.downloading && !state.failed {
                        state.downloading = true;
                        need_bg = true;
                    }
                    drop(state);
                    if need_bg {
                        spawn_background_fill(
                            app.clone(),
                            video_id.to_string(),
                            buffer_key.clone(),
                            Arc::clone(&buf),
                            None,
                            effective_quality,
                            commit_to_disk,
                        );
                    }
                    return slice_resp;
                }
                if state.failed && !state.downloading && buffered_len > 0 {
                    state.failed = false;
                    state.downloading = true;
                    need_bg = true;
                    wait_for_bg = req_start <= buffered_len.saturating_add(SHORT_SEEK_WAIT_WINDOW_BYTES);
                } else if state.downloading
                    && req_start <= buffered_len.saturating_add(SHORT_SEEK_WAIT_WINDOW_BYTES)
                {
                    wait_for_bg = true;
                } else if !state.complete
                    && !state.downloading
                    && !state.failed
                    && buffered_len > 0
                    && state.total_size.is_none_or(|t| t <= MAX_RAM_BUFFER_BYTES)
                {
                    state.downloading = true;
                    need_bg = true;
                }

                // Serve repeated far-ahead seeks directly from per-track seek cache.
                if !wait_for_bg && !state.complete && buffered_len <= req_start {
                    if let Some((&offset, entry)) = state.seek_cache.iter().find(|(&off, e)| {
                        req_start >= off && req_start < off.saturating_add(e.bytes.len() as u64)
                    }) {
                        let rel_start = (req_start - offset) as usize;
                        let available_end = offset + entry.bytes.len() as u64 - 1;
                        let end = match req_end_opt {
                            Some(e) => e
                                .min(available_end)
                                .min(req_start.saturating_add(MAX_CHUNK_BYTES - 1)),
                            None => available_end
                                .min(req_start.saturating_add(MAX_CHUNK_BYTES - 1)),
                        };
                        let rel_end = (end - offset) as usize;
                        let slice = entry.bytes[rel_start..=rel_end].to_vec();
                        let total = entry.total_size.or(state.total_size);
                        let total_str = total
                            .map(|t| t.to_string())
                            .unwrap_or_else(|| "*".to_string());
                        let etag = make_etag(&state.video_id, total);
                        let content_type = entry.content_type.clone();
                        drop(state);
                        if need_bg {
                            spawn_background_fill(
                                app.clone(),
                                video_id.to_string(),
                                buffer_key.clone(),
                                Arc::clone(&buf),
                                None,
                                effective_quality,
                                commit_to_disk,
                            );
                        }
                        return Response::builder()
                            .status(StatusCode::PARTIAL_CONTENT)
                            .header(header::CONTENT_TYPE, content_type)
                            .header(header::ACCEPT_RANGES, "bytes")
                            .header(header::CACHE_CONTROL, MEDIA_CACHE_CONTROL)
                            .header(header::ETAG, etag)
                            .header(header::CONTENT_LENGTH, slice.len().to_string())
                            .header(
                                header::CONTENT_RANGE,
                                format!("bytes {req_start}-{end}/{total_str}"),
                            )
                            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, cors_origin)
                            .header(
                                header::ACCESS_CONTROL_EXPOSE_HEADERS,
                                "content-length, content-range, accept-ranges",
                            )
                            .body(slice)
                            .unwrap_or_default();
                    }
                }
            }
        }
        if resolved_range.is_none() && range_header.is_some() {
            return range_not_satisfiable_response(None, cors_origin);
        }
        if need_bg {
            spawn_background_fill(
                app.clone(),
                video_id.to_string(),
                buffer_key.clone(),
                Arc::clone(&buf),
                None,
                effective_quality,
                commit_to_disk,
            );
        }

        if let Some((req_start, req_end_opt)) = resolved_range.filter(|_| wait_for_bg) {
            let deadline = tokio::time::Instant::now()
                + Duration::from_millis(SHORT_SEEK_WAIT_DEADLINE_MS);
            loop {
                let notified = buf.notify.notified();
                tokio::pin!(notified);
                notified.as_mut().enable();
                {
                    let state = buf.inner.read().await;
                    if state.complete || (state.data.len() as u64) > req_start {
                        return build_buffered_response(
                            &state,
                            req_start,
                            req_end_opt,
                            range_header.is_some(),
                            cors_origin,
                        );
                    }
                    if !state.downloading || state.failed || buf.cancelled.load(Ordering::Relaxed) {
                        break;
                    }
                }
                let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
                if remaining.is_zero() {
                    break;
                }
                if tokio::time::timeout(remaining, notified).await.is_err() {
                    break;
                }
            }
        }
    }

    let Some((req_start, req_end_opt)) = parse_requested_range(range_header) else {
        return range_not_satisfiable_response(None, cors_origin);
    };

    let mut info = match ytm
        .resolve_stream_with_quality(video_id, &settings, &db, Some(effective_quality))
        .await
    {
        Ok(s) => s,
        Err(e) => {
            return json_error_with_origin(StatusCode::BAD_GATEWAY, e.to_string(), cors_origin)
        }
    };

    // 2. Cold start at byte 0: coalesce concurrent requests, fetch initial chunk, cache, and spawn bg pre-buffer.
    if req_start == 0 {
        let buf = buffer_cache.get_or_create(&buffer_key, &info.mime).await;
        let _init = buf.init_lock.lock().await;
        {
            let state = buf.inner.read().await;
            if !state.data.is_empty() {
                return build_buffered_response(
                    &state,
                    0,
                    req_end_opt,
                    range_header.is_some(),
                    cors_origin,
                );
            }
        }
        let initial_end = req_end_opt
            .map(|e| e.min(INITIAL_CHUNK_BYTES.saturating_sub(1)))
            .unwrap_or(INITIAL_CHUNK_BYTES - 1);
        let range_str = format!("bytes=0-{initial_end}");
        let t0 = tokio::time::Instant::now();

        let chunk = match fetch_range_bytes_resilient(
            &ytm,
            &db,
            &settings,
            video_id,
            &mut info,
            &range_str,
            4,
            None,
            prefer_fresh,
            Some(effective_quality),
        )
        .await
        {
            Ok(c) => {
                record_bandwidth_sample(c.bytes.len() as u64, t0.elapsed().as_millis() as u64);
                c
            }
            Err(e) => {
                return json_error_with_origin(StatusCode::BAD_GATEWAY, e, cors_origin)
            }
        };

        let status = StatusCode::from_u16(chunk.status.as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
        if !status.is_success() {
            return json_error_with_origin(
                StatusCode::BAD_GATEWAY,
                format!(
                    "invalid upstream audio payload (status {}, type {})",
                    status.as_u16(),
                    chunk.content_type
                ),
                cors_origin,
            );
        }
        let content_type = chunk.content_type;
        let content_range = chunk.content_range;
        let bytes = chunk.bytes;

        let total_size = if status == StatusCode::OK {
            Some(bytes.len() as u64)
        } else {
            chunk.total_size
        };
        let is_complete = total_size
            .map(|t| (bytes.len() as u64) >= t)
            .unwrap_or(status == StatusCode::OK);
        let within_ram_cap = total_size.is_none_or(|t| t <= MAX_RAM_BUFFER_BYTES);

        {
            let mut state = buf.inner.write().await;
            if state.data.is_empty() {
                state.data = bytes.clone();
                state.total_size = total_size;
                state.mime = content_type.clone();
                state.complete = is_complete;
                state.failed = false;
            }
            let should_spawn_bg = if !state.complete && !state.downloading && within_ram_cap {
                state.downloading = true;
                state.failed = false;
                true
            } else {
                false
            };
            let disk_commit =
                if commit_to_disk && state.complete && settings.audio_cache_max_mb > 0 {
                    Some((state.data.clone(), state.mime.clone()))
                } else {
                    None
                };
            drop(state);
            buf.notify.notify_waiters();
            if should_spawn_bg {
                spawn_background_fill(
                    app.clone(),
                    video_id.to_string(),
                    buffer_key.clone(),
                    Arc::clone(&buf),
                    Some(info.clone()),
                    effective_quality,
                    commit_to_disk,
                );
            }
            if let Some((full_bytes, mime)) = disk_commit {
                commit_buffer_to_disk(
                    app.clone(),
                    info.clone(),
                    mime,
                    full_bytes,
                    effective_quality.to_string(),
                    effective_premium,
                    settings.audio_cache_max_mb,
                );
            }
        }

        let etag = make_etag(video_id, total_size);
        let mut builder = Response::builder()
            .status(status)
            .header(header::CONTENT_TYPE, content_type)
            .header(header::ACCEPT_RANGES, "bytes")
            .header(header::CACHE_CONTROL, MEDIA_CACHE_CONTROL)
            .header(header::ETAG, etag)
            .header(header::CONTENT_LENGTH, bytes.len().to_string())
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, cors_origin)
            .header(
                header::ACCESS_CONTROL_EXPOSE_HEADERS,
                "content-length, content-range, accept-ranges",
            );
        if let Some(cr) = content_range {
            builder = builder.header(header::CONTENT_RANGE, cr);
        }
        return builder.body(bytes).unwrap_or_else(|_| {
            json_error_with_origin(
                StatusCode::INTERNAL_SERVER_ERROR,
                "response build",
                cors_origin,
            )
        });
    }

    // 3. Far-ahead seek beyond current RAM buffer: fetch directly with resilient retry and cache in seek_cache.
    let Some(upstream_range) = compute_upstream_range(range_header) else {
        return range_not_satisfiable_response(None, cors_origin);
    };
    let t0 = tokio::time::Instant::now();
    let chunk = match fetch_range_bytes_resilient(
        &ytm,
        &db,
        &settings,
        video_id,
        &mut info,
        &upstream_range,
        4,
        None,
        prefer_fresh,
        Some(effective_quality),
    )
    .await
    {
        Ok(c) => {
            record_bandwidth_sample(c.bytes.len() as u64, t0.elapsed().as_millis() as u64);
            c
        }
        Err(e) => return json_error_with_origin(StatusCode::BAD_GATEWAY, e, cors_origin),
    };

    let status = StatusCode::from_u16(chunk.status.as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let content_type = chunk.content_type;
    let content_range = chunk.content_range;
    let bytes = chunk.bytes;
    let total_size = if status == StatusCode::OK {
        Some(bytes.len() as u64)
    } else {
        chunk.total_size
    };

    if status == StatusCode::PARTIAL_CONTENT && !bytes.is_empty() {
        if let Some(buf) = buffer_cache.get(&buffer_key).await {
            let mut state = buf.inner.write().await;
            if state.total_size.is_none() {
                state.total_size = total_size;
            }
            state.insert_seek_chunk(req_start, content_type.clone(), total_size, bytes.clone());
        }
    }

    let etag = make_etag(video_id, total_size);
    let mut builder = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CACHE_CONTROL, MEDIA_CACHE_CONTROL)
        .header(header::ETAG, etag)
        .header(header::CONTENT_LENGTH, bytes.len().to_string())
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, cors_origin)
        .header(
            header::ACCESS_CONTROL_EXPOSE_HEADERS,
            "content-length, content-range, accept-ranges",
        );

    if let Some(cr) = content_range {
        builder = builder.header(header::CONTENT_RANGE, cr);
    }

    builder.body(bytes).unwrap_or_else(|_| {
        json_error_with_origin(
            StatusCode::INTERNAL_SERVER_ERROR,
            "response build",
            cors_origin,
        )
    })
}

fn build_buffered_response(
    state: &TrackBufferState,
    req_start: u64,
    req_end_opt: Option<u64>,
    had_range_header: bool,
    cors_origin: &str,
) -> Response<Vec<u8>> {
    let available = state.data.len() as u64;
    if req_start >= available {
        return range_not_satisfiable_response(Some(available), cors_origin);
    }

    let max_end = available - 1;
    let capped_end = match req_end_opt {
        Some(end) => end.min(max_end).min(req_start.saturating_add(MAX_CHUNK_BYTES - 1)),
        None => max_end.min(req_start.saturating_add(MAX_CHUNK_BYTES - 1)),
    };

    let start_idx = req_start as usize;
    let end_idx = (capped_end as usize).min(state.data.len().saturating_sub(1));
    let slice = state.data[start_idx..=end_idx].to_vec();

    let etag = make_etag(&state.video_id, state.total_size);
    if !had_range_header && state.complete && req_start == 0 && end_idx + 1 == state.data.len() {
        return Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, state.mime.as_str())
            .header(header::ACCEPT_RANGES, "bytes")
            .header(header::CACHE_CONTROL, MEDIA_CACHE_CONTROL)
            .header(header::ETAG, etag)
            .header(header::CONTENT_LENGTH, slice.len().to_string())
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, cors_origin)
            .header(
                header::ACCESS_CONTROL_EXPOSE_HEADERS,
                "content-length, content-range, accept-ranges",
            )
            .body(slice)
            .unwrap_or_default();
    }

    let total_str = state
        .total_size
        .map(|t| t.to_string())
        .unwrap_or_else(|| "*".to_string());

    Response::builder()
        .status(StatusCode::PARTIAL_CONTENT)
        .header(header::CONTENT_TYPE, state.mime.as_str())
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CACHE_CONTROL, MEDIA_CACHE_CONTROL)
        .header(header::ETAG, etag)
        .header(header::CONTENT_LENGTH, slice.len().to_string())
        .header(
            header::CONTENT_RANGE,
            format!("bytes {req_start}-{end_idx}/{total_str}"),
        )
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, cors_origin)
        .header(
            header::ACCESS_CONTROL_EXPOSE_HEADERS,
            "content-length, content-range, accept-ranges",
        )
        .body(slice)
        .unwrap_or_default()
}

fn spawn_background_fill(
    app: AppHandle,
    video_id: String,
    buffer_key: String,
    buf: Arc<TrackBuffer>,
    initial_info: Option<StreamInfo>,
    quality_tier: &'static str,
    commit_to_disk: bool,
) {
    tauri::async_runtime::spawn(async move {
        let result = fill_remaining_buffer(
            &app,
            &video_id,
            &buffer_key,
            &buf,
            initial_info,
            quality_tier,
            commit_to_disk,
        )
        .await;
        {
            let mut state = buf.inner.write().await;
            state.downloading = false;
            if result.is_err() && !state.complete {
                state.failed = true;
            }
        }
        buf.notify.notify_waiters();
    });
}

async fn finalize_completed_buffer(
    app: &AppHandle,
    buf: &TrackBuffer,
    info: &StreamInfo,
    settings: &AppSettings,
    quality_tier: &'static str,
    expect_premium: bool,
    commit_to_disk: bool,
) {
    let disk_commit = {
        let mut state = buf.inner.write().await;
        if state.total_size.is_none() {
            state.total_size = Some(state.data.len() as u64);
        }
        state.complete = true;
        if commit_to_disk && !buf.cancelled.load(Ordering::Relaxed) && settings.audio_cache_max_mb > 0
        {
            Some((state.data.clone(), state.mime.clone()))
        } else {
            None
        }
    };
    buf.notify.notify_waiters();
    if let Some((full_bytes, mime)) = disk_commit {
        commit_buffer_to_disk(
            app.clone(),
            info.clone(),
            mime,
            full_bytes,
            quality_tier.to_string(),
            expect_premium,
            settings.audio_cache_max_mb,
        );
    }
}

async fn fill_remaining_buffer(
    app: &AppHandle,
    video_id: &str,
    buffer_key: &str,
    buf: &Arc<TrackBuffer>,
    initial_info: Option<StreamInfo>,
    quality_tier: &'static str,
    commit_to_disk: bool,
) -> Result<(), String> {
    let db = app
        .try_state::<Database>()
        .ok_or_else(|| "db unavailable".to_string())?;
    let ytm = app
        .try_state::<YtMusicService>()
        .ok_or_else(|| "ytmusic unavailable".to_string())?;
    let settings = db.get_settings().map_err(|e| e.to_string())?;
    let account = db.get_ytm_account_status().unwrap_or_default();
    let allow_premium =
        settings.ytm_stream_with_account && account.signed_in && account.is_premium;
    let expect_premium = quality_tier == "best_premium" && allow_premium;
    let quality_override = Some(quality_tier);
    let mut info = match initial_info {
        Some(i) => i,
        None => ytm
            .resolve_stream_with_quality(video_id, &settings, &db, quality_override)
            .await
            .map_err(|e| e.to_string())?,
    };
    {
        let state = buf.inner.read().await;
        let expected_mime = state.mime.split(';').next().unwrap_or("").trim();
        let actual_mime = info.mime.split(';').next().unwrap_or("").trim();
        if !expected_mime.is_empty()
            && !actual_mime.is_empty()
            && !expected_mime.eq_ignore_ascii_case(actual_mime)
        {
            drop(state);
            if let Some(cache) = app.try_state::<AudioBufferCache>() {
                cache.remove(buffer_key).await;
            }
            return Err("stream format changed before background fill".to_string());
        }
    }

    let mut bg_chunk_bytes = DEFAULT_BG_CHUNK_BYTES;
    let mut consecutive_failures: u32 = 0;

    loop {
        if buf.cancelled.load(Ordering::Relaxed) {
            return Ok(());
        }
        let (offset, total_opt) = {
            let state = buf.inner.read().await;
            if state.complete {
                return Ok(());
            }
            (state.data.len() as u64, state.total_size)
        };

        if total_opt.is_some_and(|t| t > MAX_RAM_BUFFER_BYTES) || offset > MAX_RAM_BUFFER_BYTES {
            // Avoid exhausting RAM on very long mixes; stream remaining ranges on demand.
            return Ok(());
        }

        if let Some(total) = total_opt {
            if offset >= total {
                finalize_completed_buffer(
                    app,
                    buf,
                    &info,
                    &settings,
                    quality_tier,
                    expect_premium,
                    commit_to_disk,
                )
                .await;
                return Ok(());
            }
        }

        let end = match total_opt {
            Some(total) => offset
                .saturating_add(bg_chunk_bytes - 1)
                .min(total - 1),
            None => offset.saturating_add(bg_chunk_bytes - 1),
        };
        let requested_len = end.saturating_sub(offset).saturating_add(1);
        let range = format!("bytes={offset}-{end}");
        let t0 = tokio::time::Instant::now();

        let chunk = match fetch_range_bytes_resilient(
            &ytm,
            &db,
            &settings,
            video_id,
            &mut info,
            &range,
            6,
            Some(&buf.cancelled),
            consecutive_failures > 0,
            quality_override,
        )
        .await
        {
            Ok(c) => {
                let elapsed_ms = t0.elapsed().as_millis() as u64;
                consecutive_failures = 0;
                record_bandwidth_sample(c.bytes.len() as u64, elapsed_ms);
                bg_chunk_bytes = next_adaptive_chunk_bytes(bg_chunk_bytes, elapsed_ms, true);
                c
            }
            Err(e) => {
                if e == "cancelled" {
                    return Ok(());
                }
                if e.contains("stream format changed") {
                    if let Some(cache) = app.try_state::<AudioBufferCache>() {
                        cache.remove(buffer_key).await;
                    }
                    return Err(e);
                }
                bg_chunk_bytes = next_adaptive_chunk_bytes(
                    bg_chunk_bytes,
                    t0.elapsed().as_millis() as u64,
                    false,
                );
                consecutive_failures += 1;
                if consecutive_failures <= 12 {
                    let delay_ms =
                        (1_000u64 << (consecutive_failures - 1).min(4)).min(15_000);
                    if sleep_cancelable(delay_ms, Some(&buf.cancelled)).await {
                        return Ok(());
                    }
                    if consecutive_failures.is_multiple_of(3) {
                        ytm.invalidate_stream(video_id).await;
                        if let Ok(fresh) = ytm
                            .resolve_stream_with_quality(video_id, &settings, &db, quality_override)
                            .await
                        {
                            let expected_mime = info.mime.split(';').next().unwrap_or("").trim();
                            let actual_mime = fresh.mime.split(';').next().unwrap_or("").trim();
                            if expected_mime.is_empty()
                                || actual_mime.is_empty()
                                || expected_mime.eq_ignore_ascii_case(actual_mime)
                            {
                                info = fresh;
                            }
                        }
                    }
                    continue;
                }
                return Err(e);
            }
        };

        if chunk.status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
            finalize_completed_buffer(
                app,
                buf,
                &info,
                &settings,
                quality_tier,
                expect_premium,
                commit_to_disk,
            )
            .await;
            return Ok(());
        }
        if let (Some(existing), Some(new_total)) = (total_opt, chunk.total_size) {
            if existing != new_total {
                if let Some(cache) = app.try_state::<AudioBufferCache>() {
                    cache.remove(buffer_key).await;
                }
                return Err("stream total size changed during refresh".to_string());
            }
        }

        let is_200 = chunk.status == reqwest::StatusCode::OK;
        let parsed_total = chunk.total_size;
        let bytes = chunk.bytes;

        if bytes.is_empty() {
            finalize_completed_buffer(
                app,
                buf,
                &info,
                &settings,
                quality_tier,
                expect_premium,
                commit_to_disk,
            )
            .await;
            return Ok(());
        }

        let is_now_complete = {
            let mut state = buf.inner.write().await;
            if is_200 {
                if (bytes.len() as u64) >= (state.data.len() as u64) {
                    state.data = bytes;
                    state.total_size = Some(state.data.len() as u64);
                    state.complete = true;
                } else {
                    return Err("truncated 200 OK body shorter than buffered offset".into());
                }
            } else {
                state.data.extend_from_slice(&bytes);
                if let Some(t) = parsed_total {
                    state.total_size = Some(t);
                    if (state.data.len() as u64) >= t {
                        state.complete = true;
                    }
                } else if (bytes.len() as u64) < requested_len {
                    state.total_size = Some(state.data.len() as u64);
                    state.complete = true;
                }
            }
            state.complete
        };
        if is_now_complete {
            finalize_completed_buffer(
                app,
                buf,
                &info,
                &settings,
                quality_tier,
                expect_premium,
                commit_to_disk,
            )
            .await;
            return Ok(());
        }
        buf.notify.notify_waiters();
    }
}

struct FetchedChunk {
    status: reqwest::StatusCode,
    content_type: String,
    content_range: Option<String>,
    total_size: Option<u64>,
    bytes: Vec<u8>,
}

fn is_retryable_media_status(status: reqwest::StatusCode) -> bool {
    matches!(status.as_u16(), 403 | 408 | 429 | 500 | 502 | 503 | 504)
}

fn is_cancelled(flag: Option<&AtomicBool>) -> bool {
    flag.is_some_and(|f| f.load(Ordering::Relaxed))
}

async fn sleep_cancelable(duration_ms: u64, cancel_flag: Option<&AtomicBool>) -> bool {
    let mut remaining = duration_ms;
    while remaining > 0 {
        if is_cancelled(cancel_flag) {
            return true;
        }
        let step = remaining.min(100);
        tokio::time::sleep(Duration::from_millis(step)).await;
        remaining -= step;
    }
    is_cancelled(cancel_flag)
}

fn build_range_get(
    client: &reqwest::Client,
    url: &str,
    range: &str,
    headers: &HashMap<String, String>,
) -> reqwest::RequestBuilder {
    let mut req = client.get(url).header("Range", range);
    for (k, v) in headers {
        if !k.eq_ignore_ascii_case("range") && !k.eq_ignore_ascii_case("host") {
            req = req.header(k, v);
        }
    }
    req
}

#[allow(clippy::too_many_arguments)]
async fn fetch_range_bytes_resilient(
    ytm: &YtMusicService,
    db: &Database,
    settings: &AppSettings,
    video_id: &str,
    info: &mut StreamInfo,
    range: &str,
    max_attempts: u32,
    cancel_flag: Option<&AtomicBool>,
    prefer_fresh: bool,
    quality_override: Option<&str>,
) -> Result<FetchedChunk, String> {
    let mut last_err = String::from("upstream fetch failed");
    let mut attempt: u32 = 0;
    let mut max_allowed = max_attempts.max(1);
    let bonus_ceiling = max_attempts.saturating_add(4);
    let mut refreshed_on_403 = false;
    let mut skip_next_backoff = false;
    let mut force_fresh = prefer_fresh;

    let parsed_orig = parse_requested_range(Some(range));
    let mut acc: Vec<u8> = Vec::new();
    let mut saved_ct: Option<String> = None;
    let mut saved_total: Option<u64> = None;
    let mut saved_status: Option<reqwest::StatusCode> = None;
    let mut hit_eof_on_resume = false;

    while attempt < max_allowed {
        if is_cancelled(cancel_flag) {
            return Err("cancelled".into());
        }
        if attempt > 0 && !skip_next_backoff {
            let delay_ms = (350u64 << (attempt - 1).min(4)).min(4_000);
            if sleep_cancelable(delay_ms, cancel_flag).await {
                return Err("cancelled".into());
            }
        }
        skip_next_backoff = false;

        let effective_range = if !acc.is_empty() {
            if let Some((orig_start, orig_end_opt)) = parsed_orig {
                let resume_start = orig_start.saturating_add(acc.len() as u64);
                if orig_end_opt.is_some_and(|e| resume_start > e) {
                    break;
                }
                match orig_end_opt {
                    Some(e) => format!("bytes={resume_start}-{e}"),
                    None => format!("bytes={resume_start}-"),
                }
            } else {
                range.to_string()
            }
        } else {
            range.to_string()
        };

        let send_res = if attempt == 0 && !force_fresh {
            let primary_fut =
                build_range_get(&ytm.client.media_http, &info.url, &effective_range, &info.headers)
                    .send();
            tokio::pin!(primary_fut);

            let hedged = tokio::select! {
                res = &mut primary_fut => Some(res),
                cancelled = sleep_cancelable(2_500, cancel_flag) => {
                    if cancelled {
                        return Err("cancelled".into());
                    }
                    None
                }
            };

            match hedged {
                Some(res) => res,
                None => {
                    // Primary has not returned headers after 2.5s; race a fresh HTTP/1.1 connection.
                    let backup_fut = build_range_get(
                        &ytm.client.media_http_fresh,
                        &info.url,
                        &effective_range,
                        &info.headers,
                    )
                    .send();
                    tokio::pin!(backup_fut);
                    tokio::select! {
                        res1 = &mut primary_fut => match res1 {
                            Ok(r) => Ok(r),
                            Err(_) => backup_fut.await,
                        },
                        res2 = &mut backup_fut => match res2 {
                            Ok(r) => Ok(r),
                            Err(_) => primary_fut.await,
                        },
                    }
                }
            }
        } else {
            build_range_get(
                &ytm.client.media_http_fresh,
                &info.url,
                &effective_range,
                &info.headers,
            )
            .send()
            .await
        };

        let resp = match send_res {
            Ok(r) => r,
            Err(e) => {
                if e.is_connect() || e.is_timeout() {
                    if let Ok(u) = url::Url::parse(&info.url) {
                        if let Some(h) = u.host_str() {
                            ytm.client.dns.evict_host(h).await;
                        }
                    }
                }
                last_err = format!("upstream send failed: {e}");
                attempt += 1;
                continue;
            }
        };

        let status = resp.status();
        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string())
            .unwrap_or_else(|| info.mime.clone());
        let content_range = resp
            .headers()
            .get(reqwest::header::CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string());
        let total_size = if status == reqwest::StatusCode::PARTIAL_CONTENT {
            content_range
                .as_deref()
                .and_then(parse_content_range_total_size)
        } else {
            None
        };

        if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
            if !acc.is_empty() {
                hit_eof_on_resume = true;
                break;
            }
            return Ok(FetchedChunk {
                status,
                content_type,
                content_range,
                total_size,
                bytes: Vec::new(),
            });
        }

        if status == reqwest::StatusCode::FORBIDDEN {
            let age_ms = Utc::now().timestamp_millis() - info.issued_at_ms;
            if age_ms < ACTIVATION_WINDOW_MS {
                last_err = "upstream returned 403 during activation window".into();
                if sleep_cancelable(350, cancel_flag).await {
                    return Err("cancelled".into());
                }
                if attempt + 1 >= max_allowed {
                    max_allowed += 1;
                }
                skip_next_backoff = true;
                attempt += 1;
                continue;
            }

            last_err = "upstream returned 403".into();
            if !refreshed_on_403 {
                refreshed_on_403 = true;
                ytm.invalidate_stream(video_id).await;
                if let Ok(fresh) = ytm
                    .resolve_stream_with_quality(video_id, settings, db, quality_override)
                    .await
                {
                    let starts_at_zero = range.starts_with("bytes=0-");
                    if !starts_at_zero
                        && (fresh.format_id != info.format_id || fresh.mime != info.mime)
                    {
                        return Err("stream format changed during refresh".to_string());
                    }
                    if starts_at_zero
                        && (fresh.format_id != info.format_id || fresh.mime != info.mime)
                    {
                        acc.clear();
                        saved_status = None;
                        saved_ct = None;
                        saved_total = None;
                    }
                    *info = fresh;
                    force_fresh = true;
                    if attempt + 1 >= max_allowed {
                        max_allowed += 1;
                    }
                    skip_next_backoff = true;
                    attempt += 1;
                    continue;
                }
            }
            attempt += 1;
            continue;
        }

        if is_retryable_media_status(status) || !status.is_success() {
            last_err = format!("upstream returned HTTP {status}");
            attempt += 1;
            continue;
        }

        // If resuming a partial chunk and upstream ignores Range with 200 OK, restart cleanly.
        if !acc.is_empty() && status == reqwest::StatusCode::OK {
            acc.clear();
            saved_status = None;
            saved_ct = None;
            saved_total = None;
            last_err = "upstream returned 200 OK during range resume".into();
            attempt += 1;
            continue;
        }

        if saved_status.is_none() {
            saved_status = Some(status);
        }
        if saved_ct.is_none() {
            saved_ct = Some(content_type.clone());
        }
        if saved_total.is_none() {
            saved_total = total_size;
        }

        let mut resp = resp;
        let mut body_err: Option<String> = None;
        let mut received_this_attempt: usize = 0;
        while let Some(part_res) = resp.chunk().await.transpose() {
            if is_cancelled(cancel_flag) {
                return Err("cancelled".into());
            }
            match part_res {
                Ok(part) => {
                    if !part.is_empty() {
                        received_this_attempt += part.len();
                        acc.extend_from_slice(&part);
                    }
                }
                Err(e) => {
                    body_err = Some(format!("upstream body failed: {e}"));
                    break;
                }
            }
        }

        if let Some(err) = body_err {
            last_err = err;
            if received_this_attempt > 0
                && attempt + 1 >= max_allowed
                && max_allowed < bonus_ceiling
            {
                max_allowed += 1;
            }
            skip_next_backoff = false;
            attempt += 1;
            continue;
        }

        let ct = saved_ct.clone().unwrap_or(content_type);
        if acc.is_empty() || !is_valid_audio_payload(&ct, &acc) {
            last_err = format!(
                "invalid upstream audio payload (status {}, type {})",
                status.as_u16(),
                ct
            );
            acc.clear();
            saved_status = None;
            saved_ct = None;
            saved_total = None;
            attempt += 1;
            continue;
        }

        let final_status = saved_status.unwrap_or(status);
        let final_total = saved_total.or(total_size);
        let final_content_range = if final_status == reqwest::StatusCode::PARTIAL_CONTENT {
            parsed_orig.map(|(orig_start, _)| {
                let total_str = final_total
                    .map(|t| t.to_string())
                    .unwrap_or_else(|| "*".to_string());
                format!(
                    "bytes {orig_start}-{}/{total_str}",
                    orig_start.saturating_add(acc.len() as u64).saturating_sub(1)
                )
            })
        } else {
            None
        };

        return Ok(FetchedChunk {
            status: final_status,
            content_type: ct,
            content_range: final_content_range,
            total_size: final_total,
            bytes: acc,
        });
    }

    if !acc.is_empty() {
        let ct = saved_ct.unwrap_or_else(|| info.mime.clone());
        let final_status = saved_status.unwrap_or(reqwest::StatusCode::PARTIAL_CONTENT);
        let final_content_range = if final_status == reqwest::StatusCode::PARTIAL_CONTENT {
            parsed_orig.map(|(orig_start, _)| {
                let total_str = saved_total
                    .map(|t| t.to_string())
                    .unwrap_or_else(|| "*".to_string());
                format!(
                    "bytes {orig_start}-{}/{total_str}",
                    orig_start.saturating_add(acc.len() as u64).saturating_sub(1)
                )
            })
        } else {
            None
        };
        if is_valid_audio_payload(&ct, &acc)
            && (hit_eof_on_resume
                || parsed_orig.is_some_and(|(orig_start, orig_end_opt)| {
                    orig_end_opt.is_some_and(|e| orig_start.saturating_add(acc.len() as u64) > e)
                }))
        {
            return Ok(FetchedChunk {
                status: final_status,
                content_type: ct,
                content_range: final_content_range,
                total_size: saved_total,
                bytes: acc,
            });
        }
    }

    Err(last_err)
}

fn is_valid_audio_payload(content_type: &str, bytes: &[u8]) -> bool {
    let ct = content_type.to_ascii_lowercase();
    if ct.starts_with("text/")
        || ct.starts_with("application/json")
        || ct.starts_with("application/vnd.apple.mpegurl")
        || ct.starts_with("application/x-mpegurl")
    {
        return false;
    }
    if bytes.starts_with(b"#EXTM3U")
        || bytes.starts_with(b"<!DOCTYPE")
        || bytes.starts_with(b"<!doctype")
        || bytes.starts_with(b"<html")
        || bytes.starts_with(b"<HTML")
    {
        return false;
    }
    true
}

fn parse_requested_range(range_header: Option<&str>) -> Option<(u64, Option<u64>)> {
    let Some(hdr) = range_header else {
        return Some((0, None));
    };
    let spec = hdr.trim().strip_prefix("bytes=")?;
    let (a, b) = spec.split_once('-')?;
    let a = a.trim();
    let b = b.trim();
    if a.is_empty() {
        // Suffix ranges (bytes=-N) require a known total size.
        return None;
    }
    let start = a.parse::<u64>().ok()?;
    let end = if b.is_empty() {
        None
    } else {
        let parsed_end = b.parse::<u64>().ok()?;
        if parsed_end < start {
            return None;
        }
        Some(parsed_end)
    };
    Some((start, end))
}

fn parse_content_range_total_size(header_val: &str) -> Option<u64> {
    let (_, total_part) = header_val.trim().rsplit_once('/')?;
    total_part.trim().parse::<u64>().ok()
}

fn compute_upstream_range(range_header: Option<&str>) -> Option<String> {
    let Some(hdr) = range_header else {
        return Some(format!("bytes=0-{}", INITIAL_CHUNK_BYTES - 1));
    };
    let spec = hdr.trim().strip_prefix("bytes=")?;
    let (a, b) = spec.split_once('-')?;
    let a = a.trim();
    let b = b.trim();
    if a.is_empty() {
        return None;
    }
    let start = a.parse::<u64>().ok()?;
    if b.is_empty() {
        return Some(format!(
            "bytes={}-{}",
            start,
            start.saturating_add(INITIAL_CHUNK_BYTES - 1)
        ));
    }
    let end = b.parse::<u64>().ok()?;
    if end < start {
        return None;
    }
    let capped_end = end.min(start.saturating_add(MAX_CHUNK_BYTES - 1));
    Some(format!("bytes={}-{}", start, capped_end))
}

fn range_not_satisfiable_response(size: Option<u64>, cors_origin: &str) -> Response<Vec<u8>> {
    let content_range = match size {
        Some(s) => format!("bytes */{s}"),
        None => "bytes */*".to_string(),
    };
    Response::builder()
        .status(StatusCode::RANGE_NOT_SATISFIABLE)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::CONTENT_RANGE, content_range)
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, cors_origin)
        .body(br#"{"error":"range not satisfiable"}"#.to_vec())
        .unwrap_or_default()
}

fn commit_buffer_to_disk(
    app: AppHandle,
    info: StreamInfo,
    mime: String,
    bytes: Vec<u8>,
    quality: String,
    resolved_for_premium: bool,
    max_mb: u32,
) {
    if max_mb == 0 || bytes.is_empty() {
        return;
    }
    tauri::async_runtime::spawn(async move {
        let Some(disk_cache) = app.try_state::<DiskAudioCache>() else {
            return;
        };
        let meta = CachedTrackMeta {
            video_id: info.video_id,
            mime,
            size: bytes.len() as u64,
            bitrate_kbps: info.bitrate_kbps,
            codec: info.codec,
            format_id: info.format_id,
            is_premium_stream: info.is_premium_stream,
            resolved_for_premium,
            quality,
            duration_ms: info.duration_ms,
            loudness_db: info.loudness_db,
            last_accessed_ms: Utc::now().timestamp_millis(),
        };
        disk_cache.put_atomic(meta, &bytes, max_mb).await;
    });
}

pub async fn warm_first_chunk(app: &AppHandle, video_id: &str) {
    let Some(db) = app.try_state::<Database>() else {
        return;
    };
    let Ok(settings) = db.get_settings() else {
        return;
    };
    let account = db.get_ytm_account_status().unwrap_or_default();
    let allow_premium =
        settings.ytm_stream_with_account && account.signed_in && account.is_premium;
    let is_auto_mode = settings.ytm_audio_quality == "auto";
    if let Some(disk_cache) = app.try_state::<DiskAudioCache>() {
        if is_auto_mode {
            for &tier in auto_disk_cache_tiers(allow_premium) {
                let tier_premium = tier == "best_premium" && allow_premium;
                if disk_cache.lookup(video_id, tier, tier_premium).await.is_some() {
                    return;
                }
            }
        } else {
            let expect_premium = expects_premium_stream(&settings, &account);
            if disk_cache
                .lookup(video_id, &settings.ytm_audio_quality, expect_premium)
                .await
                .is_some()
            {
                return;
            }
        }
    }
    let warm_quality: &'static str = normalize_quality_tier(&settings.ytm_audio_quality)
        .unwrap_or_else(|| recommended_abr_quality(allow_premium));
    let expect_premium = warm_quality == "best_premium" && allow_premium;
    let Some(ytm) = app.try_state::<YtMusicService>() else {
        return;
    };
    let Some(buffer_cache) = app.try_state::<AudioBufferCache>() else {
        return;
    };
    let buffer_key = format!("{video_id}:{warm_quality}:{expect_premium}");
    if let Some(existing) = buffer_cache.get(&buffer_key).await {
        let st = existing.inner.read().await;
        if !st.data.is_empty() || st.downloading {
            return;
        }
    }
    let Ok(mut info) = ytm
        .resolve_stream_with_quality(video_id, &settings, &db, Some(warm_quality))
        .await
    else {
        return;
    };
    let buf = buffer_cache.get_or_create(&buffer_key, &info.mime).await;
    let _init = buf.init_lock.lock().await;
    {
        let st = buf.inner.read().await;
        if !st.data.is_empty() || st.downloading {
            return;
        }
    }
    let range_str = format!("bytes=0-{}", INITIAL_CHUNK_BYTES - 1);
    let t0 = tokio::time::Instant::now();
    let Ok(chunk) = fetch_range_bytes_resilient(
        &ytm,
        &db,
        &settings,
        video_id,
        &mut info,
        &range_str,
        2,
        None,
        false,
        Some(warm_quality),
    )
    .await
    else {
        return;
    };
    record_bandwidth_sample(chunk.bytes.len() as u64, t0.elapsed().as_millis() as u64);
    let status = chunk.status;
    if !status.is_success() {
        return;
    }
    let content_type = chunk.content_type;
    let parsed_total = chunk.total_size;
    let bytes = chunk.bytes;
    let total_size = if status == reqwest::StatusCode::OK {
        Some(bytes.len() as u64)
    } else {
        parsed_total
    };
    let is_complete = total_size
        .map(|t| (bytes.len() as u64) >= t)
        .unwrap_or(status == reqwest::StatusCode::OK);
    let within_ram_cap = total_size.is_none_or(|t| t <= MAX_RAM_BUFFER_BYTES);
    let should_spawn_bg = {
        let mut state = buf.inner.write().await;
        if state.data.is_empty() {
            state.data = bytes.clone();
            state.total_size = total_size;
            state.mime = content_type.clone();
            state.complete = is_complete;
            state.failed = false;
        }
        if !state.complete && !state.downloading && within_ram_cap {
            state.downloading = true;
            state.failed = false;
            true
        } else {
            false
        }
    };
    buf.notify.notify_waiters();
    if should_spawn_bg {
        spawn_background_fill(
            app.clone(),
            video_id.to_string(),
            buffer_key,
            Arc::clone(&buf),
            Some(info.clone()),
            warm_quality,
            true,
        );
    } else if is_complete && settings.audio_cache_max_mb > 0 {
        commit_buffer_to_disk(
            app.clone(),
            info.clone(),
            content_type,
            bytes,
            warm_quality.to_string(),
            expect_premium,
            settings.audio_cache_max_mb,
        );
    }
}

async fn serve_file_with_range(
    path: &Path,
    etag_id: Option<&str>,
    range_header: Option<&str>,
    cors_origin: &'static str,
) -> Response<Vec<u8>> {
    serve_file_with_range_inner(path, None, etag_id, range_header, cors_origin).await
}

async fn serve_file_with_range_inner(
    path: &Path,
    mime_override: Option<&str>,
    etag_id: Option<&str>,
    range_header: Option<&str>,
    cors_origin: &'static str,
) -> Response<Vec<u8>> {
    let path_owned = path.to_path_buf();
    let mime_owned = mime_override.map(str::to_string);
    let etag_owned = etag_id.map(str::to_string);
    let range_owned = range_header.map(str::to_string);

    match tokio::task::spawn_blocking(move || {
        serve_file_with_range_blocking(
            &path_owned,
            mime_owned.as_deref(),
            etag_owned.as_deref(),
            range_owned.as_deref(),
            cors_origin,
        )
    })
    .await
    {
        Ok(resp) => resp,
        Err(_) => json_error_with_origin(
            StatusCode::INTERNAL_SERVER_ERROR,
            "file serving task failed",
            cors_origin,
        ),
    }
}

fn serve_file_with_range_blocking(
    path: &Path,
    mime_override: Option<&str>,
    etag_id: Option<&str>,
    range_header: Option<&str>,
    cors_origin: &str,
) -> Response<Vec<u8>> {
    let mut file = match File::open(path) {
        Ok(f) => f,
        Err(_) => return json_error_with_origin(StatusCode::NOT_FOUND, "file missing", cors_origin),
    };

    let size = match file.metadata() {
        Ok(m) => m.len(),
        Err(_) => {
            return json_error_with_origin(
                StatusCode::INTERNAL_SERVER_ERROR,
                "stat failed",
                cors_origin,
            )
        }
    };

    let mime = mime_override.unwrap_or_else(|| guess_mime(path));
    let resolved_id = etag_id
        .or_else(|| path.file_stem().and_then(|s| s.to_str()))
        .unwrap_or("file");
    let etag = make_etag(resolved_id, Some(size));

    if let Some(hdr) = range_header {
        let Some((start, end)) = parse_range(hdr, size) else {
            return range_not_satisfiable_response(Some(size), cors_origin);
        };
        let capped_end = end.min(start.saturating_add(MAX_CHUNK_BYTES - 1));
        let len = (capped_end - start + 1) as usize;
        let mut buf = vec![0u8; len];
        if file.seek(SeekFrom::Start(start)).is_err() || file.read_exact(&mut buf).is_err() {
            return json_error_with_origin(
                StatusCode::INTERNAL_SERVER_ERROR,
                "read failed",
                cors_origin,
            );
        }

        Response::builder()
            .status(StatusCode::PARTIAL_CONTENT)
            .header(header::CONTENT_TYPE, mime)
            .header(header::ACCEPT_RANGES, "bytes")
            .header(header::CACHE_CONTROL, MEDIA_CACHE_CONTROL)
            .header(header::ETAG, etag)
            .header(header::CONTENT_LENGTH, len.to_string())
            .header(
                header::CONTENT_RANGE,
                format!("bytes {}-{}/{}", start, capped_end, size),
            )
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, cors_origin)
            .header(
                header::ACCESS_CONTROL_EXPOSE_HEADERS,
                "content-length, content-range, accept-ranges",
            )
            .body(buf)
            .unwrap_or_else(|_| {
                json_error_with_origin(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "response build",
                    cors_origin,
                )
            })
    } else if size > MAX_CHUNK_BYTES {
        let len = MAX_CHUNK_BYTES as usize;
        let mut buf = vec![0u8; len];
        if file.read_exact(&mut buf).is_err() {
            return json_error_with_origin(
                StatusCode::INTERNAL_SERVER_ERROR,
                "read failed",
                cors_origin,
            );
        }

        Response::builder()
            .status(StatusCode::PARTIAL_CONTENT)
            .header(header::CONTENT_TYPE, mime)
            .header(header::ACCEPT_RANGES, "bytes")
            .header(header::CACHE_CONTROL, MEDIA_CACHE_CONTROL)
            .header(header::ETAG, etag)
            .header(header::CONTENT_LENGTH, len.to_string())
            .header(
                header::CONTENT_RANGE,
                format!("bytes 0-{}/{}", MAX_CHUNK_BYTES - 1, size),
            )
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, cors_origin)
            .header(
                header::ACCESS_CONTROL_EXPOSE_HEADERS,
                "content-length, content-range, accept-ranges",
            )
            .body(buf)
            .unwrap_or_else(|_| {
                json_error_with_origin(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "response build",
                    cors_origin,
                )
            })
    } else {
        let mut buf = vec![0u8; size as usize];
        if size > 0 && file.read_exact(&mut buf).is_err() {
            return json_error_with_origin(
                StatusCode::INTERNAL_SERVER_ERROR,
                "read failed",
                cors_origin,
            );
        }

        Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, mime)
            .header(header::ACCEPT_RANGES, "bytes")
            .header(header::CACHE_CONTROL, MEDIA_CACHE_CONTROL)
            .header(header::ETAG, etag)
            .header(header::CONTENT_LENGTH, buf.len().to_string())
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, cors_origin)
            .header(
                header::ACCESS_CONTROL_EXPOSE_HEADERS,
                "content-length, content-range, accept-ranges",
            )
            .body(buf)
            .unwrap_or_else(|_| {
                json_error_with_origin(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "response build",
                    cors_origin,
                )
            })
    }
}

fn parse_range(header: &str, size: u64) -> Option<(u64, u64)> {
    if size == 0 {
        return None;
    }
    let spec = header.trim().strip_prefix("bytes=")?;
    let (a, b) = spec.split_once('-')?;
    let a = a.trim();
    let b = b.trim();
    if a.is_empty() && b.is_empty() {
        return None;
    }
    let start = if a.is_empty() {
        size.saturating_sub(b.parse::<u64>().ok()?)
    } else {
        a.parse::<u64>().ok()?
    };
    let end = if b.is_empty() || a.is_empty() {
        size - 1
    } else {
        b.parse::<u64>().ok()?.min(size - 1)
    };
    if start <= end && start < size {
        Some((start, end))
    } else {
        None
    }
}

fn guess_mime(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("mp3") => "audio/mpeg",
        Some("m4a") | Some("mp4") | Some("aac") => "audio/mp4",
        Some("opus") | Some("ogg") => "audio/ogg",
        Some("webm") => "audio/webm",
        Some("flac") => "audio/flac",
        Some("wav") => "audio/wav",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        _ => "application/octet-stream",
    }
}

fn allowed_origin(request_origin: Option<&str>) -> &'static str {
    match request_origin {
        Some("http://tauri.localhost") => "http://tauri.localhost",
        Some("https://tauri.localhost") => "https://tauri.localhost",
        Some("tauri://localhost") => "tauri://localhost",
        #[cfg(debug_assertions)]
        Some("http://localhost:1420") => "http://localhost:1420",
        _ => {
            #[cfg(target_os = "windows")]
            {
                "http://tauri.localhost"
            }
            #[cfg(not(target_os = "windows"))]
            {
                "tauri://localhost"
            }
        }
    }
}

#[allow(dead_code)]
fn json_error(status: StatusCode, msg: impl AsRef<str>) -> Response<Vec<u8>> {
    json_error_with_origin(status, msg, allowed_origin(None))
}

fn json_error_with_origin(
    status: StatusCode,
    msg: impl AsRef<str>,
    origin: &str,
) -> Response<Vec<u8>> {
    let body = serde_json::json!({ "error": msg.as_ref() }).to_string();
    json_response_with_origin(status, &body, origin)
}

fn json_response_with_origin(status: StatusCode, body: &str, origin: &str) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin)
        .body(body.as_bytes().to_vec())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_error_escapes_quotes_backslashes_and_newlines() {
        let resp = json_error(StatusCode::BAD_GATEWAY, "bad \"quote\" \\ line\nnext");
        assert_eq!(resp.status(), StatusCode::BAD_GATEWAY);
        let parsed: serde_json::Value =
            serde_json::from_slice(resp.body()).expect("valid json error body");
        assert_eq!(parsed["error"], "bad \"quote\" \\ line\nnext");
    }

    #[test]
    fn cors_origin_is_scoped_to_webview_origins() {
        assert_eq!(
            allowed_origin(Some("http://tauri.localhost")),
            "http://tauri.localhost"
        );
        assert_eq!(
            allowed_origin(Some("https://tauri.localhost")),
            "https://tauri.localhost"
        );
        assert_eq!(
            allowed_origin(Some("tauri://localhost")),
            "tauri://localhost"
        );
        assert_ne!(allowed_origin(Some("https://evil.example")), "*");
        assert_ne!(
            allowed_origin(Some("https://evil.example")),
            "https://evil.example"
        );
    }

    #[test]
    fn parses_windows_localhost_and_legacy_media_routes() {
        assert_eq!(
            parse_media_route("neiro-media://localhost/stream/lwk5OUII9Vc"),
            Some(("stream".into(), "lwk5OUII9Vc".into()))
        );
        assert_eq!(
            parse_media_route("http://neiro-media.localhost/stream/lwk5OUII9Vc"),
            Some(("stream".into(), "lwk5OUII9Vc".into()))
        );
        assert_eq!(
            parse_media_route("neiro-media://stream/lwk5OUII9Vc"),
            Some(("stream".into(), "lwk5OUII9Vc".into()))
        );
        assert_eq!(
            parse_media_route("neiro-media://localhost/local/track%201"),
            Some(("local".into(), "track 1".into()))
        );
        assert_eq!(
            parse_media_route("neiro-media://localhost/health"),
            Some(("health".into(), String::new()))
        );
    }

    #[test]
    fn parses_content_range_total_size() {
        assert_eq!(
            parse_content_range_total_size("bytes 0-262143/3493686"),
            Some(3_493_686)
        );
        assert_eq!(parse_content_range_total_size("bytes 0-100/*"), None);
        assert_eq!(parse_content_range_total_size("invalid"), None);
    }

    #[test]
    fn range_parsing_416_overflow_and_head_handling() {
        // Suffix range on sized file vs unsized remote stream
        assert_eq!(parse_range("bytes=-500", 2000), Some((1500, 1999)));
        assert_eq!(parse_requested_range(Some("bytes=-500")), None);

        // u64::MAX range start does not overflow
        let max_range = compute_upstream_range(Some("bytes=18446744073709551615-"));
        assert_eq!(
            max_range.as_deref(),
            Some("bytes=18446744073709551615-18446744073709551615")
        );

        // Out-of-bounds range on real file returns 416 Range Not Satisfiable
        let tmp_file =
            std::env::temp_dir().join(format!("neiro_range_test_{}.bin", uuid::Uuid::new_v4()));
        std::fs::write(&tmp_file, vec![7u8; 64]).expect("write temp file");
        let resp_416 = serve_file_with_range_blocking(
            &tmp_file,
            Some("audio/mpeg"),
            Some("track1"),
            Some("bytes=100-200"),
            "*",
        );
        assert_eq!(resp_416.status(), StatusCode::RANGE_NOT_SATISFIABLE);
        assert_eq!(
            resp_416
                .headers()
                .get(header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok()),
            Some("bytes */64")
        );

        // HEAD keeps headers and clears body
        let get_resp = serve_file_with_range_blocking(
            &tmp_file,
            Some("audio/mpeg"),
            Some("track1"),
            None,
            "*",
        );
        assert_eq!(get_resp.status(), StatusCode::OK);
        assert_eq!(get_resp.body().len(), 64);
        assert_eq!(
            get_resp
                .headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("private, max-age=3600")
        );
        assert_eq!(
            get_resp
                .headers()
                .get(header::ETAG)
                .and_then(|v| v.to_str().ok()),
            Some("\"neiro-track1-64\"")
        );
        let head_resp = strip_body_for_head(get_resp);
        assert_eq!(head_resp.status(), StatusCode::OK);
        assert!(head_resp.body().is_empty());
        assert_eq!(
            head_resp
                .headers()
                .get(header::CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok()),
            Some("64")
        );

        let _ = std::fs::remove_file(&tmp_file);

        // Buffered out-of-bounds response also includes Content-Range: bytes */<available>
        let state = TrackBufferState {
            video_id: "vid12345678".to_string(),
            data: vec![1u8; 32],
            total_size: Some(64),
            mime: "audio/mp4".to_string(),
            complete: false,
            failed: false,
            downloading: false,
            seek_cache: HashMap::new(),
            seek_cache_order: VecDeque::new(),
        };
        let buf_416 = build_buffered_response(&state, 40, None, true, "*");
        assert_eq!(buf_416.status(), StatusCode::RANGE_NOT_SATISFIABLE);
        assert_eq!(
            buf_416
                .headers()
                .get(header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok()),
            Some("bytes */32")
        );
    }

    #[test]
    fn buffered_response_includes_cache_headers() {
        let state = TrackBufferState {
            video_id: "abc123def45".to_string(),
            data: vec![9u8; 128],
            total_size: Some(512),
            mime: "audio/webm".to_string(),
            complete: false,
            failed: false,
            downloading: true,
            seek_cache: HashMap::new(),
            seek_cache_order: VecDeque::new(),
        };
        let resp = build_buffered_response(&state, 16, Some(63), true, "*");
        assert_eq!(resp.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(
            resp.headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("private, max-age=3600")
        );
        assert_eq!(
            resp.headers()
                .get(header::ETAG)
                .and_then(|v| v.to_str().ok()),
            Some("\"neiro-abc123def45-512\"")
        );
        assert_eq!(
            resp.headers()
                .get(header::ACCEPT_RANGES)
                .and_then(|v| v.to_str().ok()),
            Some("bytes")
        );
        assert_eq!(
            resp.headers()
                .get(header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok()),
            Some("bytes 16-63/512")
        );
        assert_eq!(resp.body().len(), 48);
    }

    #[tokio::test]
    async fn buffer_cache_lru_and_active_track_pinning() {
        let cache = AudioBufferCache::default();
        let track_a = cache.get_or_create("trackA:high:false", "audio/webm").await;
        cache.pin_video("trackA").await;

        // Touching/inserting 8 other tracks must NOT evict pinned trackA.
        for i in 0..8 {
            let key = format!("other{i}:high:false");
            cache.get_or_create(&key, "audio/webm").await;
        }

        assert!(cache.get("trackA:high:false").await.is_some());
        assert!(!track_a.cancelled.load(Ordering::Relaxed));
        // Oldest unpinned entry (other0) should have been evicted.
        assert!(cache.get("other0:high:false").await.is_none());
        // Most recent entries remain.
        assert!(cache.get("other7:high:false").await.is_some());
    }

    #[test]
    fn retryable_media_status_classification() {
        for code in [403, 408, 429, 500, 502, 503, 504] {
            assert!(
                is_retryable_media_status(reqwest::StatusCode::from_u16(code).unwrap()),
                "expected {code} to be retryable"
            );
        }
        for code in [200, 206, 400, 401, 404, 416] {
            assert!(
                !is_retryable_media_status(reqwest::StatusCode::from_u16(code).unwrap()),
                "expected {code} not to be retryable"
            );
        }
    }

    #[test]
    fn validates_audio_payloads() {
        assert!(is_valid_audio_payload("audio/mp4", &[0x00, 0x00, 0x00, 0x18]));
        assert!(is_valid_audio_payload("audio/webm", &[0x1A, 0x45, 0xDF, 0xA3]));
        assert!(is_valid_audio_payload(
            "application/octet-stream",
            &[0x4F, 0x67, 0x67, 0x53]
        ));

        assert!(!is_valid_audio_payload("text/html", b"hello"));
        assert!(!is_valid_audio_payload("application/json", br#"{"err":1}"#));
        assert!(!is_valid_audio_payload(
            "application/vnd.apple.mpegurl",
            b"#EXTM3U"
        ));
        assert!(!is_valid_audio_payload(
            "audio/mp4",
            b"<!DOCTYPE html><html>portal</html>"
        ));
        assert!(!is_valid_audio_payload("audio/mp4", b"<html>blocked</html>"));
        assert!(!is_valid_audio_payload("audio/mp4", b"#EXTM3U\n#EXT-X-VERSION:3"));
    }

    #[test]
    fn test_next_adaptive_chunk_bytes_grows_and_shrinks_within_bounds() {
        // Fast download doubles up to MAX_BG_CHUNK_BYTES (512 KiB)
        assert_eq!(
            next_adaptive_chunk_bytes(128 * 1024, 500, true),
            256 * 1024
        );
        assert_eq!(
            next_adaptive_chunk_bytes(MAX_BG_CHUNK_BYTES, 200, true),
            MAX_BG_CHUNK_BYTES
        );
        // Mid-speed stays steady
        assert_eq!(
            next_adaptive_chunk_bytes(256 * 1024, 2_500, true),
            256 * 1024
        );
        // Slow or failed download halves down to MIN_BG_CHUNK_BYTES (64 KiB)
        assert_eq!(
            next_adaptive_chunk_bytes(512 * 1024, 5_000, true),
            256 * 1024
        );
        assert_eq!(
            next_adaptive_chunk_bytes(128 * 1024, 1_000, false),
            64 * 1024
        );
        assert_eq!(
            next_adaptive_chunk_bytes(MIN_BG_CHUNK_BYTES, 1_000, false),
            MIN_BG_CHUNK_BYTES
        );
    }

    #[test]
    fn test_seek_cache_only_accepts_non_empty_within_cap() {
        let mut state = TrackBufferState {
            video_id: "vid12345678".to_string(),
            data: Vec::new(),
            total_size: Some(16 * 1024 * 1024),
            mime: "audio/webm".to_string(),
            complete: false,
            failed: false,
            downloading: false,
            seek_cache: HashMap::new(),
            seek_cache_order: VecDeque::new(),
        };

        // Empty chunk ignored
        state.insert_seek_chunk(0, "audio/webm".into(), None, Vec::new());
        assert!(state.seek_cache.is_empty());

        // Oversized chunk ignored
        state.insert_seek_chunk(
            0,
            "audio/webm".into(),
            None,
            vec![1u8; MAX_SEEK_CACHE_BYTES + 1],
        );
        assert!(state.seek_cache.is_empty());

        // Normal chunks inserted and evicted cleanly at MAX_SEEK_CACHE_CHUNKS
        for i in 0..6u64 {
            state.insert_seek_chunk(i * 1024, "audio/webm".into(), None, vec![i as u8; 512]);
        }
        assert_eq!(state.seek_cache.len(), MAX_SEEK_CACHE_CHUNKS);
        assert!(!state.seek_cache.contains_key(&0));
        assert!(state.seek_cache.contains_key(&(5 * 1024)));
    }

    #[test]
    fn test_abr_quality_selection_and_normalization() {
        assert_eq!(normalize_quality_tier("low"), Some("low"));
        assert_eq!(normalize_quality_tier("NORMAL"), Some("normal"));
        assert_eq!(normalize_quality_tier("high"), Some("high"));
        assert_eq!(normalize_quality_tier("best_premium"), Some("best_premium"));
        assert_eq!(normalize_quality_tier("premium"), Some("best_premium"));
        assert_eq!(normalize_quality_tier("auto"), None);

        assert_eq!(select_abr_quality_for_bps(None, true), "best_premium");
        assert_eq!(select_abr_quality_for_bps(None, false), "high");
        assert_eq!(select_abr_quality_for_bps(Some(10_000.0), true), "low");
        assert_eq!(select_abr_quality_for_bps(Some(21_999.0), false), "low");
        assert_eq!(select_abr_quality_for_bps(Some(22_000.0), true), "normal");
        assert_eq!(select_abr_quality_for_bps(Some(47_999.0), false), "normal");
        assert_eq!(select_abr_quality_for_bps(Some(48_000.0), true), "high");
        assert_eq!(select_abr_quality_for_bps(Some(89_999.0), true), "high");
        assert_eq!(
            select_abr_quality_for_bps(Some(90_000.0), true),
            "best_premium"
        );
        assert_eq!(select_abr_quality_for_bps(Some(250_000.0), false), "high");

        assert_eq!(
            auto_disk_cache_tiers(true),
            &["best_premium", "high", "normal", "low"]
        );
        assert_eq!(auto_disk_cache_tiers(false), &["high", "normal", "low"]);
    }
}
