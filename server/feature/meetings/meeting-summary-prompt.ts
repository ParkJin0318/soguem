import { hasLoss, missingSeconds, type TranscriptCoverage } from "./transcript-coverage.ts";
import { rounded, swiftCompare, trimWhitespacesAndNewlines } from "../../../shared/strings.ts";
import { promptAsset, renderPrompt } from "../../../drivers/index.ts";
import summaryText from "./prompts/summary.md" with { type: "text" };
import gapsText from "./prompts/summary-gaps.md" with { type: "text" };
import dictionaryText from "./prompts/summary-dictionary.md" with { type: "text" };
import tailText from "./prompts/summary-tail.md" with { type: "text" };

const SUMMARY = promptAsset("summary", summaryText);
const GAPS = promptAsset("summary-gaps", gapsText);
const DICTIONARY = promptAsset("summary-dictionary", dictionaryText);
const TAIL = promptAsset("summary-tail", tailText);

function build(input: {
  title: string;
  transcript: string;
  glossary: string;
  speakerNames: Record<string, string>;
  coverage?: TranscriptCoverage | undefined;
  language?: string;
}): string {
  const { title, transcript, glossary, speakerNames, coverage } = input;
  const blocks = [renderPrompt(SUMMARY)];
  if (coverage !== undefined && hasLoss(coverage)) {
    blocks.push(renderPrompt(GAPS, { count: String(coverage.gaps.length), seconds: String(Math.trunc(rounded(missingSeconds(coverage)))) }));
  }
  const dictionary = correctionDictionary(glossary, speakerNames);
  if (dictionary.length > 0) blocks.push(renderPrompt(DICTIONARY, { terms: dictionary.join(", ") }));
  blocks.push(renderPrompt(TAIL, { language: languageName(input.language ?? "ko"), title, transcript }));
  return blocks.join("\n\n");
}

function languageName(code: string): string {
  const trimmed = trimWhitespacesAndNewlines(code);
  if (trimmed === "") return "한국어";
  try {
    return new Intl.DisplayNames([trimmed], { type: "language" }).of(trimmed) ?? trimmed;
  } catch {
    return trimmed;
  }
}

function correctionDictionary(glossary: string, speakerNames: Record<string, string>): string[] {
  const terms: string[] = [];
  const trimmed = trimWhitespacesAndNewlines(glossary);
  if (trimmed !== "") {
    terms.push(...trimmed.split(",").map(trimWhitespacesAndNewlines).filter((term) => term !== ""));
  }
  terms.push(...Object.values(speakerNames).map(trimWhitespacesAndNewlines).filter((name) => name !== ""));
  const seen = new Set<string>();
  return terms.sort(swiftCompare).filter((term) => {
    const key = term.normalize("NFC");
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
}

export const MeetingSummaryPrompt = { build } as const;
