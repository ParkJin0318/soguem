import { afterAll, describe, expect, test } from "bun:test";
import { appendFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { eachLineFrom, type TokenEvent } from "../agents/token-ledger.ts";
import { agyTokenEvent, agyTokenLedgers } from "../agy/usage.ts";
import { claudeTokenEvent, claudeTokenLedgers } from "../claude/usage.ts";

const root = mkdtempSync(join(tmpdir(), "token-ledger-"));
afterAll(() => rmSync(root, { recursive: true, force: true }));

const assistant = (id: string, usage: Record<string, unknown>, extra: Record<string, unknown> = {}) => JSON.stringify({
  type: "assistant", requestId: `req-${id}`, timestamp: "2026-11-20T05:00:05.000Z", cwd: "/Users/me/app",
  message: { id, role: "assistant", model: "claude-fable-5-2", content: [{ type: "text", text: "답" }], usage }, ...extra,
});
const USAGE = { input_tokens: 10, cache_read_input_tokens: 1000, cache_creation_input_tokens: 200, output_tokens: 30 };

async function readAll(path: string, from = 0): Promise<{ lines: string[]; offset: number }> {
  const lines: string[] = [];
  const offset = await eachLineFrom(path, from, (line) => lines.push(line.toString("utf8")));
  return { lines, offset };
}

describe("줄 단위로 이어 읽기", () => {
  test("줄바꿈으로 끝난 줄만 주고 그 뒤의 자리를 돌려준다 — 쓰는 중인 꼬리는 다음에 읽는다", async () => {
    const path = join(root, "tail.jsonl");
    writeFileSync(path, "첫 줄\n둘째 줄\n쓰는 중");
    const first = await readAll(path);
    expect(first.lines).toEqual(["첫 줄", "둘째 줄"]);
    expect(first.offset).toBe(Buffer.byteLength("첫 줄\n둘째 줄\n"));

    appendFileSync(path, "이던 줄\n넷째 줄\n");
    const second = await readAll(path, first.offset);
    expect(second.lines).toEqual(["쓰는 중이던 줄", "넷째 줄"]);
    expect((await readAll(path, second.offset)).lines).toEqual([]);
  });

  test("흐름의 조각보다 긴 줄도 한 줄로 온다", async () => {
    const path = join(root, "long.jsonl");
    const long = "가".repeat(400_000);
    writeFileSync(path, `짧은 줄\n${long}\n끝\n`);
    const { lines, offset } = await readAll(path);
    expect(lines.map((line) => line.length)).toEqual([4, 400_000, 1]);
    expect(offset).toBe(Buffer.byteLength(`짧은 줄\n${long}\n끝\n`));
  });
});

describe("Claude 의 기록", () => {
  test("어시스턴트 줄의 usage 를 읽는다 — 열쇠는 응답 id 와 요청 id 다", () => {
    expect(claudeTokenEvent(assistant("msg_1", USAGE))).toEqual({
      at: Date.parse("2026-11-20T05:00:05.000Z"), model: "claude-fable-5-2", project: "/Users/me/app", key: "msg_1:req-msg_1",
      input: 10, cacheRead: 1000, cacheWrite: 200, output: 30,
    });
  });

  test("앱이 지어 넣은 응답·토큰이 없는 줄·어시스턴트가 아닌 줄은 뺀다", () => {
    expect(claudeTokenEvent(assistant("msg_s", USAGE, { message: { id: "msg_s", model: "<synthetic>", usage: USAGE } }))).toBeUndefined();
    expect(claudeTokenEvent(assistant("msg_0", { input_tokens: 0, output_tokens: 0 }))).toBeUndefined();
    expect(claudeTokenEvent(JSON.stringify({ type: "user", message: { role: "user", content: "질문", usage: USAGE }, timestamp: "2026-11-20T05:00:00.000Z" }))).toBeUndefined();
    expect(claudeTokenEvent("깨진 줄 {")).toBeUndefined();
    expect(claudeTokenEvent(assistant("msg_n", { input_tokens: "많이", output_tokens: 7 }))).toMatchObject({ input: 0, output: 7 });
  });

  test("프로젝트 폴더의 기록과 서브에이전트의 기록을 같이 읽는다 — 같은 응답의 줄은 같은 열쇠로 온다", async () => {
    const projects = join(root, "projects");
    const project = join(projects, "-Users-me-app");
    mkdirSync(join(project, "session-1", "subagents"), { recursive: true });
    mkdirSync(join(projects, ".hidden"), { recursive: true });
    writeFileSync(join(project, "session-1.jsonl"), [
      JSON.stringify({ type: "user", message: { role: "user", content: "질문" }, timestamp: "2026-11-20T05:00:00.000Z" }),
      assistant("msg_a", USAGE), assistant("msg_a", USAGE), assistant("msg_a", USAGE),
      JSON.stringify({ type: "user", message: { role: "user", content: [{ type: "tool_result", content: assistant("msg_x", USAGE) }] } }),
      assistant("msg_b", { ...USAGE, output_tokens: 5 }),
    ].map((line) => `${line}\n`).join(""));
    writeFileSync(join(project, "session-1", "subagents", "agent-1.jsonl"), `${assistant("msg_sub", USAGE, { isSidechain: true })}\n`);
    writeFileSync(join(project, "notes.txt"), "기록이 아니다");

    const ledgers = claudeTokenLedgers({ home: "/nonexistent", root: projects });
    const files = ledgers.list();
    expect(files.map((file) => file.path.slice(projects.length + 1)).sort()).toEqual([
      "-Users-me-app/session-1.jsonl", "-Users-me-app/session-1/subagents/agent-1.jsonl",
    ]);
    const events: TokenEvent[] = [];
    for (const file of files) expect(await ledgers.read(file, 0, (event) => events.push(event))).toBe(file.size);
    expect(events.map((event) => event.key).sort()).toEqual(["msg_a:req-msg_a", "msg_a:req-msg_a", "msg_a:req-msg_a", "msg_b:req-msg_b", "msg_sub:req-msg_sub"]);
    expect(claudeTokenLedgers({ home: "/nonexistent" }).list()).toEqual([]);
  });
});

describe("agy 의 전사 로그", () => {
  const planner = (step: number, extra: Record<string, unknown> = {}) => JSON.stringify({
    type: "PLANNER_RESPONSE", step_index: step, created_at: "2026-11-21T01:00:00Z", model: "gemini-3-pro",
    input_tokens: 100, cache_read_tokens: 900, output_tokens: 20, ...extra,
  });

  test("응답 줄의 토큰을 읽는다 — 폴더와 캐시에 쓴 입력은 알리지 않고, 열쇠는 대화와 step_index 다", () => {
    expect(agyTokenEvent(planner(3), "conv-1", 0)).toEqual({
      at: Date.parse("2026-11-21T01:00:00Z"), model: "gemini-3-pro", key: "conv-1:3", input: 100, cacheRead: 900, cacheWrite: 0, output: 20,
    });
    expect(agyTokenEvent(planner(4, { created_at: undefined }), "conv-1", 1234)?.at).toBe(1234);
    expect(agyTokenEvent(JSON.stringify({ type: "TOOL_CALL", note: "PLANNER_RESPONSE 를 기다린다" }), "conv-1", 0)).toBeUndefined();
    expect(agyTokenEvent(planner(5, { input_tokens: 0, cache_read_tokens: 0, output_tokens: 0 }), "conv-1", 0)).toBeUndefined();
  });

  test("대화마다의 전사 로그를 찾아 읽는다", async () => {
    const brain = join(root, "brain");
    const logs = join(brain, "conv-9", ".system_generated", "logs");
    mkdirSync(logs, { recursive: true });
    mkdirSync(join(brain, "conv-empty"), { recursive: true });
    writeFileSync(join(logs, "transcript.jsonl"), `${planner(1)}\n${JSON.stringify({ type: "USER_INPUT" })}\n${planner(2)}\n`);
    const ledgers = agyTokenLedgers({ home: "/nonexistent", root: brain });
    const files = ledgers.list();
    expect(files).toHaveLength(1);
    const events: TokenEvent[] = [];
    await ledgers.read(files[0]!, 0, (event) => events.push(event));
    expect(events.map((event) => event.key)).toEqual(["conv-9:1", "conv-9:2"]);
  });
});
