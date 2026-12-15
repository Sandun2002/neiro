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

function createRoomImpulse(ctx: AudioContext, durationSecs = 1.8, decay = 2.6): AudioBuffer {
  const rate = ctx.sampleRate;
  const length = Math.floor(rate * durationSecs);
  const impulse = ctx.createBuffer(2, length, rate);
  for (let ch = 0; ch < 2; ch++) {
    const data = impulse.getChannelData(ch);
    for (let i = 0; i < length; i++) {
      const env = Math.pow(1 - i / length, decay);
      data[i] = (Math.random() * 2 - 1) * env;
    }
  }
  return impulse;
}

/**
 * Web Audio DSP playback engine:
 * source -> bass shelf -> 10-band EQ -> dry/wet Reverb -> 8D Spatial Orbit Panner -> Loudness Normalization -> Gain -> Analyser -> destination.
 */
export class AudioEngine {
  private audio: HTMLAudioElement;
  private ctx: AudioContext | null = null;
  private source: MediaElementAudioSourceNode | null = null;
  private eqFilters: BiquadFilterNode[] = [];
  private bassFilter: BiquadFilterNode | null = null;
  private dryGain: GainNode | null = null;
  private wetGain: GainNode | null = null;
  private convolver: ConvolverNode | null = null;
  private panner: StereoPannerNode | null = null;
  private orbitOsc: OscillatorNode | null = null;
  private orbitDepth: GainNode | null = null;
  private normGain: GainNode | null = null;
  private gainNode: GainNode | null = null;
  private analyser: AnalyserNode | null = null;
  private timeDomainBuf: Float32Array<ArrayBuffer> | null = null;
  private lastEffects: AudioEffects | null = null;
  private normDb = 0;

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
      const err = this.audio.error;
      const msg = err?.message
        ? err.message
        : err
          ? `Unable to decode audio source (code ${err.code})`
          : "Unable to decode audio source";
      this.onError?.(msg);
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

    const dryGain = ctx.createGain();
    dryGain.gain.value = 1;
    const wetGain = ctx.createGain();
    wetGain.gain.value = 0;
    const convolver = ctx.createConvolver();
    convolver.buffer = createRoomImpulse(ctx);

    const panner = ctx.createStereoPanner();
    panner.pan.value = 0;
    const orbitOsc = ctx.createOscillator();
    orbitOsc.type = "sine";
    orbitOsc.frequency.value = 0.12;
    const orbitDepth = ctx.createGain();
    orbitDepth.gain.value = 0;
    orbitOsc.connect(orbitDepth);
    orbitDepth.connect(panner.pan);
    orbitOsc.start();

    const normGain = ctx.createGain();
    normGain.gain.value = Math.pow(10, this.normDb / 20);

    const gain = ctx.createGain();
    const analyser = ctx.createAnalyser();
    analyser.fftSize = 1024;
    this.timeDomainBuf = new Float32Array(new ArrayBuffer(analyser.fftSize * 4));

    let node: AudioNode = source;
    node.connect(bass);
    node = bass;
    for (const f of filters) {
      node.connect(f);
      node = f;
    }

    // Dry + Reverb parallel mix into 8D panner -> loudness norm -> master -> analyser
    node.connect(dryGain);
    node.connect(convolver);
    convolver.connect(wetGain);
    dryGain.connect(panner);
    wetGain.connect(panner);

    panner.connect(normGain);
    normGain.connect(gain);
    gain.connect(analyser);
    analyser.connect(ctx.destination);

    this.ctx = ctx;
    this.source = source;
    this.bassFilter = bass;
    this.eqFilters = filters;
    this.dryGain = dryGain;
    this.wetGain = wetGain;
    this.convolver = convolver;
    this.panner = panner;
    this.orbitOsc = orbitOsc;
    this.orbitDepth = orbitDepth;
    this.normGain = normGain;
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
    this.audio.pause();
    this.audio.src = url;
    this.audio.load();
    if (this.gainNode && this.ctx) {
      const now = this.ctx.currentTime;
      this.gainNode.gain.setValueAtTime(0.01, now);
      this.gainNode.gain.linearRampToValueAtTime(1, now + 0.025);
    }
    await this.audio.play();
  }

  async play(): Promise<void> {
    this.ensureGraph();
    if (this.ctx?.state === "suspended") {
      await this.ctx.resume();
    }
    if (this.gainNode && this.ctx) {
      const now = this.ctx.currentTime;
      this.gainNode.gain.setValueAtTime(0.01, now);
      this.gainNode.gain.linearRampToValueAtTime(1, now + 0.02);
    }
    if (this.audio.src) {
      await this.audio.play();
    }
  }

  pause(): void {
    if (this.gainNode && this.ctx) {
      const now = this.ctx.currentTime;
      this.gainNode.gain.setTargetAtTime(0.001, now, 0.008);
      setTimeout(() => {
        this.audio.pause();
        if (this.gainNode && this.ctx) {
          this.gainNode.gain.setValueAtTime(1, this.ctx.currentTime);
        }
      }, 22);
    } else {
      this.audio.pause();
    }
  }

  seek(seconds: number): void {
    if (!Number.isFinite(seconds)) return;
    this.audio.currentTime = Math.max(0, seconds);
  }

  setVolume(volume: number, muted: boolean): void {
    const clamped = Math.min(1, Math.max(0, volume));
    this.audio.volume = muted ? 0 : clamped;
    this.audio.muted = muted;
  }

  setNormalizationGainDb(db: number): void {
    const clamped = Math.min(6, Math.max(-10, db));
    this.normDb = clamped;
    if (this.normGain && this.ctx) {
      this.normGain.gain.setTargetAtTime(Math.pow(10, clamped / 20), this.ctx.currentTime, 0.08);
    }
  }

  sampleLoudnessDbfs(): number | null {
    if (!this.analyser || !this.timeDomainBuf || this.audio.paused) return null;
    this.analyser.getFloatTimeDomainData(this.timeDomainBuf);
    let sumSq = 0;
    for (let i = 0; i < this.timeDomainBuf.length; i++) {
      const s = this.timeDomainBuf[i];
      sumSq += s * s;
    }
    const rms = Math.sqrt(sumSq / this.timeDomainBuf.length);
    if (rms < 1e-6) return null;
    const dbfs = 20 * Math.log10(rms);
    return dbfs > -55 ? dbfs : null;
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

    if (this.wetGain && this.dryGain) {
      const reverb = active ? Math.min(1, Math.max(0, effects.reverb)) : 0;
      this.wetGain.gain.setTargetAtTime(reverb * 0.65, now, 0.03);
      this.dryGain.gain.setTargetAtTime(1 - reverb * 0.25, now, 0.03);
    }

    if (this.orbitDepth) {
      const spatial = active ? Math.min(1, Math.max(0, effects.spatial8d)) : 0;
      this.orbitDepth.gain.setTargetAtTime(spatial * 0.85, now, 0.04);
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
    try {
      this.orbitOsc?.stop();
    } catch {
      // ignore if already stopped
    }
    this.convolver?.disconnect();
    this.panner?.disconnect();
    if (this.ctx) {
      void this.ctx.close();
      this.ctx = null;
    }
  }
}
