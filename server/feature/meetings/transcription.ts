import { basename } from "node:path";
import { EchoFilter } from "./echo-filter.ts";
import { SegmentLabel, TranscriptMerger, type TranscriptSegment } from "./meeting.ts";
import type { AudioNormalizing, Diarizing, TrackProbing, Transcribing } from "./ports.ts";
import { failureReason, succeeded, type ProcessRunning } from "../../core/data/process-runner.ts";
import { expandTilde } from "../../core/data/home-path.ts";
import { TranscriptCoverage, hasLoss, missingSeconds, type TranscriptGap } from "./transcript-coverage.ts";
import { describeError, rounded, trimWhitespacesAndNewlines } from "../../../shared/strings.ts";
import { isJSONObject } from "../../../shared/trailing-json.ts";
import { t } from "../../../shared/i18n.ts";

export class SherpaDiarizer implements Diarizing {
  constructor(
    readonly scriptPath: string,
    readonly supportRoot: string,
    private readonly runner: ProcessRunning,
  ) {}

  async diarize(audioPath: string): Promise<TranscriptSegment[]> {
    const result = await this.runner.run("python3", [expandTilde(this.scriptPath), audioPath], {
      environment: { MEETING_DIARIZATION_ROOT: this.supportRoot },
      timeout: 3600,
    });
    if (!succeeded(result)) throw new Error(failureReason(result));
    let entries: unknown;
    try {
      entries = JSON.parse(result.stdout);
    } catch {
      return [];
    }
    if (!Array.isArray(entries) || !entries.every(isJSONObject)) return [];
    const turns: TranscriptSegment[] = [];
    for (const entry of entries) {
      const { speaker, start, end } = entry;
      if (typeof speaker !== "string" || typeof start !== "number" || typeof end !== "number") continue;
      turns.push({ speaker, start, end, text: "" });
    }
    return turns;
  }
}

const loopRatio = 0.5;
const loopMinimumLines = 4;
const overlapTolerance = 0.5;

function accept(
  recovered: readonly TranscriptSegment[], existing: readonly TranscriptSegment[], clips: readonly TranscriptGap[],
): TranscriptSegment[] {
  const grouped = new Map<number, TranscriptSegment[]>();
  for (const segment of recovered) {
    const middle = (segment.start + segment.end) / 2;
    const index = clips.findIndex((clip) => clip.start <= middle && middle <= clip.end);
    const group = grouped.get(index);
    if (group) {
      group.push(segment);
    } else {
      grouped.set(index, [segment]);
    }
  }
  const surviving = [...grouped.values()].filter((group) => !isLoop(group)).flat();

  return surviving
    .filter((candidate) => !existing.some((segment) => overlaps(candidate, segment)))
    .sort((left, right) => left.start - right.start);
}

function isLoop(segments: readonly TranscriptSegment[]): boolean {
  if (segments.length < loopMinimumLines) return false;
  const counts = new Map<string, number>();
  for (const segment of segments) {
    const key = trimWhitespacesAndNewlines(segment.text);
    counts.set(key, (counts.get(key) ?? 0) + 1);
  }
  const top = Math.max(...counts.values());
  return top / segments.length > loopRatio;
}

function overlaps(left: TranscriptSegment, right: TranscriptSegment): boolean {
  return Math.min(left.end, right.end) - Math.max(left.start, right.start) > overlapTolerance;
}

export const TranscriptRecovery = { accept, isLoop } as const;

const garbageMinimumTokens = 6;
const garbageMaximumDistinct = 2;
const GARBAGE_RUN = /(.{1,12}?)\1{5,}/u;
const LETTER = /[\p{L}\p{N}]/u;

export const TranscriptGarbage = {
  isGarbage(text: string): boolean {
    const trimmed = trimWhitespacesAndNewlines(text);
    if (trimmed === "") return false;
    if (!LETTER.test(trimmed)) return true;
    const tokens = trimmed.split(/[\s,.!?·…]+/u).filter((token) => token !== "");
    if (tokens.length >= garbageMinimumTokens && new Set(tokens).size <= garbageMaximumDistinct) return true;
    return GARBAGE_RUN.test(trimmed.replace(/\s+/gu, ""));
  },

  drop(segments: readonly TranscriptSegment[]): { kept: TranscriptSegment[]; dropped: number } {
    const kept = segments.filter((segment) => !TranscriptGarbage.isGarbage(segment.text));
    return { kept, dropped: segments.length - kept.length };
  },

  note(dropped: number): string | undefined {
    return dropped > 0
      ? t("Treated {dropped, plural, one {# unreadable line} other {# unreadable lines}} as gaps and transcribed again.", { dropped })
      : undefined;
  },
} as const;

