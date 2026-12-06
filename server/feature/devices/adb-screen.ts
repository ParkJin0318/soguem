import { ScreenTag, screenFrame } from "../../../shared/devices/screen.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";
import { readLines, type ScreenSink, type ScreenStream, type SpawnHelper, type SpawnedHelper } from "./backend.ts";
import { AnnexBReader } from "./h264.ts";

export const SCREENRECORD_LIMIT_SECONDS = 180;
const STREAM_BIT_RATE = 8_000_000;
const MAX_EDGE = 1920;
const FAILED_START_MS = 5_000;

export interface AdbScreenTiming {
  handoverMs: number;
  pollMs: number;
  idleMs: number;
  captureMs: number;
}

const DEFAULT_TIMING: AdbScreenTiming = { handoverMs: (SCREENRECORD_LIMIT_SECONDS - 10) * 1000, pollMs: 2_000, idleMs: 25, captureMs: 400 };

export interface AdbScreenOptions {
  spawn: SpawnHelper;
  adb: string;
  serial: string;
  display(): Promise<{ width: number; height: number }>;
  shell(command: string): Promise<unknown>;
  capture(): Promise<Uint8Array>;
  alive(): Promise<boolean>;
  unlimited: boolean;
  timing?: Partial<AdbScreenTiming>;
}

export function videoSize(display: { width: number; height: number }, request: { width: number; height: number }): { width: number; height: number } {
  const scale = Math.min(1, request.width / display.width, request.height / display.height, MAX_EDGE / Math.max(display.width, display.height));
  const even = (value: number) => Math.max(8, Math.round((value * scale) / 8) * 8);
  return { width: even(display.width), height: even(display.height) };
}

class Segment {
  readonly helper: SpawnedHelper;
  readonly reader: AnnexBReader;
  readonly startedAt = Date.now();
  config: Uint8Array | undefined;
  private readonly errors: string[] = [];
  private idle: ReturnType<typeof setTimeout> | undefined;
  readonly exited: Promise<number>;

  constructor(command: string[], spawn: SpawnHelper, idleMs: number, onFrame: (segment: Segment, frame: Uint8Array) => void) {
    const helper = spawn(command);
    const reader = new AnnexBReader((frame) => onFrame(this, frame));
    this.helper = helper;
    this.reader = reader;
    void readLines(helper.stderr, (line) => {
      if (line.trim() !== "") this.errors.push(line.trim());
      if (this.errors.length > 10) this.errors.shift();
    });
    this.exited = (async () => {
      try {
        for await (const chunk of helper.stdout) {
          reader.push(chunk);
          if (this.idle !== undefined) clearTimeout(this.idle);
          this.idle = setTimeout(() => reader.flush(), idleMs);
        }
      } catch {
      }
      if (this.idle !== undefined) clearTimeout(this.idle);
      reader.flush();
      return helper.exited;
    })();
  }

  get pid(): number | undefined {
    const match = /^\s*(\d+)\s/.exec(this.reader.preamble);
    return match === null ? undefined : Number(match[1]);
  }

  get reason(): string {
    const text = this.reader.preamble.replace(/^\s*\d+\s*/, "").trim();
    return [text, ...this.errors].filter((line) => line !== "").slice(-3).join(" / ");
  }

  stop(shell: (command: string) => Promise<unknown>): void {
    const pid = this.pid;
    if (pid !== undefined) void shell(`kill ${pid}`).catch(() => undefined);
    this.helper.kill();
  }
}

class AdbScreen implements ScreenStream {
  private current: Segment | undefined;
  private pending: Segment | undefined;
  private closed = false;
  private failures = 0;
  private sized = true;
  private capturing = false;
  private display: { width: number; height: number } = { width: 0, height: 0 };
  private readonly timers: ReturnType<typeof setInterval>[] = [];
  private readonly timing: AdbScreenTiming;

  constructor(private readonly options: AdbScreenOptions, private readonly request: { width: number; height: number }, private readonly sink: ScreenSink) {
    this.timing = { ...DEFAULT_TIMING, ...options.timing };
  }

