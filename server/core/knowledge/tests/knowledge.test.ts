import { afterEach, describe, expect, test } from "bun:test";
import { AppHost, type HostServer } from "../../host/host.ts";
import type { IntentHandler } from "../../../../shared/protocol/daemon.ts";
import type { BaseServices } from "../../host/services.ts";
import type { KnowledgeSource } from "../../host/seams.ts";
import { LocalStore } from "../../data/local-store.ts";
import { KnowledgeIndex, type IndexDocument } from "../../data/retrieval/knowledge-index.ts";
import { FakeEmbedder } from "../../data/retrieval/embedder.ts";
import { htmlChunks } from "../../data/retrieval/chunk.ts";
import { newIntegrationSettings } from "../../../../shared/models/integration-settings.ts";
import { KNOWLEDGE_PACK, KnowledgeModule, documentText } from "../module.ts";
import type { KnowledgeModels } from "../models.ts";
import { SESSION_ENGINE } from "../../session/engine.ts";
import type { SessionExtension } from "../../session/extensions.ts";
import { KNOWLEDGE_GET_TOOL, KNOWLEDGE_LINKS_TOOL, KNOWLEDGE_MCP_SERVER, KNOWLEDGE_SEARCH_TOOL } from "../tools.ts";
import { callTool, toolDefinitions } from "../../../../tools/src/app/mcp.ts";
import { inProcessTransport } from "../../../../tools/src/app/client.ts";
import { knowledgeNamespace } from "../../../../tools/src/commands/knowledge.ts";
import { documentReply, searchText } from "../../../../tools/src/app/knowledge-text.ts";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import type { AppKnowledgeDocument, AppKnowledgeSearch } from "../../../../tools/src/app/protocol.ts";
import type { KnowledgeIndexStatus, KnowledgeSearchValue, KnowledgeStateValue } from "../../../../shared/protocol/knowledge.ts";
import { tempFolders } from "../../../tests/support/temp.ts";

const temp = tempFolders();

class FakeServer implements HostServer {
  intents = new Map<string, IntentHandler>();
  published: { topic: string; value: unknown }[] = [];
  publish(topic: string, value: unknown): void {
    this.published.push({ topic, value });
  }
  emit(): void {}
  registerIntent(name: string, handler: IntentHandler): void {
    this.intents.set(name, handler);
  }
  call<T>(name: string, args: unknown = {}): Promise<T> {
    return Promise.resolve(this.intents.get(name)!(args) as T);
  }
}

class FakeModels implements KnowledgeModels {
  ready = true;
  readonly fake = new FakeEmbedder();
  embedder() { return this.ready ? this.fake : undefined; }
  reranker() { return this.ready ? this.fake : undefined; }
  close(): void {}
}

function source(name: KnowledgeSource["name"], docs: Record<string, string>): KnowledgeSource & { docs: Record<string, string> } {
  const value = {
    name, label: name === "wiki" ? "위키" : name === "meeting" ? "미팅" : "세션", docs,
    entries: () => Object.entries(value.docs).map(([ref, text]) => ({ ref, hash: text })),
    load: (ref: string): IndexDocument | undefined => {
      const text = value.docs[ref];
      return text === undefined ? undefined : {
        source: name, ref, title: ref, hash: text, info: { location: `/vault/${ref}` },
        chunks: [{ ord: 0, heading: ref, text, dense: true }, { ord: 1, heading: `${ref} > 절`, text: `${text} 덧붙임`, dense: false }],
      };
    },
    section: name,
    target: (ref: string) => ({ section: name, args: { pageID: ref } }),
    describe: (ref: string) => `폴더 ${ref}`,
  };
  return value;
}

const modules: KnowledgeModule[] = [];
afterEach(() => {
  for (const module of modules.splice(0)) module.shutdown();
});

function make(options: { battery?: boolean } = {}) {
  const server = new FakeServer();
  const host = new AppHost({
    server, store: LocalStore.temporary(),
    assemble: () => ({ packsRoot: "/packs", sources: [], meetingNotices: [] } as unknown as BaseServices),
    defaultSettings: () => newIntegrationSettings(),
  });
  const models = new FakeModels();
  const module = new KnowledgeModule(host, {
    index: KnowledgeIndex.temporary(), models, duty: 1, sleep: (ms) => Bun.sleep(Math.min(ms, 1)),
    onBattery: () => options.battery === true, initialSyncDelayMs: 1_000_000, changeQuietMs: 5,
  });
  host.use(module);
  modules.push(module);
  return { server, host, module, models };
}

