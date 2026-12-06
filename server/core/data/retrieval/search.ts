import { rrf } from "./fusion.ts";
import { bm25Query } from "./lexical.ts";
import type { Embedder, Reranker } from "./embedder.ts";
import type { KnowledgeIndex, StoredChunk } from "./knowledge-index.ts";

export const CANDIDATES = 100;
export const LEX_WEIGHT = 0.5;
export const RERANK_DOCUMENTS = 10;
export const RERANK_CHUNKS = 2;
export const RERANK_WITHIN = 20;

export interface SearchOptions {
  k?: number;
  sources?: readonly string[];
  rerank?: boolean;
  weights?: readonly [number, number];
  within?: readonly string[];
}

export interface SearchHit {
  rank: number;
  docID: string;
  source: string;
  ref: string;
  title: string;
  heading: string;
  anchor?: string;
  snippet: string;
  text: string;
  chunk: StoredChunk;
}

export interface SearchModels {
  embedder?: Embedder;
  reranker?: Reranker;
}

export async function search(index: KnowledgeIndex, models: SearchModels, query: string, options: SearchOptions = {}): Promise<SearchHit[]> {
  const k = options.k ?? 10;
  const [lexWeight, denseWeight] = options.weights ?? [LEX_WEIGHT, 1];
  const embedder = denseWeight > 0 ? models.embedder : undefined;
  const within = options.within;
  const lexical = lexWeight > 0 ? index.lexical(bm25Query(query), CANDIDATES, options.sources, within) : [];
  const dense = embedder !== undefined ? index.dense(await embedder.query(query), CANDIDATES, options.sources, within) : [];
  const fused = dense.length === 0 ? lexical.slice(0, CANDIDATES) : rrf([lexical, dense], { limit: CANDIDATES, weights: [lexWeight, denseWeight] });
  const rows = index.chunks(fused);
  if (within !== undefined) return searchWithin(models, query, fused.flatMap((id) => rows.get(id) ?? []), k, options.rerank ?? true);
  const documents = new Map<string, StoredChunk[]>();
  for (const id of fused) {
    const row = rows.get(id);
    if (row === undefined) continue;
    const list = documents.get(row.docID) ?? [];
    list.push(row);
    documents.set(row.docID, list);
  }
  let order = [...documents.keys()];
  const best = new Map([...documents].map(([doc, list]) => [doc, list[0]!]));
  if ((options.rerank ?? true) && models.reranker !== undefined && order.length > 0) {
    const reranked = await rerank(models.reranker, query, documents, order);
    order = reranked.order;
    for (const [doc, chunk] of reranked.best) best.set(doc, chunk);
  }
  return order.slice(0, k).map((doc, index) => {
    const chunk = best.get(doc)!;
    return {
      rank: index + 1,
      docID: doc,
      source: chunk.source,
      ref: chunk.ref,
      title: chunk.title,
      heading: chunk.heading,
      ...(chunk.anchor !== undefined ? { anchor: chunk.anchor } : {}),
      snippet: snippet(chunk.text, query),
      text: chunk.text,
      chunk,
    };
  });
}

async function searchWithin(models: SearchModels, query: string, chunks: readonly StoredChunk[], k: number, rerankOn: boolean): Promise<SearchHit[]> {
  let order = [...chunks];
  if (rerankOn && models.reranker !== undefined && order.length > 0) {
    const head = order.slice(0, RERANK_WITHIN);
    const scores = await models.reranker.rerank(query, head.map((chunk) => `${chunk.title}\n${chunk.heading}\n${chunk.text}`));
    const reranked = head.map((chunk, at) => ({ chunk, score: scores[at]! })).sort((a, b) => b.score - a.score).map(({ chunk }) => chunk.id);
    const original = order.map((chunk) => chunk.id);
    const byID = new Map(order.map((chunk) => [chunk.id, chunk]));
    const mixed = rrf([[...reranked, ...original.slice(RERANK_WITHIN)], original], { limit: original.length });
    order = mixed.map((id) => byID.get(id)!);
  }
  return order.slice(0, k).map((chunk, at) => ({
    rank: at + 1,
    docID: chunk.docID,
    source: chunk.source,
    ref: chunk.ref,
    title: chunk.title,
    heading: chunk.heading,
    ...(chunk.anchor !== undefined ? { anchor: chunk.anchor } : {}),
    snippet: snippet(chunk.text, query),
    text: chunk.text,
    chunk,
  }));
}

async function rerank(reranker: Reranker, query: string, documents: Map<string, StoredChunk[]>, order: readonly string[]): Promise<{ order: string[]; best: Map<string, StoredChunk> }> {
  const candidates = order.slice(0, RERANK_DOCUMENTS).flatMap((doc) => documents.get(doc)!.slice(0, RERANK_CHUNKS).map((chunk) => ({ doc, chunk })));
  const scores = await reranker.rerank(query, candidates.map(({ chunk }) => `${chunk.title}\n${chunk.heading}\n${chunk.text}`));
  const top = new Map<string, number>();
  const best = new Map<string, StoredChunk>();
  candidates.forEach(({ doc, chunk }, index) => {
    const score = scores[index]!;
    if (!top.has(doc) || score > top.get(doc)!) {
      top.set(doc, score);
      best.set(doc, chunk);
    }
  });
  const reranked = [...top.keys()].sort((a, b) => top.get(b)! - top.get(a)!);
  const rest = order.filter((doc) => !top.has(doc));
  return { order: rrf([[...reranked, ...rest], order], { limit: order.length }), best };
}

export function snippet(text: string, query: string, width = 160): string {
  const flat = Array.from(text.split(/\s+/u).filter((word) => word !== "").join(" "));
  const joined = flat.join("");
  const positions = query.split(/\s+/u).filter((word) => word !== "").map((word) => {
    const at = joined.indexOf(word);
    return at < 0 ? -1 : Array.from(joined.slice(0, at)).length;
  }).filter((at) => at >= 0);
  const at = positions.length > 0 ? Math.min(...positions) : 0;
  const start = Math.max(0, at - Math.floor(width / 4));
  const piece = flat.slice(start, start + width).join("");
  return `${start > 0 ? "…" : ""}${piece}${start + width < flat.length ? "…" : ""}`;
}
