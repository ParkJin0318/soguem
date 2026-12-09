import { existsSync, statSync } from "node:fs";
import { join, resolve } from "node:path";
import { nativeHelperPath } from "../core/data/native-helper.ts";
import { diarizationSetup } from "../feature/meetings/diarization-setup.ts";
import { MEETING_SETUP_NOTES } from "../feature/meetings/environment-setup.ts";
import { knowledgeProblem, knowledgeSetupNote } from "../core/knowledge/setup.ts";
import { transcriptionSetup } from "../feature/meetings/native/whisper.ts";
import { expandTilde } from "../core/data/home-path.ts";
import { summaryModelRef, type IntegrationSettings } from "../../shared/models/integration-settings.ts";
import { AGENT_KINDS } from "../../shared/session/agent-protocol.ts";
import { EXECUTABLE_SETTING } from "../core/engine/agents.ts";
import { userToolPath } from "../core/data/process-runner.ts";
import { soguemMeetingProfile, vaultDirectory } from "./assembly.ts";
import { resolveModules, type ModuleID } from "../../shared/catalog.ts";
import type { SettingsCheckItem, SettingsSetupID, SettingsSetupJob } from "../../shared/protocol/app.ts";
import { GENUI_PACK } from "../feature/genui/module.ts";
import { ENGINE_PACKS, serverPacksRoot } from "../core/session/packs.ts";
import { androidSdk } from "../feature/devices/android.ts";
import { desktopBinary } from "../feature/desktop/binary.ts";
import { DESKTOP_SETUP_NOTES, desktopAccessAllowed, isDesktopSetup } from "../feature/desktop/setup.ts";
import { permissionHolder } from "../feature/desktop/permissions.ts";
import { browserBinary, browserChrome } from "../feature/browser/binary.ts";
import { browserSetupNote, isBrowserSetup } from "../feature/browser/setup.ts";
import { supportDirectory } from "../core/data/paths.ts";
import { WIKI_TOOLS_SETUP_NOTE, wikiToolsPrepared } from "../core/data/integrations/wiki/prepare.ts";
import { t } from "../../shared/i18n.ts";

export interface SettingsCheckSeams {
  which(name: string): string | null;
  isDirectory(path: string): boolean;
  isFile(path: string): boolean;
  audioHelper(): string | undefined;
  audioHelperBuildCommand(): string | undefined;
  transcriptionReady(): boolean;
  transcriptionModelReady(): boolean;
  diarizationReady(): boolean;
  screenCaptureAllowed(helper: string): boolean;
  androidSdk(): string | undefined;
  xcodeSimulator(): boolean;
  knowledgeProblem(): string | undefined;
  wikiToolsReady(): boolean;
  packsRoot(): string;
  desktopBinary(): string | undefined;
  desktopAccessAllowed(binary: string): boolean;
  browserBinary(): string | undefined;
  browserChrome(): string | undefined;
}

const NATIVE_PACKAGE = join(import.meta.dir, "..", "..", "client", "native");

function stat(path: string): ReturnType<typeof statSync> | undefined {
  try {
    return statSync(path);
  } catch {
    return undefined;
  }
}

