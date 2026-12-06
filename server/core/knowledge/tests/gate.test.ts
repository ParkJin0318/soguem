import { describe, expect, test } from "bun:test";
import { mkdirSync, symlinkSync } from "node:fs";
import { join } from "node:path";
import { knowledgeDenial, knowledgeGate } from "../gate.ts";
import { KNOWLEDGE_SEARCH_TOOL } from "../tools.ts";
import { searchText } from "../../../../tools/src/app/knowledge-text.ts";
import { tempFolders } from "../../../tests/support/temp.ts";

const temp = tempFolders();

const vault = temp("knowledge-gate-");
const wiki = join(vault, "wiki");
mkdirSync(join(wiki, "concepts"), { recursive: true });
const alias = join(temp("knowledge-alias-"), "wiki-link");
symlinkSync(vault, alias);
const context = { roots: [wiki], hasWiki: true };

describe("관문 판정", () => {
  test("위키 경로를 가리키는 Grep·Glob 은 검색 전이면 거절하고 대신 할 일을 알린다", () => {
    const reason = knowledgeDenial("Grep", { pattern: "회의", path: join(wiki, "concepts") }, vault, false, context);
    expect(reason).toContain(KNOWLEDGE_SEARCH_TOOL);
    expect(knowledgeDenial("Glob", { pattern: "**/*.html", path: "wiki" }, vault, false, context)).toBeDefined();
  });

  test("셸의 grep·rg·find 도 위키 경로(절대·상대·별칭)면 거절한다", () => {
    expect(knowledgeDenial("Bash", { command: `rg -n "회의" ${wiki}` }, "/", false, context)).toBeDefined();
    expect(knowledgeDenial("Bash", { command: "grep -rn 결정 wiki/" }, vault, false, context)).toBeDefined();
    expect(knowledgeDenial("Bash", { command: `find ${alias}/wiki -name '*.html'` }, "/", false, context)).toBeDefined();
  });

  test("코드·다른 폴더 grep, 위키를 읽기만 하는 명령, 검색 뒤의 확인은 지나간다", () => {
    expect(knowledgeDenial("Grep", { pattern: "x", path: join(vault, "engine") }, vault, false, context)).toBeUndefined();
    expect(knowledgeDenial("Grep", { pattern: "x" }, vault, false, context)).toBeUndefined();
    expect(knowledgeDenial("Bash", { command: `cat ${wiki}/concepts/a.html` }, "/", false, context)).toBeUndefined();
    expect(knowledgeDenial("Bash", { command: "grep -rn x src/" }, vault, false, context)).toBeUndefined();
    expect(knowledgeDenial("Read", { file_path: join(wiki, "a.html") }, "/", false, context)).toBeUndefined();
    expect(knowledgeDenial("Grep", { pattern: "회의", path: wiki }, vault, true, context)).toBeUndefined();
  });

  const app = { roots: [], hasWiki: false, hasMeeting: true };
  const spool = "/Users/x/.cache/soguem-cli/out";

  test("미팅 안을 주제 낱말로 거르면 검색 전에 거절하고 within 과 끝까지 읽는 길을 알린다", () => {
    const meeting = knowledgeDenial("Bash", { command: "soguem meeting show A1B2C3D4 < /dev/null 2>&1 | grep -nE '결제|환불|쿠폰|로그인' | head -20" }, "/", false, app);
    expect(meeting).toContain("within: meeting:A1B2C3D4");
    expect(meeting).toContain("끝까지 Read");
    expect(knowledgeDenial("Bash", { command: "soguem meeting show 0F0E0D0C 2>&1 | grep -n 환불" }, "/", false, { ...app, via: "cli" }))
      .toContain("`soguem knowledge search <주제> --within meeting:0F0E0D0C`");
    expect(knowledgeDenial("Grep", { pattern: "배포 일정", path: `${spool}/meeting-show-1.md` }, "/", false, app)).toContain("within: meeting:<id 앞 8자>");
    expect(knowledgeDenial("Bash", { command: `grep -n '쿠폰' ${spool}/meeting-show-2026-11-09T06-34-36.md | cut -c1-220` }, "/", false, app)).toContain("within: meeting:");
  });

  test("머리로 고르는 grep, 빼기·세기, 주소 뽑기, 코드 grep, 검색 뒤, 미팅 소스가 없으면 지나간다", () => {
    for (const command of [
      "soguem meeting show A1B2C3D4 2>&1 | grep -n '^#'",
      "soguem meeting show A1B2C3D4 2>&1 | grep -c 환불",
      "soguem meeting show A1B2C3D4 2>&1 | grep -v 환불",
      "soguem meeting show A1B2C3D4 2>&1 | grep -o 'https\\?://[^ ]*'",
      "grep -rn 배포 app/src",
    ]) expect({ command, reason: knowledgeDenial("Bash", { command }, "/", false, app) }).toEqual({ command, reason: undefined });
    expect(knowledgeDenial("Bash", { command: "soguem meeting show A1B2C3D4 | grep 배포" }, "/", true, app)).toBeUndefined();
    expect(knowledgeDenial("Bash", { command: "soguem meeting show A1B2C3D4 | grep 배포" }, "/", false, { ...app, hasMeeting: false })).toBeUndefined();
  });

  test("위키 소스가 없으면 아무것도 막지 않는다", () => {
    const off = { roots: [wiki], hasWiki: false };
    expect(knowledgeDenial("Grep", { pattern: "x", path: wiki }, vault, false, off)).toBeUndefined();
  });
});