  async start(): Promise<void> {
    this.display = await this.options.display();
    this.sink.notice({ type: "screen", width: this.display.width, height: this.display.height });
    this.current = this.spawn();
    if (!this.options.unlimited) this.timers.push(setInterval(() => this.handover(), this.timing.handoverMs));
    this.timers.push(setInterval(() => void this.poll(), this.timing.pollMs));
  }

  keyframe(): void {
    if (this.pending === undefined) this.handover();
  }

  close(): void {
    this.closed = true;
    for (const timer of this.timers) clearInterval(timer);
    this.current?.stop(this.options.shell);
    this.pending?.stop(this.options.shell);
    this.current = undefined;
    this.pending = undefined;
  }

  private spawn(): Segment {
    const size = videoSize(this.display, this.request);
    const limit = this.options.unlimited ? 0 : SCREENRECORD_LIMIT_SECONDS;
    const command = [
      "echo $$; exec screenrecord --output-format=h264", ...(this.sized ? [`--size ${size.width}x${size.height}`] : []),
      `--bit-rate ${STREAM_BIT_RATE}`, `--time-limit ${limit}`, "-",
    ].join(" ");
    const segment = new Segment([this.options.adb, "-s", this.options.serial, "exec-out", command], this.options.spawn, this.timing.idleMs, (from, frame) => this.frame(from, frame));
    void segment.exited.then(() => this.exited(segment));
    return segment;
  }

  private handover(): void {
    if (this.closed || this.capturing) return;
    this.pending?.stop(this.options.shell);
    this.pending = this.spawn();
  }

  private frame(segment: Segment, frame: Uint8Array): void {
    if (this.closed) return;
    if (segment === this.current) {
      this.sink.frame(frame, false);
      return;
    }
    if (segment !== this.pending) return;
    if (frame[0] === ScreenTag.config) {
      segment.config = frame;
      return;
    }
    if (frame[0] !== ScreenTag.key || segment.config === undefined) return;
    const old = this.current;
    this.current = segment;
    this.pending = undefined;
    this.sink.frame(segment.config, false);
    this.sink.frame(frame, false);
    old?.stop(this.options.shell);
  }

  private async exited(segment: Segment): Promise<void> {
    if (this.closed) return;
    if (segment === this.pending) {
      this.pending = undefined;
      return;
    }
    if (segment !== this.current) return;
    this.current = undefined;
    const failed = segment.reader.pictures === 0 && Date.now() - segment.startedAt < FAILED_START_MS;
    if (failed && !(await this.options.alive().catch(() => false))) {
      this.end(t("Lost connection to the device. {reason}", { reason: segment.reason }).trim());
      return;
    }
    if (this.closed) return;
    if (this.pending !== undefined) {
      const next = this.pending;
      this.pending = undefined;
      this.current = next;
      if (next.config !== undefined) this.sink.frame(next.config, false);
      return;
    }
    this.failures = failed ? this.failures + 1 : 0;
    if (this.failures === 1 && this.sized) this.sized = false;
    else if (this.failures >= 2) {
      void this.captureLoop();
      return;
    }
    this.current = this.spawn();
  }

  private async poll(): Promise<void> {
    if (this.closed) return;
    const next = await this.options.display().catch(() => undefined);
    if (next === undefined || this.closed || (next.width === this.display.width && next.height === this.display.height)) return;
    this.display = next;
    this.sink.notice({ type: "screen", width: next.width, height: next.height });
    this.handover();
  }

  private async captureLoop(): Promise<void> {
    this.capturing = true;
    let failures = 0;
    while (!this.closed) {
      const started = Date.now();
      try {
        const png = await this.options.capture();
        failures = 0;
        if (!this.closed) this.sink.frame(screenFrame(ScreenTag.png, png), true);
      } catch (error) {
        failures += 1;
        if (failures >= 3) {
          this.end(errorMessage(error));
          return;
        }
      }
      await Bun.sleep(Math.max(0, this.timing.captureMs - (Date.now() - started)));
    }
  }

  private end(reason: string): void {
    if (this.closed) return;
    this.close();
    this.sink.end(reason);
  }
}

export async function openAdbScreen(options: AdbScreenOptions, request: { width: number; height: number }, sink: ScreenSink): Promise<ScreenStream> {
  const screen = new AdbScreen(options, request, sink);
  await screen.start();
  return screen;
}
