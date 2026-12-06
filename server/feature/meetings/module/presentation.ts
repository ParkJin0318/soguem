import type { DiarizationSetup } from "../diarization-setup.ts";
import { setupInSettings } from "../environment-setup.ts";
import { MeetingDocument } from "../meeting-document.ts";
import { MeetingList, summaryPreview, type MeetingRow } from "../meeting-list.ts";
import { canReprocess, displayName, displaySegments, isSeekable, playbackPath, reprocessesSummaryOnly, speakerLabels, type Meeting, type TranscriptSegment } from "../meeting.ts";
import { type MeetingStatus } from "../../../../shared/models/meeting-status.ts";
import { coverageNote, gapLabel, missingRatio, type TranscriptGap } from "../transcript-coverage.ts";
import { fromISO } from "../../../../shared/time.ts";
import { lastPathComponent } from "../../../../shared/strings.ts";
import {
  MEETING_TIME_LINK_PREFIX, type DiarizationStatus, type MeetingChip, type MeetingDetail,
  type MeetingItemRow, type MeetingListRow, type RecordingHealth, type RecordingPhase, type RecordingTrack,
  type RecordingTrackState, type SpeakerColor, type SpeakerEntry, type TranscriptLine,
} from "../../../../shared/protocol/meetings.ts";
import { STALL_SECONDS, type RecordingHealthState } from "./recording-health.ts";
import type { AppMeeting, AppMeetingDocument, AppMeetingExport, AppMeetingPart } from "../../../../tools/src/app/protocol.ts";
import { localDayTime, minuteSecond } from "../../../../shared/time-text.ts";
import { t } from "../../../../shared/i18n.ts";

function statusChip(status: MeetingStatus): MeetingChip {
  switch (status) {
    case "scheduled": return { label: t("Scheduled"), role: "neutral" };
    case "recording": return { label: t({ message: "Recording", context: "meetings" }), role: "accent" };
    case "transcribing":
    case "summarizing": return { label: t("Processing"), role: "blue" };
    case "done": return { label: t("Done"), role: "green" };
    case "failed": return { label: t("Failed"), role: "red" };
  }
}

const IDENTITY_PALETTE: readonly SpeakerColor[] = ["blue", "green", "orange", "purple", "red"];

function speakerColor(label: string): SpeakerColor {
  let hash = 0;
  for (const scalar of label) hash = (Math.imul(hash, 31) + scalar.codePointAt(0)!) & 0xffff;
  return IDENTITY_PALETTE[hash % IDENTITY_PALETTE.length]!;
}

export function rowModel(meeting: Meeting): Omit<MeetingItemRow, "rev"> {
  const parts = [localDayTime(fromISO(meeting.scheduledAt))];
  const duration = MeetingDocument.durationText(meeting);
  if (duration !== undefined) parts.push(duration);
  const speakers = new Set(meeting.segments.flatMap((segment) => (segment.speaker === undefined ? [] : [segment.speaker]))).size;
  if (speakers > 0) parts.push(t("{speakers, plural, one {# speaker} other {# speakers}}", { speakers }));
  const preview = summaryPreview(meeting);
  const loss = lossLabel(meeting);
  return {
    kind: "meeting", id: meeting.id, title: meeting.title, status: meeting.status,
    chip: statusChip(meeting.status), showsChip: meeting.status !== "done",
    metaText: parts.join(" · "),
    ...(preview === undefined ? {} : { preview }),
    ...(loss === undefined ? {} : { lossLabel: loss }),
  };
}

export const LOSS_LABEL_RATIO = 0.1;

function lossLabel(meeting: Meeting): string | undefined {
  if (meeting.coverage === undefined) return undefined;
  const ratio = missingRatio(meeting.coverage);
  return ratio >= LOSS_LABEL_RATIO
    ? t("{ratio}% of transcript missing", { ratio: Math.round(ratio * 100) })
    : undefined;
}

const normalizeRetry = () => ({
  label: t("Even out volume and transcribe again"),
  help: t("Transcribes again from a copy with the volume evened out, to bring up quiet voices. Playback and storage keep the original."),
});

export function listRows(meetings: readonly Meeting[], model: (meeting: Meeting) => MeetingItemRow, now: Date = new Date()): MeetingListRow[] {
  const rows: MeetingListRow[] = [];
  let sawHeader = false;
  for (const row of MeetingList.rows(meetings, now) as MeetingRow[]) {
    if (row.kind === "header") {
      rows.push({ kind: "header", id: MeetingList.rowID(row), title: row.title, isFirst: !sawHeader });
      sawHeader = true;
    } else {
      rows.push(model(row.meeting));
    }
  }
  return rows;
}

