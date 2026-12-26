export interface ArtistRef {
  id: string | null;
  name: string;
}

export interface AlbumRef {
  id: string | null;
  name: string;
}

export interface Track {
  id: string;
  provider: string;
  providerId: string;
  title: string;
  artists: ArtistRef[];
  album: AlbumRef | null;
  durationMs: number | null;
  coverUrl: string | null;
  isLocal: boolean;
  localPath: string | null;
}

export interface PlaylistSummary {
  id: string;
  name: string;
  trackCount: number;
  totalDurationMs: number;
  coverUrls: string[];
  createdAt: number;
  updatedAt: number;
}

export interface PlaylistDetail {
  id: string;
  name: string;
  tracks: Track[];
  createdAt: number;
  updatedAt: number;
}

export interface HistoryEntry {
  id: number;
  track: Track;
  playedAt: number;
  msPlayed: number;
  source: string;
  skipped: boolean;
}

export interface YtmAccountStatus {
  signedIn: boolean;
  displayName: string | null;
  handle: string | null;
  email: string | null;
  avatarUrl: string | null;
  isPremium: boolean;
  channelId: string | null;
  dataSyncId: string | null;
}

export interface AudioEffects {
  eq: number[];
  preset: string;
  bass: number;
  reverb: number;
  clarity: number;
  surround: number;
  crossfeed: boolean;
  eqQ: number;
  balance: number;
  limiterEnabled: boolean;
  speed: number;
  pitch: number;
  spatial8d: number;
  enabled: boolean;
}

export type YtmAudioQuality = "auto" | "best_premium" | "high" | "normal" | "low";
export type PerformanceMode = "low" | "balanced" | "high";

export interface NetworkStatus {
  bytesPerSec: number;
  recommendedQuality: "low" | "normal" | "high" | "best_premium";
  sampleCount: number;
}

export interface AppSettings {
  volume: number;
  muted: boolean;
  normalizeVolume: boolean;
  autoplayRadio: boolean;
  themeArchetype: string;
  accentHue: number | null;
  surfaceOpacity: number;
  mica: boolean;
  reduceMotion: boolean;
  performance: PerformanceMode;
  uiScale: number;
  closeToTray: boolean;
  discordRpc: boolean;
  ytmStreamWithAccount: boolean;
  ytmAudioQuality: YtmAudioQuality;
  ytmSyncLikes: boolean;
  ytmReportPlays: boolean;
  prepareUpcoming: boolean;
  audioCacheMaxMb: number;
  downloadDir: string | null;
  downloadFormat: "original" | "m4a" | "mp3" | string;
  effects: AudioEffects;
  onboarded: boolean;
  autoUpdateTools: boolean;
  monoAudio: boolean;
  gapless: boolean;
  crossfadeSecs: number;
  outputDeviceId: string;
}

export const DEFAULT_SETTINGS: AppSettings = {
  volume: 0.85,
  muted: false,
  normalizeVolume: true,
  autoplayRadio: true,
  themeArchetype: "studio",
  accentHue: null,
  surfaceOpacity: 0.78,
  mica: true,
  reduceMotion: false,
  performance: "balanced",
  uiScale: 1.0,
  closeToTray: false,
  discordRpc: false,
  ytmStreamWithAccount: true,
  ytmAudioQuality: "best_premium",
  ytmSyncLikes: true,
  ytmReportPlays: true,
  prepareUpcoming: true,
  audioCacheMaxMb: 2048,
  downloadDir: null,
  downloadFormat: "original",
  effects: {
    eq: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    preset: "flat",
    bass: 0,
    reverb: 0,
    clarity: 0,
    surround: 0,
    crossfeed: false,
    eqQ: 1,
    balance: 0,
    limiterEnabled: true,
    speed: 1,
    pitch: 0,
    spatial8d: 0,
    enabled: true,
  },
  onboarded: true,
  autoUpdateTools: true,
  monoAudio: false,
  gapless: true,
  crossfadeSecs: 0,
  outputDeviceId: "",
};

export interface WindowRuntimeState {
  focused: boolean;
  visible: boolean;
  mini: boolean;
  maximized: boolean;
}

export interface AppInfo {
  name: string;
  version: string;
  platform: string;
  micaSupported: boolean;
  cpuThreads: number;
  suggestedPerformance: PerformanceMode;
  dbPath: string;
}

export interface LibrarySearchResult {
  tracks: Track[];
  playlists: PlaylistSummary[];
}

