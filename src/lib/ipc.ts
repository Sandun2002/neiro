import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  DEFAULT_SETTINGS,
  type AlbumDetail,
  type AppInfo,
  type AppSettings,
  type ArtistDetail,
  type AudioCacheStats,
  type DownloadItem,
  type HistoryEntry,
  type HomeFeed,
  type HomeShelf,
  type LibrarySearchResult,
  type LocalFolder,
  type LoudnessRecord,
  type LyricsResult,
  type NetworkStatus,
  type PlaylistDetail,
  type PlaylistPage,
  type PlaylistSummary,
  type PresencePayload,
  type QueueSnapshot,
  type RemotePlaylistDetail,
  type RemotePlaylistSummary,
  type ScanSummary,
  type SearchResults,
  type StreamMeta,
  type ToolDiagnostics,
  type ToolsUpdateResult,
  type Track,
  type WindowRuntimeState,
  type YtmAccountStatus,
} from "$lib/types";

declare const __APP_VERSION__: string | undefined;

declare global {
  interface Window {
    __TAURI_INTERNALS__?: unknown;
  }
}

export function isTauri(): boolean {
  return typeof window !== "undefined" && Boolean(window.__TAURI_INTERNALS__);
}

let browserPreviewSettings: AppSettings = structuredClone(DEFAULT_SETTINGS);
let browserPreviewPlaylists: PlaylistDetail[] = [];
let browserPreviewLikes: Track[] = [];

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!isTauri()) {
    return browserFallback<T>(cmd, args);
  }
  return invoke<T>(cmd, args);
}

