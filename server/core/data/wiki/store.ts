import { bigrams, bm25Query } from "../retrieval/lexical.ts";
import type { PgConnection } from "../postgres/connection.ts";
import { t } from "../../../../shared/i18n.ts";

export interface WikiPageRow {
  path: string;
  mtime: number;
  size: number;
  title: string;
  links: string[];
  wikilinks: string[];
}

export interface WikiSearchRow {
  path: string;
  title: string;
  snippet: string;
  score: number;
}

export interface WikiCacheTarget {
  connection: PgConnection;
  schema?: string;
}

export const WIKI_SCHEMA = "wiki";

const SCHEMA_VERSION = 4;
const SNIPPET_RADIUS = 60;

function quote(name: string): string {
  if (!/^[a-z_][a-z0-9_]*$/.test(name)) throw new Error(t("Can't use this as a name: {name}", { name }));
  return `"${name}"`;
}

export class WikiStore {
  private readonly schemaName: string;
  private readonly s: string;
  private readonly pages: string;
  private readonly pagesName: string;

  constructor(private readonly db: PgConnection, private readonly vault = "default", schema: string = WIKI_SCHEMA) {
    if (!/^[0-9a-z]+$/.test(vault)) throw new Error(t("The vault key can't be a table name: {vault}", { vault }));
    this.schemaName = schema;
    this.s = quote(schema);
    this.pagesName = `pages_${vault}`;
    this.pages = `${this.s}.${quote(this.pagesName)}`;
    db.script(`CREATE SCHEMA IF NOT EXISTS ${this.s}; CREATE TABLE IF NOT EXISTS ${this.s}.meta (vault text PRIMARY KEY, version integer NOT NULL);`);
    this.dropOtherVaults();
    if (this.storedVersion() !== SCHEMA_VERSION) db.script(`DROP TABLE IF EXISTS ${this.pages} CASCADE;`);
    db.script(`
      CREATE TABLE IF NOT EXISTS ${this.pages} (
        path text PRIMARY KEY,
        mtime double precision NOT NULL,
        size bigint NOT NULL,
        title text NOT NULL,
        links_json text NOT NULL,
        wikilinks_json text NOT NULL,
        body text NOT NULL DEFAULT '',
        title_tokens text NOT NULL DEFAULT '',
        headings_tokens text NOT NULL DEFAULT '',
        body_tokens text NOT NULL DEFAULT ''
      );
      CREATE INDEX IF NOT EXISTS ${quote(`${this.pagesName}_title`)} ON ${this.pages} USING bm25(title_tokens) WITH (text_config = 'simple');
      CREATE INDEX IF NOT EXISTS ${quote(`${this.pagesName}_headings`)} ON ${this.pages} USING bm25(headings_tokens) WITH (text_config = 'simple');
      CREATE INDEX IF NOT EXISTS ${quote(`${this.pagesName}_body`)} ON ${this.pages} USING bm25(body_tokens) WITH (text_config = 'simple');
    `);
    db.execute(`INSERT INTO ${this.s}.meta (vault, version) VALUES ($1, $2) ON CONFLICT (vault) DO UPDATE SET version = EXCLUDED.version`, [vault, SCHEMA_VERSION]);
  }

  close(): void {
  }

  private storedVersion(): number {
    const row = this.db.get<{ version: string }>(`SELECT version FROM ${this.s}.meta WHERE vault = $1`, [this.vault]);
    return row === null ? -1 : Number(row.version);
  }

  private dropOtherVaults(): void {
    const rows = this.db.query<{ name: string }>(
      "SELECT tablename AS name FROM pg_tables WHERE schemaname = $1 AND tablename LIKE 'pages\\_%' AND tablename <> $2",
      [this.schemaName, this.pagesName],
    );
    for (const { name } of rows) this.db.script(`DROP TABLE IF EXISTS ${this.s}.${quote(name)} CASCADE;`);
    this.db.execute(`DELETE FROM ${this.s}.meta WHERE vault <> $1`, [this.vault]);
  }

