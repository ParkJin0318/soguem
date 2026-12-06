import { afterAll, describe, expect, test } from "bun:test";
import { appendFileSync, mkdirSync, mkdtempSync, rmSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { claudeAgent, type TokenLedgers } from "../../../../drivers/index.ts";
import { LocalStore } from "../../../core/data/local-store.ts";
import { TokenLedger, type AgentBucket, type LedgerSource } from "../ledger.ts";

const root = mkdtempSync(join(tmpdir(), "usage-ledger-"));
afterAll(() => rmSync(root, { recursive: true, force: true }));

const NOW = new Date(2026, 10, 27, 12, 0);
const noon = (year: number, month: number, day: number): string => new Date(year, month - 1, day, 12).toISOString();
const line = (id: string, output: number, at = noon(2026, 11, 26), cwd = "/Users/me/app") => `${JSON.stringify({
  type: "assistant", requestId: `req-${id}`, timestamp: at, cwd,
  message: { id, model: "claude-fable-5-2", usage: { input_tokens: 1, cache_read_input_tokens: 100, cache_creation_input_tokens: 10, output_tokens: output } },
})}\n`;

let seq = 0;
function fixture(store = LocalStore.temporary()) {
  const projects = join(root, `projects-${seq += 1}`);
  const project = join(projects, "-Users-me-app");
  mkdirSync(project, { recursive: true });
  const real = claudeAgent().usage!.ledgers!({ home: "/nonexistent", root: projects });
  const reads: { name: string; from: number }[] = [];
  const ledgers: TokenLedgers = {
    list: () => real.list(),
    read: (file, from, feed) => { reads.push({ name: file.path.slice(project.length + 1), from }); return real.read(file, from, feed); },
  };
  const sources: LedgerSource[] = [{ agent: "claude", ledgers }];
  const open = () => new TokenLedger(store, () => sources, () => NOW);
  return { store, project, reads, open, ledger: open() };
}

function touch(path: string, secondsAgo: number): void {
  const at = new Date(NOW.getTime() - secondsAgo * 1000);
  utimesSync(path, at, at);
}

const totals = (buckets: AgentBucket[]) => ({
  output: buckets.reduce((sum, bucket) => sum + bucket.output, 0),
  responses: buckets.reduce((sum, bucket) => sum + bucket.responses, 0),
});

describe("세기", () => {
  test("같은 응답의 줄과 다른 파일에 베껴 온 응답은 한 번만 센다 — 날짜·모델·폴더로 묶인다", async () => {
    const { project, ledger } = fixture();
    writeFileSync(join(project, "a.jsonl"), line("m1", 5) + line("m1", 5) + line("m2", 7));
    touch(join(project, "a.jsonl"), 60);
    writeFileSync(join(project, "b.jsonl"), line("m1", 5) + line("m2", 7) + line("m3", 11, noon(2026, 11, 27), "/Users/me/other"));
    touch(join(project, "b.jsonl"), 30);

    expect(await ledger.scan()).toEqual({ files: 2, read: 2, failed: 0 });
    const buckets = ledger.buckets();
    expect(totals(buckets)).toEqual({ output: 23, responses: 3 });
    expect(buckets.map((bucket) => [bucket.agent, bucket.day, bucket.model, bucket.project, bucket.responses]).sort()).toEqual([
      ["claude", "2026-11-26", "claude-fable-5-2", "/Users/me/app", 2],
      ["claude", "2026-11-27", "claude-fable-5-2", "/Users/me/other", 1],
    ]);
    expect(buckets.find((bucket) => bucket.day === "2026-11-26")).toMatchObject({ input: 2, cacheRead: 200, cacheWrite: 20, output: 12 });
  });

  test("그대로인 파일은 읽지 않고 자란 파일은 읽은 자리 뒤만 읽는다", async () => {
    const { project, ledger, reads } = fixture();
    const path = join(project, "a.jsonl");
    const first = line("m1", 5) + line("m2", 7);
    writeFileSync(path, first);
    touch(path, 60);
    await ledger.scan();
    expect(reads).toEqual([{ name: "a.jsonl", from: 0 }]);

    expect(await ledger.scan()).toEqual({ files: 1, read: 0, failed: 0 });
    expect(reads).toHaveLength(1);

    const half = line("m3", 11);
    appendFileSync(path, half.slice(0, 40));
    touch(path, 50);
    await ledger.scan();
    expect(reads.at(-1)).toEqual({ name: "a.jsonl", from: Buffer.byteLength(first) });
    expect(totals(ledger.buckets())).toEqual({ output: 12, responses: 2 });
    appendFileSync(path, half.slice(40) + line("m2", 7));
    touch(path, 40);
    await ledger.scan();
    expect(reads.at(-1)).toEqual({ name: "a.jsonl", from: Buffer.byteLength(first) });
    expect(totals(ledger.buckets())).toEqual({ output: 23, responses: 3 });
  });

  test("줄어든 파일은 센 것을 버리고 처음부터 다시 센다", async () => {
    const { project, ledger, reads } = fixture();
    const path = join(project, "a.jsonl");
    writeFileSync(path, line("m1", 5) + line("m2", 7) + line("m3", 11));
    touch(path, 60);
    await ledger.scan();
    expect(totals(ledger.buckets())).toEqual({ output: 23, responses: 3 });

    writeFileSync(path, line("m1", 5) + line("m9", 2));
    touch(path, 30);
    await ledger.scan();
    expect(reads.at(-1)).toEqual({ name: "a.jsonl", from: 0 });
    expect(totals(ledger.buckets())).toEqual({ output: 7, responses: 2 });
  });

  test("읽지 못한 파일은 실패로 세고 나머지는 센다 — 다음에 다시 읽는다", async () => {
    const { store, project } = fixture();
    writeFileSync(join(project, "a.jsonl"), line("m1", 5));
    touch(join(project, "a.jsonl"), 60);
    writeFileSync(join(project, "b.jsonl"), line("m2", 7));
    touch(join(project, "b.jsonl"), 30);
    const real = claudeAgent().usage!.ledgers!({ home: "/nonexistent", root: join(project, "..") });
    let broken = true;
    const ledger = new TokenLedger(store, () => [{
      agent: "claude",
      ledgers: {
        list: () => real.list(),
        read: async (file, from, feed) => {
          const offset = await real.read(file, from, feed);
          if (broken && file.path.endsWith("a.jsonl")) throw new Error("읽다 끊겼다");
          return offset;
        },
      },
    }], () => NOW);
    expect(await ledger.scan()).toEqual({ files: 2, read: 1, failed: 1, error: "읽다 끊겼다" });
    expect(totals(ledger.buckets())).toEqual({ output: 7, responses: 1 });
    broken = false;
    expect(await ledger.scan()).toEqual({ files: 2, read: 1, failed: 0 });
    expect(totals(ledger.buckets())).toEqual({ output: 12, responses: 2 });
  });
});

describe("저장", () => {
  test("서버를 다시 띄워도 읽은 자리와 센 응답이 남는다", async () => {
    const { project, ledger, open, reads } = fixture();
    const path = join(project, "a.jsonl");
    const first = line("m1", 5) + line("m2", 7);
    writeFileSync(path, first);
    touch(path, 60);
    await ledger.scan();

    const again = open();
    expect(totals(again.buckets())).toEqual({ output: 12, responses: 2 });
    appendFileSync(path, line("m3", 11));
    touch(path, 30);
    writeFileSync(join(project, "b.jsonl"), line("m1", 5));
    touch(join(project, "b.jsonl"), 20);
    await again.scan();
    expect(reads.slice(1)).toEqual([{ name: "a.jsonl", from: Buffer.byteLength(first) }, { name: "b.jsonl", from: 0 }]);
    expect(totals(again.buckets())).toEqual({ output: 23, responses: 3 });
  });

  test("사라진 기록의 합은 남고, 가장 최근 날이 400일보다 오래된 행만 거둔다", async () => {
    const { project, ledger, open, store } = fixture();
    writeFileSync(join(project, "recent.jsonl"), line("m1", 5));
    touch(join(project, "recent.jsonl"), 60);
    writeFileSync(join(project, "old.jsonl"), line("m2", 7, noon(2025, 6, 1)));
    touch(join(project, "old.jsonl"), 30);
    await ledger.scan();
    expect(totals(ledger.buckets())).toEqual({ output: 12, responses: 2 });

    rmSync(join(project, "recent.jsonl"));
    rmSync(join(project, "old.jsonl"));
    expect(await ledger.scan()).toEqual({ files: 0, read: 0, failed: 0 });
    expect(ledger.buckets().map((bucket) => bucket.day)).toEqual(["2026-11-26"]);
    expect(open().buckets().map((bucket) => bucket.day)).toEqual(["2026-11-26"]);
    expect(store.count("usageLedger")).toBe(1);
  });
});