export const TranscriptRepeats = {
  fold(segments: readonly TranscriptSegment[]): { kept: TranscriptSegment[]; folded: number } {
    const kept: TranscriptSegment[] = [];
    let folded = 0;
    for (const segment of segments) {
      const last = kept.at(-1);
      if (last !== undefined && last.speaker === segment.speaker
        && trimWhitespacesAndNewlines(last.text) === trimWhitespacesAndNewlines(segment.text)) {
        folded += 1;
        continue;
      }
      kept.push(segment);
    }
    return { kept, folded };
  },

  note(folded: number): string | undefined {
    if (!(folded > 0)) return undefined;
    return t("Folded {folded, plural, one {# line} other {# lines}} repeating the same sentence in a row into one.", { folded });
  },
} as const;

export interface TranscriptionResult {
  segments: TranscriptSegment[];
  diarizationNote?: string;
  coverage?: TranscriptCoverage;
}

interface Refill {
  segments: TranscriptSegment[];
  seconds: number;
  clips: number;
}

interface SpokenTrack {
  segments: TranscriptSegment[];
  turns: TranscriptSegment[];
}

function relabel(turns: readonly TranscriptSegment[], raw: readonly TranscriptSegment[]): TranscriptSegment[] {
  if (turns.length === 0) {
    return raw.map((segment) => ({ speaker: SegmentLabel.otherSingle, start: segment.start, end: segment.end, text: segment.text }));
  }
  return TranscriptMerger.merge(raw, turns);
}

export class LocalTranscriptionPipeline {
  readonly transcriber: Transcribing;
  readonly diarizer: Diarizing | undefined;
  readonly probe: TrackProbing;
  readonly glossary: string;
  readonly normalizer: AudioNormalizing | undefined;

  constructor(init: { transcriber: Transcribing; diarizer?: Diarizing; probe: TrackProbing; glossary?: string; normalizer?: AudioNormalizing }) {
    this.transcriber = init.transcriber;
    this.diarizer = init.diarizer;
    this.probe = init.probe;
    this.glossary = init.glossary ?? "";
    this.normalizer = init.normalizer;
  }

  async run(input: {
    mixed: string; system?: string; mic?: string; micStartOffset?: number; hint?: string;
    normalize?: boolean;
  }): Promise<TranscriptionResult> {
    const notes: string[] = [];
    const normalized = input.normalize === true ? await this.normalizeTracks([input.mixed, input.system, input.mic], notes) : new Map<string, string>();
    try {
      return await this.transcribeTracks(input, notes, (path) => normalized.get(path) ?? path);
    } finally {
      for (const copy of normalized.values()) this.normalizer?.discard(copy);
    }
  }

  private async normalizeTracks(paths: readonly (string | undefined)[], notes: string[]): Promise<Map<string, string>> {
    const copies = new Map<string, string>();
    if (this.normalizer === undefined) {
      notes.push(t("There's no tool to even out the volume, so the original audio was transcribed."));
      return copies;
    }
    for (const path of new Set(paths.filter((value): value is string => value !== undefined))) {
      try {
        copies.set(path, await this.normalizer.normalize(path));
      } catch (error) {
        notes.push(t("Couldn't even out the volume of {path}, so the original was transcribed: {error}.", { path: basename(path), error: describeError(error) }));
      }
    }
    if (copies.size > 0) notes.push(t("Transcribed from a copy with the volume evened out."));
    return copies;
  }

  private async transcribeTracks(
    input: { mixed: string; system?: string; mic?: string; micStartOffset?: number; hint?: string },
    notes: string[], source: (path: string) => string,
  ): Promise<TranscriptionResult> {
    const { mixed, system, mic } = input;
    const micStartOffset = input.micStartOffset ?? 0;
    const online = await this.probe.hasSpeech(system);
    const context = this.decodingHint(input.hint);
    const duration = await this.probe.duration(mixed);
    let garbage = 0;
    const firstPass = async (path: string): Promise<TranscriptSegment[]> => {
      const { kept, dropped } = TranscriptGarbage.drop(await this.transcriber.transcribe(source(path), context));
      garbage += dropped;
      return kept;
    };

    if (!online || system === undefined) {
      const transcript = await firstPass(mixed);
      const turns = await this.diarize(mic ?? mixed, SegmentLabel.unknown, notes);
      let merged = TranscriptMerger.merge(transcript, turns);
      const garbageNote = TranscriptGarbage.note(garbage);
      if (garbageNote !== undefined) notes.push(garbageNote);
      const refilled = await this.recover(source(mixed), context, merged, duration, (raw) => TranscriptMerger.merge(raw, turns));
      merged = refilled.segments;
      const note = recoveryNote(refilled);
      if (note !== undefined) notes.push(note);
      return this.finish(merged, notes, duration, refilled.seconds);
    }

    const spoken = await this.transcribeOther(system, notes, firstPass);
    const others = spoken.segments;
    const segments = [...others];

    if (mic !== undefined) {
      const mine = (await firstPass(mic)).map((segment): TranscriptSegment => ({
        speaker: SegmentLabel.me,
        start: segment.start + micStartOffset,
        end: segment.end + micStartOffset,
        text: segment.text,
      }));
      const echo = EchoFilter.fold(mine, others);
      const note = EchoFilter.note(echo.folded);
      if (note !== undefined) notes.push(note);
      segments.push(...echo.kept);
    }
    if (segments.length === 0) notes.push(t("Found no speech in either track."));
    let ordered = [...segments].sort((left, right) => left.start - right.start);
    const garbageNote = TranscriptGarbage.note(garbage);
    if (garbageNote !== undefined) notes.push(garbageNote);

    const refilled = await this.recover(source(system), context, ordered, duration, (raw) => relabel(spoken.turns, raw));
    ordered = refilled.segments;
    const note = recoveryNote(refilled);
    if (note !== undefined) notes.push(note);
    return this.finish(ordered, notes, duration, refilled.seconds);
  }

