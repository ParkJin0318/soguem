import { failureReason, type ProcessRunning } from "../../core/data/process-runner.ts";
import { t } from "../../../shared/i18n.ts";

export interface BrowserEnvelope {
  success: boolean;
  data?: unknown;
  error?: string;
  code?: string;
}

export interface BrowserRunning {
  run(args: readonly string[], options?: { timeout?: number }): Promise<BrowserEnvelope>;
}

export class BrowserUnavailable extends Error {
  constructor(message = t("The built-in browser (agent-browser) isn't installed. Install it from the setup status in Settings.")) {
    super(message);
    this.name = "BrowserUnavailable";
  }
}

export function browserArgs(command: readonly string[], flags: readonly string[] = [], positionals: readonly string[] = []): string[] {
  return [...command, ...flags, ...(positionals.length > 0 ? ["--", ...positionals] : [])];
}

export interface BrowserCliInit {
  binary(): string | undefined;
  chrome(): string | undefined;
  home: string;
  cwd: string;
  socketDirectory: string;
  runner: ProcessRunning;
}

const DEFAULT_TIMEOUT = 60;

export class BrowserCli implements BrowserRunning {
  constructor(private readonly init: BrowserCliInit) {}

  async run(args: readonly string[], options: { timeout?: number } = {}): Promise<BrowserEnvelope> {
    const binary = this.init.binary();
    if (binary === undefined) throw new BrowserUnavailable();
    const chrome = this.init.chrome();
    if (chrome === undefined) throw new BrowserUnavailable(t("Chrome for Testing isn't installed. Install the built-in browser from the setup status in Settings."));
    const result = await this.init.runner.run(binary, ["--json", ...args], {
      currentDirectory: this.init.cwd,
      environment: {
        HOME: this.init.home,
        AGENT_BROWSER_SOCKET_DIR: this.init.socketDirectory,
        AGENT_BROWSER_EXECUTABLE_PATH: chrome,
        AGENT_BROWSER_NO_VERSION_CHECK: "1",
        AGENT_BROWSER_STREAM_QUALITY: "70",
        AGENT_BROWSER_MAX_OUTPUT: "60000",
      },
      timeout: options.timeout ?? DEFAULT_TIMEOUT,
    });
    return parseEnvelope(result.stdout) ?? fail(args, failureReason(result));
  }
}

function fail(args: readonly string[], reason: string): never {
  throw new Error(`agent-browser ${args.find((arg) => !arg.startsWith("-")) ?? ""}: ${reason}`);
}

export function parseEnvelope(stdout: string): BrowserEnvelope | undefined {
  const lines = stdout.trim().split("\n").reverse();
  for (const line of lines) {
    const text = line.trim();
    if (!text.startsWith("{")) continue;
    let value: unknown;
    try {
      value = JSON.parse(text);
    } catch {
      continue;
    }
    if (typeof value !== "object" || value === null) continue;
    const { success, data, error, code } = value as { success?: unknown; data?: unknown; error?: unknown; code?: unknown };
    if (typeof success !== "boolean") continue;
    return {
      success,
      ...(data !== undefined && data !== null ? { data } : {}),
      ...(typeof error === "string" && error !== "" ? { error } : {}),
      ...(typeof code === "string" ? { code } : {}),
    };
  }
  return undefined;
}

export function field<T>(envelope: BrowserEnvelope, name: string, guard: (value: unknown) => value is T): T | undefined {
  const data = envelope.data;
  if (typeof data !== "object" || data === null) return undefined;
  const value = (data as Record<string, unknown>)[name];
  return guard(value) ? value : undefined;
}

export const isString = (value: unknown): value is string => typeof value === "string";
export const isNumber = (value: unknown): value is number => typeof value === "number" && Number.isFinite(value);
