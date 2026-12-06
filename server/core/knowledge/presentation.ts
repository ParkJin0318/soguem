import type { AppKnowledgeHit, AppKnowledgeSearch } from "../../../tools/src/app/protocol.ts";
import type { DocumentInfo } from "../data/retrieval/knowledge-index.ts";
import { markParts } from "../data/retrieval/marks.ts";
import type { KnowledgeSource } from "../host/seams.ts";
import type { KnowledgeGroupValue, KnowledgeHitValue, KnowledgeSearchValue } from "../../../shared/protocol/knowledge.ts";
import { t } from "../../../shared/i18n.ts";

export function hitValue(hit: AppKnowledgeHit, source: KnowledgeSource | undefined, terms: readonly string[]): KnowledgeHitValue {
  const ref = hit.id.slice(hit.source.length + 1);
  const target = source?.target?.(ref);
  const info: DocumentInfo = {
    ...(hit.location !== undefined ? { location: hit.location } : {}), ...(hit.type !== undefined ? { type: hit.type } : {}),
    ...(hit.updated !== undefined ? { updated: hit.updated } : {}), ...(hit.description !== undefined ? { description: hit.description } : {}),
  };
  const meta = source?.describe?.(ref, info);
  const prefix = `${hit.title} > `;
  const heading = hit.heading.startsWith(prefix) ? hit.heading.slice(prefix.length) : undefined;
  return {
    id: hit.id, source: hit.source, sourceLabel: hit.sourceLabel, title: hit.title,
    ...(heading !== undefined ? { heading } : {}), ...(meta !== undefined && meta !== "" ? { meta } : {}),
    snippet: markParts(hit.snippet, terms), excerpt: markParts(hit.excerpt ?? hit.snippet, terms),
    ...(hit.description !== undefined && hit.description !== "" ? { description: hit.description } : {}),
    ...(target !== undefined ? { target } : {}),
  };
}

export function searchValue(
  found: AppKnowledgeSearch, hits: readonly KnowledgeHitValue[], narrowed: boolean, section: (source: KnowledgeHitValue["source"]) => string | undefined,
): KnowledgeSearchValue {
  const top = narrowed ? undefined : hits[0];
  const groups = new Map<KnowledgeHitValue["source"], KnowledgeGroupValue>();
  for (const hit of top === undefined ? hits : hits.slice(1)) {
    let group = groups.get(hit.source);
    if (group === undefined) {
      const at = section(hit.source);
      group = { source: hit.source, label: hit.sourceLabel, ...(at !== undefined ? { section: at } : {}), hits: [] };
      groups.set(hit.source, group);
    }
    group.hits.push(hit);
  }
  return {
    ...(top !== undefined ? { top } : {}), groups: [...groups.values()],
    modeLabel: found.mode === "lexical"
      ? t("Matched words only")
      : found.reranked ? t("Searched by meaning and reranked") : t("Searched by meaning"),
    ...(found.note !== undefined ? { note: found.note } : {}),
  };
}