const REAL: SettingsCheckSeams = {
  which: (name) => Bun.which(name, { PATH: userToolPath() }),
  isDirectory: (path) => stat(path)?.isDirectory() === true,
  isFile: (path) => existsSync(path) && stat(path)?.isFile() === true,
  audioHelper: () => nativeHelperPath(),
  audioHelperBuildCommand: () => (existsSync(join(NATIVE_PACKAGE, "Package.swift"))
    ? `swift build -c release --product meeting-audio --package-path ${/\s/.test(NATIVE_PACKAGE) ? `"${NATIVE_PACKAGE}"` : NATIVE_PACKAGE}`
    : undefined),
  transcriptionReady: () => transcriptionSetup(soguemMeetingProfile().paths.supportDirectory).isReady,
  transcriptionModelReady: () => transcriptionSetup(soguemMeetingProfile().paths.supportDirectory).modelReady,
  diarizationReady: () => diarizationSetup(soguemMeetingProfile().paths.diarization).isReady,
  screenCaptureAllowed: (helper) =>
    Bun.spawnSync([helper, "screen-access"], { stdout: "ignore", stderr: "ignore", timeout: 2000 }).exitCode === 0,
  androidSdk: () => androidSdk(),
  xcodeSimulator: () => Bun.spawnSync(["xcrun", "--find", "simctl"], { stdout: "ignore", stderr: "ignore" }).exitCode === 0,
  knowledgeProblem: () => knowledgeProblem(),
  wikiToolsReady: () => wikiToolsPrepared(),
  packsRoot: () => serverPacksRoot(),
  desktopBinary: () => desktopBinary(supportDirectory()),
  desktopAccessAllowed: (binary) => desktopAccessAllowed(binary, supportDirectory()),
  browserBinary: () => browserBinary(supportDirectory()),
  browserChrome: () => browserChrome(supportDirectory()),
};

export const AUTO_SETUP_IDS = ["knowledge", "diarization", "transcription", "wikiTools"] as const satisfies readonly SettingsSetupID[];
type AutoSetupID = (typeof AUTO_SETUP_IDS)[number];

const autoNote = (): string => t("If it's missing, the app installs it on its own at launch.");

function setupNote(id: SettingsSetupID): string {
  const note = id === "knowledge" ? knowledgeSetupNote() : id === "wikiTools" ? WIKI_TOOLS_SETUP_NOTE
    : isDesktopSetup(id) ? DESKTOP_SETUP_NOTES[id] : isBrowserSetup(id) ? browserSetupNote() : MEETING_SETUP_NOTES[id];
  return (AUTO_SETUP_IDS as readonly SettingsSetupID[]).includes(id) ? `${note} ${autoNote()}` : note;
}

export type ModelSetupSeams = Pick<SettingsCheckSeams, "knowledgeProblem" | "diarizationReady" | "transcriptionReady" | "transcriptionModelReady" | "wikiToolsReady">;

export function missingModelSetups(settings: IntegrationSettings, seams: ModelSetupSeams = REAL): SettingsSetupID[] {
  const enabled = new Set<ModuleID>(resolveModules(settings.modules));
  const meetings = enabled.has("meetings");
  const wiki = enabled.has("wiki");
  const missing: Record<AutoSetupID, () => boolean> = {
    knowledge: () => (wiki || meetings) && seams.knowledgeProblem() !== undefined,
    diarization: () => meetings && !seams.diarizationReady(),
    transcription: () => meetings && !(seams.transcriptionReady() && seams.transcriptionModelReady()),
    wikiTools: () => wiki && !seams.wikiToolsReady(),
  };
  return AUTO_SETUP_IDS.filter((id) => missing[id]());
}

interface Fix {
  setup?: SettingsSetupID;
  command?: string;
}

type Problem = string | (Fix & { detail: string });

