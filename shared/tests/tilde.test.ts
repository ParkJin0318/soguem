import { describe, expect, test } from "bun:test";
import { tildeExpanded } from "../strings.ts";

describe("물결표 펴기", () => {
  const home = "/Users/dev";

  test("`~` 와 `~/…` 만 홈으로 편다", () => {
    expect(tildeExpanded("~", home)).toBe("/Users/dev");
    expect(tildeExpanded("~/work/repo", home)).toBe("/Users/dev/work/repo");
    expect(tildeExpanded("~/", home)).toBe("/Users/dev/");
  });

  test("다른 사용자의 홈·가운데의 물결표·절대와 상대 경로는 그대로 둔다", () => {
    for (const path of ["~other/work", "/tmp/~/x", "a/~", "/abs", "rel/path", ""]) expect(tildeExpanded(path, home)).toBe(path);
  });
});
