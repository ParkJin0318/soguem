import { createHash } from "node:crypto";
import { type PgConnection, textArray, vectorText } from "../postgres/connection.ts";
import { temporarySchema } from "../postgres/temporary.ts";
import { PgVectorStore, type Scored, type VectorStore } from "./vector-store.ts";
import { bigrams } from "./lexical.ts";
import { documentText } from "./embedder.ts";
import type { Chunk } from "./chunk.ts";
import { t } from "../../../../shared/i18n.ts";

const SCHEMA = "2";
export const KNOWLEDGE_SCHEMA = "knowledge";
const INSERT_BATCH = 100;

export interface IndexDocument {
  source: string;
  ref: string;
  title: string;
  hash: string;
  info: DocumentInfo;
  chunks: (Chunk & { dense: boolean })[];
}

export interface DocumentInfo {
  description?: string;
  type?: string;
  updated?: string;
  location?: string;
}

export interface StoredChunk {
  id: number;
  docID: string;
  source: string;
  ref: string;
  title: string;
  info: DocumentInfo;
  ord: number;
  anchor?: string;
  heading: string;
  text: string;
  dense: boolean;
}

export interface IndexStats {
  documents: Record<string, number>;
  chunks: number;
  denseChunks: number;
  embeddedChunks: number;
}

export function documentID(source: string, ref: string): string {
  return `${source}:${ref}`;
}

export function chunkKey(heading: string, text: string): string {
  return createHash("sha256").update(documentText(heading, text)).digest("hex");
}

export function lexicalBody(heading: string, text: string): string {
  return bigrams(`${heading}\n${text}`).join(" ");
}

function quote(name: string): string {
  if (!/^[a-z_][a-z0-9_]*$/.test(name)) throw new Error(t("Can't use this as a schema name: {name}", { name }));
  return `"${name}"`;
}

export class KnowledgeIndex {
  private readonly vectors: VectorStore;
  private readonly s: string;
  private readonly owned: boolean;
  private garbageHeld = false;
  private closed = false;

  private constructor(private readonly db: PgConnection, private readonly schemaName: string, owned: boolean) {
    this.s = quote(schemaName);
    this.owned = owned;
    this.vectors = new PgVectorStore(db, `${this.s}.chunks`);
    db.script(`CREATE SCHEMA IF NOT EXISTS ${this.s}; CREATE TABLE IF NOT EXISTS ${this.s}.meta(key text PRIMARY KEY, value text NOT NULL);`);
    if (this.metaValues().schema !== SCHEMA) this.recreate();
  }

  static open(db: PgConnection, schema: string = KNOWLEDGE_SCHEMA): KnowledgeIndex {
    return new KnowledgeIndex(db, schema, false);
  }

  static temporary(): KnowledgeIndex {
    const { connection, schema } = temporarySchema("knowledge");
    return new KnowledgeIndex(connection, schema, false);
  }

  get schema(): string {
    return this.schemaName;
  }

  close(): void {
    if (this.closed) return;
    this.closed = true;
    if (this.owned) this.db.close();
  }

  private recreate(): void {
    const s = this.s;
    this.db.transaction(() => {
      this.db.script(`
        DROP TABLE IF EXISTS ${s}.chunks, ${s}.docs, ${s}.vectors CASCADE;
        DELETE FROM ${s}.meta;
        CREATE TABLE ${s}.docs(id text PRIMARY KEY, source text NOT NULL, ref text NOT NULL, title text NOT NULL, hash text NOT NULL, info text NOT NULL);
        CREATE INDEX docs_source ON ${s}.docs(source);
        CREATE TABLE ${s}.chunks(
          id integer GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
          doc text NOT NULL REFERENCES ${s}.docs(id) ON DELETE CASCADE,
          source text NOT NULL,
          ord integer NOT NULL,
          anchor text,
          heading text NOT NULL,
          text text NOT NULL,
          dense boolean NOT NULL,
          key text NOT NULL,
          body text NOT NULL,
          embedding vector
        );
        CREATE INDEX chunks_doc ON ${s}.chunks(doc);
        CREATE INDEX chunks_key ON ${s}.chunks(key);
        CREATE INDEX chunks_source ON ${s}.chunks(source);
        CREATE INDEX chunks_bm25 ON ${s}.chunks USING bm25(body) WITH (text_config = 'simple', k1 = 1.2, b = 0.75);
        CREATE TABLE ${s}.vectors(key text PRIMARY KEY, embedding vector NOT NULL);
      `);
      this.setMeta("schema", SCHEMA);
    });
  }

