import { z } from "zod";
import type { TranscriptSegment } from "./meeting.ts";
import { rounded } from "../../../shared/strings.ts";
import { timerText } from "../../../shared/time-text.ts";
import { t } from "../../../shared/i18n.ts";

export const transcriptGapSchema = z.object({
  start: z.number(),
  end: z.number(),
});
export type TranscriptGap = z.infer<typeof transcriptGapSchema>;

export function gapDuration(gap: TranscriptGap): number {
  return Math.max(0, gap.end - gap.start);
}

export function gapLabel(gap: TranscriptGap): string {
  const seconds = Math.trunc(rounded(gapDuration(gap)));
  return t("{start} – {end} · No transcript for {seconds, plural, one {# second} other {# seconds}}", { start: timerText(gap.start), end: timerText(gap.end), seconds });
}

export const transcriptCoverageSchema = z.object({
  duration: z.number(),
  gaps: z.array(transcriptGapSchema).default(() => []),
  recoveredSeconds: z.number().default(0),
});
export type TranscriptCoverage = z.infer<typeof transcriptCoverageSchema>;

export function missingSeconds(coverage: TranscriptCoverage): number {
  return coverage.gaps.reduce((sum, gap) => sum + gapDuration(gap), 0);
}

export function missingRatio(coverage: TranscriptCoverage): number {
  if (!(coverage.duration > 0)) return 0;
  return Math.min(1, missingSeconds(coverage) / coverage.duration);
}

export function hasLoss(coverage: TranscriptCoverage): boolean {
  return coverage.gaps.length > 0;
}

export function coverageNote(coverage: TranscriptCoverage): string | undefined {
  const parts: string[] = [];
  if (hasLoss(coverage)) {
    const percent = Math.trunc(rounded(missingRatio(coverage) * 100));
    const missing = Math.trunc(rounded(missingSeconds(coverage)));
    const total = Math.trunc(rounded(coverage.duration));
    parts.push(t("The transcript is missing {missing, plural, one {# second} other {# seconds}} in {gapsCount, plural, one {# place} other {# places}}, {percent}% of {total, plural, one {# second} other {# seconds}} in total.", { missing, gapsCount: coverage.gaps.length, percent, total }));
  }
  if (coverage.recoveredSeconds >= 1) {
    const recovered = Math.trunc(rounded(coverage.recoveredSeconds));
    parts.push(t("Transcribing again filled {recovered, plural, one {# missing second} other {# missing seconds}}.", { recovered }));
  }
  return parts.length === 0 ? undefined : parts.join(" ");
}


function measure(
  segments: readonly TranscriptSegment[], duration: number,
  minimumGap: number = TranscriptCoverage.minimumGap, recoveredSeconds = 0,
): TranscriptCoverage | undefined {
  if (!(duration > 0)) return undefined;
  const gaps: TranscriptGap[] = [];
  let cursor = 0;
  for (const segment of [...segments].sort((left, right) => left.start - right.start)) {
    if (segment.start - cursor >= minimumGap) gaps.push({ start: cursor, end: segment.start });
    cursor = Math.max(cursor, segment.end);
  }
  if (duration - cursor >= minimumGap) gaps.push({ start: cursor, end: duration });
  return { duration, gaps, recoveredSeconds };
}

export const TranscriptCoverage = {
  minimumGap: 10,
  measure,
} as const;
