import { describe, expect, test } from "bun:test";
import {
  clampFrameHeight, generatedTable, generatedUIContent, genuiQualifiedName, genuiToolName, openLinkURL,
  partialObjectFields, previewBody, previewStyles, sendPromptText,
} from "../session/generated-ui.ts";
import { ToolCatalog } from "../session/tool-catalog.ts";
import type { ConversationItem, ToolCall } from "../session/conversation-model.ts";
import { TranscriptLayout } from "../session/transcript-layout.ts";

const call = (name: string, patch: Partial<ToolCall> = {}): ToolCall => ({
  toolUseID: `id-${name}`, name, input: {}, partialInput: "", state: "succeeded", ...patch,
});

describe("부분 JSON", () => {
  test("닫히지 않은 문자열도 온 데까지 준다", () => {
    const fields = partialObjectFields('{"initialHeight": 320, "css": "body{color:red}", "html": "<div>안녕');
    expect(fields.get("initialHeight")).toEqual({ kind: "number", value: 320, complete: true });
    expect(fields.get("css")).toEqual({ kind: "string", value: "body{color:red}", complete: true });
    expect(fields.get("html")).toEqual({ kind: "string", value: "<div>안녕", complete: false });
  });

  test("끊긴 이스케이프는 다음 조각까지 값에 넣지 않는다", () => {
    expect(partialObjectFields('{"html":"a\\').get("html")).toEqual({ kind: "string", value: "a", complete: false });
    expect(partialObjectFields('{"html":"a\\u00').get("html")).toEqual({ kind: "string", value: "a", complete: false });
    expect(partialObjectFields('{"html":"a\\n\\"b\\u00e9').get("html")).toEqual({ kind: "string", value: 'a\n"bé', complete: false });
  });

  test("짝을 못 만난 상위 대리 문자는 뺀다", () => {
    expect(partialObjectFields('{"html":"x\\ud83d').get("html")).toEqual({ kind: "string", value: "x", complete: false });
    expect(partialObjectFields('{"html":"x\\ud83d\\ude00"').get("html")).toEqual({ kind: "string", value: "x😀", complete: true });
  });

  test("문자열 배열은 닫힌 항목만 싣는다", () => {
    const fields = partialObjectFields('{"jsExpressions": ["init()", "draw(1)", "dra');
    expect(fields.get("jsExpressions")).toEqual({ kind: "array", items: ["init()", "draw(1)"], complete: false });
    expect(partialObjectFields('{"a": ["x"], "b": 1}').get("a")).toEqual({ kind: "array", items: ["x"], complete: true });
  });

  test("구분자가 오기 전의 수는 끝난 것이 아니다", () => {
    expect(partialObjectFields('{"initialHeight": 12').get("initialHeight")).toEqual({ kind: "number", value: 12, complete: false });
    expect(partialObjectFields('{"initialHeight": 120}').get("initialHeight")).toEqual({ kind: "number", value: 120, complete: true });
  });

  test("모르는 모양의 값은 건너뛰고 뒤 필드를 읽는다", () => {
    const fields = partialObjectFields('{"extra": {"a": [1, {"b": "}"}]}, "flag": true, "css": "x"}');
    expect(fields.get("extra")).toEqual({ kind: "other", complete: true });
    expect(fields.get("css")).toEqual({ kind: "string", value: "x", complete: true });
  });

  test("오브젝트가 아니거나 비었으면 빈 표다", () => {
    expect(partialObjectFields("").size).toBe(0);
    expect(partialObjectFields("[1,2]").size).toBe(0);
    expect(partialObjectFields('{"cs').size).toBe(0);
  });

  test("큰 문자열을 자르지 않는다", () => {
    const big = "x".repeat(200_000);
    const field = partialObjectFields(`{"html":"${big}`).get("html");
    expect(field?.kind === "string" ? field.value.length : 0).toBe(200_000);
  });
});

describe("생성 UI 내용", () => {
  test("흘러오는 중에는 닫힌 필드와 열린 필드를 가른다", () => {
    const content = generatedUIContent({
      state: "composing", input: {},
      partialInput: '{"initialHeight": 480, "placeholderMessages": ["그리는 중"], "css": ".a{}", "html": "<p>가',
    });
    expect(content).toMatchObject({
      initialHeight: 480, placeholderMessages: ["그리는 중"], css: ".a{}", cssComplete: true,
      html: "<p>가", htmlComplete: false, jsFunctionsComplete: false, jsExpressionsComplete: false, generating: true,
    });
  });

  test("뒤 필드가 시작됐으면 건너뛴 앞 필드는 닫힌 것으로 본다", () => {
    const content = generatedUIContent({ state: "composing", input: {}, partialInput: '{"html": "<p>a</p>", "jsExpressions": ["go()"' });
    expect(content.cssComplete).toBe(true);
    expect(content.htmlComplete).toBe(true);
    expect(content.jsFunctionsComplete).toBe(true);
    expect(content.jsExpressions).toEqual(["go()"]);
    expect(content.jsExpressionsComplete).toBe(false);
  });

  test("인자가 닫히면 입력을 그대로 읽는다", () => {
    const content = generatedUIContent({
      state: "running", partialInput: "",
      input: { initialHeight: 99999, css: "a{}", html: "<b>x</b>", jsFunctions: "function f(){}", jsExpressions: ["f()", 3] },
    });
    expect(content).toEqual({
      initialHeight: 4000, placeholderMessages: [], css: "a{}", cssComplete: true, html: "<b>x</b>", htmlComplete: true,
      jsFunctions: "function f(){}", jsFunctionsComplete: true, jsExpressions: ["f()"], jsExpressionsComplete: true, generating: false,
    });
  });

  test("높이는 50~4000 으로 자르고 수가 아니면 버린다", () => {
    expect(clampFrameHeight(10)).toBe(50);
    expect(clampFrameHeight(123.2)).toBe(124);
    expect(clampFrameHeight(1e9)).toBe(4000);
    expect(clampFrameHeight(Number.NaN)).toBeUndefined();
    expect(clampFrameHeight("300")).toBeUndefined();
  });
});

