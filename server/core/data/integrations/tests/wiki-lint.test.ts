import { afterEach, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { AppKnowledgePair, KnowledgePairsArgs, KnowledgeSyncArgs } from "../../../../../tools/src/app/protocol.ts";
import type { AppHost } from "../../../host/host.ts";
import { lintText, lintVault, PAIRS_LIMIT, type PairsSource } from "../wiki/lint.ts";
import { openVault, type Vault } from "../wiki/vault.ts";
import { runCli } from "../../../../../tools/tests/support/cli.ts";
import { wikiGateway } from "./support/wiki-gateway.ts";

const PAGE = `<!doctype html>
<html lang="ko"><head><meta charset="utf-8"><title>{title}</title>
<meta name="description" content="요약"><meta name="kb:type" content="{kind}">
<meta name="kb:created" content="2026-10-26"><meta name="kb:updated" content="2026-10-26">{extra}</head>
<body><article>
<h1>{title}</h1>
{body}
</article></body></html>
`;
const FOLDER: Record<string, string> = { source: "sources", entity: "entities", concept: "concepts", synthesis: "syntheses" };
const TITLE = new Map<string, [string, string]>();
const roots: string[] = [];

afterEach(() => {
  for (const root of roots.splice(0)) rmSync(root, { recursive: true, force: true });
});

function vault(lint?: { duplicate: number; near: number }): Vault {
  const root = realpathSync(mkdtempSync(join(tmpdir(), "wiki-lint-")));
  roots.push(root);
  const rules = JSON.parse(readFileSync(join(import.meta.dir, "fixtures", "wiki", "vault.json"), "utf8"));
  if (lint !== undefined) rules.wiki.lint = { ...rules.wiki.lint, ...lint };
  writeFileSync(join(root, "vault.json"), JSON.stringify(rules));
  return openVault(root, root);
}

function write(v: Vault, kind: string, slug: string, title: string, body: string, raw = ""): void {
  const path = join(v.root, "wiki", FOLDER[kind]!, `${slug}.html`);
  mkdirSync(join(v.root, "wiki", FOLDER[kind]!), { recursive: true });
  const extra = raw === "" ? "" : `<meta name="kb:raw" content="${raw}">`;
  writeFileSync(path, PAGE.replaceAll("{title}", title).replace("{kind}", kind).replace("{extra}", extra).replace("{body}", body));
  TITLE.set(`${FOLDER[kind]}/${slug}.html`, [title, kind]);
}

function side(page: string, section?: string): AppKnowledgePair["a"] {
  const [title, kind] = TITLE.get(page)!;
  return { id: `wiki:wiki/${page}`, title, heading: section === undefined ? title : `${title} > ${section}`, type: kind };
}

function pair(score: number, a: AppKnowledgePair["a"], b: AppKnowledgePair["b"]): AppKnowledgePair {
  return { score, a, b };
}

function given(...pairs: AppKnowledgePair[]): PairsSource & { asked: number[] } {
  const asked: number[] = [];
  const source = async (min: number) => {
    asked.push(min);
    return { pairs: pairs.filter((candidate) => candidate.score >= min), notes: [] };
  };
  return Object.assign(source, { asked });
}

const SAME = "<p>BM25 비중은 0.3 이고 벡터 순위와 섞는다. 상위 100개를 후보로 둔다.</p>";

function wiki(): Vault {
  const v = vault();
  mkdirSync(join(v.root, "raw", "20261026-paper"), { recursive: true });
  mkdirSync(join(v.root, "raw", "20261026-orphan"));
  writeFileSync(join(v.root, "raw", "manifest.jsonl"), `${["20261026-paper", "20261026-orphan"].map((item) => JSON.stringify({ item })).join("\n")}\n`);
  write(v, "source", "paper", "검색 논문",
    '<p>이 논문은 하이브리드 검색을 다룬다. <a rel="uses" href="../concepts/rrf.html#s1">RRF</a> 와 '
    + '<a href="https://example.com">바깥</a>, <a href="../../raw/20261026-paper/paper.md">원본</a>.</p>'
    + "<p>하이브리드 검색은 빠르다.</p>", "20261026-paper");
  write(v, "concept", "rrf", "RRF", '<p>순위를 섞는다. 근거는 <a rel="part-of contradicts" href="../sources/paper.html">논문</a>.</p>');
  write(v, "concept", "hybrid-search", "하이브리드 검색", SAME);
  write(v, "concept", "mixed-search", "혼합 검색", SAME);
  write(v, "entity", "kiwi", "Kiwi", "<p>한국어 형태소 분석기다. kiwis 와는 다르다.</p>");
  return v;
}

describe("wiki lint", () => {
  test("후보 — 고아 쪽·원본·제목 언급·한쪽 contradicts·겹치는 쪽·가까운 쪽", async () => {
    const v = wiki();
    const hybrid = side("concepts/hybrid-search.html");
    const mixed = side("concepts/mixed-search.html");
    const rrf = side("concepts/rrf.html");
    const paper = side("sources/paper.html", "핵심 주장");
    const kiwi = side("entities/kiwi.html");
    const source = given(pair(0.99, hybrid, mixed), pair(0.97, mixed, hybrid), pair(0.85, rrf, paper), pair(0.83, kiwi, rrf));
    const report = await lintVault(v, { pairs: source });
    expect(source.asked).toEqual([0.8]);
    expect(report.orphans).toEqual(["concepts/hybrid-search.html", "concepts/mixed-search.html", "entities/kiwi.html"]);
    expect(report.unsourced).toEqual(["20261026-orphan"]);
    expect(report.mentions.map((m) => [m.src, m.dst, m.count])).toEqual([["sources/paper.html", "concepts/hybrid-search.html", 2]]);
    expect(report.one_way).toEqual([["concepts/rrf.html", "sources/paper.html"]]);
    expect(report.duplicates.map((p) => [p.a, p.b, p.score])).toEqual([["concepts/hybrid-search.html", "concepts/mixed-search.html", 0.99]]);
    expect(report.near.map((p) => [p.a, p.b, p.a_heading, p.b_heading])).toEqual([["concepts/rrf.html", "entities/kiwi.html", "RRF", "Kiwi"]]);
    expect(report.notes).toEqual([]);
    const text = lintText(v, report, 20);
    expect(text).toContain("들어오는 링크가 없는 쪽 3\n  wiki/concepts/hybrid-search.html");
    expect(text).toContain("  0.990  wiki/concepts/hybrid-search.html ↔ wiki/concepts/mixed-search.html\n         하이브리드 검색 ↔ 혼합 검색");
  });

  test("틀 자리끼리는 만나지 않고 틀 자리와 본문은 만난다", async () => {
    const v = vault({ duplicate: 0.9, near: 0.8 });
    write(v, "source", "w1", "강의 1", "<p>머리.</p><h2>핵심 주장</h2><p>컨테이너.</p><h2>한계</h2><p>전사.</p>");
    write(v, "source", "w2", "강의 2", "<p>머리.</p><h2>핵심 주장</h2><p>GPIO.</p><h2>한계</h2><p>전사.</p>");
    write(v, "concept", "c1", "가상화", "<p>가상 머신.</p><h2>근거의 한계</h2><p>전사.</p>");
    write(v, "concept", "c2", "전사 품질", "<p>전사.</p>");
    const [w1, w2, c1, c2] = ["sources/w1.html", "sources/w2.html", "concepts/c1.html", "concepts/c2.html"];
    const report = await lintVault(v, {
      pairs: given(
        pair(0.95, side(w1, "한계"), side(w2, "한계")),
        pair(0.9, side(w1), side(w2)),
        pair(0.88, side(c1, "근거의 한계"), side(w1, "한계")),
        pair(0.81, side(w1, "핵심 주장"), side(w2, "핵심 주장")),
        pair(0.97, side(c1, "근거의 한계"), side(c2)),
        pair(0.86, side(c2), side(w1, "한계")),
      ),
    });
    expect(report.duplicates.map((p) => [p.a, p.b, p.a_heading, p.b_heading])).toEqual([[c1, c2, "가상화 > 근거의 한계", "전사 품질"]]);
    const near = new Map(report.near.map((p) => [`${p.a}|${p.b}`, p]));
    expect(new Set(near.keys())).toEqual(new Set([`${c2}|${w1}`, `${w1}|${w2}`]));
    expect([near.get(`${c2}|${w1}`)!.a_heading, near.get(`${c2}|${w1}`)!.b_heading]).toEqual(["전사 품질", "강의 1 > 한계"]);
    expect([near.get(`${w1}|${w2}`)!.score, near.get(`${w1}|${w2}`)!.a_heading]).toEqual([0.81, "강의 1 > 핵심 주장"]);
  });

  test("겹치는 쪽은 같은 갈래끼리다 — 짝은 경로 순", async () => {
    const v = vault();
    write(v, "concept", "a", "가", "<p>가</p>");
    write(v, "entity", "b", "나", "<p>나</p>");
    write(v, "concept", "c", "다", "<p>다</p>");
    const [a, b, c] = ["concepts/a.html", "entities/b.html", "concepts/c.html"];
    const report = await lintVault(v, { pairs: given(pair(0.97, side(a), side(b)), pair(0.95, side(c), side(a))) });
    expect(report.duplicates.map((p) => [p.a, p.b])).toEqual([[a, c]]);
    expect(report.near.map((p) => [p.a, p.b, p.score])).toEqual([[a, b, 0.97]]);
  });

  test("가까운 쪽은 링크로 두 걸음 안의 쪽을 뺀다", async () => {
    const v = vault();
    write(v, "concept", "a", "RRF", '<p>가 <a href="hub.html">허브</a></p>');
    write(v, "entity", "b", "rrf", '<p>나 <a href="../concepts/hub.html">허브</a></p>');
    write(v, "concept", "hub", "허브", "<p>모은다</p>");
    write(v, "concept", "far", "먼 쪽", "<p>멀다</p>");
    const [a, b, hub, far] = ["concepts/a.html", "entities/b.html", "concepts/hub.html", "concepts/far.html"];
    const report = await lintVault(v, {
      pairs: given(pair(0.9, side(a), side(b)), pair(0.88, side(a), side(hub)), pair(0.86, side(far), side(b)), pair(0.79, side(far), side(a))),
    });
    expect(report.same_title).toEqual([[a, b]]);
    expect(report.near.map((p) => [p.a, p.b])).toEqual([[far, b]]);
  });

  test("이 체크아웃에 없는 쪽·위키 밖의 문서의 쌍은 버린다", async () => {
    const v = vault();
    write(v, "concept", "a", "가", "<p>가</p>");
    const gone = { id: "wiki:wiki/concepts/gone.html", title: "없는 쪽", heading: "없는 쪽" };
    const meeting = { id: "meeting:42", title: "회의", heading: "회의" };
    const report = await lintVault(v, { pairs: given(pair(0.99, side("concepts/a.html"), gone), pair(0.99, meeting, side("concepts/a.html"))) });
    expect([report.duplicates, report.near]).toEqual([[], []]);
  });

  test("서버가 없으면 겹치는 쪽·가까운 쪽만 비우고 까닭을 남긴다", async () => {
    const v = wiki();
    const report = await lintVault(v, { pairs: async () => { throw new Error("soguem 서버에 닿지 않습니다"); } });
    expect([report.duplicates, report.near]).toEqual([[], []]);
    expect(report.orphans.length > 0 && report.unsourced.length > 0 && report.mentions.length > 0 && report.one_way.length > 0).toBe(true);
    expect(report.notes).toEqual(["겹치는 쪽·가까운 쪽은 soguem 서버의 지식 검색이 있어야 센다: soguem 서버에 닿지 않습니다"]);
  });

  test("제목 언급은 틀 절을 보지 않는다", async () => {
    const v = vault();
    write(v, "entity", "cc", "Claude Code", "<p>에이전트다.</p>");
    write(v, "source", "w1", "주 1", '<h2>핵심 주장</h2><p>PR 을 고쳤다.</p><h2 id="limits">한계</h2><p>미팅 녹음과 Claude Code 세션은 0건이다.</p>');
    write(v, "source", "w2", "주 2", '<h2>핵심 주장</h2><p>Claude Code 로 PR 을 고쳤다.</p><h2 id="limits">한계</h2><p>미팅 녹음과 Claude Code 세션은 0건이다.</p>');
    const report = await lintVault(v, { pairs: given() });
    expect(report.mentions.map((m) => [m.src, m.dst, m.count])).toEqual([["sources/w2.html", "entities/cc.html", 1]]);
  });
});

describe("지식 검색 길", () => {
  const calls: { operation: string; args: object }[] = [];
  let pairs: AppKnowledgePair[] = [];
  const knowledge = {
    name: "knowledge",
    syncNow: async (args: KnowledgeSyncArgs) => {
      calls.push({ operation: "sync", args });
      return { synced: ["wiki" as const], pendingEmbeddings: 3 };
    },
    pairs: async (args: KnowledgePairsArgs) => {
      calls.push({ operation: "pairs", args });
      return pairs;
    },
  };
  wikiGateway({ module: ((name: string) => (name === "knowledge" ? knowledge : undefined)) as AppHost["module"] });

  test("위키를 지금 맞추게 한 뒤(벡터까지) 문서 쌍마다 가장 가까운 조각 쌍을 이 vault 의 틀 자리로 묻는다", async () => {
    const v = wiki();
    pairs = [pair(0.99, side("concepts/hybrid-search.html"), side("concepts/mixed-search.html"))];
    calls.length = 0;
    const out = await runCli(["wiki", "lint", "--vault", v.root, "--format", "json"]);
    expect(out.code).toBe(0);
    expect(calls.map((call) => call.operation)).toEqual(["sync", "pairs"]);
    expect(calls[0]!.args).toEqual({ sources: ["wiki"], wait: true });
    expect(calls[1]!.args).toEqual({
      min: 0.8, source: "wiki", limit: PAIRS_LIMIT, perDocument: true, frameHeadings: v.rules.wiki.frame.headings, frameHeadTypes: v.rules.wiki.frame.headTypes,
    });
    const report = JSON.parse(out.stdout);
    expect(report.duplicates.map((p: { a: string; b: string }) => [p.a, p.b])).toEqual([["concepts/hybrid-search.html", "concepts/mixed-search.html"]]);
    expect(report.notes).toEqual(["soguem 가 아직 벡터를 채우는 조각이 3개라 그 조각은 견주지 못했다"]);
  });

  test("상한에 닿으면 어느 점수 아래가 잘렸는지 알린다", async () => {
    const v = wiki();
    const a = side("concepts/hybrid-search.html");
    const b = side("concepts/mixed-search.html");
    pairs = Array.from({ length: PAIRS_LIMIT }, (_, at) => pair(0.99 - at * 1e-6, a, b));
    const out = await runCli(["wiki", "lint", "--vault", v.root, "--format", "json"]);
    expect(JSON.parse(out.stdout).notes).toContain(`쪽 쌍이 상한 ${PAIRS_LIMIT}개에 닿아 0.970 아래의 쌍은 견주지 못했다`);
  });
});

describe("지식 검색이 없는 서버", () => {
  wikiGateway({ module: (() => undefined) as AppHost["module"] });

  test("겹치는 쪽·가까운 쪽만 비우고 까닭을 남긴다 — 나머지 후보는 그대로 센다", async () => {
    const v = wiki();
    const out = await runCli(["wiki", "lint", "--vault", v.root]);
    expect(out.code).toBe(0);
    expect(out.stdout).toContain("들어오는 링크가 없는 쪽");
    expect(out.stdout).toContain("주의: 겹치는 쪽·가까운 쪽은 soguem 서버의 지식 검색이 있어야 센다: soguem 서버에 지식 검색이 아직 없다(온보딩 전)");
  });
});
