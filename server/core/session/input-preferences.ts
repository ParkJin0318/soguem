import { existsSync, readFileSync, watch, type FSWatcher } from "node:fs";
import { join } from "node:path";
import type { InputPreferences } from "../../../shared/protocol/sessions.ts";
import { settingsValue } from "./settings-files.ts";
import { t } from "../../../shared/i18n.ts";

export function readEditorMode(home: string): string {
  const fromSettings = settingsValue(join(home, ".claude", "settings.json"), "editorMode");
  if (typeof fromSettings === "string") return fromSettings;
  const fromConfig = settingsValue(join(home, ".claude.json"), "editorMode");
  return typeof fromConfig === "string" ? fromConfig : "normal";
}

export function readInputPreferences(home: string): InputPreferences {
  const remaps = settingsValue(join(home, ".claude", "settings.json"), "vimInsertModeRemaps");
  const vimInsertRemaps: Record<string, string> = {};
  if (typeof remaps === "object" && remaps !== null && !Array.isArray(remaps)) {
    for (const [keys, target] of Object.entries(remaps)) {
      if ([...keys].length === 2 && typeof target === "string") vimInsertRemaps[keys] = target;
    }
  }
  const { keybindings, problem } = readKeybindings(join(home, ".claude", "keybindings.json"));
  return {
    vim: readEditorMode(home) === "vim", vimInsertRemaps, keybindings,
    ...(problem !== undefined ? { problem } : {}),
  };
}

function readKeybindings(path: string): { keybindings: InputPreferences["keybindings"]; problem?: string } {
  if (!existsSync(path)) return { keybindings: [] };
  let parsed: unknown;
  try {
    parsed = JSON.parse(readFileSync(path, "utf8"));
  } catch {
    return { keybindings: [], problem: t("keybindings.json isn't valid JSON.") };
  }
  const blocks = typeof parsed === "object" && parsed !== null ? (parsed as { bindings?: unknown }).bindings : undefined;
  if (!Array.isArray(blocks)) return { keybindings: [], problem: t("keybindings.json has no bindings array.") };
  const keybindings: InputPreferences["keybindings"] = [];
  for (const block of blocks) {
    if (typeof block !== "object" || block === null) continue;
    const { context, bindings } = block as { context?: unknown; bindings?: unknown };
    if (typeof context !== "string" || typeof bindings !== "object" || bindings === null || Array.isArray(bindings)) continue;
    const entries: Record<string, string | null> = {};
    for (const [keys, action] of Object.entries(bindings)) {
      if (typeof action === "string" || action === null) entries[keys] = action;
    }
    keybindings.push({ context, bindings: entries });
  }
  return { keybindings };
}

export function watchInputPreferences(home: string, onChange: () => void): () => void {
  const directory = join(home, ".claude");
  let timer: ReturnType<typeof setTimeout> | undefined;
  let watcher: FSWatcher | undefined;
  try {
    watcher = watch(directory, (_event, name) => {
      if (name !== "keybindings.json" && name !== "settings.json") return;
      if (timer !== undefined) clearTimeout(timer);
      timer = setTimeout(onChange, 200);
    });
  } catch {
    watcher = undefined;
  }
  return () => {
    if (timer !== undefined) clearTimeout(timer);
    watcher?.close();
  };
}
