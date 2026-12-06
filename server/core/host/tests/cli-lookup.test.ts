import { describe, expect, test } from "bun:test";
import { pickByID } from "../cli-lookup.ts";

const ids = ["1A2B3C4D-0000-4000-8000-000000000001", "1A2B9999-0000-4000-8000-000000000002", "gh-ABC-12", "gh-ABC-123"];
const pick = (input: string) => pickByID(ids, input, (id) => id, "할일");

describe("pickByID", () => {
  test("전체 id 가 맞으면 앞부분이 겹치는 것이 있어도 그것이다", () => {
    expect(pick("gh-ABC-12")).toBe("gh-ABC-12");
  });

  test("앞부분은 대소문자를 무시하고 하나만 맞을 때 받는다", () => {
    expect(pick("1a2b3c4d")).toBe(ids[0]!);
    expect(pick(" 1A2B9 ")).toBe(ids[1]!);
  });

  test("여럿 맞으면 맞은 것을 보이고 더 길게 적으라고 한다", () => {
    expect(() => pick("1A2B")).toThrow(`할일 id 가 2개 맞습니다: ${ids[0]}, ${ids[1]} — 더 길게 적어 주십시오`);
  });

  test("4자보다 짧은 앞부분은 하나만 맞아도 받지 않는다", () => {
    expect(() => pick("jir")).toThrow("없는 할일 id 입니다: jir");
    expect(() => pickByID(["ABCDEF"], "AB", (id) => id, "미팅")).toThrow("없는 미팅 id 입니다: AB");
  });

  test("맞는 것이 없으면 없는 id 라고 한다", () => {
    expect(() => pick("FFFFFFFF")).toThrow("없는 할일 id 입니다: FFFFFFFF");
  });
});
