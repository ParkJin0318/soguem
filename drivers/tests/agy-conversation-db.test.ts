import { afterEach, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { JSONObject } from "../../shared/session/json-value.ts";
import { agyAgent } from "../agy/agent.ts";
import { decodeSessionUpdate } from "../agy/stdio-decode.ts";
import { agyConversationPath, agyReplayEntries, agySubagentSpawns, agyToolResults, readAgySteps } from "../agy/conversation-db.ts";
import { protoFields, protoMessage, protoMessages, protoNumber, protoStringMap, protoText, protoTexts, protoTimestamp } from "../agy/proto-wire.ts";
import { agySessionStore, readAgyTranscript } from "../agy/store.ts";
import { LiveSessionController } from "../session/live-session-controller.ts";
import {
  bytes, checkpoint, errorMessage, fileEdit, mcpAnswer, message, num, planner, ranCommand, toolStep, userInput, userItems, writeAgyConversation,
  writeAgySubagent, writeAgySummaries, type FakeStep,
} from "./fake-agy-conversation.ts";

const homes: string[] = [];
afterEach(() => {
  for (const home of homes.splice(0)) rmSync(home, { recursive: true, force: true });
});

function agyHome(): { home: string; root: string } {
  const home = realpathSync(mkdtempSync(join(tmpdir(), "soguem-agy-db-")));
  homes.push(home);
  return { home, root: join(home, ".gemini", "antigravity-cli") };
}

function replay(steps: FakeStep[], cwd = "/repo"): (JSONObject | "checkpoint")[] {
  const { root } = agyHome();
  const rows = readAgySteps(writeAgyConversation(root, "c1", steps))!;
  return agyReplayEntries(rows, cwd).map((entry) => (entry.kind === "checkpoint" ? "checkpoint" : entry.update));
}

const call = (name: string, args: Record<string, unknown>, id = "call-1") => ({ id, name, args });

describe("proto 의 선 풀이", () => {
  test("수·글·안쪽 메시지·되풀이 칸을 읽고 모르는 칸은 건너뛴다", () => {
    const encoded = message(
      num(1, 132), bytes(2, "글"), bytes(3, message(bytes(1, "안"), num(2, 300))), bytes(4, "하나"), bytes(4, "둘"),
      bytes(7, message(bytes(1, "k"), bytes(2, "v"))), bytes(8, message(num(1, 1_795_592_702), num(2, 97_455_000))),
    );
    const fields = protoFields(encoded);
    expect(protoNumber(fields, 1)).toBe(132);
    expect(protoText(fields, 2)).toBe("글");
    expect(protoText(protoMessage(fields, 3), 1)).toBe("안");
    expect(protoNumber(protoMessage(fields, 3), 2)).toBe(300);
    expect(protoTexts(fields, 4)).toEqual(["하나", "둘"]);
    expect(protoMessages(fields, 4)).toHaveLength(2);
    expect(protoStringMap(fields, 7)).toEqual([["k", "v"]]);
    expect(protoTimestamp(fields, 8)).toBe(1_795_592_702_097);
    expect(protoText(fields, 99)).toBeUndefined();
    expect(protoNumber(fields, 99)).toBeUndefined();
    expect(protoMessage(fields, 99)).toEqual([]);
  });

  test("깨진 바이트는 던지지 않고 거기까지 읽은 것을 낸다", () => {
    const whole = message(num(1, 5), bytes(2, "온전한 글"));
    expect(protoFields(whole.subarray(0, whole.length - 3)).map((field) => field.number)).toEqual([1]);
    expect(protoFields(Uint8Array.from([0xff, 0xff, 0xff]))).toEqual([]);
    expect(protoFields(undefined)).toEqual([]);
    expect(protoFields(null)).toEqual([]);
    const fixed = Uint8Array.from([(1 << 3) | 1, 1, 0, 0, 0, 0, 0, 0, 0, (2 << 3) | 5, 2, 0, 0, 0]);
    expect(protoFields(fixed).map((field) => [field.number, Number(field.value)])).toEqual([[1, 1], [2, 2]]);
  });
});

describe("단계를 다시 흘려 받는 갱신으로", () => {
  test("사람 턴·생각·답 — 한 턴의 둘째 답부터는 앞에 빈 줄을 둔다", () => {
    expect(replay([
      userInput("정렬을 고쳐 줘"),
      planner({ thinking: "먼저 읽는다", response: "읽어 보겠습니다" }),
      planner({ thinking: "고친다" }),
      planner({ response: "고쳤습니다" }),
      userInput("고마워"),
      planner({ response: "네" }),
    ])).toEqual([
      { sessionUpdate: "user_message_chunk", content: { type: "text", text: "정렬을 고쳐 줘" } },
      { sessionUpdate: "agent_thought_chunk", content: { type: "text", text: "먼저 읽는다" } },
      { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "읽어 보겠습니다" } },
      { sessionUpdate: "agent_thought_chunk", content: { type: "text", text: "고친다" } },
      { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "\n\n고쳤습니다" } },
      { sessionUpdate: "user_message_chunk", content: { type: "text", text: "고마워" } },
      { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "네" } },
    ]);
  });

  test("사람 턴의 조각 — 글은 글로, 첨부한 파일·폴더는 링크로, 슬래시 명령은 `/이름` 으로 낸다. 끼워 넣은 글은 내지 않는다", () => {
    expect(replay([
      userItems("이 파일을 봐 줘@[/repo/note.txt]@[/repo/src]", [
        { text: "이 파일을 봐 줘" }, { file: "file:///repo/note.txt" }, { directory: "file:///repo/src" }, { embedded: "편집기의 내용" },
      ]),
      userItems("/plan 계획부터", [{ command: "plan" }, { text: " 계획부터" }]),
      userInput("통째의 글"),
    ])).toEqual([
      { sessionUpdate: "user_message_chunk", content: { type: "text", text: "이 파일을 봐 줘" } },
      { sessionUpdate: "user_message_chunk", content: { type: "resource_link", uri: "file:///repo/note.txt", name: "note.txt" } },
      { sessionUpdate: "user_message_chunk", content: { type: "resource_link", uri: "file:///repo/src", name: "src/" } },
      { sessionUpdate: "user_message_chunk", content: { type: "text", text: "/plan" } },
      { sessionUpdate: "user_message_chunk", content: { type: "text", text: " 계획부터" } },
      { sessionUpdate: "user_message_chunk", content: { type: "text", text: "통째의 글" } },
    ]);
  });

  test("명령 — 결과의 글이 출력이고 종료 코드는 값에서 읽는다(0 은 선에 적히지 않는다)", () => {
    const args = { CommandLine: "bun test", WaitMsBeforeAsync: 5000, toolSummary: "테스트" };
    const [passed, failed] = replay([
      toolStep(call("run_command", args), { result: "3 pass", payload: ranCommand(0) }),
      toolStep(call("run_command", args, "call-2"), { result: "1 fail", payload: ranCommand(2) }),
    ]);
    expect(passed).toEqual({
      sessionUpdate: "tool_call", toolCallId: "call-1", name: "run_command", args, rawInput: args, status: "completed", kind: "execute", title: "bun test",
      rawOutput: { output: "3 pass", exit_code: 0 }, content: [{ type: "content", content: { type: "text", text: "3 pass" } }],
    });
    expect(failed).toMatchObject({ toolCallId: "call-2", status: "completed", rawOutput: { output: "1 fail", exit_code: 2 } });
  });

  test("끊긴 명령은 빈 출력이고, 오류로 끝난 호출은 오류의 글이 결과다(앞뒤 빈칸은 뗀다)", () => {
    const [cancelled, denied, missing, pending, running] = replay([
      toolStep(call("run_command", { CommandLine: "sleep 40" }), { status: 6 }),
      toolStep(call("run_command", { CommandLine: "gh pr comment 1" }, "call-2"), { status: 7, error: "tool call denied by pre-tool hook: " }),
      toolStep(call("read_file", { Path: "/repo/none.ts" }, "call-3"), { status: 7, error: "file does not exist" }),
      toolStep(call("search_web", { query: "멈춘 검색" }, "call-4"), { status: 1 }),
      toolStep(call("run_command", { CommandLine: "bun test" }, "call-5"), { status: 2 }),
    ]);
    expect(pending).toMatchObject({ status: "failed", kind: "search" });
    expect(pending).not.toHaveProperty("content");
    expect(running).toMatchObject({ status: "failed", rawOutput: { output: "" } });
    expect(cancelled).toMatchObject({ status: "failed", rawOutput: { output: "" }, content: [{ type: "content", content: { type: "text", text: "" } }] });
    expect((cancelled as JSONObject).rawOutput).toEqual({ output: "" });
    expect(denied).toMatchObject({
      status: "failed", rawOutput: "tool call denied by pre-tool hook:",
      content: [{ type: "content", content: { type: "text", text: "tool call denied by pre-tool hook:" } }],
    });
    expect(missing).toMatchObject({ kind: "read", status: "failed", rawOutput: "file does not exist", locations: [{ path: "/repo/none.ts" }] });
  });

  test("파일 도구 — 제목은 작업 폴더에서 본 길이고 위치를 싣는다. 읽기의 본문은 싣지 않는다", () => {
    const [inside, outside, relative] = replay([
      toolStep(call("read_file", { Path: "/repo/src/sort.ts" }), { result: "본문" }),
      toolStep(call("read_file", { Path: "/etc/hosts" }, "call-2"), { result: "본문" }),
      toolStep(call("view_file", { AbsolutePath: "./sample.py" }, "call-3"), { status: 7, error: "invalid tool call" }),
    ]);
    expect(inside).toEqual({
      sessionUpdate: "tool_call", toolCallId: "call-1", name: "read_file", args: { Path: "/repo/src/sort.ts" }, rawInput: { Path: "/repo/src/sort.ts" },
      status: "completed", kind: "read", title: "File src/sort.ts", locations: [{ path: "/repo/src/sort.ts" }],
    });
    expect(outside).toMatchObject({ title: "File ../etc/hosts", locations: [{ path: "/etc/hosts" }] });
    expect(relative).toMatchObject({ kind: "read", title: "File ../sample.py", locations: [{ path: "/./sample.py" }] });
  });

  test("파일 고침 — 바뀐 줄에서 앞뒤 글을 짓는다. 새로 쓴 파일은 앞 글이 없다", () => {
    const [edited, written] = replay([
      toolStep(call("edit_file", { Path: "/repo/a.ts", Target: "old", Replacement: "new" }), { result: "Made 1 replacement", payload: fileEdit("/repo/a.ts", [" keep", "-old", "+new", " tail"]) }),
      toolStep(call("write_file", { Path: "/repo/b.ts", Content: "x\ny" }, "call-2"), { result: "Created file", payload: fileEdit("/repo/b.ts", ["+x", "+y"], true) }),
    ]);
    expect(edited).toMatchObject({
      kind: "edit", title: "File a.ts", locations: [{ path: "/repo/a.ts" }], rawOutput: {},
      content: [{ type: "diff", path: "/repo/a.ts", oldText: "keep\nold\ntail", newText: "keep\nnew\ntail" }],
    });
    expect(written).toMatchObject({ kind: "edit", content: [{ type: "diff", path: "/repo/b.ts", newText: "x\ny" }] });
    expect(((written as JSONObject).content as JSONObject[])[0]).not.toHaveProperty("oldText");
  });

  test("그 밖의 도구 — 종류와 제목은 agy 가 내는 꼴이고, 모르는 도구는 이름으로 선다", () => {
    const [mcp, web, list, find, grep, external, unknown] = replay([
      toolStep(call("mcp_turn_update_plan", { items: [] }), { result: "ok" }),
      toolStep(call("search_web", { query: `"a b" OR c` }, "c2"), { result: "결과" }),
      toolStep(call("list_dir", { DirectoryPath: "/repo/src" }, "c3"), { result: "a.ts" }),
      toolStep(call("find_by_name", { Pattern: "*.py", SearchDirectory: "/repo" }, "c4"), { result: "a.py" }),
      toolStep(call("grep_search", { Query: "sort", SearchPath: "/repo/src/a.ts" }, "c5"), { result: "1" }),
      toolStep(call("call_mcp_tool", { ServerName: "s", ToolName: "secret_word" }, "c6"), { result: "Created At: 2026-11-25\nbanana", payload: mcpAnswer("s", "banana") }),
      toolStep(call("manage_task", { Action: "list" }, "c7"), { result: "없음" }),
    ]);
    expect(mcp).toEqual({
      sessionUpdate: "tool_call", toolCallId: "call-1", name: "mcp_turn_update_plan", args: { items: [] }, rawInput: { items: [] },
      status: "completed", kind: "other", title: "Run mcp_turn_update_plan",
      rawOutput: "ok", content: [{ type: "content", content: { type: "text", text: "ok" } }],
    });
    expect(web).toMatchObject({ kind: "search", title: `"\\"a b\\" OR c" on Web` });
    expect(list).toMatchObject({ kind: "read", title: "Directory src/", locations: [{ path: "/repo/src" }] });
    expect(find).toMatchObject({ kind: "search", title: `Files named "*.py" in ./` });
    expect(find).not.toHaveProperty("locations");
    expect(grep).toMatchObject({ kind: "search", title: `Grep "sort" in src/a.ts` });
    expect(external).toMatchObject({ kind: "execute", title: "MCP Tool secret_word", rawOutput: "banana", content: [{ type: "content", content: { type: "text", text: "banana" } }] });
    expect(unknown).toMatchObject({ kind: "other", title: "Run manage_task" });
    expect(unknown).not.toHaveProperty("content");
  });

  test("앱의 도구 — 단계의 글에서 agy 가 붙인 시각 줄과 떼어 낸 그림의 자리를 떼고, 그림은 결과에 싣는다", () => {
    const STAMPED = "Created At: 2026-11-26T02:23:31+09:00\nCompleted At: 2026-11-26T02:23:31+09:00\n";
    const png = Uint8Array.from([0x89, 0x50, 0x4e, 0x47]);
    const steps = [
      toolStep(call("mcp_knowledge_search", { query: "q" }, "k1"), { result: `${STAMPED}첫 줄\n둘째 줄` }),
      toolStep(call("mcp_preview_preview_screenshot", {}, "k2"), {
        result: `${STAMPED}shot ok\n[Resource offloaded to file:///h/brain/c/.system_generated/steps/6/media_0.png]`, media: [{ mimeType: "image/png", data: png }],
      }),
      toolStep(call("mcp_turn_wrap_up", {}, "k3"), { result: STAMPED }),
      toolStep(call("mcp_turn_update_plan", {}, "k4"), { status: 2, result: `${STAMPED}가는 중` }),
    ];
    const [search, shot, empty, cut] = replay(steps);
    expect(search).toMatchObject({ rawOutput: "첫 줄\n둘째 줄", content: [{ type: "content", content: { type: "text", text: "첫 줄\n둘째 줄" } }] });
    expect(shot).toMatchObject({
      rawOutput: "shot ok",
      content: [{ type: "content", content: { type: "text", text: "shot ok" } }, { type: "content", content: { type: "image", mimeType: "image/png", data: Buffer.from(png).toString("base64") } }],
    });
    expect(empty).not.toHaveProperty("content");
    expect(cut).toMatchObject({ status: "failed" });
    expect(cut).not.toHaveProperty("content");
    const decoded = decodeSessionUpdate(shot as JSONObject);
    expect(decoded).toMatchObject({ kind: "toolCall", update: { name: "mcp__preview__preview_screenshot", text: "shot ok", images: [{ mediaType: "image/png" }] } });
    const { root } = agyHome();
    writeAgyConversation(root, "conv-results", [...steps, toolStep(call("run_command", { CommandLine: "ls" }, "k5"), { result: "a" })]);
    expect([...agyToolResults(root, "conv-results")]).toEqual([
      ["k1", { text: "첫 줄\n둘째 줄" }], ["k2", { text: "shot ok", images: [{ mediaType: "image/png", data: Buffer.from(png).toString("base64") }] }],
    ]);
    expect(agyToolResults(root, "none").size).toBe(0);
    expect(agyToolResults(root, "../outside").size).toBe(0);
  });

  test("턴을 끊은 오류는 답의 글로 서고, 압축은 제자리에 선다", () => {
    expect(replay([userInput("hi"), errorMessage("agent executor error: 400"), errorMessage("모델에게만", false), checkpoint(), planner({ response: "이어서" })])).toEqual([
      { sessionUpdate: "user_message_chunk", content: { type: "text", text: "hi" } },
      { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "\n⚠ agent executor error: 400\n" } },
      "checkpoint",
      { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "\n\n이어서" } },
    ]);
  });

  test("옛 판의 명령 결과 — 결과에 옛 꼴의 단계가 통째로 들었으면 출력과 종료 코드는 그 본문의 것이다", () => {
    const nested = message(num(1, 21), num(4, 3), bytes(28, message(bytes(2, "/repo"), num(6, 0), bytes(21, message(bytes(1, "a.ts\n"))), bytes(23, "ls"))));
    const [ran] = replay([toolStep(call("run_command", { CommandLine: "ls" }), { result: "\nThe command exited with code 0.\n", payload: { type: "gemini_coder.Step", value: nested } })]);
    expect(ran).toMatchObject({ rawOutput: { output: "a.ts\n", exit_code: 0 }, content: [{ type: "content", content: { type: "text", text: "a.ts\n" } }] });
  });
});

