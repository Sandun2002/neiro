use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::Utc;
use tauri::{AppHandle, Emitter, Manager};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::sync::{Notify, Semaphore};
use uuid::Uuid;

use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::models::{DownloadItem, Track};
use crate::ytmusic::YtMusicService;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const MAX_CONCURRENT_DOWNLOADS: usize = 2;

type DownloadHandle = (Arc<AtomicBool>, Arc<Notify>);

pub struct DownloadManager {
    active: Mutex<HashMap<String, DownloadHandle>>,
    semaphore: Arc<Semaphore>,
}

impl Default for DownloadManager {
    fn default() -> Self {
        Self {
            active: Mutex::new(HashMap::new()),
            semaphore: Arc::new(Semaphore::new(MAX_CONCURRENT_DOWNLOADS)),
        }
    }
}

impl DownloadManager {
    pub fn cancel(&self, id: &str) {
        if let Ok(guard) = self.active.lock() {
            if let Some((flag, notify)) = guard.get(id) {
                flag.store(true, Ordering::Relaxed);
                notify.notify_waiters();
            }
        }
    }

    pub fn semaphore(&self) -> Arc<Semaphore> {
        self.semaphore.clone()
    }

    fn register(&self, id: &str) -> DownloadHandle {
        let flag = Arc::new(AtomicBool::new(false));
        let notify = Arc::new(Notify::new());
        if let Ok(mut guard) = self.active.lock() {
            if let Some((prev_flag, prev_notify)) = guard.insert(id.to_string(), (flag.clone(), notify.clone())) {
                prev_flag.store(true, Ordering::Relaxed);
                prev_notify.notify_waiters();
            }
        }
        (flag, notify)
    }

    fn unregister(&self, id: &str, flag: &Arc<AtomicBool>) -> bool {
        if let Ok(mut guard) = self.active.lock() {
            if guard.get(id).is_some_and(|(cur, _)| Arc::ptr_eq(cur, flag)) {
                guard.remove(id);
                return true;
            }
        }
        false
    }
}

pub fn default_download_dir(app: &AppHandle) -> PathBuf {
    if let Ok(audio) = app.path().audio_dir() {
        return audio.join("Neiro Downloads");
    }
    app.path()
        .app_data_dir()
        .unwrap_or_else(|_| std::env::temp_dir())
        .join("downloads")
}

pub fn sanitize_filename(name: &str) -> String {
    let mut cleaned = String::with_capacity(name.len());
    let mut prev_space = false;
    for ch in name.chars() {
        let forbidden = matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
            || ch.is_control();
        let mapped = if forbidden { ' ' } else { ch };
        if mapped.is_whitespace() {
            if !prev_space && !cleaned.is_empty() {
                cleaned.push(' ');
                prev_space = true;
            }
        } else {
            cleaned.push(mapped);
            prev_space = false;
        }
    }
    let trimmed = cleaned.trim().trim_matches('.');
    let limited: String = trimmed.chars().take(120).collect();
    if limited.is_empty() {
        "track".to_string()
    } else {
        limited.trim().to_string()
    }
}

pub async fn start_download(
    app: AppHandle,
    track: Track,
    format_override: Option<String>,
) -> AppResult<DownloadItem> {
    if track.is_local {
        return Err(AppError::InvalidInput(
            "Local files are already on disk".into(),
        ));
    }

    let db = app.state::<Database>();
    let settings = db.get_settings()?;
    let format = format_override
        .filter(|s| matches!(s.as_str(), "original" | "m4a" | "mp3"))
        .unwrap_or_else(|| settings.download_format.clone());

    let dir = settings
        .download_dir
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| default_download_dir(&app));
    std::fs::create_dir_all(&dir)?;

    let now = Utc::now().timestamp_millis();
    let initial = DownloadItem {
        id: track.id.clone(),
        track: track.clone(),
        format: format.clone(),
        quality: settings.ytm_audio_quality.clone(),
        state: "downloading".to_string(),
        progress: 0.0,
        path: None,
        error: None,
        created_at: now,
        updated_at: now,
    };

    db.upsert_download(&initial)?;
    let _ = app.emit("neiro:download-update", &initial);

    let manager = app.state::<DownloadManager>();
    let (cancel_flag, cancel_notify) = manager.register(&track.id);
    let semaphore = manager.semaphore();

    let app_clone = app.clone();
    let item_clone = initial.clone();
    tauri::async_runtime::spawn(async move {
        run_download_job(
            app_clone,
            item_clone,
            dir,
            cancel_flag,
            cancel_notify,
            semaphore,
        )
        .await;
    });

    Ok(initial)
}

