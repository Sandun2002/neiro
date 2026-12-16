import { api } from "$lib/ipc";
import type { HistoryEntry, LocalFolder, PlaylistDetail, PlaylistSummary, Track } from "$lib/types";
import { appStore } from "./app.svelte";
import { viewCache } from "./viewCache.svelte";

class LibraryStore {
  playlists = $state<PlaylistSummary[]>([]);
  likedIds = $state<Set<string>>(new Set());
  likedTracks = $state<Track[]>([]);
  history = $state<HistoryEntry[]>([]);
  localFolders = $state<LocalFolder[]>([]);
  localTracks = $state<Track[]>([]);
  scanningLocal = $state(false);
  activePlaylist = $state<PlaylistDetail | null>(null);
  loadingPlaylist = $state(false);
  private pendingLikes = new Set<string>();
  private loadPlaylistSeq = 0;

  async refreshOverview(): Promise<void> {
    const [playlists, likedIds, likedTracks, history, localFolders, localTracks] =
      await Promise.all([
        api.listPlaylists(),
        api.getLikedIds(),
        api.getLikedTracks(),
        api.getHistory(50),
        api.getLocalFolders(),
        api.getLocalTracks(),
      ]);
    this.playlists = playlists;
    this.likedIds = new Set(likedIds);
    this.likedTracks = likedTracks;
    this.history = history;
    this.localFolders = localFolders;
    this.localTracks = localTracks;
  }

  async refreshLocal(): Promise<void> {
    const [folders, tracks] = await Promise.all([
      api.getLocalFolders(),
      api.getLocalTracks(),
    ]);
    this.localFolders = folders;
    this.localTracks = tracks;
  }

  async pickAndAddLocalFolder(): Promise<void> {
    try {
      const picked = await api.pickLocalFolder();
      if (!picked) return;
      await this.addLocalFolder(picked);
    } catch (err) {
      appStore.toast(`Could not pick folder: ${String(err)}`, "warning");
    }
  }

  async addLocalFolder(path: string): Promise<boolean> {
    const clean = path.trim();
    if (!clean || this.scanningLocal) return false;
    this.scanningLocal = true;
    try {
      const summary = await api.addLocalFolder(clean);
      await this.refreshLocal();
      appStore.toast(
        `Scanned folder: +${summary.added} added, ${summary.total} total tracks`,
        "success"
      );
      return true;
    } catch (err) {
      appStore.toast(`Could not scan folder: ${String(err)}`, "warning");
      return false;
    } finally {
      this.scanningLocal = false;
    }
  }

  async removeLocalFolder(path: string): Promise<void> {
    try {
      await api.removeLocalFolder(path);
      await this.refreshLocal();
      appStore.toast("Removed local folder", "info");
    } catch (err) {
      appStore.toast(`Remove failed: ${String(err)}`, "warning");
    }
  }

  async rescanLocal(): Promise<void> {
    if (this.scanningLocal) return;
    this.scanningLocal = true;
    try {
      const summary = await api.rescanLocal();
      await this.refreshLocal();
      appStore.toast(
        `Rescan complete (+${summary.added}, ~${summary.updated}, -${summary.removed})`,
        "success"
      );
    } catch (err) {
      appStore.toast(`Rescan failed: ${String(err)}`, "warning");
    } finally {
      this.scanningLocal = false;
    }
  }

  isLiked(trackId: string | null | undefined): boolean {
    if (!trackId) return false;
    return this.likedIds.has(trackId) || viewCache.isYtmLiked(trackId);
  }

  async toggleLike(track: Track): Promise<void> {
    if (this.pendingLikes.has(track.id)) return;
    this.pendingLikes.add(track.id);

    const inLocalLikes = this.likedIds.has(track.id);
    const inYtmLikes = viewCache.isYtmLiked(track.id);
    const wasLiked = inLocalLikes || inYtmLikes;
    const next = new Set(this.likedIds);
    if (wasLiked) {
      next.delete(track.id);
      this.likedTracks = this.likedTracks.filter((t) => t.id !== track.id);
      viewCache.syncYtmLikedTrack(track, false);
    } else {
      next.add(track.id);
      this.likedTracks = [track, ...this.likedTracks];
      viewCache.syncYtmLikedTrack(track, true);
    }
    this.likedIds = next;

    try {
      let saved = await api.toggleLike(track);
      if (wasLiked && !inLocalLikes && saved) {
        // Track was liked on YouTube Music but not in local SQLite yet; toggle once more to unlike both.
        saved = await api.toggleLike(track);
      }
      const reconciled = new Set(this.likedIds);
      if (saved) {
        reconciled.add(track.id);
        if (!this.likedTracks.some((t) => t.id === track.id)) {
          this.likedTracks = [track, ...this.likedTracks];
        }
      } else {
        reconciled.delete(track.id);
        this.likedTracks = this.likedTracks.filter((t) => t.id !== track.id);
      }
      this.likedIds = reconciled;
      viewCache.syncYtmLikedTrack(track, saved);
      appStore.toast(saved ? `Liked "${track.title}"` : `Removed "${track.title}" from likes`, "success");
    } catch (err) {
      await this.refreshOverview();
      if (appStore.ytmAccount.signedIn) {
        const authKey = `${appStore.ytmAccount.signedIn}:${appStore.ytmAccount.channelId ?? ""}`;
        void viewCache.loadYtmLiked(authKey, true);
      }
      appStore.toast(`Failed to update like: ${String(err)}`, "warning");
    } finally {
      this.pendingLikes.delete(track.id);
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
    const seq = ++this.loadPlaylistSeq;
    this.loadingPlaylist = true;
    try {
      const detail = await api.getPlaylist(id);
      if (seq === this.loadPlaylistSeq) {
        this.activePlaylist = detail;
      }
    } catch (err) {
      if (seq === this.loadPlaylistSeq) {
        this.activePlaylist = null;
        appStore.toast(`Playlist not found: ${String(err)}`, "warning");
      }
    } finally {
      if (seq === this.loadPlaylistSeq) {
        this.loadingPlaylist = false;
      }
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
    try {
      await api.clearHistory();
      this.history = [];
      appStore.toast("Listening history cleared", "info");
    } catch (err) {
      appStore.toast(`Could not clear history: ${String(err)}`, "warning");
    }
  }
}

export const libraryStore = new LibraryStore();
