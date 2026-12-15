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
  speed: number;
  pitch: number;
  spatial8d: number;
  enabled: boolean;
}

export type YtmAudioQuality = "best_premium" | "high" | "normal";
export type PerformanceMode = "low" | "balanced" | "high";

export interface AppSettings {
  volume: number;
  muted: boolean;
  crossfadeMs: number;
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
  globalShortcuts: boolean;
  discordRpc: boolean;
  ytmStreamWithAccount: boolean;
  ytmAudioQuality: YtmAudioQuality;
  ytmSyncLikes: boolean;
  ytmReportPlays: boolean;
  prepareUpcoming: boolean;
  effects: AudioEffects;
  onboarded: boolean;
}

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

export type NavRoute =
  | { kind: "home" }
  | { kind: "search"; query?: string }
  | { kind: "library"; tab?: "playlists" | "liked" | "history" | "local" }
  | { kind: "playlist"; id: string }
  | { kind: "settings"; section?: "appearance" | "audio" | "ytm" | "system" };

export type RightDrawerTab = "queue" | "lyrics" | "fx";
