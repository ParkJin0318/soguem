import { existsSync } from "node:fs";
import { z } from "zod";
import { isoDate, newID, now } from "../../../shared/time.ts";
import type { RecordedAudio } from "./ports.ts";
import { appendingPathExtension, deletingPathExtension } from "./url-paths.ts";
import { gapDuration, transcriptCoverageSchema, type TranscriptGap } from "./transcript-coverage.ts";
import { characters, rounded, splitLines, strictDouble, swiftCompare, trimWhitespaces, trimWhitespacesAndNewlines } from "../../../shared/strings.ts";
import { MEETING_STATUSES } from "../../../shared/models/meeting-status.ts";
import { minuteSecond } from "../../../shared/time-text.ts";
import { t } from "../../../shared/i18n.ts";

const LEGACY_SUMMARY_FAILURE_PREFIX = "요약 실패";

export const meetingOriginSchema = z.object({
  appName: z.string(),
  bundleID: z.string(),
  windowTitle: z.string(),
});
export type MeetingOrigin = z.infer<typeof meetingOriginSchema>;

export const transcriptSegmentSchema = z.object({
  speaker: z.string().optional(),
  start: z.number(),
  end: z.number(),
  text: z.string(),
});
export type TranscriptSegment = z.infer<typeof transcriptSegmentSchema>;

export const meetingSchema = z.object({
  id: z.string(),
  title: z.string(),
  scheduledAt: isoDate,
  startedAt: isoDate.optional(),
  endedAt: isoDate.optional(),
  pausedSeconds: z.number().default(0),
  status: z.enum(MEETING_STATUSES),
  systemAudioPath: z.string().optional(),
  micAudioPath: z.string().optional(),
  mixedAudioPath: z.string().optional(),
  segments: z.array(transcriptSegmentSchema).default(() => []),
  speakerNames: z.record(z.string(), z.string()).default(() => ({})),
  diarizationNote: z.string().optional(),
  coverage: transcriptCoverageSchema.optional(),
  origin: meetingOriginSchema.optional(),
  transcript: z.string().default(""),
  summary: z.string().default(""),
  failureReason: z.string().optional(),
  failedStep: z.enum(["summary"]).optional(),
  importedFrom: z.string().optional(),
});
export type Meeting = z.infer<typeof meetingSchema>;

export function newMeeting(init: Partial<Meeting> & { title: string }): Meeting {
  return {
    id: newID(), scheduledAt: now(), pausedSeconds: 0, status: "scheduled",
    segments: [], speakerNames: {}, transcript: "", summary: "",
    ...init,
  };
}

export function playbackPath(meeting: Meeting, existingFile: (path: string) => boolean = existsSync): string | undefined {
  const candidates: string[] = [];
  if (meeting.mixedAudioPath !== undefined) candidates.push(meeting.mixedAudioPath);
  if (meeting.systemAudioPath !== undefined) {
    candidates.push(appendingPathExtension(deletingPathExtension(meeting.systemAudioPath), "mixed.m4a"));
  }
  if (meeting.micAudioPath !== undefined) candidates.push(meeting.micAudioPath);
  if (meeting.systemAudioPath !== undefined) candidates.push(meeting.systemAudioPath);
  return candidates.find(existingFile);
}

export function canReprocess(meeting: Meeting): boolean {
  if (meeting.status !== "failed" && meeting.status !== "done") return false;
  return [meeting.systemAudioPath, meeting.micAudioPath].some((path) => path !== undefined && existsSync(path));
}

export function reprocessesSummaryOnly(meeting: Meeting): boolean {
  if (meeting.status === "done") return true;
  const reason = meeting.failureReason;
  return meeting.failedStep === "summary" || (reason !== undefined && reason.startsWith(LEGACY_SUMMARY_FAILURE_PREFIX));
}

export function displayName(meeting: Meeting, label: string): string {
  return TranscriptMerger.resolve(label, meeting.speakerNames);
}

export function displaySegments(meeting: Meeting): TranscriptSegment[] {
  return meeting.segments.length === 0 ? parseLegacy(meeting.transcript) : meeting.segments;
}

export function speakerLabels(meeting: Meeting): string[] {
  const seen = new Set<string>();
  const labels: string[] = [];
  for (const segment of displaySegments(meeting)) {
    if (segment.speaker === undefined || seen.has(segment.speaker)) continue;
    seen.add(segment.speaker);
    labels.push(segment.speaker);
  }
  return labels;
}

