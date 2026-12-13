import { afterEach, describe, expect, test } from "bun:test";
import { mkdtempSync, realpathSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { agyAgent } from "@parkjin/agent-drivers";
import {
  checkpoint, planner, ranCommand, toolStep, userInput, writeAgyConversation, writeAgySubagent, writeAgySummaries,
} from "@parkjin/agent-drivers/testing";
import { LiveSessionController } from "../live-session-controller.ts";

const homes: string[] = [];
afterEach(() => {
  for (const home of homes.splice(0)) rmSync(home, { recursive: true, force: true });
});

function agyHome(): { home: string; root: string } {
  const home = realpathSync(mkdtempSync(join(tmpdir(), "soguem-agy-replay-")));
  homes.push(home);
  return { home, root: join(home, ".gemini", "antigravity-cli") };
}

const call = (name: string, args: Record<string, unknown>, id = "call-1") => ({ id, name, args });

describe("기록된 대화의 재생", () => {
  function conversation(): { home: string; root: string } {
    const made = agyHome();
    writeAgySummaries(made.root, [{ id: "main-1", title: "정렬 고치기", cwd: "/repo" }, { id: "child-1", title: "", cwd: "/repo", parent: "main-1" }]);
    writeAgyConversation(made.root, "main-1", [
      userInput("정렬을 고쳐 줘"),
      planner({ thinking: "먼저 읽는다", response: "읽어 보겠습니다" }),
      toolStep(call("read_file", { Path: "/repo/src/sort.ts" }, "c1"), { result: "본문" }),
      toolStep(call("run_command", { CommandLine: "bun test", toolSummary: "테스트" }, "c2"), { result: "3 pass", payload: ranCommand(0) }),
      toolStep(call("mcp_turn_update_plan", { items: [] }, "c3"), { result: "ok" }),
      checkpoint(),
      toolStep(call("invoke_subagent", { Role: "Explorer", TypeName: "research", Prompt: "찾아라" }, "c4"), { result: "ok" }),
      planner({ response: "고쳤습니다" }),
    ]);
    writeAgyConversation(made.root, "child-1", [
      userInput("찾아라"), planner({ thinking: "찾는 중", response: "찾았습니다" }),
      toolStep(call("run_command", { CommandLine: "rg sort" }, "k1"), { result: "x", payload: ranCommand(1) }),
    ]);
    writeAgySubagent(made.root, "main-1", "child-1", 6);
    return made;
  }

  test("읽은 것을 세션에 넣으면 대화가 선다 — 프로세스를 띄우지 않는다", () => {
    const { home } = conversation();
    const definition = agyAgent({ workspace: join(home, "workspace") });
    const controller = new LiveSessionController({
      id: "read-only",
      start: {
        agent: definition, open: { kind: "resume", sessionID: "main-1", replay: true },
        spec: { agent: "agy", cwd: "/repo", env: { HOME: home }, executable: "/nonexistent/agy", packs: [], mcpServers: [], additionalDirectories: [], bare: true },
      },
    });
    controller.replayRecorded(definition.sessions({ home }).read("main-1", "/repo")!);
    const items = controller.snapshot.items;
    expect(controller.snapshot.status.exitCode).toBeUndefined();
    const main = items.filter((item) => item.parentToolUseID === undefined && item.content.kind !== "notice").map((item) => (
      item.content.kind === "tool" ? `tool:${item.content.call.name}:${item.content.call.state}` : `${item.content.kind}:${"text" in item.content ? item.content.text : ""}`
    ));
    expect(main).toEqual([
      "user:정렬을 고쳐 줘", "thinking:먼저 읽는다", "assistant:읽어 보겠습니다", "tool:read_file:succeeded", "tool:run_command:succeeded",
      "tool:mcp__turn__update_plan:succeeded", "tool:invoke_subagent:succeeded", "assistant:\n\n고쳤습니다",
    ]);
    const nested = items.filter((item) => item.parentToolUseID === "c4").map((item) => item.content.kind);
    expect(nested).toEqual(["thinking", "assistant", "tool"]);
    expect(items.some((item) => (item.content.kind === "assistant" || item.content.kind === "thinking") && item.content.isStreaming)).toBe(false);
  });

});
