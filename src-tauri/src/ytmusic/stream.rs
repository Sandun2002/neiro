use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Mutex as StdMutex;
use std::time::Duration;

use chrono::Utc;
use reqwest::Client;
use serde_json::{json, Value};
use tokio::process::Command;
use tokio::sync::{broadcast, RwLock};
use url::Url;

use crate::error::{AppError, AppResult};
use crate::models::{StreamInfo, YtmCookie};
use crate::ytmusic::auth::{is_signed_in_cookies, TempCookieFile};

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static DETECTED_JS_RUNTIME: std::sync::OnceLock<Option<&'static str>> =
    std::sync::OnceLock::new();

fn probe_binary_sync(bin: &str, arg: &str) -> bool {
    let mut cmd = std::process::Command::new(bin);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.arg(arg)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

pub fn detect_js_runtime() -> Option<&'static str> {
    *DETECTED_JS_RUNTIME.get_or_init(|| {
        if probe_binary_sync("deno", "--version") {
            Some("deno")
        } else if probe_binary_sync("node", "--version") {
            Some("node")
        } else if probe_binary_sync("qjs", "--version") {
            Some("quickjs")
        } else {
            None
        }
    })
}

static AUTH_YTDLP_COOLDOWN_UNTIL_MS: AtomicI64 = AtomicI64::new(0);

pub fn clear_auth_cooldown() {
    AUTH_YTDLP_COOLDOWN_UNTIL_MS.store(0, Ordering::Relaxed);
}

type InFlightMap = HashMap<String, broadcast::Sender<Result<StreamInfo, String>>>;

#[derive(Default)]
pub struct StreamCache {
    entries: RwLock<HashMap<String, StreamInfo>>,
    in_flight: StdMutex<InFlightMap>,
}

struct InFlightGuard<'a> {
    cache: &'a StreamCache,
    key: String,
    tx: broadcast::Sender<Result<StreamInfo, String>>,
    removed: bool,
}

impl<'a> InFlightGuard<'a> {
    fn finish(&mut self, result: &AppResult<StreamInfo>) {
        if !self.removed {
            let mut guard = self
                .cache
                .in_flight
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            guard.remove(&self.key);
            self.removed = true;
        }
        let payload = match result {
            Ok(info) => Ok(info.clone()),
            Err(err) => Err(err.to_string()),
        };
        let _ = self.tx.send(payload);
    }
}

impl Drop for InFlightGuard<'_> {
    fn drop(&mut self) {
        if !self.removed {
            let mut guard = self
                .cache
                .in_flight
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            guard.remove(&self.key);
            self.removed = true;
        }
    }
}

pub(crate) async fn resolve_with_coalescing<F, Fut>(
    cache: &StreamCache,
    key: &str,
    resolver: F,
) -> AppResult<StreamInfo>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = AppResult<StreamInfo>>,
{
    let mut resolver = Some(resolver);

    loop {
        if let Some(hit) = cache.get(key).await {
            return Ok(hit);
        }

        enum FlightRole {
            Leader(broadcast::Sender<Result<StreamInfo, String>>),
            Follower(broadcast::Receiver<Result<StreamInfo, String>>),
        }

        let role = {
            let mut guard = cache.in_flight.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(existing) = guard.get(key) {
                FlightRole::Follower(existing.subscribe())
            } else {
                let (tx, _) = broadcast::channel(1);
                guard.insert(key.to_string(), tx.clone());
                FlightRole::Leader(tx)
            }
        };

        match role {
            FlightRole::Leader(tx) => {
                let Some(f) = resolver.take() else {
                    let mut guard = cache.in_flight.lock().unwrap_or_else(|e| e.into_inner());
                    guard.remove(key);
                    return Err(AppError::Internal("stream resolution cancelled".into()));
                };

                let mut inflight_guard = InFlightGuard {
                    cache,
                    key: key.to_string(),
                    tx,
                    removed: false,
                };
                let result = f().await;
                inflight_guard.finish(&result);
                return result;
            }
            FlightRole::Follower(mut rx) => match rx.recv().await {
                Ok(Ok(info)) => return Ok(info),
                Ok(Err(msg)) => return Err(AppError::Internal(msg)),
                Err(broadcast::error::RecvError::Closed)
                | Err(broadcast::error::RecvError::Lagged(_)) => {
                    // Leader was cancelled before sending; loop to become the new leader.
                    continue;
                }
            },
        }
    }
}

