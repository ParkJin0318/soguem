import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";

for (const key of Object.keys(process.env)) if (key.startsWith("CLAUDE") || key.startsWith("SOGUEM_")) delete process.env[key];
const home = mkdtempSync(join(tmpdir(), "soguem-delegate-check-"));
process.env.SOGUEM_HOME = home;

const { isAgentKind } = await import("../../shared/session/agent-protocol.ts");
const { CLI_INTENT_PREFIX } = await import("../../shared/protocol/daemon.ts");
const { SESSIONS_LIST_TOPIC } = await import("../../shared/protocol/sessions.ts");
const { INTEGRATION_SETTINGS_ID, newIntegrationSettings } = await import("../../shared/models/integration-settings.ts");
const { CONSULT_FULL_NAME, DELEGATE_FULL_NAME, STOP_WORKER_FULL_NAME, delegatedTask, delegatedWorkerID } = await import("../../shared/session/delegate.ts");
const { SEND_MESSAGE_TOOL, SESSION_MCP_SERVER } = await import("../../shared/session/spawn-task.ts");
const { McpHttpEndpoints, SessionClaims } = await import("../../drivers/index.ts");
const { DaemonServer } = await import("../app/server.ts");
const { AppHost } = await import("../core/host/host.ts");
const { LocalStore } = await import("../core/data/local-store.ts");
const { cliEndpointPath, serverCliPath } = await import("../core/data/paths.ts");
const { install: installEngine } = await import("../core/session/engine.ts");
const { install: installSessions } = await import("../feature/sessions/module.ts");
import type { IntentHandler } from "../../shared/protocol/daemon.ts";
import type { SessionListState } from "../../shared/protocol/sessions.ts";
import type { AgentKind } from "../../shared/session/agent-protocol.ts";
import type { CoreServices } from "../app/assembly.ts";
import type { HostServer } from "../core/host/host.ts";
import type { SessionEngine } from "../core/session/engine.ts";
import type { LiveSession } from "../core/session/live-session.ts";

const args = process.argv.slice(2);
const serve = args.includes("--serve");
const [parentArg, workerArg, cwdArg] = args.filter((arg) => !arg.startsWith("--"));
if (!isAgentKind(parentArg) || !isAgentKind(workerArg) || cwdArg === undefined) {
  console.error("사용법: agent-delegate-check.ts <맡기는 에이전트 claude|agy> <받는 에이전트 claude|agy> <작업 폴더> [--serve]");
  process.exit(2);
}
const parentAgent: AgentKind = parentArg;
const workerAgent: AgentKind = workerArg;
const cwd = resolve(cwdArg);
const repo = resolve(import.meta.dir, "../..");
const isRepository = existsSync(join(cwd, ".git"));
const MODELS: Record<AgentKind, string> = { claude: "haiku", agy: "gemini-3.8-flash", local: "" };
const SEND_MESSAGE_FULL_NAME = `mcp__${SESSION_MCP_SERVER}__${SEND_MESSAGE_TOOL}`;

const cli = serverCliPath();
mkdirSync(dirname(cli), { recursive: true });
writeFileSync(cli, `#!/bin/sh\nexec '${process.execPath}' '${join(repo, "tools/src/cli.ts")}' "$@"\n`);
chmodSync(cli, 0o755);
const engineHome = join(home, "home");
mkdirSync(engineHome, { recursive: true });

const store = LocalStore.temporary();
store.upsert("setting", { ...newIntegrationSettings({ soguemRepoPath: repo, modules: ["sessions"] }), id: INTEGRATION_SETTINGS_ID });

interface Booted {
  engine: SessionEngine;
  port: number;
  token: string;
  call<T>(name: string, args: unknown): Promise<T>;
  list(): string[];
  stop(): Promise<void>;
}

