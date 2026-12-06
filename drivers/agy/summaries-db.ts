import { Database } from "bun:sqlite";
import { existsSync } from "node:fs";

function readable(open: () => Database): Database | undefined {
  let db: Database | undefined;
  try {
    db = open();
    db.query("SELECT count(*) FROM sqlite_master").get();
    return db;
  } catch {
    try {
      db?.close();
    } catch {
    }
    return undefined;
  }
}

export function openAgyDatabase(path: string): Database | undefined {
  if (!existsSync(path)) return undefined;
  return readable(() => new Database(path, { readonly: true }))
    ?? readable(() => new Database(`file:${encodeURI(path)}?immutable=1`, { readonly: true }));
}

export const openAgySummaries = openAgyDatabase;