  private metaValues(): Record<string, string> {
    return Object.fromEntries(this.db.query<{ key: string; value: string }>(`SELECT key, value FROM ${this.s}.meta`).map((row) => [row.key, row.value]));
  }

  private setMeta(key: string, value: string): void {
    this.db.execute(`INSERT INTO ${this.s}.meta(key, value) VALUES ($1, $2) ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value`, [key, value]);
  }

  useModel(modelID: string, dim: number): boolean {
    const want = `${modelID}#${dim}`;
    if (this.metaValues().model === want) return false;
    if (!Number.isInteger(dim) || dim <= 0) throw new Error(t("Not a vector dimension: {dim}", { dim }));
    const s = this.s;
    this.db.transaction(() => {
      this.db.script(`
        DROP INDEX IF EXISTS ${s}.chunks_embedding;
        DELETE FROM ${s}.vectors;
        UPDATE ${s}.chunks SET embedding = NULL WHERE embedding IS NOT NULL;
        ALTER TABLE ${s}.vectors ALTER COLUMN embedding TYPE vector(${dim});
        ALTER TABLE ${s}.chunks ALTER COLUMN embedding TYPE vector(${dim});
        CREATE INDEX chunks_embedding ON ${s}.chunks USING hnsw (embedding vector_ip_ops) WHERE dense;
      `);
      this.setMeta("model", want);
    });
    this.garbageHeld = false;
    this.touch();
    return true;
  }

  model(): string | undefined {
    return this.metaValues().model;
  }

  private touch(): void {
    this.vectors.invalidate();
  }

  hashes(source: string): Map<string, string> {
    const rows = this.db.query<{ ref: string; hash: string }>(`SELECT ref, hash FROM ${this.s}.docs WHERE source = $1`, [source]);
    return new Map(rows.map((row) => [row.ref, row.hash]));
  }

  put(doc: IndexDocument): void {
    const id = documentID(doc.source, doc.ref);
    const s = this.s;
    this.db.transaction(() => {
      this.db.execute(`DELETE FROM ${s}.docs WHERE id = $1`, [id]);
      this.db.execute(`INSERT INTO ${s}.docs(id, source, ref, title, hash, info) VALUES ($1, $2, $3, $4, $5, $6)`,
        [id, doc.source, doc.ref, doc.title, doc.hash, JSON.stringify(doc.info)]);
      for (let start = 0; start < doc.chunks.length; start += INSERT_BATCH) {
        const batch = doc.chunks.slice(start, start + INSERT_BATCH);
        const width = 9;
        const values = batch.map((_, index) => `(${Array.from({ length: width }, (__, column) => `$${index * width + column + 1}`).join(", ")})`).join(", ");
        this.db.execute(
          `INSERT INTO ${s}.chunks(doc, source, ord, anchor, heading, text, dense, key, body) VALUES ${values}`,
          batch.flatMap((chunk) => [
            id, doc.source, chunk.ord, chunk.anchor ?? null, chunk.heading, chunk.text, chunk.dense, chunkKey(chunk.heading, chunk.text),
            lexicalBody(chunk.heading, chunk.text),
          ]),
        );
      }
      this.db.execute(
        `UPDATE ${s}.chunks c SET embedding = v.embedding FROM ${s}.vectors v WHERE c.doc = $1 AND c.dense AND v.key = c.key`,
        [id],
      );
    });
    this.touch();
  }

  remove(source: string, ref: string): void {
    this.db.execute(`DELETE FROM ${this.s}.docs WHERE id = $1`, [documentID(source, ref)]);
    this.touch();
  }

  pendingEmbeddings(limit: number): { key: string; heading: string; text: string }[] {
    return this.db.query<{ key: string; heading: string; text: string }>(
      `SELECT c.key AS key, min(c.heading) AS heading, min(c.text) AS text FROM ${this.s}.chunks c
       LEFT JOIN ${this.s}.vectors v ON v.key = c.key
       WHERE c.dense AND v.key IS NULL GROUP BY c.key ORDER BY min(c.id) LIMIT $1`,
      [limit],
    );
  }

