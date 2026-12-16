import { api } from "$lib/ipc";
import { playerStore } from "./player.svelte";
import type {
  AlbumDetail,
  ArtistDetail,
  HomeFeed,
  LibrarySearchResult,
  NavRoute,
  RemotePlaylistDetail,
  RemotePlaylistSummary,
  SearchResults,
  Track,
} from "$lib/types";

export type SearchFilterTab = "all" | "songs" | "albums" | "artists" | "playlists" | "local";

export function routeKey(route: NavRoute): string {
  switch (route.kind) {
    case "home":
      return "home";
    case "search":
      return "search";
    case "library":
      return `library:${route.tab ?? "playlists"}`;
    case "downloads":
      return "downloads";
    case "playlist":
      return `playlist:${route.id}`;
    case "album":
      return `album:${route.id}`;
    case "artist":
      return `artist:${route.id}`;
    case "remotePlaylist":
      return `remotePlaylist:${route.id}`;
    case "lyrics":
      return "lyrics";
    case "settings":
      return `settings:${route.section ?? "appearance"}`;
  }
}

function pruneRecord<T>(rec: Record<string, T>, order: string[], limit: number): Record<string, T> {
  if (order.length <= limit) return rec;
  const next = { ...rec };
  while (order.length > limit) {
    const oldest = order.shift();
    if (oldest) delete next[oldest];
  }
  return next;
}

class ViewCacheStore {
  homeFeed = $state<HomeFeed | null>(null);
  homeActiveChip = $state<string | null>(null);
  homeAuthKey = $state<string | null>(null);

  searchQuery = $state("");
  searchTab = $state<SearchFilterTab>("all");
  searchRemoteResults = $state<SearchResults>({
    tracks: [],
    albums: [],
    artists: [],
    playlists: [],
  });
  searchLocalResults = $state<LibrarySearchResult>({ tracks: [], playlists: [] });
  searchLastExecuted = $state<string>("");

  playlists = $state<Record<string, RemotePlaylistDetail>>({});
  playlistLoadingMore = $state<Record<string, boolean>>({});
  private playlistOrder: string[] = [];

  albums = $state<Record<string, AlbumDetail>>({});
  private albumOrder: string[] = [];

  artists = $state<Record<string, ArtistDetail>>({});
  private artistOrder: string[] = [];

  ytmPlaylists = $state<RemotePlaylistSummary[]>([]);
  ytmPlaylistsAuthKey = $state<string | null>(null);
  ytmPlaylistsLoading = $state(false);

  ytmLiked = $state<RemotePlaylistDetail | null>(null);
  ytmLikedAuthKey = $state<string | null>(null);
  ytmLikedLoading = $state(false);
  ytmLikedError = $state<string | null>(null);
  ytmLikedIds = $derived(new Set(this.ytmLiked?.tracks.map((t) => t.id) ?? []));
  private ytmPlaylistsSeq = 0;
  private ytmLikedSeq = 0;
  private ytmPlaylistsInFlightKey: string | null = null;
  private ytmLikedInFlightKey: string | null = null;

  private scrollPositions = new Map<string, number>();

  getScroll(route: NavRoute): number {
    return this.scrollPositions.get(routeKey(route)) ?? 0;
  }

  saveScroll(route: NavRoute, top: number): void {
    this.scrollPositions.set(routeKey(route), top);
  }

  setHomeFeed(authKey: string, activeChip: string | null, feed: HomeFeed): void {
    this.homeAuthKey = authKey;
    this.homeActiveChip = activeChip;
    this.homeFeed = feed;
  }

  getPlaylist(id: string): RemotePlaylistDetail | null {
    return this.playlists[id] ?? null;
  }

  setPlaylist(id: string, detail: RemotePlaylistDetail): void {
    this.playlistOrder = [...this.playlistOrder.filter((k) => k !== id), id];
    this.playlists = pruneRecord({ ...this.playlists, [id]: detail }, this.playlistOrder, 20);
  }

  isPlaylistLoadingMore(id: string): boolean {
    return Boolean(this.playlistLoadingMore[id]);
  }

  async loadRemainingPlaylistPages(id: string): Promise<void> {
    if (this.playlistLoadingMore[id]) return;
    const initial = this.playlists[id];
    if (!initial || !initial.continuation) return;

    this.playlistLoadingMore = { ...this.playlistLoadingMore, [id]: true };
    const seenTokens = new Set<string>();
    let token: string | null = initial.continuation;
    let pageCount = 0;

    try {
      while (token && pageCount < 45) {
        if (seenTokens.has(token)) break;
        seenTokens.add(token);
        pageCount += 1;

        // Gentle pacing keeps UI responsive and avoids hammering YouTube API
        await new Promise((r) => setTimeout(r, 320));
        const current = this.playlists[id];
        if (!current) break;

        const page = await api.getRemotePlaylistPage(token, current.coverUrl);
        const latest = this.playlists[id];
        if (!latest) break;

        if (page.tracks.length === 0 && !page.continuation) {
          this.setPlaylist(id, { ...latest, continuation: null });
          break;
        }

        const updated: RemotePlaylistDetail = {
          ...latest,
          tracks: [...latest.tracks, ...page.tracks],
          continuation: page.continuation,
        };
        this.setPlaylist(id, updated);
        playerStore.appendToActiveSourceQueue(`remotePlaylist:${id}`, page.tracks);
        token = page.continuation;
      }
    } catch {
      // Preserve tracks already loaded if a background continuation fails
    } finally {
      const nextFlags = { ...this.playlistLoadingMore };
      delete nextFlags[id];
      this.playlistLoadingMore = nextFlags;
    }
  }

