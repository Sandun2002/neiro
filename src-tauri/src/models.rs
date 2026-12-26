use std::collections::HashMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistRef {
    pub id: Option<String>,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumRef {
    pub id: Option<String>,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub id: String,
    pub provider: String,
    pub provider_id: String,
    pub title: String,
    pub artists: Vec<ArtistRef>,
    pub album: Option<AlbumRef>,
    pub duration_ms: Option<i64>,
    pub cover_url: Option<String>,
    pub is_local: bool,
    pub local_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistSummary {
    pub id: String,
    pub name: String,
    pub track_count: i64,
    pub total_duration_ms: i64,
    pub cover_urls: Vec<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistDetail {
    pub id: String,
    pub name: String,
    pub tracks: Vec<Track>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub id: i64,
    pub track: Track,
    pub played_at: i64,
    pub ms_played: i64,
    pub source: String,
    pub skipped: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct YtmAccountStatus {
    pub signed_in: bool,
    pub display_name: Option<String>,
    pub handle: Option<String>,
    pub email: Option<String>,
    pub avatar_url: Option<String>,
    pub is_premium: bool,
    pub channel_id: Option<String>,
    pub data_sync_id: Option<String>,
}

fn default_one_f32() -> f32 {
    1.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioEffects {
    pub eq: [f32; 10],
    pub preset: String,
    pub bass: f32,
    pub reverb: f32,
    #[serde(default)]
    pub clarity: f32,
    #[serde(default)]
    pub surround: f32,
    #[serde(default)]
    pub crossfeed: bool,
    #[serde(default = "default_one_f32")]
    pub eq_q: f32,
    #[serde(default)]
    pub balance: f32,
    #[serde(default = "default_true")]
    pub limiter_enabled: bool,
    pub speed: f32,
    pub pitch: f32,
    pub spatial8d: f32,
    pub enabled: bool,
}

impl Default for AudioEffects {
    fn default() -> Self {
        Self {
            eq: [0.0; 10],
            preset: "flat".to_string(),
            bass: 0.0,
            reverb: 0.0,
            clarity: 0.0,
            surround: 0.0,
            crossfeed: false,
            eq_q: 1.0,
            balance: 0.0,
            limiter_enabled: true,
            speed: 1.0,
            pitch: 0.0,
            spatial8d: 0.0,
            enabled: true,
        }
    }
}

fn default_audio_cache_max_mb() -> u32 {
    2048
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub volume: f32,
    pub muted: bool,
    pub normalize_volume: bool,
    pub autoplay_radio: bool,
    pub theme_archetype: String,
    pub accent_hue: Option<f32>,
    pub surface_opacity: f32,
    pub mica: bool,
    pub reduce_motion: bool,
    pub performance: String,
    pub ui_scale: f32,
    pub close_to_tray: bool,
    pub discord_rpc: bool,
    pub ytm_stream_with_account: bool,
    pub ytm_audio_quality: String,
    pub ytm_sync_likes: bool,
    pub ytm_report_plays: bool,
    pub prepare_upcoming: bool,
    #[serde(default = "default_audio_cache_max_mb")]
    pub audio_cache_max_mb: u32,
    pub download_dir: Option<String>,
    pub download_format: String,
    pub effects: AudioEffects,
    pub onboarded: bool,
    #[serde(default = "default_true")]
    pub auto_update_tools: bool,
    #[serde(default)]
    pub mono_audio: bool,
    #[serde(default = "default_true")]
    pub gapless: bool,
    #[serde(default)]
    pub crossfade_secs: f32,
    #[serde(default)]
    pub output_device_id: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            volume: 0.85,
            muted: false,
            normalize_volume: true,
            autoplay_radio: true,
            theme_archetype: "studio".to_string(),
            accent_hue: None,
            surface_opacity: 0.78,
            mica: true,
            reduce_motion: false,
            performance: "balanced".to_string(),
            ui_scale: 1.0,
            close_to_tray: false,
            discord_rpc: false,
            ytm_stream_with_account: true,
            ytm_audio_quality: "best_premium".to_string(),
            ytm_sync_likes: true,
            ytm_report_plays: true,
            prepare_upcoming: true,
            audio_cache_max_mb: default_audio_cache_max_mb(),
            download_dir: None,
            download_format: "original".to_string(),
            effects: AudioEffects::default(),
            onboarded: false,
            auto_update_tools: true,
            mono_audio: false,
            gapless: true,
            crossfade_secs: 0.0,
            output_device_id: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowBounds {
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
}

impl Default for WindowBounds {
    fn default() -> Self {
        Self {
            x: None,
            y: None,
            width: 1280,
            height: 820,
            maximized: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowRuntimeState {
    pub focused: bool,
    pub visible: bool,
    pub mini: bool,
    pub maximized: bool,
}

impl Default for WindowRuntimeState {
    fn default() -> Self {
        Self {
            focused: true,
            visible: true,
            mini: false,
            maximized: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub name: String,
    pub version: String,
    pub platform: String,
    pub mica_supported: bool,
    pub cpu_threads: usize,
    pub suggested_performance: String,
    pub db_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySearchResult {
    pub tracks: Vec<Track>,
    pub playlists: Vec<PlaylistSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct YtmCookie {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
    pub secure: bool,
    pub expires: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumSummary {
    pub id: String,
    pub title: String,
    pub artists: Vec<ArtistRef>,
    pub year: Option<String>,
    pub cover_url: Option<String>,
    pub kind: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistSummary {
    pub id: String,
    pub name: String,
    pub subscribers: Option<String>,
    pub cover_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemotePlaylistSummary {
    pub id: String,
    pub title: String,
    pub author: Option<String>,
    pub track_count: Option<String>,
    pub cover_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ShelfItem {
    Track { track: Track },
    Album { album: AlbumSummary },
    Artist { artist: ArtistSummary },
    Playlist { playlist: RemotePlaylistSummary },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeShelf {
    pub title: String,
    pub items: Vec<ShelfItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeChip {
    pub title: String,
    pub params: String,
    pub selected: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeFeed {
    pub chips: Vec<HomeChip>,
    pub shelves: Vec<HomeShelf>,
    pub continuation: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResults {
    pub tracks: Vec<Track>,
    pub albums: Vec<AlbumSummary>,
    pub artists: Vec<ArtistSummary>,
    pub playlists: Vec<RemotePlaylistSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumDetail {
    pub id: String,
    pub title: String,
    pub artists: Vec<ArtistRef>,
    pub year: Option<String>,
    pub description: Option<String>,
    pub cover_url: Option<String>,
    pub tracks: Vec<Track>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistDetail {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub subscribers: Option<String>,
    pub cover_url: Option<String>,
    pub top_songs: Vec<Track>,
    pub albums: Vec<AlbumSummary>,
    pub singles: Vec<AlbumSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemotePlaylistDetail {
    pub id: String,
    pub title: String,
    pub author: Option<String>,
    pub description: Option<String>,
    pub cover_url: Option<String>,
    pub tracks: Vec<Track>,
    pub continuation: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistPage {
    pub tracks: Vec<Track>,
    pub continuation: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioCacheStats {
    pub total_bytes: u64,
    pub track_count: usize,
}

#[derive(Debug, Clone)]
pub struct StreamInfo {
    pub video_id: String,
    pub url: String,
    pub mime: String,
    pub bitrate_kbps: Option<u32>,
    pub codec: Option<String>,
    pub format_id: Option<String>,
    pub is_premium_stream: bool,
    pub resolved_with_account: bool,
    pub duration_ms: Option<i64>,
    pub loudness_db: Option<f64>,
    pub expires_at_ms: i64,
    pub issued_at_ms: i64,
    pub headers: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamMeta {
    pub video_id: String,
    pub stream_url: String,
    pub mime: String,
    pub bitrate_kbps: Option<u32>,
    pub codec: Option<String>,
    pub format_id: Option<String>,
    pub is_premium_stream: bool,
    pub duration_ms: Option<i64>,
    pub loudness_db: Option<f64>,
    pub resolved_quality: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkStatus {
    pub bytes_per_sec: f64,
    pub recommended_quality: String,
    pub sample_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricLine {
    pub time_ms: i64,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricsResult {
    pub track_id: String,
    pub source: Option<String>,
    pub kind: String,
    pub lines: Vec<LyricLine>,
    pub plain: Option<String>,
    pub offset_ms: i64,
    pub fetched_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalFolder {
    pub path: String,
    pub added_at: i64,
    pub track_count: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanSummary {
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
    pub total: usize,
}

#[derive(Debug, Clone)]
pub struct LocalTrackRecord {
    pub id: String,
    pub path: String,
    pub folder: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_ms: Option<i64>,
    pub cover: Option<String>,
    pub format: String,
    pub size: i64,
    pub mtime: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadItem {
    pub id: String,
    pub track: Track,
    pub format: String,
    pub quality: String,
    pub state: String,
    pub progress: f64,
    pub path: Option<String>,
    pub error: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoudnessRecord {
    pub track_id: String,
    pub lufs: f64,
    pub peak: f64,
    pub measured_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresencePayload {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub is_playing: bool,
    pub elapsed_secs: Option<i64>,
    pub duration_secs: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueSnapshot {
    pub queue: Vec<Track>,
    pub queue_index: i64,
    pub position_secs: f64,
    pub shuffle: bool,
    pub repeat: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolDiagnostics {
    pub ytdlp_available: bool,
    pub ytdlp_version: Option<String>,
    pub ffmpeg_available: bool,
    pub ffmpeg_version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolsUpdateResult {
    pub ytdlp_updated: bool,
    pub ytdlp_version: Option<String>,
    pub ytdlp_message: String,
    pub ffmpeg_updated: bool,
    pub ffmpeg_version: Option<String>,
    pub ffmpeg_message: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_app_settings_deserializes_legacy_json_with_new_defaults() {
        let mut legacy = serde_json::to_value(AppSettings::default()).unwrap();
        let obj = legacy.as_object_mut().unwrap();
        obj.remove("monoAudio");
        obj.remove("gapless");
        obj.remove("crossfadeSecs");
        obj.remove("outputDeviceId");

        let parsed: AppSettings = serde_json::from_value(legacy).unwrap();
        assert!(!parsed.mono_audio);
        assert!(parsed.gapless);
        assert_eq!(parsed.crossfade_secs, 0.0);
        assert!(parsed.output_device_id.is_empty());
    }

    #[test]
    fn test_audio_effects_deserializes_legacy_json_with_new_defaults() {
        let legacy_json = r#"{
            "eq": [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            "preset": "flat",
            "bass": 2.0,
            "reverb": 0.1,
            "speed": 1.0,
            "pitch": 0.0,
            "spatial8d": 0.0,
            "enabled": true
        }"#;
        let parsed: AudioEffects = serde_json::from_str(legacy_json).unwrap();
        assert_eq!(parsed.clarity, 0.0);
        assert_eq!(parsed.surround, 0.0);
        assert!(!parsed.crossfeed);
        assert_eq!(parsed.eq_q, 1.0);
        assert_eq!(parsed.balance, 0.0);
        assert!(parsed.limiter_enabled);
        assert_eq!(parsed.bass, 2.0);
        assert_eq!(parsed.reverb, 0.1);
        assert!(parsed.enabled);
    }
}
