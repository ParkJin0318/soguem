import { afterEach, describe, expect, test } from "bun:test";
import { mkdirSync, utimesSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { AppHost, type HostServer } from "../../../core/host/host.ts";
import type { BaseServices } from "../../../core/host/services.ts";
import { LocalStore } from "../../../core/data/local-store.ts";
import { KnowledgeIndex } from "../../../core/data/retrieval/knowledge-index.ts";
import { FakeEmbedder } from "../../../core/data/retrieval/embedder.ts";
import { KnowledgeModule } from "../../../core/knowledge/module.ts";
import type { KnowledgeModels } from "../../../core/knowledge/models.ts";
import type { IntentHandler } from "../../../../shared/protocol/daemon.ts";
import { newIntegrationSettings } from "../../../../shared/models/integration-settings.ts";
import type { AppKnowledgeSearch } from "../../../../tools/src/app/protocol.ts";
import { tempFolders } from "../../../tests/support/temp.ts";
import { serverAgents } from "../../../core/engine/agents.ts";
import { HUMAN_TURN_CHARS, RECENT_DAYS, sessionKnowledgeSource, type SessionRecordStore } from "../knowledge-source.ts";

const temp = tempFolders("soguem-session-source-");

const user = (content: unknown, extra: Record<string, unknown> = {}) =>
  JSON.stringify({ type: "user", message: { role: "user", content }, timestamp: "2026-11-20T05:00:00.000Z", cwd: "/Users/me/app", ...extra });
const assistant = (content: unknown[], extra: Record<string, unknown> = {}) =>
  JSON.stringify({ type: "assistant", message: { role: "assistant", model: "claude", content }, timestamp: "2026-11-20T05:00:05.000Z", ...extra });

function claudeStores(root: string): () => SessionRecordStore[] {
  const claude = serverAgents().get("claude");
  const records = claude.history!.records!({ home: root, root });
  return () => [{ agent: claude.kind, records }];
}

describe("세션 소스", () => {
  function projects() {
    const root = temp();
    const write = (directory: string, id: string, lines: string[], days = 1) => {
      mkdirSync(join(root, directory), { recursive: true });
      const path = join(root, directory, `${id}.jsonl`);
      writeFileSync(path, `${lines.join("\n")}\n`);
      const at = new Date(Date.now() - days * 24 * 60 * 60 * 1000);
      utimesSync(path, at, at);
      return path;
    };
    return { root, write };
  }

  test("최근 기록만 싣고, 평가·임시 폴더와 사람 턴이 없는 기록은 빼며, 사람 조각만 의미 색인에 넣는다", async () => {
    const { root, write } = projects();
    const id = "11111111-2222-3333-4444-555555555555";
    write("-Users-me-app", id, [
      JSON.stringify({ type: "ai-title", aiTitle: "결제 개편" }),
      user(`uid 로 사용자 찾는 법 알려줘 ${"가".repeat(HUMAN_TURN_CHARS)}`),
      assistant([{ type: "text", text: "uid 는 users 표의 열쇠입니다." }]),
    ]);
    write("-Users-me-app", "old-session", [user("오래된 요청")], RECENT_DAYS + 5);
    write("-private-var-folders-hx-abc-T-knowledge-eval-cwd-x", "eval-session", [user("평가 질문")]);
    write("-Users-me-other", "temp-cwd", [user("임시 폴더의 세션", { cwd: "/private/var/folders/hx/abc/T/prompt-eval-1" })]);
    write("-Users-me-app", "no-turns", [JSON.stringify({ type: "ai-title", aiTitle: "빈 세션" })]);
    const source = sessionKnowledgeSource({ stores: claudeStores(root) });

    const entries = await source.entries();
    expect(entries.map((entry) => entry.ref).sort()).toEqual([id, "no-turns", "temp-cwd"].sort());
    expect(await source.load("temp-cwd")).toBeUndefined();
    expect(await source.load("no-turns")).toBeUndefined();
    expect((await source.entries()).map((entry) => entry.ref)).toEqual([id]);

    const doc = (await source.load(id))!;
    expect(doc).toMatchObject({ source: "session", ref: id, title: "결제 개편", info: { type: "session", location: `soguem knowledge get session:${id}`, description: "/Users/me/app" } });
    expect(doc.chunks.map((chunk) => [chunk.heading.replace(/\d+월 \d+일 \d+:\d+/, "<때>"), chunk.dense, chunk.anchor ?? ""])).toEqual([
      ["결제 개편", true, ""],
      ["결제 개편 > <때> 사람", true, "t1"],
      ["결제 개편 > <때> 사람", true, "t1"],
      ["결제 개편 > <때> 사람", true, "t1"],
      ["결제 개편 > <때> 답", false, "t1"],
    ]);
    expect(doc.chunks.filter((chunk) => chunk.heading.endsWith("사람")).map((chunk) => chunk.text).join("")).toContain(`…(+`);
    expect(source.target?.(id)).toEqual({
      section: "session",
      args: { pastSessionID: id, title: "결제 개편", directoryLabel: "app", cwd: "/Users/me/app", modifiedAt: expect.any(String) as unknown as string, agent: "claude" },
    });
    expect(source.describe?.(id, doc.info)).toMatch(/^app · /);
  });

  const modules: KnowledgeModule[] = [];
  afterEach(() => {
    for (const module of modules.splice(0)) module.shutdown();
  });

  test("지식 검색에서 세션을 찾고, 세션 하나 안은 within session:<id 앞 8자> 로 찾는다", async () => {
    const { root, write } = projects();
    write("-Users-me-app", "aaaa1111-0000-0000-0000-000000000000", [
      JSON.stringify({ type: "ai-title", aiTitle: "슬랙 스레드 정리" }),
      user("계기가 된 스레드 링크 좀 찾아줘"),
      assistant([{ type: "text", text: "스레드는 C0123 채널의 결제 오류 논의입니다." }]),
      user("결제 오류 재현 조건 정리"),
    ]);
    write("-Users-me-app", "bbbb2222-0000-0000-0000-000000000000", [user("날씨 알려줘")]);
    const intents = new Map<string, IntentHandler>();
    const server: HostServer = { publish: () => undefined, emit: () => undefined, registerIntent: (name, handler) => { intents.set(name, handler); } };
    const host = new AppHost({
      server, store: LocalStore.temporary(),
      assemble: () => ({ packsRoot: "/packs", sources: [], meetingNotices: [] } as unknown as BaseServices),
      defaultSettings: () => newIntegrationSettings(),
    });
    const fake = new FakeEmbedder();
    const models: KnowledgeModels = { embedder: () => fake, reranker: () => fake, close: () => undefined };
    const module = new KnowledgeModule(host, {
      index: KnowledgeIndex.temporary(), models, duty: 1, sleep: (ms) => Bun.sleep(Math.min(ms, 1)), onBattery: () => false, initialSyncDelayMs: 1_000_000, changeQuietMs: 5,
    });
    host.use(module);
    modules.push(module);
    module.register(sessionKnowledgeSource({ stores: claudeStores(root) }));
    await module.syncAll();
    expect(module.documents("session")).toBe(2);

    const search = async (args: Record<string, unknown>): Promise<AppKnowledgeSearch> => await intents.get("cli:knowledge.search")!(args) as AppKnowledgeSearch;
    const found = await search({ query: "결제 오류 스레드", sources: ["session"], rerank: false });
    expect(found.hits[0]).toMatchObject({ id: "session:aaaa1111-0000-0000-0000-000000000000", sourceLabel: "세션", location: "soguem knowledge get session:aaaa1111-0000-0000-0000-000000000000" });
    expect((await search({ query: "결제 오류 스레드", rerank: false })).hits).toEqual([]);
    const within = await search({ query: "재현 조건", within: "session:aaaa1111", rerank: false });
    expect(within.hits.length).toBeGreaterThan(0);
    expect(within.hits.every((hit) => hit.id === "session:aaaa1111-0000-0000-0000-000000000000")).toBe(true);
    expect(within.hits[0]!.heading).toContain("사람");
  });
});
