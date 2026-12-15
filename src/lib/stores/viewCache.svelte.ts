import { api } from "$lib/ipc";
import { playerStore } from "./player.svelte";
import type {
  AlbumDetail,
  ArtistDetail,
  HomeShelf,
  LibrarySearchResult,
  NavRoute,
  RemotePlaylistDetail,
  RemotePlaylistSummary,
  SearchResults,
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
  homeShelves = $state<HomeShelf[] | null>(null);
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

  private scrollPositions = new Map<string, number>();

  getScroll(route: NavRoute): number {
    return this.scrollPositions.get(routeKey(route)) ?? 0;
  }

  saveScroll(route: NavRoute, top: number): void {
    this.scrollPositions.set(routeKey(route), top);
  }

  setHome(authKey: string, shelves: HomeShelf[]): void {
    this.homeAuthKey = authKey;
    this.homeShelves = shelves;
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
        if (page.tracks.length === 0 && !page.continuation) {
          this.setPlaylist(id, { ...current, continuation: null });
          break;
        }

        const updated: RemotePlaylistDetail = {
          ...current,
          tracks: [...current.tracks, ...page.tracks],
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

  async loadYtmPlaylists(authKey: string, force = false): Promise<void> {
    if (!authKey.startsWith("true:")) {
      this.ytmPlaylists = [];
      this.ytmPlaylistsAuthKey = authKey;
      return;
    }
    if (!force && this.ytmPlaylistsAuthKey === authKey && this.ytmPlaylists.length > 0) {
      return;
    }
    if (this.ytmPlaylistsLoading) return;
    this.ytmPlaylistsLoading = true;
    try {
      const list = await api.getLibraryPlaylists();
      this.ytmPlaylists = list;
      this.ytmPlaylistsAuthKey = authKey;
    } catch {
      // Keep any previously loaded playlists on transient error
    } finally {
      this.ytmPlaylistsLoading = false;
    }
  }

  async loadYtmLiked(authKey: string, force = false): Promise<void> {
    if (!authKey.startsWith("true:")) {
      this.ytmLiked = null;
      this.ytmLikedAuthKey = authKey;
      return;
    }
    if (!force && this.ytmLikedAuthKey === authKey && this.ytmLiked !== null) {
      return;
    }
    if (this.ytmLikedLoading) return;
    this.ytmLikedLoading = true;
    try {
      const first = await api.getRemotePlaylist("LM");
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
        if (this.ytmLikedAuthKey !== authKey || !this.ytmLiked) break;
        const page = await api.getRemotePlaylistPage(token, this.ytmLiked.coverUrl);
        if (page.tracks.length === 0 && !page.continuation) break;
        this.ytmLiked = {
          ...this.ytmLiked,
          tracks: [...this.ytmLiked.tracks, ...page.tracks],
          continuation: page.continuation,
        };
        token = page.continuation;
      }
    } catch {
      // Keep already-fetched liked tracks
    } finally {
      this.ytmLikedLoading = false;
    }
  }
}

export const viewCache = new ViewCacheStore();
