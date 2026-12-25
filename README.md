# Neiro

Ultra-lightweight modern desktop music player built with **Tauri v2 (Rust)**, **Svelte 5**, **Tailwind CSS v4**, **SQLite WAL**, and **Web Audio DSP**.

## Architecture & Stack

- **Desktop Host**: Tauri v2 (`src-tauri/`) with native Windows 11 Mica backdrop (`window-vibrancy`), frameless custom titlebar, persistent window bounds, `420×120` always-on-top Mini Player, and native system tray (`tray-icon`).
- **Frontend UI**: Svelte 5 (Runes) + Tailwind CSS v4 + TypeScript, compiled with Vite into a tiny local bundle with bundled `@fontsource-variable/figtree`, `space-grotesk`, and `jetbrains-mono` fonts (zero remote script/font fetches).
- **YouTube Music & Premium Engine** (`src-tauri/src/ytmusic/`):
  - Native Rust InnerTube `WEB_REMIX` client (`reqwest` + `rustls-tls`) for Home feeds, Search + suggestions, Albums, Artists, Playlists, Up-Next Radio, and like synchronization.
  - Isolated WebView2 Google sign-in window (`ytm-signin`) plus `cookies.txt` / raw `Cookie` header import for **YouTube Music Premium** (`256kbps AAC / Opus`) and `SAPISIDHASH` authenticated requests.
  - On-demand `yt-dlp` stream resolution (`CREATE_NO_WINDOW`, 0 MB idle RAM) + fast native `ANDROID_VR` path + asynchronous bounded-range `neiro-media://stream/<video_id>` proxy (`2–4 MiB` chunks, 4.5s `403` activation retry).
- **Synced Lyrics & Local Library**:
  - **LRCLIB** synced/plain lyrics + **YouTube Music** (`MPLYt...`) fallback cached in SQLite with persistent per-track timing offsets (`±0.2s` nudge) and click-to-seek (`src-tauri/src/lyrics/`).
  - Native Rust local music indexer (`walkdir` + `lofty`) with incremental `(size, mtime)` scanning, embedded album art extraction served at `neiro-media://cover/<id>`, native Windows folder picker (`tauri-plugin-dialog`), and deferred 4s startup rescan.
- **Audio DSP & OS Integrations**:
  - Web Audio DSP engine (`src/lib/audio/engine.ts`) with a clean-room MIT `AudioWorkletProcessor` (`public/worklets/neiro-dsp.worklet.js`): automatic EQ preamp headroom, sub-bass shelf, 10-band proportional-Q EQ (`32 Hz–16 kHz`) + tuned presets, HF Clarity harmonic exciter (`>2.2 kHz`), band-limited M/S Surround widener (`>150 Hz`; bass stays mono), BS2B-style headphone crossfeed, damped algorithmic plate reverb, attenuation-only L/R balance, 4 ms stereo look-ahead safety limiter (`-0.5 dBFS`), clickless 15 ms wet/dry bypass, logarithmic `-60 dB..0 dB` volume taper, 8D Spatial Orbit, and instant ReplayGain / R128 + K-weighted loudness normalization.
  - Offline downloads manager (`src-tauri/src/downloads/`) with bounded concurrency (`2` simultaneous jobs), live progress, cancellation, optional `ffmpeg` transcoding (`original`, `m4a`, `mp3`), and offline-first playback.
  - Windows SMTC media controls (`navigator.mediaSession`) and optional Discord Rich Presence (`discord-rich-presence`).

## Measured Footprint Benchmarks (Windows 11 x64 — Current App `v0.7.0`, Baseline `v0.1.0` Release)

| Metric | Neiro (`v0.1.0` Release) |
|---|---|
| **NSIS Installer (`Neiro_0.1.0_x64-setup.exe`, LZMA)** | **3.11 MiB** (3,261,257 bytes) |
| **Main Binary (`neiro.exe`, LTO + stripped)** | **8.14 MiB** (8,530,432 bytes) |
| **Frontend JS Bundle (`dist/assets/index-*.js`)** | **237.42 kB** (67.44 kB gzip) |
| **Frontend CSS Bundle (`dist/assets/index-*.css`)** | **53.62 kB** (11.75 kB gzip) |
| **Rust Host Process Idle RAM (`neiro.exe`)** | **6.01 MiB** Private / **33.74 MiB** Working Set *(plus system WebView2 processes)* |

*(Compared against the reference Electron + bundled Python `hidara` v4.10.0 build in this workspace: `170.79 MiB` installer and `235.48 MiB` main executable — Neiro's installer is ~55× smaller.)*

## Development & Build Commands

Run from the `neiro/` directory (on Windows PowerShell, use `pnpm.cmd`):

```powershell
# Install frontend dependencies
pnpm.cmd install

# Run full desktop app in dev mode
pnpm.cmd tauri dev

# Typecheck & Svelte diagnostics
pnpm.cmd check

# Run AudioWorklet DSP unit tests (12 tests at 44.1 kHz & 48 kHz)
pnpm.cmd test:dsp

# Run Rust unit tests (67 tests across DB, YTM auth/InnerTube, media range/cache, LRC, local scanner & ReplayGain/R128, downloads & managed tools)
pnpm.cmd test:rust

# Run Rust clippy lints
cargo clippy --manifest-path src-tauri/Cargo.toml -- -D warnings

# Build production LTO binary & Windows NSIS installer
pnpm.cmd build:installer
```
