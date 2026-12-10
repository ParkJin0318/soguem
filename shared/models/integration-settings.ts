import { z } from "zod";
import { MODULE_IDS, resolveModules, type ModuleID } from "../catalog.ts";
import { CLAUDE_MODELS, DEFAULT_CLAUDE_MODEL } from "./claude-model.ts";
import { LEGACY_AGENT_KIND } from "../session/agent-protocol.ts";
import { WORKER_LIMIT } from "../session/delegate.ts";
import { parseModelKey, type ModelRef } from "../session/agent-models.ts";
import { defaultSidebar, normalizeSidebar, type SidebarGroup } from "../sidebar.ts";
import { DEFAULT_LOCALE, LOCALES, type Locale } from "../i18n.ts";

export const INTEGRATION_SETTINGS_ID = "integration-settings";

const DEFAULT_HOLIDAY_ICS_URL =
  "https://calendar.google.com/calendar/ical/ko.south_korea%23holiday%40group.v.calendar.google.com/public/basic.ics";

export const THEME_MODES = ["system", "light", "dark"] as const;
export interface ThemeSettings {
  mode: (typeof THEME_MODES)[number];
}

const DEFAULT_THEME: ThemeSettings = { mode: "system" };

export const SESSION_NOTIFICATION_LEVELS = ["off", "badge", "banner"] as const;
export type SessionNotificationLevel = (typeof SESSION_NOTIFICATION_LEVELS)[number];
export const SESSION_NOTIFICATION_KINDS = ["permission", "idle", "question"] as const;
export type SessionNotificationKind = (typeof SESSION_NOTIFICATION_KINDS)[number];
export type SessionNotificationLevels = Record<SessionNotificationKind, SessionNotificationLevel>;
const DEFAULT_SESSION_NOTIFICATIONS: SessionNotificationLevels = { permission: "banner", idle: "banner", question: "banner" };

export const SESSION_TEXT_SIZE = { min: 12, max: 18, default: 15 } as const;

export const DEFAULT_LOCAL_MODEL_URL = "http://127.0.0.1:8181/v1";

export const DEFAULT_SCHEDULED_PROMPT = { leadMinutes: 1, trailMinutes: 3 } as const;
export const SCHEDULED_PROMPT_MAX_MINUTES = 120;

export interface IntegrationSettings {
  readonly id: typeof INTEGRATION_SETTINGS_ID;
  soguemRepoPath: string;
  claudeExecutable: string;
  agyExecutable: string;
  localExecutable: string;
  localModelURL: string;
  claudeModel: (typeof CLAUDE_MODELS)[number];
  summaryModel: string;
  transcriptionLanguage: string;
  transcriptionGlossary: string;
  boostInputVolume: boolean;
  scheduledPromptEnabled: boolean;
  scheduledPromptLeadMinutes: number;
  scheduledPromptTrailMinutes: number;
  calendarICSURL: string;
  holidayICSURL: string;
  modules: ModuleID[];
  locale: Locale;
  theme: ThemeSettings;
  sidebar: SidebarGroup[];
  vaultPath: string;
  voiceSkill: string;
  sessionNotifications: SessionNotificationLevels;
  sessionPrewarm: boolean;
  sessionWorkerLimit: number;
  sessionTextSize: number;
  packsOff: string[];
  remoteAllowedLogins: string[];
  remoteAllowLocalhost: boolean;
}

export function newIntegrationSettings(init: Partial<Omit<IntegrationSettings, "id">> = {}): IntegrationSettings {
  return {
    id: INTEGRATION_SETTINGS_ID,
    soguemRepoPath: "",
    claudeExecutable: "claude",
    agyExecutable: "agy",
    localExecutable: "",
    localModelURL: DEFAULT_LOCAL_MODEL_URL,
    claudeModel: DEFAULT_CLAUDE_MODEL,
    summaryModel: "",
    transcriptionLanguage: "ko",
    transcriptionGlossary: "",
    boostInputVolume: true,
    scheduledPromptEnabled: true,
    scheduledPromptLeadMinutes: DEFAULT_SCHEDULED_PROMPT.leadMinutes,
    scheduledPromptTrailMinutes: DEFAULT_SCHEDULED_PROMPT.trailMinutes,
    calendarICSURL: "",
    holidayICSURL: DEFAULT_HOLIDAY_ICS_URL,
    modules: [...MODULE_IDS],
    locale: DEFAULT_LOCALE,
    theme: { ...DEFAULT_THEME },
    sidebar: defaultSidebar(),
    vaultPath: "",
    voiceSkill: "",
    sessionNotifications: { ...DEFAULT_SESSION_NOTIFICATIONS },
    sessionPrewarm: true,
    sessionWorkerLimit: WORKER_LIMIT.default,
    sessionTextSize: SESSION_TEXT_SIZE.default,
    packsOff: [],
    remoteAllowedLogins: [],
    remoteAllowLocalhost: true,
    ...init,
  };
}