export function checkSettings(
  settings: IntegrationSettings, seams: SettingsCheckSeams = REAL, jobs: readonly SettingsSetupJob[] = [],
): SettingsCheckItem[] {
  const enabled = new Set<ModuleID>(resolveModules(settings.modules));
  const any = (...ids: ModuleID[]): ModuleID[] => ids.filter((id) => enabled.has(id));
  const items: SettingsCheckItem[] = [];
  const add = (modules: ModuleID[], label: string, problem: Problem | undefined, found: string, field?: string): void => {
    if (modules.length === 0) return;
    const of = field === undefined ? {} : { field };
    if (problem === undefined) {
      items.push({ modules, label, ok: true, detail: found, ...of });
      return;
    }
    const { detail, setup, command }: Fix & { detail: string } = typeof problem === "string" ? { detail: problem } : problem;
    const job = jobs.find((candidate) => candidate.id === setup && candidate.state !== "done");
    items.push({
      modules, label, ok: false, detail: job?.detail ?? detail,
      ...(setup === undefined ? {} : {
        setup: {
          id: setup,
          note: setupNote(setup),
          ...(job === undefined ? {} : { state: job.state as "running" | "failed" }),
        },
      }),
      ...(command === undefined ? {} : { command }),
      ...of,
    });
  };

  const agentUsers = any("sessions", "meetings");
  const agents = AGENT_KINDS.map((kind) => {
    const field = EXECUTABLE_SETTING[kind];
    const written = settings[field].trim();
    const path = written.startsWith("/") || written.startsWith("~")
      ? (seams.isFile(resolve(expandTilde(written))) ? resolve(expandTilde(written)) : null)
      : seams.which(written === "" ? kind : written);
    return { kind, field, path };
  });
  for (const agent of agents) if (agent.path !== null) add(agentUsers, t("{kind} executable", { kind: agent.kind }), undefined, agent.path, agent.field);
  if (agents.every((agent) => agent.path === null)) {
    add(
      agentUsers, t("Agent executable"),
      t("Not found. Install Claude Code or Antigravity (agy), or enter its path."),
      "", agents[0]!.field,
    );
  }
  const summaryAgent = agents.find((agent) => agent.kind === summaryModelRef(settings).agent);
  if (enabled.has("meetings") && summaryAgent !== undefined && summaryAgent.path === null && agents.some((agent) => agent.path !== null)) {
    add(any("meetings"), t("Meeting summary model"), t("Couldn't find the agent for the chosen model ({kind}). Without it, meetings only get a transcript. Choose the summary model again in the meeting settings.", { kind: summaryAgent.kind }), "");
  }

  const vault = vaultDirectory(settings);
  const hasVault = seams.isDirectory(vault);
  const vaultProblem = vault === ""
    ? t("Enter the vault path.")
    : t("{vault} doesn't exist. Enter the vault path.", { vault });
  add(any("wiki"), t("vault folder"), hasVault ? undefined : vaultProblem, vault, "vaultPath");

  if (enabled.has("meetings")) {
    const helper = seams.audioHelper();
    const build = helper === undefined ? seams.audioHelperBuildCommand() : undefined;
    add(
      any("meetings"), t("Recording tool (meeting-audio)"),
      helper !== undefined ? undefined
        : build === undefined ? t("Missing. Reinstall the app.")
        : { detail: t("Missing. When running from source, you need to build it."), command: build },
      helper ?? "",
    );
    add(
      any("meetings"), t({ message: "Transcription", context: "settings-check" }),
      !seams.transcriptionReady() ? { detail: t("Missing. Without it, only the recording is kept."), setup: "transcription" }
        : !seams.transcriptionModelReady()
          ? {
            detail: t("The transcription model (about 1.5 GB) isn't downloaded yet. Without it, the first transcription is slow while it downloads the model."),
            setup: "transcription",
          }
        : undefined,
      t("Installed."),
    );
    add(
      any("meetings"), t("Speaker diarization"),
      seams.diarizationReady() ? undefined : { detail: t("Missing. Without it, speakers aren't separated."), setup: "diarization" },
      t("Installed."),
    );
    if (helper !== undefined) {
      add(
        any("meetings"), t("Screen Recording permission"),
        seams.screenCaptureAllowed(helper) ? undefined
          : {
            detail: t("Not allowed. Without it, calls that aren't on your calendar are saved under the app's name instead of the meeting title."),
            setup: "screenCapture",
          },
        t("Allowed. The meeting window title during a call is used as the meeting name."),
      );
    }
  }

  const knowledge = any("wiki", "meetings").length > 0 ? seams.knowledgeProblem() : undefined;
  add(
    any("wiki", "meetings"), t("Knowledge search models"),
    knowledge === undefined ? undefined : { detail: knowledge, setup: "knowledge" },
    t("Installed. Searches by meaning and reranks results."),
  );
  if (enabled.has("wiki")) {
    add(
      any("wiki"), t("Document extraction and transcription tools"),
      seams.wikiToolsReady() ? undefined
        : {
          detail: t("Missing. Without them, the first extraction or transcription takes a few minutes to download the environment and models (about 5 GB)."),
          setup: "wikiTools",
        },
      t("Installed. Extracts documents with OCR and transcribes audio right away."),
    );
  }

  const packs = seams.packsRoot();
  const missingPacks = ENGINE_PACKS.filter((pack) => !settings.packsOff.includes(pack) && !seams.isDirectory(join(packs, pack)));
  add(
    any("sessions"), t("soguem skill packs"),
    missingPacks.length === 0 ? undefined : t("{packs} is missing the {missingPacks} {missingPacksCount, plural, one {pack} other {packs}}. Without them, sessions start without those skills (soguem CLI usage and design guidelines).", { packs, missingPacks: missingPacks.join(", "), missingPacksCount: missingPacks.length, missingPacks2: missingPacks.join("·") }),
    packs,
  );

  if (enabled.has("genui") && !settings.packsOff.includes(GENUI_PACK)) {
    const genuiPack = join(packs, GENUI_PACK);
    add(
      any("genui"), t("Generated UI skill pack"),
      seams.isDirectory(genuiPack) ? undefined : t("{genuiPack} doesn't exist. Screens still render without it, but sessions build them without the authoring guidelines.", { genuiPack }),
      genuiPack,
    );
  }

  if (enabled.has("devices")) {
    const sdk = seams.androidSdk();
    add(
      any("devices"), t("Android emulator"),
      sdk === undefined ? t("Not found. Without it, Android emulators don't start. Install Android Emulator with the SDK Manager in Android Studio.") : undefined,
      sdk ?? "",
    );
    add(
      any("devices"), t("Xcode simulator"),
      seams.xcodeSimulator() ? undefined : t("Couldn't find Xcode's simctl. Without it, iOS simulators don't start."),
      t({ message: "Installed.", context: "settings-check" }),
    );
    const baguette = seams.which("baguette");
    add(
      any("devices"), "baguette",
      baguette === null
        ? { detail: t("Missing. Without it, the iOS simulator screen can't be shown."), command: "brew install baguette" }
        : undefined,
      baguette ?? "",
    );
  }

  if (enabled.has("desktop")) {
    const binary = seams.desktopBinary();
    add(
      any("desktop"), "agent-desktop",
      binary === undefined
        ? { detail: t("Missing. Without it, sessions can't read or operate desktop apps."), setup: "desktop" }
        : undefined,
      binary ?? "",
    );
    if (binary !== undefined) {
      add(
        any("desktop"), t("Accessibility permission"),
        seams.desktopAccessAllowed(binary) ? undefined
          : { detail: t("{app} isn't allowed. Without it, app screens can't be read.", { app: permissionHolder() }), setup: "desktopAccess" },
        t("Allowed. Reads and operates the screens of attached apps."),
      );
    }
  }

  if (enabled.has("browser")) {
    const binary = seams.browserBinary();
    add(
      any("browser"), "agent-browser",
      binary === undefined
        ? {
          detail: t("Missing. Without it, the built-in browser doesn't open and sessions can't check web pages."),
          setup: "browser",
        }
        : undefined,
      binary ?? "",
    );
    if (binary !== undefined) {
      const chrome = seams.browserChrome();
      add(
        any("browser"), "Chrome for Testing",
        chrome === undefined
          ? { detail: t("Missing. Without it, the built-in browser doesn't open."), setup: "browser" }
          : undefined,
        chrome ?? "",
      );
    }
  }

  add(
    any("plugins"), t("Skill pack folder"),
    seams.isDirectory(packs) ? undefined : t("{packs} doesn't exist. If this app was built before packs were bundled, update to a new build.", { packs }),
    packs,
  );
  const git = enabled.has("git") ? seams.which("git") : null;
  add(any("git"), "git", git === null ? { detail: t("Missing."), command: "xcode-select --install" } : undefined, git ?? "");
  add(
    any("calendar"), t("Calendar ICS URL"),
    settings.calendarICSURL.trim() === "" ? t("Empty. The Calendar tab shows setup instructions.") : undefined,
    t("Entered."), "calendarICSURL",
  );
  return items;
}
