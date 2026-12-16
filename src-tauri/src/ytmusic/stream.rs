use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use chrono::Utc;
use reqwest::Client;
use serde_json::{json, Value};
use tokio::process::Command;
use tokio::sync::RwLock;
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

#[derive(Default)]
pub struct StreamCache {
    entries: RwLock<HashMap<String, StreamInfo>>,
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

pub async fn resolve_stream(
    http: &Client,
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

    // Fast native tier (~200ms) for anonymous or non-premium requests
    if !with_account || quality != "best_premium" {
        if let Ok(info) = try_native_android_vr(http, video_id, quality).await {
            let store_key = format!("{video_id}:{quality}:false");
            cache.put(store_key, info.clone()).await;
            return Ok(info);
        }
    }

    // Primary Premium / resilient tier via on-demand yt-dlp (exits immediately)
    match resolve_via_ytdlp(video_id, quality, cookies, with_account).await {
        Ok(info) => {
            let in_cooldown =
                Utc::now().timestamp_millis() < AUTH_YTDLP_COOLDOWN_UNTIL_MS.load(Ordering::Relaxed);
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
            if let Ok(info) = try_native_android_vr(http, video_id, quality).await {
                let store_key = format!("{video_id}:{quality}:false");
                cache.put(store_key, info.clone()).await;
                return Ok(info);
            }
            Err(ytdlp_err)
        }
    }
}

async fn try_native_android_vr(
    http: &Client,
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

    let resp = http
        .post("https://youtubei.googleapis.com/youtubei/v1/player?prettyPrint=false")
        .header("Content-Type", "application/json")
        .header("X-YouTube-Client-Name", "28")
        .header("X-YouTube-Client-Version", "1.60.19")
        .json(&body)
        .send()
        .await
        .map_err(|e| AppError::Internal(format!("native player request failed: {e}")))?;

    if !resp.status().is_success() {
        return Err(AppError::Internal(format!(
            "native player HTTP {}",
            resp.status()
        )));
    }

    let data: Value = resp
        .json()
        .await
        .map_err(|e| AppError::Internal(format!("native player json error: {e}")))?;

    let formats = data["streamingData"]["adaptiveFormats"]
        .as_array()
        .ok_or_else(|| AppError::NotFound("no adaptive formats".into()))?;

    let target_max_kbps: u64 = match quality {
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
        return Err(AppError::NotFound("no direct audio format url".into()));
    }

    audio_formats.sort_by_key(|f| {
        let kbps = f["averageBitrate"]
            .as_u64()
            .or_else(|| f["bitrate"].as_u64())
            .unwrap_or(0)
            / 1000;
        let under_cap = kbps <= target_max_kbps;
        let opus_bonus = if f["mimeType"]
            .as_str()
            .unwrap_or("")
            .contains("opus")
        {
            20
        } else {
            0
        };
        (under_cap, kbps + opus_bonus)
    });

    let chosen = *audio_formats
        .last()
        .ok_or_else(|| AppError::NotFound("no chosen audio format".into()))?;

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
        expires_at_ms,
        issued_at_ms: now,
        headers,
    })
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
            match run_ytdlp(
                video_id,
                fmt,
                Some(ck_path),
                Some("youtube:player_client=web_music,web_safari;formats=missing_pot"),
                "https://music.youtube.com/watch?v=",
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
                    }
                }
            }

            // Attempt 2: secondary Premium-capable clients (web_music,tv) before accepting a lower bitrate.
            if !triggered_cooldown {
                match run_ytdlp(
                    video_id,
                    fmt,
                    Some(ck_path),
                    Some("youtube:player_client=web_music,tv;formats=missing_pot"),
                    "https://music.youtube.com/watch?v=",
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
    )
    .await
    {
        Ok(info) => Ok(info),
        Err(e) => {
            let msg = e.to_string().to_ascii_lowercase();
            if msg.contains("getaddrinfo")
                || msg.contains("timed out")
                || msg.contains("connection")
                || msg.contains("transporterror")
                || msg.contains("network/dns")
            {
                tokio::time::sleep(Duration::from_millis(1_200)).await;
                return run_ytdlp(
                    video_id,
                    fmt,
                    None,
                    None,
                    "https://www.youtube.com/watch?v=",
                )
                .await;
            }
            Err(e)
        }
    }
}

async fn run_ytdlp(
    video_id: &str,
    fmt: &str,
    cookie_path: Option<&std::path::Path>,
    extractor_args: Option<&str>,
    url_prefix: &str,
) -> AppResult<StreamInfo> {
    let mut cmd = Command::new(crate::tools::ytdlp_binary());
    cmd.kill_on_drop(true);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    cmd.args([
        "--dump-single-json",
        "--no-playlist",
        "--no-warnings",
        "-f",
        fmt,
    ]);

    match detect_js_runtime() {
        Some(rt @ ("node" | "quickjs")) => {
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

    let output = tokio::time::timeout(Duration::from_secs(18), cmd.output())
        .await
        .map_err(|_| AppError::Internal("yt-dlp timed out after 18s".into()))?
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
}
