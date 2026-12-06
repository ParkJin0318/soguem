import { existsSync } from "node:fs";
import { join } from "node:path";
import { failureReason, userToolPath, type ProcessRunning } from "../../core/data/process-runner.ts";
import { shellQuote } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";
import { readLines, type SpawnHelper, type SpawnedHelper } from "./backend.ts";

const SHELL_TIMEOUT_MS = 15_000;
const INSPECT_PATH = "/data/local/tmp/soguem-ui.xml";

export function findAdb(sdk: string | undefined): string | undefined {
  const bundled = sdk === undefined ? undefined : join(sdk, "platform-tools", "adb");
  if (bundled !== undefined && existsSync(bundled)) return bundled;
  return Bun.which("adb", { PATH: userToolPath() }) ?? undefined;
}

export interface AdbDeviceLine {
  serial: string;
  state: string;
  props: Record<string, string>;
}

export function parseAdbDevices(text: string): AdbDeviceLine[] {
  const lines: AdbDeviceLine[] = [];
  for (const line of text.split("\n")) {
    const trimmed = line.trim();
    if (trimmed === "" || trimmed.startsWith("*") || trimmed.startsWith("List of devices")) continue;
    const tokens = trimmed.split(/\s+/);
    if (tokens.length < 2) continue;
    const props: Record<string, string> = {};
    for (const token of tokens.slice(2)) {
      const pair = /^([a-z_]+):(.+)$/.exec(token);
      if (pair !== null) props[pair[1]!] = pair[2]!;
    }
    lines.push({ serial: tokens[0]!, state: tokens[1] === "no" ? "no permissions" : tokens[1]!, props });
  }
  return lines;
}

export function parseGetprop(text: string): Map<string, string> {
  const values = new Map<string, string>();
  for (const match of text.matchAll(/^\[([^\]]+)\]: \[([^\]]*)\]/gm)) values.set(match[1]!, match[2]!);
  return values;
}

export interface DisplayGeometry {
  width: number;
  height: number;
  rotation: number;
}

export function parseDisplayInfo(text: string): DisplayGeometry | undefined {
  const real = /real (\d+) x (\d+)/.exec(text);
  if (real !== null) {
    const rotation = Number(/\brotation (\d)/.exec(text)?.[1] ?? 0);
    return { width: Number(real[1]), height: Number(real[2]), rotation };
  }
  const size = /Override size: (\d+)x(\d+)/.exec(text) ?? /Physical size: (\d+)x(\d+)/.exec(text);
  return size === null ? undefined : { width: Number(size[1]), height: Number(size[2]), rotation: 0 };
}

export const UNLIMITED_SCREENRECORD = /Set to 0\s+to remove the time limit/i;

export async function screenrecordUnlimited(runner: ProcessRunning, adb: string, serial: string): Promise<boolean> {
  const result = await runner.run(adb, ["-s", serial, "shell", "screenrecord --help 2>&1"], { timeout: 15 }).catch(() => undefined);
  return result !== undefined && UNLIMITED_SCREENRECORD.test(`${result.stdout}\n${result.stderr}`);
}

export const DISPLAY_COMMAND = "dumpsys display 2>/dev/null | grep -m1 mOverrideDisplayInfo || wm size";

export function pngSize(bytes: Uint8Array): { width: number; height: number } | undefined {
  const signature = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
  if (bytes.length < 24 || signature.some((value, index) => bytes[index] !== value)) return undefined;
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  return { width: view.getUint32(16), height: view.getUint32(20) };
}

export async function adbShellOnce(runner: ProcessRunning, adb: string, serial: string, command: string, timeout = 60): Promise<string> {
  const result = await runner.run(adb, ["-s", serial, "shell", command], { timeout });
  if (result.exitCode !== 0 || /Error:|Exception/.test(result.stdout)) throw new Error(`adb shell: ${failureReason(result)}`);
  return result.stdout;
}

export async function adbHierarchy(runner: ProcessRunning, adb: string, serial: string): Promise<string> {
  const dumped = await runner.run(adb, ["-s", serial, "shell", "uiautomator", "dump", INSPECT_PATH], { timeout: 60 });
  if (dumped.exitCode !== 0) throw new Error(t("Couldn't read the screen's elements: {dumped}", { dumped: failureReason(dumped) }));
  const read = await runner.run(adb, ["-s", serial, "exec-out", "cat", INSPECT_PATH], { timeout: 30 });
  if (read.exitCode !== 0) throw new Error(t("Couldn't read the screen's elements: {read}", { read: failureReason(read) }));
  return read.stdout;
}

