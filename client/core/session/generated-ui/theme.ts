import { FORM_STYLES_WITH_STAGGER_CSS, SVG_CLASSES_CSS, THEME_CSS } from "./vendor/design-system.ts";

export const THEME_TOKENS: Readonly<Record<string, string>> = {
  "--color-background-primary": "--color-card",
  "--color-background-secondary": "--color-control",
  "--color-background-tertiary": "--color-raised",
  "--color-background-info": "--color-info-muted",
  "--color-background-danger": "--color-danger-muted",
  "--color-background-success": "--color-success-muted",
  "--color-background-warning": "--color-warning-muted",
  "--color-text-primary": "--color-ink",
  "--color-text-secondary": "--color-ink-secondary",
  "--color-text-tertiary": "--color-ink-tertiary",
  "--color-text-info": "--color-info",
  "--color-text-danger": "--color-danger",
  "--color-text-success": "--color-success",
  "--color-text-warning": "--color-warning",
  "--color-border-primary": "--color-ink-secondary",
  "--color-border-secondary": "--color-hairline",
  "--color-border-tertiary": "--color-line",
  "--color-border-info": "--color-info",
  "--color-border-danger": "--color-danger",
  "--color-border-success": "--color-success",
  "--color-border-warning": "--color-warning",
};

export interface ThemeValues {
  dark: boolean;
  colors: Readonly<Record<string, string>>;
}

const DARK_QUERY = "@media (prefers-color-scheme: dark)";

export function composeThemeCSS(values: ThemeValues): string {
  const base = [THEME_CSS, SVG_CLASSES_CSS, FORM_STYLES_WITH_STAGGER_CSS]
    .join("\n")
    .replaceAll(DARK_QUERY, values.dark ? "@media all" : "@media not all");
  const overrides = Object.entries(values.colors)
    .filter(([name, value]) => Object.hasOwn(THEME_TOKENS, name) && /^[#a-z0-9(),.%\s/-]+$/i.test(value))
    .map(([name, value]) => `  ${name}: ${value};`)
    .join("\n");
  return `${base}\n:root {\n  color-scheme: ${values.dark ? "dark" : "light"};\n${overrides}\n}\n`;
}

function readThemeValues(root: HTMLElement = document.documentElement): ThemeValues {
  const probe = document.createElement("span");
  probe.style.display = "none";
  root.appendChild(probe);
  try {
    probe.style.color = "light-dark(rgb(0, 0, 1), rgb(0, 0, 2))";
    const dark = getComputedStyle(probe).color.replaceAll(" ", "") === "rgb(0,0,2)";
    const colors: Record<string, string> = {};
    for (const [name, token] of Object.entries(THEME_TOKENS)) {
      probe.style.color = `var(${token})`;
      colors[name] = getComputedStyle(probe).color;
    }
    return { dark, colors };
  } finally {
    probe.remove();
  }
}

let current: string | undefined;
const listeners = new Set<() => void>();
let watching: (() => void) | undefined;

function recompute(): void {
  const next = composeThemeCSS(readThemeValues());
  if (next === current) return;
  current = next;
  for (const listener of listeners) listener();
}

function watch(): () => void {
  const observer = new MutationObserver(recompute);
  observer.observe(document.documentElement, { attributes: true, attributeFilter: ["style", "data-skin"] });
  const media = window.matchMedia("(prefers-color-scheme: dark)");
  media.addEventListener("change", recompute);
  return () => {
    observer.disconnect();
    media.removeEventListener("change", recompute);
  };
}

export const frameTheme = {
  subscribe(listener: () => void): () => void {
    listeners.add(listener);
    if (watching === undefined) watching = watch();
    return () => {
      listeners.delete(listener);
      if (listeners.size === 0) {
        watching?.();
        watching = undefined;
        current = undefined;
      }
    };
  },
  snapshot(): string {
    if (current === undefined) current = composeThemeCSS(readThemeValues());
    return current;
  },
};
