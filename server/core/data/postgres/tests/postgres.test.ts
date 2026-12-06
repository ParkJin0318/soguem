import { afterAll, describe, expect, test } from "bun:test";
import { Database } from "bun:sqlite";
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { z } from "zod";
import { parseVector, PgError, vectorText } from "../connection.ts";
import { PostgresCluster, postmasterPID, socketDirectoryFor } from "../cluster.ts";
import { findPostgres, POSTGRES_BUILD, postgresKey } from "../distribution.ts";
import { temporarySchema } from "../temporary.ts";
import { decodeVectorSend } from "../../retrieval/vector-store.ts";
import { documentValue, LocalStore } from "../../local-store.ts";
import { openDatabase } from "../../database.ts";

const roots: string[] = [];
const clusters: PostgresCluster[] = [];
afterAll(() => {
  for (const cluster of clusters) cluster.stop("immediate");
  for (const root of roots) rmSync(root, { recursive: true, force: true });
});
function home(prefix = "inv-pg-"): string {
  const dir = mkdtempSync(join(tmpdir(), prefix));
  roots.push(dir);
  return dir;
}

describe("실행본", () => {
  test("빌드 스크립트의 판이 POSTGRES_BUILD 와 같다", () => {
    const script = readFileSync(resolve(import.meta.dir, "../../../../../scripts/build-postgres.sh"), "utf8");
    const value = (name: string) => new RegExp(`^${name}=(\\S+)$`, "m").exec(script)?.[1];
    expect(value("PG_VERSION")).toBe(POSTGRES_BUILD.postgres);
    expect(value("PGVECTOR_VERSION")).toBe(POSTGRES_BUILD.pgvector);
    expect(value("TEXTSEARCH_VERSION")).toBe(POSTGRES_BUILD.textsearch);
    expect(postgresKey("arm64")).toBe(`pg${POSTGRES_BUILD.postgres}-vector${POSTGRES_BUILD.pgvector}-textsearch${POSTGRES_BUILD.textsearch}-arm64`);
    expect(postgresKey("x64")).toEndWith("-x86_64");
  });

  test("SOGUEM_POSTGRES 가 가리키는 자리가 완성되지 않았으면 없는 것으로 본다", () => {
    expect(findPostgres(home(), { SOGUEM_POSTGRES: home() })).toBeUndefined();
  });

  test("소켓 경로가 macOS 상한을 넘으면 /tmp 아래 그 클러스터 몫으로 물러선다", () => {
    expect(socketDirectoryFor("/Users/a/Library/Application Support/soguem/database")).toBe("/Users/a/Library/Application Support/soguem/database");
    const long = `/var/${"x".repeat(120)}/database`;
    expect(socketDirectoryFor(long)).toMatch(/^\/tmp\/soguem-pg-[0-9a-f]{12}$/);
    expect(socketDirectoryFor(long)).toBe(socketDirectoryFor(long));
  });
});

describe("연결", () => {
  test("인자는 글로 가고 값은 원시 글로 온다 — null·불·한글·긴 글", () => {
    const { connection } = temporarySchema();
    const long = "가".repeat(10_000);
    const row = connection.get<{ a: string | null; b: string; c: string; d: string; n: string }>(
      "SELECT $1::text AS a, $2::boolean::text AS b, $3::text AS c, length($4::text)::text AS d, $5::int + 1 AS n",
      [null, true, "회의 \"정리\" \\ 'x'", long, 41],
    )!;
    expect(row).toEqual({ a: null, b: "true", c: "회의 \"정리\" \\ 'x'", d: "10000", n: "42" });
    expect(typeof row.c).toBe("string");
  });

  test("트랜잭션은 던지면 되돌리고, 안쪽은 SAVEPOINT 라 바깥을 살린다", () => {
    const { connection, schema } = temporarySchema();
    connection.script(`CREATE TABLE ${schema}.t(v int)`);
    connection.transaction(() => {
      connection.execute(`INSERT INTO ${schema}.t VALUES (1)`);
      expect(() => connection.transaction(() => {
        connection.execute(`INSERT INTO ${schema}.t VALUES (2)`);
        throw new Error("안쪽");
      })).toThrow("안쪽");
    });
    expect(() => connection.transaction(() => {
      connection.execute(`INSERT INTO ${schema}.t VALUES (3)`);
      throw new Error("바깥");
    })).toThrow("바깥");
    expect(connection.query<{ v: string }>(`SELECT v FROM ${schema}.t ORDER BY v`).map((row) => row.v)).toEqual(["1"]);
    expect(connection.inTransaction).toBe(false);
  });

  test("오류는 SQLSTATE 를 싣는다", () => {
    const { connection } = temporarySchema();
    try {
      connection.query("SELECT * FROM 없는_표");
      throw new Error("던지지 않았다");
    } catch (error) {
      expect(error).toBeInstanceOf(PgError);
      expect((error as PgError).code).toBe("42P01");
    }
  });

  test("벡터 글과 이진 표현이 float32 를 그대로 옮긴다", () => {
    const { connection } = temporarySchema();
    const vector = new Float32Array([0.1, -0.3333333, 1e-7, 12345.678]);
    const row = connection.get<{ text: string; bytes: string }>(
      "SELECT $1::vector::text AS text, encode(vector_send($1::vector), 'base64') AS bytes", [vectorText(vector)],
    )!;
    expect(Array.from(parseVector(row.text))).toEqual(Array.from(vector));
    expect(Array.from(decodeVectorSend(Buffer.from(row.bytes, "base64")))).toEqual(Array.from(vector));
  });
});

