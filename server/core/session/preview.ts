import { spawn as nodeSpawn, type ChildProcess } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { connect, createServer } from "node:net";
import { dirname, join, resolve } from "node:path";
import {
  LAUNCH_FILE, PREVIEW_SERVER_LIMIT, parseLaunchFile,
  type LaunchConfiguration, type LaunchFile, type PreviewServerState, type PreviewState,
} from "../../../shared/session/preview.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";

const LOG_LINES = 1_000;
const READY_TIMEOUT_MS = 90_000;

export interface SpawnedServer {
  readonly pid: number | undefined;
  onOutput(listener: (text: string) => void): void;
  onExit(listener: (code: number | null) => void): void;
  kill(signal: NodeJS.Signals): void;
}

export interface PreviewSeams {
  spawn(command: string, args: string[], options: { cwd: string; env: Record<string, string> }): SpawnedServer;
  listening(port: number): Promise<boolean>;
  free(port: number): Promise<boolean>;
}

function realSpawn(command: string, args: string[], options: { cwd: string; env: Record<string, string> }): SpawnedServer {
  const child: ChildProcess = nodeSpawn(command, args, { cwd: options.cwd, env: options.env, detached: true, stdio: ["ignore", "pipe", "pipe"] });
  return {
    pid: child.pid,
    onOutput: (listener) => {
      child.stdout?.on("data", (chunk: Buffer) => listener(chunk.toString("utf8")));
      child.stderr?.on("data", (chunk: Buffer) => listener(chunk.toString("utf8")));
      child.on("error", (error) => listener(`${error.message}\n`));
    },
    onExit: (listener) => { child.on("exit", (code) => listener(code)); },
    kill: (signal) => {
      try {
        if (child.pid !== undefined) process.kill(-child.pid, signal);
      } catch {
        try { child.kill(signal); } catch {}
      }
    },
  };
}

const realSeams: PreviewSeams = {
  spawn: realSpawn,
  listening: (port) => new Promise((done) => {
    const socket = connect({ port, host: "127.0.0.1" });
    const finish = (value: boolean) => { socket.destroy(); done(value); };
    socket.once("connect", () => finish(true));
    socket.once("error", () => finish(false));
    socket.setTimeout(1_000, () => finish(false));
  }),
  free: (port) => new Promise((done) => {
    const server = createServer();
    server.once("error", () => done(false));
    server.listen(port, "127.0.0.1", () => server.close(() => done(true)));
  }),
};

interface Server {
  config: LaunchConfiguration;
  state: PreviewServerState;
  process?: SpawnedServer;
  logs: string[];
}

interface Place {
  root: string;
  servers: Map<string, Server>;
}

export type PreviewOpener = (sessionID: string, url: string) => boolean;

export interface PreviewServiceInit {
  publish: (sessionID: string, state: PreviewState) => void;
  environment: () => Promise<Readonly<Record<string, string>>>;
  seams?: Partial<PreviewSeams>;
  timeouts?: { ready?: number };
}

export class PreviewService {
  private readonly places = new Map<string, Place>();
  private readonly sessions = new Map<string, string>();
  private readonly seams: PreviewSeams;
  private opener: PreviewOpener | undefined;

  constructor(private readonly init: PreviewServiceInit) {
    this.seams = { ...realSeams, ...init.seams };
  }

  track(sessionID: string, cwd: string): void {
    if (this.sessions.has(sessionID)) return;
    const root = gitTopLevel(cwd) ?? cwd;
    this.sessions.set(sessionID, root);
    if (!this.places.has(root)) this.places.set(root, { root, servers: new Map() });
    this.publish(sessionID);
  }

  retain(sessionIDs: ReadonlySet<string>): void {
    for (const sessionID of [...this.sessions.keys()]) {
      if (sessionIDs.has(sessionID)) continue;
      this.sessions.delete(sessionID);
    }
    const used = new Set(this.sessions.values());
    for (const [root, place] of this.places) {
      if (used.has(root)) continue;
      for (const server of place.servers.values()) this.kill(server);
      this.places.delete(root);
    }
  }

  shutdown(): void {
    for (const place of this.places.values()) for (const server of place.servers.values()) this.kill(server);
    this.places.clear();
  }

  state(sessionID: string): PreviewState {
    const place = this.place(sessionID);
    if (place === undefined) return { configurations: [], detected: false, servers: [] };
    const loaded = this.configurations(place.root);
    return {
      configurations: "error" in loaded ? [] : loaded.file.configurations.map((config) => config.name),
      detected: !("error" in loaded) && loaded.detected,
      servers: [...place.servers.values()].map((server) => server.state),
      ...("error" in loaded ? { problem: loaded.error } : {}),
    };
  }

  autoVerify(sessionID: string): boolean {
    const place = this.place(sessionID);
    return place === undefined ? true : this.autoVerifyAt(place.root);
  }

  autoVerifyAt(cwd: string): boolean {
    const loaded = this.configurations(gitTopLevel(cwd) ?? cwd);
    return "error" in loaded || loaded.file.autoVerify !== false;
  }

