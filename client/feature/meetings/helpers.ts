import type { RecordingClock, TranscriptLine } from "../../../shared/protocol/meetings.ts";
import { timerText } from "../../../shared/time-text.ts";

export function playerTimeText(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds < 0) return "00:00";
  return timerText(Math.round(seconds));
}

export function elapsedSeconds(clock: RecordingClock, nowMs: number): number {
  const wall = (nowMs - Date.parse(clock.startedAt)) / 1000;
  const pausing = clock.pausedSince === undefined ? 0 : Math.max(0, (nowMs - Date.parse(clock.pausedSince)) / 1000);
  return Math.max(0, wall - clock.pausedSeconds - pausing);
}

function folded(text: string): string {
  return text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
}

export function filterTranscript(lines: readonly TranscriptLine[], query: string): readonly TranscriptLine[] {
  const trimmed = query.replace(/^[ \t]+|[ \t]+$/g, "");
  if (trimmed === "") return lines;
  const needle = folded(trimmed);
  return lines.filter((line) =>
    line.kind === "spoken" && (folded(line.text).includes(needle) || (line.speakerName !== undefined && folded(line.speakerName).includes(needle))));
}

export function spokenCount(lines: readonly TranscriptLine[]): number {
  let count = 0;
  for (const line of lines) if (line.kind === "spoken") count += 1;
  return count;
}

export function playingIndex(lines: readonly TranscriptLine[], time: number): number | undefined {
  let found: number | undefined;
  for (const line of lines) {
    if (line.kind !== "spoken" || !line.seekable) continue;
    if (line.start <= time) found = line.index;
  }
  return found;
}

export function jumpIndex(lines: readonly TranscriptLine[], seconds: number): number | undefined {
  return playingIndex(lines, seconds + 0.5);
}

export function fileURL(path: string): string {
  return `file://${path.split("/").map(encodeURIComponent).join("/")}`;
}
