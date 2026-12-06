import { spawn, type ChildProcess } from "node:child_process";
import { execFile } from "node:child_process";
import { existsSync } from "node:fs";
import { connect, type Socket } from "node:net";
import { tmpdir } from "node:os";
import type { DaemonEndpoint } from "../../../shared/shell/contract.ts";
import { LineBuffer } from "../../../shared/line-buffer.ts";
import { controlSocketPath, parseControlLine, type ControlMessage, type ControlRequest } from "../../../shared/protocol/server.ts";
import { errorMessage } from "../../../shared/strings.ts";

export interface ServerDownInfo {
  code: number | null;
  signal: NodeJS.Signals | null;
  restarting: boolean;
  reason?: string;
}

export interface ServerLaunch {
  home: string;
  ensure: { command: string; args: string[] };
  helper: string | undefined;
  bundle: string;
  fresh: boolean;
  bundleBuild: string | undefined;
}

export interface ServerConnectionOptions {
  launch: ServerLaunch;
  onUp(endpoint: DaemonEndpoint): void;
  onDown(info: ServerDownInfo): void;
}

const CONNECT_TIMEOUT_MS = 30_000;
const RETRY_MS = 300;
const QUIT_WAIT_MS = 5_000;

export class ServerConnection {
  private socket: Socket | null = null;
  private endpoint: Promise<DaemonEndpoint> | null = null;
  private readonly helpers = new Map<string, ChildProcess>();
  private quitting = false;
  private ensuredOnce = false;
  private requirement: Promise<string | undefined> | undefined;
  private quitReady: (() => void) | undefined;
  private reconnectDelay = 1000;

  constructor(private readonly options: ServerConnectionOptions) {}

  ensure(): Promise<DaemonEndpoint> {
    if (!this.endpoint) {
      this.endpoint = this.attach();
      this.endpoint.then(
        (value) => {
          this.reconnectDelay = 1000;
          this.options.onUp(value);
        },
        (error: unknown) => {
          this.endpoint = null;
          this.options.onDown({ code: null, signal: null, restarting: !this.quitting, reason: errorMessage(error) });
          this.scheduleReconnect();
        },
      );
    }
    return this.endpoint;
  }

  async shutdown(relaunch = false): Promise<void> {
    this.quitting = true;
    const socket = this.socket;
    if (socket && !socket.destroyed) {
      await new Promise<void>((resolve) => {
        const timer = setTimeout(resolve, QUIT_WAIT_MS);
        this.quitReady = () => { clearTimeout(timer); resolve(); };
        this.send({ op: "quitting", relaunch });
      });
    }
    for (const child of this.helpers.values()) child.stdin?.end();
    socket?.end();
  }

  private scheduleReconnect(): void {
    if (this.quitting) return;
    const delay = this.reconnectDelay;
    this.reconnectDelay = Math.min(this.reconnectDelay * 2, 10_000);
    setTimeout(() => { if (!this.quitting) void this.ensure(); }, delay);
  }

  private async attach(): Promise<DaemonEndpoint> {
    const path = controlSocketPath(this.options.launch.home, tmpdir());
    if (this.options.launch.fresh && !this.ensuredOnce) await this.runEnsure(true);
    const deadline = Date.now() + CONNECT_TIMEOUT_MS;
    let ensured = this.ensuredOnce;
    let refusedOnce = false;
    for (;;) {
      const outcome = await this.hello(path).catch((error: Error) => ({ error }));
      if ("welcome" in outcome) {
        await this.followBuild(outcome.welcome);
        return { port: outcome.welcome.port, token: outcome.welcome.token };
      }
      if ("refused" in outcome) {
        if (refusedOnce) throw new Error(outcome.refused);
        refusedOnce = true;
        await this.runEnsure(false);
        continue;
      }
      if (!ensured) {
        ensured = true;
        await this.runEnsure(false);
        continue;
      }
      if (Date.now() > deadline) throw new Error(`서버에 붙지 못했습니다: ${outcome.error.message}`);
      await new Promise((resolve) => setTimeout(resolve, RETRY_MS));
    }
  }

  private async followBuild(welcome: Extract<ControlMessage, { event: "welcome" }>): Promise<void> {
    const wanted = this.options.launch.bundleBuild;
    if (wanted === undefined || welcome.build === wanted) return;
    await this.runEnsure(false).catch(() => {});
    this.send({ op: "restart" });
  }

