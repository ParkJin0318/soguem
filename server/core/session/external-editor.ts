import { mkdtempSync, readFileSync, rmSync, watch, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import type { ProcessRunning } from "../data/process-runner.ts";
import { shellQuote } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";

const GUI_WAIT_FLAGS: Readonly<Record<string, string>> = {
  code: "-w", "code-insiders": "-w", cursor: "-w", windsurf: "-w", subl: "--wait", zed: "--wait", mate: "-w",
};

const WATCH_LIMIT_MS = 30 * 60 * 1000;

export interface ExternalEditorTools {
  runner: ProcessRunning;
  environment: Readonly<Record<string, string>>;
  resolve(name: string): string | undefined;
  openTerminal(command: string): Promise<void>;
}

export function chooseEditor(environment: Readonly<Record<string, string>>, resolve: (name: string) => string | undefined): { command: string; gui: boolean } | undefined {
  for (const value of [environment.VISUAL, environment.EDITOR]) {
    if (value === undefined || value.trim() === "") continue;
    const program = basename(value.trim().split(/\s+/)[0]!);
    const flag = GUI_WAIT_FLAGS[program];
    const command = flag !== undefined && !value.includes(flag) ? `${value.trim()} ${flag}` : value.trim();
    return { command, gui: flag !== undefined };
  }
  for (const name of ["code", "vi", "nano"]) {
    const path = resolve(name);
    if (path === undefined) continue;
    const flag = GUI_WAIT_FLAGS[name];
    return { command: flag === undefined ? shellQuote(path) : `${shellQuote(path)} ${flag}`, gui: flag !== undefined };
  }
  return undefined;
}

export async function editExternally(text: string, tools: ExternalEditorTools, onText: (text: string) => void): Promise<void> {
  const editor = chooseEditor(tools.environment, tools.resolve);
  if (editor === undefined) {
    throw new Error(t("Couldn't find an editor. Set $EDITOR or install code, vi or nano."));
  }
  const directory = mkdtempSync(join(tmpdir(), "soguem-prompt-"));
  const file = join(directory, "prompt.md");
  writeFileSync(file, text);
  const read = (): string | undefined => {
    try {
      return readFileSync(file, "utf8").replace(/\n$/, "");
    } catch {
      return undefined;
    }
  };
  if (editor.gui) {
    try {
      await tools.runner.run("/bin/sh", ["-c", `${editor.command} "$0"`, file], { environment: tools.environment, timeout: WATCH_LIMIT_MS / 1000 });
      const edited = read();
      if (edited !== undefined) onText(edited);
    } finally {
      rmSync(directory, { recursive: true, force: true });
    }
    return;
  }
  let last = text;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const watcher = watch(directory, () => {
    if (timer !== undefined) clearTimeout(timer);
    timer = setTimeout(() => {
      const edited = read();
      if (edited === undefined || edited === last) return;
      last = edited;
      onText(edited);
    }, 150);
  });
  setTimeout(() => {
    watcher.close();
    rmSync(directory, { recursive: true, force: true });
  }, WATCH_LIMIT_MS).unref?.();
  await tools.openTerminal(`${editor.command} ${shellQuote(file)}`);
}

