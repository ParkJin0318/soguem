import { afterEach, describe, expect, test } from "bun:test";
import { appendFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { checkVault, problemText } from "../wiki/check.ts";
import { writeIndex } from "../wiki/index-page.ts";
import { parsePage } from "../wiki/page.ts";
import { runCli } from "../../../../../tools/tests/support/cli.ts";
import { wikiGateway } from "./support/wiki-gateway.ts";
import { cleanupVaults, makeVault, page, pngBytes, SAMPLE_RECORD, webpBytes } from "./support/vault.ts";
import type { Vault } from "../wiki/vault.ts";

wikiGateway();

afterEach(cleanupVaults);

function messages(vault: Vault): string[] {
  return checkVault(vault, { git: false }).map(problemText);
}

const concept = (vault: Vault) => join(vault.root, "wiki", "concepts", "hybrid-search.html");

describe("wiki check", () => {
  test("맞는 vault 는 통과한다", () => {
    expect(messages(makeVault())).toEqual([]);
  });

  test("운영체제가 만든 파일은 건너뛴다", () => {
    const vault = makeVault();
    for (const dir of ["raw", "raw/20261026-sample", "wiki", "wiki/concepts"]) writeFileSync(join(vault.root, dir, ".DS_Store"), "\0");
    expect(messages(vault)).toEqual([]);
  });

  test("열 수 없는 그림", () => {
    const vault = makeVault();
    writeFileSync(join(vault.root, "raw", "20261026-sample", "bad.webp"), "not an image");
    expect(messages(vault)).toEqual(["raw/20261026-sample/bad.webp: 이미지를 열 수 없다"]);
  });

  test("webp·png 머리의 크기를 읽는다", () => {
    const vault = makeVault();
    writeFileSync(join(vault.root, "raw", "20261026-sample", "fig.webp"), webpBytes(8, 8));
    expect(messages(vault)).toEqual([]);
    writeFileSync(join(vault.root, "raw", "20261026-sample", "wide.png"), pngBytes(2400, 100));
    expect(messages(vault)).toEqual(["raw/20261026-sample/wide.png: 이미지 긴 변 2400px > 2000px"]);
  });

  test("금지 확장자", () => {
    const vault = makeVault();
    writeFileSync(join(vault.root, "raw", "20261026-sample", "slides.pptx"), "x");
    expect(messages(vault).some((message) => message.includes(".pptx 는 raw/ 에 둘 수 없다"))).toBe(true);
  });

  test("장부에 줄이 없는 원본 디렉터리", () => {
    const vault = makeVault();
    mkdirSync(join(vault.root, "raw", "20261027-orphan"));
    expect(messages(vault).some((message) => message.includes("manifest.jsonl 에 이 원본의 줄이 없다"))).toBe(true);
  });

  test("folder 갈래는 받고 모르는 갈래는 거절한다", () => {
    const vault = makeVault();
    mkdirSync(join(vault.root, "raw", "20261027-week", "w03_imgs"), { recursive: true });
    writeFileSync(join(vault.root, "raw", "20261027-week", "slides.md"), "# 슬라이드\n");
    const manifest = join(vault.root, "raw", "manifest.jsonl");
    appendFileSync(manifest, `${JSON.stringify({ ...SAMPLE_RECORD, item: "20261027-week", kind: "folder", via: "copy", original_sha256: "1".repeat(64) })}\n`);
    expect(messages(vault)).toEqual([]);
    writeFileSync(manifest, readFileSync(manifest, "utf8").replace('"folder"', '"bundle"'));
    expect(messages(vault).some((message) => message.includes("kind 는 ['audio', 'docx', 'folder',"))).toBe(true);
  });

  test("허용하지 않는 태그와 인라인 스타일", () => {
    const vault = makeVault();
    writeFileSync(concept(vault), page({ body: '<span style="color:red">x</span><script>1</script>' }));
    const out = messages(vault);
    expect(out.some((message) => message.includes("허용하지 않는 태그 <span>"))).toBe(true);
    expect(out.some((message) => message.includes("허용하지 않는 태그 <script>"))).toBe(true);
  });

  const CSS = `/* .comment 안의 class 는 세지 않는다 */
:root { --space: 0.75rem; }
@media (prefers-color-scheme: dark) { :root { --bg: #000; } }
article > .wide, table:has(tr > :nth-child(6)) { max-width: 100%; }
.refs a:hover { color: red; }
svg .primary { color: blue; }
`;

  test("class 는 스타일시트의 선택자에서 온다", () => {
    const vault = makeVault();
    writeFileSync(join(vault.root, "wiki", "kb.css"), CSS);
    writeFileSync(concept(vault), page({
      body: '본문 <small class="refs"><a href="../sources/sample.html">원본</a></small></p>\n'
        + '<table class="wide"><tr><td>1</td></tr></table>\n<pre><code class="language-python">x</code></pre>\n'
        + '<aside><p>곁글</p></aside>\n<p class="primary comment">x',
    }));
    expect(messages(vault).map((message) => message.split(": ").slice(1).join(": "))).toEqual([
      "class primary 은 kb.css 에 없다. 모양은 kb.css 에 컴포넌트로 더한다",
      "class comment 은 kb.css 에 없다. 모양은 kb.css 에 컴포넌트로 더한다",
    ]);
  });

  const DIAGRAM = `<figure>
<svg viewBox="0 0 200 40" role="img" aria-label="질의가 색인을 거쳐 답이 된다">
<title>검색 흐름</title>
<defs><marker id="arrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="6" markerHeight="6" orient="auto">
<polygon points="0,0 10,5 0,10" fill="currentColor"/></marker></defs>
<text x="10" y="25">질의</text>
<line x1="40" y1="20" x2="140" y2="20" class="primary" marker-end="url(#arrow)"/>
<text x="150" y="25">색인</text>
</svg>
<figcaption>질의가 색인을 거쳐 답이 된다</figcaption>
</figure>`;

  test("svg 도표는 통과하고 svg 의 title 은 쪽 제목에 붙지 않는다", () => {
    const vault = makeVault();
    writeFileSync(concept(vault), page({ body: `첫 단락.</p>\n${DIAGRAM}\n<p>끝` }));
    expect(messages(vault)).toEqual([]);
    expect(parsePage(concept(vault), readFileSync(concept(vault), "utf8"), vault.rules.wiki).title).toBe("하이브리드 검색");
  });

  test("svg 규칙 — 칠·class·속성·태그·figure", () => {
    const vault = makeVault();
    const bad = '<svg viewBox="0 0 10 10"><rect fill="#c00" class="accent" style="x"/>'
      + '<foreignObject>x</foreignObject></svg></p>\n<figure><svg viewBox="0 0 10 10"></svg></figure>\n<p>';
    writeFileSync(concept(vault), page({ body: bad }));
    const out = messages(vault);
    expect(out.some((message) => message.includes("<rect> 의 fill=#c00 대신"))).toBe(true);
    expect(out.some((message) => message.includes("class accent 은 쓸 수 없다"))).toBe(true);
    expect(out.some((message) => message.includes("<rect> 에 허용하지 않는 속성 style"))).toBe(true);
    expect(out.some((message) => message.includes("<svg> 안에서 허용하지 않는 태그 <foreignobject>"))).toBe(true);
    expect(out.some((message) => message.includes("허용하지 않는 태그 <rect>"))).toBe(false);
    expect(out.filter((message) => message.includes("<figcaption> 과 함께 둔다")).length).toBe(2);
  });

  test("깨진 링크와 어휘에 없는 rel", () => {
    const vault = makeVault();
    writeFileSync(concept(vault), page({ body: '<a rel="likes" href="../concepts/nope.html">x</a>' }));
    const out = messages(vault);
    expect(out.some((message) => message.includes("가리키는 파일이 없다"))).toBe(true);
    expect(out.some((message) => message.includes("rel likes 은 어휘에 없다"))).toBe(true);
  });

  test("받아 두지 않은 하위 vault 로 가는 링크는 건너뛰고, 받아 둔 하위 vault 는 파일을 본다", () => {
    const base = makeVault();
    const vault: Vault = { ...base, rules: { ...base.rules, vaults: { company: "company" } } };
    writeFileSync(concept(vault), page({ body: '<a href="../../company/wiki/concepts/x.html">x</a> <a href="../../other/y.html">y</a>' }));
    const missing = () => messages(vault).filter((message) => message.includes("가리키는 파일이 없다"));
    mkdirSync(join(vault.root, "company"));
    expect(missing()).toHaveLength(1);
    expect(missing()[0]).toContain("../../other/y.html");
    writeFileSync(join(vault.root, "company", "vault.json"), "{}");
    expect(missing()).toHaveLength(2);
    expect(missing().some((message) => message.includes("../../company/wiki/concepts/x.html"))).toBe(true);
  });

  test("source 쪽의 원본은 장부에 있어야 한다", () => {
    const vault = makeVault();
    writeFileSync(join(vault.root, "wiki", "sources", "sample.html"), page({ title: "표본", type: "source", extra: '<meta name="kb:raw" content="20990101-missing">' }));
    expect(messages(vault).some((message) => message.includes("kb:raw 20990101-missing 가 manifest 에 없다"))).toBe(true);
  });

  test("갈래가 폴더와 맞아야 한다", () => {
    const vault = makeVault();
    writeFileSync(concept(vault), page({ type: "entity" }));
    expect(messages(vault).some((message) => message.includes("kb:type=entity 인데 concepts/ 에 있다"))).toBe(true);
  });

  test("낡은 목록 쪽 — index 로 다시 만들면 통과한다", () => {
    const vault = makeVault();
    writeFileSync(join(vault.root, "wiki", "concepts", "new-page.html"), page({ title: "새 쪽" }));
    expect(messages(vault).some((message) => message.includes("쪽 목록과 다르다"))).toBe(true);
    writeIndex(vault);
    expect(messages(vault)).toEqual([]);
  });

  test("장부 줄의 형식 — JSON·객체·필드·날짜·해시·두 번", () => {
    const vault = makeVault();
    const manifest = join(vault.root, "raw", "manifest.jsonl");
    appendFileSync(manifest, `{\n[1]\n${JSON.stringify({ ...SAMPLE_RECORD, added: "2026-13-01", original_sha256: "x" })}\n`);
    const out = messages(vault);
    expect(out.some((message) => message.startsWith("raw/manifest.jsonl:2: JSON 이 아니다"))).toBe(true);
    expect(out).toContain("raw/manifest.jsonl:3: 한 줄은 JSON 객체 하나다");
    expect(out).toContain("raw/manifest.jsonl:4: item 20261026-sample 이 두 번 나온다");
    expect(out).toContain("raw/manifest.jsonl:4: added 는 YYYY-MM-DD");
    expect(out).toContain("raw/manifest.jsonl:4: original_sha256 은 16진수 64글자");
  });
});

describe("CLI", () => {
  test("check 는 위반이 있으면 1 로 끝나고 JSON 으로도 낸다", async () => {
    const vault = makeVault();
    expect(await runCli(["wiki", "check", "--no-git", "--vault", vault.root])).toEqual({ code: 0, stdout: "위반 없음\n", stderr: "" });
    writeFileSync(concept(vault), page({ type: "entity" }));
    const json = await runCli(["wiki", "check", "--no-git", "--vault", vault.root, "--format", "json"]);
    expect(json.code).toBe(1);
    expect(JSON.parse(json.stdout)).toContainEqual({ path: "wiki/concepts/hybrid-search.html", line: 0, msg: "kb:type=entity 인데 concepts/ 에 있다" });
  });

  test("index 는 목록 쪽을 다시 쓰고, vault 를 못 찾으면 까닭과 길을 알린다", async () => {
    const vault = makeVault();
    writeFileSync(join(vault.root, "wiki", "concepts", "new-page.html"), page({ title: "새 쪽" }));
    expect(await runCli(["wiki", "index", "--vault", vault.root])).toEqual({ code: 0, stdout: "wiki/index.html 를 다시 만들었다 (쪽 3개)\n", stderr: "" });
    expect(readFileSync(join(vault.root, "wiki", "index.html"), "utf8")).toContain('<a href="concepts/new-page.html">새 쪽</a>');
    const missing = await runCli(["wiki", "check", "--vault", join(vault.root, "raw")]);
    expect(missing.code).toBe(1);
    expect(missing.stderr).toContain("vault.json");
  });
});
