import { describe, expect, test } from "bun:test";
import { COMMIT_PROMPT } from "../session/git-actions.ts";

describe("git-actions", () => {
  test("커밋 지시는 데스크톱과 같은 문장이다", () => {
    expect(COMMIT_PROMPT).toBe("Commit the working tree changes with a sensible message.");
  });
});
