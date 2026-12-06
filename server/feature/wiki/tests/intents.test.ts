import { afterEach, describe, expect, test } from "bun:test";
import { mkdirSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { CoreServices } from "../../../app/assembly.ts";
import { AppHost, type AppModule, type HostServer } from "../../../core/host/host.ts";
import { byteCountLabel } from "../../plugins/plugin-values.ts";
import { rewriteForView, viewHref } from "../wiki-render.ts";
import { install as installPlugins, PLUGINS_TOPIC } from "../../plugins/module.ts";
import type { WikiSeam } from "../../../core/host/seams.ts";
import { install as installSettingsForm, SETTINGS_FORM_TOPIC } from "../../../app/settings-form.ts";
import { install, WIKI_PAGE_MAX_CHARACTERS, WIKI_TOPIC } from "../module.ts";
import { WIKI_FILE_MAX_BYTES, WIKI_TEXT_MAX_BYTES } from "../wiki-files.ts";
import type { SettingsFormStateValue, SettingsSuggestValue } from "../../../../shared/protocol/app.ts";
import type { PluginDocumentValue, PluginsStateValue } from "../../../../shared/protocol/plugins.ts";
import type {
  WikiGraphValue, WikiImageValue, WikiLinkPreview, WikiLinkResolution, WikiPageValue, WikiSearchHitValue, WikiStateValue, WikiTreeNode,
} from "../../../../shared/protocol/wiki.ts";
import type { IntentHandler } from "../../../../shared/protocol/daemon.ts";
import { newIntegrationSettings } from "../../../../shared/models/integration-settings.ts";
import { LocalStore } from "../../../core/data/local-store.ts";
import { WikiIndex } from "../../../core/data/wiki/wiki-index.ts";
import { tempFolders } from "../../../tests/support/temp.ts";

class FakeServer implements HostServer {
  published: { topic: string; value: unknown }[] = [];
  intents = new Map<string, IntentHandler>();

  publish(topic: string, value: unknown): void {
    this.published.push({ topic, value: structuredClone(value) });
  }

  emit(): void {}

  registerIntent(name: string, handler: IntentHandler): void {
    if (this.intents.has(name)) throw new Error(`dup ${name}`);
    this.intents.set(name, handler);
  }

  last<T>(topic: string): T {
    return this.published.findLast((entry) => entry.topic === topic)?.value as T;
  }

  all<T>(topic: string): T[] {
    return this.published.filter((entry) => entry.topic === topic).map((entry) => entry.value as T);
  }

  run<T>(name: string, args: unknown = {}): Promise<T> {
    return this.intents.get(name)!(args) as Promise<T>;
  }
}

const temp = tempFolders("inv-kn-");
const indexes: WikiIndex[] = [];
const hosts: AppHost[] = [];

function write(root: string, relative: string, text: string | Uint8Array): void {
  const path = join(root, relative);
  mkdirSync(join(path, ".."), { recursive: true });
  writeFileSync(path, text);
}

function vaultFixture(): string {
  const root = temp("inv-vault-");
  write(root, "wiki/index.md", "# 색인\n\n- [스펙](work/alpha/spec.md)\n- [[plan]]\n- [없는 문서](missing.md)\n- [[유령]]\n");
  write(root, "wiki/work/alpha/spec.md", "# 알파 스펙\n\n## 개요\n\n[[plan]] 과 [색인](../../index.md#개요) 참고. 원본은 [디자인](../../../raw/design) 폴더.\n");
  write(root, "wiki/work/alpha/plan.md", "# 알파 계획\n\n계획 본문 가나다라\n");
  write(root, "wiki/work/beta/plan.md", "# 베타 계획\n\n[알파 스펙](../alpha/spec.md)\n");
  write(root, "raw/design/mock.png", "png");
  write(root, "raw/notes.txt", "메모");
  write(root, "raw/report.pdf", "%PDF");
  return root;
}

function index(root: string): WikiIndex {
  const created = new WikiIndex(root, null, { locale: "ko-KR" });
  indexes.push(created);
  return created;
}

const AGENT = "---\nname: spec-analyst\ndescription: 스펙을 분석한다\nmodel: opus\nmaxTurns: 12\ntools: Read, Bash\ncustom: 값\n---\n\n# 본문\n\n에이전트 본문\n";
const SKILL = "---\nname: rc-doc-sync\ndescription: >-\n  RC 문서를 맞춘다\n---\n\n스킬 본문\n";

function packsFixture(): string {
  const root = temp("inv-packs-");
  write(root, "core/.claude-plugin/plugin.json", JSON.stringify({ name: "core", version: "1.2.0", description: "사이클 공통 팩" }));
  write(root, "core/agents/spec-analyst.md", AGENT);
  write(root, "core/skills/rc-doc-sync/SKILL.md", SKILL);
  write(root, "core/skills/rc-doc-sync/references/FORMAT.md", "x".repeat(1500));
  return root;
}

function homeFixture(): string {
  const home = temp("inv-home-");
  write(home, ".claude/skills/message-create/SKILL.md", "---\nname: message-create\ndescription: RC 문서를 남에게 보낸다\n---\n\n전역 스킬 본문\n");
  return home;
}

function fakeServices(overrides: Partial<CoreServices> = {}): CoreServices {
  return {
    sources: [], meetingNotices: [],
    router: { handle: async () => true }, packsRoot: "/nonexistent/packs",
    ...overrides,
  } as unknown as CoreServices;
}

async function make(services: () => CoreServices, extra: AppModule[] = [], home: string = temp("inv-home-")) {
  const server = new FakeServer();
  const host = new AppHost({
    server, store: LocalStore.temporary(), home,
    assemble: () => services(),
    defaultSettings: () => newIntegrationSettings({ soguemRepoPath: "/default" }),
  });
  hosts.push(host);
  for (const module of extra) host.use(module);
  const wikiModule = install(host, { initialRefreshDelayMs: 0 });
  host.use(wikiModule);
  host.use(installPlugins(host, { home }));
  host.use(installSettingsForm(host));
  await host.bootstrap();
  return { server, host, wikiModule: wikiModule as WikiSeam };
}

const tick = (ms = 0) => new Promise<void>((resolve) => { setTimeout(resolve, ms); });

async function until(condition: () => boolean): Promise<void> {
  for (let attempt = 0; attempt < 200; attempt += 1) {
    if (condition()) return;
    await tick(5);
  }
  throw new Error("조건이 참이 되지 않았습니다");
}

afterEach(async () => {
  for (const host of hosts.splice(0)) await host.shutdown();
  for (const created of indexes.splice(0)) created.close();
});

describe("wiki — 주제", () => {
  test("vault 가 없으면 available false · tree null", async () => {
    const { server } = await make(() => fakeServices());
    await tick(20);
    expect(server.last<WikiStateValue>(WIKI_TOPIC)).toEqual({ available: false, refreshing: false, tree: null, revision: 0 });
  });

  test("부트스트랩은 갱신을 기다리지 않고, 첫 스냅샷 뒤에 백그라운드로 트리를 채운다", async () => {
    const wiki = index(vaultFixture());
    const { server } = await make(() => fakeServices({ wiki }));
    expect(server.last<WikiStateValue>(WIKI_TOPIC).tree).toBeNull();
    await until(() => server.last<WikiStateValue>(WIKI_TOPIC).tree !== null && !server.last<WikiStateValue>(WIKI_TOPIC).refreshing);
    const state = server.last<WikiStateValue>(WIKI_TOPIC);
    expect(state.available).toBe(true);
    expect(state.revision).toBe(1);
    expect(state.tree!.folders.map((folder) => folder.relPath)).toEqual(["raw", "wiki"]);
    const wikiFolder = state.tree!.folders[1]!;
    expect(wikiFolder.pages).toEqual([{ id: "wiki/index.md", title: "색인" }]);
    expect(wikiFolder.folders[0]!.folders.map((folder) => folder.relPath)).toEqual(["wiki/work/alpha", "wiki/work/beta"]);
    expect(server.all<WikiStateValue>(WIKI_TOPIC).some((value) => value.refreshing)).toBe(true);
  });

  test("겹친 갱신은 한 번의 디스크 스캔에 합류한다", async () => {
    const wiki = index(vaultFixture());
    let scans = 0;
    const original = wiki.refreshYielding.bind(wiki);
    wiki.refreshYielding = (options) => { scans += 1; return original(options); };
    const { wikiModule, server } = await make(() => fakeServices({ wiki }));
    await until(() => server.last<WikiStateValue>(WIKI_TOPIC).tree !== null);
    scans = 0;
    await Promise.all([wikiModule.refreshWiki(), wikiModule.refreshWiki(), server.run("wiki.refresh")]);
    expect(scans).toBe(1);
    expect(server.last<WikiStateValue>(WIKI_TOPIC).refreshing).toBe(false);
  });

  test("바뀐 것이 없으면 판(revision)을 올리지 않고, 문서가 바뀌면 올린다", async () => {
    const root = vaultFixture();
    const { wikiModule, server } = await make(() => fakeServices({ wiki: index(root) }));
    await until(() => server.last<WikiStateValue>(WIKI_TOPIC).tree !== null);
    await wikiModule.refreshWiki();
    expect(server.last<WikiStateValue>(WIKI_TOPIC).revision).toBe(1);
    write(root, "wiki/new.md", "# 새 문서\n");
    await wikiModule.refreshWiki();
    expect(server.last<WikiStateValue>(WIKI_TOPIC).revision).toBe(2);
  });

  test("갱신 중 vault 가 바뀌면 옛 vault 의 트리를 얹지 않고, 새 갱신이 끝날 때까지 스피너를 끄지 않는다", async () => {
    const first = index(vaultFixture());
    const otherRoot = temp("inv-vault-");
    write(otherRoot, "wiki/other.md", "# 다른 vault\n");
    const second = index(otherRoot);
    let current: CoreServices = fakeServices({ wiki: first });
    const { server, host, wikiModule } = await make(() => current);
    await until(() => server.last<WikiStateValue>(WIKI_TOPIC).tree !== null && !server.last<WikiStateValue>(WIKI_TOPIC).refreshing);
    write(first.vaultRoot, "wiki/late.md", "# 늦게 온 문서\n");
    const before = server.published.length;

    const old = wikiModule.refreshWiki();
    current = fakeServices({ wiki: second });
    await host.saveSettings(newIntegrationSettings({ soguemRepoPath: "/other" }));
    await old;
    await until(() => !server.last<WikiStateValue>(WIKI_TOPIC).refreshing);

    const after = server.published.slice(before).filter((entry) => entry.topic === WIKI_TOPIC).map((entry) => entry.value as WikiStateValue);
    const titles = (state: WikiStateValue) => JSON.stringify(state.tree);
    expect(after.some((state) => titles(state).includes("늦게 온 문서"))).toBe(false);
    expect(after.filter((state) => !state.refreshing).every((state) => titles(state).includes("다른 vault"))).toBe(true);
    expect(titles(server.last<WikiStateValue>(WIKI_TOPIC))).toContain("다른 vault");
  });

  test("재조립으로 vault 가 사라지면 트리를 비운다", async () => {
    let current: CoreServices = fakeServices({ wiki: index(vaultFixture()) });
    const { server, host } = await make(() => current);
    await until(() => server.last<WikiStateValue>(WIKI_TOPIC).tree !== null);
    current = fakeServices();
    await host.saveSettings(newIntegrationSettings({ soguemRepoPath: "/none" }));
    await tick(10);
    expect(server.last<WikiStateValue>(WIKI_TOPIC)).toMatchObject({ available: false, tree: null, refreshing: false });
  });
});

describe("wiki — 조회 의도", () => {
  async function ready() {
    const wiki = index(vaultFixture());
    const made = await make(() => fakeServices({ wiki }));
    await until(() => made.server.last<WikiStateValue>(WIKI_TOPIC).tree !== null && !made.server.last<WikiStateValue>(WIKI_TOPIC).refreshing);
    return { ...made, wiki };
  }

  test("page — 제목·경로·재작성된 본문·백링크·나가는 링크·깨진 링크", async () => {
    const { server, wiki } = await ready();
    const page = await server.run<WikiPageValue>("wiki.page", { id: "wiki/work/alpha/spec.md" });
    expect(page.title).toBe("알파 스펙");
    expect(page.filePath).toBe(join(wiki.vaultRoot, "wiki/work/alpha/spec.md"));
    expect(page.modifiedAt).toMatch(/^\d{4}-\d{2}-\d{2}T/);
    expect(page.markdown).toContain(`[plan](${viewHref("wiki/work/alpha/plan.md")})`);
    expect(page.markdown).toContain(`[색인](${viewHref("wiki/index.md", "개요")})`);
    expect(page.markdown).toContain(`[디자인](${viewHref("raw/design")})`);
    expect(page.backlinks).toEqual([{ id: "wiki/work/beta/plan.md", title: "베타 계획" }, { id: "wiki/index.md", title: "색인" }]);
    expect(page.outgoing).toEqual([{ id: "wiki/index.md", title: "색인" }, { id: "wiki/work/alpha/plan.md", title: "알파 계획" }]);
    expect(page.broken).toEqual([]);
  });

  test("page — 대상이 없는 링크는 broken 으로, 위키링크는 클릭하면 깨진 링크가 되는 목적지로", async () => {
    const { server } = await ready();
    const page = await server.run<WikiPageValue>("wiki.page", { id: "wiki/index.md" });
    expect(page.broken).toEqual(["wiki/missing.md", "유령"]);
    expect(page.outgoing.map((ref) => ref.id)).toEqual(["wiki/work/alpha/spec.md", "wiki/work/alpha/plan.md"]);
    expect(page.markdown).toContain(`[유령](${viewHref("유령.md")})`);
  });

  test("page — frontmatter 는 본문에서 떼어 메타데이터로 올린다", async () => {
    const { server, wiki, wikiModule } = await ready();
    write(wiki.vaultRoot, "wiki/meta.md", "---\ntype: meta\ntags:\n  - a\n  - b\nnote:\n---\n\n# 메타 문서\n\n본문\n");
    await wikiModule.refreshWiki();
    const page = await server.run<WikiPageValue>("wiki.page", { id: "wiki/meta.md" });
    expect(page.metadata).toEqual([{ key: "type", values: ["meta"] }, { key: "tags", values: ["a", "b"] }, { key: "note", values: [] }]);
    expect(page.markdown!.trim()).toBe("# 메타 문서\n\n본문");
    expect((await server.run<WikiPageValue>("wiki.page", { id: "wiki/index.md" })).metadata).toEqual([]);
  });

  test("page — 본문을 못 읽어도 헤더와 백링크는 준다", async () => {
    const { server, wiki, wikiModule } = await ready();
    write(wiki.vaultRoot, "wiki/broken.md", new Uint8Array([0xff, 0xfe, 0xfd]));
    await wikiModule.refreshWiki();
    const page = await server.run<WikiPageValue>("wiki.page", { id: "wiki/broken.md" });
    expect(page.markdown).toBeUndefined();
    expect(page.title).toBe("broken");
    const outside = await server.run<WikiPageValue>("wiki.page", { id: "../outside.md" });
    expect(outside.markdown).toBeUndefined();
    expect(outside.filePath).toBeUndefined();
  });

  test("page — 상한을 넘는 문서는 본문 대신 까닭을 준다", async () => {
    const { server, wiki, wikiModule } = await ready();
    write(wiki.vaultRoot, "wiki/huge.md", `# 큰 문서\n\n${"가".repeat(WIKI_PAGE_MAX_CHARACTERS)}\n`);
    await wikiModule.refreshWiki();
    const page = await server.run<WikiPageValue>("wiki.page", { id: "wiki/huge.md" });
    expect(page.markdown).toBeUndefined();
    expect(page.unreadableReason).toContain("너무 커서");
    expect(page.outgoing).toEqual([]);
    expect((await server.run<WikiPageValue>("wiki.page", { id: "wiki/index.md" })).unreadableReason).toBeUndefined();
  });

  test("page·graph·resolveLink — vault 가 없으면 안내 문구로 던진다", async () => {
    const { server } = await make(() => fakeServices());
    await expect(server.run("wiki.page", { id: "a.md" })).rejects.toThrow("vault를 찾을 수 없습니다.");
    await expect(server.run("wiki.graph", {})).rejects.toThrow("vault를 찾을 수 없습니다.");
    await expect(server.run("wiki.resolveLink", { from: "a.md", href: "#wiki:/b.md" })).rejects.toThrow("vault를 찾을 수 없습니다.");
    expect(await server.run<WikiSearchHitValue[]>("wiki.search", { query: "가나다" })).toEqual([]);
  });

  test("search — 2자 미만은 묻지 않고, 그 이상은 발췌와 함께 준다", async () => {
    const { server } = await ready();
    expect(await server.run<WikiSearchHitValue[]>("wiki.search", { query: " 가 " })).toEqual([]);
    const hits = await server.run<WikiSearchHitValue[]>("wiki.search", { query: "가나다라" });
    expect(hits.map((hit) => hit.id)).toEqual(["wiki/work/alpha/plan.md"]);
    expect(hits[0]!.title).toBe("알파 계획");
    expect(hits[0]!.snippet.filter((part) => part.mark === true).map((part) => part.text)).toContain("가나다라");
    await expect(server.run("wiki.search", { query: 3 })).rejects.toThrow("잘못된 인자입니다 (wiki.search): query");
  });

  test("search — 지식 색인이 위키를 맞췄으면 그 답이 결과다. 못 찾아도 전문 검색으로 메우지 않고, 맞추기 전에만 전문 검색이다", async () => {
    const asked: string[] = [];
    const knowledge = (documents: number, ids: string[]): AppModule => ({
      name: "knowledge",
      register: () => undefined,
      changed: () => undefined,
      documents: () => documents,
      search: async ({ query }: { query: string }) => {
        asked.push(query);
        return { hits: ids.map((id, at) => ({ rank: at + 1, id: `wiki:${id}`, source: "wiki", sourceLabel: "위키", title: id, heading: id, snippet: query, text: query })), mode: "hybrid", reranked: false };
      },
    }) as AppModule;
    const wiki = index(vaultFixture());
    const indexed = await make(() => fakeServices({ wiki }), [knowledge(3, [])]);
    expect(await indexed.server.run<WikiSearchHitValue[]>("wiki.search", { query: "가나다라" })).toEqual([]);
    expect(asked).toEqual(["가나다라"]);
    const before = await make(() => fakeServices({ wiki: index(vaultFixture()) }), [knowledge(0, ["wiki/엉뚱한.md"])]);
    await until(() => before.server.last<WikiStateValue>(WIKI_TOPIC).tree !== null);
    expect((await before.server.run<WikiSearchHitValue[]>("wiki.search", { query: "가나다라" })).map((hit) => hit.id)).toEqual(["wiki/work/alpha/plan.md"]);
    expect(asked).toEqual(["가나다라"]);
  });

  test("graph — 기본은 wiki/ 범위 + 미해소 노드, 통계 줄은 코어가 만든다", async () => {
    const { server } = await ready();
    const graph = await server.run<WikiGraphValue>("wiki.graph", {});
    const pages = graph.nodes.filter((node) => node.kind === "page").map((node) => node.id);
    expect(pages).toEqual(["wiki/index.md", "wiki/work/alpha/plan.md", "wiki/work/alpha/spec.md", "wiki/work/beta/plan.md"]);
    const unresolved = graph.nodes.filter((node) => node.kind === "unresolved").map((node) => node.title);
    expect(unresolved).toEqual(["유령"]);
    expect(graph.statsLabel).toBe(`문서 4 · 미해결 1 · 링크 ${graph.edges.length}`);
    expect(graph.emptyMessage).toBe("vault의 wiki/ 아래에 문서(마크다운·HTML)를 추가해 주십시오.");
    const strict = await server.run<WikiGraphValue>("wiki.graph", { includeUnresolved: false });
    expect(strict.nodes.every((node) => node.kind === "page")).toBe(true);
  });

  test("graph — vault.json 의 vaults 가 적은 하위 vault 의 위키도 실노드다. 받아 두지 않은 하위 vault 와 그 밖의 폴더는 범위 밖이다", async () => {
    const root = vaultFixture();
    const rules = (extra: Record<string, unknown> = {}) => JSON.stringify({
      wiki: {
        stylesheet: "kb.css", types: {}, typeLabels: {}, slug: "^[a-z0-9-]+\\.md$",
        meta: { type: "kb:type", created: "kb:created", updated: "kb:updated", raw: "kb:raw" }, requiredMeta: [], sourceType: "source", rels: [],
        html: { globalAttributes: [], tags: {}, codeClass: "^language-", svg: { tags: {}, paintAttributes: [], paint: "^none$", classes: [] } },
      },
      ...extra,
    });
    write(root, "vault.json", rules({ vaults: { company: "company", absent: "absent" } }));
    write(root, "company/vault.json", rules());
    write(root, "company/wiki/deploy.md", "# 배포\n\n[베타](../../wiki/work/beta/plan.md)\n");
    write(root, "company/raw/memo.md", "# 회사 메모\n");
    write(root, "absent/wiki/ghost.md", "# 빈 자리\n");
    write(root, "wiki/work/beta/plan.md", "# 베타 계획\n\n[알파 스펙](../alpha/spec.md) [배포](../../../company/wiki/deploy.md)\n");
    const wiki = index(root);
    const { server } = await make(() => fakeServices({ wiki }));
    await until(() => server.last<WikiStateValue>(WIKI_TOPIC).tree !== null && !server.last<WikiStateValue>(WIKI_TOPIC).refreshing);
    const graph = await server.run<WikiGraphValue>("wiki.graph", {});
    const pages = graph.nodes.filter((node) => node.kind === "page").map((node) => node.id);
    expect(pages).toContain("company/wiki/deploy.md");
    expect(pages).not.toContain("company/raw/memo.md");
    expect(pages).not.toContain("absent/wiki/ghost.md");
    const at = (id: string) => graph.nodes.findIndex((node) => node.id === id);
    expect(graph.edges).toContainEqual(expect.objectContaining({ mutual: true, source: Math.min(at("company/wiki/deploy.md"), at("wiki/work/beta/plan.md")) }));
  });

  test("graph — 필터는 코어가 건다: 검색은 2자부터, 고립 노드는 걸러진 뒤의 링크로 가리고, 빈 결과의 안내가 바뀐다", async () => {
    const { server } = await ready();
    const pagesOf = (graph: WikiGraphValue) => graph.nodes.filter((node) => node.kind === "page").map((node) => node.id);
    const found = await server.run<WikiGraphValue>("wiki.graph", { search: "가나다라" });
    expect(pagesOf(found)).toEqual(["wiki/work/alpha/plan.md"]);
    expect(found.statsLabel).toBe("문서 1 · 미해결 0 · 링크 0");
    expect(pagesOf(await server.run<WikiGraphValue>("wiki.graph", { search: " 가 " })).length).toBe(4);
    const linked = await server.run<WikiGraphValue>("wiki.graph", { search: "가나다라", includeOrphans: false });
    expect(linked.nodes).toEqual([]);
    expect(linked.emptyTitle).toBe("조건에 맞는 문서가 없습니다.");
    expect(linked.emptyMessage).toBe("그래프 설정의 필터를 풀어 주십시오.");
    expect(pagesOf(await server.run<WikiGraphValue>("wiki.graph", { includeOrphans: false })).length).toBe(4);
  });

  test("resolveLink — 문서·프래그먼트·디렉토리·기타 파일·깨진 링크·바깥 링크", async () => {
    const { server, wiki } = await ready();
    const resolve = (href: string, from = "wiki/index.md") =>
      server.run<WikiLinkResolution>("wiki.resolveLink", { from, href });
    expect(await resolve(viewHref("wiki/work/alpha/spec.md", "개요"))).toEqual({ kind: "page", id: "wiki/work/alpha/spec.md", fragment: "개요" });
    expect(await resolve(viewHref("wiki/INDEX.md"))).toEqual({ kind: "page", id: "wiki/index.md" });
    expect(await resolve(viewHref("raw/design"))).toEqual({ kind: "reveal", path: join(wiki.vaultRoot, "raw/design") });
    expect(await resolve(viewHref("raw/report.pdf"))).toEqual({ kind: "open", path: join(wiki.vaultRoot, "raw/report.pdf") });
    expect(await resolve(viewHref("wiki/missing.md"))).toEqual({ kind: "broken", message: "링크 대상을 찾을 수 없습니다: wiki/missing.md" });
    expect(await resolve("https://example.com/a.md")).toEqual({ kind: "external" });
    expect(await resolve("../alpha/spec.md#개요", "wiki/work/beta/plan.md")).toEqual({ kind: "page", id: "wiki/work/alpha/spec.md", fragment: "개요" });
  });

  test("resolveLink — vault 밖을 가리키면 열지 않고 깨진 링크다", async () => {
    const { server, wiki } = await ready();
    const outside = temp("inv-outside-");
    write(outside, "secret.txt", "비밀");
    symlinkSync(outside, join(wiki.vaultRoot, "raw/leak"));
    const resolve = (href: string) => server.run<WikiLinkResolution>("wiki.resolveLink", { from: "wiki/index.md", href });
    expect((await resolve("#wiki:/../../etc/hosts")).kind).toBe("broken");
    expect((await resolve(viewHref("raw/leak/secret.txt"))).kind).toBe("broken");
  });

  test("resolveLink — 인덱스가 못 본 새 문서는 증분 갱신 후 연다", async () => {
    const { server, wiki } = await ready();
    write(wiki.vaultRoot, "wiki/fresh.md", "# 방금 쓴 문서\n");
    const resolved = await server.run<WikiLinkResolution>("wiki.resolveLink", { from: "wiki/index.md", href: viewHref("wiki/fresh.md") });
    expect(resolved).toEqual({ kind: "page", id: "wiki/fresh.md" });
    expect(JSON.stringify(server.last<WikiStateValue>(WIKI_TOPIC).tree)).toContain("방금 쓴 문서");
  });
});

describe("wiki — 그림과 HTML 문서", () => {
  const PNG = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
  const PNG_SRC = `data:image/png;base64,${Buffer.from(PNG).toString("base64")}`;
  const SLIDE = "<!doctype html><html><body><h1>슬라이드</h1></body></html>";
  const ALPHA = [
    "<!doctype html><html lang=\"ko\"><head><meta charset=\"utf-8\"><title>알파 &amp; 베타</title>",
    "<meta name=\"description\" content=\"알파 설명\"><meta name=\"viewport\" content=\"width=device-width\"><link rel=\"stylesheet\" href=\"../kb.css\"></head>",
    "<body><article><h1>알파</h1><p>본문 <a href=\"beta.html#in-hybrid\">베타</a> <a href=\"#절\">절</a> <a href=\"alpha.html#절\">이 쪽</a>",
    " <a href=\"https://example.com\">밖</a> <a href=\"../index.md\">색인</a> <a href=\"missing.html\">없음</a></p>",
    "<img src=\"../../raw/design/mock.png\" srcset=\"../../raw/design/mock.png 2x\" alt=\"목업\"><img src=\"../../raw/design/none.png\" alt=\"없는 그림\">",
    "<h2 id=\"절\">절</h2></article></body></html>",
  ].join("");

  async function ready() {
    const root = vaultFixture();
    write(root, "raw/design/mock.png", PNG);
    write(root, "raw/design/슬라이드 v3.html", SLIDE);
    write(root, "wiki/work/alpha/spec_imgs/p001 (1).png", PNG);
    write(root, "wiki/kb.css", "body{color:red}");
    write(root, "wiki/concepts/alpha.html", ALPHA);
    write(root, "wiki/concepts/beta.html", "<html><head><title>베타</title></head><body><p>감자밭 이야기 <a href=\"alpha.html\">알파</a></p></body></html>");
    const wiki = index(root);
    const made = await make(() => fakeServices({ wiki }));
    await until(() => made.server.last<WikiStateValue>(WIKI_TOPIC).tree !== null && !made.server.last<WikiStateValue>(WIKI_TOPIC).refreshing);
    return { ...made, wiki };
  }

  const folder = (tree: WikiTreeNode, relPath: string): WikiTreeNode => {
    let node = tree;
    let path = "";
    for (const name of relPath.split("/")) {
      path = path === "" ? name : `${path}/${name}`;
      node = node.folders.find((child) => child.relPath === path)!;
    }
    return node;
  };

  test("트리 — 그림은 files 로, HTML 은 제목을 단 문서로 싣는다", async () => {
    const { server } = await ready();
    const tree = server.last<WikiStateValue>(WIKI_TOPIC).tree!;
    expect(folder(tree, "raw/design").files).toEqual([{ id: "raw/design/mock.png", title: "mock.png", kind: "image" }]);
    expect(folder(tree, "raw/design").pages).toEqual([{ id: "raw/design/슬라이드 v3.html", title: "슬라이드" }]);
    expect(folder(tree, "wiki/concepts").pages).toEqual([
      { id: "wiki/concepts/beta.html", title: "베타" },
      { id: "wiki/concepts/alpha.html", title: "알파 & 베타" },
    ]);
    expect(folder(tree, "wiki/work/alpha/spec_imgs").files.map((file) => file.id)).toEqual(["wiki/work/alpha/spec_imgs/p001 (1).png"]);
    expect(folder(tree, "raw").files).toEqual([]);
    expect(folder(tree, "wiki").files).toEqual([]);
  });

  test("파일만 더해져도 판(revision)을 올린다", async () => {
    const { server, wiki, wikiModule } = await ready();
    const before = server.last<WikiStateValue>(WIKI_TOPIC).revision;
    write(wiki.vaultRoot, "raw/design/new.webp", PNG);
    await wikiModule.refreshWiki();
    expect(server.last<WikiStateValue>(WIKI_TOPIC).revision).toBe(before + 1);
    expect(folder(server.last<WikiStateValue>(WIKI_TOPIC).tree!, "raw/design").files.map((file) => file.title)).toContain("new.webp");
  });

  test("page — 그림은 data URL 로 준다", async () => {
    const { server, wiki } = await ready();
    const page = await server.run<WikiPageValue>("wiki.page", { id: "raw/design/mock.png" });
    expect(page.id).toBe("raw/design/mock.png");
    expect(page.title).toBe("mock.png");
    expect(page.image).toEqual({ src: PNG_SRC });
    expect(page.markdown).toBeUndefined();
    expect(page.html).toBeUndefined();
    expect(page.filePath).toBe(join(wiki.vaultRoot, "raw/design/mock.png"));
    expect(page.modifiedAt).toMatch(/^\d{4}-\d{2}-\d{2}T/);
    expect(page).toMatchObject({ metadata: [], backlinks: [], outgoing: [], broken: [] });
  });

  test("page — vault 안에서 끌어올 것이 없는 HTML 은 id 없는 제목에 id 만 붙여 준다 (그리는 것은 화면의 격리된 프레임이다)", async () => {
    const { server } = await ready();
    const page = await server.run<WikiPageValue>("wiki.page", { id: "raw/design/슬라이드 v3.html" });
    expect(page.title).toBe("슬라이드");
    expect(page.html).toBe(SLIDE.replace("<h1>", "<h1 id=\"wiki-heading-1\">"));
    expect(page.outline).toEqual([{ level: 1, text: "슬라이드", anchor: "wiki-heading-1" }]);
    expect(page.markdown).toBeUndefined();
    expect(page.image).toBeUndefined();
  });

  test("page — HTML 문서는 스타일시트·그림을 넣고 vault 안 링크를 화면용 목적지로 바꾼다", async () => {
    const { server } = await ready();
    const page = await server.run<WikiPageValue>("wiki.page", { id: "wiki/concepts/alpha.html" });
    const html = page.html!;
    expect(page.title).toBe("알파 & 베타");
    expect(html).toContain("<style>body{color:red}</style>");
    expect(html).not.toContain("kb.css");
    expect(html).toContain(`<img src="${PNG_SRC}" alt="목업">`);
    expect(html).toContain(`<img src="../../raw/design/none.png" alt="없는 그림">`);
    expect(html).toContain(`<a href="${viewHref("wiki/concepts/beta.html", "in-hybrid")}" data-link-title="베타">베타</a>`);
    expect(html).toContain(`<a href="${viewHref("wiki/index.md")}" data-link-title="색인">색인</a>`);
    expect(html).toContain(`<a href="${viewHref("wiki/concepts/missing.html")}" data-link-missing="wiki/concepts/missing.html">없음</a>`);
    expect(html).toContain(`<a href="#절">절</a>`);
    expect(html).toContain(`<a href="#${encodeURIComponent("절")}">이 쪽</a>`);
    expect(html).toContain(`<a href="https://example.com">밖</a>`);
    expect(html).toContain(`<h1 id="wiki-heading-1">알파</h1>`);
    expect(page.outline).toEqual([{ level: 1, text: "알파", anchor: "wiki-heading-1" }, { level: 2, text: "절", anchor: "절" }]);
    expect(page.metadata).toEqual([{ key: "description", values: ["알파 설명"] }]);
    expect(page.outgoing).toEqual([{ id: "wiki/concepts/beta.html", title: "베타" }, { id: "wiki/index.md", title: "색인" }]);
    expect(page.broken).toEqual(["wiki/concepts/missing.html"]);
    expect(page.backlinks).toEqual([{ id: "wiki/concepts/beta.html", title: "베타" }]);
  });

  test("page — 행선지 이름의 &·따옴표는 속성 안에서 글자 그대로 남는다", async () => {
    const { server, wiki } = await ready();
    write(wiki.vaultRoot, "wiki/concepts/amp.html", "<html><head><title>A &amp;lt; \"B\"</title></head><body><p>x</p></body></html>");
    write(wiki.vaultRoot, "wiki/concepts/from.html", "<html><body><a href=\"amp.html\">가</a><h2>  여러   <code>x &lt; y</code> 줄\n제목 </h2></body></html>");
    await server.run("wiki.refresh", {});
    const page = await server.run<WikiPageValue>("wiki.page", { id: "wiki/concepts/from.html" });
    expect(page.html).toContain(`data-link-title="A &amp;lt; &quot;B&quot;"`);
    expect(page.outline).toEqual([{ level: 2, text: "여러 x < y 줄 제목", anchor: "wiki-heading-1" }]);
  });

  test("page — 목차는 nav·aside·footer 안의 제목을 빼고, 스타일시트가 없는 문서만 알린다", async () => {
    const { server, wiki } = await ready();
    write(wiki.vaultRoot, "raw/paper.html", [
      "<html><body><nav><h2>차례</h2><a href=\"#s1\">1</a></nav><article><h1>논문</h1><h2 id=\"s1\">서론</h2>",
      "<aside><h3>곁글</h3></aside><h3 style=\"color:red\">방법</h3></article><footer><h4>꼬리</h4></footer><h2>결론</h2></body></html>",
    ].join(""));
    const paper = await server.run<WikiPageValue>("wiki.page", { id: "raw/paper.html" });
    expect(paper.outline).toEqual([
      { level: 1, text: "논문", anchor: "wiki-heading-2" },
      { level: 2, text: "서론", anchor: "s1" },
      { level: 3, text: "방법", anchor: "wiki-heading-5" },
      { level: 2, text: "결론", anchor: "wiki-heading-7" },
    ]);
    expect(paper.htmlPlain).toBe(true);
    expect((await server.run<WikiPageValue>("wiki.page", { id: "wiki/concepts/alpha.html" })).htmlPlain).toBeUndefined();
    write(wiki.vaultRoot, "raw/styled.html", "<html><head><style>p{}</style></head><body><p>x</p></body></html>");
    expect((await server.run<WikiPageValue>("wiki.page", { id: "raw/styled.html" })).htmlPlain).toBeUndefined();
  });

  test("preview — 링크가 가리킨 문서의 제목·경로·요약", async () => {
    const { server, wiki } = await ready();
    const preview = (href: string, from = "wiki/concepts/alpha.html") => server.run<WikiLinkPreview>("wiki.preview", { from, href });
    write(wiki.vaultRoot, "wiki/concepts/gamma.html", "<html><head><title>감마</title><meta name=\"description\" content=\"감마 &amp; 설명\"></head><body><h1>감마</h1><p>본문</p></body></html>");
    write(wiki.vaultRoot, "wiki/concepts/delta.html", `<html><head><title>델타</title></head><body><h1>델타</h1><p>${"가나다 ".repeat(100)}</p></body></html>`);
    write(wiki.vaultRoot, "wiki/notes/eps.md", "---\ntags: [a]\n---\n# 엡실론\n\n```\n코드\n\n코드\n```\n\n- [링크](x.md) 와 **굵게** 와 [[위키|별칭]]\n");
    write(wiki.vaultRoot, "wiki/notes/zeta.md", "---\ndescription: 제타의 요약\n---\n# 제타\n\n본문\n");
    await server.run("wiki.refresh", {});
    expect(await preview(viewHref("wiki/concepts/gamma.html"))).toEqual({ id: "wiki/concepts/gamma.html", title: "감마", summary: "감마 & 설명" });
    const delta = await preview(viewHref("wiki/concepts/delta.html", "절"));
    expect(delta.summary!.startsWith("가나다 가나다")).toBe(true);
    expect(delta.summary!.endsWith("…")).toBe(true);
    expect(delta.summary!.length).toBeLessThanOrEqual(281);
    expect((await preview(viewHref("wiki/notes/eps.md"))).summary).toBe("링크 와 굵게 와 별칭");
    expect((await preview("../notes/zeta.md")).summary).toBe("제타의 요약");
    await expect(preview(viewHref("raw/design/mock.png"))).rejects.toThrow("링크 대상을 찾을 수 없습니다");
    await expect(preview(viewHref("wiki/concepts/missing.html"))).rejects.toThrow("링크 대상을 찾을 수 없습니다");
    await expect(preview("https://example.com")).rejects.toThrow("vault 안의 링크가 아닙니다.");
  });

  test("page — 원본이 적은 제 주소의 절을 가리키는 바깥 링크는 그 절이 문서 안에 있을 때만 문서 안 이동으로 바꾼다", async () => {
    const { server, wiki } = await ready();
    write(wiki.vaultRoot, "raw/guide.html", [
      "<html><head><meta name=\"url\" content=\"https://docs.example.org/guide.html\"/></head><body>",
      "<a href=\"https://docs.example.org/guide.html#column_filters\">제 주소</a>",
      "<a href=\"http://docs.example.org/guide.html/#column_filters\">스킴·빗금</a>",
      "<a href=\"https://docs.example.org#rebuild\">사이트 뿌리</a>",
      "<a href=\"https://docs.example.org/guide.html#nowhere\">없는 절</a>",
      "<a href=\"https://docs.example.org/other.html#column_filters\">다른 쪽</a>",
      "<a href=\"https://example.com#rebuild\">다른 호스트</a>",
      "<h2 id=\"column_filters\">절</h2><a name=\"rebuild\"></a></body></html>",
    ].join(""));
    const html = (await server.run<WikiPageValue>("wiki.page", { id: "raw/guide.html" })).html!;
    expect(html).toContain(`<a href="#column_filters">제 주소</a>`);
    expect(html).toContain(`<a href="#column_filters">스킴·빗금</a>`);
    expect(html).toContain(`<a href="#rebuild">사이트 뿌리</a>`);
    expect(html).toContain(`<a href="https://docs.example.org/guide.html#nowhere">없는 절</a>`);
    expect(html).toContain(`<a href="https://docs.example.org/other.html#column_filters">다른 쪽</a>`);
    expect(html).toContain(`<a href="https://example.com#rebuild">다른 호스트</a>`);
  });

  test("page — 값이 빈 href·src 는 원문 그대로 두고 던지지 않는다", async () => {
    const { server, wiki } = await ready();
    const empty = "<!doctype html><html><head><link rel=\"stylesheet\" href></head><body><a href>빈</a><a href=\"\">빈 따옴표</a><img src></body></html>";
    write(wiki.vaultRoot, "raw/empty.html", empty);
    const page = await server.run<WikiPageValue>("wiki.page", { id: "raw/empty.html" });
    expect(page.html).toBe(empty);
    expect(page.outline).toEqual([]);
  });

  test("search — HTML 문서는 태그를 걷은 글에서 찾는다", async () => {
    const { server } = await ready();
    const hits = await server.run<WikiSearchHitValue[]>("wiki.search", { query: "감자밭" });
    expect(hits.map((hit) => hit.id)).toEqual(["wiki/concepts/beta.html"]);
    expect(hits[0]!.snippet.map((part) => part.text).join("")).not.toContain("<");
    expect(await server.run<WikiSearchHitValue[]>("wiki.search", { query: "stylesheet" })).toEqual([]);
  });

  test("resolveLink — HTML 문서의 링크는 그 문서 기준으로 풀고 프래그먼트를 넘긴다", async () => {
    const { server } = await ready();
    const resolved = await server.run<WikiLinkResolution>("wiki.resolveLink", {
      from: "wiki/concepts/alpha.html", href: viewHref("wiki/concepts/beta.html", "in-hybrid"),
    });
    expect(resolved).toEqual({ kind: "page", id: "wiki/concepts/beta.html", fragment: "in-hybrid" });
  });

  test("page — 글 파일은 원문과 강조할 언어를 준다. UTF-8 이 아니거나 상한을 넘으면 까닭만 준다", async () => {
    const { server, wiki } = await ready();
    write(wiki.vaultRoot, "data/results.json", "{\n  \"score\": 0.5\n}\n");
    const json = await server.run<WikiPageValue>("wiki.page", { id: "data/results.json" });
    expect(json.text).toEqual({ content: "{\n  \"score\": 0.5\n}\n", language: "json" });
    expect(json.title).toBe("results.json");
    expect(json).toMatchObject({ metadata: [], backlinks: [], outgoing: [], broken: [] });
    expect(json.image).toBeUndefined();

    write(wiki.vaultRoot, "raw/latin1.txt", new Uint8Array([0x63, 0x61, 0x66, 0xe9]));
    const latin1 = await server.run<WikiPageValue>("wiki.page", { id: "raw/latin1.txt" });
    expect(latin1.text).toBeUndefined();
    expect(latin1.unreadableReason).toContain("UTF-8");

    write(wiki.vaultRoot, "raw/huge.log", new Uint8Array(WIKI_TEXT_MAX_BYTES + 1).fill(0x61));
    const huge = await server.run<WikiPageValue>("wiki.page", { id: "raw/huge.log" });
    expect(huge.text).toBeUndefined();
    expect(huge.unreadableReason).toContain("너무 커서");

    expect(JSON.stringify(server.last<WikiStateValue>(WIKI_TOPIC).tree)).not.toContain("notes.txt");
  });

  test("page — 인덱스가 아직 못 본 파일도 디스크에 있으면 연다", async () => {
    const { server, wiki } = await ready();
    write(wiki.vaultRoot, "raw/design/fresh.png", PNG);
    const page = await server.run<WikiPageValue>("wiki.page", { id: "raw/design/fresh.png" });
    expect(page.image).toEqual({ src: PNG_SRC });
  });

  test("page — 상한을 넘는 파일·없는 파일·vault 밖은 본문 없이 까닭만 준다", async () => {
    const { server, wiki } = await ready();
    write(wiki.vaultRoot, "raw/design/huge.png", new Uint8Array(WIKI_FILE_MAX_BYTES + 1));
    const huge = await server.run<WikiPageValue>("wiki.page", { id: "raw/design/huge.png" });
    expect(huge.image).toBeUndefined();
    expect(huge.unreadableReason).toContain("너무 커서");
    expect(huge.filePath).toBe(join(wiki.vaultRoot, "raw/design/huge.png"));

    const missing = await server.run<WikiPageValue>("wiki.page", { id: "raw/design/none.png" });
    expect(missing.image).toBeUndefined();
    expect(missing.title).toBe("none.png");

    const outside = temp("inv-outside-");
    write(outside, "secret.png", PNG);
    symlinkSync(outside, join(wiki.vaultRoot, "raw/leak"));
    for (const id of ["../outside.png", "raw/leak/secret.png"]) {
      const page = await server.run<WikiPageValue>("wiki.page", { id });
      expect(page.image).toBeUndefined();
      expect(page.filePath).toBeUndefined();
    }
  });

  test("image — 문서가 건 그림을 그 문서 기준으로 풀어 준다", async () => {
    const { server } = await ready();
    const image = (href: string, from = "wiki/work/alpha/spec.md") =>
      server.run<WikiImageValue>("wiki.image", { from, href });
    const rewritten = rewriteForView("![쪽](spec_imgs/p001 (1).png)", "wiki/work/alpha/spec.md", () => null);
    const href = /\]\((\S+)\)$/.exec(rewritten)![1]!;
    expect(await image(href)).toEqual({ src: PNG_SRC });
    expect(await image("../../../raw/design/mock.png")).toEqual({ src: PNG_SRC });
  });

  test("image — 그림이 아니거나 없거나 vault 밖이면 문구로 던진다", async () => {
    const { server, wiki } = await ready();
    const image = (href: string) => server.run<WikiImageValue>("wiki.image", { from: "wiki/index.md", href });
    await expect(image(viewHref("raw/design/none.png"))).rejects.toThrow("그림을 찾을 수 없습니다: raw/design/none.png");
    await expect(image(viewHref("raw/notes.txt"))).rejects.toThrow("그림 파일이 아닙니다: raw/notes.txt");
    await expect(image(viewHref("wiki/index.md"))).rejects.toThrow("그림 파일이 아닙니다: wiki/index.md");
    await expect(image("https://example.com/a.png")).rejects.toThrow("vault 안의 그림이 아닙니다.");
    const outside = temp("inv-outside-");
    write(outside, "secret.png", PNG);
    symlinkSync(outside, join(wiki.vaultRoot, "raw/leak"));
    await expect(image("#wiki:/../../etc/secret.png")).rejects.toThrow("그림을 찾을 수 없습니다");
    await expect(image(viewHref("raw/leak/secret.png"))).rejects.toThrow("그림을 찾을 수 없습니다");
    write(wiki.vaultRoot, "raw/design/huge.png", new Uint8Array(WIKI_FILE_MAX_BYTES + 1));
    await expect(image(viewHref("raw/design/huge.png"))).rejects.toThrow("너무 커서");
  });

  test("resolveLink — 그릴 수 있는 파일은 기본 앱으로 넘기지 않고 위키 안에서 연다", async () => {
    const { server, wiki } = await ready();
    const resolve = (href: string, from = "wiki/index.md") =>
      server.run<WikiLinkResolution>("wiki.resolveLink", { from, href });
    expect(await resolve(viewHref("raw/design/mock.png"))).toEqual({ kind: "page", id: "raw/design/mock.png" });
    expect(await resolve(viewHref("raw/design/슬라이드 v3.html"))).toEqual({ kind: "page", id: "raw/design/슬라이드 v3.html" });
    expect(await resolve("../raw/design/mock.png")).toEqual({ kind: "page", id: "raw/design/mock.png" });
    expect(await resolve(viewHref("raw/notes.txt"))).toEqual({ kind: "page", id: "raw/notes.txt" });
    expect(await resolve(viewHref("raw/report.pdf"))).toEqual({ kind: "open", path: join(wiki.vaultRoot, "raw/report.pdf") });
    expect(await resolve(viewHref("raw/design/none.png"))).toEqual({ kind: "broken", message: "링크 대상을 찾을 수 없습니다: raw/design/none.png" });
  });
});