  async start(sessionID: string, name?: string): Promise<PreviewServerState> {
    const place = this.needPlace(sessionID);
    const loaded = this.configurations(place.root);
    if ("error" in loaded) throw new Error(loaded.error);
    const config = name === undefined ? loaded.file.configurations[0] : loaded.file.configurations.find((candidate) => candidate.name === name);
    if (config === undefined) {
      const names = loaded.file.configurations.map((candidate) => candidate.name).join(", ");
      throw new Error(name === undefined
        ? t("No configuration to start. Add configurations to {LAUNCH_FILE}.", { LAUNCH_FILE })
        : t("No configuration named \"{name}\". Available: {names}", { name, names }));
    }
    const existing = place.servers.get(config.name);
    if (existing !== undefined && (existing.state.status === "running" || existing.state.status === "starting")) return existing.state;
    const live = [...place.servers.values()].filter((server) => server.state.status === "running" || server.state.status === "starting");
    if (live.length >= PREVIEW_SERVER_LIMIT) {
      throw new Error(t("Up to {PREVIEW_SERVER_LIMIT} servers can run in one place. Stop one first.", { PREVIEW_SERVER_LIMIT }));
    }
    if (loaded.detected) writeLaunchFile(place.root, loaded.file);

    const server: Server = { config, state: { name: config.name, status: "starting" }, logs: [] };
    place.servers.set(config.name, server);
    this.publishPlace(place);

    if (config.runtimeExecutable === undefined && config.program === undefined) {
      server.state = { name: config.name, status: "running", ...(config.url !== undefined ? { url: config.url } : {}) };
      this.publishPlace(place);
      return server.state;
    }
    const port = await this.pickPort(config);
    if (port === undefined) {
      server.state = {
        name: config.name, status: "failed",
        error: t("Port {port} is already in use (autoPort: false).", { port: config.port ?? 3000 }),
      };
      this.publishPlace(place);
      return server.state;
    }
    const cwd = config.cwd === undefined ? place.root : resolve(place.root, config.cwd.replaceAll("${workspaceFolder}", place.root));
    const environment = { ...(await this.init.environment()), ...config.env, PORT: String(port) };
    const command = config.runtimeExecutable ?? "node";
    const args = config.runtimeExecutable !== undefined
      ? withPort(config.runtimeArgs ?? [], port)
      : [config.program!, ...(config.args ?? [])];
    try {
      server.process = this.seams.spawn(command, args, { cwd, env: environment });
    } catch (error) {
      server.state = { name: config.name, status: "failed", error: errorMessage(error) };
      this.publishPlace(place);
      return server.state;
    }
    server.process.onOutput((text) => {
      server.logs.push(...text.split("\n").filter((line) => line !== ""));
      if (server.logs.length > LOG_LINES) server.logs.splice(0, server.logs.length - LOG_LINES);
    });
    server.process.onExit((code) => {
      if (server.state.status === "stopped") return;
      const tail = server.logs.slice(-5).join(" / ");
      server.state = { name: config.name, status: "failed", error: t("The server exited (exit code {code}). {tail}", { code: code ?? "?", tail }) };
      server.process = undefined;
      this.publishPlace(place);
    });
    const url = config.url ?? `http://localhost:${port}`;
    const ready = await this.waitForPort(port, server);
    if (server.state.status === "starting") {
      server.state = ready
        ? { name: config.name, status: "running", url, port }
        : {
          name: config.name, status: "failed", port,
          error: t("Port {port} didn't open. {logs}", { port, logs: server.logs.slice(-5).join(" / ") }),
        };
      if (!ready) this.kill(server);
      this.publishPlace(place);
    }
    return server.state;
  }

  stop(sessionID: string, name?: string): PreviewServerState[] {
    const place = this.needPlace(sessionID);
    const targets = name === undefined ? [...place.servers.values()] : [place.servers.get(name)].flatMap((server) => (server === undefined ? [] : [server]));
    for (const server of targets) this.kill(server);
    this.publishPlace(place);
    return targets.map((server) => server.state);
  }

  logs(sessionID: string, name?: string, lines = 100): string {
    const place = this.needPlace(sessionID);
    const server = name === undefined ? [...place.servers.values()].at(-1) : place.servers.get(name);
    if (server === undefined) return "No server has been started here.";
    return server.logs.slice(-lines).join("\n") || "(no output yet)";
  }

  url(sessionID: string, name?: string): string | undefined {
    const place = this.place(sessionID);
    const servers = [...(place?.servers.values() ?? [])].filter((server) => server.state.status === "running");
    return (name === undefined ? servers[0] : servers.find((server) => server.config.name === name))?.state.url;
  }

  setOpener(opener: PreviewOpener | undefined): void {
    this.opener = opener;
  }

  canOpen(): boolean {
    return this.opener !== undefined;
  }

  open(sessionID: string, url: string): boolean {
    return this.opener?.(sessionID, url) ?? false;
  }

