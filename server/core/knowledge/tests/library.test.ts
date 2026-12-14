import { afterEach, describe, expect, test } from "bun:test";
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { AppHost, type HostServer } from "../../host/host.ts";
import type { IntentHandler } from "../../../../shared/protocol/daemon.ts";
import type { BaseServices } from "../../host/services.ts";
import { LocalStore } from "../../data/local-store.ts";
import { KnowledgeIndex } from "../../data/retrieval/knowledge-index.ts";
import { FakeEmbedder } from "../../data/retrieval/embedder.ts";
import { newIntegrationSettings } from "../../../../shared/models/integration-settings.ts";
import { KnowledgeModule } from "../module.ts";
import type { KnowledgeModels } from "../models.ts";
import { libraryChunks, pageAnchor } from "../library.ts";
import type { AppKnowledgeSearch, AppLibraryCollection } from "../../../../tools/src/app/protocol.ts";
import { tempFolders } from "../../../tests/support/temp.ts";

const temp = tempFolders();

class FakeServer implements HostServer {
  intents = new Map<string, IntentHandler>();
  publish(): void {}
  emit(): void {}
  registerIntent(name: string, handler: IntentHandler): void {
    this.intents.set(name, handler);
  }
  call<T>(name: string, args: unknown = {}): Promise<T> {
    return Promise.resolve(this.intents.get(name)!(args) as T);
  }
}

class FakeModels implements KnowledgeModels {
  readonly fake = new FakeEmbedder();
  embedder() { return this.fake; }
  reranker() { return this.fake; }
  close(): void {}
}

const modules: KnowledgeModule[] = [];
afterEach(() => {
  for (const module of modules.splice(0)) module.shutdown();
});

function make(store = LocalStore.temporary(), index = KnowledgeIndex.temporary()) {
  const server = new FakeServer();
  const host = new AppHost({
    server, store,
    assemble: () => ({ packsRoot: "/packs", sources: [], meetingNotices: [] } as unknown as BaseServices),
    defaultSettings: () => newIntegrationSettings(),
  });
  const module = new KnowledgeModule(host, {
    index, models: new FakeModels(), duty: 1, sleep: (ms) => Bun.sleep(Math.min(ms, 1)),
    onBattery: () => false, initialSyncDelayMs: 1_000_000, changeQuietMs: 5,
  });
  host.use(module);
  modules.push(module);
  return { server, module, store, index };
}

const EXTRACTED = [
  "# 선형대수 3장",
  "",
  "> 원본 `ch3.pdf` — 페이지 2개.",
  "",
  "## 페이지 1",
  "",
  "고유값은 행렬이 늘리는 배율이다.",
  "",
  "## 페이지 2",
  "",
  "## 대각화",
  "",
  "대각화는 고유벡터로 기저를 바꾸는 일이다.",
  "![image p2-1](ch3_imgs/p002_01.jpg)",
].join("\n");

