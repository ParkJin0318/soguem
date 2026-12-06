import { describe, expect, test } from "bun:test";
import { newConversationModel, newLiveSessionStatus, newToolCall } from "../session/conversation-model.ts";
import { rateLimitWarning, turnStatsLabel } from "../session/conversation-presentation.ts";
import { ConversationReducer } from "../session/conversation-reducer.ts";
import { mcpWarning } from "../session/session-panel.ts";
import { ToolCatalog } from "../session/tool-catalog.ts";

describe("에이전트의 안내 줄", () => {
  const notices = (severity: "info" | "warning" | "error") => {
    const model = newConversationModel();
    ConversationReducer.apply({ kind: "update", update: { kind: "notice", severity, title: "API 가 과부하로 다시 시도하는 중입니다", description: "3번째" } }, model);
    return model.items.flatMap((item) => (item.content.kind === "notice" ? [item.content.notice] : []));
  };

  test("경고는 명령 출력과 갈라 경고 줄로 선다", () => {
    expect(notices("warning")).toEqual([{ kind: "warning", text: "API 가 과부하로 다시 시도하는 중입니다 · 3번째" }]);
    expect(notices("info")[0]?.kind).toBe("info");
    expect(notices("error")[0]?.kind).toBe("error");
  });
});

describe("턴 끝 줄", () => {
  test("입력과 캐시에서 읽은 토큰은 알릴 때만 출력 앞에 선다", () => {
    expect(turnStatsLabel({ durationMS: 12_000, outputTokens: 1200 })).toBe("12초 · 출력 1.2k 토큰");
    expect(turnStatsLabel({ durationMS: 12_000, inputTokens: 2100, cachedReadTokens: 40_000, outputTokens: 1200 })).toBe("12초 · 입력 2.1k · 캐시 40k · 출력 1.2k 토큰");
    expect(turnStatsLabel({ inputTokens: 0, cachedReadTokens: 0 })).toBeUndefined();
  });
});

describe("요금제 한도", () => {
  const status = (rateLimit: NonNullable<ReturnType<typeof newLiveSessionStatus>["rateLimit"]>) => ({ ...newLiveSessionStatus(), rateLimit });

  test("한도 안이어도 추가 사용량으로 넘어갔으면 알린다", () => {
    expect(rateLimitWarning(status({ status: "allowed" }))).toBeUndefined();
    expect(rateLimitWarning(status({ status: "allowed", usingOverage: true }))).toEqual({ text: "추가 사용량으로 쓰는 중입니다", urgent: false });
  });

  test("한도 경고에 추가 사용량을 잇는다", () => {
    expect(rateLimitWarning(status({ status: "allowed_warning", window: "five_hour", utilization: 0.92, usingOverage: true }))?.text)
      .toBe("5시간 한도의 92%를 썼습니다 · 추가 사용량으로 쓰는 중");
  });
});

describe("MCP 서버", () => {
  test("붙지 못했거나 인증이 필요한 서버가 있을 때만 한 줄을 낸다", () => {
    expect(mcpWarning(undefined)).toBeUndefined();
    expect(mcpWarning([{ name: "github", status: "connected" }, { name: "figma", status: "disabled" }])).toBeUndefined();
    expect(mcpWarning([{ name: "github", status: "failed" }])).toBe("MCP 서버 github · 붙지 못했습니다 · /mcp");
    expect(mcpWarning([{ name: "linear", status: "needs-auth" }])).toBe("MCP 서버 linear · 인증이 필요합니다 · /mcp");
    expect(mcpWarning([{ name: "github", status: "failed" }, { name: "linear", status: "needs-auth" }])).toBe("MCP 서버 2개에 손이 필요합니다 · /mcp");
  });
});

