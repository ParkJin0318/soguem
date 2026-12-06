import { CONNECTION_OK, cString, libpq, PG_DIAG_SQLSTATE, PGRES_COMMAND_OK, PGRES_TUPLES_OK, pointerOf, PQTRANS_IDLE, primitive } from "./libpq.ts";
import type { Pointer } from "bun:ffi";
import { t } from "../../../../shared/i18n.ts";

export type PgParameter = string | number | bigint | boolean | null | undefined;
export type PgRow = Record<string, string | null>;

export class PgError extends Error {
  constructor(message: string, readonly code?: string) {
    super(message);
    this.name = "PgError";
  }
}

export interface PgConnectionOptions {
  libpq: string;
  socketDirectory: string;
  port: number;
  database: string;
  user: string;
  applicationName?: string;
}

function quoteConninfo(value: string): string {
  return `'${value.replace(/\\/g, "\\\\").replace(/'/g, "\\'")}'`;
}

export class PgConnection {
  private handle: Pointer | null;
  private readonly lib: ReturnType<typeof libpq>;
  private depth = 0;
  private pinned: unknown;

  private constructor(private readonly options: PgConnectionOptions) {
    this.lib = libpq(options.libpq);
    this.handle = this.connect();
  }

  static open(options: PgConnectionOptions): PgConnection {
    return new PgConnection(options);
  }

  get database(): string {
    return this.options.database;
  }

  private connect(): Pointer {
    const info = [
      `host=${quoteConninfo(this.options.socketDirectory)}`,
      `port=${this.options.port}`,
      `dbname=${quoteConninfo(this.options.database)}`,
      `user=${quoteConninfo(this.options.user)}`,
      `application_name=${quoteConninfo(this.options.applicationName ?? "soguem-server")}`,
      `options=${quoteConninfo("-c client_min_messages=warning")}`,
      "connect_timeout=10",
    ].join(" ");
    const text = cString(info);
    this.pinned = text;
    const handle = this.lib.PQconnectdb(pointerOf(text)) as Pointer | null;
    this.pinned = undefined;
    if (handle === null) throw new PgError(t("libpq couldn't create a connection"));
    if (this.lib.PQstatus(handle) !== CONNECTION_OK) {
      const message = primitive(this.lib.PQerrorMessage(handle)) ?? t("Unknown connection error");
      this.lib.PQfinish(handle);
      throw new PgError(message.trim(), "08001");
    }
    return handle;
  }

  private live(): Pointer {
    if (this.handle === null) throw new PgError(t("The connection is closed"));
    return this.handle;
  }

  close(): void {
    if (this.handle === null) return;
    this.lib.PQfinish(this.handle);
    this.handle = null;
  }

  get closed(): boolean {
    return this.handle === null;
  }

  query<T extends PgRow = PgRow>(sql: string, params: readonly PgParameter[] = []): T[] {
    return this.run(sql, params, true).rows as T[];
  }

  get<T extends PgRow = PgRow>(sql: string, params: readonly PgParameter[] = []): T | null {
    return (this.query<T>(sql, params)[0] ?? null);
  }

  execute(sql: string, params: readonly PgParameter[] = []): number {
    return this.run(sql, params, false).changes;
  }

  script(sql: string): void {
    const text = cString(sql);
    this.pinned = text;
    let result: Pointer | null;
    try {
      result = this.lib.PQexec(this.live(), pointerOf(text)) as Pointer | null;
    } finally {
      this.pinned = undefined;
    }
    this.finish(result, false);
  }

  transaction<T>(fn: () => T): T {
    const level = this.depth;
    const savepoint = `sp${level}`;
    this.script(level === 0 ? "BEGIN" : `SAVEPOINT ${savepoint}`);
    this.depth = level + 1;
    let value: T;
    try {
      value = fn();
      if (value instanceof Promise) throw new PgError(t("Can't await inside a transaction. Pass only synchronous functions"));
    } catch (error) {
      this.depth = level;
      try {
        this.script(level === 0 ? "ROLLBACK" : `ROLLBACK TO SAVEPOINT ${savepoint}`);
      } catch {
      }
      throw error;
    }
    this.depth = level;
    this.script(level === 0 ? "COMMIT" : `RELEASE SAVEPOINT ${savepoint}`);
    return value;
  }

