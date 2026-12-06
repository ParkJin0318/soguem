import { describe, expect, test } from "bun:test";
import { applyFields, displayWidth, getPath, renderMarkdownTable, renderTable, spoolName, truncate } from "../src/core/output.ts";

describe("applyFields", () => {
  test("점 경로로 중첩 필드를 뽑는다", () => {
    const issue = { key: "ABC-1", fields: { status: { name: "진행 중" }, summary: "요약" } };
    expect(applyFields(issue, ["key", "fields.status.name"])).toEqual({
      key: "ABC-1",
      "fields.status.name": "진행 중",
    });
  });

  test("배열에도 적용된다", () => {
    const rows = [{ a: 1, b: 2 }, { a: 3, b: 4 }];
    expect(applyFields(rows, ["a"])).toEqual([{ a: 1 }, { a: 3 }]);
  });

  test("fields가 없으면 원본을 그대로 돌려준다", () => {
    const obj = { a: 1 };
    expect(applyFields(obj, undefined)).toBe(obj);
  });

  test("없는 경로는 조용히 생략한다", () => {
    expect(applyFields({ a: 1 }, ["a", "b.c"])).toEqual({ a: 1 });
  });
});

describe("getPath", () => {
  test("중간이 null이면 undefined", () => {
    expect(getPath({ a: null }, "a.b.c")).toBeUndefined();
  });
});

describe("displayWidth / truncate", () => {
  test("한글은 2칸으로 센다", () => {
    expect(displayWidth("가나")).toBe(4);
    expect(displayWidth("ab")).toBe(2);
  });

  test("truncate는 표시 폭 기준으로 자른다", () => {
    expect(displayWidth(truncate("가나다라마", 6))).toBeLessThanOrEqual(6);
    expect(truncate("가나다라마", 6)).toEndWith("…");
  });

  test("짧은 문자열은 그대로 둔다", () => {
    expect(truncate("abc", 10)).toBe("abc");
  });
});

describe("renderTable", () => {
  test("한글이 섞여도 컬럼 폭이 어긋나지 않는다", () => {
    const table = renderTable([
      { key: "ABC-1", summary: "한글 제목" },
      { key: "ABC-22", summary: "ascii" },
    ]);
    const [header, , row1, row2] = table.split("\n");
    expect(displayWidth(row1!)).toBe(displayWidth(row2!));
    expect(displayWidth(header!)).toBe(displayWidth(row1!));
  });

  test("빈 결과를 명시한다", () => {
    expect(renderTable([])).toBe("(결과 없음)");
  });

  test("개행은 셀 안에서 공백으로 접는다", () => {
    expect(renderTable([{ a: "1\n2" }])).toContain("1 2");
  });
});

describe("renderMarkdownTable", () => {
  test("파이프를 이스케이프한다", () => {
    expect(renderMarkdownTable([{ a: "x|y" }])).toContain("x\\|y");
  });
});

describe("스풀 파일 이름", () => {
  test("같은 밀리초·같은 프로세스에서 두 번 써도 이름이 갈린다 — 밀리초·pid·순번", () => {
    const at = new Date("2026-11-12T03:04:05.678Z");
    const first = spoolName("docs-get", "md", at, 4242);
    const second = spoolName("docs-get", "md", at, 4242);
    expect(first).toMatch(/^docs-get-2026-11-12T03-04-05-678Z?-4242-\d+\.md$/);
    expect(second).not.toBe(first);
    expect(spoolName("docs-get", "md", at, 4343)).toContain("-4343-");
  });
});