async function boot(): Promise<Booted> {
  const intents = new Map<string, IntentHandler>();
  const topics = new Map<string, unknown>();
  const token = crypto.randomUUID();
  const cliToken = crypto.randomUUID();
  let gate: ((key: string, agent: AgentKind, payload: unknown) => unknown) | undefined;
  const daemon = new DaemonServer({
    token, cliToken,
    intents: {
      [`${CLI_INTENT_PREFIX}session.gate`]: async (input) => {
        const { key, agent, payload } = input as { key: string; agent: AgentKind; payload: unknown };
        return { output: gate?.(key, agent, payload) ?? null };
      },
    },
  });
  writeFileSync(cliEndpointPath(), JSON.stringify({ port: daemon.port, token: cliToken, pid: process.pid }), { mode: 0o600 });
  const server: HostServer = {
    publish: (topic, value) => {
      topics.set(topic, value);
      daemon.publish(topic, value);
    },
    emit: (topic, value) => daemon.emit(topic, value),
    registerIntent: (name, handler) => {
      intents.set(name, handler);
      daemon.registerIntent(name, handler);
    },
    registerStream: (name, handler) => daemon.registerStream(name, handler),
    registerRoute: (prefix, handler) => daemon.registerRoute(prefix, handler),
    port: daemon.port,
  };
  const host = new AppHost({
    server, store, home: engineHome,
    assemble: () => ({ meetingNotices: [], packsRoot: join(repo, "server", "packs") }) as unknown as CoreServices,
  });
  host.clients.attach({ pid: process.pid, spawnHelper: () => { throw new Error("헬퍼 없음"); } });
  const engine = installEngine(host, {
    home: engineHome, agyWorkspace: join(home, "agy-workspace"), browserShimRoot: join(home, "browser"), claims: new SessionClaims(() => false),
  });
  gate = (key, agent, payload) => engine.gate(key, agent, payload);
  host.use(engine);
  host.use(installSessions(host, engine, { worktreesRoot: join(home, "worktrees") }));
  await host.bootstrap();
  for (const agent of [parentAgent, workerAgent]) engine.permissionModes.rememberConfig(agent, { model: MODELS[agent] });
  engine.permissionModes.rememberAgent(parentAgent);
  return {
    engine, port: daemon.port, token,
    call: <T>(name: string, input: unknown): Promise<T> => {
      const handler = intents.get(name);
      if (handler === undefined) throw new Error(`의도가 없습니다: ${name}`);
      return Promise.resolve(handler(input)) as Promise<T>;
    },
    list: () => {
      const list = topics.get(SESSIONS_LIST_TOPIC) as SessionListState | undefined;
      return [...(list?.pinned ?? []), ...(list?.groups ?? []).flatMap((group) => group.rows)]
        .map((row) => `${row.parentKey !== undefined ? "  ↳ " : ""}${row.title}${row.meta !== undefined ? ` (${row.meta})` : ""} [${row.statusLabel}]`);
    },
    stop: async () => {
      await host.shutdown().catch(() => undefined);
      daemon.stop();
    },
  };
}

const sleep = (ms: number): Promise<void> => new Promise((done) => setTimeout(done, ms));
async function until(what: string, condition: () => boolean, seconds: number): Promise<void> {
  const deadline = Date.now() + seconds * 1000;
  while (!condition()) {
    if (Date.now() > deadline) throw new Error(`시간 초과 — ${what}`);
    await sleep(300);
  }
}
const snapshot = (session: LiveSession) => session.controller.snapshot;
const users = (session: LiveSession): string[] => snapshot(session).items.flatMap((item) => (item.content.kind === "user" && item.parentToolUseID === undefined ? [item.content.text] : []));
const replies = (session: LiveSession): string[] => snapshot(session).items.flatMap((item) => (item.content.kind === "assistant" && item.parentToolUseID === undefined ? [item.content.text.trim()] : []));
const calls = (session: LiveSession) => snapshot(session).items.flatMap((item) => (item.content.kind === "tool" ? [item.content.call] : []));
const tools = (session: LiveSession): string[] => calls(session).map((call) => `${call.name} ${call.state}: ${(call.result ?? "").replace(/\s+/g, " ").slice(0, 120)}`);
const notices = (session: LiveSession): string[] => snapshot(session).items.flatMap((item) => (item.content.kind === "notice" ? [`${item.content.notice.kind}: ${item.content.notice.text}`.slice(0, 200)] : []));
const idle = (session: LiveSession): boolean => {
  const status = snapshot(session).status;
  return status.sessionID !== undefined && !status.isTurnActive && status.isStarting !== true;
};
const sessionTools = (session: LiveSession): string[] => {
  const registered = (McpHttpEndpoints.shared as unknown as { sessions: Map<string, { servers: Map<string, { tools: { name: string }[] }> }> }).sessions;
  return registered.get(session.id)?.servers.get(SESSION_MCP_SERVER)?.tools.map((tool) => tool.name) ?? [];
};
const tag = (): string => crypto.randomUUID().slice(0, 6).toUpperCase();