function hasContent(meeting: Meeting): boolean {
  return meeting.summary !== "" || meeting.transcript !== "" || meeting.segments.length > 0;
}

function statusGuidance(meeting: Meeting): string | undefined {
  switch (meeting.status) {
    case "scheduled":
      return t("This meeting was never recorded. If you don't need it, remove it with the Delete button above.");
    case "transcribing":
      return hasContent(meeting)
        ? t("This is the previous transcript. A new transcript is being made and will replace it when done.")
        : t("Transcribing. The summary and transcript appear when it's done.");
    case "summarizing":
      return t("Writing the summary.");
    case "recording":
    case "done":
    case "failed":
      return undefined;
  }
}

function timeText(segment: TranscriptSegment): string {
  if (!isSeekable(segment)) return "--:--";
  return minuteSecond(segment.start);
}

function transcriptLines(meeting: Meeting): TranscriptLine[] {
  const spoken = displaySegments(meeting).map((segment, index): TranscriptLine => ({
    kind: "spoken", index, time: timeText(segment), start: segment.start, seekable: isSeekable(segment),
    ...(segment.speaker === undefined
      ? {}
      : { speaker: segment.speaker, speakerName: displayName(meeting, segment.speaker), color: speakerColor(segment.speaker) }),
    text: segment.text,
  }));
  const gaps = meeting.coverage?.gaps ?? [];
  if (gaps.length === 0) return spoken;
  const missing = (gap: TranscriptGap, offset: number): TranscriptLine =>
    ({ kind: "missing", index: -(offset + 1), start: gap.start, label: gapLabel(gap) });
  const result: TranscriptLine[] = [];
  let next = 0;
  for (const line of spoken) {
    while (next < gaps.length && gaps[next]!.start <= line.start) {
      result.push(missing(gaps[next]!, next));
      next += 1;
    }
    result.push(line);
  }
  for (; next < gaps.length; next += 1) result.push(missing(gaps[next]!, next));
  return result;
}

function speakerEntries(meeting: Meeting, labels: readonly string[]): SpeakerEntry[] {
  return labels.map((label) => ({
    label, color: speakerColor(label),
    name: Object.hasOwn(meeting.speakerNames, label) ? meeting.speakerNames[label]! : "",
    placeholder: t("Attendee name"),
  }));
}

function summaryDocument(meeting: Meeting): { markdown?: string } {
  return meeting.summary === "" ? {} : { markdown: linkTimecodes(meeting.summary) };
}

function linkTimecodes(markdown: string): string {
  return MeetingDocument.linkTimecodes(markdown).replaceAll(`](${MeetingDocument.timeLinkScheme}:`, `](${MEETING_TIME_LINK_PREFIX}`);
}

export function meetingDetail(meeting: Meeting): MeetingDetail {
  const parts = [localDayTime(fromISO(meeting.startedAt ?? meeting.scheduledAt))];
  const duration = MeetingDocument.durationText(meeting);
  if (duration !== undefined) parts.push(duration);
  const labels = speakerLabels(meeting);
  if (labels.length > 0) parts.push(labels.map((label) => displayName(meeting, label)).join(", "));
  if (meeting.importedFrom !== undefined) {
    parts.push(t("Imported from {importedFrom}", { importedFrom: lastPathComponent(meeting.importedFrom) }));
  }

  const reprocessable = canReprocess(meeting);
  const summaryOnly = reprocessesSummaryOnly(meeting);
  const guidance = statusGuidance(meeting);
  const note = meeting.coverage === undefined ? undefined : coverageNote(meeting.coverage);
  const audioPath = playbackPath(meeting);
  return {
    id: meeting.id, title: meeting.title, status: meeting.status, chip: statusChip(meeting.status),
    metaText: parts.join(" · "),
    ...(guidance === undefined ? {} : { guidance }),
    ...(meeting.failureReason === undefined
      ? {}
      : {
        failure: {
          reason: meeting.failureReason,
          ...(reprocessable
            ? {
              retry: summaryOnly
                ? {
                  label: t("Summarize again"),
                  help: t("Keeps the transcript and writes only the summary again."),
                }
                : {
                  label: t("Process again"),
                  help: t("Processes again from transcription, using the remaining recording files."),
                },
            }
            : {}),
        },
      }),
    hasContent: hasContent(meeting),
    canReprocess: reprocessable,
    ...(reprocessable ? { normalizeRetry: normalizeRetry() } : {}),
    hasSummary: meeting.summary !== "",
    hasTranscript: MeetingDocument.transcriptText(meeting) !== "",
    summary: summaryDocument(meeting),
    transcript: {
      lines: transcriptLines(meeting),
      ...(meeting.diarizationNote === undefined
        ? {}
        : { diarizationNote: t("Speaker diarization skipped: {diarizationNote}", { diarizationNote: meeting.diarizationNote }) }),
      ...(note === undefined ? {} : { coverageNote: note }),
      speakers: speakerEntries(meeting, labels),
    },
    ...(audioPath === undefined ? {} : { audioPath }),
  };
}

