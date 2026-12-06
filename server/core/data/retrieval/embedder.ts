export interface Embedder {
  readonly modelID: string;
  readonly dim: number;
  documents(items: readonly { heading: string; text: string }[]): Promise<Float32Array[]>;
  query(text: string): Promise<Float32Array>;
}

export interface Reranker {
  readonly modelID: string;
  rerank(query: string, documents: readonly string[]): Promise<number[]>;
}

export const QUERY_PREFIX = "task: search result | query: ";

export function documentText(heading: string, text: string): string {
  return `title: ${heading === "" ? "none" : heading} | text: ${text}`;
}

export function queryText(query: string): string {
  return QUERY_PREFIX + query;
}

export function normalize(vector: Float32Array): Float32Array {
  let sum = 0;
  for (let i = 0; i < vector.length; i += 1) sum += vector[i]! * vector[i]!;
  const length = Math.sqrt(sum);
  if (length === 0) return vector;
  const out = new Float32Array(vector.length);
  for (let i = 0; i < vector.length; i += 1) out[i] = vector[i]! / length;
  return out;
}

export class FakeEmbedder implements Embedder, Reranker {
  readonly modelID = "fake-bigram-hash";
  readonly dim = 64;
  calls = 0;

  vector(text: string): Float32Array {
    const out = new Float32Array(this.dim);
    const letters = Array.from(text.replace(/\s+/gu, ""));
    for (let i = 0; i < letters.length - 1; i += 1) {
      const pair = letters[i]! + letters[i + 1]!;
      let hash = 2166136261;
      for (let j = 0; j < pair.length; j += 1) hash = Math.imul(hash ^ pair.charCodeAt(j), 16777619) >>> 0;
      out[hash % this.dim] = (out[hash % this.dim] ?? 0) + 1;
    }
    return normalize(out);
  }

  async documents(items: readonly { heading: string; text: string }[]): Promise<Float32Array[]> {
    this.calls += 1;
    return items.map((item) => this.vector(`${item.heading} ${item.text}`));
  }

  async query(text: string): Promise<Float32Array> {
    return this.vector(text);
  }

  async rerank(query: string, documents: readonly string[]): Promise<number[]> {
    const q = this.vector(query);
    return documents.map((document) => dot(this.vector(document), q));
  }
}

export function dot(a: Float32Array, b: Float32Array, offset = 0): number {
  let sum = 0;
  for (let i = 0; i < b.length; i += 1) sum += a[offset + i]! * b[i]!;
  return sum;
}
