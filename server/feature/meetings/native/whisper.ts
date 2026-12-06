import { existsSync } from "node:fs";
import { join } from "node:path";
import { transcriptSegmentSchema, type TranscriptSegment } from "../meeting.ts";
import type { Transcribing } from "../ports.ts";
import { ShellProcessRunner, userToolPath, type ProcessRunning } from "../../../core/data/process-runner.ts";
import { setupInSettings } from "../environment-setup.ts";
import { resourcesDirectory } from "../resources.ts";
import type { TranscriptGap } from "../transcript-coverage.ts";
import { t } from "../../../../shared/i18n.ts";

const RESOURCES = resourcesDirectory();

export interface TranscriptionSetup {
  readonly pythonPath: string | undefined;
  readonly missing: string[];
  readonly isReady: boolean;
  readonly modelReady: boolean;
  readonly summary: string;
}

export const WHISPER_MODEL_MARK = "soguem-whisper-model-1";

export function transcriptionSetup(supportDirectory: string): TranscriptionSetup {
  const venv = join(supportDirectory, "transcription", "venv");
  const python = join(venv, "bin", "python");
  const missing: string[] = [];
  if (!existsSync(python)) missing.push(t("Dedicated Python environment (venv)"));
  if (Bun.which("ffmpeg", { PATH: userToolPath() }) === null) missing.push("ffmpeg");
  const isReady = missing.length === 0;
  return {
    pythonPath: existsSync(python) ? python : undefined,
    missing,
    isReady,
    modelReady: existsSync(join(venv, WHISPER_MODEL_MARK)),
    summary: isReady
      ? t("Transcription is ready. Recordings are transcribed when a meeting ends.")
      : t("Transcription isn't installed, so only the recording is kept. {setupInSettings}", { setupInSettings: setupInSettings() }),
  };
}

export interface WhisperOptions {
  pythonPath: string;
  language?: string;
  runner?: ProcessRunning;
}

const TRANSCRIBE_TIMEOUT_SECONDS = 4 * 3600;

export class WhisperTranscriber implements Transcribing {
  private readonly runner: ProcessRunning;

  constructor(private readonly options: WhisperOptions) {
    this.runner = options.runner ?? new ShellProcessRunner();
  }

  transcribe(audioPath: string, hint: string | undefined): Promise<TranscriptSegment[]> {
    return this.run(audioPath, hint, []);
  }

  async transcribeClips(audioPath: string, hint: string | undefined, clips: TranscriptGap[]): Promise<TranscriptSegment[]> {
    if (clips.length === 0) return [];
    return this.run(audioPath, hint, ["--clips", JSON.stringify(clips.map((clip) => [clip.start, clip.end]))]);
  }

  private async run(audioPath: string, hint: string | undefined, extra: string[]): Promise<TranscriptSegment[]> {
    const args = [join(RESOURCES, "whisper_transcribe.py"), audioPath, "--lang", this.options.language ?? "ko"];
    if (hint !== undefined && hint !== "") args.push("--prompt", hint);
    const result = await this.runner.run(this.options.pythonPath, [...args, ...extra], { timeout: TRANSCRIBE_TIMEOUT_SECONDS });
    if (result.exitCode !== 0) {
      throw new Error(t("The transcription script failed (exit code {exitCode}): {stderr}", { exitCode: result.exitCode, stderr: result.stderr.trim().split("\n").at(-1) ?? "" }));
    }
    const parsed = transcriptSegmentSchema.array().safeParse(safeJSON(result.stdout));
    if (!parsed.success) throw new Error(t("Couldn't read the transcription script's output"));
    return parsed.data.sort((a, b) => a.start - b.start);
  }
}

function safeJSON(text: string): unknown {
  try {
    return JSON.parse(text);
  } catch {
    return undefined;
  }
}
