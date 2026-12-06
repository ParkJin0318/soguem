import { describe, expect, test } from "bun:test";
import { hookField, preToolUseOutput } from "../../bridge/pre-tool-use.ts";

describe("hookField — 훅 입력에서 글 하나", () => {
  const input = { tool_name: "Bash", cwd: "/repo", tool_input: { command: "ls", timeout: 5, nested: { path: "/a" } } };

  test("맨 위와 tool_input 아래의 글을 길로 읽는다", () => {
    expect(hookField(input, "tool_name")).toBe("Bash");
    expect(hookField(input, "cwd")).toBe("/repo");
    expect(hookField(input, "tool_input", "command")).toBe("ls");
    expect(hookField(input, "tool_input", "nested", "path")).toBe("/a");
  });

  test("없는 키·글이 아닌 값·오브젝트가 아닌 길은 undefined", () => {
    expect(hookField(input, "tool_input", "file_path")).toBeUndefined();
    expect(hookField(input, "tool_input", "timeout")).toBeUndefined();
    expect(hookField(input, "tool_input")).toBeUndefined();
    expect(hookField(input, "tool_name", "length")).toBeUndefined();
    expect(hookField(undefined, "tool_name")).toBeUndefined();
    expect(hookField(null, "tool_input", "command")).toBeUndefined();
    expect(hookField("Bash", "tool_name")).toBeUndefined();
  });
});

describe("preToolUseOutput — SDK 에 돌려주는 답", () => {
  test("결정과 사유를 PreToolUse 의 자리에 싣는다", () => {
    for (const decision of ["ask", "allow", "deny"] as const) {
      expect(preToolUseOutput(decision, "까닭")).toEqual({
        hookSpecificOutput: { hookEventName: "PreToolUse", permissionDecision: decision, permissionDecisionReason: "까닭" },
      });
    }
  });
});