if (serve) {
  const app = await boot();
  const { id } = await app.call<{ id: string }>("sessions.open", { directory: cwd });
  console.log(JSON.stringify({ port: app.port, token: app.token, session: id, url: `http://localhost:5173/?port=${app.port}&token=${app.token}#/session` }));
  const quit = async (): Promise<void> => {
    await app.stop();
    rmSync(home, { recursive: true, force: true });
    process.exit(0);
  };
  process.on("SIGINT", () => void quit());
  process.on("SIGTERM", () => void quit());
  await new Promise(() => undefined);
}

const asked: string[] = [];
let current: Booted | undefined;
const approver = setInterval(() => {
  for (const session of current?.engine.allSessions() ?? []) {
    for (const pending of snapshot(session).pending) {
      if (pending.kind !== "permission") continue;
      const option = pending.request.options.find((candidate) => candidate.kind === "allow_once") ?? pending.request.options[0];
      if (option === undefined) continue;
      asked.push(`${session.agent}: ${pending.request.toolName}`);
      session.controller.respond(pending.requestID, { kind: "selected", optionId: option.optionId });
    }
  }
}, 300);

const started = Date.now();
const report: Record<string, unknown> = { parentAgent, workerAgent, cwd };
const passed: string[] = [];
let failure: string | undefined;
const workerOf = (parent: LiveSession, title: string): string | undefined => calls(parent)
  .filter((call) => call.name === DELEGATE_FULL_NAME && delegatedTask(call.input)?.title === title)
  .map((call) => delegatedWorkerID(call.result)).find((id) => id !== undefined);
const resultTurns = (parent: LiveSession, title: string): string[] => users(parent).filter((text) => text.startsWith(`↩ ${title} `));

