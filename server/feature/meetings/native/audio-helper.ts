import { LineBuffer } from "../../../../shared/line-buffer.ts";
import { AsyncStream } from "../async-stream.ts";
import { NoClientError, type ClientRegistry, type HelperProcess } from "../../../core/host/clients.ts";
import { recordedAudio } from "../meeting.ts";
import { t } from "../../../../shared/i18n.ts";
import type {
  AudioMixing, CallSignaling, ConferencingWindow, MeetingRecording, RecordedAudio, RecordingLevels, TrackProbing,
} from "../ports.ts";

type RecorderEvent =
  | { event: "started" }
  | { event: "level"; value: number; system?: number }
  | { event: "paused" | "resumed" | "micGaveUp" }
  | { event: "stopped"; system?: string; mic?: string; micStartOffset: number; reason?: string }
  | { event: "error"; message: string };

export type HelperSpawning = (args: string[]) => HelperProcess;

export function localHelper(helperPath: string): HelperSpawning {
  return (args) => {
    const child = Bun.spawn([helperPath, ...args], { stdin: "pipe", stdout: "pipe", stderr: "inherit" });
    return {
      stdout: child.stdout,
      exited: child.exited,
      write: (data) => {
        child.stdin.write(data);
        child.stdin.flush();
      },
      close: () => { void child.stdin.end(); },
    };
  };
}

export function clientHelper(clients: ClientRegistry): HelperSpawning {
  return (args) => {
    const client = clients.current();
    if (client === undefined) throw new NoClientError();
    return client.spawnHelper(args);
  };
}

type Recording = HelperProcess;

async function* jsonLines(stream: ReadableStream<Uint8Array>): AsyncGenerator<unknown> {
  const lines = new LineBuffer();
  const reader = stream.getReader();
  try {
    for (;;) {
      const { done, value: chunk } = await reader.read();
      if (done) break;
      for (const line of lines.push(chunk)) {
        if (line.trim() === "") continue;
        try {
          yield JSON.parse(line);
        } catch {
        }
      }
    }
  } finally {
    void reader.cancel().catch(() => {});
  }
}

export interface HelperRecorderOptions {
  spawn: HelperSpawning;
  recordingsDirectory: string;
  boostsInputVolume?: boolean;
}

export class HelperRecorder implements MeetingRecording {
  private process: Recording | undefined;
  private stopped: Promise<RecordedAudio> | undefined;
  private levelStream = new AsyncStream<RecordingLevels>(1);
  private micGaveUp: (() => void) | undefined;

  constructor(private readonly options: HelperRecorderOptions) {}

  async start(meetingID: string): Promise<void> {
    if (this.process) throw new Error(t("Already recording"));
    const command = ["record", this.options.recordingsDirectory, meetingID];
    if (this.options.boostsInputVolume === false) command.push("--no-boost");

    const child = this.options.spawn(command);
    this.process = child;
    this.levelStream = new AsyncStream<RecordingLevels>(1);

    let started!: () => void;
    let failed!: (error: Error) => void;
    const ready = new Promise<void>((resolve, reject) => { started = resolve; failed = reject; });
    let finish!: (audio: RecordedAudio) => void;
    let abort!: (error: Error) => void;
    this.stopped = new Promise<RecordedAudio>((resolve, reject) => { finish = resolve; abort = reject; });
    this.stopped.catch(() => {});

    void (async () => {
      let ended = false;
      for await (const raw of jsonLines(child.stdout)) {
        const event = raw as RecorderEvent;
        switch (event.event) {
          case "started": started(); break;
          case "micGaveUp": this.micGaveUp?.(); break;
          case "level":
            this.levelStream.yield({ mic: event.value, ...(typeof event.system === "number" ? { system: event.system } : {}) });
            break;
          case "stopped":
            ended = true;
            finish(recordedAudio({
              ...(event.system === undefined ? {} : { systemAudioPath: event.system }),
              ...(event.mic === undefined ? {} : { micPath: event.mic }),
              micStartOffset: event.micStartOffset,
            }));
            break;
          case "error": {
            ended = true;
            const error = new Error(event.message);
            failed(error);
            abort(error);
            break;
          }
          default: break;
        }
      }
      const code = await child.exited;
      if (!ended) {
        const error = new Error(t("The audio helper quit unexpectedly (exit code {code})", { code }));
        failed(error);
        abort(error);
      }
      this.levelStream.finish();
      if (this.process === child) this.process = undefined;
    })();

    await ready;
  }