describe("지식 검색 바탕", () => {
  test("소스를 맞추면 화면 의도와 CLI 연산이 같은 검색을 받는다", async () => {
    const { server, module } = make();
    module.register(source("wiki", { "wiki/a.html": "회의록 정리 규칙", "wiki/b.html": "가계부 지출" }));
    module.register(source("meeting", { m1: "주간 회의 결정" }));
    await module.syncAll();
    await module.syncAll();

    const cli = await server.call<AppKnowledgeSearch>("cli:knowledge.search", { query: "회의" });
    expect(cli.mode).toBe("hybrid");
    expect(cli.reranked).toBe(true);
    expect(cli.hits.slice(0, 2).map((hit) => hit.id).sort()).toEqual(["meeting:m1", "wiki:wiki/a.html"]);
    expect(cli.hits.find((hit) => hit.id === "wiki:wiki/a.html")).toMatchObject({ sourceLabel: "위키", location: "/vault/wiki/a.html" });

    const all = await server.call<KnowledgeSearchValue>("knowledge.search", { query: "회의" });
    expect(all.modeLabel).toBe("뜻으로 찾고 다시 매김");
    const order = [all.top!, ...all.groups.flatMap((group) => group.hits)].map((hit) => hit.id);
    expect(order).toEqual(cli.hits.map((hit) => hit.id));
    expect(all.groups.map((group) => group.source)).toEqual([...new Set(cli.hits.slice(1).map((hit) => hit.source))]);
    expect(all.groups.find((group) => group.source === "meeting")?.section ?? all.top?.target?.section).toBe("meeting");

    const ui = await server.call<KnowledgeSearchValue>("knowledge.search", { query: "회의는", sources: ["wiki"] });
    expect(ui.top).toBeUndefined();
    expect(ui.groups.map((group) => [group.source, group.label, group.section])).toEqual([["wiki", "위키", "wiki"]]);
    const hit = ui.groups[0]!.hits[0]!;
    expect(hit).toMatchObject({ id: "wiki:wiki/a.html", meta: "폴더 wiki/a.html", target: { section: "wiki", args: { pageID: "wiki/a.html" } } });
    expect(hit.snippet.filter((part) => part.mark === true).map((part) => part.text)).toEqual(["회의"]);
    const state = server.published.findLast((entry) => entry.topic === "knowledge")?.value as KnowledgeStateValue;
    expect(state.status?.sources.map((entry) => entry.section)).toEqual(["wiki", "meeting"]);
  });

  test("within 은 문서 하나 안의 조각을 매기고 조각의 자리를 소스가 짓는다 — id 앞부분으로도 고르고, 맞출 것이 남았으면 먼저 맞춘다", async () => {
    const { module } = make();
    const rows = ["배포 일정은 11-25", "화면 문구", "배포 순서는 서버 먼저", "로그 이름"];
    const doc = (extra: string[] = []): IndexDocument => ({
      source: "meeting", ref: "A1B2C3D4-E5F6", title: "결제 회의", hash: String(extra.length), info: { location: "soguem meeting show A1B2C3D4" },
      chunks: [...rows, ...extra].map((text, ord) => ({ ord, anchor: `t${ord + 1}`, heading: `결제 회의 > ${text}`, text, dense: true })),
    });
    let current = doc();
    const meetings: KnowledgeSource = {
      name: "meeting", label: "미팅", entries: () => [{ ref: "A1B2C3D4-E5F6", hash: current.hash }],
      load: () => current,
      locate: (_ref, anchor) => `soguem meeting show A1B2C3D4 --at ${anchor}`,
    };
    module.register(meetings);
    module.register(source("wiki", { "wiki/a.html": "배포 일정 문서" }));
    await module.syncAll();

    const found = await module.search({ query: "배포", within: "meeting:a1b2c3d4", k: 2 });
    expect(found.hits.map((hit) => hit.anchor).sort()).toEqual(["t1", "t3"]);
    expect(found.hits.map((hit) => hit.location).sort()).toEqual(["soguem meeting show A1B2C3D4 --at t1", "soguem meeting show A1B2C3D4 --at t3"]);
    expect((await module.search({ query: "배포", within: "a1b2c3d4", sources: ["wiki"] })).hits.every((hit) => hit.source === "meeting")).toBe(true);
    expect(await module.search({ query: "배포", within: "meeting:없음" })).toMatchObject({ hits: [], note: expect.stringContaining("meeting:<id 앞 8자>") });

    current = doc(["배포 롤백 기준"]);
    module.changed("meeting");
    expect((await module.search({ query: "롤백", within: "meeting:a1b2c3d4" })).hits.map((hit) => hit.anchor)).toContain("t5");
  });

  test("모델이 없으면 낱말로만 찾고 까닭을 알린다", async () => {
    const { module, models } = make();
    models.ready = false;
    module.register(source("wiki", { "wiki/a.html": "임베딩 모델 설치" }));
    await module.syncAll();
    const found = await module.search({ query: "임베딩은" });
    expect(found).toMatchObject({ mode: "lexical", reranked: false, note: "임베딩 모델이 없어 낱말로만 찾았습니다." });
    expect(found.hits.map((hit) => hit.id)).toEqual(["wiki:wiki/a.html"]);
  });

  test("소스가 하나도 없으면 빈 답과 까닭", async () => {
    const { module } = make();
    expect(await module.search({ query: "x" })).toMatchObject({ hits: [], note: expect.stringContaining("소스가 없습니다") });
  });

  test("문서 전문은 절 머리를 달아 주고, 길면 나눠 준다", async () => {
    const { server, module } = make();
    module.register(source("wiki", { "wiki/a.html": "가".repeat(15_000) }));
    await module.syncAll();
    const first = await server.call<AppKnowledgeDocument>("cli:knowledge.get", { id: "wiki:wiki/a.html" });
    expect(first).toMatchObject({ source: "wiki", title: "wiki/a.html", location: "/vault/wiki/a.html", offset: 0, next: 20_000 });
    expect(first.text.startsWith("## wiki/a.html\n\n가")).toBe(true);
    const second = await server.call<AppKnowledgeDocument>("cli:knowledge.get", { id: "wiki:wiki/a.html", offset: first.next });
    expect(second.next).toBeUndefined();
    expect(second.offset + Array.from(second.text).length).toBe(second.total);
    await expect(server.call("cli:knowledge.get", { id: "wiki:없음" })).rejects.toThrow("색인에 없는 문서");
  });

  test("바뀌었다고 알리면 조용해진 뒤 그 소스만 다시 맞춘다. 없어진 문서는 빠진다", async () => {
    const { module } = make();
    const wiki = source("wiki", { "wiki/a.html": "첫 글" });
    module.register(wiki);
    await module.syncAll();
    wiki.docs = { "wiki/b.html": "둘째 글" };
    module.changed("wiki");
    await Bun.sleep(30);
    await module.syncSource("wiki");
    const status = module.status();
    expect(status.sources).toEqual([{ name: "wiki", label: "위키", documents: 1 }]);
    expect((await module.search({ query: "첫 글" })).hits.map((hit) => hit.id)).not.toContain("wiki:wiki/a.html");
  });

  test("의미 색인 조각만 벡터를 채운다 — 어휘 색인 조각은 GPU 를 쓰지 않는다", async () => {
    const { server, module } = make();
    module.register(source("wiki", { "wiki/a.html": "글" }));
    await module.syncAll();
    await module.syncAll();
    const status = await server.call<KnowledgeIndexStatus>("cli:knowledge.status");
    expect(status).toMatchObject({ chunks: 2, denseChunks: 1, embeddedChunks: 1, embedding: true, rerank: true });
  });

  test("미팅을 녹음하거나 정리하는 동안은 임베딩을 멈춘다 — 전사(mlx-whisper)도 같은 GPU 를 쓴다", async () => {
    const { host, module } = make();
    let recording = true;
    host.use({ name: "meetings", isRecording: () => recording, isProcessing: () => false } as never);
    module.register(source("wiki", { "wiki/a.html": "글" }));
    void module.syncAll();
    await Bun.sleep(20);
    expect(module.status()).toMatchObject({ embeddedChunks: 0, indexing: { paused: "미팅을 녹음하거나 정리하는 중이라 기다립니다." } });
    recording = false;
    await Bun.sleep(30);
    expect(module.status().embeddedChunks).toBe(1);
  });

  test("배터리로 돌면 임베딩을 멈추고 까닭을 알린다", async () => {
    const { module } = make({ battery: true });
    module.register(source("wiki", { "wiki/a.html": "글" }));
    void module.syncAll();
    await Bun.sleep(20);
    expect(module.status().indexing).toMatchObject({ running: true, paused: "배터리로 도는 중이라 전원을 연결하면 이어 갑니다." });
    expect(module.status().embeddedChunks).toBe(0);
  });
});

