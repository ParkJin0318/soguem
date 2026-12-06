import { rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { extname, join } from "node:path";
import type { AudioNormalizing } from "./ports.ts";
import { succeeded, type ProcessRunning } from "../../core/data/process-runner.ts";
import { newID } from "../../../shared/time.ts";
import { splitLines } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";

export const IMPORTABLE_EXTENSIONS = [
  "m4a", "mp3", "wav", "aac", "flac", "ogg", "opus", "caf", "aiff", "aif", "wma", "amr", "webm", "mp4", "mov", "mkv", "avi", "m4v",
] as const;

export function isImportable(path: string): boolean {
  const extension = extname(path).slice(1).toLowerCase();
  return (IMPORTABLE_EXTENSIONS as readonly string[]).includes(extension);
}

const FFMPEG_TIMEOUT = 1800;

export class FfmpegAudioTools implements AudioNormalizing {
  constructor(private readonly runner: ProcessRunning, private readonly recordings: string) {}

  async importTrack(source: string, meetingID: string): Promise<string> {
    const destination = join(this.recordings, `${meetingID}-mic.m4a`);
    await this.ffmpeg(["-i", source, "-vn", "-ac", "1", "-c:a", "aac", "-b:a", "96k", destination], t("Couldn't import the file"));
    return destination;
  }

  async normalize(path: string): Promise<string> {
    const destination = join(tmpdir(), `soguem-normalized-${newID()}.wav`);
    await this.ffmpeg(["-i", path, "-vn", "-ac", "1", "-ar", "16000", "-af", "dynaudnorm", "-c:a", "pcm_s16le", destination], t("Couldn't even out the volume"));
    return destination;
  }

  discard(path: string): void {
    rmSync(path, { force: true });
  }

  private async ffmpeg(args: string[], failure: string): Promise<void> {
    const result = await this.runner.run("ffmpeg", ["-v", "error", "-y", ...args], { timeout: FFMPEG_TIMEOUT });
    if (succeeded(result)) return;
    const reason = splitLines(result.stderr === "" ? result.stdout : result.stderr, true).slice(-2).join(" / ");
    throw new Error(reason === "" ? t("{failure} (ffmpeg exit code {exitCode})", { failure, exitCode: result.exitCode }) : `${failure}: ${reason}`);
  }
}
