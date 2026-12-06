import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import type { ProcessRunning } from "../data/process-runner.ts";
import { shellRecordContext } from "../../../shared/session/turn-context.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { readEditorMode } from "./input-preferences.ts";
import { setSettingsValue, settingsFilePath } from "./settings-files.ts";

const SHELL_TIMEOUT_SECONDS = 120;
const SHELL_OUTPUT_LIMIT = 30_000;

export interface LocalCommandTools {
  home: string;
  runner: ProcessRunning;
  environment(): Promise<Readonly<Record<string, string>>>;
  openTerminal(command: string): Promise<void>;
  resolve?(name: string, environment: Readonly<Record<string, string>>): string | undefined;
}

export interface ShellRun {
  stdout: string;
  stderr: string;
  exitCode: number;
}

export async function runUserShell(tools: LocalCommandTools, command: string, cwd: string): Promise<ShellRun> {
  try {
    const environment = await tools.environment();
    const shell = environment.SHELL ?? "/bin/zsh";
    const result = await tools.runner.run(shell, ["-c", command], { currentDirectory: cwd, environment, timeout: SHELL_TIMEOUT_SECONDS });
    return { stdout: result.stdout, stderr: result.stderr, exitCode: result.exitCode };
  } catch (error) {
    return { stdout: "", stderr: errorMessage(error), exitCode: -1 };
  }
}

function tail(text: string): string {
  return text.length <= SHELL_OUTPUT_LIMIT ? text : `…\n${text.slice(-SHELL_OUTPUT_LIMIT)}`;
}

export function shellContext(command: string, run: ShellRun): string {
  return shellRecordContext({ command, stdout: tail(run.stdout), stderr: tail(run.stderr) });
}

export function toggleVimMode(home: string, cwd: string): boolean {
  const on = readEditorMode(home) !== "vim";
  setSettingsValue(settingsFilePath("userSettings", { home, projectDir: cwd }), "editorMode", on ? "vim" : "normal");
  return on;
}

export function keybindingsFile(home: string): string {
  const path = join(home, ".claude", "keybindings.json");
  if (!existsSync(path)) {
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, `${JSON.stringify({ $schema: "https://www.schemastore.org/claude-code-keybindings.json", bindings: [] }, null, 2)}\n`);
  }
  return path;
}