describe("rewriteForView", () => {
  const none = () => null;

  test("코드 펜스·인라인 코드·스킴 있는 URL 은 건드리지 않는다", () => {
    const source = "```\n[a](b.md) [[c]] ![그림](img.png)\n```\n`[a](b.md)` `![그림](img.png)` [밖](https://example.com) [[c]]";
    const rewritten = rewriteForView(source, "wiki/page.md", none);
    expect(rewritten).toBe(`\`\`\`\n[a](b.md) [[c]] ![그림](img.png)\n\`\`\`\n\`[a](b.md)\` \`![그림](img.png)\` [밖](https://example.com) [c](${viewHref("c.md")})`);
  });

  test("그림 — 로컬 목적지는 문서 기준으로 풀어 화면용 목적지로 바꾸고, 바깥 주소는 둔다", () => {
    expect(rewriteForView("![그림](img.png)", "wiki/page.md", none)).toBe(`![그림](${viewHref("wiki/img.png")})`);
    expect(rewriteForView("![그림](../raw/a/img.png)", "wiki/page.md", none)).toBe(`![그림](${viewHref("raw/a/img.png")})`);
    expect(rewriteForView("![그림](/raw/img.png)", "wiki/x/page.md", none)).toBe(`![그림](${viewHref("raw/img.png")})`);
    const outside = "![a](https://example.com/a.png) ![b](data:image/png;base64,AAAA) ![c](//cdn.example.com/c.png)";
    expect(rewriteForView(outside, "wiki/page.md", none)).toBe(outside);
    expect(rewriteForView(`![그림](${viewHref("wiki/img.png")})`, "wiki/page.md", none)).toBe(`![그림](${viewHref("wiki/img.png")})`);
  });

  test("그림 — 공백·괄호가 든 파일명도 통째로 목적지다 (추출 도구가 원본 파일명으로 폴더를 만든다)", () => {
    expect(rewriteForView("![image p1-1](펌웨어 개발_4주차 과제_imgs/p001_01.jpg)", "raw/w04/과제.md", none))
      .toBe(`![image p1-1](${viewHref("raw/w04/펌웨어 개발_4주차 과제_imgs/p001_01.jpg")})`);
    expect(rewriteForView("앞 ![chart p12-1](프로젝트 배경및필요성(문제도출)_imgs/p012_01.jpg) 뒤", "raw/w03/슬라이드.md", none))
      .toBe(`앞 ![chart p12-1](${viewHref("raw/w03/프로젝트 배경및필요성(문제도출)_imgs/p012_01.jpg")}) 뒤`);
    expect(viewHref("raw/w03/프로젝트 배경및필요성(문제도출)_imgs/p012_01.jpg")).not.toMatch(/[ ()]/);
  });

  test("그림 — 제목·꺾쇠·인코딩된 목적지", () => {
    expect(rewriteForView('![a](img.png "제목 (1)")', "wiki/page.md", none)).toBe(`![a](${viewHref("wiki/img.png")} "제목 (1)")`);
    expect(rewriteForView("![a](<my img.png>)", "wiki/page.md", none)).toBe(`![a](${viewHref("wiki/my img.png")})`);
    expect(rewriteForView("![a](my%20img.png)", "wiki/page.md", none)).toBe(`![a](${viewHref("wiki/my img.png")})`);
    expect(rewriteForView("![]()", "wiki/page.md", none)).toBe("![]()");
    expect(rewriteForView("![a](img.png", "wiki/page.md", none)).toBe("![a](img.png");
  });

  test("그림 — 터무니없이 긴 대체 글·목적지는 그림으로 읽지 않는다 (닫히지 않은 `![` 마다 줄 끝까지 훑지 않게)", () => {
    const longAlt = `![${"가".repeat(600)}](img.png)`;
    expect(rewriteForView(longAlt, "wiki/page.md", none)).toBe(longAlt);
    const longDestination = `![a](${"b".repeat(1200)}.png)`;
    expect(rewriteForView(longDestination, "wiki/page.md", none)).toBe(longDestination);
    expect(rewriteForView(`![${"가".repeat(400)}](img.png)`, "wiki/page.md", none)).toContain(viewHref("wiki/img.png"));
  });

  test("그림 — 링크로 감싼 그림은 그림과 링크가 각각 풀린다", () => {
    expect(rewriteForView("[![a](img.png)](b.md) [c](d.md)", "wiki/page.md", none))
      .toBe(`[![a](${viewHref("wiki/img.png")})](${viewHref("wiki/b.md")}) [c](${viewHref("wiki/d.md")})`);
    expect(rewriteForView("![그림 [1] [[c]]](img.png)", "wiki/page.md", none)).toBe(`![그림 [1] [[c]]](${viewHref("wiki/img.png")})`);
  });

  test("상대 링크는 문서 기준으로 풀고 제목은 남긴다", () => {
    expect(rewriteForView('[a](../b.md "제목")', "wiki/x/page.md", none)).toBe('[a](#wiki:/wiki/b.md "제목")');
    expect(rewriteForView("[위](#개요)", "wiki/page.md", none)).toBe(`[위](${viewHref("wiki/page.md", "개요")})`);
  });

  test("위키링크 — 별칭·헤딩·표 안의 \\| · 첨부", () => {
    const resolve = (target: string) => (target === "spec" ? "wiki/a/spec.md" : null);
    expect(rewriteForView("[[spec|스펙 문서]]", "p.md", resolve)).toBe(`[스펙 문서](${viewHref("wiki/a/spec.md")})`);
    expect(rewriteForView("[[spec#개요]]", "p.md", resolve)).toBe(`[spec#개요](${viewHref("wiki/a/spec.md", "개요")})`);
    expect(rewriteForView("| [[spec\\|스펙]] |", "p.md", resolve)).toBe(`| [스펙](${viewHref("wiki/a/spec.md")}) |`);
    expect(rewriteForView("![[그림.png]]", "p.md", resolve)).toBe("![[그림.png]]");
  });

  test("목적지의 괄호는 인코딩한다 — 링크 문법이 깨지지 않게", () => {
    expect(viewHref("wiki/a (1).md")).toBe("#wiki:/wiki/a%20%281%29.md");
  });
});