describe("세션에 얹는 몫", () => {
  test("소스가 있으면 세션마다 도구 셋(묻지 않음)·관문·팩을 얹고, 관문은 vault 의 wiki 폴더를 지킨다", async () => {
    const { host, module } = make();
    const extensions = new Map<string, SessionExtension>();
    host.use({ name: SESSION_ENGINE, extend: (extension: SessionExtension) => void extensions.set(extension.name, extension), unextend: () => {} } as never);
    const vault = temp("knowledge-vault-");
    mkdirSync(join(vault, "wiki"));
    const packs = temp("knowledge-packs-");
    mkdirSync(join(packs, KNOWLEDGE_PACK));
    module.assembled({ wiki: { vaultRoot: vault }, packsRoot: packs, sources: [], meetingNotices: [] } as never);
    const extension = extensions.get("knowledge")!;
    expect(extension.contribute({})).toEqual({});
    module.register(source("wiki", { "wiki/a.html": "글" }));
    const contribution = extension.contribute({});
    expect(Object.keys(contribution.mcpServers ?? {})).toEqual(["knowledge"]);
    expect(contribution.autoAllow).toEqual([KNOWLEDGE_SEARCH_TOOL, KNOWLEDGE_GET_TOOL, KNOWLEDGE_LINKS_TOOL]);
    expect(contribution.pluginDirs).toEqual([join(packs, KNOWLEDGE_PACK)]);
    expect(contribution.gates).toHaveLength(1);
    expect(contribution.gates![0]!.decide({ toolName: "Grep", input: { pattern: "회의", path: join(vault, "wiki") }, cwd: vault })).toMatchObject({ kind: "deny" });
    expect(module.gateContext()).toEqual({ roots: [join(vault, "wiki")], hasWiki: true, hasMeeting: false });
  });
});