async fn run_download_job(
    app: AppHandle,
    mut item: DownloadItem,
    dir: PathBuf,
    cancel_flag: Arc<AtomicBool>,
    cancel_notify: Arc<Notify>,
    semaphore: Arc<Semaphore>,
) {
    let permit = {
        let cancel_future = async {
            loop {
                let notified = cancel_notify.notified();
                tokio::pin!(notified);
                notified.as_mut().enable();
                if cancel_flag.load(Ordering::Relaxed) {
                    break;
                }
                notified.await;
            }
        };
        tokio::select! {
            _ = cancel_future => None,
            p = semaphore.acquire_owned() => p.ok(),
        }
    };

    let result = if cancel_flag.load(Ordering::Relaxed) {
        Err(AppError::Internal("cancelled".into()))
    } else if permit.is_none() {
        Err(AppError::Internal("download queue closed".into()))
    } else {
        execute_download(&app, &mut item, &dir, &cancel_flag, &cancel_notify).await
    };
    drop(permit);

    let db = app.state::<Database>();
    let manager = app.state::<DownloadManager>();
    let was_active = manager.unregister(&item.id, &cancel_flag);

    if cancel_flag.load(Ordering::Relaxed) {
        if let Ok(ref final_path) = result {
            let _ = tokio::fs::remove_file(final_path).await;
        }
        if !was_active {
            return;
        }
        item.state = "cancelled".to_string();
        item.path = None;
        item.error = None;
    } else {
        if !was_active {
            return;
        }
        match result {
            Ok(final_path) => {
                item.state = "completed".to_string();
                item.progress = 1.0;
                item.path = Some(final_path.to_string_lossy().into_owned());
                item.error = None;
            }
            Err(e) => {
                item.state = "failed".to_string();
                item.error = Some(e.to_string());
            }
        }
    }
    item.updated_at = Utc::now().timestamp_millis();
    if db.update_download_if_exists(&item).unwrap_or(false) {
        let _ = app.emit("neiro:download-update", &item);
    }
}

