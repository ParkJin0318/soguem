import { textArray, vectorText, type PgConnection } from "../postgres/connection.ts";

export interface VectorRow {
  id: number;
  source: string;
  doc?: string;
  vector: Float32Array;
}

export interface Scored {
  id: number;
  score: number;
}

export interface VectorStore {
  invalidate(): void;
  search(query: Float32Array, limit: number, sources?: readonly string[], docs?: readonly string[]): Scored[];
  vectorOf(id: number): Float32Array | undefined;
  pairs(min: number, accept: (id: number) => boolean, skip: (a: number, b: number) => boolean, limit: number): Promise<{ a: number; b: number; score: number }[]>;
}

const YIELD_MS = 20;
export const HNSW_EF_SEARCH = 200;

interface Matrix {
  ids: Int32Array;
  sources: string[];
  docs: (string | undefined)[];
  vectors: Float32Array;
  dim: number;
  rowOf: Map<number, number>;
}

export class MemoryVectorStore implements VectorStore {
  private matrix: Matrix | undefined;
  private loaded = false;

  constructor(private readonly load: () => VectorRow[]) {}

  invalidate(): void {
    this.matrix = undefined;
    this.loaded = false;
  }

  private current(): Matrix | undefined {
    if (this.loaded) return this.matrix;
    this.loaded = true;
    const rows = this.load();
    if (rows.length === 0) return (this.matrix = undefined);
    const dim = rows[0]!.vector.length;
    const vectors = new Float32Array(rows.length * dim);
    const ids = new Int32Array(rows.length);
    const sources: string[] = [];
    const docs: (string | undefined)[] = [];
    const rowOf = new Map<number, number>();
    rows.forEach((row, index) => {
      ids[index] = row.id;
      sources.push(row.source);
      docs.push(row.doc);
      rowOf.set(row.id, index);
      vectors.set(row.vector.subarray(0, dim), index * dim);
    });
    this.matrix = { ids, sources, docs, vectors, dim, rowOf };
    return this.matrix;
  }

  search(query: Float32Array, limit: number, sources?: readonly string[], docs?: readonly string[]): Scored[] {
    const matrix = this.current();
    if (matrix === undefined || matrix.dim !== query.length) return [];
    const allowed = sources === undefined ? undefined : new Set(sources);
    const within = docs === undefined ? undefined : new Set(docs);
    const scored: Scored[] = [];
    const { dim, vectors } = matrix;
    for (let row = 0; row < matrix.ids.length; row += 1) {
      if (allowed !== undefined && !allowed.has(matrix.sources[row]!)) continue;
      if (within !== undefined && !within.has(matrix.docs[row] ?? "")) continue;
      let sum = 0;
      const base = row * dim;
      for (let i = 0; i < dim; i += 1) sum += vectors[base + i]! * query[i]!;
      scored.push({ id: matrix.ids[row]!, score: sum });
    }
    scored.sort((a, b) => b.score - a.score);
    return scored.slice(0, limit);
  }

  vectorOf(id: number): Float32Array | undefined {
    const matrix = this.current();
    const row = matrix?.rowOf.get(id);
    if (matrix === undefined || row === undefined) return undefined;
    return matrix.vectors.slice(row * matrix.dim, (row + 1) * matrix.dim);
  }

  async pairs(min: number, accept: (id: number) => boolean, skip: (a: number, b: number) => boolean, limit: number): Promise<{ a: number; b: number; score: number }[]> {
    const matrix = this.current();
    if (matrix === undefined) return [];
    const { dim, vectors, ids } = matrix;
    const rows: number[] = [];
    for (let row = 0; row < ids.length; row += 1) if (accept(ids[row]!)) rows.push(row);
    const out: { a: number; b: number; score: number }[] = [];
    let started = performance.now();
    for (let x = 0; x < rows.length; x += 1) {
      if (performance.now() - started > YIELD_MS) {
        await new Promise((resolve) => setImmediate(resolve));
        started = performance.now();
      }
      const ra = rows[x]!;
      const baseA = ra * dim;
      for (let y = x + 1; y < rows.length; y += 1) {
        const rb = rows[y]!;
        if (skip(ids[ra]!, ids[rb]!)) continue;
        let sum = 0;
        const baseB = rb * dim;
        for (let i = 0; i < dim; i += 1) sum += vectors[baseA + i]! * vectors[baseB + i]!;
        if (sum >= min) out.push({ a: ids[ra]!, b: ids[rb]!, score: sum });
      }
    }
    out.sort((p, q) => q.score - p.score);
    return out.slice(0, limit);
  }
}

