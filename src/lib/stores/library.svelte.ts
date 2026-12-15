import { api } from "$lib/ipc";
import type { HistoryEntry, PlaylistDetail, PlaylistSummary, Track } from "$lib/types";
import { appStore } from "./app.svelte";

class LibraryStore {
  playlists = $state<PlaylistSummary[]>([]);
  likedIds = $state<Set<string>>(new Set());
  likedTracks = $state<Track[]>([]);
  history = $state<HistoryEntry[]>([]);
  activePlaylist = $state<PlaylistDetail | null>(null);
  loadingPlaylist = $state(false);

  async refreshOverview(): Promise<void> {
    const [playlists, likedIds, likedTracks, history] = await Promise.all([
      api.listPlaylists(),
      api.getLikedIds(),
      api.getLikedTracks(),
      api.getHistory(50),
    ]);
    this.playlists = playlists;
    this.likedIds = new Set(likedIds);
    this.likedTracks = likedTracks;
    this.history = history;
  }

  isLiked(trackId: string | null | undefined): boolean {
    if (!trackId) return false;
    return this.likedIds.has(trackId);
  }

  async toggleLike(track: Track): Promise<void> {
    const wasLiked = this.likedIds.has(track.id);
    const next = new Set(this.likedIds);
    if (wasLiked) {
      next.delete(track.id);
      this.likedTracks = this.likedTracks.filter((t) => t.id !== track.id);
    } else {
      next.add(track.id);
      this.likedTracks = [track, ...this.likedTracks];
    }
    this.likedIds = next;

    try {
      const saved = await api.toggleLike(track);
      appStore.toast(saved ? `Liked "${track.title}"` : `Removed "${track.title}" from likes`, "success");
    } catch (err) {
      await this.refreshOverview();
      appStore.toast(`Failed to update like: ${String(err)}`, "warning");
    }
  }

  async createPlaylist(name: string): Promise<PlaylistSummary | null> {
    const clean = name.trim();
    if (!clean) return null;
    try {
      const created = await api.createPlaylist(clean);
      this.playlists = [created, ...this.playlists];
      appStore.toast(`Created playlist "${created.name}"`, "success");
      return created;
    } catch (err) {
      appStore.toast(`Could not create playlist: ${String(err)}`, "warning");
      return null;
    }
  }

  async loadPlaylist(id: string): Promise<void> {
    this.loadingPlaylist = true;
    try {
      this.activePlaylist = await api.getPlaylist(id);
    } catch (err) {
      this.activePlaylist = null;
      appStore.toast(`Playlist not found: ${String(err)}`, "warning");
    } finally {
      this.loadingPlaylist = false;
    }
  }

  async renamePlaylist(id: string, name: string): Promise<void> {
    const clean = name.trim();
    if (!clean) return;
    try {
      const updated = await api.renamePlaylist(id, clean);
      this.playlists = this.playlists.map((p) => (p.id === id ? updated : p));
      if (this.activePlaylist?.id === id) {
        this.activePlaylist = { ...this.activePlaylist, name: updated.name, updatedAt: updated.updatedAt };
      }
      appStore.toast(`Renamed playlist to "${updated.name}"`, "success");
    } catch (err) {
      appStore.toast(`Rename failed: ${String(err)}`, "warning");
    }
  }

  async deletePlaylist(id: string): Promise<void> {
    try {
      await api.deletePlaylist(id);
      this.playlists = this.playlists.filter((p) => p.id !== id);
      if (this.activePlaylist?.id === id) {
        this.activePlaylist = null;
      }
      appStore.toast("Playlist deleted", "info");
      appStore.navigate({ kind: "library", tab: "playlists" });
    } catch (err) {
      appStore.toast(`Delete failed: ${String(err)}`, "warning");
    }
  }

  async removeFromPlaylist(playlistId: string, position: number): Promise<void> {
    try {
      const detail = await api.removeTrackFromPlaylist(playlistId, position);
      this.activePlaylist = detail;
      this.playlists = await api.listPlaylists();
    } catch (err) {
      appStore.toast(`Could not remove track: ${String(err)}`, "warning");
    }
  }

  async clearHistory(): Promise<void> {
    await api.clearHistory();
    this.history = [];
    appStore.toast("Listening history cleared", "info");
  }
}

export const libraryStore = new LibraryStore();
