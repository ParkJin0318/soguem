import { spawn, type ChildProcess } from "node:child_process";
import { closeSync, mkdirSync, openSync, readFileSync } from "node:fs";
import { dirname } from "node:path";
import { t } from "../../shared/i18n.ts";
import { AgentError } from "../connection/errors.ts";
import type { ModelEndpoint } from "./endpoint.ts";

export interface ModelLaunch {
  executable: string;
  cwd: string;
  env: Record<string, string>;
  log: string;
}

export interface LocalModelServersInit {
  idleMs?: number;
  readyMs?: number;
  pollMs?: number;
}

interface Entry {
  users: number;
  child?: ChildProcess;
  starting?: Promise<void>;
  idle?: ReturnType<typeof setTimeout>;
}

const IDLE_MS = 10 * 60_000;
const READY_MS = 5 * 60_000;
const POLL_MS = 500;
const LOG_TAIL = 2_000;

function logTail(path: string): string {
  try {
    const text = readFileSync(path, "utf8");
    return text.slice(-LOG_TAIL).trim();
  } catch {
    return "";
  }
}

function stopGroup(child: ChildProcess, signal: NodeJS.Signals = "SIGTERM"): void {
  if (child.pid === undefined || child.exitCode !== null || child.signalCode !== null) return;
  try {
    process.kill(-child.pid, signal);
  } catch {
    try {
      child.kill(signal);
    } catch {
    }
  }
}

export class LocalModelServers {
  static readonly shared = new LocalModelServers();

  private readonly entries = new Map<string, Entry>();
  private readonly idleMs: number;
  private readonly readyMs: number;
  private readonly pollMs: number;
  private exitHooked = false;

  constructor(init: LocalModelServersInit = {}) {
    this.idleMs = init.idleMs ?? IDLE_MS;
    this.readyMs = init.readyMs ?? READY_MS;
    this.pollMs = init.pollMs ?? POLL_MS;
  }

  started(endpoint: ModelEndpoint): boolean {
    const child = this.entries.get(endpoint.baseURL)?.child;
    return child !== undefined && child.exitCode === null && child.signalCode === null;
  }

  async acquire(endpoint: ModelEndpoint, launch: ModelLaunch | undefined, onLaunch?: () => void): Promise<() => void> {
    const entry = this.entry(endpoint);
    entry.users += 1;
    if (entry.idle !== undefined) {
      clearTimeout(entry.idle);
      delete entry.idle;
    }
    let released = false;
    const release = (): void => {
      if (released) return;
      released = true;
      this.release(endpoint);
    };
    try {
      if (entry.starting !== undefined) await entry.starting;
      else if (!(await endpoint.reachable())) {
        if (launch === undefined || launch.executable.trim() === "") {
          throw new AgentError("launch-failed", t("The local model server at {url} isn't answering, and no launch command is set.", { url: endpoint.baseURL }));
        }
        onLaunch?.();
        entry.starting = this.launch(endpoint, entry, launch).finally(() => {
          delete entry.starting;
        });
        await entry.starting;
      }
    } catch (error) {
      release();
      throw error;
    }
    return release;
  }

  stopAll(): void {
    for (const entry of this.entries.values()) {
      if (entry.idle !== undefined) clearTimeout(entry.idle);
      if (entry.child !== undefined) stopGroup(entry.child);
    }
    this.entries.clear();
  }

  private entry(endpoint: ModelEndpoint): Entry {
    let entry = this.entries.get(endpoint.baseURL);
    if (entry === undefined) {
      entry = { users: 0 };
      this.entries.set(endpoint.baseURL, entry);
    }
    return entry;
  }

  private release(endpoint: ModelEndpoint): void {
    const entry = this.entries.get(endpoint.baseURL);
    if (entry === undefined) return;
    entry.users = Math.max(0, entry.users - 1);
    if (entry.users > 0 || entry.child === undefined) return;
    entry.idle = setTimeout(() => {
      delete entry.idle;
      if (entry.users > 0 || entry.child === undefined) return;
      stopGroup(entry.child);
      delete entry.child;
    }, this.idleMs);
    entry.idle.unref?.();
  }

  private hookExit(): void {
    if (this.exitHooked) return;
    this.exitHooked = true;
    process.once("exit", () => this.stopAll());
  }

  private async launch(endpoint: ModelEndpoint, entry: Entry, launch: ModelLaunch): Promise<void> {
    mkdirSync(dirname(launch.log), { recursive: true });
    const log = openSync(launch.log, "a");
    let child: ChildProcess;
    try {
      child = spawn(launch.executable, [], { cwd: launch.cwd, env: launch.env, stdio: ["ignore", log, log], detached: true });
    } finally {
      closeSync(log);
    }
    let failure: Error | undefined;
    child.once("error", (error) => {
      failure = error;
    });
    child.unref();
    entry.child = child;
    this.hookExit();
    const deadline = Date.now() + this.readyMs;
    for (;;) {
      if (failure !== undefined) {
        delete entry.child;
        throw new AgentError("launch-failed", t("Couldn't run the local model launch command: {error}", { error: failure.message }));
      }
      if (child.exitCode !== null || child.signalCode !== null) {
        delete entry.child;
        const tail = logTail(launch.log).split("\n").at(-1) ?? "";
        throw new AgentError("launch-failed", t("The local model server stopped while starting. {detail}", { detail: tail }));
      }
      if (await endpoint.reachable(1_000)) return;
      if (Date.now() > deadline) {
        stopGroup(child);
        delete entry.child;
        throw new AgentError("timeout", t("The local model server didn't come up within {seconds} seconds.", { seconds: Math.round(this.readyMs / 1000) }));
      }
      await new Promise((resolve) => setTimeout(resolve, this.pollMs));
    }
  }
}
