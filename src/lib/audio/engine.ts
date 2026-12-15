import type { AudioEffects } from "$lib/types";

export const EQ_FREQUENCIES = [32, 64, 125, 250, 500, 1000, 2000, 4000, 8000, 16000] as const;

export const EQ_PRESETS: Record<string, { label: string; eq: number[]; bass?: number }> = {
  flat: { label: "Flat", eq: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0], bass: 0 },
  bass_boost: { label: "Bass Boost", eq: [6, 5, 4, 2, 0, 0, 0, 1, 2, 2], bass: 4 },
  vocal: { label: "Vocal", eq: [-2, -1, 0, 2, 4, 4, 3, 2, 1, 0], bass: 0 },
  acoustic: { label: "Acoustic", eq: [2, 2, 1, 0, 1, 2, 2, 3, 2, 1], bass: 1 },
  electronic: { label: "Electronic", eq: [4, 4, 2, 0, -1, 1, 2, 4, 4, 3], bass: 3 },
  late_night: { label: "Late Night", eq: [-3, -1, 1, 2, 2, 1, 1, 0, -1, -2], bass: 0 },
};

export interface AudioTimeUpdate {
  currentTime: number;
  duration: number;
}

/**
 * Web Audio / AudioWorklet-ready playback & DSP engine.
 * Routes an HTML5 <audio> element through a 10-band BiquadFilter EQ chain,
 * Bass shelf, GainNode, and AnalyserNode so streams & local files share identical DSP.
 */
export class AudioEngine {
  private audio: HTMLAudioElement;
  private ctx: AudioContext | null = null;
  private source: MediaElementAudioSourceNode | null = null;
  private eqFilters: BiquadFilterNode[] = [];
  private bassFilter: BiquadFilterNode | null = null;
  private gainNode: GainNode | null = null;
  private analyser: AnalyserNode | null = null;
  private lastEffects: AudioEffects | null = null;

  onTimeUpdate?: (info: AudioTimeUpdate) => void;
  onEnded?: () => void;
  onStateChange?: (playing: boolean) => void;
  onError?: (message: string) => void;

  constructor() {
    this.audio = new Audio();
    this.audio.crossOrigin = "anonymous";
    this.audio.preload = "auto";

    this.audio.addEventListener("timeupdate", () => {
      this.onTimeUpdate?.({
        currentTime: this.audio.currentTime || 0,
        duration: Number.isFinite(this.audio.duration) ? this.audio.duration : 0,
      });
    });
    this.audio.addEventListener("durationchange", () => {
      this.onTimeUpdate?.({
        currentTime: this.audio.currentTime || 0,
        duration: Number.isFinite(this.audio.duration) ? this.audio.duration : 0,
      });
    });
    this.audio.addEventListener("ended", () => {
      this.onStateChange?.(false);
      this.onEnded?.();
    });
    this.audio.addEventListener("play", () => this.onStateChange?.(true));
    this.audio.addEventListener("pause", () => this.onStateChange?.(false));
    this.audio.addEventListener("error", () => {
      this.onStateChange?.(false);
      this.onError?.(this.audio.error?.message || "Unable to decode audio source");
    });
  }

  private ensureGraph(): void {
    if (this.ctx) return;
    const AudioCtx = window.AudioContext;
    if (!AudioCtx) return;

    const ctx = new AudioCtx({ latencyHint: "playback" });
    const source = ctx.createMediaElementSource(this.audio);

    const bass = ctx.createBiquadFilter();
    bass.type = "lowshelf";
    bass.frequency.value = 85;
    bass.gain.value = 0;

    const filters = EQ_FREQUENCIES.map((freq, idx) => {
      const f = ctx.createBiquadFilter();
      f.type = idx === 0 ? "lowshelf" : idx === EQ_FREQUENCIES.length - 1 ? "highshelf" : "peaking";
      f.frequency.value = freq;
      f.Q.value = 1.4;
      f.gain.value = 0;
      return f;
    });

    const gain = ctx.createGain();
    const analyser = ctx.createAnalyser();
    analyser.fftSize = 256;

    let node: AudioNode = source;
    node.connect(bass);
    node = bass;
    for (const f of filters) {
      node.connect(f);
      node = f;
    }
    node.connect(gain);
    gain.connect(analyser);
    analyser.connect(ctx.destination);

    this.ctx = ctx;
    this.source = source;
    this.bassFilter = bass;
    this.eqFilters = filters;
    this.gainNode = gain;
    this.analyser = analyser;

    if (this.lastEffects) {
      this.applyEffects(this.lastEffects);
    }
  }

  get contextInitialized(): boolean {
    return this.ctx !== null && this.source !== null;
  }

  async loadAndPlay(url: string): Promise<void> {
    this.ensureGraph();
    if (this.ctx?.state === "suspended") {
      await this.ctx.resume();
    }
    this.audio.src = url;
    await this.audio.play();
  }

  async play(): Promise<void> {
    this.ensureGraph();
    if (this.ctx?.state === "suspended") {
      await this.ctx.resume();
    }
    if (this.audio.src) {
      await this.audio.play();
    }
  }

  pause(): void {
    this.audio.pause();
  }

  seek(seconds: number): void {
    if (!Number.isFinite(seconds)) return;
    this.audio.currentTime = Math.max(0, seconds);
  }

  setVolume(volume: number, muted: boolean): void {
    const clamped = Math.min(1, Math.max(0, volume));
    this.audio.volume = muted ? 0 : clamped;
    this.audio.muted = muted;
    if (this.gainNode && this.ctx) {
      this.gainNode.gain.setTargetAtTime(1, this.ctx.currentTime, 0.015);
    }
  }

  applyEffects(effects: AudioEffects): void {
    this.lastEffects = effects;
    const speed = effects.enabled ? Math.min(2, Math.max(0.5, effects.speed)) : 1;
    this.audio.playbackRate = speed;

    if (!this.ctx) return;
    const now = this.ctx.currentTime;
    const active = effects.enabled;

    this.eqFilters.forEach((filter, i) => {
      const targetGain = active ? Math.min(12, Math.max(-12, effects.eq[i] ?? 0)) : 0;
      filter.gain.setTargetAtTime(targetGain, now, 0.02);
    });

    if (this.bassFilter) {
      const targetBass = active ? Math.min(12, Math.max(0, effects.bass)) : 0;
      this.bassFilter.gain.setTargetAtTime(targetBass, now, 0.02);
    }
  }

  getFrequencyData(target: Uint8Array<ArrayBuffer>): boolean {
    if (!this.analyser) return false;
    this.analyser.getByteFrequencyData(target);
    return true;
  }

  dispose(): void {
    this.audio.pause();
    this.audio.src = "";
    if (this.ctx) {
      void this.ctx.close();
      this.ctx = null;
    }
  }
}
