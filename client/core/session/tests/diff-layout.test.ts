import { describe, expect, test } from "bun:test";
import { splitRows } from "../diff-layout.ts";
import type { DiffLine } from "../../../../shared/session/tool-presentation.ts";

const line = (id: number, kind: DiffLine["kind"], text: string): DiffLine => ({ id, kind, text });

describe("splitRows", () => {
  test("지운 줄과 더한 줄을 같은 높이로 짝짓고, 남는 쪽은 빈칸이다", () => {
    const rows = splitRows([
      line(0, "context", "keep"), line(1, "removed", "a"), line(2, "removed", "b"), line(3, "added", "A"),
      line(4, "gap", ""), line(5, "added", "new"),
    ]);
    expect(rows.map((row) => [row.left?.text, row.right?.text, row.gap !== undefined])).toEqual([
      ["keep", "keep", false], ["a", "A", false], ["b", undefined, false], [undefined, undefined, true], [undefined, "new", false],
    ]);
  });
});
