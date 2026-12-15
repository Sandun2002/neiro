import type { AppSettings } from "$lib/types";

export interface ThemeArchetype {
  id: string;
  name: string;
  tagline: string;
  bg0: string;
  bg1: string;
  bg2: string;
  bg3: string;
  fg0: string;
  fg1: string;
  fg2: string;
  accent: string;
  accent2: string;
  onAccent: string;
  glow: string;
}

export const THEME_ARCHETYPES: ThemeArchetype[] = [
  {
    id: "nocturne",
    name: "Nocturne",
    tagline: "Cyan & violet obsidian",
    bg0: "#090b10",
    bg1: "#0f131b",
    bg2: "#161c28",
    bg3: "#222a3a",
    fg0: "#f1f5f9",
    fg1: "#a7b4c8",
    fg2: "#6b788e",
    accent: "#5eead4",
    accent2: "#a78bfa",
    onAccent: "#071013",
    glow: "rgba(94, 234, 212, 0.24)",
  },
  {
    id: "obsidian",
    name: "Obsidian",
    tagline: "Monochrome mastering suite",
    bg0: "#09090b",
    bg1: "#111114",
    bg2: "#19191f",
    bg3: "#272730",
    fg0: "#fafafa",
    fg1: "#a1a1aa",
    fg2: "#71717a",
    accent: "#e4e4e7",
    accent2: "#94a3b8",
    onAccent: "#09090b",
    glow: "rgba(228, 228, 231, 0.16)",
  },
  {
    id: "aurora",
    name: "Aurora",
    tagline: "Emerald & glacial sky",
    bg0: "#070d0e",
    bg1: "#0d1618",
    bg2: "#132024",
    bg3: "#1d2f34",
    fg0: "#ecfdf5",
    fg1: "#9cc3be",
    fg2: "#628783",
    accent: "#34d399",
    accent2: "#38bdf8",
    onAccent: "#04120e",
    glow: "rgba(52, 211, 153, 0.24)",
  },
  {
    id: "ember",
    name: "Ember",
    tagline: "Warm amber & dusk coral",
    bg0: "#100b09",
    bg1: "#19110e",
    bg2: "#241814",
    bg3: "#35231e",
    fg0: "#fff7ed",
    fg1: "#cbb3a4",
    fg2: "#8e7568",
    accent: "#fbbf24",
    accent2: "#fb7185",
    onAccent: "#180f04",
    glow: "rgba(251, 191, 36, 0.22)",
  },
  {
    id: "sakura",
    name: "Sakura",
    tagline: "Velvet rose & plum",
    bg0: "#0f0a12",
    bg1: "#17101c",
    bg2: "#221729",
    bg3: "#32223c",
    fg0: "#fdf2f8",
    fg1: "#c7aec9",
    fg2: "#886f8c",
    accent: "#f472b6",
    accent2: "#c084fc",
    onAccent: "#1a0712",
    glow: "rgba(244, 114, 182, 0.24)",
  },
  {
    id: "cobalt",
    name: "Cobalt",
    tagline: "Electric blue & indigo",
    bg0: "#080c16",
    bg1: "#0e1525",
    bg2: "#151f36",
    bg3: "#202e4e",
    fg0: "#eff6ff",
    fg1: "#a6b7d4",
    fg2: "#6a7c9b",
    accent: "#60a5fa",
    accent2: "#818cf8",
    onAccent: "#061020",
    glow: "rgba(96, 165, 250, 0.25)",
  },
];

export function getArchetype(id: string): ThemeArchetype {
  return THEME_ARCHETYPES.find((t) => t.id === id) ?? THEME_ARCHETYPES[0];
}

export function applyThemeToDocument(
  settings: AppSettings,
  options: { micaSupported: boolean; focused: boolean; visible: boolean }
): void {
  const root = document.documentElement;
  const theme = getArchetype(settings.themeArchetype);

  root.style.setProperty("--bg-0", theme.bg0);
  root.style.setProperty("--bg-1", theme.bg1);
  root.style.setProperty("--bg-2", theme.bg2);
  root.style.setProperty("--bg-3", theme.bg3);
  root.style.setProperty("--fg-0", theme.fg0);
  root.style.setProperty("--fg-1", theme.fg1);
  root.style.setProperty("--fg-2", theme.fg2);

  if (settings.accentHue !== null && Number.isFinite(settings.accentHue)) {
    const hue = ((settings.accentHue % 360) + 360) % 360;
    const hue2 = (hue + 48) % 360;
    root.style.setProperty("--accent", `hsl(${hue} 86% 68%)`);
    root.style.setProperty("--accent-2", `hsl(${hue2} 84% 72%)`);
    root.style.setProperty("--on-accent", "#090b10");
    root.style.setProperty("--glow", `hsla(${hue}, 86%, 64%, 0.24)`);
  } else {
    root.style.setProperty("--accent", theme.accent);
    root.style.setProperty("--accent-2", theme.accent2);
    root.style.setProperty("--on-accent", theme.onAccent);
    root.style.setProperty("--glow", theme.glow);
  }

  root.style.setProperty("--surface-alpha", String(Math.min(0.96, Math.max(0.45, settings.surfaceOpacity))));
  root.style.fontSize = `${Math.round(16 * Math.min(1.25, Math.max(0.85, settings.uiScale)))}px`;

  const micaActive = options.micaSupported && settings.mica;
  root.dataset.mica = micaActive ? "true" : "false";
  root.dataset.reduceMotion = settings.reduceMotion ? "true" : "false";
  root.dataset.performance = settings.performance;
  root.dataset.pausedMotion =
    settings.reduceMotion || settings.performance === "low" || !options.focused || !options.visible
      ? "true"
      : "false";
}
