import { existsSync, mkdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { t } from "../../../shared/i18n.ts";

export type SettingsFileSource = "userSettings" | "projectSettings" | "localSettings";
export type PermissionBehavior = "allow" | "ask" | "deny";

export const SETTINGS_FILE_SOURCES: readonly SettingsFileSource[] = ["userSettings", "projectSettings", "localSettings"];

export function settingsFilePath(source: SettingsFileSource, roots: { home: string; projectDir: string }): string {
  switch (source) {
    case "userSettings": return join(roots.home, ".claude", "settings.json");
    case "projectSettings": return join(roots.projectDir, ".claude", "settings.json");
    case "localSettings": return join(roots.projectDir, ".claude", "settings.local.json");
  }
}

export function isSettingsFileSource(source: string): source is SettingsFileSource {
  return (SETTINGS_FILE_SOURCES as readonly string[]).includes(source);
}

export function editPermissionRule(path: string, behavior: PermissionBehavior, rule: string, operation: "add" | "remove"): boolean {
  const settings = readSettings(path);
  const permissions = isRecord(settings.permissions) ? settings.permissions : {};
  const current = Array.isArray(permissions[behavior]) ? (permissions[behavior] as unknown[]) : [];
  const present = current.some((entry) => entry === rule);
  if (operation === "add" ? present : !present) return false;
  const next = operation === "add" ? [...current, rule] : current.filter((entry) => entry !== rule);
  writeSettings(path, { ...settings, permissions: { ...permissions, [behavior]: next } });
  return true;
}

export function setSettingsValue(path: string, key: string, value: unknown): boolean {
  const settings = readSettings(path);
  if (value === undefined ? !(key in settings) : settings[key] === value) return false;
  const next = { ...settings };
  if (value === undefined) delete next[key];
  else next[key] = value;
  writeSettings(path, next);
  return true;
}

export function addToSettingsList(path: string, key: string, values: readonly string[]): boolean {
  const settings = readSettings(path);
  const current = Array.isArray(settings[key]) ? (settings[key] as unknown[]) : [];
  const added = values.filter((value) => !current.includes(value));
  if (added.length === 0) return false;
  writeSettings(path, { ...settings, [key]: [...current, ...added] });
  return true;
}

export function settingsValue(path: string, key: string): unknown {
  try {
    return readSettings(path)[key];
  } catch {
    return undefined;
  }
}

function readSettings(path: string): Record<string, unknown> {
  if (!existsSync(path)) return {};
  const text = readFileSync(path, "utf8");
  if (text.trim() === "") return {};
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch {
    throw new Error(t("Left the settings file unchanged because it isn't valid JSON: {path}", { path }));
  }
  if (!isRecord(parsed)) {
    throw new Error(t("Left the settings file unchanged because its top level isn't an object: {path}", { path }));
  }
  return parsed;
}

function writeSettings(path: string, settings: Record<string, unknown>): void {
  mkdirSync(dirname(path), { recursive: true });
  const temporary = `${path}.soguem-${process.pid}.tmp`;
  writeFileSync(temporary, `${JSON.stringify(settings, null, 2)}\n`);
  renameSync(temporary, path);
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}