describe("plugins", () => {
  test("스캔 전에는 null, packs/ 가 없으면 빈 배열", async () => {
    const { server } = await make(() => fakeServices());
    expect(server.last<PluginsStateValue>(PLUGINS_TOPIC)).toEqual({ catalog: null, users: [], refreshing: false });
    await server.run("plugins.refresh");
    expect(server.last<PluginsStateValue>(PLUGINS_TOPIC)).toEqual({ catalog: [], users: [], refreshing: false });
    expect(server.all<PluginsStateValue>(PLUGINS_TOPIC).some((state) => state.refreshing)).toBe(true);
  });

  test("전역 묶음 — 팩과 섞지 않고 따로 싣고, 조회·검색은 두 자리를 함께 본다", async () => {
    const home = homeFixture();
    const { server } = await make(() => fakeServices({ packsRoot: packsFixture() }), [], home);
    await server.run("plugins.refresh");
    const state = server.last<PluginsStateValue>(PLUGINS_TOPIC);
    expect(state.catalog!.map((pack) => [pack.id, pack.scope, pack.title])).toEqual([["core", "pack", "core"]]);
    expect(state.users).toHaveLength(1);
    expect(state.users[0]).toMatchObject({
      id: "~/.claude", scope: "user", title: "전역", root: join(home, ".claude"), countsLabel: "에이전트 0 · 스킬 1",
    });
    expect(state.users[0]!.skills.map((skill) => skill.id)).toEqual(["~/.claude/skills/message-create/SKILL.md"]);

    const document = await server.run<PluginDocumentValue>("plugins.document", { id: "~/.claude/skills/message-create/SKILL.md" });
    expect(document.body.trim()).toBe("전역 스킬 본문");
    expect(await server.run<string[]>("plugins.search", { query: "RC 문서" }))
      .toEqual(["core/skills/rc-doc-sync/SKILL.md", "~/.claude/skills/message-create/SKILL.md"]);
  });

  test("전역 묶음은 packs/ 가 없어도 실린다", async () => {
    const { server } = await make(() => fakeServices(), [], homeFixture());
    await server.run("plugins.refresh");
    const state = server.last<PluginsStateValue>(PLUGINS_TOPIC);
    expect(state.catalog).toEqual([]);
    expect(state.users.map((user) => user.skills.map((skill) => skill.name))).toEqual([["message-create"]]);
  });

  test("전역 묶음은 에이전트마다다 — 다른 에이전트의 사용자 범위 폴더도 제 이름으로 따로 선다", async () => {
    const home = homeFixture();
    mkdirSync(join(home, ".agents", "skills", "agy-notes"), { recursive: true });
    writeFileSync(join(home, ".agents", "skills", "agy-notes", "SKILL.md"), "---\nname: agy-notes\ndescription: 노트를 적는다\n---\nagy 스킬 본문\n");
    const { server } = await make(() => fakeServices(), [], home);
    await server.run("plugins.refresh");
    const state = server.last<PluginsStateValue>(PLUGINS_TOPIC);
    expect(state.users.map((user) => [user.id, user.title, user.root])).toEqual([
      ["~/.claude", "전역", join(home, ".claude")], ["~/.agents", "전역 · Antigravity", join(home, ".agents")],
    ]);
    const document = await server.run<PluginDocumentValue>("plugins.document", { id: "~/.agents/skills/agy-notes/SKILL.md" });
    expect(document.body.trim()).toBe("agy 스킬 본문");
  });

  test("카탈로그 — 팩 메타·문서 메타", async () => {
    const packsRoot = packsFixture();
    const { server } = await make(() => fakeServices({ packsRoot }));
    await server.run("plugins.refresh");
    const catalog = server.last<PluginsStateValue>(PLUGINS_TOPIC).catalog!;
    expect(catalog.map((pack) => pack.id)).toEqual(["core"]);
    const pack = catalog[0]!;
    expect(pack).toMatchObject({ version: "1.2.0", description: "사이클 공통 팩", countsLabel: "에이전트 1 · 스킬 1", root: join(packsRoot, "core") });

    const agent = pack.agents[0]!;
    expect(agent).toMatchObject({
      id: "core/agents/spec-analyst.md", kind: "agent", kindLabel: "에이전트", name: "spec-analyst", summary: "스펙을 분석한다",
      chips: ["모델 opus", "최대 턴 12"], unknown: [{ key: "custom", text: "값" }],
    });
    expect(agent.lists).toEqual([{ label: "도구", items: ["Read, Bash"] }]);
    const skill = pack.skills[0]!;
    expect(skill).toMatchObject({ kindLabel: "스킬", summary: "RC 문서를 맞춘다" });
    expect(skill.companions).toEqual([{
      relPath: "references/FORMAT.md", filePath: join(packsRoot, "core/skills/rc-doc-sync/references/FORMAT.md"), sizeLabel: "2KB",
    }]);
  });

  test("document — frontmatter 를 뗀 본문만, 모르는 id·읽지 못한 파일은 던진다", async () => {
    const packsRoot = packsFixture();
    const { server } = await make(() => fakeServices({ packsRoot }));
    await expect(server.run("plugins.document", { id: "core/agents/spec-analyst.md" })).rejects.toThrow("문서를 읽을 수 없습니다.");
    await server.run("plugins.refresh");
    const document = await server.run<PluginDocumentValue>("plugins.document", { id: "core/agents/spec-analyst.md" });
    expect(document.body.trim()).toBe("# 본문\n\n에이전트 본문");
    expect(document.body).not.toContain("maxTurns");
    await expect(server.run("plugins.document", { id: "../../etc/hosts" })).rejects.toThrow("문서를 읽을 수 없습니다.");
    rmSync(join(packsRoot, "core/agents/spec-analyst.md"));
    await expect(server.run("plugins.document", { id: "core/agents/spec-analyst.md" })).rejects.toThrow("문서를 읽을 수 없습니다.");
  });

  test("search — 이름·설명 부분 일치, 2자 미만은 비운다", async () => {
    const { server } = await make(() => fakeServices({ packsRoot: packsFixture() }));
    await server.run("plugins.refresh");
    expect(await server.run<string[]>("plugins.search", { query: "RC" })).toEqual(["core/skills/rc-doc-sync/SKILL.md"]);
    expect(await server.run<string[]>("plugins.search", { query: "스펙을" })).toEqual(["core/agents/spec-analyst.md"]);
    expect(await server.run<string[]>("plugins.search", { query: "s" })).toEqual([]);
  });

  test("스캔 중 packs 경로가 바뀌면 옛 루트의 결과를 얹지 않는다", async () => {
    const firstRoot = packsFixture();
    let current: CoreServices = fakeServices({ packsRoot: firstRoot });
    const { server, host } = await make(() => current);
    const old = server.run("plugins.refresh");
    current = fakeServices({ packsRoot: "/nonexistent/packs" });
    await host.saveSettings(newIntegrationSettings({ soguemRepoPath: "/other" }));
    await old;
    await until(() => !server.last<PluginsStateValue>(PLUGINS_TOPIC).refreshing);
    expect(server.all<PluginsStateValue>(PLUGINS_TOPIC).every((state) => (state.catalog ?? []).length === 0)).toBe(true);
    expect(server.last<PluginsStateValue>(PLUGINS_TOPIC).catalog).toEqual([]);
  });

  test("byteCountLabel", () => {
    expect([0, 999, 1500, 12_345, 1_500_000, 2_000_000, 3_250_000_000].map(byteCountLabel))
      .toEqual(["0바이트", "999바이트", "2KB", "12KB", "1.5MB", "2MB", "3.25GB"]);
  });
});

