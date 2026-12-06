import type { AppStateValue, ModuleID, SettingsFormStateValue, SettingsStateValue } from "../../../shared/protocol/app.ts";
import type { Suggestions } from "./pickers.tsx";

export type Settings = SettingsStateValue;

export type GeneralPage = "general" | "sidebar" | "common";
export type PageID = GeneralPage | ModuleID;

export interface PageContext {
  settings: Settings;
  change: (patch: Partial<Settings>) => void;
  form: SettingsFormStateValue | undefined;
  app: AppStateValue | undefined;
  suggest: Suggestions;
  open: (page: PageID) => void;
}

export function enabled(settings: Settings, ...ids: Settings["modules"]): boolean {
  return ids.some((id) => settings.modules.includes(id));
}

export function usesAgents(settings: Settings): boolean {
  return enabled(settings, "sessions", "meetings");
}