function browserFallback<T>(cmd: string, args: Record<string, unknown> = {}): T {
  switch (cmd) {
    case "app_get_info":
      return {
        name: "Neiro",
        version: typeof __APP_VERSION__ !== "undefined" ? __APP_VERSION__ : "0.1.7",
        platform: "browser-preview",
        micaSupported: false,
        cpuThreads: navigator.hardwareConcurrency || 8,
        suggestedPerformance: "balanced",
        dbPath: "preview://memory",
      } as T;
    case "settings_get":
      return structuredClone(browserPreviewSettings) as T;
    case "settings_update": {
      const patch = (args.patch ?? {}) as Partial<AppSettings>;
      browserPreviewSettings = {
        ...browserPreviewSettings,
        ...patch,
        effects: patch.effects
          ? { ...browserPreviewSettings.effects, ...patch.effects }
          : browserPreviewSettings.effects,
      };
      return structuredClone(browserPreviewSettings) as T;
    }
    case "window_get_state":
      return { focused: true, visible: true, mini: false, maximized: false } as T;
    case "window_set_mini_mode":
      return { focused: true, visible: true, mini: Boolean(args.enable), maximized: false } as T;
    case "playlists_list":
      return browserPreviewPlaylists.map((p) => ({
        id: p.id,
        name: p.name,
        trackCount: p.tracks.length,
        totalDurationMs: p.tracks.reduce((acc, t) => acc + (t.durationMs ?? 0), 0),
        coverUrls: p.tracks.map((t) => t.coverUrl).filter((x): x is string => Boolean(x)).slice(0, 4),
        createdAt: p.createdAt,
        updatedAt: p.updatedAt,
      })) as T;
    case "playlist_create": {
      const now = Date.now();
      const created: PlaylistDetail = {
        id: crypto.randomUUID(),
        name: String(args.name ?? "Untitled"),
        tracks: [],
        createdAt: now,
        updatedAt: now,
      };
      browserPreviewPlaylists = [created, ...browserPreviewPlaylists];
      return {
        id: created.id,
        name: created.name,
        trackCount: 0,
        totalDurationMs: 0,
        coverUrls: [],
        createdAt: now,
        updatedAt: now,
      } as T;
    }
    case "playlist_get": {
      const found = browserPreviewPlaylists.find((p) => p.id === args.id);
      if (!found) {
        throw new Error(`Playlist not found: ${String(args.id ?? "")}`);
      }
      return found as T;
    }
    case "playlist_rename": {
      const target = browserPreviewPlaylists.find((p) => p.id === args.id);
      if (!target) {
        throw new Error(`Playlist not found: ${String(args.id ?? "")}`);
      }
      target.name = String(args.name ?? target.name);
      target.updatedAt = Date.now();
      return {
        id: target.id,
        name: target.name,
        trackCount: target.tracks.length,
        totalDurationMs: target.tracks.reduce((sum, t) => sum + (t.durationMs ?? 0), 0),
        coverUrls: target.tracks
          .map((t) => t.coverUrl)
          .filter((u): u is string => Boolean(u))
          .slice(0, 4),
        createdAt: target.createdAt,
        updatedAt: target.updatedAt,
      } as T;
    }
    case "playlist_add_track": {
      const target = browserPreviewPlaylists.find((p) => p.id === args.playlistId);
      if (!target) {
        throw new Error(`Playlist not found: ${String(args.playlistId ?? "")}`);
      }
      target.tracks = [...target.tracks, args.track as Track];
      target.updatedAt = Date.now();
      return target as T;
    }
    case "playlist_remove_track": {
      const target = browserPreviewPlaylists.find((p) => p.id === args.playlistId);
      if (!target) {
        throw new Error(`Playlist not found: ${String(args.playlistId ?? "")}`);
      }
      const pos = Number(args.position ?? -1);
      if (pos >= 0 && pos < target.tracks.length) {
        target.tracks = target.tracks.filter((_, idx) => idx !== pos);
        target.updatedAt = Date.now();
      }
      return target as T;
    }
    case "playlist_delete":
      browserPreviewPlaylists = browserPreviewPlaylists.filter((p) => p.id !== args.id);
      return undefined as T;
    case "library_liked_ids":
      return browserPreviewLikes.map((t) => t.id) as T;
    case "library_liked":
      return browserPreviewLikes as T;
    case "library_toggle_like": {
      const track = args.track as Track;
      const exists = browserPreviewLikes.some((t) => t.id === track.id);
      browserPreviewLikes = exists
        ? browserPreviewLikes.filter((t) => t.id !== track.id)
        : [track, ...browserPreviewLikes];
      return !exists as T;
    }
    case "library_set_like": {
      const track = args.track as Track;
      const liked = Boolean(args.liked);
      const exists = browserPreviewLikes.some((t) => t.id === track.id);
      if (liked && !exists) {
        browserPreviewLikes = [track, ...browserPreviewLikes];
      } else if (!liked && exists) {
        browserPreviewLikes = browserPreviewLikes.filter((t) => t.id !== track.id);
      }
      return liked as T;
    }
    case "library_history":
      return [] as T;
    case "library_search":
      return { tracks: [], playlists: [] } as T;
    case "provider_home":
      return [] as T;
    case "ytm_get_home_feed":
    case "ytm_get_home_continuation":
      return { chips: [], shelves: [], continuation: null } as T;
    case "provider_search":
      return { tracks: [], albums: [], artists: [], playlists: [] } as T;
    case "provider_suggest":
    case "provider_radio":
    case "local_folders":
    case "local_tracks":
    case "downloads_list":
      return [] as T;
    case "loudness_get":
      return null as T;
    case "lyrics_get":
      return {
        trackId: "",
        source: null,
        kind: "none",
        lines: [],
        plain: null,
        offsetMs: 0,
        fetchedAt: Date.now(),
      } as T;
    case "local_rescan":
      return { added: 0, updated: 0, removed: 0, total: 0 } as T;
    case "ytm_account_status":
    case "ytm_account_disconnect":
      return {
        signedIn: false,
        displayName: null,
        handle: null,
        email: null,
        avatarUrl: null,
        isPremium: false,
        channelId: null,
        dataSyncId: null,
      } as T;
    case "provider_playlist_continuation":
      return { tracks: [], continuation: null } as T;
    case "provider_library_playlists":
      return [] as T;
    case "cache_get_stats":
    case "cache_clear":
      return { totalBytes: 0, trackCount: 0 } as T;
    case "cache_check_available":
      return [] as T;
    case "player_get_network_status":
      return {
        bytesPerSec: 0,
        recommendedQuality: "high",
        sampleCount: 0,
      } as T;
    case "queue_get":
      return null as T;
    case "queue_save":
      return undefined as T;
    case "app_check_tools":
      return {
        ytdlpAvailable: false,
        ytdlpVersion: null,
        ffmpegAvailable: false,
        ffmpegVersion: null,
      } as T;
    case "app_update_tools":
      return {
        ytdlpUpdated: false,
        ytdlpVersion: null,
        ytdlpMessage: "Desktop runtime required",
        ffmpegUpdated: false,
        ffmpegVersion: null,
        ffmpegMessage: "Desktop runtime required",
      } as T;
    default:
      return undefined as T;
  }
}

