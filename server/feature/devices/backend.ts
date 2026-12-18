import { copyFileSync, renameSync, rmSync } from "node:fs";
import { LineBuffer } from "../../../shared/line-buffer.ts";
import type { DeviceButton, DevicePlatform, DeviceView } from "../../../shared/protocol/devices.ts";
import type { ScreenInput, ScreenNotice } from "../../../shared/devices/screen.ts";

const TOOL_IMAGE_EDGE = 1568;

export interface ScreenSink {
  frame(bytes: Uint8Array, droppable: boolean): void;
  notice(notice: ScreenNotice): void;
  end(error?: string): void;
}

export interface ScreenStream {
  close(): void;
  keyframe?(): void;
}

export interface ToolScreenshot {
  png: Uint8Array;
  width: number;
  height: number;
}

export interface DeviceBackend {
  readonly platform: DevicePlatform;
  readonly scheme: string;
  unavailable(): Promise<string | undefined>;
  environment?(): Record<string, string>;
  list(): Promise<DeviceView[]>;
  watch?(changed: () => void): () => void;
  boot(id: string): Promise<void>;
  shutdown(id: string): Promise<void>;
  buttons(): DeviceButton[];
  screen(id: string, size: { width: number; height: number }, sink: ScreenSink): Promise<ScreenStream>;
  input(id: string, input: ScreenInput): Promise<void>;

  screenshot(id: string): Promise<ToolScreenshot>;
  tap(id: string, x: number, y: number): Promise<void>;
  swipe(id: string, from: { x: number; y: number }, to: { x: number; y: number }, durationMs: number): Promise<void>;
  typeText(id: string, text: string): Promise<void>;
  press(id: string, button: DeviceButton): Promise<void>;
  inspect(id: string): Promise<string>;
  openURL(id: string, url: string): Promise<void>;
  launch(id: string, app: string): Promise<void>;

  capture(id: string): Promise<Uint8Array>;
  record(id: string): Promise<DeviceRecording>;

  close(): void;
}

export interface DeviceRecording {
  stop(output: string): Promise<RecordingResult>;
  readonly ended: Promise<string>;
}

export interface RecordingResult {
  files: string[];
  note?: string;
}

export function moveFile(from: string, to: string): void {
  try {
    renameSync(from, to);
  } catch {
    copyFileSync(from, to);
    rmSync(from, { force: true });
  }
}

export function partPath(output: string, index: number): string {
  if (index === 1) return output;
  const dot = output.lastIndexOf(".");
  return dot < 0 ? `${output}-${index}` : `${output.slice(0, dot)}-${index}${output.slice(dot)}`;
}

export function toolDivisor(width: number, height: number, edge = TOOL_IMAGE_EDGE): number {
  return Math.max(1, Math.ceil(Math.max(width, height) / edge));
}

export interface SpawnedHelper {
  readonly stdout: ReadableStream<Uint8Array>;
  readonly stderr: ReadableStream<Uint8Array>;
  write(text: string): void;
  kill(signal?: NodeJS.Signals): void;
  readonly exited: Promise<number>;
}

export type SpawnHelper = (command: string[], options?: { detached?: boolean; env?: Record<string, string> }) => SpawnedHelper;

export const spawnHelper: SpawnHelper = (command, options = {}) => {
  const child = Bun.spawn(command, {
    stdin: "pipe", stdout: "pipe", stderr: "pipe",
    ...(options.env !== undefined ? { env: options.env } : {}),
  });
  return {
    stdout: child.stdout,
    stderr: child.stderr,
    write: (text) => {
      try {
        child.stdin.write(text);
        void child.stdin.flush();
      } catch {
      }
    },
    kill: (signal) => { child.kill(signal); },
    exited: child.exited,
  };
};

export async function readLines(stream: ReadableStream<Uint8Array>, onLine: (line: string) => void): Promise<void> {
  const lines = new LineBuffer();
  try {
    for await (const chunk of stream) {
      for (const line of lines.push(chunk)) onLine(line);
    }
  } catch {
  }
  const rest = lines.rest();
  if (rest !== "") onLine(rest);
}
