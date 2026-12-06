import { mkdtempSync, readdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { PgConnection, PgError } from "./connection.ts";
import { PostgresCluster, postmasterPID } from "./cluster.ts";
import { findPostgres, missingPostgresMessage } from "./distribution.ts";
import { supportDirectory } from "../paths.ts";
import { processAlive } from "../process-alive.ts";

const PREFIX = "soguem-pg-temp-";

interface Shared {
  cluster: PostgresCluster;
  connection: PgConnection;
  directory: string;
  next: number;
}

let shared: Shared | undefined;

export function reapTemporaryClusters(directory = tmpdir()): number {
  let names: string[];
  try {
    names = readdirSync(directory);
  } catch {
    return 0;
  }
  let reaped = 0;
  for (const name of names) {
    if (!name.startsWith(PREFIX)) continue;
    const owner = Number(name.slice(PREFIX.length).split("-")[0]);
    if (!(owner > 0) || owner === process.pid || processAlive(owner)) continue;
    const path = join(directory, name);
    const pid = postmasterPID(join(path, "data"));
    if (pid !== undefined) {
      try {
        process.kill(pid, "SIGQUIT");
      } catch {
      }
    }
    rmSync(path, { recursive: true, force: true });
    reaped += 1;
  }
  return reaped;
}

function start(): Shared {
  const distribution = findPostgres(supportDirectory());
  if (distribution === undefined) throw new PgError(missingPostgresMessage(supportDirectory()));
  reapTemporaryClusters();
  const directory = mkdtempSync(join(tmpdir(), `${PREFIX}${process.pid}-`));
  const cluster = PostgresCluster.start({
    distribution, dataDirectory: join(directory, "data"), logPath: join(directory, "postgres.log"), durable: false, followParent: true,
  });
  const connection = cluster.connect(undefined, "soguem-temporary");
  process.once("exit", () => {
    try {
      connection.close();
    } catch {
    }
    cluster.stop("immediate");
    rmSync(directory, { recursive: true, force: true });
  });
  return { cluster, connection, directory, next: 0 };
}

export function temporarySchema(label = "t"): { connection: PgConnection; schema: string } {
  shared ??= start();
  const schema = `${label}${shared.next}`;
  shared.next += 1;
  shared.connection.script(`DROP SCHEMA IF EXISTS ${schema} CASCADE; CREATE SCHEMA ${schema};`);
  return { connection: shared.connection, schema };
}
