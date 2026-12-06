/// <reference path="./resources/text-assets.d.ts" />
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { spawn } from "node:child_process";
import { WtError } from "../../../../../shared/protocol/cli-errors.ts";
import { progress } from "../core/call.ts";
import { Lane } from "../core/lane.ts";
import { cacheDir } from "../../../../../tools/src/core/paths.ts";
import { userToolPath } from "../../process-runner.ts";
import docExtract from "./resources/doc_extract.py" with { type: "text" };
import docExtractLock from "./resources/doc_extract.py.lock" with { type: "text" };
import mlxServer from "./resources/mlx_vlm_server.py" with { type: "text" };
import mlxServerLock from "./resources/mlx_vlm_server.py.lock" with { type: "text" };
import transcribe from "./resources/transcribe.py" with { type: "text" };
import transcribeLock from "./resources/transcribe.py.lock" with { type: "text" };
import ingestHelper from "./resources/ingest_helper.py" with { type: "text" };
import ingestHelperLock from "./resources/ingest_helper.py.lock" with { type: "text" };

const SCRIPTS = {
  doc_extract: [docExtract, docExtractLock],
  mlx_vlm_server: [mlxServer, mlxServerLock],
  transcribe: [transcribe, transcribeLock],
  ingest_helper: [ingestHelper, ingestHelperLock],
} as const;

export type PythonTool = keyof typeof SCRIPTS;

let scriptsDigest: string | undefined;

export function toolsFolderPath(): string {
  if (scriptsDigest === undefined) {
    const hash = createHash("sha256");
    for (const [text, lock] of Object.values(SCRIPTS)) hash.update(text).update("\0").update(lock).update("\0");
    scriptsDigest = hash.digest("hex").slice(0, 12);
  }
  return join(cacheDir(), "wiki-tools", scriptsDigest);
}

export function toolsFolder(): string {
  const folder = toolsFolderPath();
  if (!existsSync(join(folder, ".ready"))) {
    mkdirSync(folder, { recursive: true });
    for (const [name, [text, lock]] of Object.entries(SCRIPTS)) {
      writeFileSync(join(folder, `${name}.py`), text, { mode: 0o755 });
      writeFileSync(join(folder, `${name}.py.lock`), lock);
    }
    writeFileSync(join(folder, ".ready"), "");
  }
  return folder;
}

export function logsFolder(): string {
  const folder = join(cacheDir(), "wiki-tools", "logs");
  mkdirSync(folder, { recursive: true });
  return folder;
}

export function uvPath(): string {
  const given = process.env.UV;
  if (given) return given;
  const path = Bun.which("uv", { PATH: userToolPath() }) ?? "";
  if (path === "") throw new WtError("uv 가 없습니다 — 파이썬 도구의 환경을 만들 수 없습니다.", { hint: "brew install uv" });
  return path;
}

export function toolCommand(tool: PythonTool, args: readonly string[]): string[] {
  return [uvPath(), "run", "--quiet", "--system-certs", "--script", "--locked", join(toolsFolder(), `${tool}.py`), ...args];
}

function environment(): NodeJS.ProcessEnv {
  return { ...process.env, PATH: userToolPath(process.env.PATH), SOGUEM_WIKI_LOGS: logsFolder() };
}

export interface ToolRunOptions {
  cwd?: string;
  signal?: AbortSignal;
}

export async function runTool(tool: PythonTool, args: readonly string[], options: ToolRunOptions = {}): Promise<string> {
  let stdout = "";
  let stderr = "";
  const lines = lineSplitter(progress);
  let code: number | null;
  let failure: unknown;
  try {
    code = await streamTool(tool, args, {
      stdout: (text) => { stdout += text; },
      stderr: (text) => { stderr += text; lines.write(text); },
    }, options);
  } catch (error) {
    code = null;
    failure = error;
  }
  lines.flush();
  if (code !== 0) {
    const tail = (stderr || stdout || String(failure ?? "")).trim().split("\n").slice(-5).join("\n  ");
    throw new WtError(`${tool} 실패 (exit ${code ?? "?"}):\n  ${tail}`);
  }
  return stdout;
}

const MODEL_LANE = new Lane("추출·전사(모델을 띄우는 도구)");
const MODEL_TOOLS: ReadonlySet<PythonTool> = new Set(["doc_extract", "transcribe"]);

export function streamTool(
  tool: PythonTool, args: readonly string[], write: { stdout(text: string): void; stderr(text: string): void }, options: ToolRunOptions = {},
): Promise<number> {
  const start = (): Promise<number> => spawnTool(tool, args, write, options);
  return MODEL_TOOLS.has(tool) ? MODEL_LANE.run(start, options.signal) : start();
}

function spawnTool(
  tool: PythonTool, args: readonly string[], write: { stdout(text: string): void; stderr(text: string): void }, options: ToolRunOptions,
): Promise<number> {
  const [command, ...rest] = toolCommand(tool, args);
  return new Promise((resolve, reject) => {
    if (options.signal?.aborted === true) {
      reject(new WtError(`${tool} 를 띄우기 전에 끊겼습니다.`));
      return;
    }
    const child = spawn(command!, rest, { env: environment(), stdio: ["ignore", "pipe", "pipe"], ...(options.cwd !== undefined ? { cwd: options.cwd } : {}) });
    const stop = (): void => { child.kill("SIGTERM"); };
    options.signal?.addEventListener("abort", stop, { once: true });
    child.stdout.setEncoding("utf8").on("data", (chunk: string) => write.stdout(chunk));
    child.stderr.setEncoding("utf8").on("data", (chunk: string) => write.stderr(chunk));
    child.on("error", (error) => {
      options.signal?.removeEventListener("abort", stop);
      reject(error);
    });
    child.on("close", (code) => {
      options.signal?.removeEventListener("abort", stop);
      resolve(code ?? 1);
    });
  });
}

export function lineSplitter(emit: (line: string) => void): { write(text: string): void; flush(): void } {
  let pending = "";
  return {
    write(text) {
      pending += text;
      const parts = pending.split(/\r\n|\r|\n/);
      pending = parts.pop() ?? "";
      for (const part of parts) if (part.trim() !== "") emit(part);
    },
    flush() {
      if (pending.trim() !== "") emit(pending);
      pending = "";
    },
  };
}