describe("원본 저장", () => {
  test("조회 키는 예전 json_extract 와 같은 글이다 — 글·수·중첩·없음, NUL 은 뺀다", () => {
    const doc = { taskID: "t1", n: 3, ok: true, metadata: { eventID: "e1" }, list: [1], name: "앞\u0000뒤", empty: null };
    expect(documentValue(doc, "$.taskID")).toBe("t1");
    expect(documentValue(doc, "$.n")).toBe("3");
    expect(documentValue(doc, "$.ok")).toBe("true");
    expect(documentValue(doc, "$.metadata.eventID")).toBe("e1");
    expect(documentValue(doc, "$.list")).toBe("[1]");
    expect(documentValue(doc, "$.name")).toBe("앞뒤");
    expect(documentValue(doc, "$.empty")).toBeNull();
    expect(documentValue(doc, "$.missing.deeper")).toBeNull();
  });

  test("같은 갱신 시각이면 처음 넣은 차례로 서고, 고쳐 써도 자리를 지킨다", () => {
    const store = LocalStore.temporary();
    const schema = z.object({ id: z.string(), n: z.number() });
    for (const id of ["c", "a", "b"]) store.upsert("addon", { id, n: 0 });
    store.connection.execute("UPDATE " + store["table"] + " SET updated_at = '2026-01-01T00:00:00.000Z'");
    store.mutate("addon", "c", schema, (value) => { value.n = 1; return true; });
    store.connection.execute("UPDATE " + store["table"] + " SET updated_at = '2026-01-01T00:00:00.000Z'");
    expect(store.fetchAll("addon", schema).map((row) => row.id)).toEqual(["c", "a", "b"]);
  });

  test("mutate 의 apply 가 던지면 쓰지 않고, 문서의 글은 그대로 돌아온다(키 차례·\\u0000)", () => {
    const store = LocalStore.temporary();
    const schema = z.object({ id: z.string(), z: z.string(), a: z.number() });
    store.upsert("addon", { id: "x", z: "앞\u0000뒤", a: 1 });
    expect(() => store.mutate("addon", "x", schema, () => { throw new Error("멈춤"); })).toThrow("멈춤");
    expect(store.connection.inTransaction).toBe(false);
    const raw = store.connection.get<{ doc: string }>(`SELECT doc FROM ${store["table"]} WHERE id = 'x'`)!.doc;
    expect(raw).toBe(JSON.stringify({ id: "x", z: "앞\u0000뒤", a: 1 }));
    expect(store.fetch("addon", "x", schema)).toEqual({ id: "x", z: "앞\u0000뒤", a: 1 });
  });
});

