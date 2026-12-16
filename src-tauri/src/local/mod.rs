use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use lofty::picture::MimeType;
use lofty::prelude::*;
use lofty::probe::Probe;
use uuid::Uuid;
use walkdir::WalkDir;

use crate::db::Database;
use crate::error::AppResult;
use crate::models::{LocalTrackRecord, ScanSummary};

const SUPPORTED_EXTS: &[&str] = &["mp3", "flac", "m4a", "aac", "ogg", "opus", "wav", "webm"];

pub fn covers_dir(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join("local-covers")
}

pub fn remove_cover_files(app_data_dir: &Path, filenames: &[String]) {
    if filenames.is_empty() {
        return;
    }
    let dir = covers_dir(app_data_dir);
    for name in filenames {
        let _ = std::fs::remove_file(dir.join(name));
    }
}

pub fn is_supported_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|s| {
            let lower = s.to_ascii_lowercase();
            SUPPORTED_EXTS.contains(&lower.as_str())
        })
        .unwrap_or(false)
}

pub fn parse_filename_fallback(path: &Path) -> (String, String) {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("Untitled");

    if let Some((artist, title)) = stem.split_once(" - ") {
        let a = artist.trim();
        let t = title.trim();
        if !a.is_empty() && !t.is_empty() {
            return (a.to_string(), t.to_string());
        }
    }

    ("Unknown Artist".to_string(), stem.to_string())
}

#[derive(Default)]
pub struct LocalScanLock(pub tokio::sync::Mutex<()>);

pub fn normalize_folder_path(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let resolved = std::fs::canonicalize(trimmed).unwrap_or_else(|_| PathBuf::from(trimmed));
    let mut s = resolved.to_string_lossy().into_owned();
    #[cfg(target_os = "windows")]
    {
        if let Some(stripped) = s.strip_prefix(r"\\?\UNC\") {
            s = format!(r"\\{stripped}");
        } else if let Some(stripped) = s.strip_prefix(r"\\?\") {
            s = stripped.to_string();
        }
    }
    while s.len() > 1 && (s.ends_with('/') || s.ends_with('\\')) {
        #[cfg(target_os = "windows")]
        if s.len() == 3 && s.as_bytes().get(1) == Some(&b':') {
            break;
        }
        s.pop();
    }
    s
}

pub fn is_subpath_of(child: &str, parent: &str) -> bool {
    let c_norm = normalize_folder_path(child);
    let p_norm = normalize_folder_path(parent);
    if cfg!(windows) {
        let c_low = c_norm.to_ascii_lowercase();
        let p_low = p_norm.to_ascii_lowercase();
        if c_low == p_low {
            return true;
        }
        let prefix = if p_low.ends_with('\\') || p_low.ends_with('/') {
            p_low
        } else {
            format!("{p_low}\\")
        };
        c_low.starts_with(&prefix) || c_low.starts_with(&prefix.replace('\\', "/"))
    } else {
        if c_norm == p_norm {
            return true;
        }
        let prefix = if p_norm.ends_with('/') {
            p_norm
        } else {
            format!("{p_norm}/")
        };
        c_norm.starts_with(&prefix)
    }
}

pub fn scan_all_folders(db: &Database, app_data_dir: &Path) -> AppResult<ScanSummary> {
    let folders = db.list_local_folders()?;
    let mut summary = ScanSummary::default();

    for folder in folders {
        let partial = scan_folder(db, app_data_dir, &folder.path)?;
        summary.added += partial.added;
        summary.updated += partial.updated;
        summary.removed += partial.removed;
    }
    summary.total = db.count_local_tracks()?;
    Ok(summary)
}

