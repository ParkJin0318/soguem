import { cpSync, existsSync, readdirSync, readFileSync, renameSync, rmSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { t } from "../../../../shared/i18n.ts";

export const POSTGRES_BUILD = {
  postgres: "18.7",
  pgvector: "0.8.7",
  textsearch: "1.5.1",
} as const;

export const POSTGRES_MAJOR = POSTGRES_BUILD.postgres.split(".")[0]!;

export function postgresArch(arch: string = process.arch): string {
  return arch === "x64" ? "x86_64" : arch;
}

export function postgresKey(arch?: string): string {
  return `pg${POSTGRES_BUILD.postgres}-vector${POSTGRES_BUILD.pgvector}-textsearch${POSTGRES_BUILD.textsearch}-${postgresArch(arch)}`;
}

export interface PostgresDistribution {
  prefix: string;
  key: string;
  bin(name: "postgres" | "initdb" | "pg_dump" | "pg_restore" | "psql" | "pg_ctl"): string;
  libpq: string;
}

export function distributionAt(prefix: string): PostgresDistribution {
  let key = postgresKey();
  try {
    key = readFileSync(join(prefix, ".key"), "utf8").trim() || key;
  } catch {
  }
  return {
    prefix,
    key,
    bin: (name) => join(prefix, "bin", name),
    libpq: join(prefix, "lib", "libpq.5.dylib"),
  };
}

function complete(prefix: string): boolean {
  return existsSync(join(prefix, ".complete")) && existsSync(join(prefix, "bin", "postgres")) && existsSync(join(prefix, "lib", "libpq.5.dylib"));
}

export function buildCacheDirectory(): string {
  return join(homedir(), "Library", "Caches", "soguem", "postgres");
}

export function installedDirectory(home: string): string {
  return join(home, "postgres");
}

export function findPostgres(home: string, env: Readonly<Record<string, string | undefined>> = process.env): PostgresDistribution | undefined {
  const given = env.SOGUEM_POSTGRES;
  if (given !== undefined && given !== "") return complete(given) ? distributionAt(given) : undefined;
  for (const prefix of [join(installedDirectory(home), postgresKey()), join(buildCacheDirectory(), postgresKey())]) {
    if (complete(prefix)) return distributionAt(prefix);
  }
  return undefined;
}

export function missingPostgresMessage(home: string): string {
  return t("The PostgreSQL build ({postgresKey}) is missing. Install it from the app bundle ({home}) or build it in the repo with scripts/build-postgres.sh.", { postgresKey: postgresKey(), home: join(installedDirectory(home), postgresKey()) });
}

export function installPostgres(source: string, home: string): string | undefined {
  if (!complete(source)) return undefined;
  const key = distributionAt(source).key;
  const target = join(installedDirectory(home), key);
  if (complete(target)) return target;
  const staging = `${target}.installing.${process.pid}`;
  rmSync(staging, { recursive: true, force: true });
  cpSync(source, staging, { recursive: true, verbatimSymlinks: true });
  rmSync(target, { recursive: true, force: true });
  renameSync(staging, target);
  return target;
}

export function pruneDistributions(home: string, keep: string): string[] {
  const directory = installedDirectory(home);
  let names: string[];
  try {
    names = readdirSync(directory);
  } catch {
    return [];
  }
  const removed: string[] = [];
  for (const name of names) {
    if (name === keep || join(directory, name) === keep) continue;
    rmSync(join(directory, name), { recursive: true, force: true });
    removed.push(name);
  }
  return removed;
}
