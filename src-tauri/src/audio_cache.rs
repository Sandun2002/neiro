use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};
use crate::models::{AppSettings, AudioCacheStats, YtmAccountStatus};

pub fn expects_premium_stream(settings: &AppSettings, account: &YtmAccountStatus) -> bool {
    settings.ytm_stream_with_account
        && account.signed_in
        && account.is_premium
        && settings.ytm_audio_quality == "best_premium"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CachedTrackMeta {
    pub video_id: String,
    pub mime: String,
    pub size: u64,
    pub bitrate_kbps: Option<u32>,
    pub codec: Option<String>,
    pub format_id: Option<String>,
    pub is_premium_stream: bool,
    #[serde(default)]
    pub resolved_for_premium: bool,
    #[serde(default)]
    pub quality: String,
    pub duration_ms: Option<i64>,
    #[serde(default)]
    pub loudness_db: Option<f64>,
    pub last_accessed_ms: i64,
}

pub struct DiskAudioCache {
    dir: Arc<PathBuf>,
    write_lock: Arc<Mutex<()>>,
}

impl DiskAudioCache {
    pub fn new(dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&dir);
        Self {
            dir: Arc::new(dir),
            write_lock: Arc::new(Mutex::new(())),
        }
    }

    fn safe_id(video_id: &str) -> Option<&str> {
        let valid = !video_id.is_empty()
            && video_id.len() <= 64
            && video_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
        valid.then_some(video_id)
    }

    fn audio_path_in(dir: &Path, video_id: &str) -> PathBuf {
        dir.join(format!("{video_id}.audio"))
    }

    fn meta_path_in(dir: &Path, video_id: &str) -> PathBuf {
        dir.join(format!("{video_id}.json"))
    }

    pub async fn lookup(
        &self,
        video_id: &str,
        expected_quality: &str,
        expect_premium: bool,
    ) -> Option<(PathBuf, CachedTrackMeta)> {
        let id = Self::safe_id(video_id)?.to_string();
        let expected_quality = expected_quality.to_string();
        let dir = Arc::clone(&self.dir);
        let lock = Arc::clone(&self.write_lock);

        let result = tokio::task::spawn_blocking(move || {
            let _guard = lock.lock().ok()?;
            let audio_path = Self::audio_path_in(&dir, &id);
            let meta_path = Self::meta_path_in(&dir, &id);
            if !audio_path.is_file() || !meta_path.is_file() {
                return None;
            }
            let raw = fs::read_to_string(&meta_path).ok()?;
            let mut meta: CachedTrackMeta = serde_json::from_str(&raw).ok()?;
            let now = Utc::now().timestamp_millis();
            let stale_non_premium = expect_premium
                && !meta.is_premium_stream
                && now.saturating_sub(meta.last_accessed_ms) > 6 * 3600 * 1000;
            if meta.quality != expected_quality
                || (expect_premium && !meta.resolved_for_premium && !meta.is_premium_stream)
                || stale_non_premium
            {
                return None;
            }
            let file_len = fs::metadata(&audio_path).ok()?.len();
            if file_len == 0 || file_len != meta.size {
                return None;
            }

            let needs_touch = now - meta.last_accessed_ms > 60_000;
            if needs_touch {
                meta.last_accessed_ms = now;
            }
            Some((audio_path, meta, meta_path, needs_touch, now))
        })
        .await
        .ok()??;

        let (audio_path, meta, meta_path, needs_touch, now) = result;
        if needs_touch {
            let lock = Arc::clone(&self.write_lock);
            tokio::task::spawn_blocking(move || {
                let Ok(_guard) = lock.lock() else {
                    return;
                };
                if let Ok(raw) = fs::read_to_string(&meta_path) {
                    if let Ok(mut disk_meta) = serde_json::from_str::<CachedTrackMeta>(&raw) {
                        disk_meta.last_accessed_ms = now;
                        if let Ok(updated) = serde_json::to_string(&disk_meta) {
                            let touch_tmp = meta_path.with_extension("json.touch.tmp");
                            if fs::write(&touch_tmp, updated).is_ok() {
                                if fs::rename(&touch_tmp, &meta_path).is_err() {
                                    let _ = fs::remove_file(&touch_tmp);
                                }
                            } else {
                                let _ = fs::remove_file(&touch_tmp);
                            }
                        }
                    }
                }
            });
        }

        Some((audio_path, meta))
    }

    pub async fn put_atomic(&self, mut meta: CachedTrackMeta, bytes: &[u8], max_mb: u32) {
        if max_mb == 0 || bytes.is_empty() {
            return;
        }
        let Some(id) = Self::safe_id(&meta.video_id).map(str::to_string) else {
            return;
        };
        let cap_bytes = (max_mb as u64).saturating_mul(1024 * 1024);
        if (bytes.len() as u64) > cap_bytes {
            return;
        }

        let data = bytes.to_vec();
        let dir = Arc::clone(&self.dir);
        let lock = Arc::clone(&self.write_lock);

        let _ = tokio::task::spawn_blocking(move || {
            let Ok(_guard) = lock.lock() else {
                return;
            };
            let _ = fs::create_dir_all(&*dir);

            let tmp_path = dir.join(format!("{id}.tmp"));
            let meta_tmp_path = dir.join(format!("{id}.json.tmp"));
            let audio_path = Self::audio_path_in(&dir, &id);
            let meta_path = Self::meta_path_in(&dir, &id);

            if fs::write(&tmp_path, &data).is_err() {
                let _ = fs::remove_file(&tmp_path);
                return;
            }
            if fs::rename(&tmp_path, &audio_path).is_err() {
                let _ = fs::remove_file(&tmp_path);
                return;
            }

            meta.size = data.len() as u64;
            meta.last_accessed_ms = Utc::now().timestamp_millis();
            let meta_ok = serde_json::to_string(&meta)
                .ok()
                .and_then(|json_str| {
                    use std::io::Write;
                    let mut file = fs::File::create(&meta_tmp_path).ok()?;
                    file.write_all(json_str.as_bytes()).ok()?;
                    file.sync_all().ok()?;
                    drop(file);
                    fs::rename(&meta_tmp_path, &meta_path).ok()
                })
                .is_some();
            if !meta_ok {
                let _ = fs::remove_file(&meta_tmp_path);
                let _ = fs::remove_file(&audio_path);
                return;
            }

            Self::enforce_cap_sync(&dir, max_mb);
        })
        .await;
    }

    pub async fn remove(&self, video_id: &str) {
        let Some(id) = Self::safe_id(video_id).map(str::to_string) else {
            return;
        };
        let dir = Arc::clone(&self.dir);
        let lock = Arc::clone(&self.write_lock);
        let _ = tokio::task::spawn_blocking(move || {
            let Ok(_guard) = lock.lock() else {
                return;
            };
            let _ = fs::remove_file(Self::audio_path_in(&dir, &id));
            let _ = fs::remove_file(Self::meta_path_in(&dir, &id));
        })
        .await;
    }

    pub async fn purge_non_premium_best(&self) {
        let dir = Arc::clone(&self.dir);
        let lock = Arc::clone(&self.write_lock);
        let _ = tokio::task::spawn_blocking(move || {
            let Ok(_guard) = lock.lock() else {
                return;
            };
            let Ok(entries) = fs::read_dir(&*dir) else {
                return;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("json") {
                    continue;
                }
                let Ok(raw) = fs::read_to_string(&path) else {
                    continue;
                };
                let Ok(meta) = serde_json::from_str::<CachedTrackMeta>(&raw) else {
                    continue;
                };
                if meta.quality == "best_premium" && !meta.is_premium_stream {
                    if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                        let audio_path = dir.join(format!("{stem}.audio"));
                        if fs::remove_file(&audio_path).is_ok() {
                            let _ = fs::remove_file(&path);
                        }
                    }
                }
            }
        })
        .await;
    }

    pub async fn enforce_cap(&self, max_mb: u32) {
        let dir = Arc::clone(&self.dir);
        let lock = Arc::clone(&self.write_lock);
        let _ = tokio::task::spawn_blocking(move || {
            let Ok(_guard) = lock.lock() else {
                return;
            };
            Self::enforce_cap_sync(&dir, max_mb);
        })
        .await;
    }

    pub fn stats(&self) -> AudioCacheStats {
        let Ok(entries) = fs::read_dir(&*self.dir) else {
            return AudioCacheStats::default();
        };
        let mut total_bytes = 0u64;
        let mut track_count = 0usize;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("audio") {
                if let Ok(meta) = entry.metadata() {
                    total_bytes = total_bytes.saturating_add(meta.len());
                    track_count += 1;
                }
            }
        }
        AudioCacheStats {
            total_bytes,
            track_count,
        }
    }

    pub async fn clear(&self) -> AppResult<AudioCacheStats> {
        let dir = Arc::clone(&self.dir);
        let lock = Arc::clone(&self.write_lock);
        tokio::task::spawn_blocking(move || {
            let _guard = lock
                .lock()
                .map_err(|_| AppError::Internal("audio cache lock poisoned".into()))?;
            if let Ok(entries) = fs::read_dir(&*dir) {
                for entry in entries.flatten() {
                    let _ = fs::remove_file(entry.path());
                }
            }
            Ok(AudioCacheStats::default())
        })
        .await
        .map_err(|e| AppError::Internal(format!("audio cache clear failed: {e}")))?
    }

    fn enforce_cap_sync(dir: &Path, max_mb: u32) {
        let cap_bytes = (max_mb as u64).saturating_mul(1024 * 1024);
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };

        let mut items: Vec<(String, u64, i64)> = Vec::new();
        let mut total_bytes = 0u64;

        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("audio") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()).map(str::to_string) else {
                continue;
            };
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            let meta_path = dir.join(format!("{stem}.json"));
            let last_accessed = fs::read_to_string(&meta_path)
                .ok()
                .and_then(|raw| serde_json::from_str::<CachedTrackMeta>(&raw).ok())
                .map(|m| m.last_accessed_ms)
                .unwrap_or(0);

            total_bytes = total_bytes.saturating_add(size);
            items.push((stem, size, last_accessed));
        }

        if cap_bytes == 0 {
            for (stem, _, _) in items {
                if fs::remove_file(dir.join(format!("{stem}.audio"))).is_ok() {
                    let _ = fs::remove_file(dir.join(format!("{stem}.json")));
                }
            }
            return;
        }

        if total_bytes <= cap_bytes {
            return;
        }

        // Oldest last_accessed_ms first (LRU eviction)
        items.sort_by_key(|item| item.2);
        for (stem, size, _) in items {
            if total_bytes <= cap_bytes {
                break;
            }
            if fs::remove_file(dir.join(format!("{stem}.audio"))).is_ok() {
                let _ = fs::remove_file(dir.join(format!("{stem}.json")));
                total_bytes = total_bytes.saturating_sub(size);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_meta(
        id: &str,
        size: u64,
        ts: i64,
        quality: &str,
        is_premium: bool,
        resolved_for_premium: bool,
    ) -> CachedTrackMeta {
        CachedTrackMeta {
            video_id: id.to_string(),
            mime: "audio/webm".to_string(),
            size,
            bitrate_kbps: Some(160),
            codec: Some("opus".to_string()),
            format_id: Some("251".to_string()),
            is_premium_stream: is_premium,
            resolved_for_premium,
            quality: quality.to_string(),
            duration_ms: Some(180_000),
            loudness_db: None,
            last_accessed_ms: ts,
        }
    }

    #[tokio::test]
    async fn stores_retrieves_and_evicts_lru_over_cap() {
        let dir = std::env::temp_dir().join(format!("neiro_cache_test_{}", uuid::Uuid::new_v4()));
        let cache = DiskAudioCache::new(dir.clone());

        let chunk = vec![42u8; 600 * 1024]; // 600 KiB
        cache
            .put_atomic(
                sample_meta("trackA", chunk.len() as u64, 100, "best_premium", false, false),
                &chunk,
                1,
            )
            .await;
        // Ensure distinct timestamps
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        cache
            .put_atomic(
                sample_meta("trackB", chunk.len() as u64, 200, "best_premium", false, false),
                &chunk,
                1,
            )
            .await;

        // Cap is 1 MiB (1024 KiB): 2 * 600 KiB = 1200 KiB > 1024 KiB -> oldest (trackA) evicted
        assert!(cache.lookup("trackA", "best_premium", false).await.is_none());
        let (path_b, meta_b) = cache
            .lookup("trackB", "best_premium", false)
            .await
            .expect("trackB should remain");
        assert!(path_b.exists());
        assert_eq!(meta_b.size, 600 * 1024);

        let stats = cache.stats();
        assert_eq!(stats.track_count, 1);
        assert_eq!(stats.total_bytes, 600 * 1024);

        let cleared = cache.clear().await.unwrap();
        assert_eq!(cleared.track_count, 0);
        let _ = fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn lookup_rejects_quality_and_premium_mismatch_but_hits_non256k_premium_tracks() {
        let dir = std::env::temp_dir().join(format!("neiro_cache_qual_{}", uuid::Uuid::new_v4()));
        let cache = DiskAudioCache::new(dir.clone());

        let chunk = vec![7u8; 128 * 1024];
        // Cached while signed out at normal quality
        cache
            .put_atomic(
                sample_meta("trackQ", chunk.len() as u64, 100, "normal", false, false),
                &chunk,
                10,
            )
            .await;

        assert!(cache.lookup("trackQ", "normal", false).await.is_some());
        assert!(cache.lookup("trackQ", "best_premium", false).await.is_none());
        assert!(cache.lookup("trackQ", "normal", true).await.is_none());

        // Cached while signed out at best_premium -> must miss once signed into Premium
        cache
            .put_atomic(
                sample_meta("trackSignedOut", chunk.len() as u64, 100, "best_premium", false, false),
                &chunk,
                10,
            )
            .await;
        assert!(cache
            .lookup("trackSignedOut", "best_premium", true)
            .await
            .is_none());

        // Cached while signed into Premium for a track that only has non-256k streams -> must hit
        cache
            .put_atomic(
                sample_meta("trackNon256k", chunk.len() as u64, 100, "best_premium", false, true),
                &chunk,
                10,
            )
            .await;
        assert!(cache
            .lookup("trackNon256k", "best_premium", true)
            .await
            .is_some());

        // Recent (< 6h) non-256k entry resolved under premium session hits immediately
        let recent_ts = Utc::now().timestamp_millis() - 60_000;
        cache
            .put_atomic(
                sample_meta("trackRecent", chunk.len() as u64, recent_ts, "best_premium", false, true),
                &chunk,
                10,
            )
            .await;
        assert!(cache
            .lookup("trackRecent", "best_premium", true)
            .await
            .is_some());

        // Purging non-premium best_premium entries removes low-bitrate caches on upgrade
        cache.purge_non_premium_best().await;
        assert!(cache
            .lookup("trackNon256k", "best_premium", true)
            .await
            .is_none());
        // Other quality tiers stay untouched
        assert!(cache.lookup("trackQ", "normal", false).await.is_some());

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn test_cached_track_meta_deserializes_without_loudness_db() {
        let legacy_json = r#"{
            "videoId": "abc123def45",
            "mime": "audio/webm",
            "size": 123456,
            "bitrateKbps": 160,
            "codec": "opus",
            "formatId": "251",
            "isPremiumStream": false,
            "resolvedForPremium": false,
            "quality": "high",
            "durationMs": 200000,
            "lastAccessedMs": 1700000000000
        }"#;
        let meta: CachedTrackMeta = serde_json::from_str(legacy_json).unwrap();
        assert_eq!(meta.video_id, "abc123def45");
        assert_eq!(meta.loudness_db, None);
    }
}