async fn execute_download(
    app: &AppHandle,
    item: &mut DownloadItem,
    dir: &Path,
    cancel_flag: &AtomicBool,
    cancel_notify: &Notify,
) -> AppResult<PathBuf> {
    let db = app.state::<Database>();
    let ytm = app.state::<YtMusicService>();
    let settings = db.get_settings()?;

    let info = ytm
        .resolve_stream(&item.track.provider_id, &settings, &db)
        .await?;

    if cancel_flag.load(Ordering::Relaxed) {
        return Err(AppError::Internal("cancelled".into()));
    }

    let artist_name = item
        .track
        .artists
        .iter()
        .map(|a| a.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let base_name = if artist_name.trim().is_empty() {
        sanitize_filename(&item.track.title)
    } else {
        sanitize_filename(&format!("{artist_name} - {}", item.track.title))
    };

    let source_ext = match info.mime.as_str() {
        "audio/mp4" => "m4a",
        "audio/webm" => "webm",
        "audio/ogg" => "ogg",
        "audio/mpeg" => "mp3",
        _ => "m4a",
    };

    let job_uuid = Uuid::new_v4();
    let part_path = dir.join(format!("{}.{}.part", base_name, job_uuid));
    let res = execute_download_inner(
        app,
        item,
        dir,
        &part_path,
        &base_name,
        &artist_name,
        source_ext,
        &info,
        cancel_flag,
        cancel_notify,
    )
    .await;
    if res.is_err() {
        let _ = tokio::fs::remove_file(&part_path).await;
    }
    res
}

#[allow(clippy::too_many_arguments)]
async fn execute_download_inner(
    app: &AppHandle,
    item: &mut DownloadItem,
    dir: &Path,
    part_path: &Path,
    base_name: &str,
    artist_name: &str,
    source_ext: &str,
    info: &crate::models::StreamInfo,
    cancel_flag: &AtomicBool,
    cancel_notify: &Notify,
) -> AppResult<PathBuf> {
    let db = app.state::<Database>();
    let ytm = app.state::<YtMusicService>();
    let mut req = ytm.client.http.get(&info.url);
    for (k, v) in &info.headers {
        if !k.eq_ignore_ascii_case("range") && !k.eq_ignore_ascii_case("host") {
            req = req.header(k, v);
        }
    }

    let mut resp = req
        .send()
        .await
        .map_err(|e| AppError::Internal(format!("download request failed: {e}")))?;

    if !resp.status().is_success() {
        return Err(AppError::Internal(format!(
            "upstream returned HTTP {}",
            resp.status()
        )));
    }

    let total_bytes = resp.content_length();
    let mut file = tokio::fs::File::create(part_path).await?;
    let mut downloaded: u64 = 0;
    let mut last_emit = Instant::now();
    let mut last_pct = -0.1f64;

    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| AppError::Internal(format!("download stream interrupted: {e}")))?
    {
        if cancel_flag.load(Ordering::Relaxed) {
            drop(file);
            return Err(AppError::Internal("cancelled".into()));
        }

        file.write_all(&chunk).await?;
        downloaded += chunk.len() as u64;

        if let Some(total) = total_bytes.filter(|&t| t > 0) {
            let pct = (downloaded as f64 / total as f64).min(0.99);
            if pct - last_pct >= 0.04 || last_emit.elapsed() >= Duration::from_millis(250) {
                if cancel_flag.load(Ordering::Relaxed) {
                    drop(file);
                    return Err(AppError::Internal("cancelled".into()));
                }
                last_pct = pct;
                last_emit = Instant::now();
                item.progress = pct;
                item.updated_at = Utc::now().timestamp_millis();
                if db.update_download_if_exists(item).unwrap_or(false) {
                    let _ = app.emit("neiro:download-update", &*item);
                } else {
                    drop(file);
                    return Err(AppError::Internal("cancelled".into()));
                }
            }
        }
    }
    file.flush().await?;
    drop(file);

    if cancel_flag.load(Ordering::Relaxed) {
        return Err(AppError::Internal("cancelled".into()));
    }

    let final_ext = match item.format.as_str() {
        "mp3" => "mp3",
        "m4a" => "m4a",
        _ => source_ext,
    };
    let final_path = unique_dest_path(dir, base_name, final_ext);

    if item.format == "mp3" || (item.format == "m4a" && source_ext != "m4a") {
        if cancel_flag.load(Ordering::Relaxed) {
            return Err(AppError::Internal("cancelled".into()));
        }
        item.state = "converting".to_string();
        item.progress = 0.99;
        item.updated_at = Utc::now().timestamp_millis();
        if db.update_download_if_exists(item).unwrap_or(false) {
            let _ = app.emit("neiro:download-update", &*item);
        } else {
            return Err(AppError::Internal("cancelled".into()));
        }

        if let Err(e) = transcode_with_ffmpeg(
            part_path,
            &final_path,
            &item.format,
            &item.track.title,
            artist_name,
            item.track.album.as_ref().map(|a| a.name.as_str()),
            cancel_flag,
            cancel_notify,
        )
        .await
        {
            let _ = tokio::fs::remove_file(&final_path).await;
            return Err(e);
        }
        let _ = tokio::fs::remove_file(part_path).await;
    } else {
        tokio::fs::rename(part_path, &final_path).await?;
    }

    if cancel_flag.load(Ordering::Relaxed) {
        let _ = tokio::fs::remove_file(&final_path).await;
        return Err(AppError::Internal("cancelled".into()));
    }

    Ok(final_path)
}

