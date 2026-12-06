import type { IntegrationSettings } from "../models/integration-settings.ts";
import type { ModuleID, SectionGroup } from "../catalog.ts";
import type { SidebarGroup } from "../sidebar.ts";
import type { Locale } from "../i18n.ts";

export type { ModuleID, SectionGroup };

export interface AppModuleValue {
  id: ModuleID;
  title: string;
  description: string;
  requires: ModuleID[];
  enabled: boolean;
}

export interface AppSectionValue {
  id: string;
  group: SectionGroup;
}

export interface AppStateValue {
  bootstrapped: boolean;
  onboarding: boolean;
  modules: AppModuleValue[];
  sections: AppSectionValue[];
  sidebar: SidebarGroup[];
  vaultNotice?: string;
  meetingNotices: string[];
  error?: string;
}

export type SettingsStateValue = IntegrationSettings;

export const LOCALE_TOPIC = "locale";

export interface LocaleStateValue {
  locale: Locale;
}

export interface SettingsSaveArgs {
  settings: IntegrationSettings;
}

export interface SettingsCheckArgs {
  settings: IntegrationSettings;
}

export interface SettingsCheckItem {
  modules: ModuleID[];
  label: string;
  ok: boolean;
  detail: string;
  setup?: SettingsSetupOffer;
  command?: string;
  field?: string;
}

export interface SettingsTerminalArgs {
  settings: IntegrationSettings;
  command: string;
}

export const SETTINGS_SETUP_IDS = ["transcription", "diarization", "screenCapture", "knowledge", "wikiTools", "desktop", "desktopAccess", "browser"] as const;
export type SettingsSetupID = (typeof SETTINGS_SETUP_IDS)[number];

export interface SettingsSetupOffer {
  id: SettingsSetupID;
  note: string;
  state?: "running" | "failed";
}

export interface SettingsSetupArgs {
  id: SettingsSetupID;
}

export interface SettingsSetupJob {
  id: SettingsSetupID;
  state: "running" | "done" | "failed";
  detail: string;
}

export interface SettingsSetupStateValue {
  jobs: SettingsSetupJob[];
}

export interface SettingsCheckValue {
  items: SettingsCheckItem[];
}

export interface SettingsPacksValue {
  root: string;
  note: string;
  problem?: string;
  packs: SettingsPackItem[];
}

export interface SettingsPackItem {
  name: string;
  title: string;
  description: string;
}

export interface SettingsOption {
  value: string;
  detail?: string;
  group?: string;
  recommended?: boolean;
}

export interface SettingsSuggestArgs {
  modules: ModuleID[];
}

export interface SettingsSuggestValue {
  skills: SettingsOption[];
  claudeExecutable: SettingsOption[];
  agyExecutable: SettingsOption[];
}

export const APP_UPDATE_STATUSES = ["off", "idle", "checking", "downloading", "ready", "failed"] as const;
export type AppUpdateStatus = (typeof APP_UPDATE_STATUSES)[number];

export interface AppUpdateStateValue {
  current: string;
  status: AppUpdateStatus;
  detail: string;
  canCheck: boolean;
  canRestart: boolean;
}

export type NotificationKind = "notice" | "session";

export interface NotificationEvent {
  kind: NotificationKind;
  title: string;
  body: string;
  sessionID?: string;
  section?: string;
  group?: string;
}

export const NOTIFICATION_RETRACT_TOPIC = "notification.retract";

export interface NotificationRetractEvent {
  group: string;
}

export function sessionNotificationGroup(sessionID: string): string {
  return `session:${sessionID}`;
}

export interface SettingsFormStateValue {
  recording: boolean;
  modelOptions: { value: string; label: string }[];
  languageOptions: { value: string; label: string }[];
  scheduledPromptLeadOptions: { value: string; label: string }[];
  scheduledPromptTrailOptions: { value: string; label: string }[];
  themeModeOptions: { value: string; label: string }[];
  sessionNotificationKinds: { value: string; label: string; help: string }[];
  sessionNotificationLevels: { value: string; label: string }[];
}
