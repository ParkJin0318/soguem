import { describe, expect, test } from "bun:test";
import { adoptSaved, deepEqual, edit, isDirty } from "./draft.ts";

interface Sample {
  path: string;
  repos: { path: string; channel: string }[];
  live: boolean;
}

const saved: Sample = { path: "/a", repos: [{ path: "/r", channel: "" }], live: true };

describe("deepEqual", () => {
  test("키 순서는 보지 않고 값·배열 순서는 본다", () => {
    expect(deepEqual({ a: 1, b: [1, 2] }, { b: [1, 2], a: 1 })).toBe(true);
    expect(deepEqual({ a: 1, b: [1, 2] }, { a: 1, b: [2, 1] })).toBe(false);
    expect(deepEqual({ a: 1 }, { a: 1, b: 2 })).toBe(false);
    expect(deepEqual({ a: 1, b: undefined }, { a: 1 })).toBe(true);
    expect(deepEqual([], {})).toBe(false);
    expect(deepEqual(null, {})).toBe(false);
  });
});

describe("초안", () => {
  test("처음 받은 값은 초안이 되고 깨끗하다", () => {
    const state = adoptSaved(undefined, saved);
    expect(state.draft).toEqual(saved);
    expect(isDirty(state)).toBe(false);
  });

  test("고치면 더러워지고, 되돌리면 다시 깨끗하다", () => {
    const state = adoptSaved(undefined, saved);
    const edited = edit(state, (draft) => ({ ...draft, repos: [...draft.repos, { path: "", channel: "" }] }));
    expect(isDirty(edited)).toBe(true);
    expect(isDirty(edit(edited, (draft) => ({ ...draft, repos: draft.repos.slice(0, 1) })))).toBe(false);
  });

  test("손대지 않은 초안은 새로 내려온 값을 따라간다", () => {
    const next = { ...saved, path: "/b" };
    expect(adoptSaved(adoptSaved(undefined, saved), next)).toEqual({ base: next, draft: next });
  });

  test("편집 중인 초안은 새 값이 내려와도 남는다", () => {
    const edited = edit(adoptSaved(undefined, saved), (draft) => ({ ...draft, live: false }));
    const after = adoptSaved(edited, { ...saved, path: "/b" });
    expect(after.draft.live).toBe(false);
    expect(after.draft.path).toBe("/a");
    expect(isDirty(after)).toBe(true);
  });

  test("저장한 값이 그대로 내려오면 깨끗해진다", () => {
    const edited = edit(adoptSaved(undefined, saved), (draft) => ({ ...draft, live: false }));
    const after = adoptSaved(edited, { ...edited.draft });
    expect(isDirty(after)).toBe(false);
  });
});