  private place(sessionID: string): Place | undefined {
    const root = this.sessions.get(sessionID);
    return root === undefined ? undefined : this.places.get(root);
  }

  private needPlace(sessionID: string): Place {
    const place = this.place(sessionID);
    if (place === undefined) throw new Error(t("Couldn't find the session."));
    return place;
  }

  private publish(sessionID: string): void {
    this.init.publish(sessionID, this.state(sessionID));
  }

  private publishPlace(place: Place): void {
    for (const [sessionID, root] of this.sessions) if (root === place.root) this.publish(sessionID);
  }

  private configurations(root: string): { file: LaunchFile; detected: boolean } | { error: string } {
    const path = join(root, LAUNCH_FILE);
    if (existsSync(path)) {
      let text: string;
      try {
        text = readFileSync(path, "utf8");
      } catch (error) {
        return { error: t("Couldn't read {LAUNCH_FILE}: {error}", { LAUNCH_FILE, error: errorMessage(error) }) };
      }
      const parsed = parseLaunchFile(text);
      return "error" in parsed ? parsed : { file: parsed, detected: false };
    }
    const detected = detectConfiguration(root);
    return { file: { version: "0.0.1", configurations: detected === undefined ? [] : [detected] }, detected: detected !== undefined };
  }

  private async pickPort(config: LaunchConfiguration): Promise<number | undefined> {
    const wanted = config.port ?? 3000;
    if (await this.seams.free(wanted)) return wanted;
    if (config.autoPort === false) return undefined;
    for (let port = wanted + 1; port < wanted + 100; port += 1) if (await this.seams.free(port)) return port;
    return undefined;
  }

  private async waitForPort(port: number, server: Server): Promise<boolean> {
    const deadline = Date.now() + (this.init.timeouts?.ready ?? READY_TIMEOUT_MS);
    while (Date.now() < deadline) {
      if (server.state.status !== "starting") return false;
      if (await this.seams.listening(port)) return true;
      await new Promise((done) => setTimeout(done, 300));
    }
    return false;
  }

  private kill(server: Server): void {
    const process = server.process;
    server.process = undefined;
    server.state = { name: server.state.name, status: "stopped" };
    if (process === undefined) return;
    process.kill("SIGTERM");
    setTimeout(() => process.kill("SIGKILL"), 3_000).unref?.();
  }
}

function gitTopLevel(cwd: string): string | undefined {
  let current = resolve(cwd);
  for (;;) {
    if (existsSync(join(current, ".git"))) return current;
    const parent = dirname(current);
    if (parent === current) return undefined;
    current = parent;
  }
}

export function withPort(args: readonly string[], port: number): string[] {
  const out = [...args];
  for (let index = 0; index < out.length; index += 1) {
    const arg = out[index]!;
    if ((arg === "--port" || arg === "-p") && index + 1 < out.length) out[index + 1] = String(port);
    else if (arg.startsWith("--port=")) out[index] = `--port=${port}`;
  }
  return out;
}

const FRAMEWORK_PORTS: readonly [RegExp, number][] = [
  [/\bvite\b|svelte-kit|@sveltejs\/kit/, 5173],
  [/\bastro\b/, 4321],
  [/\bng serve\b|@angular\/cli/, 4200],
  [/\bgatsby\b/, 8000],
  [/webpack-dev-server|webpack serve|\beleventy\b|@11ty/, 8080],
  [/\bnext\b|\bnuxt\b|react-scripts|\bremix\b/, 3000],
];

export function detectConfiguration(root: string): LaunchConfiguration | undefined {
  let manifest: { scripts?: Record<string, string>; dependencies?: Record<string, string>; devDependencies?: Record<string, string> };
  try {
    manifest = JSON.parse(readFileSync(join(root, "package.json"), "utf8")) as typeof manifest;
  } catch {
    return undefined;
  }
  const scripts = manifest.scripts ?? {};
  const script = ["dev", "start", "serve"].find((name) => typeof scripts[name] === "string");
  if (script === undefined) return undefined;
  const manager = existsSync(join(root, "bun.lock")) || existsSync(join(root, "bun.lockb")) ? "bun"
    : existsSync(join(root, "pnpm-lock.yaml")) ? "pnpm" : existsSync(join(root, "yarn.lock")) ? "yarn" : "npm";
  const haystack = [scripts[script] ?? "", ...Object.keys({ ...manifest.dependencies, ...manifest.devDependencies })].join(" ");
  const port = FRAMEWORK_PORTS.find(([pattern]) => pattern.test(haystack))?.[1] ?? 3000;
  return { name: script, runtimeExecutable: manager, runtimeArgs: ["run", script], port, autoPort: true };
}

function writeLaunchFile(root: string, file: LaunchFile): void {
  const path = join(root, LAUNCH_FILE);
  if (existsSync(path)) return;
  try {
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, `${JSON.stringify({ version: file.version ?? "0.0.1", configurations: file.configurations }, null, 2)}\n`);
  } catch {
  }
}
