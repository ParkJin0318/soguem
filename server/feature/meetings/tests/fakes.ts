import { copyFileSync, mkdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import { LocalStore } from "../../../core/data/local-store.ts";
import { recordedAudio, type TranscriptSegment } from "../meeting.ts";
import type { MeetingHostProfile } from "../meeting-host-profile.ts";
import { LocalMeetingStore } from "../store.ts";
import type { TranscriptGap } from "../transcript-coverage.ts";
import type {
  AudioMixing, CallSignaling, ConferencingWindow, Diarizing, MeetingRecording, MeetingSummarizing, MeetingSummary,
  RecordedAudio, TrackProbing, Transcribing,
} from "../ports.ts";
import type { ProcessResult, ProcessRunOptions, ProcessRunning } from "../../../core/data/process-runner.ts";

export const seg = (start: number, end: number, text: string, speaker?: string): TranscriptSegment =>
  speaker === undefined ? { start, end, text } : { speaker, start, end, text };

export function tempDirectory(prefix: string): string {
  const directory = join(tmpdir(), `${prefix}-${crypto.randomUUID()}`);
  mkdirSync(directory, { recursive: true });
  return directory;
}

export class CopyingFfmpeg implements ProcessRunning {
  calls: string[][] = [];
  async run(executable: string, args: string[]): Promise<ProcessResult> {
    this.calls.push([executable, ...args]);
    const input = args[args.indexOf("-i") + 1];
    const output = args.at(-1);
    if (input === undefined || output === undefined) return { exitCode: 1, stdout: "", stderr: "인자 없음" };
    copyFileSync(input, output);
    return { exitCode: 0, stdout: "", stderr: "" };
  }
}

export function meetingProfile(base: string): MeetingHostProfile {
  return {
    appSupportName: basename(base), displayName: "meeting",
    paths: {
      supportDirectory: base, recordings: join(base, "recordings"), models: join(base, "models"), diarization: join(base, "diarization"),
    },
  };
}

export function makeStore(): { local: LocalStore; store: LocalMeetingStore } {
  const local = LocalStore.temporary();
  return { local, store: new LocalMeetingStore(local) };
}

export class FakeRecorder implements MeetingRecording {
  started: string[] = [];
  stopped = 0;
  pausedStates: boolean[] = [];

  async start(meetingID: string): Promise<void> {
    this.started.push(meetingID);
  }

  async stop(): Promise<RecordedAudio> {
    this.stopped += 1;
    return recordedAudio({ systemAudioPath: "/tmp/fake.mov", micPath: "/tmp/fake.caf" });
  }

  setPaused(paused: boolean): void {
    this.pausedStates.push(paused);
  }
}

export class FakeTranscriber implements Transcribing {
  async transcribe(): Promise<TranscriptSegment[]> {
    return [seg(0, 5, "위젯 개선 건 논의합시다"), seg(5, 10, "다음 주까지 스펙 정리하겠습니다")];
  }
}

export class PassthroughMixer implements AudioMixing {
  async mixForTranscription(input: { system?: string; mic?: string }): Promise<string | undefined> {
    return input.mic ?? input.system;
  }
}

export class FakeAnalyzer implements MeetingSummarizing {
  async summarize(): Promise<MeetingSummary> {
    return { summary: "## 핵심 내용\n- 위젯 개선 논의" };
  }
}

export class FakeProbe implements TrackProbing {
  constructor(private readonly systemHasSpeech: boolean, private readonly trackDuration?: number) {}

  async hasSpeech(path: string | undefined): Promise<boolean> {
    return path !== undefined && this.systemHasSpeech;
  }

  async duration(): Promise<number | undefined> {
    return this.trackDuration;
  }
}

export const absentFileProbe: TrackProbing = new FakeProbe(false);

export class FakeDiarizer implements Diarizing {
  constructor(private readonly turnsByFile: Record<string, TranscriptSegment[]> = {}, private readonly failure?: unknown) {}

  async diarize(audioPath: string): Promise<TranscriptSegment[]> {
    if (this.failure !== undefined) throw this.failure;
    return this.turnsByFile[basename(audioPath)] ?? [];
  }
}

export class TwoLineTranscriber implements Transcribing {
  async transcribe(): Promise<TranscriptSegment[]> {
    return [seg(0, 4, "이번 스펙 정리했습니다"), seg(5, 9, "네 확인했습니다"), seg(10, 14, "그럼 다음 주에 뵙겠습니다")];
  }
}

export class TrackAwareTranscriber implements Transcribing {
  constructor(private readonly byFile: Record<string, TranscriptSegment[]> = {}) {}

  async transcribe(audioPath: string): Promise<TranscriptSegment[]> {
    return this.byFile[basename(audioPath)] ?? [];
  }
}

export class MeddlingTranscriber implements Transcribing {
  constructor(private readonly meddle: () => Promise<void>) {}

  async transcribe(): Promise<TranscriptSegment[]> {
    await this.meddle();
    return [seg(0, 3, "위젯 개선 건 논의")];
  }
}

export class CountingTranscriber implements Transcribing {
  calls = 0;

  constructor(private readonly text: string) {}

  async transcribe(): Promise<TranscriptSegment[]> {
    this.calls += 1;
    return [seg(0, 3, this.text)];
  }
}

export class HintRecordingTranscriber implements Transcribing {
  hints: (string | undefined)[] = [];

  async transcribe(_audioPath: string, hint: string | undefined): Promise<TranscriptSegment[]> {
    this.hints.push(hint);
    return [seg(0, 1, "한 줄")];
  }
}

export class GapFillingTranscriber implements Transcribing {
  constructor(private readonly linesPerClip = 1, private readonly loops = false) {}

  async transcribe(): Promise<TranscriptSegment[]> {
    return [seg(0, 10, "1패스가 받아쓴 앞머리")];
  }

  async transcribeClips(_audioPath: string, _hint: string | undefined, clips: TranscriptGap[]): Promise<TranscriptSegment[]> {
    return clips.flatMap((clip) => {
      const span = Math.max(0, clip.end - clip.start) / this.linesPerClip;
      return Array.from({ length: this.linesPerClip }, (_, index) =>
        seg(clip.start + span * index, clip.start + span * (index + 1), this.loops ? "같은 말" : `되찾은 문장 ${index}`));
    });
  }
}

export class FakeCallSignals implements CallSignaling {
  private onMic: string | undefined;
  private window: ConferencingWindow | undefined;

  set(onMic: string | undefined, window: ConferencingWindow | undefined): void {
    this.onMic = onMic;
    this.window = window;
  }

  async conferencingAppOnMicrophone(): Promise<string | undefined> {
    return this.onMic;
  }

  async conferencingWindow(): Promise<ConferencingWindow | undefined> {
    return this.window;
  }
}

export class ObservableCallSignals extends FakeCallSignals {
  readonly observers = new Set<() => void>();
  reads = 0;

  override set(onMic: string | undefined, window: ConferencingWindow | undefined): void {
    super.set(onMic, window);
    for (const observer of [...this.observers]) observer();
  }

  override async conferencingAppOnMicrophone(): Promise<string | undefined> {
    this.reads += 1;
    return super.conferencingAppOnMicrophone();
  }

  observe(onChange: () => void): () => void {
    this.observers.add(onChange);
    return () => { this.observers.delete(onChange); };
  }
}

export interface RecordedCall {
  executable: string;
  arguments: string[];
  cwd: string | undefined;
  env: Record<string, string> | undefined;
}

export class FakeProcessRunner implements ProcessRunning {
  calls: RecordedCall[] = [];

  constructor(public result: ProcessResult = { exitCode: 0, stdout: "", stderr: "" }, public failure?: unknown) {}

  async run(executable: string, args: string[], options: ProcessRunOptions): Promise<ProcessResult> {
    this.calls.push({ executable, arguments: args, cwd: options.currentDirectory, env: options.environment });
    if (this.failure !== undefined) throw this.failure;
    return this.result;
  }
}
