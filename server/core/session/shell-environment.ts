import { accessSync, constants, realpathSync, statSync } from "node:fs";
import { homedir, userInfo } from "node:os";
import { join } from "node:path";
import { TerminalShellPlanner } from "../engine/terminal/terminal-launch.ts";

export const BASE_ENVIRONMENT: readonly string[] = ["TERM=xterm-256color", "COLORTERM=truecolor"];

const MARKER = "__SOGUEM_SESSION_ENV__";

const SHELL_OWNED_KEYS: ReadonlySet<string> = new Set(["_", "SHLVL", "PWD", "OLDPWD"]);

function passwdShell(): string | undefined {
  try {
    const shell = userInfo().shell;
    return shell === null || shell === "" ? undefined : shell;
  } catch {
    return undefined;
  }
}

export interface ShellPlan {
  shell: string;
  environment: Record<string, string>;
}

export function shellPlan(input: {
  extra?: Readonly<Record<string, string>>;
  inherited?: Readonly<Record<string, string | undefined>>;
  home?: string;
  passwdShell?: string | undefined;
} = {}): ShellPlan {
  const inherited = input.inherited ?? process.env;
  const shell = TerminalShellPlanner.loginShell(
    Object.hasOwn(input, "passwdShell") ? input.passwdShell : passwdShell(), inherited.SHELL);
  const entries = TerminalShellPlanner.environment({
    base: BASE_ENVIRONMENT, inherited, home: input.home ?? homedir(), shell,
    ...(input.extra !== undefined ? { extra: input.extra } : {}),
  });
  const environment: Record<string, string> = {};
  for (const entry of entries) {
    const eq = entry.indexOf("=");
    if (eq < 0) continue;
    environment[entry.slice(0, eq)] = entry.slice(eq + 1);
  }
  return { shell, environment };
}

export function parseEnvironmentDump(stdout: string): Record<string, string> | undefined {
  const at = stdout.lastIndexOf(MARKER);
  if (at === -1) return undefined;
  const environment: Record<string, string> = {};
  for (const entry of stdout.slice(at + MARKER.length).split("\0")) {
    const eq = entry.indexOf("=");
    if (eq <= 0) continue;
    const key = entry.slice(0, eq);
    if (SHELL_OWNED_KEYS.has(key)) continue;
    environment[key] = entry.slice(eq + 1);
  }
  return Object.keys(environment).length === 0 ? undefined : environment;
}

export type ShellRunner = (shell: string, args: string[], env: Record<string, string>, cwd: string) => Promise<string | undefined>;

const CAPTURE_TIMEOUT_MS = 8_000;

const spawnShellRunner: ShellRunner = async (shell, args, env, cwd) => {
  try {
    const child = Bun.spawn([shell, ...args], { cwd, env, stdin: "ignore", stdout: "pipe", stderr: "ignore" });
    const timer = setTimeout(() => child.kill(), CAPTURE_TIMEOUT_MS);
    try {
      const [stdout] = await Promise.all([new Response(child.stdout).text(), child.exited]);
      return stdout;
    } finally {
      clearTimeout(timer);
    }
  } catch {
    return undefined;
  }
};

export class SessionShellContext {
  private cached: Promise<Record<string, string>> | undefined;

  constructor(
    private readonly runner: ShellRunner = spawnShellRunner,
    private readonly plan: () => ShellPlan = () => shellPlan(),
    private readonly home: string = homedir(),
  ) {}

  environment(): Promise<Record<string, string>> {
    this.cached ??= this.capture();
    return this.cached;
  }

  invalidate(): void {
    this.cached = undefined;
  }

  private async capture(): Promise<Record<string, string>> {
    const { shell, environment } = this.plan();
    const stdout = await this.runner(shell, ["-l", "-i", "-c", `printf '%s' '${MARKER}'; /usr/bin/env -0`], environment, this.home);
    const captured = stdout === undefined ? undefined : parseEnvironmentDump(stdout);
    return captured ?? environment;
  }
}

export function resolveExecutable(name: string, path: string | undefined): string | undefined {
  const usable = (candidate: string): string | undefined => {
    try {
      accessSync(candidate, constants.X_OK);
      if (!statSync(candidate).isFile()) return undefined;
      return realpathSync(candidate);
    } catch {
      return undefined;
    }
  };
  if (name === "") return undefined;
  if (name.includes("/")) return name.startsWith("/") ? usable(name) ?? name : undefined;
  for (const directory of (path ?? "").split(":")) {
    if (directory === "") continue;
    const found = usable(join(directory, name));
    if (found !== undefined) return found;
  }
  return undefined;
}
