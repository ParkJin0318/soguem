import { Database } from "bun:sqlite";
import { afterEach, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { agyAgent, claudeAgent, liveAgySessions } from "../../../../drivers/index.ts";
import { backgroundTaskList, runningBackgroundCount } from "../../../../shared/session/background-work.ts";
import { backgroundTimeline } from "../../../../shared/session/background-timeline.ts";
import { subagentView } from "../../../../shared/session/subagent-view.ts";
import { CommandCatalog } from "../../../../shared/session/command-catalog.ts";
import type { ToolCallUpdate } from "../../../../shared/session/agent-protocol.ts";
import { newConversationItem, newConversationModel, newToolCall } from "../../../../shared/session/conversation-model.ts";
import { ConversationReducer } from "../../../../shared/session/conversation-reducer.ts";
import { planResetLabel, subscriptionLabel } from "../../../../shared/session/plan-usage.ts";
import { compactLanguageContext, detectConversationLanguage } from "../compact-language.ts";
import { acceptsPeerMessages, thinkingDisplay } from "../desktop-parity.ts";
import { pendingProjectMcpServers, recordMcpApproval } from "../mcp-approval.ts";
import { ExternalSessionRegistry } from "../../../feature/sessions/external-registry.ts";

const temps: string[] = [];
function tempDir(): string {
  const dir = mkdtempSync(join(tmpdir(), "soguem-session-recovery-"));
  temps.push(dir);
  return dir;
}

afterEach(() => {
  while (temps.length > 0) {
    rmSync(temps.pop()!, { recursive: true, force: true });
  }
});

describe("압축 뒤 대화 언어 유지 (compact-language)", () => {
  test("최근 사람 턴 과반이 한국어면 한국어를 판정하고 코드·URL 은 빼고 센다", () => {
    const items = [
      newConversationItem({ id: "u1", content: { kind: "user", text: "이 함수 고쳐줘\n```ts\nconst longEnglishIdentifier = true;\n```" } }),
      newConversationItem({ id: "u2", content: { kind: "user", text: "https://example.com/some/very/long/path 도 확인해줘" } }),
      newConversationItem({ id: "u3", content: { kind: "user", text: "ok" } }),
    ];
    const detected = detectConversationLanguage(items);
    expect(detected).toBe("한국어 (Korean)");
    expect(compactLanguageContext(detected!)).toContain("한국어 (Korean)");
  });

  test("영어 대화는 undefined 를 돌려준다", () => {
    const items = [
      newConversationItem({ id: "u1", content: { kind: "user", text: "Please refactor the authentication middleware cleanly." } }),
      newConversationItem({ id: "u2", content: { kind: "user", text: "Run all unit tests afterwards." } }),
    ];
    expect(detectConversationLanguage(items)).toBeUndefined();
  });

  test("가나가 섞이면 한자가 많아도 일본어로 판정한다", () => {
    const items = [
      newConversationItem({ id: "u1", content: { kind: "user", text: "設定ファイルを確認してください" } }),
    ];
    expect(detectConversationLanguage(items)).toBe("日本語 (Japanese)");
  });
});

describe("백그라운드 작업·타임라인·서브에이전트 뷰 (Phase 3)", () => {
  test("Claude Agent 와 agy invoke_subagent 그리고 BackgroundTask 를 한 목록과 타임라인으로 모은다", () => {
    const model = newConversationModel();
    model.items.push(
      newConversationItem({
        id: "sub-claude",
        startedAt: 1_000,
        finishedAt: 4_000,
        content: {
          kind: "tool",
          call: newToolCall({
            toolUseID: "sub-claude",
            name: "Agent",
            input: { description: "코드베이스 탐색", subagent_type: "Explore" },
            subagent: { type: "Explore", task: "코드베이스 탐색" },
            state: "succeeded",
            result: "탐색 완료",
          }),
        },
      }),
      newConversationItem({
        id: "sub-agy",
        startedAt: 2_000,
        content: {
          kind: "tool",
          call: newToolCall({
            toolUseID: "sub-agy",
            name: "invoke_subagent",
            input: { Role: "Test Runner", TypeName: "research" },
            subagent: { type: "Test Runner", task: "Test Runner" },
            state: "running",
          }),
        },
      }),
      newConversationItem({
        id: "child-1",
        parentToolUseID: "sub-agy",
        startedAt: 2_500,
        content: { kind: "tool", call: newToolCall({ toolUseID: "child-1", name: "Bash", input: { command: "bun test" }, state: "running" }) },
      }),
    );
    model.background = [{
      id: "bg-1",
      title: "dev server",
      state: "running",
      backgrounded: true,
      startedAt: 1_500,
    }];

    const list = backgroundTaskList(model);
    expect(list).toBeDefined();
    expect(list!.running.length + list!.finished.length).toBe(3);
    expect(list!.running.length).toBe(2);
    expect(runningBackgroundCount(model)).toBe(2);

    const layout = backgroundTimeline(list!, 5_000);
    expect(layout).toBeDefined();
    expect(layout!.bars.length).toBe(3);
    expect(layout!.seconds).toBe(4);

    const view = subagentView(model.items, "sub-agy", { running: true });
    expect(view).toBeDefined();
    expect(view!.title).toBe("Test Runner");
    expect(view!.items.length).toBe(1);
    expect(view!.needsFetch).toBe(false);
  });

  test("턴이 끝난 뒤에도 도는 서브에이전트는 끝을 알릴 때까지 실행 중이다 — 타임라인의 막대도 그때까지 자란다", () => {
    const model = newConversationModel();
    const tool = (at: number, created: boolean, update: Omit<ToolCallUpdate, "toolCallId">) =>
      ConversationReducer.apply({ kind: "update", update: { kind: "toolCall", created, update: { toolCallId: "bg-agent", ...update } } }, model, at);
    tool(1_000, true, { name: "Agent", kind: "other", status: "in_progress", rawInput: { description: "조사", subagent_type: "Explore", run_in_background: true }, subagent: { type: "Explore", task: "조사" } });
    ConversationReducer.apply({ kind: "turnEnded", stopReason: "end_turn" }, model, 2_000);
    const running = backgroundTaskList(model)!;
    expect(running.running.map((row) => [row.id, row.state])).toEqual([["agent:bg-agent", "running"]]);
    expect(backgroundTimeline(running, 6_000)!.bars[0]).toMatchObject({ state: "running", duration: "5.0초" });
    expect(backgroundTimeline(running, 6_000)!.now).toBe(1);

    tool(9_000, false, { status: "completed", text: "찾았습니다" });
    const finished = backgroundTaskList(model)!;
    expect(finished.running).toEqual([]);
    expect(finished.finished[0]).toMatchObject({ id: "agent:bg-agent", state: "done", span: { start: 1_000, end: 9_000 } });
    expect(backgroundTimeline(finished, 60_000)!.bars[0]).toMatchObject({ state: "done", duration: "8.0초" });
    expect(subagentView(model.items, "bg-agent", { running: false, fetched: [] })!.items.map((item) => item.content.kind === "assistant" ? item.content.text : item.content.kind))
      .toEqual(["찾았습니다", "notice"]);
  });
});

describe("슬래시 명령 카탈로그 (Phase 1·4·5)", () => {
  test("복구된 명령들이 앱 네이티브 명령으로 파싱된다", () => {
    expect(CommandCatalog.native("/context")).toEqual({ kind: "card", card: "context", command: "/context" });
    expect(CommandCatalog.native("/fast on")).toEqual({ kind: "fast", on: true });
    expect(CommandCatalog.native("/export")).toEqual({ kind: "panel", panel: "export" });
    expect(CommandCatalog.native("/export ./out.md")).toEqual({ kind: "export", path: "./out.md" });
    expect(CommandCatalog.native("/tasks")).toEqual({ kind: "tasks" });
    expect(CommandCatalog.native("/compact")).toEqual({ kind: "compactConfirm" });
    expect(CommandCatalog.native("/compact 한국어로 요약")).toBeUndefined();
    expect(CommandCatalog.native("/plugin my-pack")).toEqual({ kind: "panel", panel: "plugins", argument: "my-pack" });
    expect(CommandCatalog.native("/skills")).toEqual({ kind: "panel", panel: "skills" });
    expect(CommandCatalog.native("/hooks")).toEqual({ kind: "panel", panel: "hooks" });
    expect(CommandCatalog.native("/agents")).toEqual({ kind: "panel", panel: "agents" });
    expect(CommandCatalog.native("/sandbox")).toEqual({ kind: "panel", panel: "sandbox" });
    expect(CommandCatalog.native("/release-notes")).toEqual({ kind: "panel", panel: "releaseNotes" });
    expect(CommandCatalog.native("/cd ../other")).toEqual({ kind: "panel", panel: "cd", argument: "../other" });
    expect(CommandCatalog.native("/usage")).toEqual({ kind: "card", card: "usage", command: "/usage" });
    expect(CommandCatalog.native("/cost")).toEqual({ kind: "card", card: "usage", command: "/cost" });
    expect(CommandCatalog.native("/status")).toEqual({ kind: "card", card: "status", command: "/status" });
    expect(CommandCatalog.native("/stats")).toEqual({ kind: "card", card: "stats", command: "/stats" });
    expect(CommandCatalog.native("/permissions")).toEqual({ kind: "modePicker" });
    expect(CommandCatalog.native("/allowed-tools")).toEqual({ kind: "panel", panel: "permissions" });
    expect(CommandCatalog.native("/permissions allow Bash(ls:*)")).toEqual({ kind: "panel", panel: "permissions", argument: "allow Bash(ls:*)" });
    expect(CommandCatalog.native("/config")).toEqual({ kind: "settings", page: "sessions" });
    expect(CommandCatalog.native("/theme")).toEqual({ kind: "settings", page: "general" });
    expect(CommandCatalog.native("/login")).toEqual({ kind: "unavailable", name: "login" });
    expect(CommandCatalog.native("/output-style")).toEqual({ kind: "option", category: "output_style" });
    expect(CommandCatalog.native("/output-style Concise")).toEqual({ kind: "option", category: "output_style", value: "Concise" });
    expect(CommandCatalog.native("/copy 2")).toEqual({ kind: "copy", back: 2 });
    expect(CommandCatalog.native("/resume 결제")).toEqual({ kind: "resume", query: "결제" });
    expect(CommandCatalog.native("/add-dir")).toEqual({ kind: "addDir", path: "" });
    expect(CommandCatalog.native("/reload-plugins")).toEqual({ kind: "reloadPlugins" });
    expect(CommandCatalog.native("/doctor")).toEqual({ kind: "doctor" });
  });
});

describe("요금제 한도 (Phase 5)", () => {
  test("구독 이름표와 초기화 시각의 글", () => {
    expect(subscriptionLabel("max")).toBe("Claude Max");
    expect(planResetLabel("2026-12-01T22:59:59.910975+00:00")).toMatch(/12월 \d+일 \d{2}:\d{2}/);
    expect(planResetLabel("Nov 30, 9:00 AM KST")).toBe("Nov 30, 9:00 AM KST");
  });
});

describe("프로젝트 MCP 승인 및 데스크톱 패리티 설정 (Phase 4)", () => {
  test("Claude 와 agy 모두 .mcp.json 미승인 서버를 찾고 선택을 로컬 설정에 남긴다", () => {
    const home = tempDir();
    const cwd = join(home, "repo");
    mkdirSync(cwd, { recursive: true });
    writeFileSync(join(cwd, ".mcp.json"), JSON.stringify({ mcpServers: { alpha: {}, beta: {} } }));

    const claude = claudeAgent();
    expect(pendingProjectMcpServers(claude, { home, cwd })).toEqual(["alpha", "beta"]);
    recordMcpApproval(claude, { home, cwd }, "alpha", "use");
    expect(pendingProjectMcpServers(claude, { home, cwd })).toEqual(["beta"]);
    recordMcpApproval(claude, { home, cwd }, "beta", "useAll");
    expect(pendingProjectMcpServers(claude, { home, cwd })).toEqual([]);

    const agy = agyAgent({ workspace: join(home, "agy-workspace") });
    expect(pendingProjectMcpServers(agy, { home, cwd })).toEqual(["alpha", "beta"]);
    recordMcpApproval(agy, { home, cwd }, "alpha", "reject");
    expect(pendingProjectMcpServers(agy, { home, cwd })).toEqual(["beta"]);
  });

  test("crossSessionInbound 와 showThinkingSummaries 를 읽는다", () => {
    const home = tempDir();
    const cwd = join(home, "repo");
    mkdirSync(join(cwd, ".claude"), { recursive: true });
    const claude = claudeAgent();
    expect(acceptsPeerMessages(claude, { home, cwd })).toBe(true);
    expect(thinkingDisplay(claude, { home, cwd })).toBe("summarized");

    writeFileSync(join(cwd, ".claude", "settings.local.json"), JSON.stringify({
      crossSessionInbound: "refuse",
      showThinkingSummaries: false,
    }));
    expect(acceptsPeerMessages(claude, { home, cwd })).toBe(false);
    expect(thinkingDisplay(claude, { home, cwd })).toBe("omitted");
  });
});

describe("agy 기록 검색 및 활성 외부 세션 (Phase 2·5)", () => {
  test("conversation_summaries.db 에서 FTS5 검색·latestIn·활성 세션을 읽는다", async () => {
    const home = tempDir();
    const agyDir = join(home, ".gemini", "antigravity-cli");
    mkdirSync(agyDir, { recursive: true });
    const db = new Database(join(agyDir, "conversation_summaries.db"));
    db.exec(`
      CREATE TABLE conversation_summaries (
        conversation_id TEXT PRIMARY KEY,
        title TEXT DEFAULT '',
        preview TEXT DEFAULT '',
        workspace_uris TEXT DEFAULT '[]',
        last_modified_time TEXT DEFAULT '',
        parent_conversation_id TEXT DEFAULT '',
        status TEXT DEFAULT '',
        not_fully_idle INTEGER DEFAULT 0,
        killed INTEGER DEFAULT 0
      );
      CREATE VIRTUAL TABLE conversations_fts USING fts5(
        conversation_id UNINDEXED, title, workspace, project, user_body, agent_body
      );
    `);
    const repo = join(home, "my-app");
    const uris = JSON.stringify([`file://${repo}`]);
    db.run(
      `INSERT INTO conversation_summaries VALUES ('agy-1', '결제 리팩터', '결제 모듈 정리', ?, '2026-11-25T10:00:00Z', '', 'CASCADE_RUN_STATUS_RUNNING', 1, 0)`,
      [uris],
    );
    db.run(
      `INSERT INTO conversations_fts VALUES ('agy-1', '결제 리팩터', ?, 'my-app', '결제 흐름을 고쳐줘', '결제 리팩터를 마쳤습니다')`,
      [repo],
    );
    db.run(
      `INSERT INTO conversation_summaries VALUES ('agy-sub', '하위 작업', '', ?, '2026-11-25T10:01:00Z', 'agy-1', 'CASCADE_RUN_STATUS_RUNNING', 1, 0)`,
      [uris],
    );
    db.close();

    const agy = agyAgent({ workspace: join(home, "agy-workspace") });
    const found = await agy.history!.search("결제", { home, limit: 10 });
    expect(found.hits.map((h) => h.sessionID)).toEqual(["agy-1"]);
    expect(found.hits[0]!.agent).toBe("agy");

    const latest = agy.history!.latestIn(repo, { home, excluding: new Set() });
    expect(latest?.sessionID).toBe("agy-1");

    const live = liveAgySessions(home, new Set());
    expect(live.map((s) => s.sessionID)).toEqual(["agy-1"]);
    expect(live[0]!.busy).toBe(true);
    expect(liveAgySessions(home, new Set(["agy-1"]))).toEqual([]);
  });
});

describe("외부 세션 레지스트리 (Phase 5)", () => {
  test("Claude 와 agy 외부 세션을 합치고, Claude 인계는 프로세스 종료 확인 뒤에만 연다", async () => {
    const terminated: { pid: number; busy: boolean }[] = [];
    let terminateSucceeds = true;
    const registry = new ExternalSessionRegistry(
      {
        home: "/Users/test",
        appPID: 100,
        pollIntervalMs: 10_000,
        claudeRecords: () => [
          { pid: 200, sessionID: "c-tab", cwd: "/Users/test/a", status: "idle" },
          { pid: 300, sessionID: "c-ext", cwd: "/Users/test/b", name: "터미널 작업", status: "busy" },
        ],
        agySessions: () => [
          { sessionID: "a-ext", title: "agy 터미널", cwd: "/Users/test/c", busy: true, modifiedAt: 1000 },
        ],
        parentPID: () => 50,
        terminatePID: async (pid, busy) => {
          terminated.push({ pid, busy });
          return terminateSucceeds;
        },
      },
      () => ({ livePIDs: new Set([200]), liveSessionIDs: new Set(["c-tab"]) }),
      () => undefined,
    );

    registry.refresh();
    expect(registry.externalRows().map((r) => r.key)).toEqual(["claude:300", "agy:a-ext"]);

    let openedID = "";
    const id = await registry.handoff("claude:300", async (row) => {
      openedID = row.sessionID;
      return "live-new";
    });
    expect(id).toBe("live-new");
    expect(openedID).toBe("c-ext");
    expect(terminated).toEqual([{ pid: 300, busy: true }]);

    terminateSucceeds = false;
    await expect(registry.handoff("claude:300", async () => "should-not-open")).rejects.toThrow("종료되지 않아");
  });
});
