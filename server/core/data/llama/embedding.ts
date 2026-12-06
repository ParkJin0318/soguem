import { documentText, normalize, queryText, type Embedder, type Reranker } from "../retrieval/embedder.ts";
import { LlamaServer } from "./llama-server.ts";
import { EMBEDDING_MODEL, RERANK_MODEL } from "./models.ts";
import { t } from "../../../../shared/i18n.ts";

const MAX_TOKENS = 1024;
const BATCH = 16;
const RERANK_MAX_TOKENS = 512;
const PAIR_SPECIALS = 3;

export class LlamaEmbedder implements Embedder {
  readonly modelID = EMBEDDING_MODEL.id;
  readonly dim = 768;
  tokens = 0;
  private wrap: number[] | undefined;

  constructor(readonly server: LlamaServer) {}

  private async ids(text: string): Promise<number[]> {
    if (this.wrap === undefined) {
      this.wrap = (await this.server.post<{ tokens: number[] }>("/tokenize", { content: "", add_special: true })).tokens;
    }
    const [bos, ...eos] = this.wrap;
    const body = (await this.server.tokenize(text, false)).slice(0, MAX_TOKENS - this.wrap.length);
    return [...(bos === undefined ? [] : [bos]), ...body, ...eos];
  }

  private async embed(texts: readonly string[]): Promise<Float32Array[]> {
    const out: Float32Array[] = [];
    for (let i = 0; i < texts.length; i += BATCH) {
      const input = await Promise.all(texts.slice(i, i + BATCH).map((text) => this.ids(text)));
      this.tokens += input.reduce((sum, ids) => sum + ids.length, 0);
      const response = await this.server.post<{ data: { index: number; embedding: number[] }[] }>("/v1/embeddings", { input });
      for (const row of [...response.data].sort((a, b) => a.index - b.index)) {
        if (row.embedding.length !== this.dim) throw new Error(t("The embedding has {embeddingCount} dimensions (expected {dim})", { embeddingCount: row.embedding.length, dim: this.dim }));
        out.push(normalize(Float32Array.from(row.embedding)));
      }
    }
    return out;
  }

  documents(items: readonly { heading: string; text: string }[]): Promise<Float32Array[]> {
    return this.embed(items.map((item) => documentText(item.heading, item.text)));
  }

  async query(text: string): Promise<Float32Array> {
    const [vector] = await this.embed([queryText(text)]);
    return vector!;
  }
}

export class LlamaReranker implements Reranker {
  readonly modelID = RERANK_MODEL.id;

  constructor(readonly server: LlamaServer) {}

  private async fit(room: number, document: string): Promise<string> {
    const ids = await this.server.tokenize(document);
    if (ids.length <= room) return document;
    return (await this.server.post<{ content: string }>("/detokenize", { tokens: ids.slice(0, room) })).content;
  }

  async rerank(query: string, documents: readonly string[]): Promise<number[]> {
    if (documents.length === 0) return [];
    const room = Math.max(1, RERANK_MAX_TOKENS - PAIR_SPECIALS - (await this.server.tokenize(query)).length);
    const fitted = await Promise.all(documents.map((document) => this.fit(room, document)));
    const out = await this.server.post<{ results: { index: number; relevance_score: number }[] }>("/v1/rerank", { query, documents: fitted });
    const scores = documents.map(() => 0);
    for (const result of out.results) scores[result.index] = result.relevance_score;
    return scores;
  }
}
