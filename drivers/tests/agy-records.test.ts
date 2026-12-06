import { Database } from "bun:sqlite";
import { afterEach, describe, expect, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { agySessionRecords } from "../agy/records.ts";
import { openAgySummaries } from "../agy/summaries-db.ts";

const roots: string[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) rmSync(root, { recursive: true, force: true });
});

function agyRoot(conversations: { id: string; title: string; cwd: string; parent?: string; lines: unknown[] }[]): string {
  const root = mkdtempSync(join(tmpdir(), "soguem-agy-records-"));
  roots.push(root);
  const db = new Database(join(root, "conversation_summaries.db"));
  db.run("PRAGMA journal_mode = WAL");
  db.run("CREATE TABLE conversation_summaries (conversation_id TEXT, title TEXT, workspace_uris TEXT, parent_conversation_id TEXT)");
  for (const conversation of conversations) {
    db.run("INSERT INTO conversation_summaries VALUES (?, ?, ?, ?)", [
      conversation.id, conversation.title, JSON.stringify([`file://${conversation.cwd}`]), conversation.parent ?? "",
    ]);
    const logs = join(root, "brain", conversation.id, ".system_generated", "logs");
    mkdirSync(logs, { recursive: true });
    writeFileSync(join(logs, "transcript.jsonl"), `${conversation.lines.map((line) => JSON.stringify(line)).join("\n")}\n`);
  }
  db.run("PRAGMA wal_checkpoint(TRUNCATE)");
  db.close();
  for (const suffix of ["-wal", "-shm"]) rmSync(join(root, `conversation_summaries.db${suffix}`), { force: true });
  return root;
}

const turn = (human: string, reply: string): unknown[] => [
  { type: "USER_INPUT", created_at: "2026-11-20T05:00:00Z", content: `<USER_REQUEST>\n${human}\n</USER_REQUEST>\n<ADDITIONAL_METADATA>cwd</ADDITIONAL_METADATA>` },
  { type: "PLANNER_RESPONSE", created_at: "2026-11-20T05:00:05Z", content: reply },
];

describe("agy 의 지난 세션 기록", () => {
  test("agy 가 떠 있지 않아 곁 파일이 없는 WAL DB 도 읽는다", () => {
    const root = agyRoot([{ id: "c1", title: "결제 개편", cwd: "/Users/me/app", lines: turn("uid 로 찾는 법", "users 표의 열쇠입니다.") }]);
    const file = join(root, "conversation_summaries.db");
    expect(existsSync(`${file}-wal`)).toBe(false);
    const plain = new Database(file, { readonly: true });
    expect(() => plain.query("SELECT count(*) FROM conversation_summaries").get()).toThrow();
    plain.close();
    const db = openAgySummaries(file)!;
    expect(db.query<{ n: number }, []>("SELECT count(*) AS n FROM conversation_summaries").get()?.n).toBe(1);
    db.close();
    expect(openAgySummaries(join(root, "없는.db"))).toBeUndefined();
  });

  test("최상위 대화만 내고 평가·임시 폴더는 빼며, 사람 턴은 요청 블록 안의 글이다", async () => {
    const root = agyRoot([
      { id: "c1", title: "결제 개편", cwd: "/Users/me/app", lines: turn("uid 로 찾는 법", "users 표의 열쇠입니다.") },
      { id: "c2", title: "", cwd: "/Users/me/app", lines: turn("제목 없는 대화의 첫 요청", "답") },
      { id: "sub", title: "하위 에이전트", cwd: "/Users/me/app", parent: "c1", lines: turn("하위의 일", "끝") },
      { id: "eval", title: "평가", cwd: "/private/var/folders/hx/abc/T/prompt-eval-1", lines: turn("평가 질문", "답") },
    ]);
    const records = agySessionRecords({ home: root, root });
    const listed = records.list(0).sort((a, b) => a.ref.localeCompare(b.ref));
    expect(listed.map((record) => record.ref)).toEqual(["c1", "c2"]);
    expect(listed[0]).toMatchObject({ title: "결제 개편", cwd: "/Users/me/app", directory: "app" });
    expect(records.head(listed[0]!)).toEqual({ title: "결제 개편", cwd: "/Users/me/app" });
    expect(await records.read(listed[0]!)).toEqual({
      title: "결제 개편", cwd: "/Users/me/app", startedAt: "2026-11-20T05:00:00Z", endedAt: "2026-11-20T05:00:05Z",
      turns: [{ at: "2026-11-20T05:00:00Z", human: "uid 로 찾는 법", reply: "users 표의 열쇠입니다." }],
    });
    expect((await records.read(listed[1]!)).title).toBe("제목 없는 대화의 첫 요청");
  });
});
