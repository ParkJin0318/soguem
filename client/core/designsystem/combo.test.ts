import { describe, expect, test } from "bun:test";
import { filterComboOptions, steppedIndex, type ComboOption } from "./combo.ts";

const OPTIONS: ComboOption[] = [
  { value: "review-rules", detail: "PR 을 등급으로 가른다", group: "전역" },
  { value: "write-reply", detail: "답글 문체", group: "전역" },
  { value: "tools:atlassian", detail: "Confluence 페이지를 읽는다", group: "tools" },
];

describe("고를 수 있는 입력의 후보 좁히기", () => {
  test("빈 글자는 전부를 그대로 둔다", () => {
    expect(filterComboOptions(OPTIONS, "  ")).toEqual(OPTIONS);
  });

  test("값과 설명 어느 쪽에 들어 있어도 남고 순서는 바뀌지 않는다", () => {
    expect(filterComboOptions(OPTIONS, "RE").map((option) => option.value)).toEqual(["review-rules", "write-reply"]);
    expect(filterComboOptions(OPTIONS, "confluence").map((option) => option.value)).toEqual(["tools:atlassian"]);
    expect(filterComboOptions(OPTIONS, "없는 글자")).toEqual([]);
  });

  test("풀어 쓴 한글(NFD)로 적어도 찾는다", () => {
    expect(filterComboOptions(OPTIONS, "등급".normalize("NFD")).map((option) => option.value)).toEqual(["review-rules"]);
  });
});

describe("후보 사이 옮기기", () => {
  test("고른 줄이 없으면 방향에 따라 첫 줄이나 끝 줄에서 시작한다", () => {
    expect(steppedIndex(-1, 3, 1)).toBe(0);
    expect(steppedIndex(-1, 3, -1)).toBe(2);
  });

  test("끝에서 넘어가면 반대쪽으로 돈다", () => {
    expect(steppedIndex(2, 3, 1)).toBe(0);
    expect(steppedIndex(0, 3, -1)).toBe(2);
    expect(steppedIndex(1, 3, 1)).toBe(2);
  });

  test("후보가 없으면 고를 줄도 없다", () => {
    expect(steppedIndex(0, 0, 1)).toBe(-1);
  });
});