  getAlbum(id: string): AlbumDetail | null {
    return this.albums[id] ?? null;
  }

  setAlbum(id: string, detail: AlbumDetail): void {
    this.albumOrder = [...this.albumOrder.filter((k) => k !== id), id];
    this.albums = pruneRecord({ ...this.albums, [id]: detail }, this.albumOrder, 30);
  }

  getArtist(id: string): ArtistDetail | null {
    return this.artists[id] ?? null;
  }

  setArtist(id: string, detail: ArtistDetail): void {
    this.artistOrder = [...this.artistOrder.filter((k) => k !== id), id];
    this.artists = pruneRecord({ ...this.artists, [id]: detail }, this.artistOrder, 30);
  }

  isYtmLiked(trackId: string | null | undefined): boolean {
    if (!trackId) return false;
    return this.ytmLikedIds.has(trackId);
  }

  syncYtmLikedTrack(track: Track, liked: boolean): void {
    if (!this.ytmLiked) return;
    if (liked) {
      if (this.ytmLiked.tracks.some((t) => t.id === track.id)) return;
      this.ytmLiked = {
        ...this.ytmLiked,
        tracks: [track, ...this.ytmLiked.tracks],
      };
    } else {
      if (!this.ytmLiked.tracks.some((t) => t.id === track.id)) return;
      this.ytmLiked = {
        ...this.ytmLiked,
        tracks: this.ytmLiked.tracks.filter((t) => t.id !== track.id),
      };
    }
  }

  async loadYtmPlaylists(authKey: string, force = false): Promise<void> {
    if (!authKey.startsWith("true:")) {
      this.ytmPlaylistsSeq += 1;
      this.ytmPlaylists = [];
      this.ytmPlaylistsAuthKey = authKey;
      this.ytmPlaylistsInFlightKey = null;
      this.ytmPlaylistsLoading = false;
      return;
    }
    if (!force && this.ytmPlaylistsAuthKey === authKey && this.ytmPlaylists.length > 0) {
      return;
    }
    if (this.ytmPlaylistsLoading && this.ytmPlaylistsInFlightKey === authKey && !force) return;
    if (this.ytmPlaylistsAuthKey !== authKey) {
      this.ytmPlaylists = [];
      this.ytmPlaylistsAuthKey = null;
    }
    const seq = ++this.ytmPlaylistsSeq;
    this.ytmPlaylistsInFlightKey = authKey;
    this.ytmPlaylistsLoading = true;
    try {
      const list = await api.getLibraryPlaylists();
      if (seq !== this.ytmPlaylistsSeq || this.ytmPlaylistsInFlightKey !== authKey) return;
      this.ytmPlaylists = list;
      this.ytmPlaylistsAuthKey = authKey;
    } catch {
      // Keep any previously loaded playlists on same-account transient error
    } finally {
      if (seq === this.ytmPlaylistsSeq) {
        this.ytmPlaylistsLoading = false;
        this.ytmPlaylistsInFlightKey = null;
      }
    }
  }

  async loadYtmLiked(authKey: string, force = false): Promise<void> {
    if (!authKey.startsWith("true:")) {
      this.ytmLikedSeq += 1;
      this.ytmLiked = null;
      this.ytmLikedAuthKey = authKey;
      this.ytmLikedInFlightKey = null;
      this.ytmLikedLoading = false;
      this.ytmLikedError = null;
      return;
    }
    if (!force && this.ytmLikedAuthKey === authKey && this.ytmLiked !== null) {
      return;
    }
    if (this.ytmLikedLoading && this.ytmLikedInFlightKey === authKey && !force) return;
    if (this.ytmLikedAuthKey !== authKey) {
      this.ytmLiked = null;
      this.ytmLikedAuthKey = null;
    }
    const seq = ++this.ytmLikedSeq;
    this.ytmLikedInFlightKey = authKey;
    this.ytmLikedLoading = true;
    this.ytmLikedError = null;
    try {
      const first = await api.getRemotePlaylist("LM");
      if (seq !== this.ytmLikedSeq || this.ytmLikedInFlightKey !== authKey) return;
      this.ytmLiked = first;
      this.ytmLikedAuthKey = authKey;

      let token = first.continuation;
      const seen = new Set<string>();
      let pageCount = 0;
      while (token && pageCount < 25) {
        if (seen.has(token)) break;
        seen.add(token);
        pageCount += 1;
        await new Promise((r) => setTimeout(r, 320));
        if (seq !== this.ytmLikedSeq || this.ytmLikedInFlightKey !== authKey || !this.ytmLiked) break;
        const page = await api.getRemotePlaylistPage(token, this.ytmLiked.coverUrl);
        if (seq !== this.ytmLikedSeq || this.ytmLikedInFlightKey !== authKey || !this.ytmLiked) break;
        if (page.tracks.length === 0 && !page.continuation) break;
        this.ytmLiked = {
          ...this.ytmLiked,
          tracks: [...this.ytmLiked.tracks, ...page.tracks],
          continuation: page.continuation,
        };
        token = page.continuation;
      }
    } catch (err) {
      if (seq === this.ytmLikedSeq && !this.ytmLiked) {
        this.ytmLikedError = err instanceof Error ? err.message : String(err);
      }
    } finally {
      if (seq === this.ytmLikedSeq) {
        this.ytmLikedLoading = false;
        this.ytmLikedInFlightKey = null;
      }
    }
  }
}

export const viewCache = new ViewCacheStore();