describe("호출이 가리킨 줄", () => {
  test("에이전트가 위치에 실은 줄에서 파일을 연다 — 첫 줄은 싣지 않는다", () => {
    const read = (line: number | undefined) => newToolCall({
      toolUseID: "t1", name: "Read", input: { file_path: "/repo/a.ts" },
      locations: [{ path: "/repo/a.ts", ...(line !== undefined ? { line } : {}) }],
    });
    expect(ToolCatalog.callLine(read(120))).toBe(120);
    expect(ToolCatalog.callLine(read(1))).toBeUndefined();
    expect(ToolCatalog.callLine(read(undefined))).toBeUndefined();
  });
});

describe("입력에서 뽑은 것", () => {
  test("입력의 칸 이름이 앱의 것과 다른 호출은 드라이버가 뽑아 실은 것으로 그린다 — 화면은 그 칸 이름을 모른다", () => {
    const foreign = newToolCall({
      toolUseID: "t1", name: "shell", kind: "execute", input: { Line: "npm test" }, facts: { command: "npm test", summary: "npm test" },
    });
    expect(ToolCatalog.display(foreign)).toMatchObject({ verb: "실행", target: "npm test", body: "shell" });
    const file = newToolCall({ toolUseID: "t2", name: "view", kind: "read", input: { Where: "/repo/a.ts" }, facts: { path: "/repo/a.ts", summary: "a.ts" } });
    expect(ToolCatalog.callPath(file)).toBe("/repo/a.ts");
    expect(ToolCatalog.display(file)).toMatchObject({ verb: "읽기", target: "a.ts" });
    const fetch = newToolCall({ toolUseID: "t3", name: "fetch", kind: "fetch", input: { Address: "https://example.com/a" }, facts: { url: "https://example.com/a" } });
    expect(ToolCatalog.display(fetch)).toMatchObject({ verb: "가져오기", target: "example.com" });
    expect(ToolCatalog.display(newToolCall({ toolUseID: "t4", name: "Bash", kind: "execute", input: { command: "ls" } }))).toMatchObject({ target: "ls" });
  });

  test("뽑은 것은 입력을 따라간다 — 입력이 갈렸는데 뽑은 것이 없으면 앞의 것을 지운다", () => {
    const model = newConversationModel();
    const update = (rawInput: Record<string, string>, facts?: { command: string }) => ConversationReducer.apply({
      kind: "update",
      update: { kind: "toolCall", created: true, update: { toolCallId: "t1", name: "shell", kind: "execute", status: "in_progress", rawInput, ...(facts !== undefined ? { facts } : {}) } },
    }, model);
    const call = () => {
      const content = model.items[0]!.content;
      return content.kind === "tool" ? content.call : undefined;
    };
    update({ Line: "npm test" }, { command: "npm test" });
    expect(call()?.facts).toEqual({ command: "npm test" });
    update({ Line: "npm run build" }, { command: "npm run build" });
    expect(call()?.facts).toEqual({ command: "npm run build" });
    update({});
    expect(call()?.facts).toBeUndefined();
  });
});