export const api = {
  getAppInfo: () => call<AppInfo>("app_get_info"),
  checkTools: () => call<ToolDiagnostics>("app_check_tools"),
  updateTools: (force = true) => call<ToolsUpdateResult>("app_update_tools", { force }),
  getSettings: () => call<AppSettings>("settings_get"),
  updateSettings: (patch: Partial<AppSettings> | Record<string, unknown>) =>
    call<AppSettings>("settings_update", { patch }),
  getWindowState: () => call<WindowRuntimeState>("window_get_state"),
  setMiniMode: (enable: boolean) => call<WindowRuntimeState>("window_set_mini_mode", { enable }),

  listPlaylists: () => call<PlaylistSummary[]>("playlists_list"),
  getPlaylist: (id: string) => call<PlaylistDetail>("playlist_get", { id }),
  createPlaylist: (name: string) => call<PlaylistSummary>("playlist_create", { name }),
  renamePlaylist: (id: string, name: string) =>
    call<PlaylistSummary>("playlist_rename", { id, name }),
  deletePlaylist: (id: string) => call<void>("playlist_delete", { id }),
  addTrackToPlaylist: (playlistId: string, track: Track) =>
    call<PlaylistDetail>("playlist_add_track", { playlistId, track }),
  removeTrackFromPlaylist: (playlistId: string, position: number) =>
    call<PlaylistDetail>("playlist_remove_track", { playlistId, position }),

  getLikedIds: () => call<string[]>("library_liked_ids"),
  getLikedTracks: () => call<Track[]>("library_liked"),
  toggleLike: (track: Track) => call<boolean>("library_toggle_like", { track }),
  setLike: (track: Track, liked: boolean) => call<boolean>("library_set_like", { track, liked }),
  getHistory: (limit = 50) => call<HistoryEntry[]>("library_history", { limit }),
  recordPlay: (track: Track, msPlayed: number, skipped: boolean) =>
    call<void>("library_record_play", { track, msPlayed, skipped }),
  clearHistory: () => call<void>("library_clear_history"),
  searchLibrary: (query: string) => call<LibrarySearchResult>("library_search", { query }),

  getHome: () => call<HomeShelf[]>("provider_home"),
  getHomeFeed: (params?: string | null) =>
    call<HomeFeed>("ytm_get_home_feed", { params: params ?? null }),
  getHomeContinuation: (continuation: string) =>
    call<HomeFeed>("ytm_get_home_continuation", { continuation }),
  search: (query: string, filter?: string) =>
    call<SearchResults>("provider_search", { query, filter }),
  suggest: (query: string) => call<string[]>("provider_suggest", { query }),
  getAlbum: (browseId: string) => call<AlbumDetail>("provider_album", { browseId }),
  getArtist: (browseId: string) => call<ArtistDetail>("provider_artist", { browseId }),
  getRemotePlaylist: (browseId: string) =>
    call<RemotePlaylistDetail>("provider_playlist", { browseId }),
  getRemotePlaylistPage: (continuation: string, fallbackCover?: string | null) =>
    call<PlaylistPage>("provider_playlist_continuation", {
      continuation,
      fallbackCover: fallbackCover ?? null,
    }),
  getLibraryPlaylists: () => call<RemotePlaylistSummary[]>("provider_library_playlists"),
  getRadio: (videoId: string) => call<Track[]>("provider_radio", { videoId }),

  resolveStream: (videoId: string, qualityOverride?: string | null) =>
    call<StreamMeta>("player_resolve_stream", {
      videoId,
      qualityOverride: qualityOverride ?? null,
    }),
  getNetworkStatus: () => call<NetworkStatus>("player_get_network_status"),
  warmStream: (videoId: string) => call<void>("player_warm_stream", { videoId }),
  getCacheStats: () => call<AudioCacheStats>("cache_get_stats"),
  clearAudioCache: () => call<AudioCacheStats>("cache_clear"),
  checkCachedTracks: (videoIds: string[]) =>
    call<string[]>("cache_check_available", { videoIds }),
  reportYtmPlayback: (
    videoId: string,
    event: "start" | "watchtime",
    elapsedSecs: number,
    cpn: string
  ) => call<void>("ytm_report_playback", { videoId, event, elapsedSecs, cpn }),

  getYtmAccountStatus: () => call<YtmAccountStatus>("ytm_account_status"),
  openYtmSignin: () => call<void>("ytm_open_signin"),
  finishYtmSignin: () => call<YtmAccountStatus>("ytm_finish_signin"),
  importYtmCookies: (rawText: string) => call<YtmAccountStatus>("ytm_import_cookies", { rawText }),
  refreshYtmAccount: () => call<YtmAccountStatus>("ytm_refresh_account"),
  disconnectYtmAccount: () => call<YtmAccountStatus>("ytm_account_disconnect"),

  getLyrics: (track: Track, forceRefresh = false) =>
    call<LyricsResult>("lyrics_get", { track, forceRefresh }),
  setLyricsOffset: (trackId: string, offsetMs: number) =>
    call<number>("lyrics_set_offset", { trackId, offsetMs }),

  getLocalFolders: () => call<LocalFolder[]>("local_folders"),
  pickLocalFolder: () => call<string | null>("local_pick_folder"),
  addLocalFolder: (path: string) => call<ScanSummary>("local_add_folder", { path }),
  removeLocalFolder: (path: string) => call<number>("local_remove_folder", { path }),
  rescanLocal: () => call<ScanSummary>("local_rescan"),
  getLocalTracks: () => call<Track[]>("local_tracks"),

  listDownloads: () => call<DownloadItem[]>("downloads_list"),
  startDownload: (track: Track, format?: string) =>
    call<DownloadItem>("downloads_start", { track, format }),
  cancelDownload: (id: string) => call<void>("downloads_cancel", { id }),
  removeDownload: (id: string, deleteFile = false) =>
    call<void>("downloads_remove", { id, deleteFile }),
  chooseDownloadFolder: () => call<string | null>("downloads_choose_folder"),

  getLoudness: (trackId: string) => call<LoudnessRecord | null>("loudness_get", { trackId }),
  saveLoudness: (rec: LoudnessRecord) => call<void>("loudness_save", { rec }),

  updatePresence: (payload: PresencePayload | null) =>
    call<void>("presence_update", { payload }),

  getQueueState: () => call<QueueSnapshot | null>("queue_get"),
  saveQueueState: (snapshot: QueueSnapshot) => call<void>("queue_save", { snapshot }),
  setTaskbarPlaybackState: (isPlaying: boolean, hasTrack: boolean) =>
    call<void>("set_taskbar_playback_state", { isPlaying, hasTrack }),
};