  loadAll(): WikiPageRow[] {
    try {
      const rows = this.db.query<{ path: string; mtime: string; size: string; title: string; links_json: string; wikilinks_json: string }>(
        `SELECT path, mtime, size, title, links_json, wikilinks_json FROM ${this.pages}`,
      );
      return rows.map((row) => ({
        path: row.path,
        mtime: Number(row.mtime),
        size: Number(row.size),
        title: row.title,
        links: decodeList(row.links_json),
        wikilinks: decodeList(row.wikilinks_json),
      }));
    } catch {
      return [];
    }
  }

  batch(fn: () => void): void {
    this.db.transaction(fn);
  }

  upsert(row: WikiPageRow, headings: string, body: string): void {
    this.db.transaction(() => this.db.execute(
      `INSERT INTO ${this.pages} (path, mtime, size, title, links_json, wikilinks_json, body, title_tokens, headings_tokens, body_tokens)
       VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
       ON CONFLICT (path) DO UPDATE SET mtime = EXCLUDED.mtime, size = EXCLUDED.size, title = EXCLUDED.title,
         links_json = EXCLUDED.links_json, wikilinks_json = EXCLUDED.wikilinks_json, body = EXCLUDED.body,
         title_tokens = EXCLUDED.title_tokens, headings_tokens = EXCLUDED.headings_tokens, body_tokens = EXCLUDED.body_tokens`,
      [
        row.path, row.mtime, row.size, row.title, JSON.stringify(row.links), JSON.stringify(row.wikilinks), body,
        bigrams(row.title).join(" "), bigrams(headings).join(" "), bigrams(body).join(" "),
      ],
    ));
  }

  delete(path: string): void {
    this.db.execute(`DELETE FROM ${this.pages} WHERE path = $1`, [path]);
  }

  search(query: string, limit: number): WikiSearchRow[] {
    const tokens = bm25Query(query);
    if (tokens === "") return [];
    const index = (column: string) => `to_bm25query($1, '${this.schemaName}.${this.pagesName}_${column}')`;
    try {
      const rows = this.db.query<{ path: string; title: string; body: string; score: string }>(
        `SELECT path, title, body, score FROM (
           SELECT path, title, body,
             10 * (title_tokens <@> ${index("title")}) + 4 * (headings_tokens <@> ${index("headings")}) + (body_tokens <@> ${index("body")}) AS score
           FROM ${this.pages}
         ) scored WHERE score < 0 ORDER BY score, path LIMIT $2`,
        [tokens, limit],
      );
      return rows.map((row) => ({ path: row.path, title: row.title, snippet: snippetOf(row.body, query), score: -Number(row.score) }));
    } catch {
      return [];
    }
  }
}

function snippetOf(body: string, query: string): string {
  const flat = body.replaceAll("\n", " ");
  const lower = flat.toLowerCase();
  let at = -1;
  for (const word of query.toLowerCase().split(/\s+/u)) {
    const cleaned = word.replace(/[^\p{L}\p{N}]/gu, "");
    if (cleaned === "") continue;
    const found = lower.indexOf(cleaned);
    if (found >= 0 && (at < 0 || found < at)) at = found;
  }
  const letters = Array.from(flat);
  if (at < 0 || lower.length !== flat.length) return letters.slice(0, SNIPPET_RADIUS * 2).join("");
  const start = Array.from(flat.slice(0, at)).length;
  const from = Math.max(0, start - SNIPPET_RADIUS);
  return `${from > 0 ? "…" : ""}${letters.slice(from, start + SNIPPET_RADIUS).join("")}${start + SNIPPET_RADIUS < letters.length ? "…" : ""}`;
}

function decodeList(json: string): string[] {
  try {
    const parsed: unknown = JSON.parse(json);
    return Array.isArray(parsed) && parsed.every((value) => typeof value === "string") ? parsed : [];
  } catch {
    return [];
  }
}