export function decodeVectorSend(bytes: Uint8Array): Float32Array {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const dim = view.getInt16(0, false);
  const out = new Float32Array(dim);
  for (let i = 0; i < dim; i += 1) out[i] = view.getFloat32(4 + i * 4, false);
  return out;
}

export class PgVectorStore implements VectorStore {
  private readonly memory: MemoryVectorStore;

  constructor(private readonly db: PgConnection, private readonly chunks: string) {
    this.memory = new MemoryVectorStore(() => this.loadAll());
  }

  invalidate(): void {
    this.memory.invalidate();
  }

  search(query: Float32Array, limit: number, sources?: readonly string[], docs?: readonly string[]): Scored[] {
    if (query.length === 0) return [];
    if (docs !== undefined) return this.searchDocuments(query, limit, sources, docs);
    const filter = sources === undefined ? "" : " AND source = ANY($3::text[])";
    const params = [vectorText(query), limit, ...(sources === undefined ? [] : [textArray(sources)])];
    return this.db.transaction(() => {
      this.db.script(`SET LOCAL hnsw.ef_search = ${HNSW_EF_SEARCH}; SET LOCAL hnsw.iterative_scan = strict_order;`);
      const rows = this.db.query<{ id: string; score: string }>(
        `SELECT id, -(embedding <#> $1::vector) AS score FROM ${this.chunks}
         WHERE dense AND embedding IS NOT NULL${filter} ORDER BY embedding <#> $1::vector LIMIT $2`,
        params,
      );
      return rows.map((row) => ({ id: Number(row.id), score: Number(row.score) }));
    });
  }

  private searchDocuments(query: Float32Array, limit: number, sources: readonly string[] | undefined, docs: readonly string[]): Scored[] {
    if (docs.length === 0) return [];
    const filter = sources === undefined ? "" : " AND source = ANY($4::text[])";
    const rows = this.db.query<{ id: string; score: string }>(
      `SELECT id, score FROM (
         SELECT id, -(embedding <#> $1::vector) AS score FROM ${this.chunks}
         WHERE doc = ANY($3::text[]) AND dense AND embedding IS NOT NULL${filter} OFFSET 0
       ) scored ORDER BY score DESC, id LIMIT $2`,
      [vectorText(query), limit, textArray(docs), ...(sources === undefined ? [] : [textArray(sources)])],
    );
    return rows.map((row) => ({ id: Number(row.id), score: Number(row.score) }));
  }

  vectorOf(id: number): Float32Array | undefined {
    const row = this.db.get<{ bytes: string | null }>(
      `SELECT encode(vector_send(embedding), 'base64') AS bytes FROM ${this.chunks} WHERE id = $1 AND dense`,
      [id],
    );
    return row?.bytes == null ? undefined : decodeVectorSend(Buffer.from(row.bytes, "base64"));
  }

  pairs(min: number, accept: (id: number) => boolean, skip: (a: number, b: number) => boolean, limit: number): Promise<{ a: number; b: number; score: number }[]> {
    return this.memory.pairs(min, accept, skip, limit);
  }

  private loadAll(): VectorRow[] {
    const rows = this.db.query<{ id: string; source: string; doc: string; bytes: string }>(
      `SELECT c.id, c.source, c.doc, encode(vector_send(c.embedding), 'base64') AS bytes FROM ${this.chunks} c
       WHERE c.dense AND c.embedding IS NOT NULL ORDER BY c.id`,
    );
    return rows.map((row) => ({ id: Number(row.id), source: row.source, doc: row.doc, vector: decodeVectorSend(Buffer.from(row.bytes, "base64")) }));
  }
}
