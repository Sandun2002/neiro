import { AudioEngine } from "$lib/audio/engine";
import type { AudioEffects, Track } from "$lib/types";
import { appStore } from "./app.svelte";

export type RepeatMode = "off" | "all" | "one";

class PlayerStore {
  readonly engine = new AudioEngine();

  currentTrack = $state<Track | null>(null);
  queue = $state<Track[]>([]);
  queueIndex = $state(-1);
  isPlaying = $state(false);
  currentTime = $state(0);
  duration = $state(0);
  shuffle = $state(false);
  repeat = $state<RepeatMode>("off");

  constructor() {
    this.engine.onTimeUpdate = ({ currentTime, duration }) => {
      this.currentTime = currentTime;
      if (duration > 0) this.duration = duration;
    };
    this.engine.onStateChange = (playing) => {
      this.isPlaying = playing;
    };
    this.engine.onEnded = () => {
      void this.next(true);
    };
    this.engine.onError = (message) => {
      appStore.toast(`Playback error: ${message}`, "warning");
    };
  }

  get audioQualityLabel(): string {
    const q = appStore.settings.ytmAudioQuality;
    const signedInPremium = appStore.ytmAccount.signedIn && appStore.ytmAccount.isPremium;
    if (this.currentTrack?.isLocal) return "Local Lossless / Source";
    if (q === "best_premium") {
      return signedInPremium ? "256k AAC · YTM Premium" : "Best · Premium Ready";
    }
    if (q === "high") return "160k Opus · High";
    return "128k · Standard";
  }

  syncWithSettings(): void {
    this.engine.setVolume(appStore.settings.volume, appStore.settings.muted);
    this.engine.applyEffects(appStore.settings.effects);
  }

  async playTrack(track: Track, newQueue?: Track[]): Promise<void> {
    if (newQueue) {
      this.queue = newQueue;
      this.queueIndex = newQueue.findIndex((t) => t.id === track.id);
    } else if (this.queueIndex === -1 || this.queue[this.queueIndex]?.id !== track.id) {
      const idx = this.queue.findIndex((t) => t.id === track.id);
      if (idx >= 0) {
        this.queueIndex = idx;
      } else {
        this.queue = [track, ...this.queue];
        this.queueIndex = 0;
      }
    }

    this.currentTrack = track;
    this.currentTime = 0;
    this.duration = (track.durationMs ?? 0) / 1000;
    this.syncWithSettings();

    if (track.isLocal && track.id) {
      await this.engine.loadAndPlay(`neiro-media://local/${encodeURIComponent(track.id)}`);
    } else {
      appStore.toast("YouTube Music streaming activates in Phase 2", "info");
    }
  }

  async togglePlay(): Promise<void> {
    if (!this.currentTrack) return;
    if (this.isPlaying) {
      this.engine.pause();
    } else {
      await this.engine.play().catch(() => {
        this.isPlaying = false;
      });
    }
  }

  async next(fromEnded = false): Promise<void> {
    if (this.queue.length === 0) return;
    if (fromEnded && this.repeat === "one" && this.currentTrack) {
      this.seek(0);
      await this.engine.play().catch(() => {});
      return;
    }

    let nextIdx = this.queueIndex + 1;
    if (this.shuffle && this.queue.length > 1) {
      do {
        nextIdx = Math.floor(Math.random() * this.queue.length);
      } while (nextIdx === this.queueIndex);
    } else if (nextIdx >= this.queue.length) {
      if (this.repeat === "all") {
        nextIdx = 0;
      } else {
        this.isPlaying = false;
        return;
      }
    }

    this.queueIndex = nextIdx;
    await this.playTrack(this.queue[nextIdx]);
  }

  async prev(): Promise<void> {
    if (this.queue.length === 0) return;
    if (this.currentTime > 3) {
      this.seek(0);
      return;
    }
    const prevIdx =
      this.queueIndex > 0
        ? this.queueIndex - 1
        : this.repeat === "all"
          ? this.queue.length - 1
          : 0;
    this.queueIndex = prevIdx;
    await this.playTrack(this.queue[prevIdx]);
  }

  seek(seconds: number): void {
    this.currentTime = seconds;
    this.engine.seek(seconds);
  }

  async setVolume(volume: number): Promise<void> {
    const clamped = Math.min(1, Math.max(0, volume));
    this.engine.setVolume(clamped, false);
    await appStore.updateSettings({ volume: clamped, muted: false });
  }

  async toggleMute(): Promise<void> {
    const muted = !appStore.settings.muted;
    this.engine.setVolume(appStore.settings.volume, muted);
    await appStore.updateSettings({ muted });
  }

  toggleShuffle(): void {
    this.shuffle = !this.shuffle;
  }

  cycleRepeat(): void {
    this.repeat = this.repeat === "off" ? "all" : this.repeat === "all" ? "one" : "off";
  }

  async updateEffects(patch: Partial<AudioEffects>): Promise<void> {
    const merged = { ...appStore.settings.effects, ...patch };
    this.engine.applyEffects(merged);
    await appStore.updateSettings({ effects: merged });
  }
}

export const playerStore = new PlayerStore();
