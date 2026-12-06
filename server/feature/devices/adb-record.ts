import { existsSync, mkdtempSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { failureReason, userToolPath, type ProcessRunning } from "../../core/data/process-runner.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";
import { moveFile, partPath, readLines, type DeviceRecording, type RecordingResult, type SpawnHelper, type SpawnedHelper } from "./backend.ts";
import { SCREENRECORD_LIMIT_SECONDS } from "./adb-screen.ts";

const RECORD_BIT_RATE = 8_000_000;
const START_TIMEOUT_MS = 10_000;
const FINISH_TIMEOUT_MS = 20_000;
const REMOTE_DIR = "/data/local/tmp";

export interface AdbRecordSeams {
  runner: ProcessRunning;
  spawn: SpawnHelper;
  adb: string;
  serial: string;
  unlimited: boolean;
  ffmpeg(): string | undefined;
}

interface Part {
  remote: string;
  helper: SpawnedHelper;
  pid?: number;
  output: string[];
  exited: Promise<number>;
  done?: boolean;
  local?: string;
  pulling?: Promise<void>;
}

class AdbRecording implements DeviceRecording {
  readonly ended: Promise<string>;
  private endWith!: (reason: string) => void;
  private readonly parts: Part[] = [];
  private readonly tag = Math.random().toString(36).slice(2, 10);
  private readonly folder = mkdtempSync(join(tmpdir(), "soguem-record-"));
  private stopping = false;

  constructor(private readonly seams: AdbRecordSeams) {
    this.ended = new Promise((resolve) => { this.endWith = resolve; });
  }

  async start(): Promise<void> {
    const part = this.spawn();
    const started = await Promise.race([
      this.pidOf(part).then((pid) => pid !== undefined),
      part.exited.then(() => false),
      Bun.sleep(START_TIMEOUT_MS).then(() => false),
    ]);
    if (!started) {
      part.helper.kill();
      rmSync(this.folder, { recursive: true, force: true });
      const reason = part.output.slice(-2).join(" / ") || t("screenrecord didn't respond");
      throw new Error(t("Couldn't start recording: {reason}", { reason }));
    }
  }

  async stop(output: string): Promise<RecordingResult> {
    this.stopping = true;
    const current = this.parts.at(-1);
    const notes: string[] = [];
    try {
      if (current !== undefined) await this.finish(current);
      for (const part of this.parts) await this.pull(part).catch(() => undefined);
      const received = this.parts.filter((part) => part.local !== undefined && existsSync(part.local) && statSync(part.local).size > 0);
      const missing = this.parts.length - received.length;
      void this.removeRemote();
      if (received.length === 0) {
        const remotes = this.parts.map((part) => part.remote).join(", ");
        throw new Error(t("Couldn't get the recording files. If you attach the device again, they may still be at {remotes}.", { remotes }));
      }
      if (missing > 0) {
        notes.push(t("Lost connection to the device, so {missing, plural, one {# part} other {# parts}} couldn't be fetched", { missing }));
      }
      const files = await this.assemble(received.map((part) => part.local!), output, notes);
      return { files, ...(notes.length > 0 ? { note: notes.join(" · ") } : {}) };
    } finally {
      rmSync(this.folder, { recursive: true, force: true });
    }
  }

  private spawn(): Part {
    const remote = `${REMOTE_DIR}/soguem-record-${this.tag}-${this.parts.length + 1}.mp4`;
    const limit = this.seams.unlimited ? 0 : SCREENRECORD_LIMIT_SECONDS;
    const helper = this.seams.spawn([
      this.seams.adb, "-s", this.seams.serial, "shell", `echo $$; exec screenrecord --bit-rate ${RECORD_BIT_RATE} --time-limit ${limit} ${remote}`,
    ]);
    const part: Part = { remote, helper, output: [], exited: helper.exited };
    const record = (line: string) => {
      const text = line.trim();
      if (part.pid === undefined && /^\d+$/.test(text)) part.pid = Number(text);
      else if (text !== "") part.output.push(text);
    };
    void readLines(helper.stdout, record);
    void readLines(helper.stderr, record);
    this.parts.push(part);
    void part.exited.then(() => {
      part.done = true;
      return this.partEnded(part);
    });
    return part;
  }

  private async pidOf(part: Part): Promise<number | undefined> {
    while (part.pid === undefined && part.done !== true) await Bun.sleep(20);
    return part.pid;
  }

  private async partEnded(part: Part): Promise<void> {
    if (this.stopping || part !== this.parts.at(-1)) return;
    const state = await this.seams.runner.run(this.seams.adb, ["-s", this.seams.serial, "get-state"], { timeout: 10 }).catch(() => undefined);
    if (this.stopping) return;
    if (state?.stdout.trim() !== "device") {
      const last = part.output.slice(-1).join("");
      this.endWith(t("Lost connection to the device. {last}", { last }).trim());
      return;
    }
    part.pulling = this.pull(part).catch(() => undefined);
    this.spawn();
  }

  private async finish(part: Part): Promise<void> {
    if (part.pid !== undefined) {
      await this.seams.runner.run(this.seams.adb, ["-s", this.seams.serial, "shell", `kill -2 ${part.pid}`], { timeout: 15 }).catch(() => undefined);
    }
    const done = await Promise.race([part.exited.then(() => true), Bun.sleep(FINISH_TIMEOUT_MS).then(() => false)]);
    if (!done) part.helper.kill();
  }

  private pull(part: Part): Promise<void> {
    part.pulling ??= (async () => {
      const local = join(this.folder, `part-${this.parts.indexOf(part) + 1}.mp4`);
      const result = await this.seams.runner.run(this.seams.adb, ["-s", this.seams.serial, "pull", part.remote, local], { timeout: 600 });
      if (result.exitCode !== 0) throw new Error(`adb pull: ${failureReason(result)}`);
      part.local = local;
    })();
    return part.pulling;
  }

  private async removeRemote(): Promise<void> {
    const remotes = this.parts.map((part) => part.remote).join(" ");
    await this.seams.runner.run(this.seams.adb, ["-s", this.seams.serial, "shell", `rm -f ${remotes}`], { timeout: 30 }).catch(() => undefined);
  }

  private async assemble(locals: string[], output: string, notes: string[]): Promise<string[]> {
    if (locals.length === 1) {
      moveFile(locals[0]!, output);
      return [output];
    }
    const ffmpeg = this.seams.ffmpeg();
    if (ffmpeg !== undefined) {
      const list = join(this.folder, "parts.txt");
      writeFileSync(list, locals.map((path) => `file '${path.replaceAll("'", "'\\''")}'`).join("\n"));
      const joined = await this.seams.runner.run(ffmpeg, ["-y", "-loglevel", "error", "-f", "concat", "-safe", "0", "-i", list, "-c", "copy", output], { timeout: 600 })
        .catch((error: unknown) => ({ exitCode: 1, stdout: "", stderr: errorMessage(error) }));
      if (joined.exitCode === 0 && existsSync(output)) {
        notes.push(t("Joined {localsCount, plural, one {# part} other {# parts}} split by the time limit ({SCREENRECORD_LIMIT_SECONDS} min) into one", { localsCount: locals.length, SCREENRECORD_LIMIT_SECONDS: SCREENRECORD_LIMIT_SECONDS / 60 }));
        return [output];
      }
      rmSync(output, { force: true });
    }
    const files = locals.map((local, index) => {
      const path = partPath(output, index + 1);
      moveFile(local, path);
      return path;
    });
    notes.push((ffmpeg === undefined ? t("This device's screenrecord stops every {SCREENRECORD_LIMIT_SECONDS} min, so it was saved as {filesCount, plural, one {# file} other {# files}}. With ffmpeg they're joined into one", { SCREENRECORD_LIMIT_SECONDS: SCREENRECORD_LIMIT_SECONDS / 60, filesCount: files.length }) : t("This device's screenrecord stops every {SCREENRECORD_LIMIT_SECONDS} min, so it was saved as {filesCount, plural, one {# file} other {# files}}", { SCREENRECORD_LIMIT_SECONDS: SCREENRECORD_LIMIT_SECONDS / 60, filesCount: files.length })));
    return files;
  }
}

export function findFfmpeg(): string | undefined {
  return Bun.which("ffmpeg", { PATH: userToolPath() }) ?? undefined;
}

export async function startAdbRecording(seams: AdbRecordSeams): Promise<DeviceRecording> {
  const recording = new AdbRecording(seams);
  await recording.start();
  return recording;
}