export function summaryModelRef(settings: Pick<IntegrationSettings, "summaryModel" | "claudeModel">): ModelRef {
  return parseModelKey(settings.summaryModel.trim()) ?? { agent: LEGACY_AGENT_KIND, model: settings.claudeModel };
}

function stripUndefined<T extends object>(value: T): Partial<T> {
  return Object.fromEntries(Object.entries(value).filter(([, entry]) => entry !== undefined)) as Partial<T>;
}

const LEGACY_PACK_NAMES: Readonly<Record<string, string>> = Object.fromEntries(
  ["calendar", "meeting", "knowledge", "genui"].map((name) => [name, `soguem-${name}`]),
);

export const integrationSettingsSchema: z.ZodType<IntegrationSettings> = z
  .object({
    soguemRepoPath: z.string().optional(),
    claudeExecutable: z.string().optional(),
    agyExecutable: z.string().optional(),
    localExecutable: z.string().optional(),
    localModelURL: z.string().optional(),
    claudeModel: z.enum(CLAUDE_MODELS).optional().catch(undefined),
    summaryModel: z.string().optional().catch(undefined),
    transcriptionLanguage: z.string().optional(),
    transcriptionGlossary: z.string().optional(),
    boostInputVolume: z.boolean().optional(),
    scheduledPromptEnabled: z.boolean().optional(),
    scheduledPromptLeadMinutes: z.number().int().min(0).max(SCHEDULED_PROMPT_MAX_MINUTES).optional().catch(undefined),
    scheduledPromptTrailMinutes: z.number().int().min(1).max(SCHEDULED_PROMPT_MAX_MINUTES).optional().catch(undefined),
    calendarICSURL: z.string().optional(),
    holidayICSURL: z.string().optional(),
    modules: z.array(z.string()).optional(),
    locale: z.enum(LOCALES).optional().catch(undefined),
    theme: z.object({
      mode: z.enum(THEME_MODES).catch(DEFAULT_THEME.mode),
    }).optional().catch(undefined),
    sidebar: z.array(z.object({ id: z.string(), title: z.string(), sections: z.array(z.string()) })).optional().catch(undefined),
    vaultPath: z.string().optional(),
    voiceSkill: z.string().optional(),
    sessionNotifications: z.object({
      permission: z.enum(SESSION_NOTIFICATION_LEVELS).catch(DEFAULT_SESSION_NOTIFICATIONS.permission),
      idle: z.enum(SESSION_NOTIFICATION_LEVELS).catch(DEFAULT_SESSION_NOTIFICATIONS.idle),
      question: z.enum(SESSION_NOTIFICATION_LEVELS).catch(DEFAULT_SESSION_NOTIFICATIONS.question),
    }).partial().optional().catch(undefined),
    sessionPrewarm: z.boolean().optional().catch(undefined),
    sessionWorkerLimit: z.number().int().min(WORKER_LIMIT.min).max(WORKER_LIMIT.max).optional().catch(undefined),
    sessionTextSize: z.number().int().min(SESSION_TEXT_SIZE.min).max(SESSION_TEXT_SIZE.max).optional().catch(undefined),
    packsOff: z.array(z.string()).optional().catch(undefined),
    remoteAllowedLogins: z.array(z.string()).optional().catch(undefined),
    remoteAllowLocalhost: z.boolean().optional().catch(undefined),
  })
  .transform(({ modules, sidebar, sessionNotifications, packsOff, ...rest }) => {
    const defined = stripUndefined(rest);
    return newIntegrationSettings({
      ...defined,
      ...(modules === undefined ? {} : { modules: resolveModules(modules) }),
      sidebar: normalizeSidebar(sidebar),
      sessionNotifications: { ...DEFAULT_SESSION_NOTIFICATIONS, ...stripUndefined(sessionNotifications ?? {}) },
      ...(packsOff === undefined ? {} : {
        packsOff: [...new Set(packsOff.map((name) => name.trim()).filter((name) => name !== "").map((name) => LEGACY_PACK_NAMES[name] ?? name))],
      }),
    });
  });
