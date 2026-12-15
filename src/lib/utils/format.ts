import type { ArtistRef } from "$lib/types";

export function formatTime(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds < 0) return "0:00";
  const whole = Math.floor(seconds);
  const mins = Math.floor(whole / 60);
  const secs = whole % 60;
  return `${mins}:${secs.toString().padStart(2, "0")}`;
}

export function formatDurationMs(ms: number | null | undefined): string {
  if (!ms || !Number.isFinite(ms)) return "--:--";
  return formatTime(ms / 1000);
}

export function formatArtists(artists: ArtistRef[]): string {
  if (!artists || artists.length === 0) return "Unknown Artist";
  return artists.map((a) => a.name).join(", ");
}

export function greetingForHour(hour = new Date().getHours()): string {
  if (hour < 5) return "Late night listening";
  if (hour < 12) return "Good morning";
  if (hour < 17) return "Good afternoon";
  if (hour < 22) return "Good evening";
  return "Into the night";
}
