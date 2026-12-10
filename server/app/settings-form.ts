import { z } from "zod";
import { TRANSCRIPTION_LANGUAGE_OPTIONS } from "../feature/meetings/meeting-settings.ts";
import { SCHEDULED_PROMPT_LEAD_OPTIONS, SCHEDULED_PROMPT_TRAIL_OPTIONS } from "../feature/meetings/app/meeting-prompt-window.ts";
import { CLAUDE_MODELS, claudeModelDisplayName } from "../../shared/models/claude-model.ts";
import {
  SESSION_NOTIFICATION_KINDS, SESSION_NOTIFICATION_LEVELS, THEME_MODES, integrationSettingsSchema, summaryModelRef,
  type IntegrationSettings, type SessionNotificationKind, type SessionNotificationLevel,
} from "../../shared/models/integration-settings.ts";
import { modelKey } from "../../shared/session/agent-models.ts";
import type { AgentKind } from "../../shared/session/agent-protocol.ts";
import type { Agents, CatalogEntry } from "../../drivers/index.ts";
import { serverAgents } from "../core/engine/agents.ts";
import { PermissionModeMemory } from "../core/session/permission-memory.ts";
import type { AppHost, AppModule } from "../core/host/host.ts";
import { MODULE_IDS, resolveModules, type ModuleID } from "../../shared/catalog.ts";
import { APP_OPERATIONS, type AppServerSetup } from "../../tools/src/app/protocol.ts";
import {
  SETTINGS_SETUP_IDS, type SettingsCheckValue, type SettingsSetupID, type SettingsPacksValue, type SettingsSetupStateValue, type SettingsSuggestValue,
  type SettingsFormStateValue,
} from "../../shared/protocol/app.ts";
import { checkSettings, missingModelSetups, type SettingsCheckSeams } from "./settings-check.ts";
import { runInTerminal, type TerminalSeams } from "../core/data/terminal-launch.ts";
import { SETTINGS_SETUP_TOPIC, SettingsSetup, type SettingsSetupSeams } from "./settings-setup.ts";
import { SettingsSuggester, type SettingsSuggestSeams } from "./settings-suggest.ts";
import { settingsPacks } from "./settings-packs.ts";
import type { MeetingsSeam } from "../core/host/seams.ts";
import { confirmOrPreview } from "../core/gateway/gateway.ts";
import { t } from "../../shared/i18n.ts";

export const SETTINGS_FORM_TOPIC = "settings.form";
export const SETTINGS_FORM_MODULE = "settingsForm";

const modeLabels = (): Record<(typeof THEME_MODES)[number], string> => ({ system: t("System"), light: t("Light"), dark: t("Dark") });
const notificationKinds = (): Record<SessionNotificationKind, { label: string; help: string }> => ({
  permission: {
    label: t("Permission request"),
    help: t("When a session waits for permission to use a tool or go ahead with a plan."),
  },
  idle: {
    label: t("Response done"),
    help: t("When a session in the Sessions tab finishes its turn and waits for the next instruction. The body is the turn summary the session left, or the usage limit and when it resets if the turn ended on a limit."),
  },
  question: {
    label: t("Question"),
    help: t("When a session asks you to pick an option, or an MCP server or CLI waits for input."),
  },
});
const notificationLevels = (): Record<SessionNotificationLevel, string> => ({ off: t({ message: "Off", context: "settings-form" }), badge: t("Badge"), banner: t("Banner") });

const SUMMARY_MODELS: Record<AgentKind, readonly { value: string; label: string }[]> = {
  claude: CLAUDE_MODELS.map((model) => ({ value: model, label: claudeModelDisplayName(model) })),
  agy: [],
  local: [],
};

export function summaryModelOptions(settings: IntegrationSettings, agents: Agents, catalog: readonly CatalogEntry[]): { value: string; label: string }[] {
  const options = agents.all().flatMap((definition) => {
    const listed = SUMMARY_MODELS[definition.kind];
    const models = listed.length > 0 ? listed
      : (catalog.find((entry) => entry.agent === definition.kind)?.models ?? []).map((model) => ({ value: model.value, label: model.name }));
    return models.map((model) => ({ value: modelKey({ agent: definition.kind, model: model.value }), label: `${definition.label} · ${model.label}` }));
  });
  const current = summaryModelRef(settings);
  const key = modelKey(current);
  if (!options.some((option) => option.value === key)) options.push({ value: key, label: `${agents.get(current.agent).label} · ${current.model}` });
  return options;
}

export interface SettingsFormOptions {
  check?: SettingsCheckSeams;
  catalog?: () => CatalogEntry[];
  suggest?: Partial<SettingsSuggestSeams>;
  setup?: Partial<SettingsSetupSeams>;
  terminal?: Partial<TerminalSeams>;
  autoSetup?: boolean;
}