export async function listenLocalLibrary(
  handler: (summary: ScanSummary) => void
): Promise<UnlistenFn> {
  if (!isTauri()) return () => {};
  return listen<ScanSummary>("neiro:local-library", (event) => {
    handler(event.payload);
  });
}

export async function listenDownloadUpdate(
  handler: (item: DownloadItem) => void
): Promise<UnlistenFn> {
  if (!isTauri()) return () => {};
  return listen<DownloadItem>("neiro:download-update", (event) => {
    handler(event.payload);
  });
}

export async function listenPlayerCommand(
  handler: (cmd: "toggle" | "next" | "prev") => void
): Promise<UnlistenFn> {
  if (!isTauri()) return () => {};
  return listen<"toggle" | "next" | "prev">("neiro:player-command", (event) => {
    handler(event.payload);
  });
}

export async function listenWindowState(
  handler: (state: WindowRuntimeState) => void
): Promise<UnlistenFn> {
  if (!isTauri()) return () => {};
  return listen<WindowRuntimeState>("neiro:window-state", (event) => {
    handler(event.payload);
  });
}

export async function listenYtmAccount(
  handler: (account: YtmAccountStatus) => void
): Promise<UnlistenFn> {
  if (!isTauri()) return () => {};
  return listen<YtmAccountStatus>("neiro:ytm-account", (event) => {
    handler(event.payload);
  });
}

export async function listenToolsUpdated(
  handler: (result: ToolsUpdateResult) => void
): Promise<UnlistenFn> {
  if (!isTauri()) return () => {};
  return listen<ToolsUpdateResult>("neiro:tools-updated", (event) => {
    handler(event.payload);
  });
}

export const windowControls = {
  minimize: async () => {
    if (isTauri()) await getCurrentWindow().minimize();
  },
  toggleMaximize: async () => {
    if (isTauri()) await getCurrentWindow().toggleMaximize();
  },
  close: async () => {
    if (isTauri()) await getCurrentWindow().close();
  },
};
