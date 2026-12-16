import { api } from "$lib/ipc";
import type { DownloadItem, Track } from "$lib/types";
import { appStore } from "./app.svelte";

class DownloadsStore {
  items = $state<DownloadItem[]>([]);
  private startingIds = new Set<string>();

  downloadedIds = $derived(
    new Set(this.items.filter((i) => i.state === "completed").map((i) => i.id))
  );

  activeIds = $derived(
    new Set(
      this.items
        .filter((i) => i.state === "downloading" || i.state === "converting")
        .map((i) => i.id)
    )
  );

  get completedItems(): DownloadItem[] {
    return this.items.filter((i) => i.state === "completed");
  }

  get activeItems(): DownloadItem[] {
    return this.items.filter((i) => i.state === "downloading" || i.state === "converting");
  }

  async refresh(): Promise<void> {
    try {
      this.items = await api.listDownloads();
    } catch {
      // ignore preview fallback
    }
  }

  applyUpdate(item: DownloadItem): void {
    const idx = this.items.findIndex((x) => x.id === item.id);
    const prev = idx >= 0 ? this.items[idx] : undefined;
    if (prev) {
      if (item.updatedAt < prev.updatedAt) return;
      const prevTerminal =
        prev.state === "completed" || prev.state === "failed" || prev.state === "cancelled";
      if (prevTerminal && item.state === "downloading" && item.updatedAt <= prev.updatedAt) {
        return;
      }
    }
    if (idx >= 0) {
      const copy = [...this.items];
      copy[idx] = item;
      this.items = copy;
    } else {
      this.items = [item, ...this.items];
    }
    if (prev?.state !== item.state) {
      if (item.state === "completed") {
        appStore.toast(`Saved "${item.track.title}" for offline listening`, "success");
      } else if (item.state === "failed" && item.error) {
        appStore.toast(`Download failed: ${item.error}`, "warning");
      }
    }
  }

  async start(track: Track, format?: string): Promise<void> {
    if (track.isLocal) {
      appStore.toast("Local tracks are already stored on disk", "info");
      return;
    }
    if (this.activeIds.has(track.id) || this.startingIds.has(track.id)) {
      appStore.toast("Download already in progress", "info");
      return;
    }
    if (this.downloadedIds.has(track.id)) {
      appStore.toast("Already saved for offline listening", "info");
      return;
    }
    this.startingIds.add(track.id);
    try {
      const started = await api.startDownload(track, format);
      const newerExists = this.items.some(
        (x) => x.id === started.id && x.updatedAt > started.updatedAt
      );
      if (!newerExists) {
        this.applyUpdate(started);
      }
      appStore.toast(`Downloading "${track.title}"...`, "info");
    } catch (err) {
      appStore.toast(`Could not start download: ${String(err)}`, "warning");
    } finally {
      this.startingIds.delete(track.id);
    }
  }

  async cancel(id: string): Promise<void> {
    try {
      await api.cancelDownload(id);
    } catch (err) {
      appStore.toast(`Could not cancel download: ${String(err)}`, "warning");
    }
  }

  async remove(id: string, deleteFile = false): Promise<void> {
    try {
      await api.removeDownload(id, deleteFile);
      this.items = this.items.filter((i) => i.id !== id);
    } catch (err) {
      appStore.toast(`Could not remove download: ${String(err)}`, "warning");
    }
  }
}

export const downloadsStore = new DownloadsStore();
