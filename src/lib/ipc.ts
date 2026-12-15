import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type {
  AppInfo,
  AppSettings,
  HistoryEntry,
  LibrarySearchResult,
  PlaylistDetail,
  PlaylistSummary,
  Track,
  WindowRuntimeState,
  YtmAccountStatus,
} from "$lib/types";

declare global {
  interface Window {
    __TAURI_INTERNALS__?: unknown;
  }
}

export function isTauri(): boolean {
  return typeof window !== "undefined" && Boolean(window.__TAURI_INTERNALS__);
}

const DEFAULT_SETTINGS: AppSettings = {
  volume: 0.85,
  muted: false,
  crossfadeMs: 0,
  normalizeVolume: true,
  autoplayRadio: true,
  themeArchetype: "nocturne",
  accentHue: null,
  surfaceOpacity: 0.78,
  mica: true,
  reduceMotion: false,
  performance: "balanced",
  uiScale: 1.0,
  closeToTray: false,
  globalShortcuts: true,
  discordRpc: false,
  ytmStreamWithAccount: true,
  ytmAudioQuality: "best_premium",
  ytmSyncLikes: true,
  ytmReportPlays: true,
  prepareUpcoming: true,
  effects: {
    eq: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    preset: "flat",
    bass: 0,
    reverb: 0,
    speed: 1,
    pitch: 0,
    spatial8d: 0,
    enabled: true,
  },
  onboarded: true,
};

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
        version: "0.1.0",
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
    case "playlist_get":
      return (browserPreviewPlaylists.find((p) => p.id === args.id) ?? null) as T;
    case "playlist_rename": {
      const target = browserPreviewPlaylists.find((p) => p.id === args.id);
      if (target) {
        target.name = String(args.name ?? target.name);
        target.updatedAt = Date.now();
      }
      return {
        id: target?.id ?? "",
        name: target?.name ?? "",
        trackCount: target?.tracks.length ?? 0,
        totalDurationMs: 0,
        coverUrls: [],
        createdAt: target?.createdAt ?? Date.now(),
        updatedAt: target?.updatedAt ?? Date.now(),
      } as T;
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
    case "library_history":
      return [] as T;
    case "library_search":
      return { tracks: [], playlists: [] } as T;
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
    default:
      return undefined as T;
  }
}

export const api = {
  getAppInfo: () => call<AppInfo>("app_get_info"),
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
  getHistory: (limit = 50) => call<HistoryEntry[]>("library_history", { limit }),
  clearHistory: () => call<void>("library_clear_history"),
  searchLibrary: (query: string) => call<LibrarySearchResult>("library_search", { query }),

  getYtmAccountStatus: () => call<YtmAccountStatus>("ytm_account_status"),
  disconnectYtmAccount: () => call<YtmAccountStatus>("ytm_account_disconnect"),
};

export async function listenWindowState(
  handler: (state: WindowRuntimeState) => void
): Promise<UnlistenFn> {
  if (!isTauri()) return () => {};
  return listen<WindowRuntimeState>("neiro:window-state", (event) => {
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
