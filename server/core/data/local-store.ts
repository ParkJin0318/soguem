import type { z } from "zod";
import { toISO } from "../../../shared/time.ts";
import type { PgConnection } from "./postgres/connection.ts";
import { temporarySchema } from "./postgres/temporary.ts";
import { t } from "../../../shared/i18n.ts";

const ENTITY_KINDS = [
  "meeting", "setting",
  "liveSessionTab",
  "sessionWorktree",
  "sessionListView",
  "permissionModeMemory",
  "agentConfigMemory",
  "sessionAgentMemory",
  "agentModelCatalog",
  "gitRepository",
  "addon",
  "usageLedger",
  "remoteDevice",
  "remoteVapid",
  "remoteKey",
  "learningQuestion",
  "learningImport",
  "learningPath",
  "learningMaterial",
  "learningPersona",
  "learningSettings",
] as const;
export type EntityKind = (typeof ENTITY_KINDS)[number];

export const Field = {
  status: "$.status",
  createdAt: "$.createdAt",
} as const;
export type Field = (typeof Field)[keyof typeof Field];

export type Where =
  | { field: Field; equals: string }
  | { field: Field; atOrAfter: Date };

export type Schema<T> = z.ZodType<T>;

const KEY_COLUMNS: Record<Field, string> = {
  [Field.status]: "k_status",
  [Field.createdAt]: "k_created",
};
const FIELDS = Object.keys(KEY_COLUMNS) as Field[];

export function documentValue(document: unknown, path: string): string | null {
  let value: unknown = document;
  for (const part of path.replace(/^\$\./, "").split(".")) {
    if (value === null || typeof value !== "object" || Array.isArray(value)) return null;
    value = (value as Record<string, unknown>)[part];
  }
  if (value === null || value === undefined) return null;
  const text = typeof value === "string" ? value : typeof value === "object" ? JSON.stringify(value) : String(value);
  return text.replaceAll("\u0000", "");
}

export function documentKeys(document: unknown): (string | null)[] {
  return FIELDS.map((field) => documentValue(document, field));
}

function quoteIdentifier(name: string): string {
  if (!/^[a-z_][a-z0-9_]*$/.test(name)) throw new Error(t("Can't use this as a name: {name}", { name }));
  return `"${name}"`;
}

export function entitiesDDL(schema: string): string {
  const table = `${quoteIdentifier(schema)}.entities`;
  const columns = FIELDS.map((field) => `${KEY_COLUMNS[field]} text`).join(",\n      ");
  const indexes = FIELDS
    .map((field) => `CREATE INDEX IF NOT EXISTS entities_${KEY_COLUMNS[field]} ON ${table} (kind, ${KEY_COLUMNS[field]});`)
    .join("\n");
  return `
    CREATE SCHEMA IF NOT EXISTS ${quoteIdentifier(schema)};
    CREATE TABLE IF NOT EXISTS ${table} (
      kind text NOT NULL,
      id text NOT NULL,
      doc json NOT NULL,
      updated_at text NOT NULL,
      seq bigint GENERATED ALWAYS AS IDENTITY,
      ${columns},
      PRIMARY KEY (kind, id)
    );
    ${indexes}
  `;
}

export function upsertSQL(table: string, rows = 1): string {
  const width = 4 + FIELDS.length;
  const names = ["kind", "id", "doc", "updated_at", ...FIELDS.map((field) => KEY_COLUMNS[field])];
  const values = Array.from({ length: rows }, (_, row) => `(${names.map((__, column) => `$${row * width + column + 1}`).join(", ")})`).join(", ");
  const updates = names.slice(2).map((name) => `${name} = EXCLUDED.${name}`).join(", ");
  return `INSERT INTO ${table} (${names.join(", ")}) VALUES ${values} ON CONFLICT (kind, id) DO UPDATE SET ${updates}`;
}

export class LocalStore {
  private readonly table: string;
  private readonly writeVersions = new Map<string, number>();
  private readonly owned: boolean;
  private closed = false;

  onDecodeFailure: (kind: EntityKind, id: string, reason: string) => void = () => {};

  constructor(private readonly db: PgConnection, options: { schema?: string; owned?: boolean } = {}) {
    const schema = options.schema ?? "public";
    this.table = `${quoteIdentifier(schema)}.entities`;
    this.owned = options.owned ?? true;
    db.script(entitiesDDL(schema));
  }

  static temporary(): LocalStore {
    const { connection, schema } = temporarySchema("store");
    return new LocalStore(connection, { schema, owned: false });
  }

  get connection(): PgConnection {
    return this.db;
  }

  close(): void {
    if (this.closed) return;
    this.closed = true;
    if (this.owned) this.db.close();
  }