export interface AlbumSummary {
  id: string;
  title: string;
  artists: ArtistRef[];
  year: string | null;
  coverUrl: string | null;
  kind: string | null;
}

export interface ArtistSummary {
  id: string;
  name: string;
  subscribers: string | null;
  coverUrl: string | null;
}

export interface RemotePlaylistSummary {
  id: string;
  title: string;
  author: string | null;
  trackCount: string | null;
  coverUrl: string | null;
}

export type ShelfItem =
  | { kind: "track"; track: Track }
  | { kind: "album"; album: AlbumSummary }
  | { kind: "artist"; artist: ArtistSummary }
  | { kind: "playlist"; playlist: RemotePlaylistSummary };

export interface HomeShelf {
  title: string;
  items: ShelfItem[];
}

export interface HomeChip {
  title: string;
  params: string;
  selected: boolean;
}

export interface HomeFeed {
  chips: HomeChip[];
  shelves: HomeShelf[];
  continuation: string | null;
}

export interface SearchResults {
  tracks: Track[];
  albums: AlbumSummary[];
  artists: ArtistSummary[];
  playlists: RemotePlaylistSummary[];
}

export interface AlbumDetail {
  id: string;
  title: string;
  artists: ArtistRef[];
  year: string | null;
  description: string | null;
  coverUrl: string | null;
  tracks: Track[];
}

export interface ArtistDetail {
  id: string;
  name: string;
  description: string | null;
  subscribers: string | null;
  coverUrl: string | null;
  topSongs: Track[];
  albums: AlbumSummary[];
  singles: AlbumSummary[];
}

export interface RemotePlaylistDetail {
  id: string;
  title: string;
  author: string | null;
  description: string | null;
  coverUrl: string | null;
  tracks: Track[];
  continuation: string | null;
}

export interface PlaylistPage {
  tracks: Track[];
  continuation: string | null;
}

export interface AudioCacheStats {
  totalBytes: number;
  trackCount: number;
}

export interface StreamMeta {
  videoId: string;
  streamUrl: string;
  mime: string;
  bitrateKbps: number | null;
  codec: string | null;
  formatId: string | null;
  isPremiumStream: boolean;
  durationMs: number | null;
  loudnessDb?: number | null;
  resolvedQuality?: string | null;
}

export interface LyricLine {
  timeMs: number;
  text: string;
}

export interface LyricsResult {
  trackId: string;
  source: string | null;
  kind: "synced" | "plain" | "instrumental" | "none" | string;
  lines: LyricLine[];
  plain: string | null;
  offsetMs: number;
  fetchedAt: number;
}

export interface LocalFolder {
  path: string;
  addedAt: number;
  trackCount: number;
}

export interface ScanSummary {
  added: number;
  updated: number;
  removed: number;
  total: number;
}

export interface DownloadItem {
  id: string;
  track: Track;
  format: string;
  quality: string;
  state: "downloading" | "converting" | "completed" | "failed" | "cancelled" | string;
  progress: number;
  path: string | null;
  error: string | null;
  createdAt: number;
  updatedAt: number;
}

export interface LoudnessRecord {
  trackId: string;
  lufs: number;
  peak: number;
  measuredMs: number;
}

export interface PresencePayload {
  title: string;
  artist: string;
  album: string | null;
  isPlaying: boolean;
  elapsedSecs: number | null;
  durationSecs: number | null;
}

export interface QueueSnapshot {
  queue: Track[];
  queueIndex: number;
  positionSecs: number;
  shuffle: boolean;
  repeat: "off" | "all" | "one" | string;
}

export interface ToolDiagnostics {
  ytdlpAvailable: boolean;
  ytdlpVersion: string | null;
  ffmpegAvailable: boolean;
  ffmpegVersion: string | null;
}

export interface ToolsUpdateResult {
  ytdlpUpdated: boolean;
  ytdlpVersion: string | null;
  ytdlpMessage: string;
  ffmpegUpdated: boolean;
  ffmpegVersion: string | null;
  ffmpegMessage: string;
}

export type NavRoute =
  | { kind: "home" }
  | { kind: "search"; query?: string }
  | { kind: "library"; tab?: "playlists" | "liked" | "history" | "local" }
  | { kind: "downloads" }
  | { kind: "playlist"; id: string }
  | { kind: "album"; id: string }
  | { kind: "artist"; id: string }
  | { kind: "remotePlaylist"; id: string }
  | { kind: "lyrics" }
  | { kind: "settings"; section?: "appearance" | "audio" | "ytm" | "system" };

export type RightDrawerTab = "queue" | "lyrics" | "fx";