describe("클러스터", () => {
  test("initdb → 띄우기, 두 번째 시작은 도는 postgres 를 이어 쓰고, 내리면 다시 띄운다", () => {
    const distribution = findPostgres(home())!;
    const data = join(home(), "data");
    const first = PostgresCluster.start({ distribution, dataDirectory: data, durable: false });
    clusters.push(first);
    expect(existsSync(join(data, "PG_VERSION"))).toBe(true);
    const second = PostgresCluster.start({ distribution, dataDirectory: data, durable: false });
    expect(second.pid).toBe(first.pid!);
    const db = second.connect();
    expect(db.query<{ name: string }>("SELECT extname AS name FROM pg_extension ORDER BY extname").map((row) => row.name)).toEqual(["pg_textsearch", "plpgsql", "vector"]);
    expect(db.get("SELECT datcollate, datlocprovider, datlocale FROM pg_database WHERE datname = current_database()")).toEqual({ datcollate: "C", datlocprovider: "b", datlocale: "C.UTF-8" });
    db.close();
    expect(first.stopAndWait()).toBe(true);
    expect(postmasterPID(data)).toBeUndefined();
    const third = PostgresCluster.start({ distribution, dataDirectory: data, durable: false });
    clusters.push(third);
    expect(third.pid).not.toBe(first.pid!);
    third.connect().close();
  });

  test("메이저 판이 다른 데이터 폴더는 열지 않는다", async () => {
    const distribution = findPostgres(home())!;
    const data = join(home(), "data");
    const { mkdirSync, writeFileSync } = await import("node:fs");
    mkdirSync(data, { recursive: true });
    writeFileSync(join(data, "PG_VERSION"), "17\n");
    expect(() => PostgresCluster.start({ distribution, dataDirectory: data, durable: false })).toThrow("PostgreSQL 17 판");
  });
});

describe("데이터베이스 열기와 예전 SQLite 원본 옮기기", () => {
  function legacyStore(path: string, rows: [string, string, string, string][]): void {
    const db = new Database(path);
    db.exec("PRAGMA journal_mode = WAL; CREATE TABLE entities (kind TEXT NOT NULL, id TEXT NOT NULL, json TEXT NOT NULL, updated_at TEXT NOT NULL, PRIMARY KEY (kind, id));");
    for (const row of rows) db.query("INSERT INTO entities VALUES (?1, ?2, ?3, ?4)").run(...row);
    db.close();
  }

  test("rowid 차례로 옮기고 JSON 이 아닌 행은 따로 두며, 원본 파일은 이름을 바꿔 남긴다. 다시 열면 할 일이 없다", () => {
    const dir = home("inv-db-");
    const same = "2026-01-01T00:00:00.000Z";
    legacyStore(join(dir, "soguem.sqlite3"), [
      ["addon", "b", JSON.stringify({ id: "b", n: 1 }), same],
      ["addon", "a", JSON.stringify({ id: "a", n: 2 }), same],
      ["setting", "s", JSON.stringify({ id: "s" }), same],
      ["addon", "broken", "{not json", same],
    ]);
    const opened = openDatabase(dir);
    clusters.push(opened.cluster);
    expect(opened.legacy).toMatchObject({ status: "imported", rows: 4, rejected: 1, byKind: { addon: 3, setting: 1 } });
    const schema = z.object({ id: z.string(), n: z.number() });
    expect(opened.store.fetchAll("addon", schema).map((row) => row.id)).toEqual(["b", "a"]);
    expect(opened.store.connection.get<{ raw: string }>("SELECT raw FROM public.legacy_rejects WHERE id = 'broken'")?.raw).toBe("{not json");
    expect(readdirSync(dir).filter((name) => name.startsWith("soguem.sqlite3") && !/-(wal|shm)$/.test(name))).toEqual([expect.stringMatching(/^soguem\.sqlite3\.migrated-\d{8}T\d{6}Z$/)]);
    opened.store.close();
    expect(opened.cluster.stopAndWait()).toBe(true);

    const again = openDatabase(dir);
    clusters.push(again.cluster);
    expect(again.legacy).toEqual({ status: "absent" });
    expect(again.store.count("addon")).toBe(2);
    const dump = join(dir, "soguem.dump");
    again.cluster.dumpTo(dump);
    expect(existsSync(dump)).toBe(true);
    again.store.delete("addon", "a");
    again.cluster.restoreFrom(dump);
    expect(again.store.count("addon")).toBe(2);
    again.store.close();
  });

  test("기록 없이 표에 행이 있으면 옮기지 않고 까닭을 낸다", () => {
    const dir = home("inv-db-");
    const first = openDatabase(dir);
    clusters.push(first.cluster);
    first.store.upsert("addon", { id: "already" });
    legacyStore(join(dir, "soguem.sqlite3"), [["addon", "x", JSON.stringify({ id: "x" }), "2026-01-01T00:00:00.000Z"]]);
    first.store.close();
    first.cluster.stopAndWait();
    const second = openDatabase(dir);
    clusters.push(second.cluster);
    expect(second.legacy.status).toBe("skipped");
    expect(existsSync(join(dir, "soguem.sqlite3"))).toBe(true);
    second.store.close();
  });
});
