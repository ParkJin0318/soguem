import { failureReason, type ProcessRunning } from "../../core/data/process-runner.ts";
import { t } from "../../../shared/i18n.ts";
import { permissionHolder, withPermissionHints } from "./permissions.ts";

export interface DesktopError {
  code: string;
  message: string;
  suggestion?: string;
  details?: unknown;
  disposition?: { delivery?: string; retry?: string };
  [key: string]: unknown;
}

export type DesktopEnvelope =
  | { ok: true; command: string; data: unknown }
  | { ok: false; command: string; error: DesktopError };

export interface DesktopRunning {
  run(args: readonly string[], options?: { timeout?: number }): Promise<DesktopEnvelope>;
}

export class DesktopUnavailable extends Error {
  constructor(message?: string) {
    super(message ?? t("agent-desktop is missing. Install it from the setup status in Settings."));
    this.name = "DesktopUnavailable";
  }
}

type OptionValue = string | number | boolean | readonly string[] | undefined;

export function desktopArgs(command: readonly string[], options: Readonly<Record<string, OptionValue>> = {}, positionals: readonly string[] = []): string[] {
  const args = [...command];
  for (const [name, value] of Object.entries(options)) {
    if (value === undefined || value === false) continue;
    const flag = `--${name.replaceAll("_", "-")}`;
    if (value === true) args.push(flag);
    else if (typeof value === "string" || typeof value === "number") args.push(`${flag}=${value}`);
    else for (const item of value) args.push(`${flag}=${item}`);
  }
  if (positionals.length > 0) args.push("--", ...positionals);
  return args;
}

export interface DesktopCliInit {
  binary(): string | undefined;
  home: string;
  runner: ProcessRunning;
}

const DEFAULT_TIMEOUT = 60;

export class DesktopCli implements DesktopRunning {
  constructor(private readonly init: DesktopCliInit) {}

  async run(args: readonly string[], options: { timeout?: number } = {}): Promise<DesktopEnvelope> {
    const binary = this.init.binary();
    if (binary === undefined) throw new DesktopUnavailable();
    const result = await this.init.runner.run(binary, [...args], {
      environment: { AGENT_DESKTOP_HOME: this.init.home },
      timeout: options.timeout ?? DEFAULT_TIMEOUT,
    });
    return withPermissionHints(parseEnvelope(result.stdout) ?? fail(args, failureReason(result)), permissionHolder());
  }
}

function fail(args: readonly string[], reason: string): never {
  throw new Error(`agent-desktop ${args.find((arg) => !arg.startsWith("-")) ?? ""}: ${reason}`);
}

export function parseEnvelope(stdout: string): DesktopEnvelope | undefined {
  let value: unknown;
  try {
    value = JSON.parse(stdout);
  } catch {
    return undefined;
  }
  if (typeof value !== "object" || value === null) return undefined;
  const { ok, command, data, error } = value as { ok?: unknown; command?: unknown; data?: unknown; error?: unknown };
  const name = typeof command === "string" ? command : "";
  if (ok === true) return { ok: true, command: name, data };
  if (ok === false && typeof error === "object" && error !== null && typeof (error as DesktopError).code === "string") {
    return { ok: false, command: name, error: error as DesktopError };
  }
  return undefined;
}
