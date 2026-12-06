import { describe, expect, test } from "bun:test";
import { BROWSER_GATE_TOOL, GateHooks, gateCallFromHook, gateToolName, hookOutput, type GateCall } from "../gate/gate-hooks.ts";

describe("gateCallFromHook — Claude", () => {
  test("이름·입력·폴더를 그대로 쓴다", () => {
    expect(gateCallFromHook("claude", { tool_name: "Bash", tool_input: { command: "ls" }, cwd: "/w", tool_use_id: "t" }))
      .toEqual({ toolName: "Bash", input: { command: "ls" }, cwd: "/w" });
    expect(gateCallFromHook("claude", { tool_name: "mcp__jira__add_comment" })).toEqual({ toolName: "mcp__jira__add_comment", input: {} });
  });

  test("이름이 없으면 읽지 못한 것이다", () => {
    expect(gateCallFromHook("claude", { tool_input: {} })).toBeUndefined();
    expect(gateCallFromHook("claude", "not json")).toBeUndefined();
  });
});

describe("gateCallFromHook — agy", () => {
  const call = (name: string, args: Record<string, unknown>, cwd?: string): GateCall | undefined =>
    gateCallFromHook("agy", { hookEventName: "PreToolUse", toolCall: { name, args }, ...(cwd !== undefined ? { cwd } : {}) });

  test("셸 — run_command 의 CommandLine, 돌고 있는 셸에 넣는 send_command_input 의 Input 도 셸 판정을 받는다", () => {
    expect(call("run_command", { CommandLine: "gh pr comment 1 -b x", Cwd: "/repo", toolSummary: "요약" }, "/ws"))
      .toEqual({ toolName: "Bash", input: { command: "gh pr comment 1 -b x" }, cwd: "/repo" });
    expect(call("send_command_input", { Input: "y\n" }, "/ws")).toEqual({ toolName: "Bash", input: { command: "y\n" }, cwd: "/ws" });
  });

  test("찾기 — grep_search 는 Grep, find_by_name 은 Glob 이고 경로를 싣는다", () => {
    expect(call("grep_search", { Query: "회의", SearchPath: "/v/wiki" })).toEqual({ toolName: "Grep", input: { pattern: "회의", path: "/v/wiki" } });
    expect(call("find_by_name", { Pattern: "*.html", SearchDirectory: "/v/wiki" })).toEqual({ toolName: "Glob", input: { pattern: "*.html", path: "/v/wiki" } });
    expect(call("grep_search", { Query: "x" })).toEqual({ toolName: "Grep", input: { pattern: "x" } });
  });

  test("MCP 는 `mcp__<서버>__<도구>` 로 맞추고 agy 가 얹는 toolSummary 는 뺀다", () => {
    expect(call("mcp_turn_update_plan", { advance: true, toolSummary: "x" })).toEqual({ toolName: "mcp__turn__update_plan", input: { advance: true } });
    expect(call("mcp_slack_send_message", { text: "hi" })).toEqual({ toolName: "mcp__slack__send_message", input: { text: "hi" } });
  });

  test("브라우저 도구는 따로 가른다", () => {
    expect(call("browser_click", { selector: "#a" })?.toolName).toBe(BROWSER_GATE_TOOL);
    expect(gateToolName("agy", "browser_navigate")).toBe(BROWSER_GATE_TOOL);
    expect(gateToolName("agy", "view_file")).toBe("view_file");
    expect(gateToolName("claude", "Bash")).toBe("Bash");
  });

  test("도구 호출이 없으면 읽지 못한 것이다", () => {
    expect(gateCallFromHook("agy", { hookEventName: "PreToolUse" })).toBeUndefined();
  });
});

describe("hookOutput", () => {
  test("Claude 는 hookSpecificOutput 의 ask·deny, 끼어들지 않으면 빈 오브젝트", () => {
    expect(hookOutput("claude", { kind: "ask", reason: "발신" }))
      .toEqual({ hookSpecificOutput: { hookEventName: "PreToolUse", permissionDecision: "ask", permissionDecisionReason: "발신" } });
    expect(hookOutput("claude", { kind: "deny", reason: "막음" }))
      .toEqual({ hookSpecificOutput: { hookEventName: "PreToolUse", permissionDecision: "deny", permissionDecisionReason: "막음" } });
    expect(hookOutput("claude", undefined)).toEqual({});
  });

  test("agy 는 decision 의 force_ask·deny — 끼어들지 않으면 아무것도 내지 않는다(`{}` 는 거절로 읽는다)", () => {
    expect(hookOutput("agy", { kind: "ask", reason: "발신" })).toEqual({ decision: "force_ask", reason: "발신" });
    expect(hookOutput("agy", { kind: "deny", reason: "막음" })).toEqual({ decision: "deny", reason: "막음" });
    expect(hookOutput("agy", undefined)).toBeNull();
  });
});

describe("GateHooks", () => {
  test("건 열쇠의 판정으로 답하고, 물은 호출은 그 사유와 함께 알린다", () => {
    const hooks = new GateHooks();
    const asked: [string, string][] = [];
    hooks.register("k", {
      judge: (call) => (call.toolName === "Bash" ? { kind: "ask", reason: "발신" } : undefined),
      asked: (call, reason) => asked.push([call.toolName, reason]),
    });
    expect(hooks.answer("k", "claude", { tool_name: "Read", tool_input: {} })).toEqual({});
    expect(hooks.answer("k", "agy", { toolCall: { name: "run_command", args: { CommandLine: "gh pr comment" } } })).toEqual({ decision: "force_ask", reason: "발신" });
    expect(asked).toEqual([["Bash", "발신"]]);
  });

  test("모르는 열쇠·읽지 못한 입력·던진 판정은 묻는다 — 브라우저 도구는 판정 없이 묻는다", () => {
    const hooks = new GateHooks();
    let judged = 0;
    hooks.register("broken", { judge: () => { judged += 1; throw new Error("boom"); } });
    const ask = (output: unknown) => (output as { hookSpecificOutput: { permissionDecision: string; permissionDecisionReason: string } }).hookSpecificOutput;
    expect(ask(hooks.answer("nope", "claude", { tool_name: "Bash" })).permissionDecisionReason).toContain("찾지 못해");
    expect(ask(hooks.answer("broken", "claude", {})).permissionDecisionReason).toContain("읽지 못해");
    expect(ask(hooks.answer("broken", "claude", { tool_name: "Bash", tool_input: {} })).permissionDecision).toBe("ask");
    expect(hooks.answer("broken", "agy", { toolCall: { name: "browser_click", args: {} } })).toMatchObject({ decision: "force_ask" });
    expect(judged).toBe(1);
  });

  test("뗀 열쇠는 모르는 열쇠다 — 같은 열쇠를 다시 건 뒤의 옛 해제는 새 항목을 떼지 않는다", () => {
    const hooks = new GateHooks();
    const off = hooks.register("k", { judge: () => undefined });
    hooks.register("k", { judge: () => ({ kind: "deny", reason: "새 것" }) });
    off();
    expect(hooks.answer("k", "agy", { toolCall: { name: "view_file", args: {} } })).toEqual({ decision: "deny", reason: "새 것" });
  });
});
