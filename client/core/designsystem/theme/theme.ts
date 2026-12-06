import type { SettingsStateValue } from "../../../../shared/protocol/app.ts";

export type Theme = SettingsStateValue["theme"];
export type ThemeMode = Theme["mode"];

export const SKINS = { light: "daylight", dark: "midnight" } as const;
export type Skin = (typeof SKINS)[keyof typeof SKINS];

const STORAGE_KEY = "soguem.theme";
const DARK_QUERY = "(prefers-color-scheme: dark)";

let mode: ThemeMode = "system";
let forced: "light" | "dark" | undefined;
const listeners = new Set<() => void>();

function systemDark(): boolean {
  try {
    return matchMedia(DARK_QUERY).matches;
  } catch {
    return false;
  }
}

export function skinFor(value: ThemeMode, dark = systemDark()): Skin {
  if (value === "system") return dark ? SKINS.dark : SKINS.light;
  return SKINS[value];
}

export const themeSkin = {
  get: (): Skin => skinFor(forced ?? mode),
  subscribe(listener: () => void): () => void {
    listeners.add(listener);
    return () => listeners.delete(listener);
  },
};

function paint(): void {
  const skin = themeSkin.get();
  const root = document.documentElement;
  if (root.dataset.skin === skin) return;
  root.dataset.skin = skin;
  root.style.colorScheme = skin === SKINS.dark ? "dark" : "light";
  for (const listener of listeners) listener();
}

try {
  matchMedia(DARK_QUERY).addEventListener("change", paint);
} catch {
}

export function applyTheme(theme: Theme): void {
  mode = theme.mode;
  paint();
  window.soguemShell?.setThemeMode?.(theme.mode);
}

export function applyStoredTheme(): void {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (raw !== null) {
      const stored = JSON.parse(raw) as Partial<Theme>;
      if (stored.mode === "system" || stored.mode === "light" || stored.mode === "dark") mode = stored.mode;
    }
  } catch {
  }
  paint();
}

export function rememberTheme(theme: Theme): void {
  try { localStorage.setItem(STORAGE_KEY, JSON.stringify({ mode: theme.mode })); } catch {}
}

export function forceScheme(scheme: string | undefined): void {
  if (scheme !== "light" && scheme !== "dark") return;
  forced = scheme;
  paint();
}
