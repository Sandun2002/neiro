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

#[derive(Debug, Clone, Serialize, Deserialize)]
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

impl Default for YtmAccountStatus {
    fn default() -> Self {
        Self {
            signed_in: false,
            display_name: None,
            handle: None,
            email: None,
            avatar_url: None,
            is_premium: false,
            channel_id: None,
            data_sync_id: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioEffects {
    pub eq: [f32; 10],
    pub preset: String,
    pub bass: f32,
    pub reverb: f32,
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
            speed: 1.0,
            pitch: 0.0,
            spatial8d: 0.0,
            enabled: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub volume: f32,
    pub muted: bool,
    pub crossfade_ms: i64,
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
    pub global_shortcuts: bool,
    pub discord_rpc: bool,
    pub ytm_stream_with_account: bool,
    pub ytm_audio_quality: String,
    pub ytm_sync_likes: bool,
    pub ytm_report_plays: bool,
    pub prepare_upcoming: bool,
    pub effects: AudioEffects,
    pub onboarded: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            volume: 0.85,
            muted: false,
            crossfade_ms: 0,
            normalize_volume: true,
            autoplay_radio: true,
            theme_archetype: "nocturne".to_string(),
            accent_hue: None,
            surface_opacity: 0.78,
            mica: true,
            reduce_motion: false,
            performance: "balanced".to_string(),
            ui_scale: 1.0,
            close_to_tray: false,
            global_shortcuts: true,
            discord_rpc: false,
            ytm_stream_with_account: true,
            ytm_audio_quality: "best_premium".to_string(),
            ytm_sync_likes: true,
            ytm_report_plays: true,
            prepare_upcoming: true,
            effects: AudioEffects::default(),
            onboarded: false,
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