  async stop(): Promise<RecordedAudio> {
    const child = this.process;
    const stopped = this.stopped;
    if (!child || !stopped) throw new Error(t("Not recording"));
    this.send("stop");
    return stopped;
  }

  levels(): AsyncIterable<RecordingLevels> {
    return this.levelStream;
  }

  setPaused(paused: boolean): void {
    this.send(paused ? "pause" : "resume");
  }

  onMicGaveUp(listener: () => void): void {
    this.micGaveUp = listener;
  }

  retryMic(): void {
    this.send("retry-mic");
  }

  private send(command: string): void {
    this.process?.write(`${command}\n`);
  }
}

async function call(helperPath: string, args: string[]): Promise<Record<string, unknown>> {
  const child = Bun.spawn([helperPath, ...args], { stdin: "ignore", stdout: "pipe", stderr: "pipe" });
  const [stdout, stderr, code] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
  let value: unknown;
  try {
    value = JSON.parse(stdout.trim().split("\n").at(-1) ?? "");
  } catch {
    throw new Error(t("The audio helper didn't respond ({args}, exit code {code}): {stderr}", { args: args[0], code, stderr: stderr.trim() }));
  }
  if (typeof value !== "object" || value === null) throw new Error(t("Couldn't read the audio helper's response ({args})", { args: args[0] }));
  const result = value as Record<string, unknown>;
  if (typeof result.error === "string") throw new Error(result.error);
  return result;
}

export class HelperMixer implements AudioMixing {
  constructor(private readonly helperPath: string) {}

  async mixForTranscription(input: { system?: string; mic?: string; micStartOffset: number }): Promise<string | undefined> {
    const args = ["mix", "--offset", String(input.micStartOffset)];
    if (input.system !== undefined) args.push("--system", input.system);
    if (input.mic !== undefined) args.push("--mic", input.mic);
    const result = await call(this.helperPath, args);
    return typeof result.output === "string" ? result.output : undefined;
  }
}

export class HelperProbe implements TrackProbing {
  constructor(private readonly helperPath: string) {}

  async hasSpeech(path: string | undefined): Promise<boolean> {
    if (path === undefined) return false;
    try {
      return (await call(this.helperPath, ["probe", path])).hasSpeech === true;
    } catch {
      return false;
    }
  }

  async duration(path: string | undefined): Promise<number | undefined> {
    if (path === undefined) return undefined;
    try {
      const duration = (await call(this.helperPath, ["probe", path])).duration;
      return typeof duration === "number" && Number.isFinite(duration) && duration > 0 ? duration : undefined;
    } catch {
      return undefined;
    }
  }
}

async function callVia(spawn: HelperSpawning, args: string[]): Promise<Record<string, unknown>> {
  const child = spawn(args);
  child.close();
  const [stdout, code] = await Promise.all([new Response(child.stdout).text(), child.exited]);
  let value: unknown;
  try {
    value = JSON.parse(stdout.trim().split("\n").at(-1) ?? "");
  } catch {
    throw new Error(t("The audio helper didn't respond ({args}, exit code {code})", { args: args[0], code }));
  }
  if (typeof value !== "object" || value === null) throw new Error(t("Couldn't read the audio helper's response ({args})", { args: args[0] }));
  const result = value as Record<string, unknown>;
  if (typeof result.error === "string") throw new Error(result.error);
  return result;
}

export class HelperCallSignals implements CallSignaling {
  constructor(private readonly helperPath: string, private readonly selfBundleID = "", private readonly windows?: HelperSpawning) {}

  async conferencingAppOnMicrophone(): Promise<string | undefined> {
    try {
      const args = this.selfBundleID === "" ? ["signals"] : ["signals", "--self", this.selfBundleID];
      const key = (await call(this.helperPath, args)).micApp;
      return typeof key === "string" ? key : undefined;
    } catch {
      return undefined;
    }
  }

  async conferencingWindow(bundleID: string): Promise<ConferencingWindow | undefined> {
    try {
      const args = ["window", bundleID];
      const result = this.windows === undefined ? await call(this.helperPath, args) : await callVia(this.windows, args);
      return typeof result.appName === "string" ? { appName: result.appName, title: typeof result.title === "string" ? result.title : "" } : undefined;
    } catch {
      return undefined;
    }
  }
}