describe("저장소의 지난 대화 읽기", () => {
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

  test("살아 있는 재생과 같은 해석기를 거친 갱신을 낸다 — 본 대화, 압축의 구분선, 띄운 호출 아래의 하위 대화, 제목", () => {
    const { home } = conversation();
    const updates = agySessionStore({ home }).read("main-1", "/repo")!;
    expect(updates.map((update) => update.kind)).toEqual([
      "userText", "thought", "agentText", "toolCall", "toolCall", "toolCall", "compaction", "toolCall", "agentText",
      "thought", "agentText", "toolCall", "sessionInfo",
    ]);
    expect(updates[3]).toMatchObject({ kind: "toolCall", created: true, update: { name: "read_file", kind: "read", facts: { path: "/repo/src/sort.ts", summary: "sort.ts" } } });
    expect(updates[4]).toMatchObject({ update: { toolCallId: "c2", kind: "execute", status: "completed", facts: { command: "bun test" }, text: "3 pass" } });
    expect(updates[5]).toMatchObject({ update: { name: "mcp__turn__update_plan" } });
    expect(updates[6]).toEqual({ kind: "compaction", id: "checkpoint-5", status: "completed" });
    expect(updates[7]).toMatchObject({ update: { toolCallId: "c4", subagent: { type: "research", task: "Explorer", prompt: "찾아라" } } });
    expect(updates[9]).toEqual({ kind: "thought", text: "찾는 중", parentToolUseID: "c4" });
    expect(updates[10]).toEqual({ kind: "agentText", text: "찾았습니다", parentToolUseID: "c4" });
    expect(updates[11]).toMatchObject({ kind: "toolCall", update: { toolCallId: "k1", parentToolUseID: "c4" } });
    expect(updates[12]).toEqual({ kind: "sessionInfo", title: "정렬 고치기" });
  });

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

  test("읽지 못하면 undefined — 부르는 쪽이 맨몸으로 이어 열어 읽는다", () => {
    const { home, root } = agyHome();
    const store = agySessionStore({ home });
    expect(store.read("없는-대화", "/repo")).toBeUndefined();
    expect(store.read("../../etc/passwd", "/repo")).toBeUndefined();
    expect(agyConversationPath(root, "a/b")).toBeUndefined();
    mkdirSync(join(root, "conversations"), { recursive: true });
    writeFileSync(join(root, "conversations", "broken.db"), "sqlite 가 아닌 파일");
    expect(store.read("broken", "/repo")).toBeUndefined();
    writeAgyConversation(root, "alien", [{ type: 999, status: 3, payload: message(num(1, 999)) }, { type: 132, status: 3, payload: message(num(1, 132)) }]);
    expect(readAgyTranscript(home, "alien", "/repo")).toBeUndefined();
    writeAgyConversation(root, "empty", []);
    expect(readAgyTranscript(home, "empty", "/repo")).toEqual([]);
  });

  test("하위 대화의 표식은 띄운 차례로 읽고, 띄운 호출을 찾지 못한 하위 대화는 싣지 않는다", () => {
    const { home, root } = agyHome();
    writeAgyConversation(root, "main-2", [userInput("해 줘"), toolStep(call("invoke_subagent", { Role: "A", Prompt: "가" }, "p1")), toolStep(call("invoke_subagent", { Role: "B", Prompt: "나" }, "p2"))]);
    writeAgyConversation(root, "kid-b", [planner({ response: "B 의 답" })]);
    writeAgyConversation(root, "kid-a", [planner({ response: "A 의 답" })]);
    writeAgyConversation(root, "kid-lost", [planner({ response: "주인 없는 답" })]);
    writeAgySubagent(root, "main-2", "kid-b", 2);
    writeAgySubagent(root, "main-2", "kid-a", 1);
    writeAgySubagent(root, "main-2", "kid-lost", 40);
    expect(agySubagentSpawns(root, "main-2")).toEqual([{ id: "kid-a", step: 1 }, { id: "kid-b", step: 2 }, { id: "kid-lost", step: 40 }]);
    expect(agySubagentSpawns(root, "../main-2")).toEqual([]);
    const nested = readAgyTranscript(home, "main-2", "/repo")!.filter((update) => update.kind === "agentText");
    expect(nested).toEqual([{ kind: "agentText", text: "A 의 답", parentToolUseID: "p1" }, { kind: "agentText", text: "B 의 답", parentToolUseID: "p2" }]);
  });
});