export async function adbScreencap(runner: ProcessRunning, adb: string, serial: string): Promise<Uint8Array> {
  const result = await runner.run(adb, ["-s", serial, "exec-out", "screencap", "-p"], { timeout: 30, binary: true });
  const png = result.stdoutBytes;
  if (result.exitCode !== 0 || png === undefined || pngSize(png) === undefined) throw new Error(t("Couldn't take a screenshot: {result}", { result: failureReason(result) }));
  return png;
}

export function openURLCommand(url: string): string {
  return `am start -a android.intent.action.VIEW -d ${shellQuote(url)}`;
}

export function launchCommand(app: string): string {
  if (!/^[\w.]+(\/[\w.$]+)?$/.test(app)) throw new Error(t("Not a package name: {app}", { app }));
  return app.includes("/") ? `am start -n ${app}` : `monkey -p ${app} -c android.intent.category.LAUNCHER 1`;
}

interface Waiter {
  id: number;
  lines: string[];
  resolve(value: { code: number; output: string }): void;
  reject(error: Error): void;
  timer: ReturnType<typeof setTimeout>;
}

export class AdbShell {
  private helper: SpawnedHelper | undefined;
  private readonly waiters: Waiter[] = [];
  private counter = 0;
  private readonly mark = `__soguem_${Math.random().toString(36).slice(2, 10)}`;
  private lastError = "";

  constructor(private readonly spawn: SpawnHelper, private readonly command: () => string[]) {}

  run(command: string, timeoutMs = SHELL_TIMEOUT_MS): Promise<{ code: number; output: string }> {
    const helper = this.ensure();
    const id = (this.counter += 1);
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.reset(new Error(t("adb shell didn't respond: {command}", { command: command.slice(0, 80) })));
      }, timeoutMs);
      this.waiters.push({ id, lines: [], resolve, reject, timer });
      helper.write(`${command} 2>&1; echo "${this.mark} ${id} $?"\n`);
    });
  }

  async check(command: string, timeoutMs?: number): Promise<string> {
    const { code, output } = await this.run(command, timeoutMs);
    if (code !== 0 || /^Error:|Exception/m.test(output)) throw new Error(`adb shell: ${output.trim().split("\n").at(-1) ?? t("exit code {code}", { code })}`);
    return output;
  }

  close(): void {
    this.reset(new Error(t("Closed the adb shell")));
  }

  private ensure(): SpawnedHelper {
    if (this.helper !== undefined) return this.helper;
    const helper = this.spawn(this.command());
    this.helper = helper;
    const pattern = new RegExp(`${this.mark} (\\d+) (\\d+)$`);
    void readLines(helper.stdout, (line) => {
      if (this.helper !== helper) return;
      const match = pattern.exec(line);
      const head = this.waiters[0];
      if (match === null) {
        head?.lines.push(line);
        return;
      }
      const before = line.slice(0, match.index);
      if (before !== "") head?.lines.push(before);
      if (head === undefined || head.id !== Number(match[1])) return;
      this.waiters.shift();
      clearTimeout(head.timer);
      head.resolve({ code: Number(match[2]), output: head.lines.join("\n") });
    });
    void readLines(helper.stderr, (line) => {
      if (line.trim() !== "") this.lastError = line.trim();
    });
    void helper.exited.then(() => {
      if (this.helper !== helper) return;
      this.helper = undefined;
      const reason = this.lastError === "" ? t("The adb shell ended") : t("The adb shell ended: {lastError}", { lastError: this.lastError });
      for (const waiter of this.waiters.splice(0)) {
        clearTimeout(waiter.timer);
        waiter.reject(new Error(reason));
      }
    });
    return helper;
  }

  private reset(error: Error): void {
    const helper = this.helper;
    this.helper = undefined;
    for (const waiter of this.waiters.splice(0)) {
      clearTimeout(waiter.timer);
      waiter.reject(error);
    }
    helper?.kill();
  }
}