export function transcriptionHint(meeting: Meeting): string {
  const parts: string[] = [];
  const trimmedTitle = trimWhitespacesAndNewlines(meeting.title);
  if (trimmedTitle !== "") parts.push(trimmedTitle);
  const names = Object.values(meeting.speakerNames)
    .map(trimWhitespacesAndNewlines)
    .filter((name) => name !== "")
    .sort(swiftCompare);
  if (names.length > 0) parts.push(`참석자: ${names.join(", ")}`);
  return parts.join(". ");
}

export function recordedAudio(init: { systemAudioPath?: string; micPath?: string; micStartOffset?: number }): RecordedAudio {
  return {
    ...(init.systemAudioPath === undefined ? {} : { systemAudioPath: init.systemAudioPath }),
    ...(init.micPath === undefined ? {} : { micPath: init.micPath }),
    micStartOffset: Math.max(0, init.micStartOffset ?? 0),
  };
}

export const SegmentLabel = {
  me: "나",
  otherSingle: "상대",
  other: (index: number) => `상대${index}`,
  unknown: (index: number) => `화자${index}`,
} as const;

const NUMBERED_SPEAKER = /^(상대|화자)\d+$/u;

export function namesSurvivingRetranscription(names: Record<string, string>): Record<string, string> {
  return Object.fromEntries(Object.entries(names).filter(([label]) => !NUMBERED_SPEAKER.test(label)));
}

export function parseLegacy(plainText: string): TranscriptSegment[] {
  const segments: TranscriptSegment[] = [];
  for (const line of splitLines(plainText, false)) {
    if (trimWhitespaces(line) === "") continue;
    const close = line.indexOf("]");
    if (!line.startsWith("[") || close < 0) {
      segments.push({ start: -1, end: -1, text: line });
      continue;
    }
    const parts = line.slice(1, close).split(":").filter((part) => part !== "");
    const numbers = parts.map(strictDouble).filter((value): value is number => value !== null);
    if (numbers.length !== parts.length || numbers.length === 0) {
      segments.push({ start: -1, end: -1, text: line });
      continue;
    }
    const start = numbers.reduce((total, value) => total * 60 + value, 0);
    let body = trimWhitespaces(line.slice(close + 1));
    let speaker: string | undefined;
    const colon = body.indexOf(":");
    if (colon >= 0) {
      const candidate = trimWhitespaces(body.slice(0, colon));
      if (candidate !== "" && characters(candidate).length <= 24 && !candidate.includes(" ")) {
        speaker = candidate;
        body = trimWhitespaces(body.slice(colon + 1));
      }
    }
    segments.push(speaker === undefined ? { start, end: start, text: body } : { speaker, start, end: start, text: body });
  }
  return segments;
}

export function isSeekable(segment: TranscriptSegment): boolean {
  return segment.start >= 0;
}

function merge(transcript: readonly TranscriptSegment[], diarization: readonly TranscriptSegment[]): TranscriptSegment[] {
  if (diarization.length === 0) return [...transcript];
  return transcript.map((segment) => {
    const merged = { ...segment };
    let bestOverlap = 0;
    for (const turn of diarization) {
      const overlap = Math.min(segment.end, turn.end) - Math.max(segment.start, turn.start);
      if (overlap > bestOverlap && turn.speaker !== undefined) {
        bestOverlap = overlap;
        merged.speaker = turn.speaker;
      }
    }
    return merged;
  });
}

function plainText(
  segments: readonly TranscriptSegment[], names: Record<string, string> = {}, gaps: readonly TranscriptGap[] = [],
): string {
  const rows = [
    ...segments.map((segment) => ({ at: segment.start, hole: 0, text: line(segment, names) })),
    ...gaps.map((gap) => ({
      at: gap.start, hole: 1,
      text: `[${minuteSecond(gap.start)}] ⟨전사 없음 · ${Math.trunc(rounded(gapDuration(gap)))}초⟩`,
    })),
  ];
  return rows
    .sort((left, right) => (left.at - right.at) || (left.hole - right.hole))
    .map((row) => row.text)
    .join("\n");
}

function line(segment: TranscriptSegment, names: Record<string, string>): string {
  const time = minuteSecond(segment.start);
  if (segment.speaker === undefined) return `[${time}] ${segment.text}`;
  return `[${time}] ${resolve(segment.speaker, names)}: ${segment.text}`;
}

function resolve(label: string, names: Record<string, string>): string {
  const name = Object.hasOwn(names, label) ? trimWhitespacesAndNewlines(names[label]!) : undefined;
  return name !== undefined && name !== "" ? name : label;
}

export const TranscriptMerger = { merge, plainText, resolve } as const;
