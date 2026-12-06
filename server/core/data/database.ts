import { join } from "node:path";
import { LocalStore } from "./local-store.ts";
import { importLegacyStore, type LegacyImportResult } from "./legacy-import.ts";
import { clusterDirectory, PostgresCluster } from "./postgres/cluster.ts";
import { findPostgres, missingPostgresMessage, pruneDistributions } from "./postgres/distribution.ts";
import { PgError } from "./postgres/connection.ts";

export interface OpenedDatabase {
  cluster: PostgresCluster;
  store: LocalStore;
  legacy: LegacyImportResult;
}

export function postgresLogPath(home: string): string {
  return join(home, "logs", "postgres.log");
}

export function openDatabase(home: string, env: Readonly<Record<string, string | undefined>> = process.env): OpenedDatabase {
  const distribution = findPostgres(home, env);
  if (distribution === undefined) throw new PgError(missingPostgresMessage(home));
  const cluster = PostgresCluster.start({ distribution, dataDirectory: clusterDirectory(home), logPath: postgresLogPath(home) });
  let store: LocalStore | undefined;
  try {
    store = new LocalStore(cluster.connect(undefined, "soguem-server"));
    const legacy = importLegacyStore(store.connection, home);
    if (distribution.prefix.startsWith(join(home, "postgres"))) pruneDistributions(home, distribution.key);
    return { cluster, store, legacy };
  } catch (error) {
    store?.close();
    cluster.stop("fast");
    throw error;
  }
}

export function describeLegacyImport(result: LegacyImportResult): string | undefined {
  switch (result.status) {
    case "absent":
      return undefined;
    case "imported":
      return `예전 SQLite 원본을 Postgres 로 옮겼습니다: ${result.rows}행(JSON 아님 ${result.rejected}) — 원본은 ${result.renamedTo} 에 둡니다`;
    case "cleaned":
      return `옮긴 뒤 남은 SQLite 원본의 이름을 바꿨습니다: ${result.renamedTo}`;
    case "skipped":
      return result.reason;
  }
}
