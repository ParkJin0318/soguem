import { closeSync, existsSync, openSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { processAlive } from "../process-alive.ts";
import { userToolPath } from "../process-runner.ts";
import type { ModelSpec } from "./models.ts";
import { unixRequest } from "./unix-http.ts";
import { errorMessage } from "../../../../shared/strings.ts";
import { t } from "../../../../shared/i18n.ts";

export const IDLE_MS = 120_000;
const START_TIMEOUT_MS = 60_000;
const REQUEST_TIMEOUT_MS = 600_000;
const MALLOC_ENV = { MallocSpaceEfficient: "1" };
const PREFIX = "soguem-llama-";

export class LlamaError extends Error {}

export function findLlamaServer(env: Readonly<Record<string, string | undefined>> = process.env): string | undefined {
  if (env.SOGUEM_LLAMA_SERVER !== undefined && env.SOGUEM_LLAMA_SERVER !== "") return env.SOGUEM_LLAMA_SERVER;
  for (const directory of userToolPath(env.PATH ?? "").split(":")) {
    if (directory === "") continue;
    const path = join(directory, "llama-server");
    if (existsSync(path)) return path;
  }
  return undefined;
}

function isLlama(pid: number): boolean {
  const out = Bun.spawnSync(["ps", "-o", "command=", "-p", String(pid)], { stdout: "pipe", stderr: "ignore" }).stdout.toString();
  return out.split(/\s+/).slice(0, 2).some((arg) => arg.endsWith("llama-server"));
}

export function reapOrphans(directory = tmpdir()): number {
  let reaped = 0;
  let names: string[];
  try {
    names = readdirSync(directory);
  } catch {
    return 0;
  }
  for (const name of names) {
    if (name.startsWith(PREFIX) && name.endsWith(".log")) {
      const owner = Number(name.slice(0, -4).split("-").pop());
      if (owner > 0 && !processAlive(owner)) rmSync(join(directory, name), { force: true });
      continue;
    }
    if (!name.startsWith(PREFIX) || !name.endsWith(".pid")) continue;
    const owner = Number(name.slice(0, -4).split("-").pop());
    if (!(owner > 0) || processAlive(owner)) continue;
    const base = join(directory, name.slice(0, -4));
    try {
      const child = Number(readFileSync(`${base}.pid`, "utf8").trim());
      if (processAlive(child) && isLlama(child)) {
        process.kill(child, "SIGTERM");
        reaped += 1;
      }
    } catch {
    }
    for (const suffix of [".pid", ".sock", ".log"]) rmSync(`${base}${suffix}`, { force: true });
  }
  return reaped;
}

export interface LlamaServerInit {
  name: string;
  model: ModelSpec;
  modelPath: () => string;
  executable?: () => string | undefined;
  idleMs?: number;
  directory?: string;
}

interface Running {
  process: ReturnType<typeof Bun.spawn>;
  socket: string;
}

export class LlamaServer {
  private running: Running | undefined;
  private starting: Promise<Running> | undefined;
  private idleTimer: ReturnType<typeof setTimeout> | undefined;
  private inflight = 0;

  constructor(private readonly init: LlamaServerInit) {}

  get name(): string {
    return this.init.name;
  }

  get pid(): number | undefined {
    return this.running?.process.pid;
  }

  isRunning(): boolean {
    return this.running !== undefined && this.running.process.exitCode === null && !this.running.process.killed;
  }

  private base(): string {
    return join(this.init.directory ?? tmpdir(), `${PREFIX}${this.init.name}-${process.pid}`);
  }

  private async start(): Promise<Running> {
    const executable = (this.init.executable ?? findLlamaServer)();
    if (executable === undefined) throw new LlamaError(t("llama-server isn't installed. Install it with brew install llama.cpp."));
    reapOrphans(this.init.directory);
    const base = this.base();
    const socket = `${base}.sock`;
    rmSync(socket, { force: true });
    const log = openSync(`${base}.log`, "w");
    const child = Bun.spawn(
      [executable, "-m", this.init.modelPath(), "--host", socket, "--sleep-idle-seconds", String(Math.ceil((this.init.idleMs ?? IDLE_MS) / 1000)), ...this.init.model.args],
      { stdin: "ignore", stdout: log, stderr: log, env: { ...process.env, ...MALLOC_ENV } },
    );
    closeSync(log);
    writeFileSync(`${base}.pid`, String(child.pid), { mode: 0o600 });
    const deadline = Date.now() + START_TIMEOUT_MS;
    while (!(await healthy(socket))) {
      if (child.exitCode !== null || Date.now() > deadline) {
        const tail = safeRead(`${base}.log`).slice(-600);
        this.stopProcess({ process: child, socket });
        throw new LlamaError(t("llama-server ({name}) didn't start: {tail}", { name: this.init.name, tail }));
      }
      await Bun.sleep(20);
    }
    return { process: child, socket };
  }

  private async ensure(): Promise<Running> {
    if (this.isRunning()) return this.running!;
    this.running = undefined;
    if (this.starting === undefined) {
      this.starting = this.start().finally(() => { this.starting = undefined; });
    }
    this.running = await this.starting;
    return this.running;
  }

  async post<T>(path: string, body: unknown): Promise<T> {
    this.inflight += 1;
    if (this.idleTimer !== undefined) clearTimeout(this.idleTimer);
    try {
      const running = await this.ensure();
      let response: { status: number; body: string };
      try {
        response = await unixRequest(running.socket, "POST", path, JSON.stringify(body), REQUEST_TIMEOUT_MS);
      } catch (error) {
        throw new LlamaError(`llama-server(${this.init.name}) ${path}: ${errorMessage(error)}`);
      }
      if (response.status !== 200) throw new LlamaError(`llama-server(${this.init.name}) ${path} ${response.status}: ${response.body.slice(0, 300)}`);
      return JSON.parse(response.body) as T;
    } finally {
      this.inflight -= 1;
      this.armIdle();
    }
  }

  async tokenize(text: string, special = true): Promise<number[]> {
    const out = await this.post<{ tokens: number[] }>("/tokenize", { content: text, add_special: false, parse_special: special });
    return out.tokens;
  }

  private armIdle(): void {
    if (this.inflight > 0) return;
    if (this.idleTimer !== undefined) clearTimeout(this.idleTimer);
    this.idleTimer = setTimeout(() => { this.close(); }, this.init.idleMs ?? IDLE_MS);
    (this.idleTimer as { unref?: () => void }).unref?.();
  }

  private stopProcess(running: Running): void {
    try {
      running.process.kill("SIGTERM");
    } catch {
    }
    const base = running.socket.slice(0, -".sock".length);
    for (const suffix of [".sock", ".pid"]) rmSync(`${base}${suffix}`, { force: true });
  }

  close(): void {
    if (this.idleTimer !== undefined) clearTimeout(this.idleTimer);
    this.idleTimer = undefined;
    const running = this.running;
    this.running = undefined;
    if (running !== undefined) this.stopProcess(running);
  }
}

async function healthy(socket: string): Promise<boolean> {
  try {
    return (await unixRequest(socket, "GET", "/health", undefined, 2000)).status === 200;
  } catch {
    return false;
  }
}

function safeRead(path: string): string {
  try {
    return readFileSync(path, "utf8");
  } catch {
    return "";
  }
}