describe("세션 도구 — CLI 커맨드가 서버 안에서 돈다", () => {
  test("도구는 커맨드의 선언에서 지어지고, 부르면 그 커맨드가 이 서버의 연산 표로 닿아 CLI 와 같은 글을 낸다", async () => {
    const { module } = make();
    module.register(source("wiki", { "wiki/a.html": "회의록 정리 규칙" }));
    await module.syncAll();
    await module.syncAll();
    expect(toolDefinitions(knowledgeNamespace).map((tool) => `mcp__${KNOWLEDGE_MCP_SERVER}__${tool.name}`))
      .toEqual([KNOWLEDGE_SEARCH_TOOL, KNOWLEDGE_GET_TOOL, KNOWLEDGE_LINKS_TOOL]);
    const scope = { transport: inProcessTransport((operation, args, call) => module.callCli(operation, args, call)) };

    const found = await callTool(knowledgeNamespace, "search", { query: "회의", k: 3 }, scope);
    expect(found.isError).toBe(false);
    expect(found.text).toBe(searchText("회의", await module.search({ query: "회의", k: 3 })));
    const doc = await callTool(knowledgeNamespace, "get", { id: "wiki:wiki/a.html" }, scope);
    expect(doc).toEqual({ text: documentReply(module.document("wiki:wiki/a.html")!), isError: false });

    const missing = await callTool(knowledgeNamespace, "get", { id: "wiki:없음" }, scope);
    expect(missing).toEqual({ text: "error: 색인에 없는 문서입니다: wiki:없음\nhint:  search 결과의 id 를 그대로 넘긴다.", isError: true });
    const tooMany = await callTool(knowledgeNamespace, "links", { id: "wiki:wiki/a.html", k: 99 }, scope);
    expect(tooMany.isError).toBe(true);
    expect(tooMany.text).toContain("잘못된 인자입니다 (cli:knowledge.links): k");
  });

  test("꽂지 않은 연산은 프로세스 안에서도 부를 수 없다", async () => {
    const { host } = make();
    await expect(host.callCli("knowledge.none", {})).rejects.toThrow("알 수 없는 연산입니다: knowledge.none");
  });
});

