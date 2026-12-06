import type { TranscriptSegment } from "./meeting.ts";
import { characters } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";

const similarityThreshold = 0.8;
const minimumLength = 12;
const tolerance = 5;

export interface EchoFoldResult {
  kept: TranscriptSegment[];
  folded: number;
}

function fold(mic: readonly TranscriptSegment[], other: readonly TranscriptSegment[]): EchoFoldResult {
  if (mic.length === 0 || other.length === 0) return { kept: [...mic], folded: 0 };
  const others = other
    .map((segment) => ({ segment, grams: bigrams(normalize(segment.text)) }))
    .sort((left, right) => left.segment.start - right.segment.start);

  const kept: TranscriptSegment[] = [];
  let folded = 0;
  for (const segment of mic) {
    const text = normalize(segment.text);
    if (text.length < minimumLength) {
      kept.push(segment);
      continue;
    }
    const nearby = new Set<string>();
    for (const entry of others) {
      if (!(entry.segment.start - tolerance <= segment.end)) break;
      if (!(entry.segment.end + tolerance >= segment.start)) continue;
      for (const gram of entry.grams) nearby.add(gram);
    }
    if (containment(bigrams(text), nearby) >= similarityThreshold) {
      folded += 1;
    } else {
      kept.push(segment);
    }
  }
  return { kept, folded };
}

function note(folded: number): string | undefined {
  if (!(folded > 0)) return undefined;
  return t("The mic track also picked up speaker audio, so {folded, plural, one {# duplicate line} other {# duplicate lines}} {folded, plural, one {was} other {were}} folded.", { folded });
}

function normalize(text: string): string[] {
  return characters(text.toLowerCase()).filter((character) => /^(?:\p{Alphabetic}|\p{N})/u.test(character));
}

function bigrams(chars: readonly string[]): Set<string> {
  const grams = new Set<string>();
  for (let index = 0; index + 1 < chars.length; index += 1) grams.add(`${chars[index]}\u0000${chars[index + 1]}`);
  return grams;
}

function containment(mine: Set<string>, others: Set<string>): number {
  if (mine.size === 0) return 0;
  let shared = 0;
  for (const gram of mine) if (others.has(gram)) shared += 1;
  return shared / mine.size;
}

export const EchoFilter = { fold, note } as const;
