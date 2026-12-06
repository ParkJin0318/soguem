import { closeSync, existsSync, mkdirSync, openSync, readFileSync, renameSync, rmSync, statSync } from "node:fs";
import { createHash } from "node:crypto";
import { dirname, join } from "node:path";
import { processAlive } from "../process-alive.ts";
import { PgConnection, PgError } from "./connection.ts";
import { POSTGRES_MAJOR, type PostgresDistribution } from "./distribution.ts";
import { t } from "../../../../shared/i18n.ts";

export const DATABASE_USER = "soguem";
export const DATABASE_NAME = "soguem";
export const DATABASE_PORT = 5432;
export const CLUSTER_DIRECTORY = "database";
export const EXTENSIONS = ["vector", "pg_textsearch"] as const;
export const DERIVED_SCHEMAS = ["knowledge", "wiki"] as const;

const SOCKET_PATH_LIMIT = 100;
const START_TIMEOUT_MS = 60_000;
const STOP_TIMEOUT_MS = 30_000;
const POLL_MS = 25;

export interface ClusterOptions {
  distribution: PostgresDistribution;
  dataDirectory: string;
  logPath?: string;
  durable?: boolean;
  followParent?: boolean;
  startTimeoutMs?: number;
}

export function clusterDirectory(home: string): string {
  return join(home, CLUSTER_DIRECTORY);
}

export function socketDirectoryFor(dataDirectory: string): string {
  if (Buffer.byteLength(join(dataDirectory, `.s.PGSQL.${DATABASE_PORT}.lock`)) <= SOCKET_PATH_LIMIT) return dataDirectory;
  const hash = createHash("sha256").update(dataDirectory).digest("hex").slice(0, 12);
  return join("/tmp", `soguem-pg-${hash}`);
}

function exited(pid: number): boolean {
  const stat = Bun.spawnSync(["ps", "-o", "stat=", "-p", String(pid)], { stdout: "pipe", stderr: "ignore" }).stdout.toString().trim();
  return stat === "" || stat.startsWith("Z");
}

function commandOf(pid: number): string {
  return Bun.spawnSync(["ps", "-o", "command=", "-p", String(pid)], { stdout: "pipe", stderr: "ignore" }).stdout.toString().trim();
}

export function postmasterPID(dataDirectory: string): number | undefined {
  try {
    const pid = Number(readFileSync(join(dataDirectory, "postmaster.pid"), "utf8").split("\n")[0]);
    return Number.isInteger(pid) && pid > 0 ? pid : undefined;
  } catch {
    return undefined;
  }
}

function tail(path: string | undefined, lines = 12): string {
  if (path === undefined) return "";
  try {
    return readFileSync(path, "utf8").trimEnd().split("\n").slice(-lines).join("\n");
  } catch {
    return "";
  }
}

export class PostgresCluster {
  readonly socketDirectory: string;
  private pidValue: number | undefined;
  private child: ReturnType<typeof Bun.spawn> | undefined;
  private adoptedValue = false;

  private constructor(readonly options: ClusterOptions) {
    this.socketDirectory = socketDirectoryFor(options.dataDirectory);
  }

  get dataDirectory(): string {
    return this.options.dataDirectory;
  }

  get distribution(): PostgresDistribution {
    return this.options.distribution;
  }

  get adopted(): boolean {
    return this.adoptedValue;
  }

  get pid(): number | undefined {
    return this.pidValue;
  }

  static start(options: ClusterOptions): PostgresCluster {
    const cluster = new PostgresCluster(options);
    cluster.initialize();
    cluster.launch();
    cluster.prepare();
    return cluster;
  }

  connect(database: string = DATABASE_NAME, applicationName?: string): PgConnection {
    return PgConnection.open({
      libpq: this.distribution.libpq,
      socketDirectory: this.socketDirectory,
      port: DATABASE_PORT,
      database,
      user: DATABASE_USER,
      ...(applicationName !== undefined ? { applicationName } : {}),
    });
  }

