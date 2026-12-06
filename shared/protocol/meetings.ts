import type { MeetingStatus } from "../models/meeting-status.ts";
import type { KnowledgeTextPart } from "./knowledge.ts";

export type { MeetingStatus };

export type MeetingChipRole = "neutral" | "accent" | "blue" | "green" | "red";

export interface MeetingChip {
  label: string;
  role: MeetingChipRole;
}

export interface MeetingHeaderRow {
  kind: "header";
  id: string;
  title: string;
  isFirst: boolean;
}

export interface MeetingItemRow {
  kind: "meeting";
  id: string;
  title: string;
  status: MeetingStatus;
  chip: MeetingChip;
  showsChip: boolean;
  metaText: string;
  preview?: string;
  match?: KnowledgeTextPart[];
  lossLabel?: string;
  rev: number;
}

export type MeetingListRow = MeetingHeaderRow | MeetingItemRow;

export interface MeetingsListValue {
  rows: MeetingListRow[];
  count: number;
}

export type RecordingPhase = "idle" | "starting" | "recording" | "paused" | "finishing";

export interface RecordingClock {
  meetingID: string;
  title: string;
  startedAt: string;
  pausedSeconds: number;
  pausedSince?: string;
}

export interface MeetingPrompt {
  kind: "scheduled" | "call";
  title: string;
  dismissLabel: string;
}

export interface DiarizationStatus {
  isReady: boolean;
  status: string;
  detail?: string;
  help: string;
}

export interface MeetingsSessionValue {
  phase: RecordingPhase;
  recording?: RecordingClock;
  prompt?: MeetingPrompt;
  modelReady: boolean;
  diarization?: DiarizationStatus;
  notices: string[];
}

export type RecordingTrackState = "active" | "quiet" | "lost";

export interface RecordingTrack {
  name: string;
  state: RecordingTrackState;
  label: string;
}

export interface RecordingHealth {
  level: "ok" | "error";
  label: string;
  brief?: string;
  detail?: string;
  retryMic?: boolean;
  tracks: RecordingTrack[];
}

export interface MeetingsHealthValue {
  recording?: RecordingHealth;
}

export interface MeetingLevelEvent {
  level: number;
}

export type SpeakerColor = "blue" | "green" | "orange" | "purple" | "red";

export interface TranscriptSpokenLine {
  kind: "spoken";
  index: number;
  time: string;
  start: number;
  seekable: boolean;
  speaker?: string;
  speakerName?: string;
  color?: SpeakerColor;
  text: string;
}

export interface TranscriptMissingLine {
  kind: "missing";
  index: number;
  start: number;
  label: string;
}

export type TranscriptLine = TranscriptSpokenLine | TranscriptMissingLine;

export interface SpeakerEntry {
  label: string;
  color: SpeakerColor;
  name: string;
  placeholder: string;
}

export interface MeetingFailure {
  reason: string;
  retry?: { label: string; help: string };
}

export interface MeetingDetail {
  id: string;
  title: string;
  status: MeetingStatus;
  chip: MeetingChip;
  metaText: string;
  guidance?: string;
  failure?: MeetingFailure;
  hasContent: boolean;
  canReprocess: boolean;
  normalizeRetry?: { label: string; help: string };
  hasSummary: boolean;
  hasTranscript: boolean;
  summary: {
    markdown?: string;
  };
  transcript: {
    lines: TranscriptLine[];
    diarizationNote?: string;
    coverageNote?: string;
    speakers: SpeakerEntry[];
  };
  audioPath?: string;
}

export const MEETING_TIME_LINK_PREFIX = "#meeting-time:";

export type MeetingDocumentKind = "summary" | "transcript" | "markdown";

export interface MeetingDocumentReply {
  text: string;
  fileName: string;
}

export interface MeetingStartArgs {
  fromPrompt?: boolean;
}

export interface MeetingStartReply {
  meetingID?: string;
}

export interface MeetingStopReply {
  meetingID?: string;
}

export interface MeetingReprocessReply {
  started: boolean;
}

export interface MeetingImportReply {
  meetingID: string;
}

export interface MeetingDeleteReply {
  deleted: boolean;
}
