import { api } from "$lib/ipc";
import type { DownloadItem, Track } from "$lib/types";
import { appStore } from "./app.svelte";

class DownloadsStore {
  items = $state<DownloadItem[]>([]);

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
    if (idx >= 0) {
      const copy = [...this.items];
      copy[idx] = item;
      this.items = copy;
    } else {
      this.items = [item, ...this.items];
    }
    if (item.state === "completed") {
      appStore.toast(`Saved "${item.track.title}" for offline listening`, "success");
    } else if (item.state === "failed" && item.error) {
      appStore.toast(`Download failed: ${item.error}`, "warning");
    }
  }

  async start(track: Track, format?: string): Promise<void> {
    if (track.isLocal) {
      appStore.toast("Local tracks are already stored on disk", "info");
      return;
    }
    try {
      const started = await api.startDownload(track, format);
      this.applyUpdate(started);
      appStore.toast(`Downloading "${track.title}"...`, "info");
    } catch (err) {
      appStore.toast(`Could not start download: ${String(err)}`, "warning");
    }
  }

  async cancel(id: string): Promise<void> {
    await api.cancelDownload(id);
  }

  async remove(id: string, deleteFile = false): Promise<void> {
    await api.removeDownload(id, deleteFile);
    this.items = this.items.filter((i) => i.id !== id);
  }
}

export const downloadsStore = new DownloadsStore();
