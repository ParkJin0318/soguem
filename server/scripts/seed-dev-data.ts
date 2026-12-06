import { Database } from "bun:sqlite";
import { existsSync, mkdirSync, rmSync } from "node:fs";
import { join } from "node:path";
import { legacySupportDirectory, lockPath, supportDirectory } from "../core/data/paths.ts";
import { clusterDirectory, DATABASE_NAME, DATABASE_PORT, DATABASE_USER, hasCluster, PostgresCluster, postmasterPID, socketDirectoryFor } from "../core/data/postgres/cluster.ts";
import { findPostgres, missingPostgresMessage } from "../core/data/postgres/distribution.ts";

const source = legacySupportDirectory;
const target = supportDirectory();
const force = process.argv.includes("--force");
if (source === target) {
  console.error(`원본과 사본의 자리가 같습니다: ${source} — SOGUEM_HOME 을 개발용 폴더로 주십시오`);
  process.exit(1);
}
if (existsSync(lockPath())) {
  console.error(`개발 서버가 돌고 있습니다(${lockPath()}). 내린 뒤 다시 부르십시오`);
  process.exit(1);
}
const present = hasCluster(clusterDirectory(target)) || existsSync(join(target, "soguem.sqlite3"));
if (present && !force) {
  console.error(`이미 사본이 있습니다: ${target}\n덮어쓰려면 --force 를 붙이십시오`);
  process.exit(1);
}
mkdirSync(target, { recursive: true });
rmSync(clusterDirectory(target), { recursive: true, force: true });
rmSync(join(target, "soguem.sqlite3"), { force: true });

const sourceCluster = clusterDirectory(source);
if (hasCluster(sourceCluster)) {
  const pid = postmasterPID(sourceCluster);
  if (pid === undefined) {
    console.error(`설치본의 데이터베이스가 내려가 있습니다(${sourceCluster}). 앱을 열어 서버를 세운 뒤 다시 부르십시오`);
    process.exit(1);
  }
  const distribution = findPostgres(target) ?? findPostgres(source);
  if (distribution === undefined) {
    console.error(missingPostgresMessage(target));
    process.exit(1);
  }
  const dump = join(target, "seed.dump");
  const result = Bun.spawnSync([
    distribution.bin("pg_dump"), "-h", socketDirectoryFor(sourceCluster), "-p", String(DATABASE_PORT), "-U", DATABASE_USER,
    "-Fc", "-f", dump, "--exclude-schema", "knowledge", "--exclude-schema", "wiki", "--exclude-extension", "vector", "--exclude-extension", "pg_textsearch", DATABASE_NAME,
  ], { stdout: "pipe", stderr: "pipe" });
  if (result.exitCode !== 0) {
    console.error(`설치본에서 사본을 뜨지 못했습니다: ${result.stderr.toString().trim()}`);
    process.exit(1);
  }
  const cluster = PostgresCluster.start({ distribution, dataDirectory: clusterDirectory(target) });
  try {
    cluster.restoreFrom(dump);
    const db = cluster.connect();
    const rows = db.query<{ kind: string; n: string }>("SELECT kind, count(*) AS n FROM public.entities GROUP BY kind ORDER BY kind");
    db.close();
    console.log(`복사했습니다: ${clusterDirectory(target)}`);
    for (const row of rows) console.log(`  ${row.kind}: ${row.n}`);
  } finally {
    cluster.stopAndWait();
    rmSync(dump, { force: true });
  }
} else {
  const sqlite = join(source, "soguem.sqlite3");
  if (!existsSync(sqlite)) {
    console.error(`원본 DB 가 없습니다: ${sourceCluster}·${sqlite}`);
    process.exit(1);
  }
  const db = new Database(sqlite, { readonly: true });
  db.run("VACUUM INTO ?", [join(target, "soguem.sqlite3")]);
  const rows = db.query("SELECT kind, COUNT(*) AS n FROM entities GROUP BY kind ORDER BY kind").all() as { kind: string; n: number }[];
  db.close();
  console.log(`복사했습니다(SQLite — 개발 서버가 처음 뜰 때 Postgres 로 옮긴다): ${join(target, "soguem.sqlite3")}`);
  for (const row of rows) console.log(`  ${row.kind}: ${row.n}`);
}