describe("미리보기 HTML", () => {
  test("쓰다 만 태그와 엔티티를 뺀다", () => {
    expect(previewBody("<p>a</p><div cla")).toBe("<p>a</p>");
    expect(previewBody("<p>a &am")).toBe("<p>a ");
  });

  test("style·script·head 는 닫혔든 아니든 뺀다", () => {
    expect(previewBody("<style>a{}</style><p>x</p><script>alert(1)</script>")).toBe("<p>x</p>");
    expect(previewBody("<p>x</p><script>var a = 1; ")).toBe("<p>x</p>");
    expect(previewBody("<head><title>t</title></head><p>y</p>")).toBe("<p>y</p>");
  });

  test("body 가 있으면 그 안만 남긴다", () => {
    expect(previewBody("<html><body class='x'><p>z</p></body></html>")).toBe("<p>z</p>");
  });

  test("닫힌 style 블록만 머리로 뽑는다", () => {
    expect(previewStyles("<style>a{}</style><p/><style>b{")).toBe("<style>a{}</style>");
  });
});

describe("표", () => {
  const base = { title: "요금제", columns: ["이름", "가격"], rows: [["기본", 10], ["프로", "30"]], source: "예시 값" };

  test("칸을 글자로 바꿔 돌려준다", () => {
    expect(generatedTable(base)).toEqual({
      table: { title: "요금제", columns: ["이름", "가격"], rows: [["기본", "10"], ["프로", "30"]], source: "예시 값" },
    });
  });

  test("출처가 없으면 거절한다", () => {
    expect(generatedTable({ ...base, source: "  " })).toHaveProperty("error");
  });

  test("행의 칸 수가 열 수와 다르면 거절한다", () => {
    const result = generatedTable({ ...base, rows: [["기본"]] });
    expect("error" in result && result.error).toContain("rows[0]");
  });

  test("12열·200행을 넘으면 거절한다", () => {
    const columns = Array.from({ length: 13 }, (_, index) => `c${index}`);
    expect(generatedTable({ ...base, columns, rows: [] })).toHaveProperty("error");
    const rows = Array.from({ length: 201 }, () => ["a", "b"]);
    expect(generatedTable({ ...base, rows })).toHaveProperty("error");
  });

  test("칸에 오브젝트가 오면 거절한다", () => {
    expect(generatedTable({ ...base, rows: [["a", { html: "<b>" }]] })).toHaveProperty("error");
  });
});

describe("프레임 → 호스트 호출 검증", () => {
  test("sendPrompt 는 공백을 떼고 1~4,000자만 받는다", () => {
    expect(sendPromptText({ text: "  다음 단계  " })).toBe("다음 단계");
    expect(sendPromptText({ text: "   " })).toBeUndefined();
    expect(sendPromptText({ text: "x".repeat(4001) })).toBeUndefined();
    expect(sendPromptText({ text: 3 })).toBeUndefined();
    expect(sendPromptText(undefined)).toBeUndefined();
  });

  test("openLink 는 https 만 받는다", () => {
    expect(openLinkURL({ url: "https://www.usgs.gov/a?b=1" })).toBe("https://www.usgs.gov/a?b=1");
    expect(openLinkURL({ url: "http://example.com" })).toBeUndefined();
    expect(openLinkURL({ url: "javascript:alert(1)" })).toBeUndefined();
    expect(openLinkURL({ url: "file:///etc/passwd" })).toBeUndefined();
    expect(openLinkURL({ url: "not a url" })).toBeUndefined();
  });
});

describe("도구 표시와 묶음", () => {
  test("생성 UI 도구는 이름으로 가른다", () => {
    expect(genuiToolName("mcp__genui__render_table")).toBe("render_table");
    expect(genuiToolName("mcp__soguem__mark_stage")).toBeUndefined();
    expect(genuiQualifiedName("generateSandboxedUi")).toBe("mcp__genui__generateSandboxedUi");
    expect(ToolCatalog.display(call("mcp__genui__generateSandboxedUi")).body).toBe("generatedUI");
    expect(ToolCatalog.display(call("mcp__genui__render_table", { input: { title: "요금제" } }))).toMatchObject({ body: "table", target: "요금제" });
    expect(ToolCatalog.display(call("mcp__genui__get_trip_stop_images")).body).toBe("generic");
    expect(ToolCatalog.display(call("mcp__other__generateSandboxedUi")).body).toBe("generic");
  });

  test("답의 본문은 도구 묶음에 접히지 않는다", () => {
    const item = (id: string, toolCall: ToolCall): ConversationItem => ({ id, content: { kind: "tool", call: toolCall } } as ConversationItem);
    const items = [
      item("1", call("Read", { input: { file_path: "/a.ts" } })),
      item("2", call("Grep", { input: { pattern: "x" } })),
      item("3", call("mcp__genui__generateSandboxedUi")),
      item("4", call("Read", { input: { file_path: "/b.ts" } })),
    ];
    const rows = TranscriptLayout.rows(items, new Set());
    expect(rows.map((row) => row.kind)).toEqual(["toolGroup", "item", "item"]);
    expect(rows[1]).toMatchObject({ kind: "item", item: { id: "3" } });
  });
});