pub fn cleanup_orphaned_parts(app: &AppHandle, download_dir: Option<&str>) {
    let dir = download_dir
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| default_download_dir(app));
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("part") {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn unique_dest_path(dir: &Path, base: &str, ext: &str) -> PathBuf {
    let candidate = dir.join(format!("{base}.{ext}"));
    if !candidate.exists() {
        return candidate;
    }
    for i in 2..100 {
        let alt = dir.join(format!("{base} ({i}).{ext}"));
        if !alt.exists() {
            return alt;
        }
    }
    dir.join(format!("{base}-{}.{}", Utc::now().timestamp(), ext))
}

#[allow(clippy::too_many_arguments)]
async fn transcode_with_ffmpeg(
    input: &Path,
    output: &Path,
    format: &str,
    title: &str,
    artist: &str,
    album: Option<&str>,
    cancel_flag: &AtomicBool,
    cancel_notify: &Notify,
) -> AppResult<()> {
    if cancel_flag.load(Ordering::Relaxed) {
        return Err(AppError::Internal("cancelled".into()));
    }

    let mut cmd = Command::new(crate::tools::ffmpeg_binary());
    cmd.kill_on_drop(true);
    cmd.stdout(std::process::Stdio::null());
    cmd.stderr(std::process::Stdio::piped());
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    cmd.arg("-y").arg("-i").arg(input).arg("-vn");
    if format == "mp3" {
        cmd.args(["-c:a", "libmp3lame", "-b:a", "320k"]);
    } else {
        cmd.args(["-c:a", "aac", "-b:a", "256k"]);
    }
    cmd.arg("-metadata").arg(format!("title={title}"));
    if !artist.trim().is_empty() {
        cmd.arg("-metadata").arg(format!("artist={artist}"));
    }
    if let Some(alb) = album.filter(|s| !s.trim().is_empty()) {
        cmd.arg("-metadata").arg(format!("album={alb}"));
    }
    cmd.arg(output);

    let child = cmd.spawn().map_err(|e| {
        AppError::Internal(format!(
            "failed to run ffmpeg (ensure ffmpeg is installed or use Original format): {e}"
        ))
    })?;

    let wait_future = tokio::time::timeout(Duration::from_secs(120), child.wait_with_output());
    let cancel_future = async {
        loop {
            let notified = cancel_notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if cancel_flag.load(Ordering::Relaxed) {
                break;
            }
            notified.await;
        }
    };

    let out = tokio::select! {
        _ = cancel_future => {
            return Err(AppError::Internal("cancelled".into()));
        }
        res = wait_future => {
            res.map_err(|_| AppError::Internal("ffmpeg conversion timed out after 120s".into()))?
                .map_err(|e| {
                    AppError::Internal(format!(
                        "failed to run ffmpeg (ensure ffmpeg is installed or use Original format): {e}"
                    ))
                })?
        }
    };
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let tail = stderr.lines().last().unwrap_or("ffmpeg conversion failed");
        return Err(AppError::Internal(format!("ffmpeg error: {tail}")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_windows_illegal_filename_characters() {
        assert_eq!(
            sanitize_filename(r#"Kairo: <Midnight> / "Signal"?*"#),
            "Kairo Midnight Signal"
        );
        assert_eq!(sanitize_filename("   ...  "), "track");
    }
}
