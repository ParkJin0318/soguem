import { afterEach, describe, expect, test } from "bun:test";
import { Database } from "bun:sqlite";
import { mkdtempSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { adoptLegacyDerived } from "../derived-index.ts";
import { KnowledgeIndex } from "../retrieval/knowledge-index.ts";
import { WikiStore } from "../wiki/store.ts";
import { temporarySchema } from "../postgres/temporary.ts";

const roots: string[] = [];
afterEach(() => { for (const root of roots.splice(0)) rmSync(root, { recursive: true, force: true }); });
function home(): string {
  const dir = mkdtempSync(join(tmpdir(), "inv-derived-"));
  roots.push(dir);
  return dir;
}

function legacyIndex(path: string, model: string, vectors: Record<string, number[]>): void {
  const db = new Database(path);
  db.exec("PRAGMA journal_mode = WAL; CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT NOT NULL); CREATE TABLE vectors(key TEXT PRIMARY KEY, embedding BLOB NOT NULL);");
  db.query("INSERT INTO meta VALUES ('model', ?1)").run(model);
  for (const [key, vector] of Object.entries(vectors)) {
    const floats = new Float32Array(vector);
    db.query("INSERT INTO vectors VALUES (?1, ?2)").run(key, new Uint8Array(floats.buffer));
  }
  db.close();
}

describe("예전 파생 데이터 파일", () => {
  test("SQLite 색인의 벡터를 넘겨받고 옛 파일(지식 색인·위키 캐시)을 지운다 — 원본 DB 는 건드리지 않는다", () => {
    const dir = home();
    legacyIndex(join(dir, "index.sqlite3"), "fake-bigram-hash#3", { k1: [1, 0, 0], k2: [0, 1, 0] });
    for (const name of ["wiki-index-0c32c872be0c3cb9.sqlite3", "wiki-index-0c32c872be0c3cb9.sqlite3-wal", "knowledge-index.sqlite3", "soguem.sqlite3"]) {
      writeFileSync(join(dir, name), "");
    }
    const index = KnowledgeIndex.temporary();
    const result = adoptLegacyDerived(index, dir);
    expect(result.adopted).toBe(2);
    expect(result.removed).toEqual(expect.arrayContaining(["index.sqlite3", "knowledge-index.sqlite3", "wiki-index-0c32c872be0c3cb9.sqlite3", "wiki-index-0c32c872be0c3cb9.sqlite3-wal"]));
    expect(readdirSync(dir)).toEqual(["soguem.sqlite3"]);
    expect(index.model()).toBe("fake-bigram-hash#3");
    expect(index.collectGarbage()).toBe(0);
    index.releaseGarbage();
    expect(index.collectGarbage()).toBe(2);
    expect(adoptLegacyDerived(index, dir)).toEqual({ adopted: 0, removed: [] });
  });

  test("새 색인에 이미 모델이 있으면 넘기지 않고 파일만 지운다", () => {
    const dir = home();
    legacyIndex(join(dir, "index.sqlite3"), "other#3", { k1: [1, 0, 0] });
    const index = KnowledgeIndex.temporary();
    index.useModel("fake-bigram-hash", 64);
    expect(adoptLegacyDerived(index, dir).adopted).toBe(0);
    expect(index.model()).toBe("fake-bigram-hash#64");
    expect(readdirSync(dir).filter((name) => name.startsWith("index.sqlite3"))).toEqual([]);
  });
});

describe("위키 캐시", () => {
  test("vault 마다 표가 따로이고 다른 vault 의 표는 열 때 지운다 — 지식 색인과 한 데이터베이스를 나눠 쓴다", () => {
    const { connection, schema } = temporarySchema("wikitest");
    const tables = () => connection.query<{ name: string }>("SELECT tablename AS name FROM pg_tables WHERE schemaname = $1 ORDER BY tablename", [schema]).map((row) => row.name);
    const first = new WikiStore(connection, "aaaa", schema);
    first.upsert({ path: "a.md", mtime: 1, size: 1, title: "A", links: [], wikilinks: [] }, "", "본문");
    expect(tables()).toEqual(["meta", "pages_aaaa"]);
    expect(first.loadAll().map((row) => row.path)).toEqual(["a.md"]);
    const second = new WikiStore(connection, "bbbb", schema);
    expect(second.loadAll()).toEqual([]);
    expect(tables()).toEqual(["meta", "pages_bbbb"]);
  });

  test("제목 10 · 헤딩 4 · 본문 1 로 더한 BM25 — 맞지 않는 쪽은 빠지고 발췌는 질의 낱말 둘레다", () => {
    const { connection, schema } = temporarySchema("wikitest");
    const store = new WikiStore(connection, "cccc", schema);
    store.batch(() => {
      store.upsert({ path: "title.md", mtime: 1, size: 1, title: "파이프라인 설계", links: [], wikilinks: [] }, "", "서론");
      store.upsert({ path: "body.md", mtime: 1, size: 1, title: "다른 제목", links: [], wikilinks: [] }, "", `${"앞 ".repeat(80)}본문에 파이프라인 언급`);
      store.upsert({ path: "none.md", mtime: 1, size: 1, title: "무관", links: [], wikilinks: [] }, "", "전혀 다른 이야기");
    });
    const hits = store.search("파이프라인", 10);
    expect(hits.map((hit) => hit.path)).toEqual(["title.md", "body.md"]);
    expect(hits[1]!.snippet.startsWith("…")).toBe(true);
    expect(hits[1]!.snippet).toContain("파이프라인");
    expect(store.search("!!", 10)).toEqual([]);
  });
});