describe("두 에이전트가 같은 말로 서는 줄", () => {
  test("하위 에이전트를 띄운 호출의 줄은 맡긴 일의 한 줄이다 — 도구의 이름·종류·제목이 달라도 같다", () => {
    const one = newToolCall({ toolUseID: "a1", name: "Agent", kind: "think", title: "Run the tests", input: {}, subagent: { type: "general-purpose", task: "Run the tests" } });
    const other = newToolCall({ toolUseID: "b1", name: "invoke_subagent", kind: "other", title: "Run invoke_subagent", input: {}, subagent: { type: "self", task: "Run the tests\nand report" } });
    expect(ToolCatalog.display(one)).toMatchObject({ verb: "Run the tests", body: "generic", isExploration: false });
    expect(ToolCatalog.display(other).verb).toBe(ToolCatalog.display(one).verb);
    expect(ToolCatalog.display(newToolCall({ toolUseID: "c1", name: "invoke_subagent", title: "Run invoke_subagent", subagent: {} })).verb).toBe("Run invoke_subagent");
    expect(ToolCatalog.display(newToolCall({ toolUseID: "c2", name: "spawn", subagent: {} })).verb).toBe("하위 에이전트");
  });

  test("권한 카드의 머리는 대화의 줄과 같은 말이다 — 도구의 이름이 다른 두 에이전트의 셸과 파일 쓰기가 같은 동사로 선다", () => {
    const options = [{ optionId: "a", name: "Allow", kind: "allow_once" as const }];
    const head = ToolCatalog.requestHead;
    expect(head({ toolUseID: "t1", toolName: "Bash", kind: "execute", title: "npm test", input: { command: "npm test" }, options })).toEqual({ verb: "실행", target: "npm test" });
    expect(head({ toolUseID: "t2", toolName: "run_command", kind: "execute", title: "npm test", input: { CommandLine: "npm test" }, facts: { command: "npm test" }, options }))
      .toEqual({ verb: "실행", target: "npm test" });
    const written = [{ path: "/repo/a.txt", newText: "x" }];
    expect(head({ toolUseID: "t3", toolName: "Write", kind: "edit", title: "Write a.txt", input: { file_path: "/repo/a.txt" }, diffs: written, options })).toEqual({ verb: "작성", target: "a.txt" });
    expect(head({ toolUseID: "t4", toolName: "write_file", kind: "edit", title: "File a.txt", input: { Path: "/repo/a.txt" }, facts: { path: "/repo/a.txt" }, diffs: written, options }))
      .toEqual({ verb: "작성", target: "a.txt" });
    expect(head({ toolUseID: "t5", toolName: "mcp__linear__create_issue", input: { title: "버그" }, options })).toEqual({ verb: "linear · create_issue", target: "버그" });
  });

  test("바뀔 글을 권한 요청에만 싣는 에이전트 — 기다리는 호출의 줄에도 같은 diff 가 선다", () => {
    const model = newConversationModel();
    ConversationReducer.apply({
      kind: "update",
      update: { kind: "toolCall", created: true, update: { toolCallId: "t1", name: "write_file", kind: "edit", status: "pending", rawInput: { Path: "/repo/a.txt" }, facts: { path: "/repo/a.txt" } } },
    }, model);
    const call = () => {
      const item = model.items.find((candidate) => candidate.id === "t1");
      return item?.content.kind === "tool" ? item.content.call : undefined;
    };
    expect(ToolCatalog.display(call()!)).toMatchObject({ verb: "편집", body: "generic" });
    ConversationReducer.apply({
      kind: "permission", requestID: "p1",
      request: { toolUseID: "t1", toolName: "write_file", kind: "edit", input: { Path: "/repo/a.txt" }, diffs: [{ path: "/repo/a.txt", newText: "x" }], options: [] },
    }, model);
    expect(call()).toMatchObject({ state: "awaitingDecision", diffs: [{ path: "/repo/a.txt", newText: "x" }] });
    expect(ToolCatalog.display(call()!)).toMatchObject({ verb: "작성", body: "diff", badge: "+1 −0" });
    ConversationReducer.apply({
      kind: "update", update: { kind: "toolCall", created: true, update: { toolCallId: "t2", name: "Edit", kind: "edit", status: "pending", diffs: [{ path: "/repo/b.txt", oldText: "a", newText: "b" }] } },
    }, model);
    ConversationReducer.apply({
      kind: "permission", requestID: "p2",
      request: { toolUseID: "t2", toolName: "Edit", kind: "edit", input: {}, diffs: [{ path: "/repo/b.txt", newText: "다른 글" }], options: [] },
    }, model);
    const second = model.items.find((candidate) => candidate.id === "t2");
    expect(second?.content.kind === "tool" ? second.content.call.diffs : undefined).toEqual([{ path: "/repo/b.txt", oldText: "a", newText: "b" }]);
  });
});