  get inTransaction(): boolean {
    return this.handle !== null && this.lib.PQtransactionStatus(this.handle) !== PQTRANS_IDLE;
  }

  private run(sql: string, params: readonly PgParameter[], wantRows: boolean): { rows: PgRow[]; changes: number } {
    try {
      return this.send(sql, params, wantRows);
    } catch (error) {
      if (!(error instanceof PgError) || this.depth > 0 || this.handle === null || this.lib.PQstatus(this.handle) === CONNECTION_OK) throw error;
      this.lib.PQreset(this.handle);
      if (this.lib.PQstatus(this.handle) !== CONNECTION_OK) throw error;
      return this.send(sql, params, wantRows);
    }
  }

  private send(sql: string, params: readonly PgParameter[], wantRows: boolean): { rows: PgRow[]; changes: number } {
    const handle = this.live();
    const command = cString(sql);
    let result: Pointer | null;
    try {
      if (params.length === 0) {
        this.pinned = command;
        result = this.lib.PQexecParams(handle, pointerOf(command), 0, null, null, null, null, 0) as Pointer | null;
      } else {
        const buffers = params.map((value) => (value === null || value === undefined ? null : cString(textOf(value))));
        const pointers = new BigUint64Array(params.length);
        buffers.forEach((buffer, index) => { pointers[index] = buffer === null ? 0n : BigInt(pointerOf(buffer)); });
        this.pinned = [command, buffers, pointers];
        result = this.lib.PQexecParams(handle, pointerOf(command), params.length, null, pointerOf(pointers), null, null, 0) as Pointer | null;
      }
    } finally {
      this.pinned = undefined;
    }
    return this.finish(result, wantRows);
  }

  private finish(result: Pointer | null, wantRows: boolean): { rows: PgRow[]; changes: number } {
    if (result === null) throw new PgError(primitive(this.lib.PQerrorMessage(this.live()))?.trim() || t("Couldn't send the query"), "08006");
    try {
      const status = this.lib.PQresultStatus(result);
      if (status !== PGRES_COMMAND_OK && status !== PGRES_TUPLES_OK) {
        const message = primitive(this.lib.PQresultErrorMessage(result))?.trim() || t("The query failed");
        const code = primitive(this.lib.PQresultErrorField(result, PG_DIAG_SQLSTATE)) ?? undefined;
        throw new PgError(message, code);
      }
      const changes = Number(primitive(this.lib.PQcmdTuples(result)) || "0");
      if (!wantRows || status !== PGRES_TUPLES_OK) return { rows: [], changes };
      const count = this.lib.PQntuples(result);
      const fields = this.lib.PQnfields(result);
      const names: string[] = [];
      for (let column = 0; column < fields; column += 1) names.push(primitive(this.lib.PQfname(result, column)) ?? `?column${column}`);
      const rows: PgRow[] = new Array(count);
      for (let row = 0; row < count; row += 1) {
        const out: PgRow = {};
        for (let column = 0; column < fields; column += 1) {
          out[names[column]!] = this.lib.PQgetisnull(result, row, column) === 1 ? null : (primitive(this.lib.PQgetvalue(result, row, column)) ?? "");
        }
        rows[row] = out;
      }
      return { rows, changes };
    } finally {
      this.lib.PQclear(result);
    }
  }
}

function textOf(value: Exclude<PgParameter, null | undefined>): string {
  if (typeof value === "boolean") return value ? "t" : "f";
  return String(value);
}

export function textArray(values: readonly string[]): string {
  return `{${values.map((value) => `"${value.replace(/\\/g, "\\\\").replace(/"/g, '\\"')}"`).join(",")}}`;
}

export function vectorText(vector: Float32Array | readonly number[]): string {
  let out = "[";
  for (let i = 0; i < vector.length; i += 1) {
    if (i > 0) out += ",";
    out += String(vector[i]);
  }
  return `${out}]`;
}

export function parseVector(text: string): Float32Array {
  const body = text.trim().replace(/^\[/, "").replace(/\]$/, "");
  if (body === "") return new Float32Array(0);
  const parts = body.split(",");
  const out = new Float32Array(parts.length);
  for (let i = 0; i < parts.length; i += 1) out[i] = Number(parts[i]);
  return out;
}
