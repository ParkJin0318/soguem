import { chmodSync, mkdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { ShellProcessRunner, succeeded, type ProcessRunning } from "./process-runner.ts";
import { t } from "../../../shared/i18n.ts";

export interface TerminalSeams {
  directory: string;
  runner: ProcessRunning;
  name(): string;
}

const REAL: TerminalSeams = {
  directory: join(tmpdir(), "soguem-terminal"),
  runner: new ShellProcessRunner(),
  name: () => crypto.randomUUID(),
};

export function terminalScript(command: string): string {
  return [
    "#!/bin/zsh",
    `print -r -- '${`$ ${command}`.replaceAll("'", "'\\''")}'`,
    command,
    "code=$?",
    "print",
    t("if [ $code -eq 0 ]; then print \"Done. You can close this window.\"; else print \"Failed (exit code $code).\"; fi"),
    'rm -f -- "$0"',
    "",
  ].join("\n");
}

export async function runInTerminal(command: string, seams: Partial<TerminalSeams> = {}): Promise<void> {
  const { directory, runner, name } = { ...REAL, ...seams };
  mkdirSync(directory, { recursive: true, mode: 0o700 });
  const file = join(directory, `${name()}.command`);
  writeFileSync(file, terminalScript(command), { mode: 0o700 });
  chmodSync(file, 0o700);
  const result = await runner.run("/usr/bin/open", [file], { timeout: 15 });
  if (!succeeded(result)) throw new Error(t("Couldn't open Terminal. {stderr}", { stderr: result.stderr.trim() }));
}
