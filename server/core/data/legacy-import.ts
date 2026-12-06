import { Database } from "bun:sqlite";
import { existsSync, renameSync } from "node:fs";
import { join } from "node:path";
import type { PgConnection } from "./postgres/connection.ts";
import { documentKeys, upsertSQL } from "./local-store.ts";
import { t } from "../../../shared/i18n.ts";

export const LEGACY_DATABASE_FILE = "soguem.sqlite3";
const MIGRATION = "legacy-sqlite";
const BATCH = 200;

export type LegacyImportResult =
  | { status: "absent" }
  | { status: "imported"; rows: number; rejected: number; byKind: Record<string, number>; renamedTo: string }
  | { status: "cleaned"; renamedTo: string }
  | { status: "skipped"; reason: string };

function ensureTables(db: PgConnection): void {
  db.script(`
    CREATE TABLE IF NOT EXISTS public.migrations (name text PRIMARY KEY, at text NOT NULL, detail json NOT NULL);
    CREATE TABLE IF NOT EXISTS public.legacy_rejects (kind text NOT NULL, id text NOT NULL, raw text NOT NULL, updated_at text NOT NULL, PRIMARY KEY (kind, id));
  `);
}

function renameLegacy(home: string): string {
  const stamp = new Date().toISOString().replace(/[-:]/g, "").replace(/\.\d+Z$/, "Z");
  const target = `${LEGACY_DATABASE_FILE}.migrated-${stamp}`;
  for (const suffix of ["", "-wal", "-shm"]) {
    const from = join(home, `${LEGACY_DATABASE_FILE}${suffix}`);
    if (existsSync(from)) renameSync(from, join(home, `${target}${suffix}`));
  }
  return join(home, target);
}

interface LegacyRow {
  kind: string;
  id: string;
  json: string;
  updated_at: string;
}

export function importLegacyStore(db: PgConnection, home: string, table = "public.entities"): LegacyImportResult {
  const path = join(home, LEGACY_DATABASE_FILE);
  if (!existsSync(path)) return { status: "absent" };
  ensureTables(db);
  if (db.get("SELECT 1 AS done FROM public.migrations WHERE name = $1", [MIGRATION]) !== null) {
    return { status: "cleaned", renamedTo: renameLegacy(home) };
  }
  const present = Number(db.get<{ n: string }>(`SELECT count(*) AS n FROM ${table}`)?.n ?? 0);
  if (present > 0) {
    return { status: "skipped", reason: `Postgres 의 entities 에 이미 ${present}행이 있어 ${path} 를 옮기지 않았습니다` };
  }
  const sqlite = new Database(path);
  let rows: LegacyRow[];
  try {
    const hasTable = sqlite.query("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'entities'").get() !== null;
    rows = hasTable ? sqlite.query("SELECT kind, id, json, updated_at FROM entities ORDER BY rowid").all() as LegacyRow[] : [];
  } finally {
    sqlite.close();
  }
  const accepted: { row: LegacyRow; keys: (string | null)[] }[] = [];
  const rejected: LegacyRow[] = [];
  for (const row of rows) {
    try {
      accepted.push({ row, keys: documentKeys(JSON.parse(row.json)) });
    } catch {
      rejected.push(row);
    }
  }
  const byKind: Record<string, number> = {};
  for (const row of rows) byKind[row.kind] = (byKind[row.kind] ?? 0) + 1;
  db.transaction(() => {
    for (let start = 0; start < accepted.length; start += BATCH) {
      const batch = accepted.slice(start, start + BATCH);
      db.execute(upsertSQL(table, batch.length), batch.flatMap(({ row, keys }) => [row.kind, row.id, row.json, row.updated_at, ...keys]));
    }
    for (const row of rejected) {
      db.execute(
        "INSERT INTO public.legacy_rejects (kind, id, raw, updated_at) VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING",
        [row.kind, row.id, row.json, row.updated_at],
      );
    }
    const counted = db.query<{ kind: string; n: string }>(`SELECT kind, count(*) AS n FROM ${table} GROUP BY kind`);
    const stored: Record<string, number> = {};
    for (const row of counted) stored[row.kind] = Number(row.n);
    for (const row of rejected) stored[row.kind] = (stored[row.kind] ?? 0) + 1;
    for (const [kind, n] of Object.entries(byKind)) {
      if (stored[kind] !== n) throw new Error(t("The number of moved {kind} rows doesn't match (SQLite {n}, Postgres {kind2}). Rolled back.", { kind, n, kind2: stored[kind] ?? 0 }));
    }
    db.execute("INSERT INTO public.migrations (name, at, detail) VALUES ($1, $2, $3)", [
      MIGRATION, new Date().toISOString(), JSON.stringify({ source: path, rows: rows.length, rejected: rejected.length, byKind }),
    ]);
  });
  return { status: "imported", rows: rows.length, rejected: rejected.length, byKind, renamedTo: renameLegacy(home) };
}