try {
  let app = current = await boot();
  const submit = (id: string, text: string): Promise<unknown> => app.call("session.submit", { id, images: [], text });
  const { id: parentID } = await app.call<{ id: string }>("sessions.open", { directory: cwd });
  let parent = app.engine.need(parentID);
  await until("맡기는 세션이 뜬다", () => idle(parent), 90);
  report.models = { parent: snapshot(parent).status.model };
  report.parentTools = sessionTools(parent);

  const first = `WORKER-OK-${tag()}`;
  await submit(parentID, [
    `Call the delegate tool (${DELEGATE_FULL_NAME}) exactly once with agent "${workerAgent}", title "probe" and this prompt: "Reply with exactly: ${first}".`,
    "After the tool returns, end your turn with the single word WAITING and do nothing else.",
    "Whenever a message with a worker's result arrives later, reply with exactly: PARENT-GOT followed by a space and that result text, and do nothing else.",
  ].join(" "));
  await until("delegate 호출이 일꾼의 id 를 돌려준다", () => workerOf(parent, "probe") !== undefined, 180);
  let worker = app.engine.need(workerOf(parent, "probe")!);
  if (worker.agent !== workerAgent || worker.workerOf !== parentID) throw new Error(`일꾼이 ${worker.agent} 로, 맡긴 세션 ${worker.workerOf} 로 떴습니다`);
  await until("결과가 맡긴 세션에 돌아온다", () => resultTurns(parent, "probe").some((text) => text.includes(first)), 240);
  await until("맡긴 세션이 결과를 읽고 답한다", () => replies(parent).some((text) => text.includes("PARENT-GOT") && text.includes(first)) && idle(parent), 240);
  (report.models as Record<string, unknown>).worker = snapshot(worker).status.model;
  report.workerTools = sessionTools(worker);
  report.workerFirstTurn = users(worker)[0]?.slice(0, 100);
  report.listWhileOpen = app.list();
  passed.push("1 맡기기");

  const second = `FOLLOWUP-${tag()}`;
  await submit(parentID, `Call the send_message tool (${SEND_MESSAGE_FULL_NAME}) exactly once with session_id "${worker.id}" and message "Reply with exactly: ${second}". After it returns, end your turn with the single word WAITING.`);
  await until("다시 건 말의 답이 돌아온다", () => resultTurns(parent, "probe").some((text) => text.includes(second)), 240);
  await until("맡긴 세션이 둘째 결과를 읽는다", () => replies(parent).some((text) => text.includes(second)) && idle(parent), 240);
  passed.push("2 다시 말 걸기");

  const sessionsBefore = app.engine.allSessions().length;
  const third = `CONSULT-OK-${tag()}`;
  await submit(parentID, `Call the consult tool (${CONSULT_FULL_NAME}) exactly once with agent "${workerAgent}" and this prompt: "Reply with exactly: ${third}". Then reply with exactly the text of the answer you got and nothing else.`);
  await until("consult 호출이 답을 돌려준다", () => calls(parent).some((call) => call.name === CONSULT_FULL_NAME && call.state === "succeeded" && (call.result ?? "").includes(third)), 240);
  await until("맡기는 세션의 턴이 끝난다", () => idle(parent), 180);
  if (app.engine.allSessions().length !== sessionsBefore) throw new Error("묻기가 세션을 띄웠습니다");
  passed.push("3 묻기");

  if (isRepository) {
    const mark = `WT-${tag()}`;
    await submit(parentID, [
      `Call the delegate tool (${DELEGATE_FULL_NAME}) exactly once with agent "${workerAgent}", title "wt-probe", isolation "worktree" and this prompt:`,
      `"Create a file named wt-probe.txt in your current working directory whose content is the single line ${mark}. Then reply with exactly: WT-DONE".`,
      "After the tool returns, end your turn with the single word WAITING.",
    ].join(" "));
    await until("worktree 일꾼이 뜬다", () => workerOf(parent, "wt-probe") !== undefined, 180);
    const isolated = app.engine.need(workerOf(parent, "wt-probe")!);
    await until("worktree 일꾼의 결과가 돌아온다", () => resultTurns(parent, "wt-probe").length > 0, 300);
    await until("맡긴 세션이 그 결과를 읽는다", () => idle(parent) && idle(isolated), 240);
    const directory = isolated.launchTarget.directory;
    const file = join(directory, "wt-probe.txt");
    report.worktree = {
      kind: isolated.launchTarget.kind, apart: directory !== cwd, underWorktreesRoot: directory.includes(join(home, "worktrees")) || directory.includes("/worktrees/"),
      written: existsSync(file) && readFileSync(file, "utf8").includes(mark), leaked: existsSync(join(cwd, "wt-probe.txt")), result: resultTurns(parent, "wt-probe")[0]?.slice(0, 80),
    };
    if (isolated.launchTarget.kind !== "worktree" || directory === cwd) throw new Error(`worktree 일꾼이 ${directory} (${isolated.launchTarget.kind}) 에서 돌았습니다`);
    if (!existsSync(file) || existsSync(join(cwd, "wt-probe.txt"))) throw new Error(`worktree 일꾼의 파일이 제자리에 없습니다: ${JSON.stringify(report.worktree)}`);
    passed.push("4 worktree 격리");
  } else {
    report.worktree = "건너뜀 — 작업 폴더가 git 저장소가 아니다";
  }

  await submit(parentID, [
    `Call the delegate tool (${DELEGATE_FULL_NAME}) exactly once with agent "${workerAgent}", title "slow-probe" and this prompt:`,
    "\"Run this shell command exactly once with your shell tool: sleep 100 . When it finishes reply with exactly: SLOW-DONE\".",
    "After the tool returns, end your turn with the single word WAITING.",
  ].join(" "));
  await until("느린 일꾼이 뜬다", () => workerOf(parent, "slow-probe") !== undefined, 180);
  const slow = app.engine.need(workerOf(parent, "slow-probe")!);
  await until("느린 일꾼이 명령을 돌린다", () => calls(slow).some((call) => call.state === "running" && call.kind === "execute"), 180);
  await until("맡기는 세션이 쉰다", () => idle(parent), 120);
  const waiting = app.engine.outstanding(parent);
  await submit(parentID, `Call the stop_worker tool (${STOP_WORKER_FULL_NAME}) exactly once with session_id "${slow.id}". Then reply with exactly: STOPPED-IT`);
  await until("stop_worker 호출이 끝난다", () => calls(parent).some((call) => call.name === STOP_WORKER_FULL_NAME && call.state === "succeeded"), 180);
  await until("느린 일꾼의 턴이 멈춘다", () => idle(slow), 60);
  await until("맡기는 세션의 턴이 끝난다", () => idle(parent), 120);
  await sleep(3000);
  report.stop = {
    waitingBefore: waiting, waitingAfter: app.engine.outstanding(parent), workerNotices: notices(slow), workerStillOpen: slow.isRunning,
    resultTurns: resultTurns(parent, "slow-probe").length, stopResult: calls(parent).find((call) => call.name === STOP_WORKER_FULL_NAME)?.result,
  };
  if (resultTurns(parent, "slow-probe").length > 0) throw new Error("멈춘 일꾼의 끝이 맡긴 세션에 돌아왔습니다");
  if (app.engine.outstanding(parent) !== 0 || !slow.isRunning) throw new Error(`멈춘 뒤의 상태가 다릅니다: ${JSON.stringify(report.stop)}`);
  if (!notices(slow).some((line) => line.startsWith("interrupted"))) throw new Error(`느린 일꾼이 멈추지 않았습니다: ${notices(slow).join(" | ")}`);
  passed.push("5 멈추기");
  report.parentToolsUsed = tools(parent);

  const parentSessionID = parent.sessionID!;
  const workerSessionID = worker.sessionID!;
  await app.stop();
  app = current = await boot();
  report.listAfterRestart = app.list();
  const resumedWorker = app.engine.need((await app.call<{ id: string }>("sessions.resumePast", { sessionID: workerSessionID, cwd, agent: workerAgent })).id);
  await until("이어 연 일꾼이 뜬다", () => idle(resumedWorker), 120);
  const resumedParent = app.engine.need((await app.call<{ id: string }>("sessions.resumePast", { sessionID: parentSessionID, cwd, agent: parentAgent })).id);
  await until("이어 연 맡긴 세션이 뜬다", () => idle(resumedParent), 120);
  parent = resumedParent;
  worker = resumedWorker;
  report.restored = { workerOf: worker.workerOf, parentSessionID, workerTools: sessionTools(worker), parentTools: sessionTools(parent), list: app.list() };
  if (worker.workerOf === undefined) throw new Error("이어 연 일꾼이 일꾼으로 뜨지 않았습니다");
  if (sessionTools(worker).includes("delegate") || !sessionTools(parent).includes("delegate")) throw new Error(`이어 연 세션의 도구가 다릅니다: ${JSON.stringify(report.restored)}`);
  if (!app.list().some((row) => row.startsWith("  ↳ "))) throw new Error(`이어 연 일꾼이 맡긴 세션 아래에 서지 않았습니다: ${app.list().join(" / ")}`);
  const fourth = `RESTORED-${tag()}`;
  await app.call("session.submit", {
    id: parent.id, images: [],
    text: `Call the send_message tool (${SEND_MESSAGE_FULL_NAME}) exactly once with session_id "${worker.id}" and message "Reply with exactly: ${fourth}". After it returns, end your turn with the single word WAITING. When the worker's result arrives, reply with exactly: PARENT-GOT followed by a space and that result text.`,
  });
  await until("다시 켠 뒤에도 답이 돌아온다", () => users(parent).some((text) => text.startsWith("↩") && text.includes(fourth)), 300);
  await until("맡긴 세션이 그 결과를 읽는다", () => replies(parent).some((text) => text.includes(fourth)) && idle(parent), 240);
  passed.push("6 다시 켠 뒤");
} catch (error) {
  failure = error instanceof Error ? error.message : String(error);
  report.sessions = (current?.engine.allSessions() ?? []).map((session) => ({
    title: session.title(), agent: session.agent, startError: session.startError, users: users(session).map((text) => text.slice(0, 160)),
    replies: replies(session).map((text) => text.slice(0, 200)), tools: tools(session), notices: notices(session),
  }));
} finally {
  clearInterval(approver);
  console.log(JSON.stringify({ ...report, passed, asked, seconds: Math.round((Date.now() - started) / 1000), ...(failure !== undefined ? { failure } : {}) }, null, 2));
  await current?.stop();
  rmSync(home, { recursive: true, force: true });
}
process.exit(failure === undefined ? 0 : 1);
