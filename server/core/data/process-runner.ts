import { accessSync, constants as fsConstants, statSync } from "node:fs";
import { constants as osConstants, homedir } from "node:os";
import { describeError, splitLines } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";

export interface ProcessResult {
  readonly exitCode: number;
  readonly stdout: string;
  readonly stderr: string;
  readonly stdoutBytes?: Uint8Array;
}

export function succeeded(result: ProcessResult): boolean {
  return result.exitCode === 0;
}

const FAILURE_REASON_LIMIT = 300;

export function failureReason(result: ProcessResult): string {
  const last = (text: string) => splitLines(text, true).map((line) => line.trim()).filter((line) => line !== "").at(-1);
  const line = last(result.stderr) ?? last(result.stdout) ?? t("Exit code {exitCode}", { exitCode: result.exitCode });
  return line.length > FAILURE_REASON_LIMIT ? `${line.slice(0, FAILURE_REASON_LIMIT)}…` : line;
}

export interface ProcessRunOptions {
  readonly currentDirectory?: string;
  readonly environment?: Readonly<Record<string, string>>;
  readonly timeout?: number;
  readonly binary?: boolean;
}

const DEFAULT_PROCESS_TIMEOUT = 1800;

export interface ProcessRunning {
  run(executable: string, args: string[], options?: ProcessRunOptions): Promise<ProcessResult>;
}

export class ProcessError extends Error {
  readonly detail: string;

  constructor(readonly kind: "launchFailed" | "timedOut", message: string, detail: string = message) {
    super(message);
    this.name = "ProcessError";
    this.detail = detail;
  }

  static launchFailed(detail: string): ProcessError {
    return new ProcessError("launchFailed", `launchFailed("${detail}")`, detail);
  }

  static timedOut(executable: string): ProcessError {
    return new ProcessError("timedOut", `timedOut("${executable}")`, executable);
  }
}

export interface CancellableProcessRunning extends ProcessRunning {
  runStreaming(
    executable: string, args: string[], options: ProcessRunOptions,
    onLine: (line: string) => void, onLaunch?: (cancel: () => void) => void,
  ): Promise<ProcessResult>;
}

function decodeStrict(bytes: Uint8Array): string | undefined {
  try {
    return new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(bytes);
  } catch {
    return undefined;
  }
}

function concat(chunks: readonly Uint8Array[]): Uint8Array {
  const joined = new Uint8Array(chunks.reduce((total, chunk) => total + chunk.length, 0));
  let offset = 0;
  for (const chunk of chunks) {
    joined.set(chunk, offset);
    offset += chunk.length;
  }
  return joined;
}

async function drain(stream: ReadableStream<Uint8Array>, onChunk: (chunk: Uint8Array) => void): Promise<void> {
  const reader = stream.getReader();
  for (;;) {
    const { done, value } = await reader.read();
    if (done) return;
    onChunk(value);
  }
}

export function userToolPath(path: string = process.env.PATH ?? ""): string {
  const prepend = [`${homedir()}/.local/bin`, "/opt/homebrew/bin", "/usr/local/bin"].filter((dir) => !path.includes(dir));
  return prepend.length > 0 ? [...prepend, path].join(":") : path;
}

export function isExecutableFile(path: string): boolean {
  try {
    accessSync(path, fsConstants.X_OK);
    return statSync(path).isFile();
  } catch {
    return false;
  }
}

export class ShellProcessRunner implements CancellableProcessRunning {
  run(executable: string, args: string[], options: ProcessRunOptions = {}): Promise<ProcessResult> {
    return this.runStreaming(executable, args, options, () => {});
  }

  async runStreaming(
    executable: string, args: string[], options: ProcessRunOptions,
    onLine: (line: string) => void, onLaunch: (cancel: () => void) => void = () => {},
  ): Promise<ProcessResult> {
    const command = executable.startsWith("/") ? [executable, ...args] : ["/usr/bin/env", executable, ...args];

    const env: Record<string, string> = {};
    for (const [key, value] of Object.entries(process.env)) if (value !== undefined) env[key] = value;
    Object.assign(env, options.environment ?? {});
    env.PATH = userToolPath(env.PATH);

    let child: Bun.Subprocess<"ignore", "pipe", "pipe">;
    try {
      child = Bun.spawn(command, {
        ...(options.currentDirectory === undefined ? {} : { cwd: options.currentDirectory }),
        env,
        stdin: "ignore",
        stdout: "pipe",
        stderr: "pipe",
      });
    } catch (error) {
      throw ProcessError.launchFailed(`${executable}: ${describeError(error)}`);
    }
    onLaunch(() => child.kill("SIGTERM"));

    const readOut = (async (): Promise<Uint8Array> => {
      const chunks: Uint8Array[] = [];
      let pending: Uint8Array = new Uint8Array(0);
      const emit = (bytes: Uint8Array) => {
        const line = decodeStrict(bytes);
        if (line !== undefined && line !== "") onLine(line);
      };
      await drain(child.stdout, (chunk) => {
        chunks.push(chunk);
        pending = concat([pending, chunk]);
        for (let newline = pending.indexOf(0x0a); newline >= 0; newline = pending.indexOf(0x0a)) {
          emit(pending.subarray(0, newline));
          pending = pending.subarray(newline + 1);
        }
      });
      if (pending.length > 0) emit(pending);
      return concat(chunks);
    })();
    const readErr = (async (): Promise<Uint8Array> => {
      const chunks: Uint8Array[] = [];
      await drain(child.stderr, (chunk) => chunks.push(chunk));
      return concat(chunks);
    })();
    readOut.catch(() => {});
    readErr.catch(() => {});

    let timer: ReturnType<typeof setTimeout> | undefined;
    const timedOut = new Promise<"timeout">((resolve) => {
      timer = setTimeout(() => resolve("timeout"), (options.timeout ?? DEFAULT_PROCESS_TIMEOUT) * 1000);
    });
    const outcome = await Promise.race([child.exited, timedOut]);
    clearTimeout(timer);
    if (outcome === "timeout") {
      child.kill("SIGTERM");
      throw ProcessError.timedOut(executable);
    }

    const [out, err] = await Promise.all([readOut, readErr]);
    return {
      exitCode: child.exitCode ?? signalNumber(child.signalCode),
      stdout: decodeStrict(out) ?? "",
      stderr: decodeStrict(err) ?? "",
      ...(options.binary === true ? { stdoutBytes: out } : {}),
    };
  }
}

function signalNumber(signal: NodeJS.Signals | number | null): number {
  if (signal === null) return 1;
  if (typeof signal === "number") return signal;
  return osConstants.signals[signal] ?? 1;
}