  private hello(path: string): Promise<{ welcome: Extract<ControlMessage, { event: "welcome" }> } | { refused: string }> {
    return new Promise((resolve, reject) => {
      const socket = connect(path);
      let settled = false;
      const lines = new LineBuffer();
      socket.setEncoding("utf8");
      socket.once("error", (error) => { if (!settled) { settled = true; reject(error); } });
      socket.once("connect", () => socket.write(`${JSON.stringify({ op: "hello" } satisfies ControlRequest)}\n`));
      socket.on("data", (chunk: string) => {
        for (const line of lines.push(chunk)) {
          const message = parseControlLine<ControlMessage>(line);
          if (message === undefined) continue;
          if (!settled) {
            if (message.event === "welcome") {
              settled = true;
              this.adopt(socket);
              resolve({ welcome: message });
              continue;
            }
            if (message.event === "refused") {
              settled = true;
              socket.destroy();
              resolve({ refused: message.reason });
              continue;
            }
          }
          this.receive(message);
        }
      });
      socket.once("close", () => {
        if (!settled) { settled = true; reject(new Error("서버가 답하기 전에 끊었습니다")); }
      });
    });
  }

  private adopt(socket: Socket): void {
    this.socket = socket;
    socket.on("error", () => {});
    socket.once("close", () => {
      if (this.socket !== socket) return;
      this.socket = null;
      this.endpoint = null;
      for (const child of this.helpers.values()) child.stdin?.end();
      this.helpers.clear();
      this.quitReady?.();
      if (this.quitting) return;
      this.options.onDown({ code: null, signal: null, restarting: true });
      this.reconnectDelay = 300;
      this.scheduleReconnect();
    });
  }

  private send(request: ControlRequest): void {
    if (this.socket && !this.socket.destroyed) this.socket.write(`${JSON.stringify(request)}\n`);
  }

  private receive(message: ControlMessage): void {
    switch (message.event) {
      case "quit-ready":
        this.quitReady?.();
        return;
      case "helper.spawn":
        this.spawnHelper(message.id, message.args);
        return;
      case "helper.stdin":
        this.helpers.get(message.id)?.stdin?.write(message.data);
        return;
      case "helper.close":
        this.helpers.get(message.id)?.stdin?.end();
        return;
      default:
        return;
    }
  }

  private spawnHelper(id: string, args: string[]): void {
    const helper = this.options.launch.helper;
    if (helper === undefined || !existsSync(helper)) {
      this.send({ op: "helper.exit", id, code: -1, error: "이 앱에 녹음 헬퍼(meeting-audio)가 없습니다" });
      return;
    }
    const child = spawn(helper, args, { stdio: ["pipe", "pipe", "inherit"] });
    this.helpers.set(id, child);
    child.stdout?.setEncoding("utf8");
    child.stdout?.on("data", (data: string) => this.send({ op: "helper.stdout", id, data }));
    child.once("error", (error) => {
      this.helpers.delete(id);
      this.send({ op: "helper.exit", id, code: -1, error: error.message });
    });
    child.once("close", (code) => {
      if (!this.helpers.has(id)) return;
      this.helpers.delete(id);
      this.send({ op: "helper.exit", id, code: code ?? -1 });
    });
  }

  private ownRequirement(): Promise<string | undefined> {
    this.requirement ??= new Promise((resolve) => {
      execFile("/usr/bin/codesign", ["-d", "-r-", this.options.launch.bundle], (_error, stdout, stderr) => {
        const line = `${stdout}\n${stderr}`.split("\n").find((text) => /designated =>/.test(text));
        resolve(line?.replace(/^.*designated =>\s*/, "").trim() || undefined);
      });
    });
    return this.requirement;
  }

  private async runEnsure(fresh: boolean): Promise<void> {
    this.ensuredOnce = true;
    try {
      const requirement = await this.ownRequirement();
      const { command, args } = this.options.launch.ensure;
      const extra = [...(requirement === undefined ? [] : ["--client-requirement", requirement]), ...(fresh ? ["--fresh"] : [])];
      const output = await new Promise<string>((resolve) => {
        execFile(command, [...args, ...extra], { env: { ...process.env, SOGUEM_HOME: this.options.launch.home } }, (_error, stdout) => resolve(stdout));
      });
      const result = parseControlLine<{ error?: string }>(output.trim().split("\n").at(-1) ?? "");
      if (result?.error !== undefined) throw new Error(result.error);
    } catch (error) {
      this.ensuredOnce = false;
      throw error;
    }
  }
}
