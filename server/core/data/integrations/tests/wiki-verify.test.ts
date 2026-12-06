import { afterEach, describe, expect, test } from "bun:test";
import { copyFileSync, mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { candidates, derived, localDay, Verifier, type Finding } from "../wiki/verify.ts";
import { openVault, type Vault } from "../wiki/vault.ts";
import { runCli } from "../../../../../tools/tests/support/cli.ts";
import { wikiGateway } from "./support/wiki-gateway.ts";

wikiGateway();

const RAW = `## 페이지 1
RRF 는 k 를 60 으로 둔다. 최고 단일 시스템은 .2016 이고 Condorcet 는 .2074 다.
| k | 0 | 60 |
| MAP | .2072 | .2145 |
조건 r(d) < c 를 쓴다. 정확도는 0.8919 였다.
Do not use <code>float16</code>. The model with $D_s = 16$ is as accurate.
`;

const SOURCE = `<!doctype html>
<html lang="ko">
<head>
<meta charset="utf-8">
<title>상호 순위 융합 (논문)</title>
<meta name="description" content="한 줄 요약">
<meta name="kb:type" content="source">
<meta name="kb:created" content="2026-10-26">
<meta name="kb:updated" content="2026-10-26">
<meta name="kb:raw" content="20261026-rrf">
<link rel="stylesheet" href="../kb.css">
</head>
<body>
<article>
<h1>상호 순위 융합 (논문)</h1>
<p>2026-10-26 에 넣은 논문이다. <a href="../../raw/20261026-rrf/rrf.md">원본 추출본</a> · <a href="https://arxiv.org/abs/2210.09984">출처</a></p>
<h2 id="claims">핵심 주장</h2>
<ul>
<li>MAP 은 .2145 로 최고 단일 시스템 .2016 보다 높다(1쪽). 정확도는 89.2% 다.</li>
{extra}
</ul>
<h2 id="quotes">인용</h2>
<ul>
<li><q>Do not use float16.</q> — 원본 1쪽</li>
<li><q>The model with D s = 16 is as accurate.</q> — 원본 1쪽</li>
</ul>
</article>
</body>
</html>
`;

const source = (extra = "") => SOURCE.replace("{extra}", extra);
const roots: string[] = [];

afterEach(() => {
  for (const root of roots.splice(0)) rmSync(root, { recursive: true, force: true });
});

function repo(): Vault {
  const root = realpathSync(mkdtempSync(join(tmpdir(), "wiki-verify-")));
  roots.push(root);
  copyFileSync(join(import.meta.dir, "fixtures", "wiki", "vault.json"), join(root, "vault.json"));
  mkdirSync(join(root, "raw", "20261026-rrf"), { recursive: true });
  writeFileSync(join(root, "raw", "20261026-rrf", "rrf.md"), RAW);
  writeFileSync(join(root, "raw", "20261026-rrf", "rrf.json"), JSON.stringify({ bbox: [0.31, 87.3, 4521] }));
  const record = { item: "20261026-rrf", added: "2026-10-26", origin: "https://arxiv.org/abs/2210.09984", kind: "pdf", via: "doc-extract", original_sha256: "0".repeat(64), original_bytes: 10 };
  writeFileSync(join(root, "raw", "manifest.jsonl"), `${JSON.stringify(record)}\n`);
  for (const folder of ["sources", "concepts"]) mkdirSync(join(root, "wiki", folder), { recursive: true });
  writeFileSync(join(root, "wiki", "kb.css"), "");
  return openVault(root, root);
}

function write(vault: Vault, rel: string, text: string): string {
  const path = join(vault.root, rel);
  writeFileSync(path, text);
  return path;
}

function run(vault: Vault, page: string): Finding[] {
  const verifier = new Verifier(vault, "2026-11-10");
  const lines = verifier.readLines(page);
  return [...verifier.layerStructure(page, lines), ...verifier.layerEvidence(page, lines)];
}

describe("수치 후보", () => {
  test("이름·판 번호·날짜는 빼고 단위·소수·쉼표·네 자리 이상만 남긴다", () => {
    expect(candidates("<p>nDCG@10 0.578, v2, Q8_0, 2.1.80, 87.3%, 1,500자, 568M, 2D, 2026-10-27, 42</p>")).toEqual(["0.578", "87.3%", "1,500", "568M"]);
  });

  test("코드·링크 글·지운 주장은 보지 않는다", () => {
    expect(candidates('<p><code>0.55</code> <a href="x.html">18.5 쪽</a> <del>3.14</del> 2.72</p>')).toEqual(["2.72"]);
  });

  test("한글에 붙은 수는 이름처럼 뺀다 — 파이썬의 \\w 는 한글도 맞는다", () => {
    expect(candidates("<p>약1,000 과 1,000</p>")).toEqual(["1,000"]);
  });

  test("오늘은 현지 날짜다 — 한국 새벽(UTC 로는 전날)에도 그날이다", () => {
    expect(localDay(new Date(2026, 10, 10, 1, 30))).toBe("2026-11-10");
  });

  test("같은 줄의 두 수의 차·합은 계산한 값이다 — 수가 많은 줄은 보지 않는다", () => {
    expect(derived("<p>69.0 와 61.36 의 차이로 7.64점 높다</p>", "7.64")).toBe(true);
    expect(derived("<p>69.0 와 61.36 의 차이로 7.65점 높다</p>", "7.65")).toBe(false);
    const many = `<p>${Array.from({ length: 10 }, (_, x) => `${x}.5`).join(" ")} 1.0</p>`;
    expect(derived(many, "1.0")).toBe(false);
  });
});

describe("쪽 검증", () => {
  test("원본과 맞는 source 쪽은 통과한다", () => {
    const vault = repo();
    expect(run(vault, write(vault, "wiki/sources/rrf.html", source()))).toEqual([]);
  });

  test("원본에 없는 수치와 인용을 알린다", () => {
    const vault = repo();
    const found = run(vault, write(vault, "wiki/sources/rrf.html", source('<li>정밀도는 .3001 이다(2쪽).</li>\n<li><q>This sentence is not in the paper.</q></li>')));
    expect(found.some((finding) => finding.msg.includes("「.3001」"))).toBe(true);
    expect(found.some((finding) => finding.msg.includes("This sentence is not in the paper."))).toBe(true);
    expect(found.every((finding) => finding.layer === "원본" && finding.level === "warn")).toBe(true);
  });

  test("추출의 .json 좌표는 근거가 아니다 — 같은 이름의 .md 가 있으면", () => {
    const vault = repo();
    expect(run(vault, write(vault, "wiki/sources/rrf.html", source("<li>점수는 87.3 이다.</li>"))).some((finding) => finding.msg.includes("「87.3」"))).toBe(true);
  });

  test("빠진 절과 다른 제목", () => {
    const vault = repo();
    const text = source().replace("<h1>상호 순위 융합 (논문)</h1>", "<h1>다른 제목</h1>").replace('<h2 id="quotes">인용</h2>', '<h2 id="notes">메모</h2>');
    const messages = run(vault, write(vault, "wiki/sources/rrf.html", text)).filter((finding) => finding.layer === "짜임").map((finding) => finding.msg).join(" ");
    expect(messages).toContain("h1 과 title 이 다르다");
    expect(messages).toContain("「인용」 절이 없다");
  });

  test("콜론 제목은 concept 쪽만 알린다", () => {
    const vault = repo();
    const src = source().replaceAll("상호 순위 융합 (논문)", "RRF: 순위 합치기 (논문)");
    expect(run(vault, write(vault, "wiki/sources/rrf.html", src)).some((finding) => finding.msg.includes("콜론"))).toBe(false);
    const concept = src.replace('content="source"', 'content="concept"').replaceAll("RRF: 순위 합치기 (논문)", "RRF: 순위 합치기");
    expect(run(vault, write(vault, "wiki/concepts/rrf-fusion.html", concept)).some((finding) => finding.msg.includes("콜론"))).toBe(true);
  });

  test("concept 쪽의 링크 없는 수치 줄과 근거에 없는 값", () => {
    const vault = repo();
    write(vault, "wiki/sources/rrf.html", source());
    let concept = source().replace('content="source"', 'content="concept"').replace('<meta name="kb:raw" content="20261026-rrf">\n', "")
      .replace('<h2 id="quotes">인용</h2>', '<h2 id="related">이어진 쪽</h2>');
    const body = '<p>RRF 의 MAP 은 .2145 다. <a href="../sources/rrf.html">RRF</a></p>\n'
      + "<p>링크 없이 .2145 라고 쓴 줄.</p>\n"
      + '<p>틀린 값 .2999 를 적었다. <a href="../sources/rrf.html">RRF</a></p>\n<h2 id="related">';
    concept = concept.replace('<h2 id="related">', body);
    const found = run(vault, write(vault, "wiki/concepts/rrf-fusion.html", concept));
    expect(found.some((finding) => finding.layer === "짜임" && finding.msg.includes("근거 링크 없는 수치 줄"))).toBe(true);
    expect(found.some((finding) => finding.layer === "원본" && finding.msg.includes("「.2999」"))).toBe(true);
    expect(found.some((finding) => finding.layer === "원본" && finding.msg.includes("「.2145」") && finding.msg.includes("이 줄·표가"))).toBe(false);
  });

  test("표 줄의 수는 계산한 값으로 치지 않는다", () => {
    const vault = repo();
    const text = source().replace('</ul>\n<h2 id="quotes">', '</ul>\n<table>\n<tr><td>.2145</td><td>.2016</td><td>.4161</td></tr>\n</table>\n<h2 id="quotes">');
    expect(run(vault, write(vault, "wiki/sources/rrf.html", text)).some((finding) => finding.msg.includes("「.4161」"))).toBe(true);
  });

  test("CLI — 쪽을 주면 그 쪽, 규칙 위반은 1 로 끝나고 위키 쪽이 아니면 2", async () => {
    const vault = repo();
    const page = write(vault, "wiki/sources/rrf.html", source());
    const good = await runCli(["wiki", "verify", page, "--vault", vault.root, "--format", "json"]);
    expect(good.code).toBe(0);
    expect(JSON.parse(good.stdout)).toEqual([]);
    write(vault, "wiki/sources/rrf.html", source().replace('<html lang="ko">', "<html>"));
    const bad = await runCli(["wiki", "verify", page, "--vault", vault.root]);
    expect(bad.code).toBe(1);
    expect(bad.stdout).toContain("error 규칙");
    const outside = await runCli(["wiki", "verify", join(vault.root, "raw", "20261026-rrf", "rrf.md"), "--vault", vault.root]);
    expect(outside.code).toBe(2);
  });
});