  private initialize(): void {
    const data = this.dataDirectory;
    const versionFile = join(data, "PG_VERSION");
    if (existsSync(versionFile)) {
      const major = readFileSync(versionFile, "utf8").trim();
      if (major !== POSTGRES_MAJOR) {
        throw new PgError(t("The data folder ({data}) is PostgreSQL {major}. This server runs {POSTGRES_MAJOR}, so it won't open it. Move the data with a dump and restore.", { data, major, POSTGRES_MAJOR }));
      }
      return;
    }
    mkdirSync(dirname(data), { recursive: true });
    const staging = `${data}.init-${process.pid}`;
    rmSync(staging, { recursive: true, force: true });
    const result = Bun.spawnSync([
      this.distribution.bin("initdb"), "-D", staging, "-U", DATABASE_USER, "-A", "trust", "-E", "UTF8",
      "--locale=C", "--locale-provider=builtin", "--builtin-locale=C.UTF-8", "--no-instructions",
      ...(this.options.durable === false ? ["--no-sync"] : []),
    ], { stdout: "pipe", stderr: "pipe", env: { PATH: "/usr/bin:/bin", LANG: "C" } });
    if (result.exitCode !== 0) {
      rmSync(staging, { recursive: true, force: true });
      const reason = result.stderr.toString().trim().split("\n").slice(-3).join(" ");
      throw new PgError(t("initdb failed: {reason}", { reason }));
    }
    renameSync(staging, data);
  }

  private launch(): void {
    const data = this.dataDirectory;
    if (this.socketDirectory !== data) ensurePrivateDirectory(this.socketDirectory);
    const existing = postmasterPID(data);
    if (existing !== undefined && processAlive(existing)) {
      const command = commandOf(existing);
      const ours = command.startsWith(`${this.distribution.bin("postgres")} `);
      if (command.includes(data) && ours && this.adopt(existing)) return;
      if (command.includes(data) && /\/postgres\s/.test(`${command} `)) {
        process.kill(existing, "SIGINT");
        if (!waitUntil(() => exited(existing), STOP_TIMEOUT_MS)) throw new PgError(t("The previous postgres (pid {existing}) won't shut down", { existing }));
      } else if (!command.includes(data)) {
        rmSync(join(data, "postmaster.pid"), { force: true });
      }
    }
    const settings: Record<string, string> = {
      listen_addresses: "",
      port: String(DATABASE_PORT),
      unix_socket_directories: `"${this.socketDirectory}"`,
      unix_socket_permissions: "0700",
      shared_preload_libraries: "pg_textsearch",
      max_connections: "40",
      timezone: "UTC",
      log_timezone: "UTC",
      jit: "off",
      log_destination: "stderr",
      logging_collector: "off",
      log_line_prefix: "%m [%p] ",
      wal_level: "minimal",
      max_wal_senders: "0",
      ...(this.options.durable === false ? { fsync: "off", synchronous_commit: "off", full_page_writes: "off" } : {}),
    };
    const args = Object.entries(settings).flatMap(([key, value]) => ["-c", `${key}=${value}`]);
    let log: number | "ignore" = "ignore";
    if (this.options.logPath !== undefined) {
      mkdirSync(dirname(this.options.logPath), { recursive: true });
      log = openSync(this.options.logPath, "a");
    }
    const command = [this.distribution.bin("postgres"), "-D", data, ...args];
    const follow = this.options.followParent === true;
    try {
      this.child = Bun.spawn(follow ? ["/bin/sh", "-c", '"$@" & pg=$!; cat > /dev/null; kill -QUIT "$pg" 2>/dev/null', "sh", ...command] : command, {
        stdin: follow ? "pipe" : "ignore", stdout: log, stderr: log, env: { PATH: "/usr/bin:/bin", LANG: "C", TZ: "UTC" },
      });
    } finally {
      if (typeof log === "number") closeSync(log);
    }
    this.child.unref();
    const pid = this.child.pid;
    this.pidValue = pid;
    const timeout = this.options.startTimeoutMs ?? START_TIMEOUT_MS;
    const deadline = Date.now() + timeout;
    for (let tick = 0; ; tick += 1) {
      if (this.ready()) {
        if (follow) this.pidValue = postmasterPID(data) ?? pid;
        return;
      }
      if (tick % 8 === 7 && exited(pid)) {
        this.pidValue = undefined;
        throw new PgError(t("postgres couldn't start. {logPath}", { logPath: tail(this.options.logPath) }).trim());
      }
      if (Date.now() > deadline) {
        const seconds = Math.round(timeout / 1000);
        const log = tail(this.options.logPath);
        throw new PgError(t("postgres wasn't ready within {seconds, plural, one {# second} other {# seconds}}. {log}", { seconds, log }).trim());
      }
      Bun.sleepSync(POLL_MS);
    }
  }