  putVectors(rows: readonly { key: string; vector: Float32Array }[]): void {
    const s = this.s;
    this.db.transaction(() => {
      for (const row of rows) {
        const text = vectorText(row.vector);
        this.db.execute(
          `INSERT INTO ${s}.vectors(key, embedding) VALUES ($1, $2::vector) ON CONFLICT (key) DO UPDATE SET embedding = EXCLUDED.embedding`,
          [row.key, text],
        );
        this.db.execute(`UPDATE ${s}.chunks SET embedding = $2::vector WHERE key = $1 AND dense`, [row.key, text]);
      }
    });
    this.touch();
  }

  adoptVectors(modelID: string, dim: number, rows: readonly { key: string; vector: Float32Array }[]): number {
    this.useModel(modelID, dim);
    let adopted = 0;
    for (let start = 0; start < rows.length; start += INSERT_BATCH) {
      const batch = rows.slice(start, start + INSERT_BATCH).filter((row) => row.vector.length === dim);
      if (batch.length === 0) continue;
      const values = batch.map((_, index) => `($${index * 2 + 1}, $${index * 2 + 2}::vector)`).join(", ");
      adopted += this.db.execute(
        `INSERT INTO ${this.s}.vectors(key, embedding) VALUES ${values} ON CONFLICT (key) DO NOTHING`,
        batch.flatMap((row) => [row.key, vectorText(row.vector)]),
      );
    }
    this.db.execute(`UPDATE ${this.s}.chunks c SET embedding = v.embedding FROM ${this.s}.vectors v WHERE c.dense AND c.embedding IS NULL AND v.key = c.key`);
    if (adopted > 0) this.garbageHeld = true;
    this.touch();
    return adopted;
  }

  releaseGarbage(): void {
    this.garbageHeld = false;
  }

  collectGarbage(): number {
    if (this.garbageHeld) return 0;
    const changes = this.db.execute(`DELETE FROM ${this.s}.vectors v WHERE NOT EXISTS (SELECT 1 FROM ${this.s}.chunks c WHERE c.key = v.key)`);
    if (changes > 0) this.touch();
    return changes;
  }

  lexical(query: string, limit: number, sources?: readonly string[], docs?: readonly string[]): number[] {
    if (query === "") return [];
    if (docs !== undefined) return this.lexicalInDocuments(query, limit, docs);
    const filter = sources === undefined ? "" : "WHERE source = ANY($3::text[])";
    const rows = this.db.query<{ id: string }>(
      `SELECT id FROM (
         SELECT id, body <@> to_bm25query($1, '${this.schemaName}.chunks_bm25') AS score FROM ${this.s}.chunks ${filter}
         ORDER BY body <@> to_bm25query($1, '${this.schemaName}.chunks_bm25') LIMIT $2
       ) ranked WHERE score < 0`,
      [query, limit, ...(sources === undefined ? [] : [textArray(sources)])],
    );
    return rows.map((row) => Number(row.id));
  }

  private lexicalInDocuments(query: string, limit: number, docs: readonly string[]): number[] {
    if (docs.length === 0) return [];
    const rows = this.db.query<{ id: string }>(
      `SELECT id FROM (
         SELECT id, body <@> to_bm25query($1, '${this.schemaName}.chunks_bm25') AS score FROM ${this.s}.chunks WHERE doc = ANY($3::text[]) OFFSET 0
       ) scored WHERE score < 0 ORDER BY score, id LIMIT $2`,
      [query, limit, textArray(docs)],
    );
    return rows.map((row) => Number(row.id));
  }

  dense(query: Float32Array, limit: number, sources?: readonly string[], docs?: readonly string[]): number[] {
    return this.denseScored(query, limit, sources, docs).map((row) => row.id);
  }

  denseScored(query: Float32Array, limit: number, sources?: readonly string[], docs?: readonly string[]): Scored[] {
    const model = this.model();
    if (model === undefined || Number(model.split("#").pop()) !== query.length) return [];
    return this.vectors.search(query, limit, sources, docs);
  }

  vectorOf(chunkID: number): Float32Array | undefined {
    return this.vectors.vectorOf(chunkID);
  }

  densePairs(min: number, accept: (chunkID: number) => boolean, limit: number, skip?: (a: number, b: number) => boolean): Promise<{ a: number; b: number; score: number }[]> {
    const docOf = new Map<number, string>();
    for (const row of this.db.query<{ id: string; doc: string }>(`SELECT id, doc FROM ${this.s}.chunks WHERE dense`)) docOf.set(Number(row.id), row.doc);
    return this.vectors.pairs(min, accept, (a, b) => docOf.get(a) === docOf.get(b) || skip?.(a, b) === true, limit);
  }