describe("문서 전문", () => {
  test("같은 절이 나뉜 조각은 머리를 한 번만 단다", () => {
    const chunk = (heading: string, text: string) => ({ id: 0, docID: "d", source: "wiki", ref: "r", title: "t", info: {}, ord: 0, heading, text, dense: true });
    expect(documentText([chunk("가", "1"), chunk("가", "2"), chunk("나", "3")])).toBe("## 가\n\n1\n\n2\n\n## 나\n\n3");
  });
});

describe("위키 점검이 쓰는 연산", () => {
  function linkedWiki(docs: Record<string, string>) {
    const wiki = source("wiki", docs);
    return {
      ...wiki,
      graph: {
        links: (ref: string) => ref === "wiki/a.html"
          ? { outgoing: [{ ref: "wiki/b.html", rel: "contradicts" }, { ref: "wiki/none.html", missing: true }], incoming: [{ ref: "wiki/c.html" }] }
          : { outgoing: [], incoming: [] },
        parse: (path: string, text: string): IndexDocument => {
          const doc = htmlChunks(text);
          return { source: "wiki", ref: path, title: doc.title, hash: "", info: { location: path }, chunks: doc.chunks.map((chunk) => ({ ...chunk, dense: true })) };
        },
      },
      resolve: (text: string) => (Object.hasOwn(wiki.docs, text) ? text : Object.keys(wiki.docs).find((ref) => ref.endsWith(`/${text}.html`))),
    };
  }

  test("링크는 rel·없는 대상과 함께, 가까운 쪽은 이어진 쪽을 빼고 낸다 — 경로나 slug 로도 고른다", async () => {
    const { server, module } = make();
    module.register(linkedWiki({
      "wiki/a.html": "회의록 정리 규칙 결정", "wiki/b.html": "회의록 정리 규칙 결정 반박", "wiki/c.html": "가계부",
      "wiki/d.html": "회의록 정리 규칙 결정 요약",
    }));
    await module.syncAll();
    await module.syncAll();
    const links = await server.call<{ outgoing: unknown[]; incoming: unknown[]; near: { id: string }[] }>("cli:knowledge.links", { id: "a" });
    expect(links.outgoing).toEqual([
      { id: "wiki:wiki/b.html", title: "wiki/b.html", rel: "contradicts" },
      { id: "wiki:wiki/none.html", title: "wiki/none.html", missing: true },
    ]);
    expect(links.incoming).toEqual([{ id: "wiki:wiki/c.html", title: "wiki/c.html" }]);
    expect(links.near.map((near) => near.id)).toContain("wiki:wiki/d.html");
    expect(links.near.map((near) => near.id)).not.toContain("wiki:wiki/b.html");
    expect(links.near.map((near) => near.id)).not.toContain("wiki:wiki/a.html");
    await expect(server.call("cli:knowledge.links", { id: "없는쪽" })).rejects.toThrow("색인에 없는 문서입니다");
  });

  test("색인 밖의 파일도 그 자리에서 잘라 가까운 쪽을 찾는다", async () => {
    const { server, module } = make();
    module.register(linkedWiki({ "wiki/a.html": "회의록 정리 규칙 결정", "wiki/c.html": "가계부 지출" }));
    await module.syncAll();
    await module.syncAll();
    const dir = temp("inv-links-");
    const file = join(dir, "new.html");
    await Bun.write(file, "<html><head><title>새 쪽</title></head><body><h1>새 쪽</h1><p>회의록 정리 규칙 결정</p></body></html>");
    const links = await server.call<{ title: string; near: { id: string }[]; incoming: unknown[] }>("cli:knowledge.links", { file });
    expect(links.title).toBe("새 쪽");
    expect(links.near[0]?.id).toBe("wiki:wiki/a.html");
    expect(links.incoming).toEqual([]);
  });

  test("쌍은 다른 문서의 조각끼리 문턱 위만, 뺄 절은 빼고 큰 순으로 낸다", async () => {
    const { server, module } = make();
    module.register(source("wiki", { "wiki/a.html": "같은 글", "wiki/b.html": "같은 글", "wiki/c.html": "전혀 다른 내용입니다" }));
    await module.syncAll();
    await module.syncAll();
    type Pair = { score: number; a: { id: string }; b: { id: string } };
    const pairs = await server.call<Pair[]>("cli:knowledge.pairs", { min: 0.6 });
    expect([pairs[0]!.a.id, pairs[0]!.b.id]).toEqual(["wiki:wiki/a.html", "wiki:wiki/b.html"]);
    expect(pairs.every((pair) => pair.score >= 0.6 && pair.a.id !== pair.b.id)).toBe(true);
    expect(pairs.map((pair) => pair.score)).toEqual([...pairs.map((pair) => pair.score)].sort((x, y) => y - x));
    const skipped = await server.call<Pair[]>("cli:knowledge.pairs", { min: 0.6, skipHeadings: ["wiki/a.html"] });
    expect(skipped.some((pair) => pair.a.id === "wiki:wiki/a.html" || pair.b.id === "wiki:wiki/a.html")).toBe(false);
  });

  test("맞추기는 방금 바뀐 문서를 바로 넣고, fresh 검색은 찾기 전에 맞춘다", async () => {
    const { server, module } = make();
    const wiki = source("wiki", { "wiki/a.html": "회의록" });
    module.register(wiki);
    await module.syncAll();
    wiki.docs["wiki/new.html"] = "방금 쓴 가계부 쪽";
    const stale = await server.call<AppKnowledgeSearch>("cli:knowledge.search", { query: "가계부", rerank: false });
    expect(stale.hits.map((hit) => hit.id)).not.toContain("wiki:wiki/new.html");
    const fresh = await server.call<AppKnowledgeSearch>("cli:knowledge.search", { query: "가계부", rerank: false, fresh: true });
    expect(fresh.hits.map((hit) => hit.id)).toContain("wiki:wiki/new.html");
    wiki.docs["wiki/third.html"] = "셋째 쪽";
    const synced = await server.call<{ synced: string[]; pendingEmbeddings: number }>("cli:knowledge.sync", { wait: true });
    expect(synced).toEqual({ synced: ["wiki"], pendingEmbeddings: 0 });
  });
});