describe("settings.form", () => {
  test("주제 — 모델·언어 선택지와 녹음 중 여부", async () => {
    let recording = false;
    const meetings = { name: "meetings", isRecording: () => recording } as AppModule;
    const { server, host } = await make(() => fakeServices(), [meetings]);
    const state = server.last<SettingsFormStateValue>(SETTINGS_FORM_TOPIC);
    expect(state.recording).toBe(false);
    expect(state.modelOptions).toEqual([
      { value: "claude:opus", label: "Claude · Opus" }, { value: "claude:sonnet", label: "Claude · Sonnet" },
      { value: "claude:haiku", label: "Claude · Haiku" }, { value: "claude:fable", label: "Claude · Fable" },
    ]);
    expect(state.languageOptions.map((option) => option.value)).toEqual(["ko", "en", "ja"]);
    expect(state.scheduledPromptLeadOptions[0]).toEqual({ value: "0", label: "시작할 때" });
    expect(state.scheduledPromptTrailOptions.map((option) => option.value)).not.toContain("0");
    recording = true;
    await host.reload();
    expect(server.last<SettingsFormStateValue>(SETTINGS_FORM_TOPIC).recording).toBe(true);
  });

  test("미팅 모듈이 없어도 녹음 중이 아닌 것으로 친다", async () => {
    const { server } = await make(() => fakeServices());
    expect(server.last<SettingsFormStateValue>(SETTINGS_FORM_TOPIC).recording).toBe(false);
  });

  test("suggest — 켠 기능이 없으면 아무것도 읽지 않고 빈 후보를 낸다", async () => {
    const { server } = await make(() => fakeServices());
    expect(await server.run<SettingsSuggestValue>("settings.suggest", { modules: ["없는 모듈"] }))
      .toEqual({ skills: [], claudeExecutable: [], agyExecutable: [] });
    await expect(server.run("settings.suggest", {})).rejects.toThrow("잘못된 인자입니다 (settings.suggest)");
  });

  test("설정 저장(재조립) 뒤 위키·팩을 다시 읽는다", async () => {
    let current: CoreServices = fakeServices();
    const { server, host } = await make(() => current);
    current = fakeServices({ wiki: index(vaultFixture()), packsRoot: packsFixture() });
    await host.saveSettings(newIntegrationSettings({ soguemRepoPath: "/next" }));
    await until(() => server.last<WikiStateValue>(WIKI_TOPIC).tree !== null && server.last<PluginsStateValue>(PLUGINS_TOPIC).catalog !== null);
    expect(server.last<WikiStateValue>(WIKI_TOPIC).available).toBe(true);
    expect(server.last<PluginsStateValue>(PLUGINS_TOPIC).catalog!.map((pack) => pack.id)).toEqual(["core"]);
  });
});