export function diarizationStatus(setup: DiarizationSetup): DiarizationStatus {
  return {
    isReady: setup.isReady,
    status: setup.isReady ? t({ message: "Ready", context: "meetings" }) : t("Not installed"),
    ...(setup.isReady ? {} : { detail: setupInSettings() }),
    help: t("When installed, multiple people on the other side are told apart, and in-person meetings are split by speaker too. Without it, everyone on the other side of an online call is treated as one person and in-person meetings aren't split by speaker."),
  };
}

const trackLabels = (): Record<RecordingTrackState, string> => ({ active: t("Sound coming in"), quiet: t("Quiet"), lost: t("Lost") });

function track(name: string, state: RecordingTrackState): RecordingTrack {
  return { name, state, label: trackLabels()[state] };
}

export function recordingHealth(phase: RecordingPhase, state: RecordingHealthState | undefined): RecordingHealth | undefined {
  switch (phase) {
    case "idle": return undefined;
    case "starting": return { level: "ok", label: t("Getting ready to record"), brief: t("Preparing"), tracks: [] };
    case "finishing": return { level: "ok", label: t("Finishing the recording"), brief: t("Finishing"), tracks: [] };
    case "paused":
    case "recording": break;
  }
  if (state?.condition === "interrupted") {
    return {
      level: "error", label: t("Recording stopped"),
      detail: t("The recorder quit unexpectedly. Click [Stop recording] to close this meeting, then start again."),
      tracks: [],
    };
  }
  const system = state?.systemActive === undefined ? [] : [track(t("Other side"), state.systemActive ? "active" : "quiet")];
  if (state?.condition === "micLost") {
    return {
      level: "error", label: t("Mic input lost"),
      detail: t("Nothing has come from the mic for over {STALL_SECONDS} seconds. The input device may have changed or disconnected. The app may be trying to turn the mic back on. If this continues, stop the recording and start again.", { STALL_SECONDS }),
      tracks: [track(t("Mic"), "lost"), ...system],
    };
  }
  if (state?.condition === "micGaveUp") {
    return {
      level: "error", label: t("Gave up on mic recording"),
      detail: t("The mic wouldn't turn back on after several tries, so mic audio isn't being recorded. Check your input device, then click [Try again] on the meeting screen."),
      retryMic: true,
      tracks: [track(t("Mic"), "lost"), ...system],
    };
  }
  if (phase === "paused") return { level: "ok", label: t("Paused"), brief: t({ message: "Paused", context: "meetings" }), tracks: [] };
  if (state === undefined) return { level: "ok", label: t({ message: "Recording", context: "meetings-2" }), tracks: [] };
  return {
    level: "ok", label: t("Recording normally"),
    tracks: [track(t("Mic"), state.micActive ? "active" : "quiet"), ...system],
  };
}

export function appMeeting(meeting: Meeting): AppMeeting {
  const value: AppMeeting = {
    id: meeting.id,
    title: meeting.title,
    status: meeting.status,
    scheduledAt: meeting.scheduledAt,
    hasSummary: meeting.summary !== "",
    hasTranscript: meeting.segments.length > 0 || meeting.transcript !== "",
  };
  if (meeting.startedAt !== undefined) value.startedAt = meeting.startedAt;
  if (meeting.endedAt !== undefined) value.endedAt = meeting.endedAt;
  const duration = MeetingDocument.durationSeconds(meeting);
  if (duration !== undefined) value.durationSeconds = duration;
  return value;
}

export function appMeetingDocument(meeting: Meeting, part: AppMeetingPart): AppMeetingDocument {
  const { summary } = meeting;
  const transcript = part === "summary" ? "" : MeetingDocument.transcriptText(meeting);
  const text = part === "summary" ? summary
    : part === "transcript" ? transcript
    : [summary === "" ? "" : `## 요약\n\n${summary}`, transcript === "" ? "" : `## 전사\n\n${transcript}`].filter((section) => section !== "").join("\n\n");
  return {
    meeting: appMeeting(meeting),
    speakers: speakerLabels(meeting).map((label) => {
      const name = meeting.speakerNames[label];
      return name === undefined || name === "" ? { label } : { label, name };
    }),
    text,
  };
}

export function appMeetingExport(meeting: Meeting): AppMeetingExport {
  return { meeting: appMeeting(meeting), fileName: MeetingDocument.fileName(meeting), markdown: MeetingDocument.markdown(meeting) };
}