describe("다른 에이전트에게 맡기기·묻기의 줄", () => {
  test("맡긴 호출은 칩으로 서고(묶음에 접히지 않는다) 묻기는 누구에게 물었는지를 줄에 적는다", async () => {
    const { CONSULT_FULL_NAME, DELEGATE_FULL_NAME, delegateStartedText, delegatedTask, delegatedWorkerID } = await import("../session/delegate.ts");
    const delegate = newToolCall({ toolUseID: "d1", name: DELEGATE_FULL_NAME, input: { title: "검토", prompt: "src/a.ts 를 봐 주십시오.", agent: "agy", isolation: "worktree" } });
    expect(ToolCatalog.display(delegate)).toMatchObject({ verb: "일 맡기기", target: "검토", body: "workerChip", expandsByDefault: true });
    expect(ToolCatalog.isAnswerBody(delegate)).toBe(true);
    expect(delegatedTask(delegate.input)).toEqual({ title: "검토", prompt: "src/a.ts 를 봐 주십시오.", agent: "agy", isolation: "worktree" });
    expect(delegatedTask({ title: "검토", prompt: "일", agent: "codex", isolation: "vm" })).toEqual({ title: "검토", prompt: "일" });
    expect(delegatedTask({ title: " ", prompt: "일" })).toBeUndefined();
    const started = delegateStartedText({ id: "54B046C9-C0B9-4001-889F-AD8B1520212C", agent: "agy", directory: "/repo" });
    expect(delegatedWorkerID(started)).toBe("54B046C9-C0B9-4001-889F-AD8B1520212C");
    expect(delegatedWorkerID("No worker of yours with id session_id: 54B046C9-C0B9-4001-889F-AD8B1520212C")).toBeUndefined();
    const consult = newToolCall({ toolUseID: "c1", name: CONSULT_FULL_NAME, input: { prompt: "이 설계가 맞습니까?\n자세히", agent: "agy" } });
    expect(ToolCatalog.display(consult)).toMatchObject({ verb: "Antigravity에게 묻기", target: "이 설계가 맞습니까?", body: "generic" });
    expect(ToolCatalog.display(newToolCall({ toolUseID: "c2", name: CONSULT_FULL_NAME, input: { prompt: "질문" } })).verb).toBe("다른 에이전트에게 묻기");
  });

  test("돌려주는 결과는 상한에서 자르고 더 읽을 길을 적는다 — 기록에서 다시 읽은 줄은 보낼 때와 같은 말로 선다", async () => {
    const { WORKER_RESULT_LIMIT, workerPromptDisplay, workerResultBody, workerResultPrompt, workerTaskPrompt } = await import("../session/delegate.ts");
    expect(workerResultBody("  답  ", "w1")).toBe("답");
    expect(workerResultBody("", "w1")).toContain("without a text answer");
    expect(workerResultBody(" ", "w1", "stopped")).toContain("was stopped before it gave an answer");
    expect(workerResultBody("하다 만 답", "w1", "stopped")).toBe("하다 만 답");
    const long = workerResultBody("가".repeat(WORKER_RESULT_LIMIT + 10), "w1");
    expect([...long.split("\n\n")[0]!]).toHaveLength(WORKER_RESULT_LIMIT);
    expect(long).toContain("read_session (session_id w1)");
    expect(workerPromptDisplay(workerResultPrompt({ id: "w1", title: "검토", agent: "claude" }, "failed", "[Error] 한도 초과"))).toBe("↩ 검토 실패: [Error] 한도 초과");
    expect(workerPromptDisplay(workerTaskPrompt({ id: "p1", title: "조율" }, "여러 줄\n\n짜리 일"))).toBe("↪ 조율 에서 맡긴 일: 여러 줄\n\n짜리 일");
    expect(workerPromptDisplay("Result from worker session 이라고 사람이 친 글")).toBeUndefined();
  });
});