  private adopt(pid: number): boolean {
    const deadline = Date.now() + (this.options.startTimeoutMs ?? START_TIMEOUT_MS);
    while (Date.now() < deadline && !exited(pid)) {
      if (this.ready()) {
        this.pidValue = pid;
        this.adoptedValue = true;
        return true;
      }
      Bun.sleepSync(POLL_MS * 4);
    }
    return false;
  }

  private ready(): boolean {
    try {
      this.connect("postgres", "soguem-probe").close();
      return true;
    } catch {
      return false;
    }
  }

  private prepare(): void {
    const admin = this.connect("postgres", "soguem-setup");
    try {
      if (admin.get("SELECT 1 AS present FROM pg_database WHERE datname = $1", [DATABASE_NAME]) === null) {
        admin.script(`CREATE DATABASE ${DATABASE_NAME}`);
      }
    } finally {
      admin.close();
    }
    const db = this.connect(DATABASE_NAME, "soguem-setup");
    try {
      db.script(`
        CREATE EXTENSION IF NOT EXISTS vector;
        CREATE EXTENSION IF NOT EXISTS pg_textsearch;
        ALTER EXTENSION vector UPDATE;
        ALTER EXTENSION pg_textsearch UPDATE;
      `);
    } finally {
      db.close();
    }
  }

  stop(mode: "fast" | "immediate" = "fast"): void {
    const pid = this.pidValue;
    if (pid === undefined) return;
    try {
      process.kill(pid, mode === "fast" ? "SIGINT" : "SIGQUIT");
    } catch {
    }
  }

  stopAndWait(timeoutMs = STOP_TIMEOUT_MS): boolean {
    const pid = this.pidValue;
    if (pid === undefined) return true;
    this.stop("fast");
    const done = waitUntil(() => exited(pid), timeoutMs);
    if (done) this.pidValue = undefined;
    return done;
  }

  dumpTo(target: string): void {
    mkdirSync(dirname(target), { recursive: true });
    const result = Bun.spawnSync([
      this.distribution.bin("pg_dump"), "-h", this.socketDirectory, "-p", String(DATABASE_PORT), "-U", DATABASE_USER,
      "-Fc", "-f", target, ...DERIVED_SCHEMAS.flatMap((schema) => ["--exclude-schema", schema]),
      ...EXTENSIONS.flatMap((name) => ["--exclude-extension", name]), DATABASE_NAME,
    ], { stdout: "pipe", stderr: "pipe", env: { PATH: "/usr/bin:/bin", LANG: "C" } });
    if (result.exitCode !== 0) throw new PgError(t("pg_dump failed: {stderr}", { stderr: result.stderr.toString().trim() }));
  }

  restoreFrom(source: string): void {
    const result = Bun.spawnSync([
      this.distribution.bin("pg_restore"), "-h", this.socketDirectory, "-p", String(DATABASE_PORT), "-U", DATABASE_USER,
      "--clean", "--if-exists", "--no-owner", "-d", DATABASE_NAME, source,
    ], { stdout: "pipe", stderr: "pipe", env: { PATH: "/usr/bin:/bin", LANG: "C" } });
    if (result.exitCode !== 0) throw new PgError(t("pg_restore failed: {stderr}", { stderr: result.stderr.toString().trim() }));
  }

  databaseBytes(): number | undefined {
    try {
      const db = this.connect(DATABASE_NAME, "soguem-status");
      try {
        return Number(db.get<{ size: string }>("SELECT pg_database_size(current_database())::text AS size")?.size ?? 0);
      } finally {
        db.close();
      }
    } catch {
      return undefined;
    }
  }
}

function ensurePrivateDirectory(path: string): void {
  mkdirSync(path, { recursive: true, mode: 0o700 });
  const stat = statSync(path);
  if (stat.uid !== process.getuid?.() || (stat.mode & 0o077) !== 0) {
    throw new PgError(t("The socket folder ({path}) isn't private to this user. Delete it and start again", { path }));
  }
}

function waitUntil(done: () => boolean, timeoutMs: number): boolean {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (done()) return true;
    Bun.sleepSync(POLL_MS * 2);
  }
  return done();
}

export function hasCluster(dataDirectory: string): boolean {
  try {
    return statSync(join(dataDirectory, "PG_VERSION")).isFile();
  } catch {
    return false;
  }
}