impl StreamCache {
    pub async fn get(&self, key: &str) -> Option<StreamInfo> {
        let now = Utc::now().timestamp_millis();
        let guard = self.entries.read().await;
        guard
            .get(key)
            .filter(|info| info.expires_at_ms > now + 600_000)
            .cloned()
    }

    pub async fn put(&self, key: String, info: StreamInfo) {
        let now = Utc::now().timestamp_millis();
        let mut guard = self.entries.write().await;
        guard.retain(|_, v| v.expires_at_ms > now + 600_000);
        guard.insert(key, info);
        while guard.len() > 128 {
            if let Some(oldest_key) = guard
                .iter()
                .min_by_key(|(_, v)| v.expires_at_ms)
                .map(|(k, _)| k.clone())
            {
                guard.remove(&oldest_key);
            } else {
                break;
            }
        }
    }

    pub async fn invalidate_video(&self, video_id: &str) {
        let mut guard = self.entries.write().await;
        let prefix = format!("{video_id}:");
        guard.retain(|k, _| !k.starts_with(&prefix));
    }

    pub async fn clear(&self) {
        let mut guard = self.entries.write().await;
        guard.clear();
    }
}

pub fn validate_video_id(video_id: &str) -> AppResult<()> {
    let valid = video_id.len() == 11
        && video_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if !valid {
        return Err(AppError::InvalidInput(format!(
            "invalid YouTube video id: {video_id}"
        )));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub async fn resolve_stream(
    http: &Client,
    http_fresh: &Client,
    dns: &crate::net_dns::ResilientDnsResolver,
    cache: &StreamCache,
    video_id: &str,
    quality: &str,
    cookies: &[YtmCookie],
    with_account: bool,
) -> AppResult<StreamInfo> {
    validate_video_id(video_id)?;

    let cache_key = format!("{video_id}:{quality}:{with_account}");
    if let Some(hit) = cache.get(&cache_key).await {
        return Ok(hit);
    }
    if with_account && quality != "best_premium" {
        let anon_key = format!("{video_id}:{quality}:false");
        if let Some(hit) = cache.get(&anon_key).await {
            return Ok(hit);
        }
    }

    resolve_with_coalescing(cache, &cache_key, || async {
        // Fast native tier (~200ms) for anonymous or non-premium requests
        if !with_account || quality != "best_premium" {
            if let Ok(info) = try_native_android_vr(http, http_fresh, dns, video_id, quality).await
            {
                let store_key = format!("{video_id}:{quality}:false");
                cache.put(store_key, info.clone()).await;
                return Ok(info);
            }
        }

        // Primary Premium / resilient tier via on-demand yt-dlp (exits immediately)
        match resolve_via_ytdlp(video_id, quality, cookies, with_account).await {
            Ok(info) => {
                let in_cooldown = Utc::now().timestamp_millis()
                    < AUTH_YTDLP_COOLDOWN_UNTIL_MS.load(Ordering::Relaxed);
                if info.resolved_with_account {
                    if quality != "best_premium" || info.is_premium_stream || !in_cooldown {
                        cache
                            .put(format!("{video_id}:{quality}:true"), info.clone())
                            .await;
                    }
                } else {
                    cache
                        .put(format!("{video_id}:{quality}:false"), info.clone())
                        .await;
                }
                Ok(info)
            }
            Err(ytdlp_err) => {
                if let Ok(info) =
                    try_native_android_vr(http, http_fresh, dns, video_id, quality).await
                {
                    let store_key = format!("{video_id}:{quality}:false");
                    cache.put(store_key, info.clone()).await;
                    return Ok(info);
                }
                Err(ytdlp_err)
            }
        }
    })
    .await
}

async fn try_native_android_vr(
    http: &Client,
    http_fresh: &Client,
    dns: &crate::net_dns::ResilientDnsResolver,
    video_id: &str,
    quality: &str,
) -> AppResult<StreamInfo> {
    let body = json!({
        "videoId": video_id,
        "contentCheckOk": true,
        "racyCheckOk": true,
        "context": {
            "client": {
                "clientName": "ANDROID_VR",
                "clientVersion": "1.60.19",
                "deviceMake": "Oculus",
                "deviceModel": "Quest 3",
                "osName": "Android",
                "osVersion": "12L",
                "androidSdkVersion": 32,
                "hl": "en",
                "gl": "US"
            }
        }
    });

    let mut data: Option<Value> = None;
    let mut last_err = AppError::Internal("native player request failed".into());

    for attempt in 0..3u32 {
        let client = if attempt == 0 {
            http
        } else {
            let delay_ms = if attempt == 1 { 300 } else { 900 };
            tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            http_fresh
        };

        let attempt_res = tokio::time::timeout(Duration::from_secs(12), async {
            let resp = client
                .post("https://youtubei.googleapis.com/youtubei/v1/player?prettyPrint=false")
                .header("Content-Type", "application/json")
                .header("X-YouTube-Client-Name", "28")
                .header("X-YouTube-Client-Version", "1.60.19")
                .json(&body)
                .send()
                .await
                .map_err(|e| AppError::Internal(format!("native player request failed: {e}")))?;

            let status = resp.status();
            if !status.is_success() {
                return Err(AppError::Internal(format!("native player HTTP {status}")));
            }

            resp.json::<Value>()
                .await
                .map_err(|e| AppError::Internal(format!("native player json error: {e}")))
        })
        .await;

        match attempt_res {
            Ok(Ok(parsed)) => {
                data = Some(parsed);
                break;
            }
            Ok(Err(err)) => {
                let retryable = is_transient_network_error(&err.to_string());
                if retryable {
                    dns.evict_host("youtubei.googleapis.com").await;
                }
                last_err = err;
                if !retryable || attempt == 2 {
                    return Err(last_err);
                }
            }
            Err(_) => {
                dns.evict_host("youtubei.googleapis.com").await;
                last_err = AppError::Internal("native player request timed out after 12s".into());
                if attempt == 2 {
                    return Err(last_err);
                }
            }
        }
    }

    let data = data.ok_or(last_err)?;

    let formats = data["streamingData"]["adaptiveFormats"]
        .as_array()
        .ok_or_else(|| AppError::NotFound("no adaptive formats".into()))?;

    let chosen = select_best_audio_format(formats, quality)
        .ok_or_else(|| AppError::NotFound("no direct audio format url".into()))?;

    let url = chosen["url"]
        .as_str()
        .ok_or_else(|| AppError::NotFound("missing stream url".into()))?
        .to_string();

    let raw_mime = chosen["mimeType"]
        .as_str()
        .unwrap_or("audio/webm")
        .split(';')
        .next()
        .unwrap_or("audio/webm")
        .to_string();

    let codec = chosen["mimeType"]
        .as_str()
        .and_then(|m| m.split("codecs=\"").nth(1))
        .and_then(|s| s.split('"').next())
        .map(|s| s.to_string());

    let bitrate_kbps = chosen["averageBitrate"]
        .as_u64()
        .or_else(|| chosen["bitrate"].as_u64())
        .map(|b| (b / 1000) as u32);

    let duration_ms = chosen["approxDurationMs"]
        .as_str()
        .and_then(|s| s.parse::<i64>().ok());

    let format_id = chosen["itag"].as_u64().map(|id| id.to_string());
    let loudness_db = extract_loudness_db(&data);
    let now = Utc::now().timestamp_millis();
    let expires_at_ms = extract_expire_ms(&url).unwrap_or(now + 3 * 3600 * 1000);

    let mut headers = HashMap::new();
    headers.insert("Origin".into(), "https://www.youtube.com".into());
    headers.insert("Referer".into(), "https://www.youtube.com/".into());

    Ok(StreamInfo {
        video_id: video_id.to_string(),
        url,
        mime: raw_mime,
        bitrate_kbps,
        codec,
        format_id,
        is_premium_stream: false,
        resolved_with_account: false,
        duration_ms,
        loudness_db,
        expires_at_ms,
        issued_at_ms: now,
        headers,
    })
}

pub(crate) fn extract_loudness_db(data: &Value) -> Option<f64> {
    data["playerConfig"]["audioConfig"]["loudnessDb"]
        .as_f64()
        .filter(|v| v.is_finite() && (-40.0..=20.0).contains(v))
}

async fn resolve_via_ytdlp(
    video_id: &str,
    quality: &str,
    cookies: &[YtmCookie],
    with_account: bool,
) -> AppResult<StreamInfo> {
    let fmt = match quality {
        "best_premium" => "bestaudio[format_id^=141][protocol=https]/bestaudio[format_id^=774][protocol=https]/bestaudio[abr>=220][protocol=https]/251[protocol=https]/140[protocol=https]/bestaudio[ext=m4a][protocol=https]/bestaudio[ext=webm][protocol=https]/bestaudio[protocol=https]",
        "high" => "251[protocol=https]/140[protocol=https]/bestaudio[abr<=192][protocol=https]/bestaudio[protocol=https]",
        "normal" => "250[protocol=https]/139[protocol=https]/bestaudio[abr<=128][protocol=https]/bestaudio[protocol=https]",
        "low" => "249[protocol=https]/250[protocol=https]/139[protocol=https]/bestaudio[abr<=75][protocol=https]/worstaudio[protocol=https]/bestaudio[protocol=https]",
        _ => "bestaudio[format_id^=141][protocol=https]/bestaudio[format_id^=774][protocol=https]/bestaudio[abr>=220][protocol=https]/251[protocol=https]/140[protocol=https]/bestaudio[ext=m4a][protocol=https]/bestaudio[ext=webm][protocol=https]/bestaudio[protocol=https]",
    };

    let has_cookies = with_account && is_signed_in_cookies(cookies);
    let temp_cookies = if has_cookies {
        Some(TempCookieFile::write(cookies)?)
    } else {
        None
    };

    let cookie_path = temp_cookies.as_ref().map(|c| c.path().to_path_buf());
    let now_ms = Utc::now().timestamp_millis();
    let in_cooldown = now_ms < AUTH_YTDLP_COOLDOWN_UNTIL_MS.load(Ordering::Relaxed);

    if !in_cooldown {
        if let Some(ref ck_path) = cookie_path {
            let mut best_fallback: Option<StreamInfo> = None;
            let mut triggered_cooldown = false;

            // Attempt 1: web_music + web_safari with missing_pot so yt-dlp exposes 141/774 Premium streams.
            let mut skip_attempt_2 = false;
            match run_ytdlp(
                video_id,
                fmt,
                Some(ck_path),
                Some("youtube:player_client=web_music,web_safari;formats=missing_pot"),
                "https://music.youtube.com/watch?v=",
                25,
            )
            .await
            {
                Ok(info) => {
                    if quality != "best_premium" || info.is_premium_stream {
                        AUTH_YTDLP_COOLDOWN_UNTIL_MS.store(0, Ordering::Relaxed);
                        return Ok(info);
                    }
                    #[cfg(debug_assertions)]
                    eprintln!(
                        "[stream] attempt 1 non-premium stream for {video_id}: format_id={:?} bitrate={:?}kbps js_runtime={:?}",
                        info.format_id,
                        info.bitrate_kbps,
                        detect_js_runtime()
                    );
                    best_fallback = Some(info);
                }
                Err(e) => {
                    let msg = e.to_string().to_ascii_lowercase();
                    if msg.contains("reloaded") || msg.contains("not a bot") {
                        AUTH_YTDLP_COOLDOWN_UNTIL_MS
                            .store(Utc::now().timestamp_millis() + 300_000, Ordering::Relaxed);
                        triggered_cooldown = true;
                    } else if is_transient_network_error(&msg) {
                        // Retry Attempt 1 once instead of piling up Attempt 2 on a network outage.
                        tokio::time::sleep(Duration::from_millis(800)).await;
                        match run_ytdlp(
                            video_id,
                            fmt,
                            Some(ck_path),
                            Some("youtube:player_client=web_music,web_safari;formats=missing_pot"),
                            "https://music.youtube.com/watch?v=",
                            15,
                        )
                        .await
                        {
                            Ok(info) => {
                                if quality != "best_premium" || info.is_premium_stream {
                                    AUTH_YTDLP_COOLDOWN_UNTIL_MS.store(0, Ordering::Relaxed);
                                    return Ok(info);
                                }
                                best_fallback = Some(info);
                            }
                            Err(retry_err) => {
                                let retry_msg = retry_err.to_string().to_ascii_lowercase();
                                if is_transient_network_error(&retry_msg) {
                                    return Err(retry_err);
                                }
                                if retry_msg.contains("reloaded") || retry_msg.contains("not a bot")
                                {
                                    AUTH_YTDLP_COOLDOWN_UNTIL_MS.store(
                                        Utc::now().timestamp_millis() + 300_000,
                                        Ordering::Relaxed,
                                    );
                                    triggered_cooldown = true;
                                }
                                skip_attempt_2 = true;
                            }
                        }
                    }
                }
            }

            // Attempt 2: secondary Premium-capable clients (web_music,tv) before accepting a lower bitrate.
            if !triggered_cooldown && !skip_attempt_2 {
                match run_ytdlp(
                    video_id,
                    fmt,
                    Some(ck_path),
                    Some("youtube:player_client=web_music,tv;formats=missing_pot"),
                    "https://music.youtube.com/watch?v=",
                    15,
                )
                .await
                {
                    Ok(info) => {
                        if info.is_premium_stream {
                            AUTH_YTDLP_COOLDOWN_UNTIL_MS.store(0, Ordering::Relaxed);
                            return Ok(info);
                        }
                        #[cfg(debug_assertions)]
                        if quality == "best_premium" {
                            eprintln!(
                                "[stream] attempt 2 non-premium stream for {video_id}: format_id={:?} bitrate={:?}kbps js_runtime={:?}",
                                info.format_id,
                                info.bitrate_kbps,
                                detect_js_runtime()
                            );
                        }
                        if best_fallback.is_none() {
                            best_fallback = Some(info);
                        }
                    }
                    Err(e) => {
                        let msg = e.to_string().to_ascii_lowercase();
                        if msg.contains("reloaded") || msg.contains("not a bot") {
                            AUTH_YTDLP_COOLDOWN_UNTIL_MS
                                .store(Utc::now().timestamp_millis() + 300_000, Ordering::Relaxed);
                            triggered_cooldown = true;
                        }
                    }
                }
            }

            if !triggered_cooldown {
                if let Some(fb) = best_fallback {
                    AUTH_YTDLP_COOLDOWN_UNTIL_MS.store(0, Ordering::Relaxed);
                    return Ok(fb);
                }
            }
        }
    }

    match run_ytdlp(
        video_id,
        fmt,
        None,
        None,
        "https://www.youtube.com/watch?v=",
        25,
    )
    .await
    {
        Ok(info) => Ok(info),
        Err(e) => {
            if is_transient_network_error(&e.to_string()) {
                tokio::time::sleep(Duration::from_millis(800)).await;
                return run_ytdlp(
                    video_id,
                    fmt,
                    None,
                    None,
                    "https://www.youtube.com/watch?v=",
                    15,
                )
                .await;
            }
            Err(e)
        }
    }
}

pub(crate) fn is_transient_network_error(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    [
        "getaddrinfo",
        "timed out",
        "timeout",
        "connection",
        "transporterror",
        "network",
        "reset",
        "broken pipe",
        "eof",
        "dns",
        "502",
        "503",
        "504",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn is_js_challenge_error(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    [
        "n challenge",
        "nsig",
        "n-sig",
        "challenge solver",
        "ejs",
        "signature extraction",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

pub(crate) fn select_best_audio_format<'a>(
    formats: &'a [Value],
    quality: &str,
) -> Option<&'a Value> {
    let target_max_kbps: u64 = match quality {
        "low" => 75,
        "normal" => 135,
        "high" => 195,
        _ => 1000,
    };

    let mut audio_formats: Vec<&Value> = formats
        .iter()
        .filter(|f| {
            f["mimeType"]
                .as_str()
                .map(|m| m.starts_with("audio/"))
                .unwrap_or(false)
                && f["url"].as_str().map(|u| !u.is_empty()).unwrap_or(false)
        })
        .collect();

    if audio_formats.is_empty() {
        return None;
    }

    audio_formats.sort_by_key(|f| {
        let kbps = f["averageBitrate"]
            .as_u64()
            .or_else(|| f["bitrate"].as_u64())
            .unwrap_or(0)
            / 1000;
        let under_cap = kbps <= target_max_kbps;
        let opus_bonus = if f["mimeType"].as_str().unwrap_or("").contains("opus") {
            20
        } else {
            0
        };
        (under_cap, kbps + opus_bonus)
    });

    audio_formats.last().copied()
}

async fn run_ytdlp(
    video_id: &str,
    fmt: &str,
    cookie_path: Option<&std::path::Path>,
    extractor_args: Option<&str>,
    url_prefix: &str,
    timeout_secs: u64,
) -> AppResult<StreamInfo> {
    match run_ytdlp_inner(
        video_id,
        fmt,
        cookie_path,
        extractor_args,
        url_prefix,
        timeout_secs,
        false,
        false,
    )
    .await
    {
        Ok(info) => Ok(info),
        Err(e) if is_transient_network_error(&e.to_string()) => {
            // Immediately retry once with --force-ipv4 to bypass IPv6 blackholes.
            run_ytdlp_inner(
                video_id,
                fmt,
                cookie_path,
                extractor_args,
                url_prefix,
                15,
                false,
                true,
            )
            .await
        }
        Err(e)
            if matches!(detect_js_runtime(), Some("node" | "quickjs"))
                && is_js_challenge_error(&e.to_string()) =>
        {
            run_ytdlp_inner(
                video_id,
                fmt,
                cookie_path,
                extractor_args,
                url_prefix,
                15,
                true,
                false,
            )
            .await
        }
        Err(e) => Err(e),
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_ytdlp_inner(
    video_id: &str,
    fmt: &str,
    cookie_path: Option<&std::path::Path>,
    extractor_args: Option<&str>,
    url_prefix: &str,
    timeout_secs: u64,
    allow_remote_components: bool,
    force_ipv4: bool,
) -> AppResult<StreamInfo> {
    let mut cmd = Command::new(crate::tools::ytdlp_binary());
    cmd.kill_on_drop(true);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    cmd.args([
        "--dump-single-json",
        "--no-playlist",
        "--no-warnings",
        "--socket-timeout",
        "10",
        "--retries",
        "2",
        "-f",
        fmt,
    ]);
    if force_ipv4 {
        cmd.arg("--force-ipv4");
    }

    match detect_js_runtime() {
        Some(rt @ ("node" | "quickjs")) if allow_remote_components => {
            cmd.args(["--js-runtimes", rt, "--remote-components", "ejs:github"]);
        }
        Some(rt) => {
            cmd.args(["--js-runtimes", rt]);
        }
        None => {}
    }

    if let Some(ck) = cookie_path {
        cmd.arg("--cookies").arg(ck);
    }
    if let Some(ea) = extractor_args {
        cmd.arg("--extractor-args").arg(ea);
    }

    cmd.arg(format!("{url_prefix}{video_id}"));

    let output = tokio::time::timeout(Duration::from_secs(timeout_secs), cmd.output())
        .await
        .map_err(|_| AppError::Internal(format!("yt-dlp timed out after {timeout_secs}s")))?
        .map_err(|e| {
            AppError::Internal(format!(
                "failed to invoke yt-dlp (ensure yt-dlp is installed on PATH): {e}"
            ))
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let lower = stderr.to_ascii_lowercase();
        if lower.contains("getaddrinfo") || lower.contains("failed to resolve") {
            return Err(AppError::Internal(
                "Network/DNS lookup failed for YouTube — check your internet connection and retry"
                    .into(),
            ));
        }
        let msg = stderr
            .lines()
            .last()
            .unwrap_or("yt-dlp failed to resolve stream")
            .trim();
        return Err(AppError::Internal(format!("yt-dlp error: {msg}")));
    }

    let info: Value = serde_json::from_slice(&output.stdout)?;
    let url = info["url"]
        .as_str()
        .filter(|u| !u.is_empty())
        .ok_or_else(|| AppError::NotFound("yt-dlp returned no playable audio url".into()))?
        .to_string();

    let protocol = info["protocol"].as_str().unwrap_or("");
    if !is_direct_playable_stream(protocol, &url) {
        return Err(AppError::NotFound(format!(
            "unsupported manifest protocol: {protocol}"
        )));
    }

    let format_id = info["format_id"]
        .as_str()
        .map(|s| s.to_string())
        .or_else(|| info["format_id"].as_u64().map(|n| n.to_string()));
    let codec = info["acodec"]
        .as_str()
        .filter(|&c| c != "none")
        .map(|s| s.to_string());
    let bitrate_kbps = info["abr"].as_f64().map(|v| v.round() as u32);
    let duration_ms = info["duration"].as_f64().map(|d| (d * 1000.0).round() as i64);
    let loudness_db = info["loudness_db"]
        .as_f64()
        .filter(|v| v.is_finite() && (-40.0..=20.0).contains(v));

    let mime = match (info["ext"].as_str(), codec.as_deref()) {
        (Some("m4a"), _) | (Some("mp4"), _) => "audio/mp4",
        (Some("webm"), _) => "audio/webm",
        (Some("opus"), _) | (Some("ogg"), _) => "audio/ogg",
        (_, Some(c)) if c.contains("mp4a") => "audio/mp4",
        (_, Some(c)) if c.contains("opus") => "audio/webm",
        _ => "audio/mp4",
    }
    .to_string();

    let is_premium_stream = is_premium_format(format_id.as_deref(), bitrate_kbps);

    let mut headers = HashMap::new();
    if let Some(map) = info["http_headers"].as_object() {
        for (k, v) in map {
            if let Some(val) = v.as_str() {
                headers.insert(k.clone(), val.to_string());
            }
        }
    }

    let now = Utc::now().timestamp_millis();
    let expires_at_ms = extract_expire_ms(&url).unwrap_or(now + 3 * 3600 * 1000);

    Ok(StreamInfo {
        video_id: video_id.to_string(),
        url,
        mime,
        bitrate_kbps,
        codec,
        format_id,
        is_premium_stream,
        resolved_with_account: cookie_path.is_some(),
        duration_ms,
        loudness_db,
        expires_at_ms,
        issued_at_ms: now,
        headers,
    })
}

fn is_premium_format(format_id: Option<&str>, bitrate_kbps: Option<u32>) -> bool {
    format_id.is_some_and(|id| {
        id == "141" || id.starts_with("141-") || id == "774" || id.starts_with("774-")
    }) || bitrate_kbps.unwrap_or(0) >= 220
}

fn is_direct_playable_stream(protocol: &str, url: &str) -> bool {
    let p = protocol.to_ascii_lowercase();
    let u = url.to_ascii_lowercase();
    !(p.contains("m3u8")
        || p.contains("dash")
        || u.contains(".m3u8")
        || u.contains("manifest.googlevideo.com"))
}

fn extract_expire_ms(url_str: &str) -> Option<i64> {
    let parsed = Url::parse(url_str).ok()?;
    for (k, v) in parsed.query_pairs() {
        if k == "expire" {
            if let Ok(secs) = v.parse::<i64>() {
                return Some(secs * 1000);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_hls_and_dash_manifest_urls() {
        assert!(is_direct_playable_stream(
            "https",
            "https://rr1---sn.googlevideo.com/videoplayback?itag=251"
        ));
        assert!(!is_direct_playable_stream(
            "m3u8_native",
            "https://manifest.googlevideo.com/api/manifest/hls_playlist/..."
        ));
        assert!(!is_direct_playable_stream(
            "https",
            "https://example.com/audio/master.m3u8"
        ));
        assert!(!is_direct_playable_stream(
            "http_dash_segments",
            "https://rr1---sn.googlevideo.com/videoplayback"
        ));
    }

    #[test]
    fn recognizes_base_and_suffixed_premium_formats() {
        assert!(is_premium_format(Some("141"), Some(256)));
        assert!(is_premium_format(Some("141-drc"), Some(210)));
        assert!(is_premium_format(Some("774-1"), None));
        assert!(is_premium_format(Some("251"), Some(220)));
        assert!(!is_premium_format(Some("251"), Some(138)));
        assert!(!is_premium_format(Some("140"), Some(128)));
    }

    fn fake_stream(video_id: &str) -> StreamInfo {
        let now = Utc::now().timestamp_millis();
        StreamInfo {
            video_id: video_id.to_string(),
            url: format!("https://example.com/{video_id}"),
            mime: "audio/webm".into(),
            bitrate_kbps: Some(160),
            codec: Some("opus".into()),
            format_id: Some("251".into()),
            is_premium_stream: false,
            resolved_with_account: false,
            duration_ms: Some(180_000),
            loudness_db: None,
            expires_at_ms: now + 3_600_000,
            issued_at_ms: now,
            headers: HashMap::new(),
        }
    }

    #[test]
    fn classifies_transient_network_errors() {
        for msg in [
            "ERROR: Unable to download webpage: <urlopen error [Errno 11001] getaddrinfo failed>",
            "yt-dlp timed out after 18s",
            "request timeout",
            "Connection reset by peer",
            "TransportError: remote end closed connection",
            "Network/DNS lookup failed for YouTube",
            "broken pipe",
            "unexpected EOF",
            "HTTP Error 502: Bad Gateway",
            "HTTP Error 503: Service Unavailable",
            "HTTP Error 504: Gateway Timeout",
        ] {
            assert!(
                is_transient_network_error(msg),
                "expected transient error: {msg}"
            );
        }
        assert!(!is_transient_network_error("Video unavailable"));
        assert!(!is_transient_network_error("HTTP Error 403: Forbidden"));
    }

    #[tokio::test]
    async fn single_flight_coalesces_concurrent_requests() {
        use std::sync::atomic::AtomicUsize;
        use std::sync::Arc;

        let cache = Arc::new(StreamCache::default());
        let calls = Arc::new(AtomicUsize::new(0));
        let key = "abc123def45:best_premium:false";

        let c1 = Arc::clone(&cache);
        let c1_inner = Arc::clone(&cache);
        let calls1 = Arc::clone(&calls);
        let t1 = tokio::spawn(async move {
            resolve_with_coalescing(&c1, key, || async move {
                calls1.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(60)).await;
                let info = fake_stream("abc123def45");
                c1_inner.put(key.to_string(), info.clone()).await;
                Ok(info)
            })
            .await
        });

        // Give t1 a brief moment to register as leader.
        tokio::time::sleep(Duration::from_millis(10)).await;

        let c2 = Arc::clone(&cache);
        let calls2 = Arc::clone(&calls);
        let t2 = tokio::spawn(async move {
            resolve_with_coalescing(&c2, key, || async move {
                calls2.fetch_add(1, Ordering::SeqCst);
                Ok(fake_stream("abc123def45"))
            })
            .await
        });

        let r1 = t1.await.unwrap().unwrap();
        let r2 = t2.await.unwrap().unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(r1.url, r2.url);
    }

    #[tokio::test]
    async fn single_flight_cleans_up_on_leader_cancel() {
        let cache = StreamCache::default();
        let key = "xyz987uvw65:high:false";

        {
            let fut = resolve_with_coalescing(&cache, key, || async {
                tokio::time::sleep(Duration::from_secs(10)).await;
                Ok(fake_stream("xyz987uvw65"))
            });
            let timed = tokio::time::timeout(Duration::from_millis(30), fut).await;
            assert!(timed.is_err());
        }

        // Leader was dropped; subsequent call must succeed immediately instead of hanging.
        let res = resolve_with_coalescing(&cache, key, || async {
            Ok(fake_stream("xyz987uvw65"))
        })
        .await
        .unwrap();
        assert_eq!(res.video_id, "xyz987uvw65");
    }

    #[test]
    fn test_low_quality_prefers_under_75_kbps() {
        let formats = vec![
            json!({
                "itag": 249,
                "mimeType": "audio/webm; codecs=\"opus\"",
                "averageBitrate": 50000,
                "url": "https://example.com/50k"
            }),
            json!({
                "itag": 140,
                "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"",
                "averageBitrate": 130000,
                "url": "https://example.com/130k"
            }),
            json!({
                "itag": 141,
                "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"",
                "averageBitrate": 256000,
                "url": "https://example.com/256k"
            }),
        ];

        let chosen_low = select_best_audio_format(&formats, "low").unwrap();
        assert_eq!(chosen_low["itag"].as_u64(), Some(249));

        let chosen_normal = select_best_audio_format(&formats, "normal").unwrap();
        assert_eq!(chosen_normal["itag"].as_u64(), Some(140));

        let chosen_best = select_best_audio_format(&formats, "best_premium").unwrap();
        assert_eq!(chosen_best["itag"].as_u64(), Some(141));
    }

    #[test]
    fn test_extract_loudness_db_parses_valid_and_rejects_out_of_range() {
        let valid = json!({
            "playerConfig": {
                "audioConfig": {
                    "loudnessDb": 3.25
                }
            }
        });
        assert_eq!(extract_loudness_db(&valid), Some(3.25));

        let quiet = json!({
            "playerConfig": {
                "audioConfig": {
                    "loudnessDb": -12.5
                }
            }
        });
        assert_eq!(extract_loudness_db(&quiet), Some(-12.5));

        let too_loud = json!({
            "playerConfig": {
                "audioConfig": {
                    "loudnessDb": 25.0
                }
            }
        });
        assert_eq!(extract_loudness_db(&too_loud), None);

        let too_quiet = json!({
            "playerConfig": {
                "audioConfig": {
                    "loudnessDb": -45.0
                }
            }
        });
        assert_eq!(extract_loudness_db(&too_quiet), None);

        assert_eq!(extract_loudness_db(&json!({})), None);
    }
}