  upsert<T extends { id: string }>(kind: EntityKind, value: T): void {
    this.db.execute(upsertSQL(this.table), [kind, value.id, JSON.stringify(value), new Date().toISOString(), ...documentKeys(value)]);
    this.bump(kind, value.id);
  }

  mutate<T extends { id: string }>(kind: EntityKind, id: string, schema: Schema<T>, apply: (value: T) => boolean): T | null {
    return this.db.transaction(() => {
      const row = this.db.get<Row>(`SELECT id, doc FROM ${this.table} WHERE kind = $1 AND id = $2 FOR UPDATE`, [kind, id]);
      const value = row === null ? null : this.decode(kind, row, schema);
      if (value === null || !apply(value)) return null;
      this.upsert(kind, value);
      return value;
    });
  }

  fetch<T>(kind: EntityKind, id: string, schema: Schema<T>): T | null {
    const row = this.db.get<Row>(`SELECT id, doc FROM ${this.table} WHERE kind = $1 AND id = $2`, [kind, id]);
    return row ? this.decode(kind, row, schema) : null;
  }

  fetchAll<T>(kind: EntityKind, schema: Schema<T>, where?: Where): T[] {
    const { clause, parameter } = condition(where);
    const rows = this.db.query<Row>(
      `SELECT id, doc FROM ${this.table} WHERE kind = $1${clause} ORDER BY updated_at, seq`,
      parameter === undefined ? [kind] : [kind, parameter],
    );
    const results: T[] = [];
    for (const row of rows) {
      const value = this.decode(kind, row, schema);
      if (value !== null) results.push(value);
    }
    return results;
  }

  count(kind: EntityKind, where?: Where): number {
    const { clause, parameter } = condition(where);
    const row = this.db.get<{ n: string }>(
      `SELECT count(*) AS n FROM ${this.table} WHERE kind = $1${clause}`,
      parameter === undefined ? [kind] : [kind, parameter],
    );
    return Number(row?.n ?? 0);
  }

  stamps(kind: EntityKind): Record<string, string> {
    const rows = this.db.query<{ id: string }>(`SELECT id FROM ${this.table} WHERE kind = $1`, [kind]);
    const result: Record<string, string> = {};
    for (const { id } of rows) result[id] = String(this.writeVersions.get(`${kind}:${id}`) ?? 0);
    return result;
  }

  deleteAll(kind: EntityKind, documentKey: string, notIn: string[]): number {
    const allowed = new Set(notIn);
    const rows = this.db.query<{ id: string; doc: string }>(`SELECT id, doc FROM ${this.table} WHERE kind = $1`, [kind]);
    const doomed = rows.filter((row) => {
      let value: string | null = null;
      try {
        value = documentValue(JSON.parse(row.doc), `$.${documentKey}`);
      } catch {
      }
      return notIn.length === 0 || value === null || !allowed.has(value);
    });
    for (const { id } of doomed) this.delete(kind, id);
    return doomed.length;
  }

  deleteByIDPrefix(kind: EntityKind, prefix: string): number {
    if (prefix === "") return 0;
    const rows = this.db.query<{ id: string }>(`SELECT id FROM ${this.table} WHERE kind = $1 AND starts_with(id, $2)`, [kind, prefix]);
    for (const { id } of rows) this.delete(kind, id);
    return rows.length;
  }

  delete(kind: EntityKind, id: string): void {
    this.db.execute(`DELETE FROM ${this.table} WHERE kind = $1 AND id = $2`, [kind, id]);
    this.bump(kind, id);
  }

  private bump(kind: EntityKind, id: string): void {
    const key = `${kind}:${id}`;
    this.writeVersions.set(key, (this.writeVersions.get(key) ?? 0) + 1);
  }

  private decode<T>(kind: EntityKind, row: Row, schema: Schema<T>): T | null {
    let raw: unknown;
    try {
      raw = JSON.parse(row.doc);
    } catch {
      this.onDecodeFailure(kind, row.id, "JSON 이 아닙니다");
      return null;
    }
    const parsed = schema.safeParse(raw);
    if (parsed.success) return parsed.data;
    const issue = parsed.error.issues[0];
    this.onDecodeFailure(kind, row.id, issue ? `${issue.path.join(".")}: ${issue.message}` : "스키마 불일치");
    return null;
  }
}

interface Row {
  [column: string]: string | null;
  id: string;
  doc: string;
}

function condition(where: Where | undefined): { clause: string; parameter?: string } {
  if (!where) return { clause: "" };
  const expression = KEY_COLUMNS[where.field];
  if ("equals" in where) {
    return { clause: ` AND ${expression} = $2`, parameter: where.equals };
  }
  return { clause: ` AND ${expression} >= $2`, parameter: toISO(where.atOrAfter) };
}