describe("세션의 관문", () => {
  test("검색을 부르면 그 턴 동안 grep 이 지나가고, 다음 턴에 다시 닫힌다", () => {
    const gate = knowledgeGate(() => context);
    const grep = { toolName: "Grep", input: { pattern: "회의", path: wiki }, cwd: vault };
    expect(gate.decide(grep)).toMatchObject({ kind: "deny" });
    expect(gate.decide({ toolName: KNOWLEDGE_SEARCH_TOOL, input: { query: "회의" } })).toBeUndefined();
    expect(gate.decide(grep)).toBeUndefined();
    gate.turnStarted?.();
    expect(gate.decide(grep)?.reason).toContain(KNOWLEDGE_SEARCH_TOOL);
    expect(gate.decide({ toolName: "Bash", input: { command: "soguem knowledge search 회의 -n 5" } })).toBeUndefined();
    expect(gate.decide(grep)).toBeUndefined();
  });

  test("관문은 세션마다 따로 턴을 센다", () => {
    const one = knowledgeGate(() => context);
    const two = knowledgeGate(() => context);
    const grep = { toolName: "Bash", input: { command: `rg 결정 ${wiki}` }, cwd: "/" };
    one.decide({ toolName: KNOWLEDGE_SEARCH_TOOL, input: { query: "결정" } });
    expect(one.decide(grep)).toBeUndefined();
    expect(two.decide(grep)).toMatchObject({ kind: "deny" });
  });
});

describe("결과 글", () => {
  test("머리에 방식과 건수, 줄마다 소스·절·id·읽을 곳·둘레 글", () => {
    const text = searchText("회의", {
      mode: "hybrid", reranked: true,
      hits: [{
        rank: 1, id: "wiki:wiki/a.html", source: "wiki", sourceLabel: "위키", title: "에이", heading: "에이 > 결정", snippet: "짧은", excerpt: "회의에서 정한 것",
        text: "본문", location: "/v/wiki/a.html",
      }],
    });
    expect(text).toBe("하이브리드 검색 · 재순위함 · 1건\n\n1. [위키] 에이 > 결정\n   id: wiki:wiki/a.html · 파일: /v/wiki/a.html\n   회의에서 정한 것");
    expect(searchText("x", { mode: "lexical", reranked: false, hits: [], note: "임베딩 모델이 없어 낱말로만 찾았습니다." }))
      .toBe("「x」에 맞는 문서가 없습니다. 임베딩 모델이 없어 낱말로만 찾았습니다.");
  });
});
