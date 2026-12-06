import { meetingSetupCommand } from "../feature/meetings/environment-setup.ts";
import { knowledgeSetupCommand } from "../core/knowledge/setup.ts";
import { desktopSetupCommand, isDesktopSetup } from "../feature/desktop/setup.ts";
import { browserSetupCommand, isBrowserSetup } from "../feature/browser/setup.ts";
import { prepareWikiTools } from "../core/data/integrations/wiki/prepare.ts";
import { supportDirectory } from "../core/data/paths.ts";
import { ShellProcessRunner, failureReason, userToolPath, type CancellableProcessRunning } from "../core/data/process-runner.ts";
import { describeError } from "../../shared/strings.ts";
import type { SettingsSetupID, SettingsSetupJob } from "../../shared/protocol/app.ts";
import { soguemMeetingProfile } from "./assembly.ts";
import { t } from "../../shared/i18n.ts";

export const SETTINGS_SETUP_TOPIC = "settings.setup";

export interface SetupCommand {
  executable: string;
  args: string[];
  environment?: Record<string, string>;
}

export interface SetupWork {
  run(step: (detail: string) => void, signal: AbortSignal): Promise<void>;
}

export type SetupTask = SetupCommand | SetupWork;

export interface SettingsSetupSeams {
  command(id: SettingsSetupID): SetupTask;
  runner: Pick<CancellableProcessRunning, "runStreaming">;
}

export interface SettingsSetupHooks {
  changed(jobs: SettingsSetupJob[]): void;
  finished(id: SettingsSetupID): void | Promise<void>;
}

const STEP_MARK = "▸ ";
const SETUP_TIMEOUT_SECONDS = 30 * 60;
const starting = (): string => t("Starting the install.");
const waiting = (): string => t("Waiting for the previous install to finish.");

const runner = new ShellProcessRunner();

export function wikiToolsSetup(processes: Pick<CancellableProcessRunning, "runStreaming"> = runner): SetupWork {
  return {
    async run(step, signal) {
      const which = (name: string): string | null => Bun.which(name, { PATH: userToolPath() });
      if (!process.env.UV && which("uv") === null) {
        if (which("brew") === null) {
          throw new Error(t("Neither uv nor Homebrew is installed. Run the install command from https://brew.sh in Terminal, then try again."));
        }
        step(t("Installing uv (Homebrew)"));
        const result = await processes.runStreaming("brew", ["install", "uv"], { timeout: SETUP_TIMEOUT_SECONDS }, () => {});
        if (result.exitCode !== 0) throw new Error(t("Couldn't install uv. {result}", { result: failureReason(result) }));
      }
      await prepareWikiTools(undefined, { step: (prepared) => step(prepared.label), signal });
    },
  };
}

const REAL: SettingsSetupSeams = {
  command: (id) => (id === "knowledge" ? knowledgeSetupCommand()
    : id === "wikiTools" ? wikiToolsSetup()
    : isDesktopSetup(id) ? desktopSetupCommand(id, supportDirectory())
    : isBrowserSetup(id) ? browserSetupCommand(supportDirectory())
    : meetingSetupCommand(id, soguemMeetingProfile().paths)),
  runner,
};

export class SettingsSetup {
  private readonly jobs = new Map<SettingsSetupID, SettingsSetupJob>();
  private readonly seams: SettingsSetupSeams;
  private readonly cancels = new Map<SettingsSetupID, AbortController>();
  private queue: Promise<void> = Promise.resolve();
  private closed = false;

  constructor(private readonly hooks: SettingsSetupHooks, seams: Partial<SettingsSetupSeams> = {}) {
    this.seams = { ...REAL, ...seams };
  }

  get value(): SettingsSetupJob[] {
    return [...this.jobs.values()];
  }

  start(id: SettingsSetupID): void {
    if (this.closed || this.jobs.get(id)?.state === "running") return;
    this.set({ id, state: "running", detail: starting() });
    void this.run(id);
  }

  provision(ids: readonly SettingsSetupID[]): Promise<void> {
    const fresh = [...new Set(ids)].filter((id) => this.jobs.get(id)?.state !== "running");
    if (this.closed || fresh.length === 0) return this.queue;
    for (const id of fresh) this.set({ id, state: "running", detail: waiting() });
    this.queue = this.queue.then(async () => {
      for (const id of fresh) {
        if (this.closed) return;
        this.set({ id, state: "running", detail: starting() });
        await this.run(id);
      }
    });
    return this.queue;
  }

  shutdown(): void {
    this.closed = true;
    for (const cancel of this.cancels.values()) cancel.abort();
  }

  private async run(id: SettingsSetupID): Promise<void> {
    const cancel = new AbortController();
    this.cancels.set(id, cancel);
    const step = (detail: string): void => this.set({ id, state: "running", detail });
    try {
      const task = this.seams.command(id);
      if ("run" in task) {
        await task.run(step, cancel.signal);
      } else {
        const { executable, args, environment } = task;
        const result = await this.seams.runner.runStreaming(
          executable, args, { timeout: SETUP_TIMEOUT_SECONDS, ...(environment !== undefined ? { environment } : {}) },
          (line) => { if (line.startsWith(STEP_MARK)) step(line.slice(STEP_MARK.length).trim()); },
          (kill) => cancel.signal.addEventListener("abort", kill, { once: true }),
        );
        if (result.exitCode !== 0) {
          this.set({ id, state: "failed", detail: t("Couldn't install. {result}", { result: failureReason(result) }) });
          return;
        }
      }
    } catch (error) {
      this.set({ id, state: "failed", detail: t("Couldn't install. {error}", { error: describeError(error) }) });
      return;
    } finally {
      this.cancels.delete(id);
    }
    this.set({ id, state: "done", detail: t({ message: "Installed.", context: "settings-setup" }) });
    if (this.closed) return;
    try {
      await this.hooks.finished(id);
    } catch (error) {
      console.error(`[settings-setup] ${id} 설치 뒤 재조립 실패: ${describeError(error)}`);
    }
  }

  private set(job: SettingsSetupJob): void {
    this.jobs.set(job.id, job);
    if (!this.closed) this.hooks.changed(this.value);
  }
}
