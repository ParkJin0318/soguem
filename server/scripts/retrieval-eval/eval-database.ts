import { join } from "node:path";
import { PostgresCluster } from "../../core/data/postgres/cluster.ts";
import type { PgConnection } from "../../core/data/postgres/connection.ts";
import { findPostgres, missingPostgresMessage } from "../../core/data/postgres/distribution.ts";
import { supportDirectory } from "../../core/data/paths.ts";
import { KnowledgeIndex } from "../../core/data/retrieval/knowledge-index.ts";

const results = join(import.meta.dir, "results");
let opened: { cluster: PostgresCluster; connection: PgConnection } | undefined;

export function evalConnection(): PgConnection {
  if (opened === undefined) {
    const distribution = findPostgres(supportDirectory());
    if (distribution === undefined) throw new Error(missingPostgresMessage(supportDirectory()));
    const cluster = PostgresCluster.start({ distribution, dataDirectory: join(results, "postgres"), logPath: join(results, "postgres.log"), durable: false, followParent: true });
    opened = { cluster, connection: cluster.connect(undefined, "soguem-eval") };
    process.once("exit", () => closeEvalDatabase());
  }
  return opened.connection;
}

export function evalIndex(name: string): KnowledgeIndex {
  return KnowledgeIndex.open(evalConnection(), name);
}

export function dropEvalIndex(name: string): void {
  evalConnection().script(`DROP SCHEMA IF EXISTS "${name}" CASCADE;`);
}

export function evalIndexExists(name: string): boolean {
  return evalConnection().get("SELECT 1 AS present FROM pg_namespace WHERE nspname = $1", [name]) !== null;
}

export function restoreEvalDump(path: string): void {
  evalConnection();
  opened!.cluster.restoreFrom(path);
}

export function closeEvalDatabase(): void {
  if (opened === undefined) return;
  try {
    opened.connection.close();
  } catch {
  }
  opened.cluster.stop("fast");
  opened = undefined;
}
