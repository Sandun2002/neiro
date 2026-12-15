use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::Duration;

use chrono::Utc;
use tauri::http::{header, Method, Request, Response, StatusCode};
use tauri::{AppHandle, Manager, UriSchemeResponder};

use crate::db::Database;
use crate::local;
use crate::models::StreamInfo;
use crate::ytmusic::YtMusicService;

const ACTIVATION_WINDOW_MS: i64 = 4_500;
const INITIAL_CHUNK_BYTES: u64 = 1024 * 1024;
const MAX_CHUNK_BYTES: u64 = 4 * 1024 * 1024;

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
    if request.method() == Method::OPTIONS {
        return Response::builder()
            .status(StatusCode::NO_CONTENT)
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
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
        return json_response(StatusCode::BAD_REQUEST, r#"{"error":"invalid uri"}"#);
    };

    if kind == "health" {
        return json_response(StatusCode::OK, r#"{"ok":true,"scheme":"neiro-media"}"#);
    }

    let range_header = request
        .headers()
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());

    if kind == "local" {
        if id.is_empty() {
            return json_response(StatusCode::BAD_REQUEST, r#"{"error":"missing track id"}"#);
        }
        let Some(db) = app.try_state::<Database>() else {
            return json_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                r#"{"error":"db unavailable"}"#,
            );
        };
        let path = match db.resolve_media_path(&id) {
            Ok(Some(p)) => p,
            Ok(None) => return json_response(StatusCode::NOT_FOUND, r#"{"error":"media not found"}"#),
            Err(e) => {
                return json_response(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    &format!(r#"{{"error":"{}"}}"#, e),
                )
            }
        };
        return serve_file_with_range(&path, range_header.as_deref());
    }

    if kind == "stream" {
        return serve_remote_stream(app, &id, range_header.as_deref()).await;
    }

    if kind == "cover" {
        if id.is_empty() {
            return json_response(StatusCode::BAD_REQUEST, r#"{"error":"missing track id"}"#);
        }
        let Some(db) = app.try_state::<Database>() else {
            return json_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                r#"{"error":"db unavailable"}"#,
            );
        };
        let Ok(app_data) = app.path().app_data_dir() else {
            return json_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                r#"{"error":"app_data_dir unavailable"}"#,
            );
        };
        let filename = match db.resolve_cover_filename(&id) {
            Ok(Some(f)) => f,
            Ok(None) => return json_response(StatusCode::NOT_FOUND, r#"{"error":"cover not found"}"#),
            Err(e) => {
                return json_response(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    &format!(r#"{{"error":"{}"}}"#, e),
                )
            }
        };
        let cover_path = local::covers_dir(&app_data).join(filename);
        let Ok(bytes) = std::fs::read(&cover_path) else {
            return json_response(StatusCode::NOT_FOUND, r#"{"error":"cover file missing"}"#);
        };
        let mime = guess_mime(&cover_path);
        return Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, mime)
            .header(header::CONTENT_LENGTH, bytes.len().to_string())
            .header(header::CACHE_CONTROL, "public, max-age=86400")
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
            .body(bytes)
            .unwrap_or_else(|_| {
                json_response(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    r#"{"error":"response build"}"#,
                )
            });
    }

    json_response(StatusCode::NOT_FOUND, r#"{"error":"unknown media host"}"#)
}

async fn serve_remote_stream(
    app: &AppHandle,
    video_id: &str,
    range_header: Option<&str>,
) -> Response<Vec<u8>> {
    let Some(db) = app.try_state::<Database>() else {
        return json_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            r#"{"error":"db unavailable"}"#,
        );
    };
    let Some(ytm) = app.try_state::<YtMusicService>() else {
        return json_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            r#"{"error":"ytmusic service unavailable"}"#,
        );
    };

    let settings = match db.get_settings() {
        Ok(s) => s,
        Err(e) => {
            return json_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                &format!(r#"{{"error":"{}"}}"#, e),
            )
        }
    };

    let mut info = match ytm.resolve_stream(video_id, &settings, &db).await {
        Ok(s) => s,
        Err(e) => {
            return json_response(
                StatusCode::BAD_GATEWAY,
                &format!(r#"{{"error":"{}"}}"#, e),
            )
        }
    };

    let upstream_range = compute_upstream_range(range_header);
    let mut resp = match fetch_upstream_range(&ytm, &info, &upstream_range, true).await {
        Ok(r) => r,
        Err(_) => match fetch_upstream_range(&ytm, &info, &upstream_range, false).await {
            Ok(r) => r,
            Err(e) => {
                return json_response(
                    StatusCode::BAD_GATEWAY,
                    &format!(r#"{{"error":"{}"}}"#, e),
                )
            }
        },
    };

    // Retry freshly-issued URLs during YouTube's 1-4.5s activation window
    while resp.status() == reqwest::StatusCode::FORBIDDEN
        && Utc::now().timestamp_millis() - info.issued_at_ms < ACTIVATION_WINDOW_MS
    {
        tokio::time::sleep(Duration::from_millis(250)).await;
        match fetch_upstream_range(&ytm, &info, &upstream_range, true).await {
            Ok(r) => resp = r,
            Err(_) => break,
        }
    }

    // If cached stream URL expired or went stale (>60s old) and returned 403, refresh once
    if resp.status() == reqwest::StatusCode::FORBIDDEN
        && Utc::now().timestamp_millis() - info.issued_at_ms > 60_000
    {
        ytm.invalidate_stream(video_id).await;
        if let Ok(fresh) = ytm.resolve_stream(video_id, &settings, &db).await {
            info = fresh;
            if let Ok(r) = fetch_upstream_range(&ytm, &info, &upstream_range, true).await {
                resp = r;
            }
        }
    }

    let status = StatusCode::from_u16(resp.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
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

    let bytes = match resp.bytes().await {
        Ok(b) => b.to_vec(),
        Err(e) => {
            return json_response(
                StatusCode::BAD_GATEWAY,
                &format!(r#"{{"error":"upstream body failed: {}"}}"#, e),
            )
        }
    };

    let mut builder = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, bytes.len().to_string())
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .header(
            header::ACCESS_CONTROL_EXPOSE_HEADERS,
            "content-length, content-range, accept-ranges",
        );

    if let Some(cr) = content_range {
        builder = builder.header(header::CONTENT_RANGE, cr);
    }

    builder.body(bytes).unwrap_or_else(|_| {
        json_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            r#"{"error":"response build"}"#,
        )
    })
}

async fn fetch_upstream_range(
    ytm: &YtMusicService,
    info: &StreamInfo,
    range: &str,
    pooled: bool,
) -> Result<reqwest::Response, reqwest::Error> {
    let fresh_client;
    let client = if pooled {
        &ytm.client.http
    } else {
        fresh_client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(8))
            .read_timeout(Duration::from_secs(12))
            .timeout(Duration::from_secs(20))
            .pool_max_idle_per_host(0)
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        &fresh_client
    };

    let mut req = client.get(&info.url).header("Range", range);
    for (k, v) in &info.headers {
        if !k.eq_ignore_ascii_case("range") && !k.eq_ignore_ascii_case("host") {
            req = req.header(k, v);
        }
    }
    req.send().await
}

fn compute_upstream_range(range_header: Option<&str>) -> String {
    let Some(hdr) = range_header else {
        return format!("bytes=0-{}", INITIAL_CHUNK_BYTES - 1);
    };
    let Some(spec) = hdr.strip_prefix("bytes=") else {
        return format!("bytes=0-{}", INITIAL_CHUNK_BYTES - 1);
    };
    let Some((a, b)) = spec.split_once('-') else {
        return format!("bytes=0-{}", INITIAL_CHUNK_BYTES - 1);
    };
    let start = a.trim().parse::<u64>().unwrap_or(0);
    if b.trim().is_empty() {
        return format!("bytes={}-{}", start, start + INITIAL_CHUNK_BYTES - 1);
    }
    if let Ok(end) = b.trim().parse::<u64>() {
        let capped_end = end.min(start.saturating_add(MAX_CHUNK_BYTES - 1));
        if capped_end >= start {
            return format!("bytes={}-{}", start, capped_end);
        }
    }
    format!("bytes={}-{}", start, start + INITIAL_CHUNK_BYTES - 1)
}

fn serve_file_with_range(path: &Path, range_header: Option<&str>) -> Response<Vec<u8>> {
    let mut file = match File::open(path) {
        Ok(f) => f,
        Err(_) => return json_response(StatusCode::NOT_FOUND, r#"{"error":"file missing"}"#),
    };

    let size = match file.metadata() {
        Ok(m) => m.len(),
        Err(_) => {
            return json_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                r#"{"error":"stat failed"}"#,
            )
        }
    };

    let mime = guess_mime(path);

    if let Some((start, end)) = range_header.and_then(|h| parse_range(h, size)) {
        let capped_end = end.min(start.saturating_add(MAX_CHUNK_BYTES - 1));
        let len = (capped_end - start + 1) as usize;
        let mut buf = vec![0u8; len];
        if file.seek(SeekFrom::Start(start)).is_err() || file.read_exact(&mut buf).is_err() {
            return json_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                r#"{"error":"read failed"}"#,
            );
        }

        Response::builder()
            .status(StatusCode::PARTIAL_CONTENT)
            .header(header::CONTENT_TYPE, mime)
            .header(header::ACCEPT_RANGES, "bytes")
            .header(header::CONTENT_LENGTH, len.to_string())
            .header(
                header::CONTENT_RANGE,
                format!("bytes {}-{}/{}", start, capped_end, size),
            )
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
            .header(
                header::ACCESS_CONTROL_EXPOSE_HEADERS,
                "content-length, content-range, accept-ranges",
            )
            .body(buf)
            .unwrap_or_else(|_| {
                json_response(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    r#"{"error":"response build"}"#,
                )
            })
    } else {
        let mut buf = Vec::with_capacity(size.min(16 * 1024 * 1024) as usize);
        if file.read_to_end(&mut buf).is_err() {
            return json_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                r#"{"error":"read failed"}"#,
            );
        }

        Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, mime)
            .header(header::ACCEPT_RANGES, "bytes")
            .header(header::CONTENT_LENGTH, buf.len().to_string())
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
            .header(
                header::ACCESS_CONTROL_EXPOSE_HEADERS,
                "content-length, content-range, accept-ranges",
            )
            .body(buf)
            .unwrap_or_else(|_| {
                json_response(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    r#"{"error":"response build"}"#,
                )
            })
    }
}

fn parse_range(header: &str, size: u64) -> Option<(u64, u64)> {
    if size == 0 {
        return None;
    }
    let spec = header.strip_prefix("bytes=")?;
    let (a, b) = spec.split_once('-')?;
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

fn json_response(status: StatusCode, body: &str) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .body(body.as_bytes().to_vec())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
