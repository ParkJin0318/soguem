import { fromISO } from "../../../shared/time.ts";
import { TranscriptMerger, displayName, displaySegments, speakerLabels, type Meeting } from "./meeting.ts";
import { coverageNote, gapLabel } from "./transcript-coverage.ts";
import { strictInt } from "../../../shared/strings.ts";
import { localDayStamp, localMinuteStamp } from "../../../shared/time-text.ts";
import { t } from "../../../shared/i18n.ts";

const timeLinkScheme = "meeting-time";

function transcriptText(meeting: Meeting): string {
  return TranscriptMerger.plainText(displaySegments(meeting), meeting.speakerNames);
}

function markdown(meeting: Meeting): string {
  const lines = [`# ${meeting.title}`, ""];
  lines.push(t("- Date: {meeting}", { meeting: localMinuteStamp(startOf(meeting)) }));
  const duration = durationText(meeting);
  if (duration !== undefined) lines.push(t("- Length: {duration}", { duration }));
  const speakers = speakerLabels(meeting).map((label) => displayName(meeting, label));
  if (speakers.length > 0) lines.push(t("- Speakers: {speakers}", { speakers: speakers.join(", ") }));
  if (meeting.diarizationNote !== undefined) lines.push(t("- Speaker diarization: {diarizationNote}", { diarizationNote: meeting.diarizationNote }));
  const note = meeting.coverage === undefined ? undefined : coverageNote(meeting.coverage);
  if (meeting.coverage !== undefined && note !== undefined) {
    lines.push(t("- Missing transcript: {note}", { note }));
    for (const gap of meeting.coverage.gaps) lines.push(`  - ${gapLabel(gap)}`);
  }
  lines.push("");

  if (meeting.summary !== "") lines.push(t("## Summary"), "", meeting.summary, "");
  const transcript = transcriptText(meeting);
  if (transcript !== "") lines.push(t("## Transcript"), "", transcript, "");
  return lines.join("\n");
}

function slug(meeting: Meeting): string {
  const date = localDayStamp(startOf(meeting));
  const title = meeting.title
    .normalize("NFC")
    .split(/[^\p{L}\p{M}\p{N}\p{Zs}\t]/u)
    .join(" ")
    .split(" ")
    .filter((part) => part !== "")
    .join("-");
  return title === "" ? date : `${date}-${title}`;
}

function fileName(meeting: Meeting): string {
  return `${slug(meeting)}.md`;
}

function linkTimecodes(text: string): string {
  return text.replace(/\[((?:\d{1,2}:)?\d{1,2}:\d{2})\](?!\()/g, (whole: string, label: string) => {
    const seconds = parseTimecode(label);
    return seconds === undefined ? whole : `[${label}](${timeLinkScheme}:${Math.trunc(seconds)})`;
  });
}

function parseTimecode(text: string): number | undefined {
  const parts = text.split(":").filter((part) => part !== "");
  if (parts.length !== 2 && parts.length !== 3) return undefined;
  const numbers: number[] = [];
  for (const part of parts) {
    const value = strictInt(part);
    if (value === null) return undefined;
    numbers.push(value);
  }
  return parts.length === 2
    ? numbers[0]! * 60 + numbers[1]!
    : numbers[0]! * 3600 + numbers[1]! * 60 + numbers[2]!;
}

function durationSeconds(meeting: Meeting): number | undefined {
  if (meeting.startedAt === undefined || meeting.endedAt === undefined) return undefined;
  const elapsed = (fromISO(meeting.endedAt).getTime() - fromISO(meeting.startedAt).getTime()) / 1000;
  return Math.trunc(Math.max(0, elapsed - meeting.pausedSeconds));
}

function durationText(meeting: Meeting): string | undefined {
  const total = durationSeconds(meeting);
  if (total === undefined) return undefined;
  const minutes = Math.trunc(total / 60);
  return minutes >= 60
    ? t("{minutes} hr {minutes2} min", { minutes: Math.trunc(minutes / 60), minutes2: minutes % 60 })
    : t("{minutes} min", { minutes });
}

function startOf(meeting: Meeting): Date {
  return fromISO(meeting.startedAt ?? meeting.scheduledAt);
}

export const MeetingDocument = {
  timeLinkScheme, transcriptText, markdown, slug, fileName, linkTimecodes, durationSeconds, durationText, startOf,
} as const;