const NO_REASSEMBLY: ReadonlySet<SettingsSetupID> = new Set(["screenCapture", "wikiTools"]);

const modulesSchema = z.array(z.string()).transform(resolveModules);

export function install(host: AppHost, options: SettingsFormOptions = {}): AppModule {
  const suggester = new SettingsSuggester(options.suggest);
  host.intent(
    "settings.suggest", z.object({ modules: modulesSchema }),
    (args): Promise<SettingsSuggestValue> => suggester.suggest(args),
  );
  host.intent("settings.packs", z.unknown(), (): SettingsPacksValue => settingsPacks());
  const publishSetup = (): void => {
    const value: SettingsSetupStateValue = { jobs: setup.value };
    host.publish(SETTINGS_SETUP_TOPIC, value);
  };
  const setup = new SettingsSetup({ changed: publishSetup, finished: (id) => (NO_REASSEMBLY.has(id) ? undefined : host.reassemble()) }, options.setup);
  host.intent("settings.setup", z.object({ id: z.enum(SETTINGS_SETUP_IDS) }), ({ id }) => setup.start(id));
  host.cli(APP_OPERATIONS.serverSetup, z.object({
    vaultPath: z.string().optional(), modules: z.array(z.enum(MODULE_IDS)).optional(), models: z.boolean().optional(), confirm: z.boolean().optional(),
  }), async ({ vaultPath, modules, models, confirm }): Promise<AppServerSetup> => {
    const changes = [vaultPath === undefined ? "" : `vault ${vaultPath}`, modules === undefined ? "" : `모듈 ${modules.join(", ")}`, models === true ? "모델 설치" : ""].filter(Boolean);
    if (changes.length > 0) confirmOrPreview(confirm, "서버 설정 — 켠 모듈이 바뀌면 서버가 다시 뜬다", changes.join("\n"));
    let saved = false;
    let restarting = false;
    if (vaultPath !== undefined || modules !== undefined) {
      const current = host.settings;
      const wanted = [...new Set([...(host.onboarding ? [] : current.modules), ...(modules ?? [])])] as ModuleID[];
      restarting = host.onboarding || wanted.join(",") !== host.enabledModules.join(",");
      await host.saveSettings({ ...current, ...(vaultPath !== undefined ? { vaultPath } : {}), modules: wanted });
      saved = true;
    }
    if (models === true) setup.start("knowledge");
    return {
      saved, restarting, vaultPath: host.settings.vaultPath, modules: [...host.settings.modules],
      jobs: setup.value.map((job) => ({ id: job.id, state: job.state, detail: job.detail })),
    };
  });
  host.intent(
    "settings.check", z.object({ settings: integrationSettingsSchema }),
    ({ settings }): SettingsCheckValue => ({ items: checkSettings(settings, options.check, setup.value) }),
  );
  host.intent(
    "settings.terminal", z.object({ settings: integrationSettingsSchema, command: z.string() }),
    async ({ settings, command }): Promise<void> => {
      if (!checkSettings(settings, options.check).some((item) => item.command === command)) throw new Error(t("That command is not in the setup status."));
      await runInTerminal(command, options.terminal);
    },
  );

  const agents = serverAgents();
  const catalog = options.catalog ?? ((): CatalogEntry[] => {
    try {
      return new PermissionModeMemory(host.store).catalog();
    } catch {
      return [];
    }
  });
  const publish = (): void => {
    const settings: SettingsFormStateValue = {
      recording: host.module<MeetingsSeam>("meetings")?.isRecording?.() ?? false,
      modelOptions: summaryModelOptions(host.settings, agents, catalog()),
      languageOptions: TRANSCRIPTION_LANGUAGE_OPTIONS.map((option) => ({ ...option })),
      scheduledPromptLeadOptions: SCHEDULED_PROMPT_LEAD_OPTIONS.map((option) => ({ ...option })),
      scheduledPromptTrailOptions: SCHEDULED_PROMPT_TRAIL_OPTIONS.map((option) => ({ ...option })),
      themeModeOptions: THEME_MODES.map((mode) => ({ value: mode, label: modeLabels()[mode] })),
      sessionNotificationKinds: SESSION_NOTIFICATION_KINDS.map((kind) => ({ value: kind, ...notificationKinds()[kind] })),
      sessionNotificationLevels: SESSION_NOTIFICATION_LEVELS.map((level) => ({ value: level, label: notificationLevels()[level] })),
    };
    host.publish(SETTINGS_FORM_TOPIC, settings);
    publishSetup();
  };

  return {
    name: SETTINGS_FORM_MODULE,
    reload: publish,
    bootstrapped: () => {
      if (options.autoSetup !== true || host.onboarding) return;
      void setup.provision(missingModelSetups(host.settings, options.check));
    },
    shutdown: () => setup.shutdown(),
  };
}