describe("틀 자리", () => {
  function framedWiki(pages: Record<string, { type?: string; sections: Record<string, string> }>): KnowledgeSource {
    return {
      name: "wiki", label: "위키",
      entries: () => Object.entries(pages).map(([ref, page]) => ({ ref, hash: JSON.stringify(page) })),
      load: (ref: string) => {
        const page = pages[ref];
        if (page === undefined) return undefined;
        return {
          source: "wiki", ref, title: ref, hash: JSON.stringify(page), info: page.type === undefined ? {} : { type: page.type },
          chunks: Object.entries(page.sections).map(([name, text], ord) => ({ ord, heading: name === "" ? ref : `${ref} > ${name}`, text, dense: true })),
        };
      },
    };
  }

  test("둘 다 틀 자리인 쌍만 빼고 틀 자리와 본문의 쌍은 센다 — 머리 문단은 고른 갈래에서만 틀 자리다", async () => {
    const { server, module } = make();
    const same = "전사가 빠진 구간이 있고 자료는 없다";
    module.register(framedWiki({
      a: { type: "source", sections: { "": "머리 문단 같은 말", 한계: same, 본문: "가계부 지출 정리" } },
      b: { type: "source", sections: { "": "머리 문단 같은 말", 한계: same, 결론: same } },
    }));
    await module.syncAll();
    await module.syncAll();
    type Pair = { a: { heading: string }; b: { heading: string } };
    const all = await server.call<Pair[]>("cli:knowledge.pairs", { min: 0.3, limit: 100 });
    const framed = await server.call<Pair[]>("cli:knowledge.pairs", { min: 0.3, limit: 100, frameHeadings: ["한계"], frameHeadTypes: ["source"] });
    const names = (pairs: Pair[]) => pairs.map((pair) => [pair.a.heading, pair.b.heading].sort().join(" | "));
    expect(names(all)).toContain("a > 한계 | b > 한계");
    expect(names(framed)).not.toContain("a > 한계 | b > 한계");
    expect(names(framed)).not.toContain("a | b");
    expect(names(framed)).toContain("a > 한계 | b > 결론");
    expect(names(all).length).toBeGreaterThan(names(framed).length);
  });

  test("perDocument 면 문서 쌍마다 가장 가까운 조각 쌍 하나만 내고 상한을 문서 쌍에 건다", async () => {
    const { server, module } = make();
    module.register(framedWiki({
      a: { sections: { 하나: "가계부 지출 정리", 둘: "가계부 지출 정리 표", 셋: "회의록 결정" } },
      b: { sections: { 하나: "가계부 지출 정리", 둘: "가계부 지출 정리 표" } },
      c: { sections: { 하나: "가계부 지출 정리" } },
    }));
    await module.syncAll();
    await module.syncAll();
    type Pair = { score: number; a: { id: string }; b: { id: string } };
    const docs = (pair: Pair) => [pair.a.id, pair.b.id].sort().join(" | ");
    const all = await server.call<Pair[]>("cli:knowledge.pairs", { min: 0.3, limit: 100 });
    const per = await server.call<Pair[]>("cli:knowledge.pairs", { min: 0.3, limit: 100, perDocument: true });
    expect(new Set(all.map(docs)).size).toBeLessThan(all.length);
    expect(per.map(docs)).toEqual([...new Set(per.map(docs))]);
    expect(new Set(per.map(docs))).toEqual(new Set(all.map(docs)));
    for (const pair of per) expect(pair.score).toBe(Math.max(...all.filter((other) => docs(other) === docs(pair)).map((other) => other.score)));
    const capped = await server.call<Pair[]>("cli:knowledge.pairs", { min: 0.3, limit: 2, perDocument: true });
    expect(capped.map(docs)).toEqual(per.slice(0, 2).map(docs));
  });

  test("인자가 없으면 소스의 틀 자리(vault.json)를 쓰고, 빈 목록을 넘기면 틀 자리 없이 견준다", async () => {
    const { server, module } = make();
    const same = "전사가 빠진 구간이 있고 자료는 없다";
    module.register({
      ...framedWiki({
        a: { type: "source", sections: { "": "머리 문단 같은 말", 한계: same, 본문: "가계부 지출 정리" } },
        b: { type: "source", sections: { "": "머리 문단 같은 말", 한계: same } },
      }),
      graph: { links: () => undefined, parse: () => undefined, frame: () => ({ frameHeadings: ["한계"], frameHeadTypes: ["source"] }) },
    });
    await module.syncAll();
    await module.syncAll();
    type Pair = { a: { heading: string }; b: { heading: string } };
    const names = (pairs: Pair[]) => pairs.map((pair) => [pair.a.heading, pair.b.heading].sort().join(" | "));
    const byDefault = await server.call<Pair[]>("cli:knowledge.pairs", { min: 0.3, limit: 100 });
    expect(names(byDefault)).not.toContain("a > 한계 | b > 한계");
    expect(names(byDefault)).not.toContain("a | b");
    const none = await server.call<Pair[]>("cli:knowledge.pairs", { min: 0.3, limit: 100, frameHeadings: [] });
    expect(names(none)).toContain("a > 한계 | b > 한계");
    type Links = { near: { id: string; heading: string; otherHeading: string }[] };
    const linked = await server.call<Links>("cli:knowledge.links", { id: "wiki:a", k: 5 });
    expect(linked.near.every((near) => !(near.heading === "a > 한계" && near.otherHeading === "b > 한계"))).toBe(true);
  });
});