pub fn scan_folder(db: &Database, app_data_dir: &Path, folder: &str) -> AppResult<ScanSummary> {
    let folder_path = Path::new(folder);
    if !folder_path.is_dir() {
        return Ok(ScanSummary {
            total: db.count_local_tracks()?,
            ..ScanSummary::default()
        });
    }

    let existing = db.local_track_fingerprints(folder)?;
    let mut seen_paths = HashSet::new();
    let mut summary = ScanSummary::default();

    let cover_root = covers_dir(app_data_dir);
    let _ = std::fs::create_dir_all(&cover_root);

    for entry in WalkDir::new(folder_path)
        .follow_links(false)
        .into_iter()
        .filter_map(|e| e.ok())
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if !is_supported_audio(path) {
            continue;
        }

        let path_str = path.to_string_lossy().into_owned();
        seen_paths.insert(path_str.clone());

        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let size = meta.len() as i64;
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        if let Some((_, prev_size, prev_mtime)) = existing.get(&path_str) {
            if *prev_size == size && *prev_mtime == mtime {
                continue;
            }
        }

        let existing_id = existing.get(&path_str).map(|(id, _, _)| id.clone());
        let track_id = existing_id
            .clone()
            .unwrap_or_else(|| format!("local-{}", Uuid::new_v4()));

        let record = extract_track_record(
            &track_id,
            path,
            &path_str,
            folder,
            size,
            mtime,
            &cover_root,
        );
        if let Some(old_cover) = db.upsert_local_track(&record)? {
            remove_cover_files(app_data_dir, &[old_cover]);
        }

        if existing_id.is_some() {
            summary.updated += 1;
        } else {
            summary.added += 1;
        }
    }

    let stale_paths: Vec<String> = existing
        .keys()
        .filter(|p| !seen_paths.contains(*p))
        .cloned()
        .collect();
    if !stale_paths.is_empty() {
        let (removed, stale_covers) = db.delete_local_tracks_by_paths(&stale_paths)?;
        summary.removed = removed;
        remove_cover_files(app_data_dir, &stale_covers);
    }

    summary.total = db.count_local_tracks()?;
    Ok(summary)
}

fn extract_track_record(
    id: &str,
    path: &Path,
    path_str: &str,
    folder: &str,
    size: i64,
    mtime: i64,
    cover_root: &Path,
) -> LocalTrackRecord {
    let (fallback_artist, fallback_title) = parse_filename_fallback(path);
    let format = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_else(|| "audio".to_string());

    let mut title = fallback_title;
    let mut artist = fallback_artist;
    let mut album: Option<String> = None;
    let mut duration_ms: Option<i64> = None;
    let mut cover: Option<String> = None;

    if let Ok(tagged) = Probe::open(path).and_then(|p| p.read()) {
        let dur = tagged.properties().duration();
        if !dur.is_zero() {
            duration_ms = Some(dur.as_millis() as i64);
        }

        if let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) {
            if let Some(t) = tag.title().filter(|s| !s.trim().is_empty()) {
                title = t.trim().to_string();
            }
            if let Some(a) = tag.artist().filter(|s| !s.trim().is_empty()) {
                artist = a.trim().to_string();
            }
            if let Some(alb) = tag.album().filter(|s| !s.trim().is_empty()) {
                album = Some(alb.trim().to_string());
            }

            if let Some(pic) = tag.pictures().first() {
                let ext = match pic.mime_type() {
                    Some(MimeType::Png) => "png",
                    Some(MimeType::Gif) => "gif",
                    Some(MimeType::Bmp) => "bmp",
                    Some(MimeType::Unknown(s)) if s.to_ascii_lowercase().contains("webp") => "webp",
                    _ => "jpg",
                };
                let filename = format!("{id}.{ext}");
                let dest = cover_root.join(&filename);
                if std::fs::write(&dest, pic.data()).is_ok() {
                    cover = Some(filename);
                }
            }
        }
    }

    LocalTrackRecord {
        id: id.to_string(),
        path: path_str.to_string(),
        folder: folder.to_string(),
        title,
        artist,
        album,
        duration_ms,
        cover,
        format,
        size,
        mtime,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_filename_fallback_and_filters_extensions() {
        assert!(is_supported_audio(Path::new("song.flac")));
        assert!(is_supported_audio(Path::new("TRACK.MP3")));
        assert!(is_supported_audio(Path::new("voice.opus")));
        assert!(!is_supported_audio(Path::new("cover.jpg")));
        assert!(!is_supported_audio(Path::new("notes.txt")));

        let (a1, t1) = parse_filename_fallback(Path::new(r"C:\Music\Kairo - Midnight Signal.flac"));
        assert_eq!(a1, "Kairo");
        assert_eq!(t1, "Midnight Signal");

        let (a2, t2) = parse_filename_fallback(Path::new(r"C:\Music\Instrumental_01.wav"));
        assert_eq!(a2, "Unknown Artist");
        assert_eq!(t2, "Instrumental_01");
    }
}
