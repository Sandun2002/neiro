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
  borderSubtle: string;
  borderStrong: string;
}

export const DEFAULT_ARCHETYPE = "studio";

export const THEME_ARCHETYPES: ThemeArchetype[] = [
  {
    id: "studio",
    name: "Studio",
    tagline: "Warm matte charcoal & off-white",
    bg0: "#0b0b0d",
    bg1: "#121215",
    bg2: "#19191d",
    bg3: "#222228",
    fg0: "#f4f4f6",
    fg1: "#b4b4be",
    fg2: "#737380",
    accent: "#f4f4f6",
    accent2: "#a1a1aa",
    onAccent: "#09090b",
    glow: "rgba(255, 255, 255, 0.08)",
    borderSubtle: "rgba(255, 255, 255, 0.06)",
    borderStrong: "rgba(255, 255, 255, 0.13)",
  },
  {
    id: "obsidian",
    name: "Obsidian",
    tagline: "Monochrome mastering suite",
    bg0: "#09090b",
    bg1: "#111114",
    bg2: "#18181d",
    bg3: "#24242c",
    fg0: "#fafafa",
    fg1: "#a1a1aa",
    fg2: "#71717a",
    accent: "#e4e4e7",
    accent2: "#94a3b8",
    onAccent: "#09090b",
    glow: "rgba(228, 228, 231, 0.1)",
    borderSubtle: "rgba(255, 255, 255, 0.06)",
    borderStrong: "rgba(255, 255, 255, 0.12)",
  },
  {
    id: "nocturne",
    name: "Nocturne",
    tagline: "Cool slate & muted teal",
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
    glow: "rgba(94, 234, 212, 0.12)",
    borderSubtle: "rgba(255, 255, 255, 0.06)",
    borderStrong: "rgba(255, 255, 255, 0.13)",
  },
  {
    id: "aurora",
    name: "Aurora",
    tagline: "Forest slate & sage mint",
    bg0: "#080d0e",
    bg1: "#0e1517",
    bg2: "#141f22",
    bg3: "#1d2c30",
    fg0: "#ecfdf5",
    fg1: "#9cc3be",
    fg2: "#628783",
    accent: "#6ee7b7",
    accent2: "#7dd3fc",
    onAccent: "#04120e",
    glow: "rgba(110, 231, 183, 0.12)",
    borderSubtle: "rgba(255, 255, 255, 0.06)",
    borderStrong: "rgba(255, 255, 255, 0.13)",
  },
  {
    id: "ember",
    name: "Ember",
    tagline: "Warm espresso & muted amber",
    bg0: "#100c0a",
    bg1: "#18120f",
    bg2: "#221915",
    bg3: "#30231e",
    fg0: "#faf5f0",
    fg1: "#cbb3a4",
    fg2: "#8e7568",
    accent: "#fcd34d",
    accent2: "#fda4af",
    onAccent: "#180f04",
    glow: "rgba(252, 211, 77, 0.12)",
    borderSubtle: "rgba(255, 255, 255, 0.06)",
    borderStrong: "rgba(255, 255, 255, 0.13)",
  },
  {
    id: "sakura",
    name: "Sakura",
    tagline: "Velvet plum & soft rose",
    bg0: "#0e0a11",
    bg1: "#16101a",
    bg2: "#201726",
    bg3: "#2e2136",
    fg0: "#fdf2f8",
    fg1: "#c7aec9",
    fg2: "#886f8c",
    accent: "#f9a8d4",
    accent2: "#d8b4fe",
    onAccent: "#1a0712",
    glow: "rgba(249, 168, 212, 0.12)",
    borderSubtle: "rgba(255, 255, 255, 0.06)",
    borderStrong: "rgba(255, 255, 255, 0.13)",
  },
  {
    id: "cobalt",
    name: "Cobalt",
    tagline: "Midnight navy & soft periwinkle",
    bg0: "#080c14",
    bg1: "#0e1422",
    bg2: "#151d30",
    bg3: "#1f2b46",
    fg0: "#eff6ff",
    fg1: "#a6b7d4",
    fg2: "#6a7c9b",
    accent: "#93c5fd",
    accent2: "#a5b4fc",
    onAccent: "#061020",
    glow: "rgba(147, 197, 253, 0.12)",
    borderSubtle: "rgba(255, 255, 255, 0.06)",
    borderStrong: "rgba(255, 255, 255, 0.13)",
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
  const theme = getArchetype(settings.themeArchetype || DEFAULT_ARCHETYPE);

  root.style.setProperty("--bg-0", theme.bg0);
  root.style.setProperty("--bg-1", theme.bg1);
  root.style.setProperty("--bg-2", theme.bg2);
  root.style.setProperty("--bg-3", theme.bg3);
  root.style.setProperty("--fg-0", theme.fg0);
  root.style.setProperty("--fg-1", theme.fg1);
  root.style.setProperty("--fg-2", theme.fg2);
  root.style.setProperty("--border-subtle", theme.borderSubtle);
  root.style.setProperty("--border-strong", theme.borderStrong);

  if (settings.accentHue !== null && Number.isFinite(settings.accentHue)) {
    const hue = ((settings.accentHue % 360) + 360) % 360;
    const hue2 = (hue + 48) % 360;
    root.style.setProperty("--accent", `hsl(${hue} 70% 72%)`);
    root.style.setProperty("--accent-2", `hsl(${hue2} 66% 74%)`);
    root.style.setProperty("--on-accent", "#09090b");
    root.style.setProperty("--glow", `hsla(${hue}, 70%, 64%, 0.12)`);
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
  root.dataset.motion = settings.reduceMotion ? "reduced" : "normal";
  root.dataset.reduceMotion = settings.reduceMotion ? "true" : "false";
  root.dataset.performance = settings.performance;
  root.dataset.pausedMotion =
    settings.reduceMotion || settings.performance === "low" || !options.focused || !options.visible
      ? "true"
      : "false";
}