  chunks(ids: readonly number[]): Map<number, StoredChunk> {
    const out = new Map<number, StoredChunk>();
    if (ids.length === 0) return out;
    const rows = this.db.query<RawChunk>(
      `SELECT c.id, c.doc, d.source, d.ref, d.title, d.info, c.ord, c.anchor, c.heading, c.text, c.dense
       FROM ${this.s}.chunks c JOIN ${this.s}.docs d ON d.id = c.doc WHERE c.id = ANY($1::int[])`,
      [`{${ids.map((id) => Math.trunc(id)).join(",")}}`],
    );
    const byID = new Map(rows.map((row) => [Number(row.id), storedChunk(row)]));
    for (const id of ids) {
      const chunk = byID.get(id);
      if (chunk !== undefined) out.set(id, chunk);
    }
    return out;
  }

  documentChunks(docID: string): StoredChunk[] {
    return this.db.query<RawChunk>(
      `SELECT c.id, c.doc, d.source, d.ref, d.title, d.info, c.ord, c.anchor, c.heading, c.text, c.dense
       FROM ${this.s}.chunks c JOIN ${this.s}.docs d ON d.id = c.doc WHERE c.doc = $1 ORDER BY c.ord, c.id`,
      [docID],
    ).map(storedChunk);
  }

  documentsWithPrefix(prefix: string, limit: number): string[] {
    const pattern = `${prefix.toLowerCase().replace(/[\\%_]/g, (char) => `\\${char}`)}%`;
    return this.db.query<{ id: string }>(`SELECT id FROM ${this.s}.docs WHERE lower(id) LIKE $1 ORDER BY id LIMIT $2`, [pattern, limit]).map((row) => row.id);
  }

  document(docID: string): { source: string; ref: string; title: string; info: DocumentInfo } | undefined {
    const row = this.db.get<{ source: string; ref: string; title: string; info: string }>(`SELECT source, ref, title, info FROM ${this.s}.docs WHERE id = $1`, [docID]);
    return row === null ? undefined : { source: row.source, ref: row.ref, title: row.title, info: parseInfo(row.info) };
  }

  documentsOf(source: string): { id: string; ref: string; title: string; info: DocumentInfo }[] {
    return this.db.query<{ id: string; ref: string; title: string; info: string }>(
      `SELECT id, ref, title, info FROM ${this.s}.docs WHERE source = $1 ORDER BY ref`, [source],
    ).map((row) => ({ id: row.id, ref: row.ref, title: row.title, info: parseInfo(row.info) }));
  }

  stats(): IndexStats {
    const documents = Object.fromEntries(
      this.db.query<{ source: string; n: string }>(`SELECT source, count(*) AS n FROM ${this.s}.docs GROUP BY source`).map((row) => [row.source, Number(row.n)]),
    );
    const row = this.db.get<{ chunks: string; dense: string; embedded: string }>(
      `SELECT count(*) AS chunks, count(*) FILTER (WHERE dense) AS dense, count(*) FILTER (WHERE dense AND embedding IS NOT NULL) AS embedded FROM ${this.s}.chunks`,
    );
    return { documents, chunks: Number(row?.chunks ?? 0), denseChunks: Number(row?.dense ?? 0), embeddedChunks: Number(row?.embedded ?? 0) };
  }
}

interface RawChunk {
  [column: string]: string | null;
  id: string;
  doc: string;
  source: string;
  ref: string;
  title: string;
  info: string;
  ord: string;
  anchor: string | null;
  heading: string;
  text: string;
  dense: string;
}

function storedChunk(row: RawChunk): StoredChunk {
  return {
    id: Number(row.id), docID: row.doc, source: row.source, ref: row.ref, title: row.title, info: parseInfo(row.info), ord: Number(row.ord),
    ...(row.anchor !== null ? { anchor: row.anchor } : {}), heading: row.heading, text: row.text, dense: row.dense === "t",
  };
}

function parseInfo(text: string): DocumentInfo {
  try {
    const value = JSON.parse(text) as unknown;
    return typeof value === "object" && value !== null ? value as DocumentInfo : {};
  } catch {
    return {};
  }
}
