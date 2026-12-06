import { spawnSync } from "node:child_process";
import { existsSync, readFileSync, statSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { isExecutableFile } from "../core/data/process-runner.ts";
import { t } from "../../shared/i18n.ts";
import { CalendarFeedService } from "../feature/calendar/calendar-feed-service.ts";
import { serverPacksRoot } from "../core/session/packs.ts";
import type { MeetingHostProfile } from "../feature/meetings/meeting-host-profile.ts";
import { assembleNativeMeetings, type NativeMeetingAssembly } from "../feature/meetings/native/native-assembly.ts";
import type { MeetingNotifying } from "../feature/meetings/ports.ts";
import { LocalMeetingStore } from "../feature/meetings/store.ts";
import { newIntegrationSettings, type IntegrationSettings } from "../../shared/models/integration-settings.ts";
import { meetingSettings } from "../feature/meetings/integration-settings-meeting.ts";
import { EngineSummaryRunner } from "../feature/meetings/app/summary-runner.ts";
import { headlessRunner } from "../core/engine/agents.ts";
import { SessionShellContext, resolveExecutable } from "../core/session/shell-environment.ts";
import { expandTilde } from "../core/data/home-path.ts";
import { legacySupportDirectory, supportDirectory } from "../core/data/paths.ts";
import type { LocalStore } from "../core/data/local-store.ts";
import { WikiIndex, environmentLocale } from "../core/data/wiki/wiki-index.ts";
import type { ModuleID } from "../../shared/catalog.ts";
import type { AssembleInput, BaseServices } from "../core/host/services.ts";
import type { ClientRegistry } from "../core/host/clients.ts";
import type { MeetingsPart } from "../feature/meetings/install.ts";
import type { CalendarPart } from "../feature/calendar/module.ts";

export interface CoreServices extends BaseServices, MeetingsPart, CalendarPart {}

export interface AssembleOverrides {
  audioHelper?: () => string | undefined;
  meetingProfile?: MeetingHostProfile;
}

export function soguemMeetingProfile(base: string = meetingSupportDirectory()): MeetingHostProfile {
  return {
    appSupportName: "soguem",
    displayName: "soguem",
    paths: {
      supportDirectory: base,
      recordings: join(base, "recordings"),
      models: join(base, "models"),
      diarization: join(base, "diarization"),
    },
  };
}

function meetingSupportDirectory(): string {
  return process.env.SOGUEM_HOME ? supportDirectory() : legacySupportDirectory;
}

export function assemble(input: AssembleInput, overrides: AssembleOverrides = {}): CoreServices {
  const { settings, store, notifier } = input;
  const has = (id: ModuleID): boolean => input.modules === undefined || input.modules.has(id);
  const packsRoot = serverPacksRoot();

  const usesVault = has("wiki");
  const wiki = usesVault ? wikiIndex(settings, store) : undefined;
  const meeting = has("meetings")
    ? assembleMeetings({ settings, store, notifier, ...(input.clients === undefined ? {} : { clients: input.clients }) }, overrides)
    : undefined;

  const notice = usesVault && wiki === undefined ? vaultMissingNotice() : undefined;
  const calendarFeed = has("calendar") ? CalendarFeedService.create(settings.calendarICSURL) : null;
  const holidayFeed = has("calendar") ? CalendarFeedService.create(settings.holidayICSURL, "holidays") : null;

  return {
    ...(meeting === undefined ? {} : { meetings: meeting.services }),
    ...(wiki === undefined ? {} : { wiki }),
    ...(notice === undefined ? {} : { vaultNotice: notice }),
    packsRoot,
    ...(calendarFeed === null ? {} : { calendarFeed }),
    ...(holidayFeed === null ? {} : { holidayFeed }),
    meetingNotices: meeting?.notices ?? [],
  };
}

const vaultMissingNotice = (): string => t("The vault isn't mounted, so the wiki tab is empty. Check the vault path in Settings or the llm-wiki symlink in the soguem repo.");

function wikiIndex(settings: IntegrationSettings, store: LocalStore): WikiIndex | undefined {
  const vaultRoot = vaultDirectory(settings);
  try {
    if (!statSync(vaultRoot).isDirectory()) return undefined;
    const locale = systemLocale();
    return new WikiIndex(vaultRoot, { connection: store.connection }, locale === undefined ? {} : { locale });
  } catch {
    return undefined;
  }
}

export function vaultDirectory(settings: IntegrationSettings): string {
  const direct = settings.vaultPath.trim();
  if (direct !== "") return resolve(expandTilde(direct));
  const repo = settings.soguemRepoPath.trim();
  return repo === "" ? "" : join(resolve(repo), "llm-wiki");
}

let cachedSystemLocale: { value: string | undefined } | undefined;

function systemLocale(): string | undefined {
  const fromEnvironment = environmentLocale();
  if (fromEnvironment !== undefined) return fromEnvironment;
  if (cachedSystemLocale === undefined) {
    let value: string | undefined;
    try {
      const result = spawnSync("/usr/bin/defaults", ["read", "-g", "AppleLocale"], { encoding: "utf8", timeout: 2000 });
      if (result.status === 0) value = environmentLocale({ LANG: result.stdout.trim() });
    } catch {
      value = undefined;
    }
    cachedSystemLocale = { value };
  }
  return cachedSystemLocale.value;
}

const summaryShell = new SessionShellContext();

function assembleMeetings(
  input: { settings: IntegrationSettings; store: LocalStore; notifier: MeetingNotifying; clients?: ClientRegistry },
  overrides: AssembleOverrides,
): NativeMeetingAssembly {
  const { settings } = input;
  return assembleNativeMeetings({
    settings: meetingSettings(settings),
    profile: overrides.meetingProfile ?? soguemMeetingProfile(),
    store: new LocalMeetingStore(input.store),
    notifier: input.notifier,
    summaryRunner: new EngineSummaryRunner(headlessRunner({ environment: () => summaryShell.environment(), resolveExecutable })),
    ...(overrides.audioHelper === undefined ? {} : { audioHelper: overrides.audioHelper }),
    ...(input.clients === undefined ? {} : { clients: input.clients }),
  });
}

function checkoutCandidates(): string[] {
  const candidates: string[] = [];
  try {
    candidates.push(readFileSync(join(dirname(process.execPath), "../repo-root"), "utf8").trim());
  } catch {
  }
  candidates.push(resolve(import.meta.dir, "../.."));
  return candidates;
}

export function defaultSettings(home: string = homedir(), checkouts: readonly string[] = checkoutCandidates()): IntegrationSettings {
  const checkout = checkouts.find((path) => path !== "" && existsSync(join(path, "server", "packs")));
  const settings = newIntegrationSettings({ soguemRepoPath: checkout ?? "" });

  for (const candidate of [`${home}/.local/bin/claude`, "/opt/homebrew/bin/claude"]) {
    if (!isExecutableFile(candidate)) continue;
    settings.claudeExecutable = candidate;
    break;
  }
  for (const candidate of [`${home}/.local/bin/agy`, "/opt/homebrew/bin/agy"]) {
    if (!isExecutableFile(candidate)) continue;
    settings.agyExecutable = candidate;
    break;
  }
  return settings;
}
