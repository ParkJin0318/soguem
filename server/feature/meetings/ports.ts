import type { Meeting, TranscriptSegment } from "./meeting.ts";
import type { TranscriptGap } from "./transcript-coverage.ts";

type Awaitable<T> = T | Promise<T>;

export interface RecordedAudio {
  readonly systemAudioPath?: string;
  readonly micPath?: string;
  readonly micStartOffset: number;
}

export interface RecordingLevels {
  mic: number;
  system?: number;
}

export interface MeetingRecording {
  start(meetingID: string): Promise<void>;
  stop(): Promise<RecordedAudio>;
  levels?(): AsyncIterable<RecordingLevels>;
  setPaused?(paused: boolean): void;
  onMicGaveUp?(listener: () => void): void;
  retryMic?(): void;
}

export interface AudioMixing {
  mixForTranscription(input: { system?: string; mic?: string; micStartOffset: number }): Promise<string | undefined>;
}

export interface AudioNormalizing {
  normalize(path: string): Promise<string>;
  discard(path: string): void;
}

export interface TrackProbing {
  hasSpeech(path: string | undefined): Promise<boolean>;
  duration(path: string | undefined): Promise<number | undefined>;
}

export interface ConferencingWindow {
  appName: string;
  title: string;
}

export interface CallSignaling {
  conferencingAppOnMicrophone(): Promise<string | undefined>;
  conferencingWindow(bundleID: string): Promise<ConferencingWindow | undefined>;
  observe?(onChange: () => void): () => void;
}

export interface Transcribing {
  transcribe(audioPath: string, hint: string | undefined): Promise<TranscriptSegment[]>;
  transcribeClips?(audioPath: string, hint: string | undefined, clips: TranscriptGap[]): Promise<TranscriptSegment[]>;
}

export interface Diarizing {
  diarize(audioPath: string): Promise<TranscriptSegment[]>;
}

export interface MeetingSummary {
  summary: string;
}

export interface MeetingSummarizing {
  summarize(prompt: string, title: string): Promise<MeetingSummary>;
}

export interface MeetingStoring {
  meeting(id: string): Awaitable<Meeting | undefined>;
  allMeetings(): Awaitable<Meeting[]>;
  upsertMeeting(meeting: Meeting): Awaitable<void>;
  mutateMeeting(id: string, apply: (meeting: Meeting) => boolean): Awaitable<Meeting | undefined>;
  deleteMeeting(id: string): Awaitable<void>;
  meetingStamps(): Awaitable<Record<string, string>>;
}

export interface MeetingNotifying {
  notice(message: string): Promise<void>;
}

export class SilentMeetingNotifier implements MeetingNotifying {
  async notice(): Promise<void> {}
}
