use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use tauri::http::{header, Request, Response, StatusCode};
use tauri::{AppHandle, Manager};

use crate::db::Database;

pub fn handle_media_request(app: &AppHandle, request: Request<Vec<u8>>) -> Response<Vec<u8>> {
    let uri = request.uri().to_string();
    let Ok(parsed) = url::Url::parse(&uri) else {
        return json_response(StatusCode::BAD_REQUEST, r#"{"error":"invalid uri"}"#);
    };

    let host = parsed.host_str().unwrap_or_default();
    if host == "health" {
        return json_response(StatusCode::OK, r#"{"ok":true,"scheme":"neiro-media"}"#);
    }

    if host != "local" {
        return json_response(StatusCode::NOT_FOUND, r#"{"error":"unknown media host"}"#);
    }

    let id = parsed.path().trim_start_matches('/');
    if id.is_empty() {
        return json_response(StatusCode::BAD_REQUEST, r#"{"error":"missing track id"}"#);
    }

    let Some(db) = app.try_state::<Database>() else {
        return json_response(StatusCode::INTERNAL_SERVER_ERROR, r#"{"error":"db unavailable"}"#);
    };

    let path = match db.resolve_media_path(id) {
        Ok(Some(p)) => p,
        Ok(None) => return json_response(StatusCode::NOT_FOUND, r#"{"error":"media not found"}"#),
        Err(e) => {
            return json_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                &format!(r#"{{"error":"{}"}}"#, e),
            )
        }
    };

    let range_header = request
        .headers()
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok());

    serve_file_with_range(&path, range_header)
}

fn serve_file_with_range(path: &Path, range_header: Option<&str>) -> Response<Vec<u8>> {
    let mut file = match File::open(path) {
        Ok(f) => f,
        Err(_) => return json_response(StatusCode::NOT_FOUND, r#"{"error":"file missing"}"#),
    };

    let size = match file.metadata() {
        Ok(m) => m.len(),
        Err(_) => return json_response(StatusCode::INTERNAL_SERVER_ERROR, r#"{"error":"stat failed"}"#),
    };

    let mime = guess_mime(path);

    if let Some((start, end)) = range_header.and_then(|h| parse_range(h, size)) {
        // Cap single range chunk at 4 MiB so seeking and initial buffering remain snappy and bounded in RAM.
        let capped_end = end.min(start.saturating_add(4 * 1024 * 1024 - 1));
        let len = (capped_end - start + 1) as usize;
        let mut buf = vec![0u8; len];
        if file.seek(SeekFrom::Start(start)).is_err() || file.read_exact(&mut buf).is_err() {
            return json_response(StatusCode::INTERNAL_SERVER_ERROR, r#"{"error":"read failed"}"#);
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
            .body(buf)
            .unwrap_or_else(|_| json_response(StatusCode::INTERNAL_SERVER_ERROR, r#"{"error":"response build"}"#))
    } else {
        let mut buf = Vec::with_capacity(size.min(16 * 1024 * 1024) as usize);
        if file.read_to_end(&mut buf).is_err() {
            return json_response(StatusCode::INTERNAL_SERVER_ERROR, r#"{"error":"read failed"}"#);
        }

        Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, mime)
            .header(header::ACCEPT_RANGES, "bytes")
            .header(header::CONTENT_LENGTH, buf.len().to_string())
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
            .body(buf)
            .unwrap_or_else(|_| json_response(StatusCode::INTERNAL_SERVER_ERROR, r#"{"error":"response build"}"#))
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
