import { afterEach, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, realpathSync, rmSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { WikiIndex } from "../../../core/data/wiki/wiki-index.ts";
import { wikiDocument, wikiKnowledgeSource } from "../knowledge-source.ts";

const dirs: string[] = [];

afterEach(() => {
  for (const dir of dirs.splice(0)) rmSync(dir, { recursive: true, force: true });
});

function page(title: string, body: string): string {
  return `<!doctype html><html lang="ko"><head><meta charset="utf-8"><title>${title}</title></head><body><article><h1>${title}</h1>${body}</article></body></html>`;
}

function vault(): string {
  const root = realpathSync(mkdtempSync(join(tmpdir(), "wiki-source-")));
  dirs.push(root);
  mkdirSync(join(root, "wiki", "concepts"), { recursive: true });
  writeFileSync(join(root, "wiki", "index.html"), page("위키 목록", '<a href="concepts/a.html">A</a> <a href="concepts/b.html">B</a>'));
  writeFileSync(join(root, "wiki", "concepts", "a.html"), page("A", "<p>본문</p>"));
  writeFileSync(join(root, "wiki", "concepts", "b.html"), page("B", '<p><a rel="uses" href="a.html">A</a></p>'));
  return root;
}

const RULES = {
  wiki: {
    stylesheet: "kb.css", types: { concept: "concepts" }, typeLabels: { concept: "개념" }, slug: "^[a-z0-9-]+\\.html$",
    meta: { type: "kb:type", created: "kb:created", updated: "kb:updated", raw: "kb:raw" }, requiredMeta: [], sourceType: "source", rels: ["uses"],
    html: { globalAttributes: [], tags: {}, codeClass: "^language-", svg: { tags: {}, paintAttributes: [], paint: "^none$", classes: [] } },
    frame: { headings: ["한계", "이어진 쪽"], headTypes: ["source"] },
  },
};

describe("위키 지식 소스", () => {
  test("맨 위의 목록 쪽은 문서에도, 들어오는 링크에도 없다", async () => {
    const root = vault();
    const index = new WikiIndex(root, null);
    index.refresh();
    const source = wikiKnowledgeSource(() => index);
    const refs = (await source.entries()).map((entry) => entry.ref);
    expect(refs.sort()).toEqual(["wiki/concepts/a.html", "wiki/concepts/b.html"]);
    expect(source.graph!.links("wiki/concepts/a.html")!.incoming).toEqual([{ ref: "wiki/concepts/b.html", rel: "uses" }]);
    index.close();
  });

  test("vault.json 의 vaults 가 적은 하위 vault 의 위키도 넣고, 받아 두지 않은 하위 vault 는 뺀다", async () => {
    const root = vault();
    writeFileSync(join(root, "vault.json"), JSON.stringify({ ...RULES, vaults: { company: "company", absent: "absent" } }));
    mkdirSync(join(root, "company", "wiki", "concepts"), { recursive: true });
    mkdirSync(join(root, "company", "raw", "20261124-x"), { recursive: true });
    writeFileSync(join(root, "company", "vault.json"), JSON.stringify(RULES));
    writeFileSync(join(root, "company", "wiki", "index.html"), page("위키 목록", '<a href="concepts/c.html">C</a>'));
    writeFileSync(join(root, "company", "wiki", "concepts", "c.html"), page("C", "<p>회사</p>"));
    writeFileSync(join(root, "company", "raw", "20261124-x", "x.md"), "# 원본\n");
    mkdirSync(join(root, "absent", "wiki"), { recursive: true });
    writeFileSync(join(root, "absent", "wiki", "d.md"), "# 디\n");
    writeFileSync(join(root, "wiki", "concepts", "b.html"), page("B", '<p><a rel="uses" href="a.html">A</a> <a href="../../company/wiki/concepts/c.html">C</a></p>'));
    const index = new WikiIndex(root, null);
    index.refresh();
    const source = wikiKnowledgeSource(() => index);
    const refs = (await source.entries()).map((entry) => entry.ref);
    expect(refs.sort()).toEqual(["company/wiki/concepts/c.html", "wiki/concepts/a.html", "wiki/concepts/b.html"]);
    expect(source.graph!.links("company/wiki/concepts/c.html")!.incoming).toEqual([{ ref: "wiki/concepts/b.html" }]);
    index.close();
  });

  test("쪽이 가리키는 원본 폴더의 글 파일을 원본으로 알려 준다 — 하위 vault 의 원본 폴더도, 규칙이 없으면 raw 폴더를 본다", () => {
    const root = vault();
    mkdirSync(join(root, "wiki", "sources"), { recursive: true });
    mkdirSync(join(root, "raw", "20261124-lecture"), { recursive: true });
    mkdirSync(join(root, "company", "raw", "20261124-x"), { recursive: true });
    writeFileSync(join(root, "raw", "20261124-lecture", "transcript.md"), "# 전사\n");
    writeFileSync(join(root, "raw", "20261124-lecture", "slide-01.jpg"), "그림");
    writeFileSync(join(root, "company", "raw", "20261124-x", "x.md"), "# 원본\n");
    writeFileSync(join(root, "wiki", "sources", "lecture.html"), page("강의", [
      '<a href="../../raw/20261124-lecture/transcript.md">전사</a>', '<a href="../../raw/20261124-lecture/transcript.md#t=10">다시</a>',
      '<a href="../../raw/20261124-lecture/slide-01.jpg">그림</a>', '<a href="../../raw/20261124-lecture/missing.md">없는 것</a>',
      '<a href="../../company/raw/20261124-x/x.md">회사 원본</a>', '<a href="../concepts/a.html">A</a>',
    ].join(" ")));
    const index = new WikiIndex(root, null);
    index.refresh();
    const source = wikiKnowledgeSource(() => index);
    expect(source.graph!.originals!("wiki/sources/lecture.html")).toEqual([
      { ref: "raw/20261124-lecture/transcript.md", path: join(root, "raw", "20261124-lecture", "transcript.md") },
    ]);
    writeFileSync(join(root, "vault.json"), JSON.stringify({ ...RULES, vaults: { company: "company" } }));
    expect(source.graph!.originals!("wiki/sources/lecture.html").map((original) => original.ref)).toEqual([
      "raw/20261124-lecture/transcript.md", "company/raw/20261124-x/x.md",
    ]);
    expect(source.graph!.originals!("wiki/concepts/a.html")).toEqual([]);
    expect(source.graph!.originals!("wiki/없는.html")).toEqual([]);
    index.close();
  });

  test("틀 자리는 vault.json 에서 읽고, 없거나 틀리면 내지 않고, 고치면 다시 읽는다", () => {
    const root = vault();
    const index = new WikiIndex(root, null);
    const source = wikiKnowledgeSource(() => index);
    expect(source.graph!.frame!()).toBeUndefined();
    writeFileSync(join(root, "vault.json"), JSON.stringify(RULES));
    expect(source.graph!.frame!()).toEqual({ frameHeadings: ["한계", "이어진 쪽"], frameHeadTypes: ["source"] });
    writeFileSync(join(root, "vault.json"), "{ 틀린 JSON");
    expect(source.graph!.frame!()).toBeUndefined();
    writeFileSync(join(root, "vault.json"), JSON.stringify({ ...RULES, wiki: { ...RULES.wiki, frame: { headings: ["한계"] } } }));
    const later = new Date(Date.now() + 5_000);
    utimesSync(join(root, "vault.json"), later, later);
    expect(source.graph!.frame!()).toEqual({ frameHeadings: ["한계"] });
    index.close();
  });
});

describe("위키 문서", () => {
  test("HTML 은 kb meta 를 머리에, 마크다운은 제목을 첫 # 에서", () => {
    const html = wikiDocument("wiki/concepts/x.html", "<title>엑스</title><meta name=\"kb:type\" content=\"concept\"><article><h1>엑스</h1><p>글</p></article>", "/v/wiki/concepts/x.html")!;
    expect(html).toMatchObject({ source: "wiki", title: "엑스", info: { type: "concept", location: "/v/wiki/concepts/x.html" } });
    expect(wikiDocument("wiki/a.md", "# 에이\n본문", "/v/wiki/a.md")).toMatchObject({ title: "에이", chunks: [{ heading: "에이", text: "본문", dense: true }] });
    expect(wikiDocument("wiki/a.png", "", "/v/wiki/a.png")).toBeUndefined();
  });

  test("색인 밖의 파일은 이름으로 갈래를 가른다", () => {
    const source = wikiKnowledgeSource(() => undefined);
    expect(source.graph!.parse("/tmp/worktree/wiki/concepts/y.md", "# 와이\n본문")).toMatchObject({ ref: "y.md", title: "와이", info: { location: "/tmp/worktree/wiki/concepts/y.md" } });
    expect(source.graph!.parse("/tmp/y.txt", "글")).toBeUndefined();
  });
});
