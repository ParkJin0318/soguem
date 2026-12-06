import { afterAll, describe, expect, test } from "bun:test";
import { GateHooks } from "../../../../drivers/index.ts";
import { runGates } from "../extensions.ts";
import { sendGate } from "../send-gate.ts";

const KEY = "send-gate-test";
const unregister = GateHooks.shared.register(KEY, { judge: (call) => runGates([sendGate()], call) });
afterAll(unregister);

function claude(input: Record<string, unknown>): unknown {
  return GateHooks.shared.answer(KEY, "claude", { hook_event_name: "PreToolUse", ...input });
}

function agy(name: string, args: Record<string, unknown>): unknown {
  return GateHooks.shared.answer(KEY, "agy", { hookEventName: "PreToolUse", toolCall: { name, args } });
}

const SEND = { tool_name: "Bash", tool_input: { command: "gh pr comment 12 --body-file -" } };

describe("발신 관문", () => {
  test("발신 명령은 권한 창으로 묻는다 — 건너뛰기가 아닌 모드", () => {
    for (const mode of ["default", "acceptEdits", "auto", "plan", undefined]) {
      const output = claude({ ...SEND, ...(mode === undefined ? {} : { permission_mode: mode }) });
      expect(output, String(mode)).toMatchObject({ hookSpecificOutput: { permissionDecision: "ask" } });
    }
  });

  test("권한 건너뛰기에서는 끼어들지 않는다 — 발신 명령·발신 MCP·Artifact 답글 모두", () => {
    expect(claude({ ...SEND, permission_mode: "bypassPermissions" })).toEqual({});
    expect(claude({ tool_name: "mcp__slack__send_message", tool_input: {}, permission_mode: "bypassPermissions" })).toEqual({});
    expect(claude({ tool_name: "ArtifactComments", tool_input: { action: "reply" }, permission_mode: "bypassPermissions" })).toEqual({});
  });

  test("발신이 아닌 호출은 어느 모드에서도 끼어들지 않는다", () => {
    expect(claude({ tool_name: "Bash", tool_input: { command: "git status" }, permission_mode: "default" })).toEqual({});
  });

  test("agy 에는 건너뛰기 모드가 없다 — 훅 입력에 모드가 없어 발신은 늘 묻고, 끼어들지 않을 때는 빈 출력이다", () => {
    expect(agy("run_command", { CommandLine: "gh pr comment 12 --body x" })).toMatchObject({ decision: "force_ask" });
    expect(agy("run_command", { CommandLine: "git status" })).toBeNull();
  });
});
