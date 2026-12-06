import { temporarySchema } from "../../../core/data/postgres/temporary.ts";
import { describe, expect, test } from "bun:test";
import { mkdirSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { WikiForceLayout, type Vec2 } from "../../../../shared/wiki/force-layout.ts";
import { WikiScope, type WikiGraphEdge } from "../../../../shared/wiki/graph.ts";
import { canGoBack, canGoForward, goBack, goForward, newWikiHistory, openPage } from "../../../../shared/wiki/history.ts";
import * as WikiLink from "../../../../shared/wiki/link.ts";
import { decodeHtmlEntities, htmlMetadata, parseHtmlPage } from "../../../core/data/wiki/html-page.ts";
import { parseDocument, parsePage } from "../../../core/data/wiki/page-parser.ts";
import { WikiStore } from "../../../core/data/wiki/store.ts";
import { WikiIndex } from "../../../core/data/wiki/wiki-index.ts";
import { imageMediaType, textLanguage, wikiDocumentFormat, wikiFileKind } from "../../../../shared/wiki/file-kind.ts";

function makeVault(files: Record<string, string>): string {
  const root = join(tmpdir(), `wiki-test-${crypto.randomUUID()}`);
  for (const [path, content] of Object.entries(files)) {
    const url = join(root, path);
    mkdirSync(dirname(url), { recursive: true });
    writeFileSync(url, content, "utf8");
  }
  return root;
}

const remove = (path: string) => rmSync(path, { recursive: true, force: true });

describe("WikiSlugTests", () => {
  test("koreanHeadingWithRemovedChars", () => {
    expect(WikiLink.slug("디자인 시안 2026-06-25 반팝업 전환 · 연락처 등록 화면")).toBe(
      "디자인-시안-2026-06-25-반팝업-전환--연락처-등록-화면",
    );
  });

  test("lowercasesAndKeepsUnderscore", () => {
    expect(WikiLink.slug("API Spec_v2")).toBe("api-spec_v2");
  });

  test("duplicateHeadingsGetSuffix", () => {
    expect(WikiLink.slugsForHeadings(["개요", "개요", "개요"])).toEqual(["개요", "개요-1", "개요-2"]);
  });
});

describe("WikiHistoryTests", () => {
  test("openClearsForward", () => {
    const nav = newWikiHistory();
    openPage(nav, "a");
    openPage(nav, "b");
    goBack(nav);
    expect(canGoForward(nav)).toBe(true);
    openPage(nav, "c");
    expect(canGoForward(nav)).toBe(false);
    expect(nav.current).toBe("c");
  });

  test("backForwardRoundTrip", () => {
    const nav = newWikiHistory();
    openPage(nav, "a");
    openPage(nav, "b");
    goBack(nav);
    expect(nav.current).toBe("a");
    goForward(nav);
    expect(nav.current).toBe("b");
  });

  test("boundariesAndSamePageNoOp", () => {
    const nav = newWikiHistory();
    expect(!canGoBack(nav) && !canGoForward(nav)).toBe(true);
    goBack(nav);
    goForward(nav);
    expect(nav.current).toBeUndefined();
    openPage(nav, "a");
    openPage(nav, "a");
    expect(canGoBack(nav)).toBe(false);
  });
});

describe("WikiPageParserTests", () => {
  test("extractsTitleHeadingsLinks", () => {
    const text = [
      "# 제목",
      "",
      "## 섹션 하나",
      "",
      "[노트](../notes/a.md) [중복](../notes/a.md) [외부](https://x.y)",
      "[비문서](../raw/img.png) [탈출](../../../etc/x.md) [HTML](../pages/b.html)",
    ].join("\n");
    const result = parsePage(text, "wiki/specs/spec.md");
    expect(result.title).toBe("제목");
    expect(result.headings).toEqual(["제목", "섹션 하나"]);
    expect(result.links).toEqual(["wiki/notes/a.md", "wiki/pages/b.html"]);
  });

  test("ignoresFencedContent", () => {
    const text = ["```", "# 가짜 제목", "[가짜](a.md)", "```", "# 진짜"].join("\n");
    const result = parsePage(text, "wiki/x.md");
    expect(result.title).toBe("진짜");
    expect(result.links.length).toBe(0);
  });
});

describe("HtmlPageParserTests", () => {
  const page = [
    "<!doctype html><html><head><meta charset=\"utf-8\"><title>하이브리드 &amp; 검색</title>",
    "<meta name=\"description\" content=\"설명 &lt;짧게&gt;\"><meta name=\"kb:type\" content=\"concept\"><meta name=\"viewport\" content=\"w\">",
    "<link rel=\"stylesheet\" href=\"../kb.css\"><style>p { color: red }</style></head>",
    "<body><article><h1>하이브리드</h1><p>강<b>조</b>된 글 <a href=\"bm25.html#in-hybrid\" rel=\"uses\">BM25</a> <a href=\"bm25.html\">다시</a></p>",
    "<p>둘째 문단 &middot; 끝</p><h2>왜 <code>합치나</code></h2>",
    "<script>var s = \"<p>숨은 글</p>\";</script>",
    "<a href=\"../../raw/x/x.md\">원본</a> <a href=\"../../raw/x/x.webp\">그림</a> <a href=\"https://example.com/a.html\">밖</a>",
    "<a href=\"../../../etc/x.html\">탈출</a> <a href=\"a%20b.html?q=1&amp;r=2\">공백</a> <a href=\"#절\">절</a>",
    "</article></body></html>",
  ].join("\n");

  test("제목·제목들·문서 링크를 뽑는다 — 링크는 vault 상대 경로, 중복·바깥·탈출·문서 아닌 것은 뺀다", () => {
    const result = parseHtmlPage(page, "wiki/concepts/hybrid.html");
    expect(result.title).toBe("하이브리드 & 검색");
    expect(result.headings).toEqual(["하이브리드", "왜 합치나"]);
    expect(result.links).toEqual(["wiki/concepts/bm25.html", "raw/x/x.md", "wiki/concepts/a b.html"]);
    expect(result.wikilinks).toEqual([]);
  });

  test("본문은 태그·스크립트·스타일·제목 요소를 걷은 글이다 — 블록 사이는 줄을 바꾸고 인라인 요소는 붙인다", () => {
    const { body } = parseHtmlPage(page, "wiki/concepts/hybrid.html");
    expect(body).toContain("강조된 글 BM25 다시");
    expect(body).toContain("둘째 문단 · 끝\n왜 합치나");
    expect(body).not.toContain("숨은 글");
    expect(body).not.toContain("color");
    expect(body).not.toContain("하이브리드 & 검색");
    expect(body.startsWith("하이브리드\n강조된 글")).toBe(true);
  });

  test("`<title>` 이 없으면 첫 `<h1>`, 둘 다 없으면 제목이 없다(인덱스가 파일명으로 채운다)", () => {
    expect(parseHtmlPage("<h2>둘</h2><h1>첫 <i>H1</i></h1><h1>둘째</h1>", "a.html").title).toBe("첫 H1");
    expect(parseHtmlPage("<p>글뿐</p>", "a.html").title).toBeUndefined();
    expect(parseHtmlPage("<title>  </title><h1>대신</h1>", "a.html").title).toBe("대신");
  });

  test("머리의 meta 가 속성이다 — 등장 순서, 화면 표시용 힌트는 뺀다", () => {
    expect(htmlMetadata(page)).toEqual([
      { key: "description", values: ["설명 <짧게>"] },
      { key: "kb:type", values: ["concept"] },
    ]);
  });

  test("엔티티는 한 번만 푼다 — 숫자·16진·이름, 모르는 이름은 그대로", () => {
    expect(decodeHtmlEntities("&lt;a&gt; &amp;lt; &#44032;&#xAC00; &nbsp;|&unknown; & 그냥")).toBe("<a> &lt; 가가 \u00a0|&unknown; & 그냥");
  });

  test("parseDocument — 확장자로 형식을 가른다", () => {
    expect(parseDocument("# 마크다운", "a.md")).toMatchObject({ title: "마크다운", body: "# 마크다운" });
    expect(parseDocument("<title>HTML</title><p>글</p>", "a.HTML")).toMatchObject({ title: "HTML", body: "글" });
  });
});

describe("WikiIndexTests", () => {
  test("HTML 문서도 인덱스·백링크·그래프·검색에 든다 — 마크다운이 HTML 을 걸어도 링크다", () => {
    const root = makeVault({
      "wiki/a.html": "<title>문서 A</title><p>가나다 <a href=\"b.html\">B</a> <a href=\"c.md\">C</a></p>",
      "wiki/b.html": "<h1>문서 B</h1><p>라마바</p>",
      "wiki/c.md": "# 문서 C\n\n[A](a.html)",
    });
    try {
      const index = new WikiIndex(root, null);
      expect(index.refresh().added).toBe(3);
      expect(index.page("wiki/a.html")?.title).toBe("문서 A");
      expect(index.backlinks("wiki/b.html").map((page) => page.id)).toEqual(["wiki/a.html"]);
      expect(index.backlinks("wiki/a.html").map((page) => page.id)).toEqual(["wiki/c.md"]);
      const graph = index.graph(WikiScope.root);
      expect(graph.nodes.map((node) => node.id)).toEqual(["wiki/a.html", "wiki/b.html", "wiki/c.md"]);
      expect(graph.edges.length).toBe(2);
      expect(graph.edges.some((edge) => edge.mutual === true)).toBe(true);
      const hits = index.search("라마바");
      expect(hits.map((hit) => hit.id)).toEqual(["wiki/b.html"]);
      expect(hits[0]!.snippet).not.toContain("<");
    } finally {
      remove(root);
    }
  });

  test("indexesVaultWithTitleFallback", () => {
    const root = makeVault({
      "wiki/a.md": "# 문서 A\n[b로](b.md)",
      "wiki/b.md": "본문뿐 제목 없음",
      "wiki/specs/c.md": "# C",
      "raw/skip.txt": "md 아님",
    });
    try {
      const index = new WikiIndex(root, null);
      const delta = index.refresh();
      expect(delta.added === 3 && delta.updated === 0 && delta.removed === 0).toBe(true);
      expect(index.page("wiki/a.md")?.title).toBe("문서 A");
      expect(index.page("wiki/b.md")?.title).toBe("b");
      const tree = index.tree();
      expect(tree.folders.map((folder) => folder.name)).toEqual(["wiki"]);
    } finally {
      remove(root);
    }
  });

  test("hiddenDirectoriesExcluded", () => {
    const root = makeVault({
      "wiki/a.md": "# A",
      ".obsidian/workspace.md": "# 숨김",
    });
    try {
      const index = new WikiIndex(root, null);
      index.refresh();
      expect(index.pageCount()).toBe(1);
    } finally {
      remove(root);
    }
  });

  test("incrementalRefreshParsesOnlyChanges", () => {
    const root = makeVault({ "wiki/a.md": "# A", "wiki/b.md": "# B" });
    try {
      const index = new WikiIndex(root, null);
      index.refresh();
      const idle = index.refresh();
      expect(idle.isEmpty).toBe(true);
      writeFileSync(join(root, "wiki/a.md"), "# A 수정됨 — 내용 길이도 다르다", "utf8");
      const delta = index.refresh();
      expect(delta.added === 0 && delta.updated === 1 && delta.removed === 0).toBe(true);
      expect(index.page("wiki/a.md")?.title).toBe("A 수정됨 — 내용 길이도 다르다");
    } finally {
      remove(root);
    }
  });

  test("removalUpdatesBacklinks", () => {
    const root = makeVault({
      "wiki/a.md": "# A\n[b](b.md)",
      "wiki/b.md": "# B",
    });
    try {
      const index = new WikiIndex(root, null);
      index.refresh();
      expect(index.backlinks("wiki/b.md").map((page) => page.id)).toEqual(["wiki/a.md"]);
      remove(join(root, "wiki/a.md"));
      const delta = index.refresh();
      expect(delta.removed).toBe(1);
      expect(index.backlinks("wiki/b.md").length).toBe(0);
    } finally {
      remove(root);
    }
  });

  test("coldStartLoadsFromCache", () => {
    const root = makeVault({ "wiki/a.md": "# A", "wiki/b.md": "# B" });
    const cache = (() => { const { connection, schema } = temporarySchema("wiki"); return { connection, schema }; })();
    try {
      {
        const first = new WikiIndex(root, cache);
        first.refresh();
        first.close();
      }
      const second = new WikiIndex(root, cache);
      expect(second.pageCount()).toBe(2);
      const idle = second.refresh();
      expect(idle.isEmpty).toBe(true);
      second.close();
    } finally {
      remove(root);
    }
  });

  test("contentReadAndEscapeGuard", () => {
    const root = makeVault({ "wiki/a.md": "# A\n본문" });
    try {
      const index = new WikiIndex(root, null);
      index.refresh();
      expect(index.content("wiki/a.md")).toContain("본문");
      expect(() => index.content("../etc/passwd")).toThrow();
    } finally {
      remove(root);
    }
  });

  test("resolveExistingWithLowercaseFallback", () => {
    const root = makeVault({ "wiki/Note.md": "# 노트" });
    try {
      const index = new WikiIndex(root, null);
      index.refresh();
      expect(index.resolveExisting("wiki/Note.md")).toBe("wiki/Note.md");
      expect(index.resolveExisting("wiki/note.md")).toBe("wiki/Note.md");
      expect(index.resolveExisting("wiki/없음.md")).toBeNull();
    } finally {
      remove(root);
    }
  });
});

describe("WikiVaultDocumentResolveTests", () => {
  function makeIndex(): { root: string; index: WikiIndex } {
    const root = makeVault({ "wiki/specs/foo/spec.md": "# Foo 스펙" });
    const index = new WikiIndex(root, null);
    index.refresh();
    return { root, index };
  }

  test("resolvesAbsolutePathInsideVault", () => {
    const { root, index } = makeIndex();
    try {
      const abs = join(root, "wiki/specs/foo/spec.md");
      expect(index.resolveVaultDocument(abs)).toBe("wiki/specs/foo/spec.md");
    } finally {
      remove(root);
    }
  });

  test("resolvesVaultRelativeAndDocsRootRelative", () => {
    const { root, index } = makeIndex();
    try {
      expect(index.resolveVaultDocument("wiki/specs/foo/spec.md")).toBe("wiki/specs/foo/spec.md");
      expect(index.resolveVaultDocument("specs/foo/spec.md")).toBe("wiki/specs/foo/spec.md");
      expect(index.resolveVaultDocument("./specs/foo/spec.md\n")).toBe("wiki/specs/foo/spec.md");
    } finally {
      remove(root);
    }
  });

  test("resolvesPathFollowedByBodyAndBulletList", () => {
    const { root, index } = makeIndex();
    try {
      const abs = join(root, "wiki/specs/foo/spec.md");
      expect(index.resolveVaultDocument(`${abs}\n\n요구사항 7건 요약`)).toBe("wiki/specs/foo/spec.md");
      expect(index.resolveVaultDocument(`리포트 2건:\n- ${abs}\n- 그 외 메모`)).toBe("wiki/specs/foo/spec.md");
      expect(index.resolveVaultDocument("계획: specs/foo/spec.md 참고\n본문")).toBeNull();
    } finally {
      remove(root);
    }
  });

  test("rejectsBodyTextAndOutsidePaths", () => {
    const { root, index } = makeIndex();
    try {
      expect(index.resolveVaultDocument("# 스펙 본문\n\n여러 줄 마크다운")).toBeNull();
      expect(index.resolveVaultDocument("/etc/passwd")).toBeNull();
      expect(index.resolveVaultDocument("/tmp/other/spec.md")).toBeNull();
      expect(index.resolveVaultDocument("specs/foo/spec.txt")).toBeNull();
      expect(index.resolveVaultDocument("")).toBeNull();
      expect(index.resolveVaultDocument("specs/없는문서/spec.md")).toBeNull();
    } finally {
      remove(root);
    }
  });

  test("refreshesForFreshlyWrittenDocument", () => {
    const { root, index } = makeIndex();
    try {
      const fresh = join(root, "wiki/plans/bar/plan.md");
      mkdirSync(dirname(fresh), { recursive: true });
      writeFileSync(fresh, "# Bar 계획", "utf8");
      expect(index.resolveVaultDocument("plans/bar/plan.md")).toBe("wiki/plans/bar/plan.md");
    } finally {
      remove(root);
    }
  });
});

describe("WikiAncestorDirectoriesTests", () => {
  test("expandsAllAncestors", () => {
    expect(WikiLink.ancestorDirectories("wiki/specs/foo/spec.md")).toEqual(["wiki", "wiki/specs", "wiki/specs/foo"]);
    expect(WikiLink.ancestorDirectories("wiki/index.md")).toEqual(["wiki"]);
    expect(WikiLink.ancestorDirectories("index.md")).toEqual([]);
  });
});

describe("WikiSearchTests", () => {
  function makeIndex(): { index: WikiIndex; root: string } {
    const root = makeVault({
      "wiki/title-hit.md": "# 파이프라인 개요\n다른 내용",
      "wiki/body-hit.md": "# 다른 제목\n본문에 파이프라인 언급 한 번",
      "wiki/unrelated.md": "# 무관\n전혀 다른 이야기",
    });
    const index = new WikiIndex(root, null);
    index.refresh();
    return { index, root };
  }

  test("titleRanksAboveBody", () => {
    const { index, root } = makeIndex();
    try {
      const hits = index.search("파이프라인");
      expect(hits.length).toBe(2);
      expect(hits[0]?.id).toBe("wiki/title-hit.md");
      expect(hits.every((hit) => hit.snippet.length > 0)).toBe(true);
    } finally {
      remove(root);
    }
  });

  test("koreanPrefixMatch", () => {
    const { index, root } = makeIndex();
    try {
      const hits = index.search("파이프");
      expect(hits.length).toBeGreaterThan(0);
    } finally {
      remove(root);
    }
  });

  test("limitRespected", () => {
    const { index, root } = makeIndex();
    try {
      expect(index.search("파이프라인", 1).length).toBe(1);
    } finally {
      remove(root);
    }
  });

  test("operatorCharactersAreSanitized", () => {
    const { index, root } = makeIndex();
    try {
      for (const query of ['"파이프', "파이프*", "-파이프", "(파이프:", "* - ("]) {
        index.search(query);
      }
      expect(true).toBe(true);
    } finally {
      remove(root);
    }
  });

});

describe("WikiGraphTests", () => {
  test("snapshotFiltersBrokenAndSelfLinksAndDedupes", () => {
    const root = makeVault({
      "wiki/a.md": "# A\n[b](b.md) [또 b](./b.md) [나](a.md) [없음](missing.md)",
      "wiki/b.md": "# B\n[a](a.md)",
      "wiki/c.md": "# C\n링크 없는 고아 문서",
    });
    try {
      const index = new WikiIndex(root, null);
      index.refresh();
      const graph = index.graph();

      expect(graph.nodes.map((node) => node.id)).toEqual(["wiki/a.md", "wiki/b.md", "wiki/c.md"]);
      expect(graph.edges).toEqual([{ source: 0, target: 1, mutual: true }]);
      expect(graph.nodes.map((node) => node.degree)).toEqual([1, 1, 0]);
    } finally {
      remove(root);
    }
  });

  test("한쪽만 건 링크는 방향을 남긴다 — source 가 건 쪽이다", () => {
    const root = makeVault({ "wiki/a.md": "# A", "wiki/b.md": "# B\n[a](a.md)", "wiki/c.md": "# C\n[b](b.md) [a](a.md)" });
    try {
      const index = new WikiIndex(root, null);
      index.refresh();
      expect(index.graph().edges).toEqual([{ source: 1, target: 0 }, { source: 2, target: 0 }, { source: 2, target: 1 }]);
    } finally {
      remove(root);
    }
  });

  test("고립 노드를 빼면 링크가 하나도 없는 문서가 사라지고 인덱스가 다시 매겨진다", () => {
    const root = makeVault({ "wiki/a.md": "# A\n링크 없음", "wiki/b.md": "# B\n[c](c.md)", "wiki/c.md": "# C" });
    try {
      const index = new WikiIndex(root, null);
      index.refresh();
      const graph = index.graph(undefined, true, { includeOrphans: false });
      expect(graph.nodes.map((node) => node.id)).toEqual(["wiki/b.md", "wiki/c.md"]);
      expect(graph.edges).toEqual([{ source: 0, target: 1 }]);
    } finally {
      remove(root);
    }
  });

  test("검색 필터 — 고른 문서만 실노드가 되고, 그 문서가 건 미해소 대상은 남고, 걸러진 문서로 가는 링크는 사라진다", () => {
    const root = makeVault({ "wiki/a.md": "# A\n[b](b.md) [[유령]]", "wiki/b.md": "# B\n[c](c.md)", "wiki/c.md": "# C" });
    try {
      const index = new WikiIndex(root, null);
      index.refresh();
      const graph = index.graph(undefined, true, { only: new Set(["wiki/a.md", "wiki/c.md"]) });
      expect(graph.nodes.map((node) => node.id)).toEqual(["wiki/a.md", "wiki/c.md", "?유령"]);
      expect(graph.edges).toEqual([{ source: 0, target: 2 }]);
      const linked = index.graph(undefined, true, { only: new Set(["wiki/a.md", "wiki/c.md"]), includeOrphans: false });
      expect(linked.nodes.map((node) => node.id)).toEqual(["wiki/a.md", "?유령"]);
    } finally {
      remove(root);
    }
  });
});

describe("WikiForceLayoutTests", () => {
  const makeEdges = (pairs: [number, number][]): WikiGraphEdge[] => pairs.map(([source, target]) => ({ source, target }));

  const distance = (a: Vec2, b: Vec2): number => {
    const dx = a.x - b.x;
    const dy = a.y - b.y;
    return Math.sqrt(dx * dx + dy * dy);
  };

  const settle = (layout: WikiForceLayout): Vec2[] => {
    while (layout.tick()) {}
    return layout.positions;
  };

  test("linkedPairSettlesNearLinkDistance", () => {
    const positions = settle(new WikiForceLayout(2, makeEdges([[0, 1]])));
    const length = distance(positions[0]!, positions[1]!);
    expect(length).toBeGreaterThan(200);
    expect(length).toBeLessThan(300);
  });

  test("링크 거리를 줄이면 링크가 짧아지고 반발을 키우면 늘어난다", () => {
    const base = { centerStrength: 0.1, repelStrength: 1000, linkStrength: 1, linkDistance: 250 };
    const length = (forces: typeof base, edges: WikiGraphEdge[] = makeEdges([[0, 1]])): number => {
      const positions = settle(new WikiForceLayout(2, edges, { forces }));
      return distance(positions[0]!, positions[1]!);
    };
    expect(length({ ...base, linkDistance: 150 })).toBeLessThan(length(base) - 50);
    expect(length({ ...base, repelStrength: 8000 })).toBeGreaterThan(250);
    expect(length(base, [{ source: 0, target: 1, mutual: true }])).toBeCloseTo(length(base), 0);
  });

  test("collisionKeepsNodesApart", () => {
    const pairs: [number, number][] = [];
    for (let i = 0; i < 12; i++) {
      for (let j = i + 1; j < 12; j++) pairs.push([i, j]);
    }
    const positions = settle(new WikiForceLayout(12, makeEdges(pairs), { forces: { centerStrength: 1, repelStrength: 1, linkStrength: 1, linkDistance: 30 } }));
    let closest = Infinity;
    for (let i = 0; i < 12; i++) {
      for (let j = i + 1; j < 12; j++) closest = Math.min(closest, distance(positions[i]!, positions[j]!));
    }
    expect(closest).toBeGreaterThan(90);
  });

  test("sameInputProducesIdenticalPositions", () => {
    const edges = makeEdges([[0, 1], [1, 2], [2, 3], [4, 5]]);
    const first = new WikiForceLayout(8, edges);
    const second = new WikiForceLayout(8, edges);
    expect(first.positions).toEqual(second.positions);
    for (let i = 0; i < 120; i++) {
      first.tick();
      second.tick();
    }
    expect(first.positions).toEqual(second.positions);
  });

  test("settlesWithinBudgetAndStaysFinite", () => {
    const layout = new WikiForceLayout(5, makeEdges([[0, 1], [1, 2]]));
    let ticks = 0;
    while (layout.tick()) {
      ticks += 1;
      if (ticks > 400) break;
    }
    expect(layout.isSettled).toBe(true);
    expect(ticks).toBeLessThanOrEqual(400);
    expect(layout.positions.every((p) => Number.isFinite(p.x) && Number.isFinite(p.y))).toBe(true);
  });

  test("fixedNodeDoesNotMove", () => {
    const layout = new WikiForceLayout(4, makeEdges([[0, 1]]));
    layout.fix(0, { x: 120, y: -40 });
    expect(layout.positions[0]).toEqual({ x: 120, y: -40 });
    for (let i = 0; i < 100; i++) layout.tick();
    expect(layout.positions[0]).toEqual({ x: 120, y: -40 });
    layout.unfix(0);
    layout.reheat();
    layout.tick();
    expect(layout.positions[0]).not.toEqual({ x: 120, y: -40 });
  });

  test("alphaTargetKeepsSimulationWarm", () => {
    const layout = new WikiForceLayout(3, makeEdges([[0, 1]]));
    layout.alphaTarget = 0.3;
    for (let i = 0; i < 1000; i++) expect(layout.tick()).toBe(true);
    expect(layout.alpha).toBeCloseTo(0.3, 2);
    layout.alphaTarget = 0;
    settle(layout);
    expect(layout.isSettled).toBe(true);
  });

  test("carriedPositionsSurviveAndNewNodesSeedNearNeighbours", () => {
    const anchor = { x: 5000, y: -3000 };
    const layout = new WikiForceLayout(3, makeEdges([[0, 1]]), { positions: [anchor, undefined, undefined], alpha: 0.3 });
    const [kept, linked, loose] = layout.positions;
    expect(kept).toEqual(anchor);
    const box = Math.sqrt(3600 * 2);
    expect(Math.abs(linked!.x - anchor.x)).toBeLessThanOrEqual(box / 2);
    expect(Math.abs(linked!.y - anchor.y)).toBeLessThanOrEqual(box / 2);
    expect(Math.hypot(loose!.x, loose!.y)).toBeGreaterThanOrEqual(Math.hypot(anchor.x, anchor.y));
    expect(layout.alpha).toBe(0.3);
  });
});

describe("WikiWikilinkTests", () => {
  test("extractsTargetsAndSkipsCode", () => {
    const text = [
      "# 제목",
      "[[a]] 와 ![[b]] 는 링크, `[[c]]` 는 코드",
      "```",
      "[[d]]",
      "```",
      "[[e|별명]] [[f#헤딩]] [[g^블록]] [[h.png]] [[i.md]]",
    ].join("\n");
    const result = parsePage(text, "wiki/x.md");
    expect(result.wikilinks).toEqual(["a", "b", "e", "f", "g", "i"]);
  });

  test("keepsPathShapeForLadder", () => {
    expect(WikiLink.wikilinkTarget("insights/foo")).toBe("insights/foo");
    expect(WikiLink.wikilinkTarget("insights/foo.md")).toBe("insights/foo");
    expect(WikiLink.wikilinkTarget("  spec  ")).toBe("spec");
    expect(WikiLink.wikilinkTarget("diagram.pdf")).toBeNull();
    expect(WikiLink.wikilinkTarget("")).toBeNull();
    expect(WikiLink.stemKey("insights/Foo")).toBe("foo");
  });

  test("siblingWinsOverLexicographicallySmallerStranger", () => {
    const root = makeVault({
      "wiki/work/a/spec.md": "# A 스펙",
      "wiki/work/x/spec.md": "# X 스펙",
      "wiki/work/x/plan.md": "# X 계획\n[[spec]]",
    });
    try {
      const index = new WikiIndex(root, null);
      index.refresh();
      expect(index.backlinks("wiki/work/x/spec.md").map((page) => page.id)).toEqual(["wiki/work/x/plan.md"]);
      expect(index.backlinks("wiki/work/a/spec.md").length).toBe(0);
    } finally {
      remove(root);
    }
  });

  test("nearestCandidateWinsWhenNoSibling", () => {
    const root = makeVault({
      "wiki/work/a/spec.md": "# 가까운 스펙",
      "wiki/other/b/spec.md": "# 먼 스펙",
      "wiki/work/x/note.md": "# 노트\n[[spec]]",
    });
    try {
      const index = new WikiIndex(root, null);
      index.refresh();
      expect(index.backlinks("wiki/work/a/spec.md").map((page) => page.id)).toEqual(["wiki/work/x/note.md"]);
      expect(index.backlinks("wiki/other/b/spec.md").length).toBe(0);
    } finally {
      remove(root);
    }
  });

  test("exactPathAndExtensionForms", () => {
    const root = makeVault({
      "wiki/notes/deep.md": "# 깊은 노트",
      "wiki/x.md": "# X\n[[wiki/notes/deep]] [[wiki/notes/deep.md]]",
    });
    try {
      const index = new WikiIndex(root, null);
      index.refresh();
      expect(index.backlinks("wiki/notes/deep.md").map((page) => page.id)).toEqual(["wiki/x.md"]);
    } finally {
      remove(root);
    }
  });

  test("resolvesDecomposedKoreanTarget", () => {
    const decomposed = "한글".normalize("NFD");
    expect(decomposed).not.toBe("한글");
    const root = makeVault({
      "wiki/한글.md": "# 한글 문서",
      "wiki/b.md": `# B\n[[${decomposed}]]`,
    });
    try {
      const index = new WikiIndex(root, null);
      index.refresh();
      expect(index.backlinks("wiki/한글.md").map((page) => page.id)).toEqual(["wiki/b.md"]);
    } finally {
      remove(root);
    }
  });

  test("sameVaultProducesIdenticalGraph", () => {
    const root = makeVault({
      "wiki/a.md": "# A\n[[b]] [[c]]",
      "wiki/b.md": "# B\n[[c]]",
      "wiki/c.md": "# C",
    });
    try {
      const first = new WikiIndex(root, null);
      const second = new WikiIndex(root, null);
      first.refresh();
      second.refresh();
      const a = first.graph(WikiScope.root);
      const b = second.graph(WikiScope.root);
      expect(a.nodes).toEqual(b.nodes);
      expect(a.edges).toEqual(b.edges);
      expect(a.edges.length).toBe(3);
    } finally {
      remove(root);
    }
  });
});

describe("WikiGraphScopeTests", () => {
  const makeScopedVault = (): string =>
    makeVault({
      "wiki/a.md": "# A\n[[유령]] [원본](../raw/x.md) [b](b.md)",
      "wiki/b.md": "# B",
      "raw/x.md": "# 원본 수집물",
    });

  test("outsideScopeAndMissingBecomeUnresolvedNodes", () => {
    const root = makeScopedVault();
    try {
      const index = new WikiIndex(root, null);
      index.refresh();
      const graph = index.graph(WikiScope.root);

      expect(graph.nodes.map((node) => node.id)).toEqual(["wiki/a.md", "wiki/b.md", "?유령", "raw/x.md"]);
      expect(graph.nodes.map((node) => node.kind)).toEqual(["page", "page", "unresolved", "unresolved"]);
      expect(graph.nodes.at(-1)?.title).toBe("원본 수집물");
      expect(graph.edges.length).toBe(3);
    } finally {
      remove(root);
    }
  });

  test("excludingUnresolvedLeavesOnlyInScopeRelations", () => {
    const root = makeScopedVault();
    try {
      const index = new WikiIndex(root, null);
      index.refresh();
      const graph = index.graph(WikiScope.root, false);
      expect(graph.nodes.map((node) => node.id)).toEqual(["wiki/a.md", "wiki/b.md"]);
      expect(graph.edges).toEqual([{ source: 0, target: 1 }]);
    } finally {
      remove(root);
    }
  });

  test("unscopedGraphStillSeesWholeVault", () => {
    const root = makeScopedVault();
    try {
      const index = new WikiIndex(root, null);
      index.refresh();
      const graph = index.graph();
      expect(graph.nodes.filter((node) => node.kind === "page").map((node) => node.id)).toEqual([
        "raw/x.md", "wiki/a.md", "wiki/b.md",
      ]);
    } finally {
      remove(root);
    }
  });
});

describe("WikiStoreMigrationTests", () => {
  test("schemaBumpDropsCachedRows", () => {
    const { connection, schema } = temporarySchema("wiki");
    {
      const store = new WikiStore(connection, "default", schema);
      store.upsert({ path: "wiki/a.md", mtime: 1, size: 2, title: "A", links: [], wikilinks: ["b"] }, "", "본문");
      expect(store.loadAll().length).toBe(1);
      expect(store.loadAll()[0]?.wikilinks).toEqual(["b"]);
      store.close();
    }
    connection.execute(`UPDATE ${schema}.meta SET version = 1`);

    const reopened = new WikiStore(connection, "default", schema);
    expect(reopened.loadAll().length).toBe(0);
    reopened.close();
  });
});

describe("WikiIndex.refreshYielding", () => {
  const manyPages = (count: number): Record<string, string> => {
    const files: Record<string, string> = {};
    for (let i = 0; i < count; i += 1) {
      files[`wiki/p${i}.md`] = `# 문서 ${i}\n[다음](p${(i + 1) % count}.md) [[p${(i + 2) % count}]] 낱말${i}`;
    }
    return files;
  };

  const afterFirstSlice = () => new Promise<void>((resolve) => { setTimeout(resolve, 0); });

  const snapshot = (index: WikiIndex) => ({
    count: index.pageCount(),
    tree: index.tree(),
    backlinks: index.backlinks("wiki/p0.md").map((page) => page.id),
    graph: index.graph(),
    hits: index.search("낱말7").map((hit) => hit.id),
  });

  test("동기 refresh 와 같은 델타·같은 상태를 낸다", async () => {
    const root = makeVault(manyPages(40));
    try {
      const whole = new WikiIndex(root, null);
      const sliced = new WikiIndex(root, null);
      const expected = whole.refresh();
      const delta = await sliced.refreshYielding({ sliceSize: 7 });
      expect(delta).toEqual(expected);
      expect(delta.added).toBe(40);
      expect(snapshot(sliced)).toEqual(snapshot(whole));

      writeFileSync(join(root, "wiki/p3.md"), "# 고친 문서\n길이가 달라졌다");
      rmSync(join(root, "wiki/p5.md"));
      const expectedDelta = whole.refresh();
      expect(await sliced.refreshYielding({ sliceSize: 7 })).toEqual(expectedDelta);
      expect(expectedDelta).toEqual({ added: 0, updated: 1, removed: 1, files: 0, isEmpty: false });
      expect(snapshot(sliced)).toEqual(snapshot(whole));
      expect((await sliced.refreshYielding()).isEmpty).toBe(true);
    } finally {
      remove(root);
    }
  });

  test("여러 장을 읽는 동안 줄 서 있던 다른 일이 먼저 돈다", async () => {
    const root = makeVault(manyPages(40));
    try {
      const index = new WikiIndex(root, null);
      const order: string[] = [];
      setTimeout(() => {
        order.push(`끼어든 일(문서 ${index.pageCount()}장)`);
      }, 0);
      const refreshing = index.refreshYielding({ sliceSize: 4 }).then((delta) => { order.push(`갱신 끝(${delta.added}장)`); });
      await refreshing;
      expect(order).toEqual(["끼어든 일(문서 0장)", "갱신 끝(40장)"]);
      expect(index.pageCount()).toBe(40);
    } finally {
      remove(root);
    }
  });

  test("겹친 호출은 합류하지 않고 차례로 새로 스캔한다 — 도중에 쓰인 문서를 놓치지 않는다", async () => {
    const root = makeVault(manyPages(12));
    try {
      const index = new WikiIndex(root, null);
      const first = index.refreshYielding({ sliceSize: 3 });
      await afterFirstSlice();
      writeFileSync(join(root, "wiki/late.md"), "# 늦게 온 문서");
      const second = index.refreshYielding({ sliceSize: 3 });
      expect((await first).added).toBe(12);
      expect(await second).toEqual({ added: 1, updated: 0, removed: 0, files: 0, isEmpty: false });
      expect(index.page("wiki/late.md")?.title).toBe("늦게 온 문서");
    } finally {
      remove(root);
    }
  });

  test("도중에 동기 refresh 가 끼어들어도 그새 생긴 문서를 지우지 않는다", async () => {
    const root = makeVault(manyPages(12));
    try {
      const index = new WikiIndex(root, null);
      const sliced = index.refreshYielding({ sliceSize: 3 });
      await afterFirstSlice();
      expect(index.pageCount()).toBe(0);
      writeFileSync(join(root, "wiki/fresh.md"), "# 방금 쓴 문서");
      expect(index.resolveVaultDocument("wiki/fresh.md")).toBe("wiki/fresh.md");
      await sliced;
      expect(index.page("wiki/fresh.md")?.title).toBe("방금 쓴 문서");
      expect(index.pageCount()).toBe(13);
      expect(index.refresh().isEmpty).toBe(true);
    } finally {
      remove(root);
    }
  });

  test("도중에 닫히면 남은 조각을 버린다", async () => {
    const root = makeVault(manyPages(12));
    try {
      const index = new WikiIndex(root, null);
      const sliced = index.refreshYielding({ sliceSize: 3 });
      await afterFirstSlice();
      index.close();
      expect(await sliced).toEqual({ added: 0, updated: 0, removed: 0, files: 0, isEmpty: true });
    } finally {
      remove(root);
    }
  });
});

describe("WikiFileKindTests", () => {
  test("확장자로 종류를 가른다 — 대소문자 무관, 모르는 것은 undefined", () => {
    expect(wikiFileKind("raw/a_imgs/p001.jpg")).toBe("image");
    expect(wikiFileKind("raw/그림 (1).PNG")).toBe("image");
    expect(wikiFileKind("raw/logo.svg")).toBe("image");
    expect(wikiFileKind("raw/슬라이드.html")).toBeUndefined();
    expect(wikiFileKind("wiki/a.md")).toBeUndefined();
    expect(wikiFileKind("raw/data.json")).toBe("text");
    expect(wikiFileKind("eval/run.PY")).toBe("text");
    expect(textLanguage("eval/run.PY")).toBe("python");
    expect(textLanguage("raw/a.png")).toBeUndefined();
    expect(wikiFileKind("raw/report.pdf")).toBeUndefined();
    expect(wikiFileKind("raw/png")).toBeUndefined();
  });

  test("문서 형식 — 마크다운과 HTML, 대소문자 무관", () => {
    expect(wikiDocumentFormat("wiki/a.md")).toBe("markdown");
    expect(wikiDocumentFormat("wiki/a.MD")).toBe("markdown");
    expect(wikiDocumentFormat("raw/슬라이드.html")).toBe("html");
    expect(wikiDocumentFormat("raw/page.HTM")).toBe("html");
    expect(wikiDocumentFormat("raw/a.png")).toBeUndefined();
    expect(wikiDocumentFormat("raw/md")).toBeUndefined();
  });

  test("그림의 미디어 타입 — data URL 의 머리", () => {
    expect(imageMediaType("a.jpg")).toBe("image/jpeg");
    expect(imageMediaType("a.JPEG")).toBe("image/jpeg");
    expect(imageMediaType("a.webp")).toBe("image/webp");
    expect(imageMediaType("a.svg")).toBe("image/svg+xml");
    expect(imageMediaType("a.html")).toBeUndefined();
  });
});

describe("WikiIndex — 문서가 아닌 파일", () => {
  const files = {
    "wiki/a.md": "# A",
    "wiki/a_imgs/p010.JPG": "jpg",
    "wiki/a_imgs/p002.png": "png",
    "raw/slide.html": "<p>슬라이드</p>",
    "raw/data.json": "{}",
    ".obsidian/icon.png": "png",
  };

  test("그림은 문서와 따로 모으고 트리에 싣는다 — HTML 은 문서다", () => {
    const root = makeVault(files);
    try {
      const index = new WikiIndex(root, null, { locale: "ko-KR" });
      expect(index.refresh()).toEqual({ added: 2, updated: 0, removed: 0, files: 2, isEmpty: false });
      expect(index.pageCount()).toBe(2);
      expect(index.page("raw/slide.html")?.title).toBe("slide");
      expect(index.graph().nodes.map((node) => node.id)).toEqual(["raw/slide.html", "wiki/a.md"]);

      expect(index.file("raw/slide.html")).toBeUndefined();
      expect(index.file("wiki/a_imgs/p010.JPG")).toMatchObject({ id: "wiki/a_imgs/p010.JPG", name: "p010.JPG", kind: "image", size: 3 });
      expect(index.file("raw/data.json")).toBeUndefined();
      expect(index.file(".obsidian/icon.png")).toBeUndefined();

      const tree = index.tree();
      expect(tree.folders.map((folder) => folder.name)).toEqual(["raw", "wiki"]);
      const [raw, wiki] = tree.folders;
      expect(raw!.pages.map((page) => page.id)).toEqual(["raw/slide.html"]);
      expect(raw!.files).toEqual([]);
      expect(wiki!.files).toEqual([]);
      const images = wiki!.folders[0]!;
      expect(images.relPath).toBe("wiki/a_imgs");
      expect(images.pages).toEqual([]);
      expect(images.files.map((file) => file.name)).toEqual(["p002.png", "p010.JPG"]);
    } finally {
      remove(root);
    }
  });

  test("파일만 바뀌어도 델타가 비지 않는다 — 더해짐·바뀜·지워짐", () => {
    const root = makeVault(files);
    try {
      const index = new WikiIndex(root, null);
      index.refresh();
      expect(index.refresh()).toEqual({ added: 0, updated: 0, removed: 0, files: 0, isEmpty: true });

      writeFileSync(join(root, "raw/new.webp"), "webp");
      expect(index.refresh()).toEqual({ added: 0, updated: 0, removed: 0, files: 1, isEmpty: false });
      expect(index.tree().folders[0]!.files.map((file) => file.name)).toEqual(["new.webp"]);

      writeFileSync(join(root, "wiki/a_imgs/p010.JPG"), "고친 그림 — 길이가 다르다");
      rmSync(join(root, "wiki/a_imgs/p002.png"));
      expect(index.refresh()).toEqual({ added: 0, updated: 0, removed: 0, files: 2, isEmpty: false });
      expect(index.file("wiki/a_imgs/p002.png")).toBeUndefined();
      expect(index.refresh().isEmpty).toBe(true);
    } finally {
      remove(root);
    }
  });

  test("심볼릭 링크는 따라가지 않는다 — vault 밖의 그림이 트리에 서지 않게", () => {
    const root = makeVault({ "wiki/a.md": "# A" });
    const outside = makeVault({ "secret.png": "png" });
    try {
      symlinkSync(join(outside, "secret.png"), join(root, "wiki/leak.png"));
      symlinkSync(outside, join(root, "wiki/leak"));
      const index = new WikiIndex(root, null);
      expect(index.refresh().files).toBe(0);
      expect(index.tree().folders[0]!.files).toEqual([]);
    } finally {
      remove(root);
      remove(outside);
    }
  });

  test("조각 갱신도 같은 델타·같은 트리를 낸다", async () => {
    const root = makeVault(files);
    try {
      const whole = new WikiIndex(root, null);
      const sliced = new WikiIndex(root, null);
      expect(await sliced.refreshYielding()).toEqual(whole.refresh());
      expect(sliced.tree()).toEqual(whole.tree());
      writeFileSync(join(root, "raw/new.gif"), "gif");
      expect(await sliced.refreshYielding()).toEqual(whole.refresh());
      expect(sliced.file("raw/new.gif")?.kind).toBe("image");
    } finally {
      remove(root);
    }
  });

  test("조각 갱신 도중에 동기 refresh 가 본 더 새 목록을 옛 스캔으로 덮지 않는다", async () => {
    const pages: Record<string, string> = {};
    for (let i = 0; i < 12; i += 1) pages[`wiki/p${i}.md`] = `# 문서 ${i}`;
    const root = makeVault(pages);
    try {
      const index = new WikiIndex(root, null);
      const sliced = index.refreshYielding({ sliceSize: 3 });
      await new Promise<void>((resolve) => { setTimeout(resolve, 0); });
      writeFileSync(join(root, "wiki/late.png"), "png");
      index.refresh();
      await sliced;
      expect(index.file("wiki/late.png")?.kind).toBe("image");
    } finally {
      remove(root);
    }
  });
});
