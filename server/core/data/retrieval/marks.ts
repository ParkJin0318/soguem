import type { KnowledgeTextPart } from "../../../../shared/protocol/knowledge.ts";

const PARTICLE = /(?:에서|으로|까지|부터|처럼|이랑|하고|은|는|이|가|을|를|에|의|도|로|와|과|랑|만)$/u;

export function queryTerms(query: string): string[] {
  const terms = new Set<string>();
  for (const word of query.toLowerCase().split(/\s+/u)) {
    if (Array.from(word).length < 2) continue;
    terms.add(word);
    const stem = word.replace(PARTICLE, "");
    if (stem !== word && Array.from(stem).length >= 2) terms.add(stem);
  }
  return [...terms].sort((a, b) => b.length - a.length);
}

function escape(term: string): string {
  return term.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

export function markParts(text: string, terms: readonly string[]): KnowledgeTextPart[] {
  if (text === "") return [];
  if (terms.length === 0) return [{ text }];
  const parts: KnowledgeTextPart[] = [];
  let last = 0;
  for (const match of text.matchAll(new RegExp(terms.map(escape).join("|"), "giu"))) {
    if (match.index > last) parts.push({ text: text.slice(last, match.index) });
    parts.push({ text: match[0], mark: true });
    last = match.index + match[0].length;
  }
  if (last < text.length) parts.push({ text: text.slice(last) });
  return parts;
}
