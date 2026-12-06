import type { ConversationItem } from "../../../shared/session/conversation-model.ts";
import { promptAsset, renderPrompt } from "../../../drivers/index.ts";
import compactLanguageText from "./prompts/compact-language.md" with { type: "text" };

const COMPACT_LANGUAGE = promptAsset("compact-language", compactLanguageText);

export const LANGUAGE_TURNS = 8;

const SCRIPTS: readonly { name: string; label: string; pattern: RegExp }[] = [
  { name: "hangul", label: "한국어 (Korean)", pattern: /[\u1100-\u11ff\u3130-\u318f\uac00-\ud7af]/gu },
  { name: "kana", label: "日本語 (Japanese)", pattern: /[\u3040-\u309f\u30a0-\u30ff]/gu },
  { name: "han", label: "中文 (Chinese)", pattern: /\p{Script=Han}/gu },
  { name: "thai", label: "ภาษาไทย (Thai)", pattern: /\p{Script=Thai}/gu },
];

const STRIP_NOISE = /```[\s\S]*?```|`[^`\n]+`|https?:\/\/\S+|(?:~|\/)[\w./-]+/g;

function voteOf(text: string): string | undefined {
  const cleaned = text.replace(STRIP_NOISE, " ");
  let bestName: string | undefined;
  let bestCount = 0;
  let totalNonLatin = 0;
  for (const script of SCRIPTS) {
    const count = cleaned.match(script.pattern)?.length ?? 0;
    totalNonLatin += count;
    if (count > bestCount) {
      bestCount = count;
      bestName = script.name;
    }
  }
  const kanaCount = cleaned.match(SCRIPTS[1]!.pattern)?.length ?? 0;
  if (kanaCount >= 2) return SCRIPTS[1]!.label;
  if (bestName !== undefined && bestCount >= 3) {
    return SCRIPTS.find((script) => script.name === bestName)?.label;
  }
  const latinCount = cleaned.match(/[A-Za-z]/g)?.length ?? 0;
  if (totalNonLatin === 0 && latinCount >= 12) return undefined;
  return undefined;
}

export function detectConversationLanguage(items: readonly ConversationItem[]): string | undefined {
  const humans = items
    .filter((item) => item.content.kind === "user" && item.parentToolUseID === undefined)
    .slice(-LANGUAGE_TURNS);
  if (humans.length === 0) return undefined;
  const counts = new Map<string, number>();
  for (const item of humans) {
    if (item.content.kind !== "user") continue;
    const voted = voteOf(item.content.text);
    if (voted !== undefined) counts.set(voted, (counts.get(voted) ?? 0) + 1);
  }
  let winner: string | undefined;
  let max = 0;
  for (const [language, count] of counts) {
    if (count > max) {
      max = count;
      winner = language;
    }
  }
  return winner !== undefined && max * 2 > humans.length ? winner : undefined;
}

export function compactLanguageContext(language: string): string {
  return `<system-reminder>\n${renderPrompt(COMPACT_LANGUAGE, { language }).trim()}\n</system-reminder>`;
}