  private finish(segments: TranscriptSegment[], notes: readonly string[], duration: number | undefined, recovered: number): TranscriptionResult {
    const measured = this.coverage(segments, duration, recovered);
    const repeats = TranscriptRepeats.fold(segments);
    const all = [...notes];
    const note = TranscriptRepeats.note(repeats.folded);
    if (note !== undefined) all.push(note);
    return {
      segments: repeats.kept,
      ...(all.length === 0 ? {} : { diarizationNote: all.join(" ") }),
      ...(measured === undefined ? {} : { coverage: measured }),
    };
  }

  private coverage(segments: readonly TranscriptSegment[], duration: number | undefined, recovered = 0): TranscriptCoverage | undefined {
    if (duration === undefined || segments.length === 0) return undefined;
    return TranscriptCoverage.measure(segments, duration, TranscriptCoverage.minimumGap, recovered);
  }

  private async recover(
    path: string, hint: string | undefined, existing: TranscriptSegment[], duration: number | undefined,
    label: (raw: TranscriptSegment[]) => TranscriptSegment[],
  ): Promise<Refill> {
    const empty: Refill = { segments: existing, seconds: 0, clips: 0 };
    if (duration === undefined || existing.length === 0) return empty;
    const measured = TranscriptCoverage.measure(existing, duration);
    if (measured === undefined || !hasLoss(measured)) return empty;

    let raw: TranscriptSegment[];
    try {
      raw = (await this.transcriber.transcribeClips?.(path, hint, measured.gaps)) ?? [];
    } catch {
      return empty;
    }
    const kept = TranscriptRecovery.accept(label(raw), existing, measured.gaps);
    if (kept.length === 0) return empty;

    const merged = [...existing, ...kept].sort((left, right) => left.start - right.start);
    const after = TranscriptCoverage.measure(merged, duration);
    const regained = Math.max(0, missingSeconds(measured) - (after === undefined ? 0 : missingSeconds(after)));
    return { segments: merged, seconds: regained, clips: measured.gaps.length };
  }

  private decodingHint(meetingHint: string | undefined): string | undefined {
    const parts: string[] = [];
    if (meetingHint !== undefined && meetingHint !== "") parts.push(meetingHint);
    const terms = trimWhitespacesAndNewlines(this.glossary);
    if (terms !== "") parts.push(`용어: ${terms}`);
    return parts.length === 0 ? undefined : parts.join(". ");
  }

  private async transcribeOther(system: string, notes: string[], firstPass: (path: string) => Promise<TranscriptSegment[]>): Promise<SpokenTrack> {
    const transcript = await firstPass(system);
    if (this.diarizer === undefined) {
      notes.push(t("There's no speaker diarization script, so the other side was treated as one person."));
      return { segments: relabel([], transcript), turns: [] };
    }
    const turns = await this.diarize(system, SegmentLabel.other, notes);
    return { segments: relabel(turns, transcript), turns };
  }

  private async diarize(path: string | undefined, relabelSpeaker: (index: number) => string, notes: string[]): Promise<TranscriptSegment[]> {
    if (this.diarizer === undefined) {
      notes.push(t("Skipped because no speaker diarization script is set."));
      return [];
    }
    if (path === undefined) {
      notes.push(t("There's no source track for speaker diarization."));
      return [];
    }
    let turns: TranscriptSegment[];
    try {
      turns = await this.diarizer.diarize(path);
    } catch (error) {
      notes.push(t("Speaker diarization failed: {error}.", { error: describeError(error) }));
      return [];
    }
    if (turns.length === 0) {
      notes.push(t("Speaker diarization found no speech in {path}.", { path: basename(path) }));
      return [];
    }
    const mapping = new Map<string, string>();
    return turns.map((turn) => {
      if (turn.speaker === undefined) return turn;
      if (!mapping.has(turn.speaker)) mapping.set(turn.speaker, relabelSpeaker(mapping.size + 1));
      return { ...turn, speaker: mapping.get(turn.speaker)! };
    });
  }
}

function recoveryNote(refill: Refill): string | undefined {
  if (!(refill.seconds >= 1)) return undefined;
  return t("Transcribing again filled {seconds, plural, one {# second} other {# seconds}} of the {clips, plural, one {# gap} other {# gaps}} the first pass left.", { seconds: Math.trunc(rounded(refill.seconds)), clips: refill.clips });
}
