import { Database } from "bun:sqlite";
import { existsSync, readdirSync, rmSync } from "node:fs";
import { join } from "node:path";
import type { KnowledgeIndex } from "./retrieval/knowledge-index.ts";

export const LEGACY_DERIVED_FILES = ["index.sqlite3", "knowledge-index.sqlite3"] as const;
const LEGACY_WIKI = /^wiki-index(-[0-9a-f]+)?\.sqlite3(-wal|-shm)?$/;

export interface LegacyDerivedResult {
  adopted: number;
  removed: string[];
}

function readVectors(path: string): { model: string; dim: number; rows: { key: string; vector: Float32Array }[] } | undefined {
  const db = new Database(path);
  try {
    const meta = db.query("SELECT value FROM meta WHERE key = 'model'").get() as { value: string } | null;
    if (meta === null) return undefined;
    const at = meta.value.lastIndexOf("#");
    const model = meta.value.slice(0, at);
    const dim = Number(meta.value.slice(at + 1));
    if (at <= 0 || !Number.isInteger(dim) || dim <= 0) return undefined;
    const rows = (db.query("SELECT key, embedding FROM vectors").all() as { key: string; embedding: Uint8Array }[]).map((row) => ({
      key: row.key,
      vector: new Float32Array(row.embedding.slice().buffer, 0, row.embedding.byteLength / 4),
    }));
    return { model, dim, rows };
  } catch {
    return undefined;
  } finally {
    db.close();
  }
}

export function adoptLegacyDerived(index: KnowledgeIndex, home: string): LegacyDerivedResult {
  const result: LegacyDerivedResult = { adopted: 0, removed: [] };
  if (index.model() === undefined) {
    for (const name of LEGACY_DERIVED_FILES) {
      const path = join(home, name);
      if (!existsSync(path)) continue;
      const found = readVectors(path);
      if (found === undefined || found.rows.length === 0) continue;
      result.adopted = index.adoptVectors(found.model, found.dim, found.rows);
      break;
    }
  }
  let names: string[] = [];
  try {
    names = readdirSync(home);
  } catch {
    return result;
  }
  for (const name of names) {
    const legacy = LEGACY_DERIVED_FILES.some((file) => name === file || name === `${file}-wal` || name === `${file}-shm`) || LEGACY_WIKI.test(name);
    if (!legacy) continue;
    rmSync(join(home, name), { force: true });
    result.removed.push(name);
  }
  return result;
}