describe("library 소스", () => {
  test("쪽 머리를 anchor 로 바꾸고 제목은 첫 # 줄에서 읽는다", () => {
    expect(pageAnchor("페이지 12")).toBe("p12");
    expect(pageAnchor("슬라이드 3")).toBe("p3");
    expect(pageAnchor("Page 7")).toBe("p7");
    expect(pageAnchor("요약")).toBeUndefined();
    const { title, chunks } = libraryChunks(EXTRACTED, "ch3", true);
    expect(title).toBe("선형대수 3장");
    expect(chunks.map((chunk) => [chunk.heading, chunk.anchor])).toEqual([
      ["선형대수 3장", undefined], ["선형대수 3장 > 페이지 1", "p1"], ["선형대수 3장 > 대각화", "p2"],
    ]);
    expect(chunks[2]!.text).toContain("ch3_imgs/p002_01.jpg");
    expect(libraryChunks("그냥 글", "메모", false)).toMatchObject({ title: "메모", chunks: [{ text: "그냥 글" }] });
  });

  test("컬렉션을 등록하면 폴더의 md 를 색인하고 컬렉션 안에서 조각 단위로 찾는다", async () => {
    const { server, module } = make();
    const root = temp();
    writeFileSync(join(root, "ch3.md"), EXTRACTED);
    mkdirSync(join(root, "ch3_imgs"));
    writeFileSync(join(root, "ch3_imgs", "note.md"), "그림 폴더는 건너뛴다");
    writeFileSync(join(root, "notes.txt"), "대각화 연습 문제는 3번부터 푼다");
    const other = temp();
    writeFileSync(join(other, "x.md"), "# 다른 책\n\n## 페이지 1\n\n대각화와 무관한 대각선 이야기");

    const added = await server.call<AppLibraryCollection>("cli:knowledge.library.add", { name: "linear", root, label: "선형대수" });
    expect(added).toMatchObject({ name: "linear", root, label: "선형대수" });
    await server.call("cli:knowledge.library.add", { name: "other", root: other });
    await module.syncNow({ sources: ["library"], wait: true });

    const list = await server.call<AppLibraryCollection[]>("cli:knowledge.library.list", {});
    expect(list.map((entry) => [entry.name, entry.documents])).toEqual([["linear", 2], ["other", 1]]);

    const found = await server.call<AppKnowledgeSearch>("cli:knowledge.search", { query: "대각화", within: "library:linear", k: 5 });
    expect(found.hits.length).toBeGreaterThan(0);
    expect(found.hits.every((hit) => hit.id.startsWith("library:linear/"))).toBe(true);
    const page = found.hits.find((hit) => hit.id === "library:linear/ch3.md")!;
    expect(page).toMatchObject({ source: "library", anchor: "p2", title: "선형대수 3장", location: `${join(root, "ch3.md")}#p2` });

    const one = await server.call<AppKnowledgeSearch>("cli:knowledge.search", { query: "대각화", within: "library:linear/notes.txt" });
    expect(one.hits.map((hit) => hit.id)).toEqual(["library:linear/notes.txt"]);

    const plain = await module.search({ query: "대각화" });
    expect(plain.hits).toEqual([]);
    expect((await module.search({ query: "대각화", sources: ["library"] })).hits.map((hit) => hit.id).sort()).toEqual([
      "library:linear/ch3.md", "library:linear/notes.txt", "library:other/x.md",
    ]);
  });

  test("파일을 지우거나 컬렉션을 빼면 색인에서도 빠지고 등록은 서버를 다시 띄워도 남는다", async () => {
    const store = LocalStore.temporary();
    const index = KnowledgeIndex.temporary();
    const { server, module } = make(store, index);
    const root = temp();
    writeFileSync(join(root, "a.md"), "# 가\n\n적분 정리");
    writeFileSync(join(root, "b.md"), "# 나\n\n미분 정리");
    await server.call("cli:knowledge.library.add", { name: "calc", root });
    await module.syncNow({ sources: ["library"] });
    rmSync(join(root, "b.md"));
    await module.syncNow({ sources: ["library"] });
    expect((await server.call<AppLibraryCollection[]>("cli:knowledge.library.list", {}))[0]!.documents).toBe(1);

    const again = make(store, index);
    expect(again.module.status().sources.map((entry) => entry.name)).toEqual(["library"]);

    expect(await again.server.call("cli:knowledge.library.remove", { name: "calc" })).toEqual({ removed: true });
    expect(again.module.status().sources).toEqual([]);
    expect((await again.module.search({ query: "적분", sources: ["library"] })).hits).toEqual([]);
    expect(await again.server.call("cli:knowledge.library.remove", { name: "calc" })).toEqual({ removed: false });
  });

  test("이름과 폴더를 검사한다", async () => {
    const { server } = make();
    await expect(server.call("cli:knowledge.library.add", { name: "a/b", root: temp() })).rejects.toThrow("컬렉션 이름으로 쓸 수 없습니다");
    await expect(server.call("cli:knowledge.library.add", { name: "a", root: "relative" })).rejects.toThrow("절대 경로");
    await expect(server.call("cli:knowledge.library.add", { name: "a", root: join(temp(), "없음") })).rejects.toThrow("폴더가 없습니다");
  });
});
