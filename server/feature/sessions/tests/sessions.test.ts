import { afterEach, describe, expect, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { CoreServices } from "../../../app/assembly.ts";
import { AppHost, type HostServer } from "../../../core/host/host.ts";
import { serverCliPath, supportDirectory } from "../../../core/data/paths.ts";
import { skillsDirOff } from "../../../core/data/pack-links.ts";
import { DESKTOP_ONLY_SKILLS, serverAgents } from "../../../core/engine/agents.ts";
import type { NotificationEvent } from "../../../../shared/protocol/app.ts";
import { install, type SessionsModule } from "../module.ts";
import { install as installEngine, type SessionEngine, type SessionEngineOptions } from "../../../core/session/engine.ts";
import { ENGINE_PACKS } from "../../../core/session/packs.ts";
import {
  SESSIONS_ATTENTION_TOPIC, SESSIONS_LIST_TOPIC, SESSIONS_LIVE_TOPIC, SESSIONS_MOOD_TOPIC,
  sessionComposerTopic, sessionItemsTopic, sessionTopic,
  type ComposerInjection, type LiveSessionsState, type SessionAttentionState, type SessionCloseReply, type SessionHead, type SessionItemsPatch,
  type SessionItemsSnapshot, type SessionListState, type SessionMood, type SessionWorktreeList,
} from "../../../../shared/protocol/sessions.ts";
import { diffItems } from "../../../core/session/session-feed.ts";
import { SessionShellContext } from "../../../core/session/shell-environment.ts";
import type { IntentHandler } from "../../../../shared/protocol/daemon.ts";
import { newConversationItem, USER_SHELL_TOOL, type ConversationItem } from "../../../../shared/session/conversation-model.ts";
import { QUIT_CONTINUATION, SLEEP_CONTINUATION } from "../../../../shared/session/auto-continuation.ts";
import { isPermissionPending } from "../../../../shared/session/pending-interaction.ts";
import type { JSONObject, JSONValue } from "../../../../shared/session/json-value.ts";
import { SessionClaims, type AgentSessionSpec } from "../../../../drivers/index.ts";
import { newIntegrationSettings } from "../../../../shared/models/integration-settings.ts";
import { LocalStore } from "../../../core/data/local-store.ts";
import { ShellProcessRunner, type ProcessRunning } from "../../../core/data/process-runner.ts";
import { compactLanguageContext } from "../../../core/session/compact-language.ts";
import { FakeAgent, until, type FakeAgentInit, type FakeUpdate, type PromptScript } from "../../../../drivers/tests/fake-agent.ts";
import { planner, ranCommand, toolStep, userInput, writeAgyConversation } from "../../../../drivers/tests/fake-agy-conversation.ts";
import { callHttpTool, mcpRequest } from "../../../../drivers/tests/mcp-call.ts";
import { SERVER_SESSION_ENV, SESSION_GATE_ENV } from "../../../../tools/src/app/protocol.ts";
import { peerSessions } from "../peers.ts";
import type { SpawnedTaskRecord } from "../spawn-tasks.ts";
import { workerTurnResult, type SessionWorkers } from "../workers.ts";
import { delegatedWorkerID, workerPromptDisplay } from "../../../../shared/session/delegate.ts";

class FakeServer implements HostServer {
  published: { topic: string; value: unknown }[] = [];
  emitted: { topic: string; value: unknown }[] = [];
  intents = new Map<string, IntentHandler>();
  readonly port = 7357;

  publish(topic: string, value: unknown): void {
    this.published.push({ topic, value: JSON.parse(JSON.stringify(value)) });
  }

  emit(topic: string, value: unknown): void {
    this.emitted.push({ topic, value: JSON.parse(JSON.stringify(value)) });
  }

  registerIntent(name: string, handler: IntentHandler): void {
    if (this.intents.has(name)) throw new Error(`dup ${name}`);
    this.intents.set(name, handler);
  }

  last<T>(topic: string): T | undefined {
    return this.published.findLast((entry) => entry.topic === topic)?.value as T | undefined;
  }

  count(topic: string): number {
    return this.published.filter((entry) => entry.topic === topic).length;
  }

  events<T>(topic: string): T[] {
    return this.emitted.filter((entry) => entry.topic === topic).map((entry) => entry.value as T);
  }

  call<T = unknown>(name: string, args: unknown): Promise<T> {
    const handler = this.intents.get(name);
    if (handler === undefined) throw new Error(`의도가 없습니다: ${name}`);
    return handler(args) as Promise<T>;
  }
}

interface AgentPlan {
  init?: FakeAgentInit;
  script?: PromptScript;
  replay?: FakeUpdate[];
  listed?: JSONObject[];
}

interface World {
  server: FakeServer;
  store: LocalStore;
  host: AppHost;
  module: SessionsModule;
  engine: SessionEngine;
  agents: FakeAgent[];
  specs: AgentSessionSpec[];
  plans: AgentPlan[];
  root: string;
  workspace: string;
  worktreesRoot: string;
  shellRuns: number;
}

const roots: string[] = [];
const hosts: AppHost[] = [];
let agentCount = 0;

afterEach(async () => {
  for (const host of hosts.splice(0)) await host.shutdown();
  for (const root of roots.splice(0)) rmSync(root, { recursive: true, force: true });
});

async function makeWorld(init: {
  store?: LocalStore;
  unattended?: boolean;
  liveElsewhere?: Set<string>;
  resolveExecutable?: (name: string, path: string | undefined) => string | undefined;
  workspace?: string;
  worktreesRoot?: string;
  sessionCap?: number;
  enginePacks?: boolean;
  localTools?: SessionEngineOptions["localTools"];
  probeAgent?: SessionEngineOptions["probeAgent"];
  prewarm?: boolean;
} = {}): Promise<World> {
  const root = mkdtempSync(join(tmpdir(), "sessions-test-"));
  roots.push(root);
  const home = join(root, "home");
  const workspace = init.workspace ?? join(root, "ws");
  const worktreesRoot = init.worktreesRoot ?? join(root, "session-worktrees");
  for (const dir of [home, join(workspace, "alpha"), join(workspace, "soguem")]) mkdirSync(dir, { recursive: true });
  writeFileSync(join(workspace, "note.txt"), "파일은 목록에 넣지 않는다");
  const packsRoot = join(workspace, "soguem", "server", "packs");
  if (init.enginePacks === true) for (const pack of ENGINE_PACKS) mkdirSync(join(packsRoot, pack), { recursive: true });

  const server = new FakeServer();
  const store = init.store ?? LocalStore.temporary();
  const host = new AppHost({
    server, store, home,
    defaultSettings: () => newIntegrationSettings({ soguemRepoPath: join(workspace, "soguem"), claudeExecutable: "claude" }),
    assemble: () => ({ meetingNotices: [], packsRoot }) as unknown as CoreServices,
  });
  hosts.push(host);
  if (init.unattended !== true) host.clients.attach({ pid: 1, spawnHelper: () => { throw new Error("헬퍼 없음"); } });

  const world: World = {
    server, store, host, agents: [], specs: [], plans: [], root, workspace, worktreesRoot, shellRuns: 0,
    module: undefined as unknown as SessionsModule, engine: undefined as unknown as SessionEngine,
  };
  const liveElsewhere = init.liveElsewhere ?? new Set<string>();
  const runner: ProcessRunning = { run: async () => ({ exitCode: 128, stdout: "", stderr: "not a git repository" }) };
  const engine = installEngine(host, {
    resumeDelayMs: 0,
    makeConnection: (spec, open) => {
      world.specs.push(spec);
      const plan = world.plans.shift() ?? {};
      agentCount += 1;
      const agent = new FakeAgent({ sessionID: `sid-${agentCount}`, spec, open, ...plan.init });
      if (plan.script !== undefined) agent.script = plan.script;
      if (plan.replay !== undefined) agent.replay = plan.replay;
      if (plan.listed !== undefined) agent.listed = plan.listed;
      world.agents.push(agent);
      return agent;
    },
    shell: new SessionShellContext(
      async () => {
        world.shellRuns += 1;
        return undefined;
      },
      () => ({ shell: "/bin/zsh", environment: { PATH: "/login/bin", HOME: home } }),
      home,
    ),
    home,
    attentionTiming: { summaryWaitMs: 150, pollMs: 10 },
    ...(init.sessionCap !== undefined ? { sessionCap: init.sessionCap } : {}),
    claims: new SessionClaims((sessionID) => liveElsewhere.has(sessionID)),
    runner,
    agyWorkspace: join(root, "agy-workspace"),
    browserShimRoot: join(root, "browser"),
    ...(init.resolveExecutable !== undefined ? { resolveExecutable: init.resolveExecutable } : {}),
    ...(init.localTools !== undefined ? { localTools: init.localTools } : {}),
    ...(init.probeAgent !== undefined ? { probeAgent: init.probeAgent, modelProbeDelayMs: 0 } : {}),
    publishIntervalMs: 1,
  });
  world.engine = engine;
  world.module = install(host, engine, {
    worktreesRoot,
    ...(init.prewarm === true ? { prewarm: { delayMs: 0 } } : {}),
  });
  host.use(engine);
  host.use(world.module);
  await host.bootstrap();
  return world;
}

async function openTab(world: World, name = "alpha", plan?: AgentPlan): Promise<{ id: string; agent: FakeAgent }> {
  if (plan !== undefined) world.plans.push(plan);
  const { id } = await world.server.call<{ id: string }>("sessions.open", { directory: join(world.workspace, name) });
  const agent = world.agents.at(-1)!;
  await booted(world, id);
  return { id, agent };
}

const AGY_MODEL = {
  id: "model", name: "Model", category: "model", currentValue: "gemini-4-neon",
  options: [{ value: "gemini-4-neon", name: "Gemini 4 Neon" }, { value: "gemini-3.8-flash", name: "Gemini 3.8 Flash" }],
};

async function openAgyTab(world: World, name = "alpha"): Promise<{ id: string }> {
  world.engine.permissionModes.rememberAgent("agy");
  const { id } = await world.server.call<{ id: string }>("sessions.open", { directory: join(world.workspace, name) });
  await booted(world, id);
  return { id };
}

async function booted(world: World, id: string): Promise<void> {
  const session = world.engine.session(id)!;
  await until(() => {
    const status = session.controller.snapshot.status;
    return status.sessionID !== undefined && status.isStarting !== true;
  });
  await synced(world, id);
}

async function synced(world: World, id: string): Promise<void> {
  const session = world.engine.session(id);
  if (session === undefined) return;
  await until(() => session.model.revision === session.controller.snapshot.revision);
}

async function turnsDone(world: World, id: string, agent: FakeAgent, prompts = 1): Promise<void> {
  const session = world.engine.session(id)!;
  await until(() => agent.prompts.length >= prompts && !session.controller.snapshot.status.isTurnActive);
  await synced(world, id);
}

async function talk(world: World, sessionID: string, text: string, name = "alpha"): Promise<{ id: string; agent: FakeAgent }> {
  const tab = await openTab(world, name, { init: { sessionID } });
  await world.server.call("session.submit", { id: tab.id, text, images: [] });
  await turnsDone(world, tab.id, tab.agent);
  return tab;
}

function heldTurns(holds: (text: string) => boolean = () => true): { script: PromptScript; release: (stop?: string) => void; readonly open: number } {
  const open: ((stop: string) => void)[] = [];
  const script: PromptScript = (fake, { text }) => {
    if (!holds(text)) return "end_turn";
    const before = fake.cancelled;
    return new Promise<string>((resolve) => {
      const timer = setInterval(() => {
        if (fake.cancelled === before) return;
        finish("cancelled");
      }, 5);
      const finish = (stop: string) => {
        clearInterval(timer);
        const index = open.indexOf(finish);
        if (index !== -1) open.splice(index, 1);
        resolve(stop);
      };
      open.push(finish);
    });
  };
  return {
    script,
    release: (stop = "end_turn") => open[0]?.(stop),
    get open() {
      return open.length;
    },
  };
}

const PERMISSION_OPTIONS = [
  { optionId: "allow", name: "Allow", kind: "allow_once" },
  { optionId: "reject", name: "Reject", kind: "reject_once" },
];

const settle = (milliseconds = 30): Promise<void> => new Promise((resolve) => setTimeout(resolve, milliseconds));
const working = (): Promise<void> => Bun.sleep(25);
const head = (world: World, id: string): SessionHead | undefined => world.server.last<SessionHead>(sessionTopic(id));
const live = (world: World): LiveSessionsState => world.server.last<LiveSessionsState>(SESSIONS_LIVE_TOPIC)!;
const texts = (agent: FakeAgent): string[] => agent.prompts.map((prompt) => prompt.text);
const claudeArgv = (world: World, spec: AgentSessionSpec): string[] => serverAgents(join(world.root, "agy-workspace")).get("claude").command(spec).argv;
const flagValue = (argv: string[], flag: string): string | undefined => {
  const at = argv.indexOf(flag);
  return at === -1 ? undefined : argv[at + 1];
};
const items = async (world: World, id: string): Promise<ConversationItem[]> =>
  (await world.server.call<SessionItemsSnapshot>("session.items", { id })).items;

async function switchToAgy(
  world: World, id: string, options: { carry?: { draft: string }; init?: FakeAgentInit; script?: PromptScript; others?: number } = {},
): Promise<string> {
  world.engine.models.observe("agy", [AGY_MODEL], {});
  world.plans.push({ init: { configOptions: [AGY_MODEL], ...options.init }, ...(options.script !== undefined ? { script: options.script } : {}) });
  const known = new Set(live(world).sessions.map((session) => session.id));
  await world.server.call("session.setModel", { id, value: "agy:gemini-4-neon", ...(options.carry !== undefined ? { carry: options.carry } : {}) });
  await until(() => live(world).sessions.length === 1 + (options.others ?? 0) && live(world).sessions.some((session) => !known.has(session.id)));
  const next = live(world).sessions.find((session) => !known.has(session.id))!.id;
  await booted(world, next);
  return next;
}
const shownUsers = (list: ConversationItem[]): [string, boolean][] =>
  list.flatMap((item): [string, boolean][] => (item.content.kind === "user" ? [[item.content.text, item.carried === true]] : []));

describe("diffItems — 객체가 같은가만 본다", () => {
  const item = (id: string, text = id): ConversationItem => newConversationItem({ id, content: { kind: "user", text } });

  test("뒤에 붙기만 하면 ids 없이 새 항목만 싣는다", () => {
    const a = item("a");
    const b = item("b");
    expect(diffItems([a], [a, b])).toEqual({ upsert: [b] });
  });

  test("같은 자리의 항목이 새 객체로 바뀌면 그것만 싣는다", () => {
    const a = item("a");
    const b = item("b");
    const b2 = item("b", "고친 글");
    expect(diffItems([a, b], [a, b2])).toEqual({ upsert: [b2] });
  });

  test("바뀐 것이 없으면 undefined — 순번을 올리지 않는다", () => {
    const a = item("a");
    expect(diffItems([a], [a])).toBeUndefined();
  });

  test("가운데 끼거나 빠지면 전체 순서와 새 항목을 싣는다", () => {
    const a = item("a");
    const b = item("b");
    const c = item("c");
    expect(diffItems([a, c], [a, b, c])).toEqual({ ids: ["a", "b", "c"], upsert: [b] });
    expect(diffItems([a, b, c], [a, c])).toEqual({ ids: ["a", "c"], upsert: [] });
  });

  test("내용이 같아도 새 객체면 싣는다 — 내용은 견주지 않는다", () => {
    expect(diffItems([item("a")], [item("a")])?.upsert).toHaveLength(1);
  });
});

describe("세션 탭 — 열기·주제", () => {
  test("sessions.live 는 시작 폴더(숨김·파일 제외)와 빈 목록으로 시작한다", async () => {
    const world = await makeWorld();
    const state = live(world);
    expect(state.sessions).toEqual([]);
    expect(state.launchTargets.map((target) => target.label)).toEqual(["alpha", "soguem"]);
    expect(state.launchTargets[0]).toEqual({ kind: "repo", label: "alpha", directory: join(world.workspace, "alpha") });
    expect(state.launchTargetsTitle).toBe(world.workspace);
  });

  test("sessions.open 은 그 폴더에서 세션을 띄우고 목록·초점·머리를 낸다", async () => {
    const world = await makeWorld();
    const { id, agent } = await openTab(world);
    const state = live(world);
    expect(state.focusedSessionID).toBe(id);
    expect(state.sessions).toHaveLength(1);
    expect(state.sessions[0]).toMatchObject({
      id, title: "alpha", agent: "claude", isRunning: true, phase: { kind: "ready" }, phaseLabel: "대기", pendingCount: 0,
    });
    expect(agent.calls).toEqual(["open"]);
    expect(agent.opens).toEqual([{ kind: "new", cwd: join(world.workspace, "alpha") }]);
    expect(head(world, id)).toMatchObject({ id, title: "alpha", agent: "claude", phase: { kind: "ready" }, itemsSeq: 0, itemCount: 0, pending: [], queued: [] });
    expect(head(world, id)!.status).toMatchObject({ sessionID: agent.sessionID, model: "sonnet", effort: "medium", permissionMode: "default" });
  });

  test("세션 명세 — 로그인 셸 env 위에 앱의 env, 폴더, 관문 훅, 앱 도구·턴 도구의 규칙", async () => {
    const world = await makeWorld();
    const { id, agent } = await openTab(world);
    const spec = world.specs[0]!;
    expect(spec).toMatchObject({ agent: "claude", cwd: join(world.workspace, "alpha"), executable: "claude" });
    expect(spec.env).toMatchObject({ PATH: "/login/bin", [SESSION_GATE_ENV]: id, [SERVER_SESSION_ENV]: "1" });
    expect(spec.mcpServers.map((server) => server.name)).toEqual(expect.arrayContaining(["turn", "preview", "session"]));
    expect(spec.mcpServers[0]!.url).toStartWith("http://127.0.0.1:7357/mcp/");
    expect(spec.systemPromptAppend).toContain("mcp__turn__wrap_up");
    expect(spec.gateCommand).toBeDefined();
    expect(spec.gate).toBeDefined();
    expect(agent.spec).toBe(spec);
    const argv = claudeArgv(world, spec);
    expect(argv).toEqual(expect.arrayContaining(["--thinking=adaptive", "--thinking-display", "summarized", "--permission-prompt-tool=stdio"]));
    const mcp = JSON.parse(flagValue(argv, "--mcp-config")!) as { mcpServers: Record<string, { type: string; url: string }> };
    expect(Object.keys(mcp.mcpServers)).toEqual(spec.mcpServers.map((server) => server.name));
    expect(Object.values(mcp.mcpServers).map((server) => server.type)).toEqual(spec.mcpServers.map(() => "http"));
    const flags = JSON.parse(flagValue(argv, "--settings")!) as JSONObject;
    expect(flags.enabledPlugins).toEqual(skillsDirOff());
    expect(flags.skillOverrides).toEqual(Object.fromEntries(DESKTOP_ONLY_SKILLS.map((name) => [name, "off"])));
  });

  test("모델 목록은 모든 에이전트의 모델을 묶음으로 싣는다 — 지금 세션의 에이전트가 앞이고 능력도 그 에이전트의 것이다", async () => {
    const world = await makeWorld();
    const { id } = await openTab(world);
    expect(head(world, id)!.models.groups.map((group) => group.agent)).toEqual(["claude"]);
    world.engine.models.observe("agy", [AGY_MODEL], {});
    await until(() => head(world, id)!.models.groups.length === 2);
    const { models, capabilities } = head(world, id)!;
    expect(models.groups.map((group) => [group.agent, group.label])).toEqual([["claude", "Claude"], ["agy", "Antigravity"]]);
    expect(models.groups[0]!.items.map((item) => [item.key, item.current])).toEqual([["claude:sonnet", true], ["claude:haiku", false]]);
    expect(models.groups[1]!.items.map((item) => item.key)).toEqual(["agy:gemini-4-neon", "agy:gemini-3.8-flash"]);
    expect(capabilities).toEqual({ ultrathinkKeyword: true });
  });

  test("같은 에이전트의 두 세션이 다른 모델 목록을 알려도 카탈로그가 두 목록 사이를 오가지 않는다", async () => {
    const world = await makeWorld();
    const first = await openTab(world);
    const pinned = {
      id: "model", name: "Model", category: "model", currentValue: "claude-pinned",
      options: [{ value: "sonnet", name: "Sonnet" }, { value: "haiku", name: "Haiku" }, { value: "claude-pinned", name: "claude-pinned" }],
    };
    const mode = { id: "mode", name: "Mode", category: "mode", currentValue: "default", options: [{ value: "default", name: "default" }, { value: "plan", name: "plan" }] };
    const second = await openTab(world, "alpha", { init: { configOptions: [pinned, mode] } });
    const catalog = () => world.engine.models.models("claude").map((choice) => choice.value);
    const own = (id: string) => head(world, id)!.models.groups[0]!.items.map((item) => item.key);
    expect(own(first.id)).toEqual(["claude:sonnet", "claude:haiku"]);
    expect(own(second.id)).toEqual(["claude:sonnet", "claude:haiku", "claude:claude-pinned"]);
    expect(catalog()).toEqual(["sonnet", "haiku", "claude-pinned"]);
    await world.server.call("session.setPermissionMode", { id: first.id, value: "plan" });
    await until(() => head(world, first.id)!.status.permissionMode === "plan");
    expect(catalog()).toEqual(["sonnet", "haiku", "claude-pinned"]);
    expect(live(world).sessions.map((session) => [session.id, session.isRunning])).toEqual([[first.id, true], [second.id, true]]);
  });

  test("다른 에이전트의 모델을 고르면 그 에이전트로 갈아탄다 — 대화가 없던 세션은 닫고 치던 글을 넘긴다", async () => {
    const world = await makeWorld();
    const { id } = await openTab(world);
    world.engine.models.observe("agy", [AGY_MODEL], {});
    world.plans.push({ init: { configOptions: [AGY_MODEL] } });
    await world.server.call("session.setModel", { id, value: "agy:gemini-3.8-flash", carry: { draft: "치던 글" } });
    await until(() => live(world).sessions.length === 1 && live(world).sessions[0]!.agent === "agy");
    const next = live(world).sessions[0]!.id;
    await booted(world, next);
    expect(world.engine.session(id)).toBeUndefined();
    expect(live(world).focusedSessionID).toBe(next);
    const spec = world.specs[1]!;
    expect(spec).toMatchObject({ agent: "agy", cwd: join(world.workspace, "alpha"), executable: world.host.settings.agyExecutable });
    expect(world.agents[1]!.spec?.systemPromptAppend).toBe(spec.systemPromptAppend);
    expect(world.agents[1]!.configChanges).toEqual([{ configId: "model", value: "gemini-3.8-flash" }]);
    expect(head(world, next)).toMatchObject({ agent: "agy", capabilities: { ultrathinkKeyword: false } });
    await world.server.call("session.items", { id: next });
    await until(() => world.server.events<ComposerInjection>(sessionComposerTopic(next)).length === 1);
    expect(world.server.events<ComposerInjection>(sessionComposerTopic(next))).toEqual([{ draft: "치던 글" }]);
    world.plans.push({ init: { configOptions: [AGY_MODEL] } });
    await openTab(world, "soguem");
    expect(world.specs[2]!.agent).toBe("agy");
  });

  test("대화가 있는 세션에서 다른 에이전트의 모델을 고르면 같은 자리에서 갈아탄다 — 앞 대화를 화면에 잇고 모델에는 글로 넘겨준다", async () => {
    const world = await makeWorld();
    const { id } = await talk(world, "sid-keep", "남길 대화");
    world.engine.models.observe("agy", [AGY_MODEL], {});
    await until(() => head(world, id)!.models.groups.length === 2);
    await world.server.call("session.setPermissionMode", { id, value: "plan" });
    await until(() => head(world, id)!.status.permissionMode === "plan");
    const title = head(world, id)!.title;
    const before = world.engine.activity(id);
    const next = await switchToAgy(world, id, { carry: { draft: "치던 글" } });
    expect(world.engine.session(id)).toBeUndefined();
    await until(() => !world.agents[0]!.isRunning);
    expect(live(world).focusedSessionID).toBe(next);
    expect(head(world, next)).toMatchObject({ agent: "agy", title });
    expect(world.engine.activity(next)).toEqual(before);
    expect(world.agents[1]!.configChanges).toContainEqual({ configId: "mode", value: "plan" });
    const carried = await items(world, next);
    expect(shownUsers(carried)).toEqual([["남길 대화", true]]);
    expect(carried.at(-1)!.content).toMatchObject({ kind: "notice", notice: { kind: "info", text: "Gemini 4 Neon 모델로 이어 갑니다. 앞 대화 1턴은 다음 메시지와 함께 맥락으로 전달됩니다." } });
    expect(carried.some((item) => item.content.kind === "notice" && item.content.notice.kind === "ended")).toBe(false);
    await until(() => world.server.events<ComposerInjection>(sessionComposerTopic(next)).length === 1);
    expect(world.server.events<ComposerInjection>(sessionComposerTopic(next))).toEqual([{ draft: "치던 글" }]);
    await world.server.call("session.submit", { id: next, text: "이어서 해 줘", images: [] });
    await turnsDone(world, next, world.agents[1]!);
    expect(world.agents[1]!.prompts[0]!.text).toStartWith("<previous-conversation>");
    expect(world.agents[1]!.prompts[0]!.text).toContain("## User\n\n남길 대화");
    expect(world.agents[1]!.prompts[0]!.text).toEndWith("이어서 해 줘");
    expect(shownUsers(await items(world, next))).toEqual([["남길 대화", true], ["이어서 해 줘", false]]);
    await world.server.call("session.submit", { id: next, text: "하나 더", images: [] });
    await turnsDone(world, next, world.agents[1]!, 2);
    expect(world.agents[1]!.prompts[1]!.text).toBe("하나 더");
  });

  test("턴이 도는 중에는 다른 에이전트의 모델로 갈아타지 않는다 — 도는 턴을 말없이 끊지 않는다", async () => {
    const world = await makeWorld();
    const held = heldTurns();
    const { id, agent } = await openTab(world, "alpha", { script: held.script });
    world.engine.models.observe("agy", [AGY_MODEL], {});
    await world.server.call("session.submit", { id, text: "오래 걸리는 일", images: [] });
    await until(() => held.open === 1);
    await world.server.call("session.setModel", { id, value: "agy:gemini-4-neon" });
    await until(() => world.engine.session(id)!.controller.snapshot.items.some((item) =>
      item.content.kind === "notice" && item.content.notice.text.startsWith("응답이 끝난 뒤에 이 모델로 바꿀 수 있습니다")));
    expect(live(world).sessions.map((session) => session.agent)).toEqual(["claude"]);
    expect(agent.cancelled).toBe(0);
    held.release();
    await turnsDone(world, id, agent);
  });

  test("갈아탄 에이전트가 뜨지 못하면 앞 세션을 되살린다 — 그 대화를 이어 열고 까닭을 남긴다", async () => {
    const world = await makeWorld();
    const { id } = await talk(world, "sid-revert", "지킬 대화");
    world.engine.models.observe("agy", [AGY_MODEL], {});
    world.plans.push(
      { init: { configOptions: [AGY_MODEL], newSessionError: { code: -32000, message: "auth required" } } },
      { replay: [
        { sessionUpdate: "user_message_chunk", content: { type: "text", text: "지킬 대화" } },
        { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "네" } },
      ] },
    );
    await world.server.call("session.setModel", { id, value: "agy:gemini-4-neon", carry: { draft: "치던 글" } });
    await until(() => world.agents.length === 3 && live(world).sessions.length === 1 && live(world).sessions[0]!.agent === "claude");
    const restored = live(world).sessions[0]!.id;
    await booted(world, restored);
    expect(restored).not.toBe(id);
    expect(world.agents[2]!.opens[0]).toMatchObject({ kind: "load", sessionID: "sid-revert" });
    expect(live(world).focusedSessionID).toBe(restored);
    const shown = await items(world, restored);
    expect(shownUsers(shown)).toEqual([["지킬 대화", false]]);
    expect(shown.some((item) => item.content.kind === "notice" && item.content.notice.kind === "error"
      && item.content.notice.text.startsWith("Gemini 4 Neon 모델로 세션을 띄우지 못해 앞 세션으로 돌아왔습니다 · "))).toBe(true);
    world.module.publishLive();
    expect(live(await makeWorld({ store: world.store })).dormant.map((hit) => [hit.sessionID, hit.agent])).toEqual([["sid-revert", "claude"]]);
  });

  test("갈아탄 세션의 행 — 말을 걸기 전에는 앞 세션의 행을 딛고 서고(고정·보관이 그 행으로 간다), 말을 걸면 새 세션의 행이 그 자리를 잇는다", async () => {
    const first = await makeWorld();
    const { id } = await talk(first, "sid-row", "고정한 대화");
    await first.server.call("sessions.pin", { sessionID: "sid-row", pinned: true });
    const next = await switchToAgy(first, id);
    const rows = (world: World) => world.server.last<SessionListState>(SESSIONS_LIST_TOPIC)!;
    expect(rows(first).pinned.map((row) => [row.key, row.sessionID, row.actions.includes("unpin"), row.actions.includes("archive")]))
      .toEqual([[`live:${next}`, "sid-row", true, true]]);
    const restarted = await makeWorld({ store: first.store });
    expect(live(restarted).dormant.map((hit) => [hit.sessionID, hit.agent])).toEqual([["sid-row", "claude"]]);
    expect(rows(restarted).pinned.map((row) => row.key)).toEqual(["past:sid-row"]);
    await first.server.call("session.submit", { id: next, text: "이어서", images: [] });
    await turnsDone(first, next, first.agents[1]!);
    first.module.publishLive();
    const sessionID = first.agents[1]!.sessionID;
    expect(rows(first).pinned.map((row) => [row.key, row.sessionID])).toEqual([[`live:${next}`, sessionID]]);
    const later = await makeWorld({ store: first.store });
    expect(live(later).dormant.map((hit) => [hit.sessionID, hit.agent])).toEqual([[sessionID, "agy"]]);
    expect(rows(later).pinned.map((row) => row.key)).toEqual([`past:${sessionID}`]);
  });

  test("갈아탄 뒤 말을 걸지 않고 닫으면 앞 세션의 행도 지운다, 보관하면 앞 세션의 행으로 보관한다", async () => {
    const closing = await makeWorld();
    const closed = await switchToAgy(closing, (await talk(closing, "sid-close", "닫을 대화")).id);
    await closing.server.call("sessions.close", { id: closed });
    expect(live(await makeWorld({ store: closing.store })).dormant).toEqual([]);

    const archiving = await makeWorld();
    const archived = await switchToAgy(archiving, (await talk(archiving, "sid-shelf", "보관할 대화")).id);
    expect(await archiving.server.call<SessionCloseReply>("sessions.archive", { id: archived })).toBeNull();
    expect(live(archiving).sessions).toEqual([]);
    expect(live(archiving).archived?.map((hit) => [hit.sessionID, hit.agent])).toEqual([["sid-shelf", "claude"]]);
  });

  test("갈아탄 세션을 다시 열면 넘겨받은 앞 세션의 대화부터 잇는다 — 그 에이전트의 저장소에서 읽는다", async () => {
    const first = await makeWorld();
    const { id } = await openAgyTab(first);
    await first.server.call("session.submit", { id, text: "agy 대화", images: [] });
    await turnsDone(first, id, first.agents[0]!);
    const agySession = first.agents[0]!.sessionID;
    first.plans.push({ init: { sessionID: "sid-after" } });
    await first.server.call("session.setModel", { id, value: "claude:haiku" });
    await until(() => live(first).sessions.length === 1 && live(first).sessions[0]!.agent === "claude");
    const next = live(first).sessions[0]!.id;
    await booted(first, next);
    await first.server.call("session.submit", { id: next, text: "claude 로 이어서", images: [] });
    await turnsDone(first, next, first.agents[1]!);
    first.module.publishLive();

    const second = await makeWorld({ store: first.store });
    expect(live(second).dormant.map((hit) => [hit.sessionID, hit.agent])).toEqual([["sid-after", "claude"]]);
    writeAgyConversation(join(second.root, "home", ".gemini", "antigravity-cli"), agySession, [
      userInput("agy 대화"), planner({ response: "agy 의 답" }),
    ]);
    const cwd = join(second.workspace, "alpha");
    second.plans.push({ replay: [
      { sessionUpdate: "user_message_chunk", content: { type: "text", text: "claude 로 이어서" } },
      { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "claude 의 답" } },
    ] });
    const { id: resumed } = await second.server.call<{ id: string }>("sessions.resumePast", { sessionID: "sid-after", cwd });
    await booted(second, resumed);
    await until(() => shownUsers(second.engine.session(resumed)!.controller.snapshot.items).length === 2);
    await synced(second, resumed);
    const shown = await items(second, resumed);
    expect(shown.flatMap((item) => (item.content.kind === "user" || item.content.kind === "assistant" ? [[item.content.text, item.carried === true]] : [])))
      .toEqual([["agy 대화", true], ["agy 의 답", true], ["claude 로 이어서", false], ["claude 의 답", false]]);
    expect(second.specs[0]!.agent).toBe("claude");
    await second.server.call("sessions.archive", { id: resumed });
    second.plans.push({ replay: [{ sessionUpdate: "user_message_chunk", content: { type: "text", text: "claude 로 이어서" } }] });
    const read = await second.server.call<{ items: ConversationItem[] }>("sessions.transcript", { sessionID: "sid-after", cwd, agent: "claude" });
    expect(shownUsers(read.items)).toEqual([["agy 대화", true], ["claude 로 이어서", false]]);
  });

  test("말을 걸기 전에 또 갈아타도 앞 대화는 한 번만 넘어간다 — 넘겨받고 보내지 못한 글을 그대로 넘긴다", async () => {
    const world = await makeWorld();
    const { id } = await talk(world, "sid-twice", "처음 대화");
    const agy = await switchToAgy(world, id);
    world.plans.push({ init: { sessionID: "sid-back" } });
    await world.server.call("session.setModel", { id: agy, value: "claude:haiku" });
    await until(() => live(world).sessions.length === 1 && live(world).sessions[0]!.agent === "claude");
    const back = live(world).sessions[0]!.id;
    await booted(world, back);
    expect(shownUsers(await items(world, back))).toEqual([["처음 대화", true]]);
    await world.server.call("session.submit", { id: back, text: "돌아와서 이어서", images: [] });
    await turnsDone(world, back, world.agents[2]!);
    const prompt = world.agents[2]!.prompts[0]!.text;
    expect(prompt.split("<previous-conversation>").length).toBe(2);
    expect(prompt).toContain("## User\n\n처음 대화");
    expect(prompt).toEndWith("돌아와서 이어서");
    world.module.publishLive();
    expect(world.engine.session(back)!.earlier).toEqual([{ sessionID: "sid-twice", agent: "claude", cwd: join(world.workspace, "alpha") }]);
    expect(live(await makeWorld({ store: world.store })).dormant.map((hit) => hit.sessionID)).toEqual(["sid-back"]);
  });

  test("에이전트를 적지 않은 모델 이름은 그 모델을 내는 에이전트를 찾는다 — 이 세션의 에이전트가 내면 그 자리에서 바꾼다", async () => {
    const world = await makeWorld();
    const { id, agent } = await openTab(world);
    world.engine.models.observe("agy", [AGY_MODEL], {});
    await world.server.call("session.submit", { id, text: "/model haiku", images: [] });
    await until(() => agent.configChanges.length === 1);
    expect(agent.configChanges).toEqual([{ configId: "model", value: "haiku" }]);
    expect(live(world).sessions.length).toBe(1);
    expect(world.engine.resolveModel("gemini-4-neon", "claude")).toEqual({ agent: "agy", model: "gemini-4-neon" });
    expect(world.engine.resolveModel("모르는-모델", "claude")).toEqual({ agent: "claude", model: "모르는-모델" });
  });

  test("에이전트가 낸 그 밖의 설정은 머리에 실리고 고르면 그 설정을 바꾼다 — fast 모드", async () => {
    const world = await makeWorld();
    const fast = { id: "fast", name: "Fast mode", category: "speed", currentValue: "off", options: [{ value: "off", name: "Off" }, { value: "on", name: "On" }] };
    const model = { id: "model", name: "Model", category: "model", currentValue: "sonnet", options: [{ value: "sonnet", name: "Sonnet" }] };
    const { id, agent } = await openTab(world, "alpha", { init: { configOptions: [model, fast] } });
    expect(head(world, id)!.extraOptions).toEqual([
      { id: "fast", label: "Fast mode", current: "off", choices: [{ value: "off", label: "Off" }, { value: "on", label: "On" }] },
    ]);
    await world.server.call("session.setOption", { id, configID: "fast", value: "on" });
    await until(() => agent.configChanges.length === 1);
    expect(agent.configChanges).toEqual([{ configId: "fast", value: "on" }]);
  });

  test("로그인 셸은 한 번만 띄우고 재조립 뒤에 다시 읽는다", async () => {
    const world = await makeWorld();
    await openTab(world);
    await openTab(world);
    expect(world.shellRuns).toBe(1);
    await world.host.saveSettings(world.host.settings);
    await openTab(world);
    expect(world.shellRuns).toBe(2);
  });

  test("없는 폴더·파일·상대 경로면 띄우지 않고 실패한다", async () => {
    const world = await makeWorld();
    for (const directory of ["/nowhere", join(world.workspace, "note.txt"), "alpha"]) {
      await expect(world.server.call("sessions.open", { directory })).rejects.toThrow("시작할 폴더를 찾지 못했습니다.");
    }
    expect(world.agents).toHaveLength(0);
  });

  test("목록에 없는 폴더(Finder 로 고른 자리)에서도 연다 — 라벨은 폴더 이름이다", async () => {
    const world = await makeWorld();
    const elsewhere = join(world.root, "elsewhere", "notes");
    mkdirSync(elsewhere, { recursive: true });
    const { id } = await world.server.call<{ id: string }>("sessions.open", { directory: `${elsewhere}/` });
    expect(world.specs[0]!.cwd).toBe(elsewhere);
    expect(live(world).sessions[0]).toMatchObject({ id, title: "notes", target: { kind: "repo", label: "notes", directory: elsewhere } });
    await openTab(world, "soguem");
    expect(live(world).sessions[1]!.target).toEqual({ kind: "repo", label: "soguem", directory: join(world.workspace, "soguem") });
  });

  test("없는 세션 id 로 온 의도는 실패한다", async () => {
    const world = await makeWorld();
    await expect(world.server.call("session.interrupt", { id: "nope" })).rejects.toThrow("세션을 찾지 못했습니다");
    await expect(world.server.call("session.submit", { id: 3 })).rejects.toThrow("잘못된 인자입니다");
  });

  test("sessions.close 는 목록에서 빼고 세션을 닫은 뒤 프로세스를 내린다", async () => {
    const world = await makeWorld();
    const { id, agent } = await openTab(world);
    expect(await world.server.call<SessionCloseReply>("sessions.close", { id })).toBeNull();
    expect(live(world).sessions).toEqual([]);
    await until(() => !agent.isRunning);
    expect(agent.calls.at(-1)).toBe("close");
  });

  test("사람이 말을 건 적 없는 탭을 닫으면 그 세션을 버린다고 알린다 — 말을 건 탭과 목록에 남는 세션(보관·상한으로 멈춘 것)은 알리지 않는다", async () => {
    const world = await makeWorld({ sessionCap: 1 });
    const blank = await openTab(world);
    await world.server.call("sessions.close", { id: blank.id });
    await until(() => !blank.agent.isRunning);
    expect(blank.agent.discards).toEqual([true]);
    const talked = await talk(world, "S-talked", "남길 대화", "soguem");
    await world.server.call("sessions.close", { id: talked.id });
    await until(() => !talked.agent.isRunning);
    expect(talked.agent.discards).toEqual([false]);
    const archived = await openTab(world, "alpha");
    await world.server.call("sessions.archive", { id: archived.id });
    await until(() => !archived.agent.isRunning);
    expect(archived.agent.discards).toEqual([false]);
    const idle = await openTab(world, "alpha");
    await Bun.sleep(5);
    await openTab(world, "soguem");
    await until(() => !idle.agent.isRunning);
    expect(idle.agent.discards).toEqual([false]);
  });
});

describe("세션 탭 — 관문과 앱 도구", () => {
  test("발신은 묻고 그 밖은 끼어들지 않는다 — 관문이 물은 호출의 권한 카드는 그 사유를 단다", async () => {
    const world = await makeWorld();
    const command = "gh pr comment 1 --body 고쳤습니다";
    let outcome: JSONValue | undefined;
    const { id, agent } = await openTab(world, "alpha", {
      script: async (fake, { sessionID, text }) => {
        if (text !== "보내 줘") return;
        outcome = await fake.request("session/request_permission", {
          sessionId: sessionID, options: PERMISSION_OPTIONS,
          toolCall: { toolCallId: "t1", name: "Bash", title: command, kind: "execute", rawInput: { command } },
        });
      },
    });
    const key = world.specs[0]!.env[SESSION_GATE_ENV]!;
    expect(world.engine.gate(key, "claude", { tool_name: "Bash", tool_input: { command: "ls" }, cwd: "/" })).toEqual({});
    const asked = world.engine.gate(key, "claude", { tool_name: "Bash", tool_input: { command }, cwd: "/" }) as { hookSpecificOutput: { permissionDecisionReason: string } };
    const reason = asked.hookSpecificOutput.permissionDecisionReason;
    expect(asked as unknown).toEqual({ hookSpecificOutput: { hookEventName: "PreToolUse", permissionDecision: "ask", permissionDecisionReason: reason } });
    expect(reason).toContain("외부 발신");
    expect(world.engine.gate("nope", "agy", { toolCall: { name: "run_command", args: { CommandLine: "ls" } } })).toMatchObject({ decision: "force_ask" });

    await world.server.call("session.submit", { id, text: "보내 줘", images: [] });
    await until(() => head(world, id)?.pending.length === 1);
    const pending = head(world, id)!.pending[0]!;
    if (!isPermissionPending(pending)) throw new Error("권한 요청이 아니다");
    expect(pending.request.toolName).toBe("Bash");
    expect(pending.request.guardReason).toBe(reason);
    expect(head(world, id)!.phase).toEqual({ kind: "awaitingDecision" });
    expect(live(world).sessions[0]).toMatchObject({ pendingCount: 1, phaseLabel: "응답 대기" });

    await world.server.call("session.respond", { id, requestID: pending.requestID, answer: { kind: "deny", feedback: "보내지 마십시오" } });
    await until(() => outcome !== undefined);
    expect(outcome).toEqual({ outcome: { outcome: "selected", optionId: "reject" } });
    await turnsDone(world, id, agent, 2);
    expect(texts(agent)[1]).toBe("방금 거부한 도구 호출에 대해 이렇게 진행해 주세요:\n보내지 마십시오");
    expect(head(world, id)!.pending).toEqual([]);
    expect(live(world).sessions[0]!.pendingCount).toBe(0);
  });

  test("거절에 사유를 실을 수 있는 연결에는 그 답에 싣는다 — 다음 프롬프트로 따로 보내지 않는다", async () => {
    const world = await makeWorld();
    const command = "rm -rf build";
    const { id, agent } = await openTab(world, "alpha", {
      init: { abilities: { denyFeedback: true } },
      script: async (fake, { sessionID }) => {
        await fake.request("session/request_permission", {
          sessionId: sessionID, options: PERMISSION_OPTIONS,
          toolCall: { toolCallId: "t1", name: "Bash", title: command, kind: "execute", rawInput: { command } },
        });
      },
    });
    await world.server.call("session.submit", { id, text: "지워 줘", images: [] });
    await until(() => head(world, id)?.pending.length === 1);
    const pending = head(world, id)!.pending[0]!;
    await world.server.call("session.respond", { id, requestID: pending.requestID, answer: { kind: "deny", feedback: "dist 만 지워 주십시오" } });
    await turnsDone(world, id, agent);
    expect(agent.decisions).toEqual([{ kind: "selected", optionId: "reject", feedback: "dist 만 지워 주십시오" }]);
    expect(texts(agent)).toEqual(["지워 줘"]);
  });

  test("앱의 턴 도구는 묻지 않고 허용하고, HTTP 로는 그 세션의 흐름에 나온 호출만 받는다", async () => {
    const world = await makeWorld();
    let outcome: JSONValue | undefined;
    const { id, agent } = await openTab(world, "alpha", {
      script: async (fake, { sessionID }) => {
        fake.update(sessionID, { sessionUpdate: "tool_call", toolCallId: "p1", name: "mcp__turn__update_plan", status: "pending", rawInput: {} });
        outcome = await fake.request("session/request_permission", {
          sessionId: sessionID, options: PERMISSION_OPTIONS, toolCall: { toolCallId: "p1", name: "mcp__turn__update_plan", rawInput: {} },
        });
      },
    });
    await world.server.call("session.submit", { id, text: "계획", images: [] });
    await turnsDone(world, id, agent);
    expect(outcome).toEqual({ outcome: { outcome: "selected", optionId: "allow" } });
    expect(head(world, id)!.pending).toEqual([]);
    const turn = world.specs[0]!.mcpServers.find((server) => server.name === "turn");
    const called = await callHttpTool(turn, "update_plan", { scope: "first_task", items: [{ content: "살펴보기", status: "in_progress" }] });
    expect(called).toEqual({ text: "Plan shown (1 steps).", isError: false });
    await world.server.call("sessions.close", { id });
    await until(() => !agent.isRunning);
    await until(() => JSON.stringify(world.engine.gate(id, "claude", { tool_name: "Bash", tool_input: { command: "ls" } })).includes("찾지 못해"));
  });

  test("agy 의 훅은 agy 의 꼴로 답한다 — 묻기는 force_ask, 끼어들지 않으면 빈 출력이고 물은 사유는 agy 의 권한 카드에 달린다", async () => {
    const world = await makeWorld();
    const command = "gh pr comment 1 -b hi";
    world.plans.push({
      script: async (fake, { sessionID }) => {
        await fake.request("session/request_permission", {
          sessionId: sessionID, options: PERMISSION_OPTIONS,
          toolCall: { toolCallId: "c1", name: "run_command", title: command, kind: "execute", rawInput: { CommandLine: command } },
        });
      },
    });
    const { id } = await openAgyTab(world);
    const ask = world.engine.gate(id, "agy", { toolCall: { name: "run_command", args: { CommandLine: command, toolSummary: "x" } }, cwd: "/" }) as { reason: string };
    expect(ask as unknown).toEqual({ decision: "force_ask", reason: ask.reason });
    expect(ask.reason).toContain("외부 발신");
    expect(world.engine.gate(id, "agy", { toolCall: { name: "view_file", args: { AbsolutePath: "/a" } } })).toBeNull();

    await world.server.call("session.submit", { id, text: "보내 줘", images: [] });
    await until(() => head(world, id)?.pending.length === 1);
    const pending = head(world, id)!.pending[0]!;
    if (!isPermissionPending(pending)) throw new Error("권한 요청이 아니다");
    expect(pending.request.guardReason).toBe(ask.reason);
  });
});

describe("세션 탭 — 앱을 다시 켠 뒤", () => {
  const dormant = (world: World): string[] => live(world).dormant.map((hit) => `${hit.sessionID}:${hit.title}:${hit.directoryLabel}`);

  test("열려 있던 세션은 휴면 행으로 돌아오고, 닫았던 세션과 빈 세션은 돌아오지 않는다 — 이어 열면 session/load 로 기록을 받는다", async () => {
    const first = await makeWorld();
    await talk(first, "sid-kept", "남길 대화");
    const closed = await talk(first, "sid-closed", "닫을 대화");
    await first.server.call<SessionCloseReply>("sessions.close", { id: closed.id });
    await openTab(first);
    expect(dormant(first)).toEqual([]);

    const second = await makeWorld({ store: first.store });
    expect(dormant(second)).toEqual(["sid-kept:남길 대화:alpha"]);
    expect(second.agents).toEqual([]);

    second.plans.push({ replay: [
      { sessionUpdate: "user_message_chunk", content: { type: "text", text: "남길 대화" } },
      { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "네" } },
    ] });
    const { id } = await second.server.call<{ id: string }>("sessions.resumePast", { sessionID: "sid-kept", cwd: join(second.workspace, "alpha") });
    expect(dormant(second)).toEqual([]);
    expect(second.agents[0]!.opens[0]).toEqual({ kind: "load", sessionID: "sid-kept", cwd: join(second.workspace, "alpha") });
    await booted(second, id);
    expect((await items(second, id)).map((item) => item.content.kind)).toEqual(["user", "assistant"]);
    expect(dormant(await makeWorld({ store: second.store })).length).toBe(1);
  });

  test("저장소가 읽지 못한 휴면 세션의 대화는 이어 열지 않고 읽는다 — 에이전트를 맨몸으로 잠깐 띄워 기록을 받고 내린다", async () => {
    const first = await makeWorld();
    await talk(first, "sid-read", "읽을 대화");
    const second = await makeWorld({ store: first.store });
    second.plans.push({ replay: [
      { sessionUpdate: "user_message_chunk", content: { type: "text", text: "읽을 대화" } },
      { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "네" } },
    ] });
    const cwd = join(second.workspace, "alpha");
    const read = await second.server.call<{ head: SessionHead; items: ConversationItem[] }>("sessions.transcript", { sessionID: "sid-read", cwd });
    expect(read.items.map((item) => item.content.kind)).toEqual(["user", "assistant"]);
    expect(read.head.phase.kind).toBe("exited");
    expect(read.head.title).toBe("읽을 대화");
    const reader = second.agents[0]!;
    expect(reader.opens[0]).toEqual({ kind: "load", sessionID: "sid-read", cwd });
    expect(second.specs[0]).toMatchObject({ bare: true, packs: [], mcpServers: [] });
    expect(reader.prompts).toEqual([]);
    await until(() => !reader.isRunning);
    expect(live(second).sessions).toEqual([]);
    expect(dormant(second)).toHaveLength(1);
    await second.server.call("sessions.transcript", { sessionID: "sid-read", cwd });
    expect(second.agents).toHaveLength(1);
  });

  test("휴면 행은 그 세션의 에이전트로 이어 연다", async () => {
    const first = await makeWorld();
    const { id } = await openAgyTab(first);
    await first.server.call("session.submit", { id, text: "agy 대화", images: [] });
    await turnsDone(first, id, first.agents[0]!);
    first.module.publishLive();

    const second = await makeWorld({ store: first.store });
    const sessionID = first.agents[0]!.sessionID;
    await second.server.call("sessions.resumePast", { sessionID, cwd: join(second.workspace, "alpha") });
    expect(second.specs[0]!.agent).toBe("agy");
  });

  test("디스크의 기록이 읽히는 휴면 세션은 에이전트를 띄우지 않고 읽는다 — 저장소가 그 에이전트의 기록을 옮긴다", async () => {
    const first = await makeWorld();
    const { id } = await openAgyTab(first);
    await first.server.call("session.submit", { id, text: "agy 대화", images: [] });
    await turnsDone(first, id, first.agents[0]!);
    first.module.publishLive();
    const sessionID = first.agents[0]!.sessionID;

    const second = await makeWorld({ store: first.store });
    const agyData = join(second.root, "home", ".gemini", "antigravity-cli");
    writeAgyConversation(agyData, sessionID, [
      userInput("agy 대화"),
      planner({ thinking: "돌려 본다", response: "돌려 보겠습니다" }),
      toolStep({ id: "call-1", name: "run_command", args: { CommandLine: "bun test" } }, { result: "3 pass", payload: ranCommand(0) }),
    ]);
    const cwd = join(second.workspace, "alpha");
    const read = await second.server.call<{ head: SessionHead; items: ConversationItem[] }>("sessions.transcript", { sessionID, cwd });
    expect(read.items.map((item) => item.content.kind)).toEqual(["user", "thinking", "assistant", "tool"]);
    const tool = read.items[3]!.content;
    expect(tool.kind === "tool" && tool.call).toMatchObject({ name: "run_command", kind: "execute", state: "succeeded", facts: { command: "bun test" }, result: "3 pass" });
    expect(read.head.phase.kind).toBe("exited");
    expect(second.agents).toEqual([]);
    expect(second.specs).toEqual([]);
    expect(dormant(second)).toHaveLength(1);
  });

  test("보관하면 프로세스를 내리고 보관함에 남는다 — 다음 실행에도 보관함이고, 풀면 휴면으로 돌아간다", async () => {
    const first = await makeWorld();
    const { id, agent } = await talk(first, "sid-archive", "보관할 대화");
    await first.server.call("sessions.archive", { id });
    await until(() => !agent.isRunning);
    expect(live(first).sessions).toEqual([]);
    expect(live(first).archived?.map((hit) => hit.sessionID)).toEqual(["sid-archive"]);

    const second = await makeWorld({ store: first.store });
    expect(dormant(second)).toEqual([]);
    expect(live(second).archived?.map((hit) => hit.title)).toEqual(["보관할 대화"]);
    await second.server.call("sessions.unarchive", { sessionID: "sid-archive" });
    expect(dormant(second)).toEqual(["sid-archive:보관할 대화:alpha"]);
    expect(live(second).archived).toEqual([]);
  });

  const list = (world: World): SessionListState => world.server.last<SessionListState>(SESSIONS_LIST_TOPIC)!;
  const rowKeys = (world: World): string[] => list(world).groups.flatMap((group) => group.rows.map((row) => row.key));

  test("목록은 탭·휴면 세션을 폴더로 묶어 낸다 — 행이 할 수 있는 것도 싣는다", async () => {
    const first = await makeWorld();
    await talk(first, "sid-dormant", "지난 대화");
    const second = await makeWorld({ store: first.store, workspace: first.workspace });
    const { id } = await talk(second, "sid-open", "지금 대화");
    const state = list(second);
    expect(state.view).toEqual({ groupBy: "folder", sortBy: "activity", status: "active" });
    expect(state.groups.map((group) => [group.title, group.directory])).toEqual([["alpha", realpathSync(join(second.workspace, "alpha"))]]);
    const rows = state.groups[0]!.rows;
    expect(rows.map((row) => row.key)).toEqual([`live:${id}`, "past:sid-dormant"]);
    expect(rows[0]).toMatchObject({ target: { kind: "live", id }, sessionID: "sid-open", indicator: "none", statusLabel: "대기", liveID: id });
    expect(rows[0]!.actions).toEqual(["rename", "pin", "markUnread", "fork", "reveal", "archive", "close"]);
    expect(rows[1]).toMatchObject({ target: { kind: "past" }, statusLabel: "휴면", actions: ["pin", "reveal", "archive", "close"] });
  });

  test("최근 활동은 턴을 시작할 때만 줄을 바꾼다 — 일하는 세션의 글로는 자리가 움직이지 않는다", async () => {
    const world = await makeWorld();
    const older = await talk(world, "sid-older", "먼저 연 대화");
    await settle(5);
    const newer = await talk(world, "sid-newer", "나중에 연 대화");
    expect(rowKeys(world)).toEqual([`live:${newer.id}`, `live:${older.id}`]);
    older.agent.script = working;
    newer.agent.script = working;

    await world.server.call("session.submit", { id: older.id, text: "다음 질문", images: [] });
    await until(() => rowKeys(world)[0] === `live:${older.id}`);
    await settle(5);
    await world.server.call("session.submit", { id: newer.id, text: "다른 질문", images: [] });
    await until(() => rowKeys(world)[0] === `live:${newer.id}`);

    await turnsDone(world, older.id, older.agent, 2);
    const itemCount = head(world, older.id)!.itemCount;
    older.agent.say("sid-older", "파일을 읽는 중입니다");
    older.agent.update("sid-older", { sessionUpdate: "agent_thought_chunk", content: { type: "text", text: "이어서 고친다" } });
    await until(() => head(world, older.id)!.itemCount > itemCount);
    await settle();
    expect(rowKeys(world)).toEqual([`live:${newer.id}`, `live:${older.id}`]);
  });

  test("고정하면 고정 묶음에 서고 다음 실행에도 고정이다 — 보관하면 풀린다", async () => {
    const first = await makeWorld();
    const { id } = await talk(first, "sid-pin", "고정할 대화");
    await first.server.call("sessions.pin", { sessionID: "sid-pin", pinned: true });
    expect(list(first).pinned.map((row) => [row.key, row.actions.includes("unpin")])).toEqual([[`live:${id}`, true]]);
    expect(rowKeys(first)).toEqual([]);
    await first.server.call("session.rename", { id, title: "고친 제목" });
    await until(() => list(first).pinned[0]?.title === "고친 제목");

    const second = await makeWorld({ store: first.store, workspace: first.workspace });
    expect(list(second).pinned.map((row) => row.key)).toEqual(["past:sid-pin"]);
    expect(await second.server.call<SessionCloseReply>("sessions.archive", { sessionID: "sid-pin" })).toBeNull();
    expect(list(second).pinned).toEqual([]);
    await second.server.call("sessions.unarchive", { sessionID: "sid-pin" });
    expect(list(second).pinned).toEqual([]);
    expect(rowKeys(second)).toEqual(["past:sid-pin"]);
  });

  test("읽지 않음으로 표시하면 그 세션이 확인하지 않은 것으로 선다 — 다시 보면 풀린다", async () => {
    const world = await makeWorld();
    const { id } = await talk(world, "sid-unread", "읽을 대화");
    const unseen = () => world.engine.attention.state().unseen;
    world.engine.attention.focus(true);
    world.engine.attention.view("screen", id);
    expect(unseen()).not.toContain(id);
    world.engine.attention.view("screen", undefined);
    await world.server.call("sessions.markUnread", { id });
    expect(unseen()).toContain(id);
    world.engine.attention.view("screen", id);
    expect(unseen()).not.toContain(id);
  });

  test("대화가 시작되기 전의 탭은 고정할 수 없다", async () => {
    const world = await makeWorld();
    const { id } = await openTab(world);
    expect(list(world).groups[0]!.rows[0]!.actions).toEqual(["rename", "reveal", "close"]);
    await expect(world.server.call("sessions.pin", { sessionID: "nope", pinned: true })).rejects.toThrow("대화를 시작한 세션만");
    expect(list(world).groups[0]!.rows[0]!.key).toBe(`live:${id}`);
  });

  test("보기는 사람마다 하나이고 다음 실행에도 남는다 — reset 이면 기본값", async () => {
    const first = await makeWorld();
    await talk(first, "sid-view", "보기");
    await first.server.call("sessions.list.view", { view: { groupBy: "state" } });
    await first.server.call("sessions.list.view", { view: { sortBy: "name" } });
    expect(list(first)).toMatchObject({ view: { groupBy: "state", sortBy: "name", status: "active" }, filtered: true });
    expect(list(first).groups.map((group) => group.title)).toEqual(["검토 대기"]);

    const second = await makeWorld({ store: first.store, workspace: first.workspace });
    expect(list(second).view).toEqual({ groupBy: "state", sortBy: "name", status: "active" });
    expect(list(second).groups.map((group) => group.title)).toEqual(["완료"]);
    await second.server.call("sessions.list.view", { reset: true });
    expect(list(second)).toMatchObject({ view: { groupBy: "folder", sortBy: "activity", status: "active" }, filtered: false });
    await second.server.call("sessions.list.view", { view: { status: "archived" } });
    expect(list(second).groups).toEqual([]);
  });

  test("묶음을 통째로 보관한다 — 고정한 세션은 그대로다", async () => {
    const first = await makeWorld();
    await talk(first, "sid-a", "하나");
    await talk(first, "sid-b", "둘");
    await talk(first, "sid-kept", "고정");
    await first.server.call("sessions.pin", { sessionID: "sid-kept", pinned: true });
    const group = list(first).groups[0]!;
    expect(group.archivable).toBe(2);
    expect(await first.server.call<{ archived: number }>("sessions.archiveGroup", { groupKey: group.key })).toEqual({ archived: 2 });
    expect(rowKeys(first)).toEqual([]);
    expect(list(first).pinned.map((row) => row.sessionID)).toEqual(["sid-kept"]);
    expect(live(first).archived?.map((hit) => hit.sessionID).sort()).toEqual(["sid-a", "sid-b"]);
    await expect(first.server.call("sessions.archiveGroup", { groupKey: "folder:/nowhere" })).rejects.toThrow("묶음을 찾지 못했습니다");
  });

  test("휴면 행을 치우면 다음 실행에도 돌아오지 않는다", async () => {
    const first = await makeWorld();
    await talk(first, "sid-kept", "남길 대화");
    const second = await makeWorld({ store: first.store });
    await second.server.call<SessionCloseReply>("sessions.dormant.dismiss", { sessionID: "sid-kept" });
    expect(dormant(second)).toEqual([]);
    expect(dormant(await makeWorld({ store: second.store }))).toEqual([]);
  });
});

describe("세션 탭 — worktree", () => {
  const runner = new ShellProcessRunner();

  async function git(cwd: string, ...args: string[]): Promise<string> {
    const result = await runner.run("git", ["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", ...args], { currentDirectory: cwd });
    if (result.exitCode !== 0) throw new Error(`git ${args.join(" ")}: ${result.stderr}`);
    return result.stdout.trim();
  }

  async function makeRepo(world: World): Promise<string> {
    const repo = join(world.workspace, "alpha");
    await git(repo, "init", "-q");
    mkdirSync(join(repo, "src"));
    writeFileSync(join(repo, "src/a.ts"), "one\n");
    await git(repo, "add", "-A");
    await git(repo, "commit", "-q", "-m", "init");
    return repo;
  }

  async function openWorktree(world: World, directory = join(world.workspace, "alpha"), plan?: AgentPlan): Promise<{ id: string; cwd: string; agent: FakeAgent }> {
    if (plan !== undefined) world.plans.push(plan);
    const { id } = await world.server.call<{ id: string }>("sessions.open", { directory, worktree: true });
    await booted(world, id);
    return { id, cwd: world.specs.at(-1)!.cwd, agent: world.agents.at(-1)! };
  }

  async function talkInWorktree(world: World, sessionID: string, text: string): Promise<{ id: string; cwd: string; agent: FakeAgent }> {
    const tab = await openWorktree(world, join(world.workspace, "alpha"), { init: { sessionID } });
    await world.server.call("session.submit", { id: tab.id, text, images: [] });
    await turnsDone(world, tab.id, tab.agent);
    world.module.publishLive();
    return tab;
  }

  const worktreeRows = (world: World): number => world.store.count("sessionWorktree");
  const registered = async (repo: string): Promise<number> => (await git(repo, "worktree", "list", "--porcelain")).split("\n").filter((line) => line.startsWith("worktree ")).length;

  test("켜면 고른 폴더의 레포에서 사본을 열어 거기서 띄운다 — HEAD 는 분리돼 있고 표식과 원본 폴더를 싣는다", async () => {
    const world = await makeWorld();
    const repo = await makeRepo(world);
    const { id, cwd } = await openWorktree(world);
    expect(cwd.startsWith(world.worktreesRoot)).toBe(true);
    expect(existsSync(join(cwd, "src/a.ts"))).toBe(true);
    expect(await git(cwd, "rev-parse", "HEAD")).toBe(await git(repo, "rev-parse", "HEAD"));
    expect((await runner.run("git", ["-C", cwd, "symbolic-ref", "-q", "HEAD"])).exitCode).not.toBe(0);
    expect(live(world).sessions.find((session) => session.id === id)!.target).toEqual({
      kind: "worktree", label: "alpha · worktree", directory: cwd, worktreeOf: repo,
    });
    expect(worktreeRows(world)).toBe(1);
  });

  test("체크를 끄면 고른 폴더에서 그대로 띄운다", async () => {
    const world = await makeWorld();
    const repo = await makeRepo(world);
    await openTab(world);
    expect(world.specs.at(-1)!.cwd).toBe(repo);
    expect(existsSync(world.worktreesRoot)).toBe(false);
  });

  test("레포 아래 폴더를 고르면 사본의 같은 자리에서 시작한다", async () => {
    const world = await makeWorld();
    const repo = await makeRepo(world);
    const { id, cwd } = await openWorktree(world, join(repo, "src"));
    expect(cwd.endsWith("/src")).toBe(true);
    expect(existsSync(join(cwd, "a.ts"))).toBe(true);
    expect(live(world).sessions.find((session) => session.id === id)!.target.label).toBe("src · worktree");
  });

  test("git 저장소가 아니면 세션을 띄우지 않고 실패한다 — 원본 폴더에서 조용히 돌지 않는다", async () => {
    const world = await makeWorld();
    await expect(world.server.call("sessions.open", { directory: join(world.workspace, "soguem"), worktree: true })).rejects.toThrow("git 저장소가 아니라");
    expect(world.agents).toEqual([]);
    expect(live(world).sessions).toEqual([]);
  });

  test("깨끗한 worktree 는 탭을 닫을 때 거둔다", async () => {
    const world = await makeWorld();
    const repo = await makeRepo(world);
    const { id, cwd } = await openWorktree(world);
    expect(await registered(repo)).toBe(2);
    expect(await world.server.call<SessionCloseReply>("sessions.close", { id })).toBeNull();
    await until(() => !existsSync(cwd));
    await until(() => worktreeRows(world) === 0);
    expect(await registered(repo)).toBe(1);
  });

  test("커밋하지 않은 변경이 남았으면 닫지 않고 묻는다 — 확인하면 변경째 지운다", async () => {
    const world = await makeWorld();
    await makeRepo(world);
    const { id, cwd } = await openWorktree(world);
    writeFileSync(join(cwd, "draft.txt"), "아직 커밋하지 않았다\n");
    expect(await world.server.call<SessionCloseReply>("sessions.close", { id })).toEqual({
      confirmation: "worktree에 커밋하지 않은 변경 1건이 남아 있습니다. 닫으면 worktree와 함께 삭제됩니다.",
    });
    expect(live(world).sessions.map((session) => session.id)).toEqual([id]);
    expect(existsSync(join(cwd, "draft.txt"))).toBe(true);

    expect(await world.server.call<SessionCloseReply>("sessions.close", { id, discardWorktree: true })).toBeNull();
    expect(live(world).sessions).toEqual([]);
    await until(() => !existsSync(cwd));
  });

  test("분리된 HEAD 에 쌓은 커밋은 잃을 것이고, 브랜치에 담으면 묻지 않고 거둔다 — 브랜치는 원본 레포에 남는다", async () => {
    const world = await makeWorld();
    const repo = await makeRepo(world);
    const { id, cwd } = await openWorktree(world);
    writeFileSync(join(cwd, "src/a.ts"), "one\ntwo\n");
    await git(cwd, "commit", "-q", "-am", "detached");
    expect(await world.server.call<SessionCloseReply>("sessions.close", { id })).toEqual({
      confirmation: "worktree에 브랜치에 담기지 않은 커밋 1건이 남아 있습니다. 닫으면 worktree와 함께 삭제됩니다.",
    });

    await git(cwd, "checkout", "-q", "-b", "keep");
    expect(await world.server.call<SessionCloseReply>("sessions.close", { id })).toBeNull();
    await until(() => !existsSync(cwd));
    expect(await git(repo, "log", "-1", "--format=%s", "keep")).toBe("detached");
  });

  test("같은 worktree 를 쓰는 탭이 남아 있으면 거두지 않는다 — 마지막 탭이 닫힐 때 거둔다", async () => {
    const world = await makeWorld();
    await makeRepo(world);
    const { id, cwd } = await openWorktree(world);
    writeFileSync(join(cwd, "draft.txt"), "남은 변경\n");
    await world.server.call("session.submit", { id, text: "갈래를 낼 대화", images: [] });
    await turnsDone(world, id, world.agents[0]!);
    await world.server.call("session.submit", { id, text: "/fork", images: [] });
    await until(() => live(world).sessions.length === 2);
    const second = live(world).sessions[1]!;
    expect(second.target).toEqual(live(world).sessions[0]!.target);

    expect(await world.server.call<SessionCloseReply>("sessions.close", { id })).toBeNull();
    await settle();
    expect(existsSync(join(cwd, "draft.txt"))).toBe(true);
    expect(await world.server.call<SessionCloseReply>("sessions.close", { id: second.id })).not.toBeNull();
  });

  test("/exit 는 확인 창을 띄울 길이 없다 — 잃을 것이 남았으면 세션만 끝내고 탭은 남긴다", async () => {
    const world = await makeWorld();
    await makeRepo(world);
    const { id, cwd, agent } = await openWorktree(world);
    writeFileSync(join(cwd, "draft.txt"), "남은 변경\n");
    await world.server.call("session.submit", { id, text: "/exit", images: [] });
    await until(() => !agent.isRunning);
    expect(live(world).sessions.map((session) => session.id)).toEqual([id]);
    expect(existsSync(join(cwd, "draft.txt"))).toBe(true);
    expect(JSON.stringify(await items(world, id))).toContain("세션만 끝내고 탭은 남겼습니다");
  });

  test("/exit 도 깨끗한 worktree 는 탭과 함께 거둔다", async () => {
    const world = await makeWorld();
    await makeRepo(world);
    const { id, cwd } = await openWorktree(world);
    await world.server.call("session.submit", { id, text: "/exit", images: [] });
    await until(() => live(world).sessions.length === 0);
    await until(() => !existsSync(cwd));
  });

  const listState = (world: World): SessionListState => world.server.last<SessionListState>(SESSIONS_LIST_TOPIC)!;

  test("worktree 세션은 원본 레포 묶음에 들어간다 — 둘째 줄은 worktree, 브랜치를 만들면 그 브랜치", async () => {
    const world = await makeWorld();
    const repo = await makeRepo(world);
    await git(repo, "branch", "-m", "main");
    await openTab(world);
    const { id, cwd } = await openWorktree(world);
    const rows = () => listState(world).groups.flatMap((group) => group.rows.map((row) => ({ ...row, group: group.title })));
    expect(listState(world).groups.map((group) => group.directory)).toEqual([realpathSync(repo)]);
    expect(rows().find((row) => row.key === `live:${id}`)).toMatchObject({ group: "alpha", meta: "worktree", worktree: true });
    expect(rows().find((row) => row.key !== `live:${id}`)).toMatchObject({ meta: "main", branch: "main" });

    await git(cwd, "checkout", "-q", "-b", "claude/sort");
    await new Promise((resolve) => setTimeout(resolve, 2_100));
    world.module.publishLive();
    expect(rows().find((row) => row.key === `live:${id}`)).toMatchObject({ meta: "claude/sort", branch: "claude/sort" });
  });

  test("보관할 때 worktree 에 잃을 것이 남았으면 묻고, 확인하면 변경째 지운다", async () => {
    const world = await makeWorld();
    await makeRepo(world);
    const { id, cwd } = await talkInWorktree(world, "sid-wt-archive", "worktree 대화");
    writeFileSync(join(cwd, "draft.txt"), "아직 커밋하지 않았다\n");
    expect(await world.server.call<SessionCloseReply>("sessions.archive", { id })).toEqual({
      confirmation: "worktree에 커밋하지 않은 변경 1건이 남아 있습니다. 보관하면 worktree와 함께 삭제됩니다.",
    });
    expect(live(world).sessions.map((session) => session.id)).toEqual([id]);
    expect(await world.server.call<SessionCloseReply>("sessions.archive", { id, discardWorktree: true })).toBeNull();
    expect(live(world).archived?.map((hit) => hit.sessionID)).toEqual(["sid-wt-archive"]);
    await until(() => !existsSync(cwd));
  });

  test("worktree 목록 — 원본 레포로 묶고 쓰는 세션과 잃을 것을 붙인다. 열린 탭이 쓰는 것은 지울 수 없다", async () => {
    const world = await makeWorld();
    const repo = await makeRepo(world);
    const { id, cwd } = await openWorktree(world);
    writeFileSync(join(cwd, "draft.txt"), "남은 변경\n");
    const listed = await world.server.call<SessionWorktreeList>("sessions.worktrees", {});
    expect(listed).toMatchObject({ removable: 0, dirty: 0 });
    expect(listed.groups.map((group) => [group.title, group.directory])).toEqual([["alpha", realpathSync(repo)]]);
    expect(listed.groups[0]!.worktrees[0]).toMatchObject({
      path: cwd, owner: { state: "open", target: { kind: "live", id } },
      unsaved: "worktree에 커밋하지 않은 변경 1건이 남아 있습니다.", locked: "열린 세션이 쓰는 중입니다. 세션을 보관하거나 닫으면 지울 수 있습니다.",
    });
    expect(listed.groups[0]!.worktrees[0]!.branch).toBeUndefined();
    await expect(world.server.call("sessions.worktree.remove", { path: cwd })).rejects.toThrow("열린 세션이 쓰는 중입니다");
    await expect(world.server.call("sessions.worktree.remove", { path: "/nowhere" })).rejects.toThrow("worktree를 찾지 못했습니다");
  });

  test("휴면·주인 없는 worktree 는 지울 수 있다 — 잃을 것이 남았으면 한 번 더 묻는다", async () => {
    const first = await makeWorld();
    await makeRepo(first);
    const talked = await talkInWorktree(first, "sid-wt", "남길 대화");
    writeFileSync(join(talked.cwd, "draft.txt"), "남은 변경\n");

    const second = await makeWorld({ store: first.store, workspace: first.workspace, worktreesRoot: first.worktreesRoot });
    const listed = await second.server.call<SessionWorktreeList>("sessions.worktrees", {});
    expect(listed).toMatchObject({ removable: 1, dirty: 1 });
    expect(listed.groups[0]!.worktrees[0]).toMatchObject({ owner: { state: "dormant", title: "남길 대화" } });
    expect(listed.groups[0]!.worktrees[0]!.locked).toBeUndefined();
    expect(await second.server.call<SessionCloseReply>("sessions.worktree.remove", { path: talked.cwd })).toEqual({
      confirmation: "worktree에 커밋하지 않은 변경 1건이 남아 있습니다. 지우면 그 변경도 함께 사라집니다.",
    });
    expect(existsSync(talked.cwd)).toBe(true);
    expect(await second.server.call<SessionCloseReply>("sessions.worktree.remove", { path: talked.cwd, discard: true })).toBeNull();
    expect(existsSync(talked.cwd)).toBe(false);
    expect(worktreeRows(second)).toBe(0);
    expect(live(second).dormant.map((hit) => hit.sessionID)).toEqual(["sid-wt"]);
  });

  test("정리는 열린 탭이 쓰지 않는 것만 지운다 — 잃을 것이 남은 것은 includeDirty 일 때만", async () => {
    const world = await makeWorld();
    await makeRepo(world);
    const open = await openWorktree(world);
    const clean = await openWorktree(world);
    const dirty = await openWorktree(world);
    writeFileSync(join(dirty.cwd, "draft.txt"), "남은 변경\n");
    const tabs = (world.module as unknown as { tabs: { tab: { id: string }[] } }).tabs.tab;
    tabs.splice(tabs.findIndex((session) => session.id === clean.id), 1);
    tabs.splice(tabs.findIndex((session) => session.id === dirty.id), 1);

    expect(await world.server.call<{ removed: number; kept: number }>("sessions.worktrees.cleanup", { includeDirty: false })).toEqual({ removed: 1, kept: 1 });
    expect([existsSync(open.cwd), existsSync(clean.cwd), existsSync(dirty.cwd)]).toEqual([true, false, true]);
    expect(await world.server.call<{ removed: number; kept: number }>("sessions.worktrees.cleanup", { includeDirty: true })).toEqual({ removed: 1, kept: 0 });
    expect([existsSync(open.cwd), existsSync(dirty.cwd)]).toEqual([true, false]);
    expect(worktreeRows(world)).toBe(1);
  });

  test("앱을 다시 켜면 휴면 행이 쓰는 worktree 는 남기고 주인 없는 깨끗한 worktree 만 거둔다", async () => {
    const first = await makeWorld();
    await makeRepo(first);
    const talked = await talkInWorktree(first, "sid-wt", "남길 대화");
    const silent = await openWorktree(first);
    expect(worktreeRows(first)).toBe(2);

    const second = await makeWorld({ store: first.store, workspace: first.workspace, worktreesRoot: first.worktreesRoot });
    await until(() => !existsSync(silent.cwd));
    expect(existsSync(talked.cwd)).toBe(true);
    expect(live(second).dormant.map((hit) => `${hit.sessionID}:${hit.directoryLabel}`)).toEqual(["sid-wt:alpha · worktree"]);

    expect(await second.server.call<SessionCloseReply>("sessions.dormant.dismiss", { sessionID: "sid-wt" })).toBeNull();
    await until(() => !existsSync(talked.cwd));
    await until(() => worktreeRows(second) === 0);
  });

  test("휴면 행의 worktree 에 잃을 것이 남았으면 치우기 전에 묻는다", async () => {
    const first = await makeWorld();
    await makeRepo(first);
    const talked = await talkInWorktree(first, "sid-wt", "남길 대화");
    writeFileSync(join(talked.cwd, "draft.txt"), "남은 변경\n");

    const second = await makeWorld({ store: first.store, workspace: first.workspace, worktreesRoot: first.worktreesRoot });
    expect(await second.server.call<SessionCloseReply>("sessions.dormant.dismiss", { sessionID: "sid-wt" })).toEqual({
      confirmation: "worktree에 커밋하지 않은 변경 1건이 남아 있습니다. 치우면 worktree와 함께 삭제됩니다.",
    });
    expect(live(second).dormant.length).toBe(1);
    expect(await second.server.call<SessionCloseReply>("sessions.dormant.dismiss", { sessionID: "sid-wt", discardWorktree: true })).toBeNull();
    await until(() => !existsSync(talked.cwd));
  });
});

describe("세션 탭 — 사람을 기다리는 순간의 알림", () => {
  const attention = (world: World): NotificationEvent[] =>
    world.server.events<NotificationEvent>("notification").filter((event) => event.kind === "session");

  async function finishTurn(world: World, script: PromptScript = async (fake, { sessionID }) => {
    await working();
    fake.say(sessionID, "네\n둘째 줄");
  }): Promise<string> {
    const { id, agent } = await openTab(world, "alpha", { script });
    await world.server.call("session.submit", { id, text: "안녕", images: [] });
    await turnsDone(world, id, agent);
    return id;
  }

  test("턴이 끝나면 한 번 알린다 — 마지막 답의 첫 줄", async () => {
    const world = await makeWorld();
    const id = await finishTurn(world);
    await until(() => attention(world).length > 0);
    expect(attention(world)).toEqual([{ kind: "session", title: "응답 완료", body: "안녕 — 네", sessionID: id, section: "session", group: `session:${id}` }]);
    expect(world.server.last<SessionAttentionState>(SESSIONS_ATTENTION_TOPIC)).toEqual({ unseen: [id] });
  });

  test("턴 끝에 「다음 단계」 상자를 냈으면 그 요약을 본문으로 쓴다", async () => {
    const world = await makeWorld();
    const id = await finishTurn(world, async (fake, { sessionID }) => {
      await working();
      fake.say(sessionID, "고쳤습니다");
      fake.update(sessionID, {
        sessionUpdate: "tool_call", toolCallId: "w1", name: "mcp__turn__wrap_up", status: "completed", rawInput: { recap: "로그인 버그를 고쳤습니다" },
      });
    });
    await until(() => attention(world).length > 0);
    expect(attention(world)[0]).toMatchObject({ title: "응답 완료", body: "안녕 — 로그인 버그를 고쳤습니다", sessionID: id });
  });

  test("보고 있는 세션은 알리지 않고, 다른 세션을 보거나 창이 뒤에 있으면 알린다 — 보면 배지에서 빠진다", async () => {
    const world = await makeWorld();
    await world.server.call("sessions.focus", { focused: true });
    const { id, agent } = await openTab(world, "alpha", {
      script: async (fake, { sessionID }) => {
        await working();
        fake.say(sessionID, "네");
      },
    });
    await world.server.call("sessions.viewing", { viewer: "detail", sessionID: id });
    await world.server.call("session.submit", { id, text: "안녕", images: [] });
    await turnsDone(world, id, agent);
    await Bun.sleep(200);
    expect(attention(world)).toEqual([]);

    const other = await openTab(world, "soguem");
    await world.server.call("sessions.viewing", { viewer: "detail", sessionID: other.id });
    await world.server.call("session.submit", { id, text: "또", images: [] });
    await turnsDone(world, id, agent, 2);
    await until(() => attention(world).length > 0);
    expect(world.server.last<SessionAttentionState>(SESSIONS_ATTENTION_TOPIC)).toEqual({ unseen: [id] });
    await world.server.call("sessions.viewing", { viewer: "detail", sessionID: id });
    expect(world.server.last<SessionAttentionState>(SESSIONS_ATTENTION_TOPIC)).toEqual({ unseen: [] });
  });

  test("캐릭터의 기분이 세션의 지금을 따라간다 — 도는 동안 작업 중, 보지 않은 응답은 방금 끝냄, 보면 쉬는 중", async () => {
    const world = await makeWorld();
    const moods = (): string[] => world.server.published
      .filter((entry) => entry.topic === SESSIONS_MOOD_TOPIC).map((entry) => (entry.value as SessionMood).kind);
    const id = await finishTurn(world);
    await until(() => moods().at(-1) === "done");
    expect(moods()).toContain("working");
    await world.server.call("sessions.focus", { focused: true });
    await world.server.call("sessions.viewing", { viewer: "detail", sessionID: id });
    expect(world.server.last<SessionMood>(SESSIONS_MOOD_TOPIC)).toEqual({ kind: "resting", label: "쉬는 중" });
  });

  test("수준이 배지면 시스템 알림 없이 배지만, 끔이면 아무것도 하지 않는다", async () => {
    const world = await makeWorld();
    world.host.settings.sessionNotifications = { permission: "off", idle: "badge", question: "banner" };
    const id = await finishTurn(world);
    await until(() => (world.server.last<SessionAttentionState>(SESSIONS_ATTENTION_TOPIC)?.unseen.length ?? 0) > 0);
    await Bun.sleep(200);
    expect(attention(world)).toEqual([]);
    expect(world.server.last<SessionAttentionState>(SESSIONS_ATTENTION_TOPIC)).toEqual({ unseen: [id] });
  });

  test("권한을 물으면 권한 요청으로, 질문은 질문으로 알린다", async () => {
    const world = await makeWorld();
    const { id } = await openTab(world, "alpha", {
      script: async (fake, { sessionID, text }) => {
        await working();
        if (text === "지워 줘") {
          await fake.request("session/request_permission", {
            sessionId: sessionID, options: PERMISSION_OPTIONS, toolCall: { toolCallId: "t1", name: "Bash", rawInput: { command: "rm x" } },
          });
        } else {
          await fake.request("elicitation/create", { sessionId: sessionID, mode: "form", message: "어느 쪽?", requestedSchema: { type: "object", properties: {} } });
        }
      },
    });
    await world.server.call("session.submit", { id, text: "지워 줘", images: [] });
    await until(() => attention(world).length > 0);
    expect(attention(world).map((event) => [event.title, event.body])).toEqual([["권한 요청", "지워 줘 — Bash 사용을 허락해 주십시오"]]);
    const pending = head(world, id)!.pending[0]!;
    await world.server.call("session.respond", { id, requestID: pending.requestID, answer: { kind: "allow" } });
    await turnsDone(world, id, world.agents[0]!);

    await world.server.call("session.submit", { id, text: "물어 봐", images: [] });
    await until(() => attention(world).length > 1);
    expect(attention(world)[1]).toMatchObject({ title: "질문", body: "지워 줘 — 답을 기다립니다" });
  });
});

describe("세션 탭 — 스냅샷 펌프", () => {
  test("항목은 변경분 사건으로, 머리는 세대가 바뀔 때만 낸다", async () => {
    const world = await makeWorld();
    const { id, agent } = await openTab(world, "alpha", {
      script: (fake, { sessionID }) => {
        fake.update(sessionID, { sessionUpdate: "agent_thought_chunk", content: { type: "text", text: "읽어 본다" } });
        fake.update(sessionID, { sessionUpdate: "tool_call", toolCallId: "r1", name: "Read", kind: "read", status: "pending", rawInput: { file_path: "/a.ts" } });
        fake.update(sessionID, { sessionUpdate: "tool_call_update", toolCallId: "r1", status: "completed", content: [{ type: "content", content: { type: "text", text: "본문" } }] });
        fake.say(sessionID, "다 읽었");
        fake.say(sessionID, "습니다");
      },
    });
    await world.server.call("session.submit", { id, text: "안녕", images: [] });
    await turnsDone(world, id, agent);

    const patches = world.server.events<SessionItemsPatch>(sessionItemsTopic(id));
    expect(patches.length).toBeGreaterThan(0);
    expect(patches.map((patch) => patch.seq)).toEqual(patches.map((_, index) => index + 1));
    const order: string[] = [];
    const byID = new Map<string, ConversationItem>();
    for (const patch of patches) {
      for (const item of patch.upsert) {
        if (!byID.has(item.id) && patch.ids === undefined) order.push(item.id);
        byID.set(item.id, item);
      }
      if (patch.ids !== undefined) order.splice(0, order.length, ...patch.ids);
    }
    const full = await world.server.call<SessionItemsSnapshot>("session.items", { id });
    expect(full.seq).toBe(patches.at(-1)!.seq);
    expect(order).toEqual(full.items.map((item) => item.id));
    expect(order.map((itemID) => byID.get(itemID))).toEqual(JSON.parse(JSON.stringify(full.items)));
    expect(full.items.map((item) => item.content.kind)).toEqual(["user", "thinking", "tool", "assistant", "notice"]);

    const last = head(world, id)!;
    expect(last.itemsSeq).toBe(full.seq);
    expect(last.itemCount).toBe(full.items.length);
    expect(last.title).toBe("안녕");
    expect("items" in last).toBe(false);
    expect("indexByID" in last).toBe(false);

    const published = world.server.count(sessionTopic(id));
    const emitted = patches.length;
    await settle();
    expect(world.server.count(sessionTopic(id))).toBe(published);
    expect(world.server.events(sessionItemsTopic(id))).toHaveLength(emitted);
  });

  test("갱신이 몰려도 틱마다 한 번만 낸다 — 중간 세대는 건너뛴다", async () => {
    const world = await makeWorld();
    const { id, agent } = await openTab(world, "alpha", {
      script: (fake, { sessionID }) => {
        for (let index = 0; index < 80; index += 1) fake.say(sessionID, `${index} `);
      },
    });
    await settle(10);
    const before = world.server.count(sessionTopic(id));
    await world.server.call("session.submit", { id, text: "길게 답해 줘", images: [] });
    await turnsDone(world, id, agent);
    const published = world.server.count(sessionTopic(id)) - before;
    expect(published).toBeGreaterThan(0);
    expect(published).toBeLessThan(6);
    const revisions = world.server.published.filter((entry) => entry.topic === sessionTopic(id))
      .map((entry) => (entry.value as SessionHead).revision);
    expect(new Set(revisions).size).toBe(revisions.length);
  });

  test("에이전트가 지은 제목을 머리에 단다 — 사람이 붙인 제목이 이긴다", async () => {
    const world = await makeWorld();
    const { id, agent } = await openTab(world);
    agent.update(agent.sessionID, { sessionUpdate: "session_info_update", title: "결제 오류 고치기" });
    await until(() => head(world, id)?.title === "결제 오류 고치기");
    await world.server.call("session.rename", { id, title: "내 이름" });
    agent.update(agent.sessionID, { sessionUpdate: "session_info_update", title: "다른 제목" });
    await settle();
    expect(head(world, id)!.title).toBe("내 이름");
  });

  test("프로세스가 죽으면 종료 위상과 stderr 꼬리를 낸다", async () => {
    const world = await makeWorld();
    const { id, agent } = await openTab(world);
    agent.exit(1, "  error: not logged in\n");
    await until(() => head(world, id)?.startError !== undefined);
    const last = head(world, id)!;
    expect(last.phase).toEqual({ kind: "exited", code: 1 });
    expect(last.startError).toBe("error: not logged in");
    expect(live(world).sessions[0]).toMatchObject({ isRunning: false, phaseLabel: "종료됨", startError: "error: not logged in" });
  });
});

describe("세션 탭 — 입력란 전송", () => {
  test("일반 글은 사람 턴으로 보낸다", async () => {
    const world = await makeWorld();
    const { id, agent } = await openTab(world);
    expect(await world.server.call("session.submit", { id, text: "테스트를 돌려 줘", images: [] })).toBeNull();
    await turnsDone(world, id, agent);
    expect(texts(agent)).toEqual(["테스트를 돌려 줘"]);
  });

  test("이미지는 base64·바이트 배열·색인 객체 어느 모양이든 받아 그림으로 보낸다", async () => {
    const world = await makeWorld();
    const { id, agent } = await openTab(world);
    const png = Buffer.from([137, 80, 78, 71]);
    let count = 0;
    for (const data of [png.toString("base64"), [...png], JSON.parse(JSON.stringify(new Uint8Array(png)))]) {
      await world.server.call("session.submit", { id, text: "/model 은 그림과 함께면 명령이 아니다", images: [{ id: "i", mediaType: "image/png", data }] });
      count += 1;
      await turnsDone(world, id, agent, count);
    }
    expect(agent.prompts).toHaveLength(3);
    for (const prompt of agent.prompts) {
      expect(prompt.input.text).toBe("/model 은 그림과 함께면 명령이 아니다");
      expect(prompt.input.images.map((image) => [image.mediaType, Buffer.from(image.data).toString("base64")])).toEqual([["image/png", png.toString("base64")]]);
      expect(prompt.input.files).toEqual([]);
    }
  });

  test("첨부한 파일·폴더는 글에서 떼어 파일로, 인용은 글머리의 인용 블록으로 간다 — 대화에는 칩으로 남는다", async () => {
    const world = await makeWorld();
    const { id, agent } = await openTab(world);
    const project = join(world.workspace, "alpha");
    const spec = join(project, "spec file.pdf");
    writeFileSync(spec, "%PDF");
    const outside = join(world.root, "designs");
    mkdirSync(outside, { recursive: true });
    const missing = join(world.root, "gone.txt");
    await world.server.call("session.items", { id });
    expect(await world.server.call("session.submit", {
      id, text: "/model 은 첨부와 함께면 명령이 아니다", images: [],
      files: [spec, outside, missing], snippets: [{ label: "Claude 의 답", text: "첫 줄\n둘째 줄" }],
    })).toBeNull();
    await turnsDone(world, id, agent);
    expect(agent.prompts[0]!.input).toEqual({
      text: "<!-- attach: Claude 의 답 -->\n> 첫 줄\n> 둘째 줄\n\n/model 은 첨부와 함께면 명령이 아니다", images: [],
      files: [{ path: spec, directory: false }, { path: outside, directory: true }],
      origin: { kind: "human" },
    });

    const full = await items(world, id);
    const user = full.find((item) => item.content.kind === "user")!;
    expect(user.content).toEqual({ kind: "user", text: "/model 은 첨부와 함께면 명령이 아니다" });
    expect(user.files).toEqual([{ path: spec, directory: false }, { path: outside, directory: true }]);
    expect(user.snippets).toEqual([{ label: "Claude 의 답", text: "첫 줄\n둘째 줄" }]);
    expect(full.some((item) => item.content.kind === "notice" && item.content.notice.text.includes(missing))).toBe(true);
    const lines = readFileSync(join(world.root, "home", ".claude", "history.jsonl"), "utf8").trim().split("\n");
    expect(JSON.parse(lines.at(-1)!).display).toBe("/model 은 첨부와 함께면 명령이 아니다");
  });

  test("턴 도중에 쌓인 첨부 글은 칩으로 보이고, 고치려고 꺼내면 칩째 입력란으로 돌아간다", async () => {
    const world = await makeWorld();
    const held = heldTurns((text) => text === "첫 글");
    const { id } = await openTab(world, "alpha", { script: held.script });
    const note = join(world.workspace, "alpha", "note.md");
    writeFileSync(note, "# 메모");
    await world.server.call("session.items", { id });
    await world.server.call("session.submit", { id, text: "첫 글", images: [] });
    await world.server.call("session.submit", { id, text: "이것도 봐 줘", images: [], files: [note] });
    await until(() => head(world, id)?.queued.length === 1);
    const queued = head(world, id)!.queued[0]!;
    expect(queued).toMatchObject({ text: "이것도 봐 줘", files: [{ path: note, directory: false }] });
    await world.server.call("session.editQueued", { id, messageID: queued.id });
    expect(world.server.events<ComposerInjection>(sessionComposerTopic(id))).toEqual([
      { draft: "이것도 봐 줘", prepend: true, files: [{ path: note, directory: false }] },
    ]);
    held.release();
  });

  test("모델·노력도는 세션 설정으로 바꾸고 턴으로 보내지 않는다 — 고른 값은 다음 세션이 이어받는다", async () => {
    const world = await makeWorld();
    const { id, agent } = await openTab(world);
    expect(await world.server.call("session.submit", { id, text: "/model haiku", images: [] })).toBeNull();
    expect(await world.server.call("session.submit", { id, text: "/effort high", images: [] })).toBeNull();
    await until(() => agent.configChanges.length === 2);
    expect(agent.configChanges).toEqual([{ configId: "model", value: "haiku" }, { configId: "effort", value: "high" }]);
    await until(() => head(world, id)?.status.effort === "high");
    expect(head(world, id)!.status.model).toBe("haiku");
    expect(agent.prompts).toEqual([]);

    const next = await openTab(world, "soguem");
    expect(next.agent.configChanges).toEqual([{ configId: "model", value: "haiku" }, { configId: "effort", value: "high" }]);
  });

  test("설정이 없는 에이전트면 바꿀 수 없다고 알린다", async () => {
    const world = await makeWorld();
    const { id, agent } = await openTab(world, "alpha", { init: { configOptions: [] } });
    await world.server.call("session.setModel", { id, value: "haiku" });
    await world.server.call("session.setEffort", { id, value: "high" });
    await synced(world, id);
    expect((await items(world, id)).map((item) => (item.content.kind === "notice" ? item.content.notice.text : ""))).toEqual([
      "이 에이전트는 모델을 바꿀 수 없습니다.", "이 에이전트는 노력도를 바꿀 수 없습니다.",
    ]);
    expect(agent.configChanges).toEqual([]);
  });

  test("고르는 명령은 화면이 열 패널을 돌려주고, 앱이 모르는 명령은 에이전트에 그대로 간다", async () => {
    const world = await makeWorld();
    const { id, agent } = await openTab(world);
    for (const [text, kind] of [["/model", "modelPicker"], ["/effort", "effortPicker"], ["/resume", "resume"], ["/diff", "diff"]] as const) {
      expect(await world.server.call<{ kind: string } | null>("session.submit", { id, text, images: [] })).toEqual({ kind });
    }
    expect(await world.server.call<{ kind: string; path: string }>("session.submit", { id, text: "/keybindings", images: [] }))
      .toEqual({ kind: "keybindings", path: join(world.root, "home", ".claude", "keybindings.json") });
    expect(agent.prompts).toEqual([]);
    expect(await world.server.call("session.submit", { id, text: "/compact", images: [] })).toEqual({ kind: "compactConfirm" });
    expect(await world.server.call("session.submit", { id, text: "/compact 핵심만 남겨줘", images: [] })).toBeNull();
    await turnsDone(world, id, agent);
    expect(texts(agent)).toEqual(["/compact 핵심만 남겨줘"]);
  });

  test("에이전트가 알린 명령은 입력란의 `/` 목록에 선다", async () => {
    const world = await makeWorld();
    const { id, agent } = await openTab(world);
    agent.update(agent.sessionID, { sessionUpdate: "available_commands_update", availableCommands: [{ name: "review", description: "PR 을 리뷰합니다" }] });
    await until(() => head(world, id)?.commands.some((command) => command.name === "review") === true);
    expect(head(world, id)!.commands.some((command) => command.name === "model")).toBe(true);
  });

  test("/rename 은 제목을 바꾼다", async () => {
    const world = await makeWorld();
    const { id, agent } = await openTab(world);
    await world.server.call("session.submit", { id, text: "/rename 결제 리팩터링", images: [] });
    expect(head(world, id)!.title).toBe("결제 리팩터링");
    expect(live(world).sessions[0]!.title).toBe("결제 리팩터링");
    await world.server.call("session.rename", { id, title: "  새 이름 " });
    expect(head(world, id)!.title).toBe("새 이름");
    expect(agent.prompts).toEqual([]);
  });

  test("보낸 글은 터미널과 같은 입력 이력에 남아 ↑ 로 돌아오고, /copy 는 마지막 답을 돌려준다", async () => {
    const world = await makeWorld();
    const { id, agent } = await openTab(world, "alpha", { script: (fake, { sessionID }) => fake.say(sessionID, "다 돌았습니다.") });
    const project = join(world.workspace, "alpha");
    await world.server.call("session.submit", { id, text: "테스트를 돌려 줘", images: [] });
    await turnsDone(world, id, agent);

    expect(await world.server.call<unknown>("session.submit", { id, text: "/copy", images: [] })).toEqual({ kind: "copy", text: "다 돌았습니다." });
    expect(texts(agent)).toEqual(["테스트를 돌려 줘"]);

    const lines = readFileSync(join(world.root, "home", ".claude", "history.jsonl"), "utf8").trim().split("\n").map((line) => JSON.parse(line) as Record<string, unknown>);
    expect(lines.map((line) => [line.display, line.project, line.sessionId])).toEqual([
      ["테스트를 돌려 줘", project, agent.sessionID],
      ["/copy", project, agent.sessionID],
    ]);
    expect(await world.server.call<unknown[]>("session.promptHistory", { id })).toEqual([{ display: "테스트를 돌려 줘" }, { display: "/copy" }]);
  });

  test("`!` 셸 명령은 앱이 돌려 카드로 보이고, 그 입력·출력은 다음 사람 턴 앞에 붙는다", async () => {
    const ran: { executable: string; args: string[]; cwd: string | undefined }[] = [];
    const world = await makeWorld({
      localTools: {
        runner: {
          run: async (executable, args, options) => {
            ran.push({ executable, args, cwd: options?.currentDirectory });
            return { exitCode: 0, stdout: "hi\n", stderr: "" };
          },
        },
      },
    });
    const { id, agent } = await openTab(world);
    expect(await world.server.call("session.submit", { id, text: "!echo hi", images: [] })).toBeNull();
    await until(() => world.engine.session(id)!.controller.snapshot.items.some((item) => item.content.kind === "tool"));
    expect(ran).toEqual([{ executable: "/bin/zsh", args: ["-c", "echo hi"], cwd: join(world.workspace, "alpha") }]);
    const card = world.engine.session(id)!.controller.snapshot.items.find((item) => item.content.kind === "tool")!;
    expect(card.content.kind === "tool" ? [card.content.call.name, card.content.call.state, card.content.call.result] : []).toEqual([USER_SHELL_TOOL, "succeeded", "hi\n"]);
    expect(agent.prompts).toEqual([]);

    await world.server.call("session.submit", { id, text: "결과를 봐 줘", images: [] });
    await turnsDone(world, id, agent);
    expect(texts(agent)).toEqual(["<bash-input>echo hi</bash-input>\n<bash-stdout>hi\n</bash-stdout><bash-stderr></bash-stderr>\n\n결과를 봐 줘"]);
    expect((await items(world, id)).filter((item) => item.content.kind === "user").map((item) => item.content.kind === "user" && item.content.text)).toEqual(["결과를 봐 줘"]);
  });

  test("에이전트의 명령에는 기록 줄을 얹지 않는다 — 글머리가 바뀌면 명령으로 읽히지 않는다. 기록 줄은 그다음 턴에 간다", async () => {
    const world = await makeWorld({
      localTools: { runner: { run: async () => ({ exitCode: 0, stdout: "hi\n", stderr: "" }) } },
    });
    const { id, agent } = await openTab(world);
    agent.emit({ kind: "commands", commands: [{ name: "compact", description: "대화를 압축한다" }] });
    await until(() => world.engine.session(id)!.controller.snapshot.status.commands.length === 1);
    await world.server.call("session.submit", { id, text: "!echo hi", images: [] });
    await until(() => world.engine.session(id)!.controller.snapshot.items.some((item) => item.content.kind === "tool"));

    await world.server.call("session.submit", { id, text: "/compact 짧게", images: [] });
    await turnsDone(world, id, agent);
    await world.server.call("session.submit", { id, text: "/tmp/a.txt 를 봐 줘", images: [] });
    await turnsDone(world, id, agent, 2);
    expect(texts(agent)).toEqual([
      "/compact 짧게",
      "<bash-input>echo hi</bash-input>\n<bash-stdout>hi\n</bash-stdout><bash-stderr></bash-stderr>\n\n/tmp/a.txt 를 봐 줘",
    ]);
  });

  test("/clear 는 같은 자리에서 대화를 비운다 — 앞 세션을 닫고 빈 세션이 그 자리에 선다. /exit 는 닫는다", async () => {
    const world = await makeWorld();
    const { id } = await talk(world, "sid-clear", "비울 대화");
    await world.server.call("session.submit", { id, text: "/clear", images: [] });
    await until(() => world.agents.length === 2);
    await until(() => live(world).sessions.length === 1 && live(world).sessions[0]!.id !== id);
    const state = live(world);
    expect(state.sessions.map((session) => session.target.directory)).toEqual([join(world.workspace, "alpha")]);
    expect(state.focusedSessionID).toBe(state.sessions[0]!.id);
    const cleared = world.engine.session(state.sessions[0]!.id)!;
    expect(cleared.controller.snapshot.items.some((item) => item.content.kind === "notice" && item.content.notice.text === "대화를 비웠습니다. 앞 대화는 /resume 으로 이어 열 수 있습니다.")).toBe(true);
    expect(cleared.controller.snapshot.items.some((item) => item.content.kind === "user")).toBe(false);

    await world.server.call("session.submit", { id: cleared.id, text: "/clear", images: [] });
    await settle();
    expect(live(world).sessions.map((session) => session.id)).toEqual([cleared.id]);
    expect(world.agents).toHaveLength(2);

    await world.server.call("session.submit", { id: cleared.id, text: "/exit", images: [] });
    expect(live(world).sessions).toEqual([]);
  });

  test("턴 도중의 글은 쌓이고, 고치려고 꺼내면 입력란 사건으로 돌려준다 — 끝나면 한 턴으로 나간다", async () => {
    const world = await makeWorld();
    const held = heldTurns((text) => text === "첫 글");
    const { id, agent } = await openTab(world, "alpha", { script: held.script });
    await world.server.call("session.items", { id });
    await world.server.call("session.submit", { id, text: "첫 글", images: [] });
    await world.server.call("session.submit", { id, text: "기다리는 글", images: [] });
    await world.server.call("session.submit", { id, text: "버릴 글", images: [] });
    await until(() => head(world, id)?.queued.length === 2);
    const [waiting, dropped] = head(world, id)!.queued;
    expect(texts(agent)).toEqual(["첫 글"]);

    await world.server.call("session.dropQueued", { id, messageID: dropped!.id });
    const taken = await world.server.call<{ text: string } | null>("session.editQueued", { id, messageID: waiting!.id });
    expect(taken?.text).toBe("기다리는 글");
    expect(world.server.events<ComposerInjection>(sessionComposerTopic(id))).toEqual([{ draft: "기다리는 글", prepend: true }]);
    expect(await world.server.call("session.editQueued", { id, messageID: waiting!.id })).toBeNull();
    await until(() => head(world, id)?.queued.length === 0);

    await world.server.call("session.submit", { id, text: "지금 보낼 글", images: [] });
    await until(() => head(world, id)?.queued.length === 1);
    await world.server.call("session.sendQueuedNow", { id, messageID: head(world, id)!.queued[0]!.id });
    await until(() => agent.prompts.length === 2);
    expect(texts(agent)).toEqual(["첫 글", "지금 보낼 글"]);

    await world.server.call("session.submit", { id, text: "하나", images: [] });
    await world.server.call("session.submit", { id, text: "둘", images: [] });
    await until(() => head(world, id)?.queued.length === 2);
    held.release();
    await turnsDone(world, id, agent, 3);
    expect(texts(agent)[2]).toBe("하나\n\n둘");
  });
});

describe("세션 탭 — 권한·계획 모드", () => {
  test("계획 승인(switch_mode)은 에이전트가 준 선택지 그대로 답한다", async () => {
    const world = await makeWorld();
    let outcome: JSONValue | undefined;
    const { id } = await openTab(world, "alpha", {
      script: async (fake, { sessionID }) => {
        outcome = await fake.request("session/request_permission", {
          sessionId: sessionID,
          toolCall: { toolCallId: "plan-1", name: "ExitPlanMode", title: "Ready to code?", kind: "switch_mode", rawInput: { plan: "1. 고친다" } },
          options: [
            { optionId: "acceptEdits", name: "Yes, and auto-accept edits", kind: "allow_always" },
            { optionId: "default", name: "Yes, and manually approve edits", kind: "allow_once" },
            { optionId: "plan", name: "No, keep planning", kind: "reject_once" },
          ],
        });
      },
    });
    await world.server.call("session.submit", { id, text: "계획 세워 줘", images: [] });
    await until(() => head(world, id)?.pending.length === 1);
    const pending = head(world, id)!.pending[0]!;
    if (!isPermissionPending(pending)) throw new Error("권한 요청이 아니다");
    expect(pending.request.options.map((option) => option.optionId)).toEqual(["acceptEdits", "default", "plan"]);
    await world.server.call("session.respond", { id, requestID: pending.requestID, answer: { kind: "option", optionId: "nope" } });
    expect(outcome).toBeUndefined();
    await world.server.call("session.respond", { id, requestID: pending.requestID, answer: { kind: "option", optionId: "acceptEdits" } });
    await until(() => outcome !== undefined);
    expect(outcome).toEqual({ outcome: { outcome: "selected", optionId: "acceptEdits" } });
  });

  test("사람이 고른 권한 모드는 그 폴더의 다음 세션이 이어받는다 — 계획 모드는 남기지 않는다", async () => {
    const world = await makeWorld();
    const first = await openTab(world);
    await world.server.call("session.setPermissionMode", { id: first.id, value: "acceptEdits" });
    await until(() => head(world, first.id)?.status.permissionMode === "acceptEdits");
    await world.server.call("session.setPermissionMode", { id: first.id, value: "plan" });
    await until(() => head(world, first.id)?.status.permissionMode === "plan");
    const same = await openTab(world);
    expect(same.agent.configChanges).toEqual([{ configId: "mode", value: "acceptEdits" }]);
    const other = await openTab(world, "soguem");
    expect(other.agent.configChanges).toEqual([]);
  });

  test("/plan 은 턴으로 보내지 않고 계획 모드로 바꾼다 — 요청이 딸리면 그 뒤에 요청만 보낸다", async () => {
    const world = await makeWorld();
    const { id, agent } = await openTab(world);
    expect(await world.server.call("session.submit", { id, text: "/plan", images: [] })).toBeNull();
    await until(() => head(world, id)?.status.permissionMode === "plan");
    expect(agent.configChanges).toEqual([{ configId: "mode", value: "plan" }]);
    expect(agent.prompts).toEqual([]);

    await world.server.call("session.submit", { id, text: "/plan 목록 정렬을 고쳐 줘", images: [] });
    await turnsDone(world, id, agent);
    expect(agent.configChanges).toHaveLength(1);
    expect(texts(agent)).toEqual(["목록 정렬을 고쳐 줘"]);
    expect(world.engine.session(id)!.previousMode).toBe("default");
  });

  test("/plan <요청> 은 모드 전환을 요청보다 먼저 쓴다", async () => {
    const world = await makeWorld();
    const { id, agent } = await openTab(world);
    await world.server.call("session.submit", { id, text: "/plan 목록 정렬을 고쳐 줘", images: [] });
    await turnsDone(world, id, agent);
    expect(agent.calls.filter((call) => call === "config" || call === "prompt")).toEqual(["config", "prompt"]);
    expect(texts(agent)).toEqual(["목록 정렬을 고쳐 줘"]);
  });

  test("계획 모드가 없는 에이전트면 알리고 요청만 보낸다", async () => {
    const world = await makeWorld();
    const { id, agent } = await openTab(world, "alpha", { init: { modes: { current: "default", ids: ["default", "acceptEdits"] } } });
    await world.server.call("session.submit", { id, text: "/plan 고쳐 줘", images: [] });
    await turnsDone(world, id, agent);
    expect(agent.configChanges).toEqual([]);
    expect(texts(agent)).toEqual(["고쳐 줘"]);
    expect(JSON.stringify(await items(world, id))).toContain("이 에이전트에는 계획 모드가 없습니다.");
  });

  test("elicitation 폼의 필수 칸이 비면 답하지 않고 그 칸을 알린다", async () => {
    const world = await makeWorld();
    let answer: JSONValue | undefined;
    const { id } = await openTab(world, "alpha", {
      script: async (fake, { sessionID }) => {
        answer = await fake.request("elicitation/create", {
          sessionId: sessionID, mode: "form", message: "이름을 적으십시오",
          requestedSchema: { type: "object", properties: { name: { type: "string", title: "이름" } }, required: ["name"] },
        });
      },
    });
    await world.server.call("session.submit", { id, text: "물어 봐", images: [] });
    await until(() => head(world, id)?.pending.length === 1);
    const requestID = head(world, id)!.pending[0]!.requestID;
    await expect(world.server.call("session.answer", { id, requestID, answer: { action: "accept", values: {} } })).rejects.toThrow("「이름」 칸을 채워 주십시오.");
    await world.server.call("session.answer", { id, requestID, answer: { action: "accept", values: { name: "홍길동" } } });
    await until(() => answer !== undefined);
    expect(answer).toEqual({ action: "accept", content: { name: "홍길동" } });
  });
});

describe("세션 탭 — 이어 열기", () => {
  test("session.history 는 그 세션의 에이전트에 묻고 이 앱이 쥔 세션을 뺀다", async () => {
    const world = await makeWorld();
    const cwd = join(world.workspace, "alpha");
    const { id } = await openTab(world, "alpha", {
      init: { sessionID: "running-1" },
      listed: [
        { sessionId: "old-1", title: "첫 질문", cwd, updatedAt: "2026-11-20T01:00:00Z" },
        { sessionId: "running-1", title: "지금 대화", cwd },
      ],
    });
    const entries = await world.server.call<unknown[]>("session.history", { id });
    expect(entries).toEqual([{ sessionID: "old-1", title: "첫 질문", cwd, agent: "claude", updatedAt: "2026-11-20T01:00:00Z" }]);
  });

  test("session.resume 은 그 세션을 session/load 로 새 탭에 이어 연다 — 기록은 에이전트가 다시 흘린다", async () => {
    const world = await makeWorld();
    const cwd = join(world.workspace, "alpha");
    const { id } = await openTab(world);
    world.plans.push({ replay: [
      { sessionUpdate: "user_message_chunk", content: { type: "text", text: "첫 질문" } },
      { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "첫 답" } },
      { sessionUpdate: "user_message_chunk", content: { type: "text", text: "둘째 질문" } },
      { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "둘째 답" } },
    ] });
    await world.server.call("session.resume", { id, entry: { sessionID: "old-1", title: "첫 질문", cwd, agent: "claude" } });
    await until(() => live(world).sessions.length === 2);
    const resumed = live(world).sessions[1]!;
    expect(live(world).focusedSessionID).toBe(resumed.id);
    expect(world.engine.session(resumed.id)!.sessionID).toBe("old-1");
    expect(world.agents[1]!.opens[0]).toEqual({ kind: "load", sessionID: "old-1", cwd });
    await booted(world, resumed.id);
    expect(head(world, resumed.id)!.title).toBe("첫 질문");
    expect(head(world, resumed.id)!.status.sessionID).toBe("old-1");
    const full = await items(world, resumed.id);
    expect(full.map((item) => item.content.kind)).toEqual(["user", "assistant", "user", "assistant"]);
    expect(head(world, resumed.id)!.phase.kind).toBe("ready");
  });

  test("이어 연 세션의 지난 압축은 방금 끝난 압축이 아니다 — 다음 턴 앞에 언어 안내를 얹지 않는다", async () => {
    const world = await makeWorld();
    const cwd = join(world.workspace, "alpha");
    const { id } = await openTab(world);
    world.plans.push({ init: { openDelayMs: 80 }, replay: [
      { sessionUpdate: "user_message_chunk", content: { type: "text", text: "지난주에 하던 작업을 이어서 정리해 주세요" } },
      { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "정리했습니다" } },
      { kind: "compaction", id: "c1", status: "completed" },
      { sessionUpdate: "user_message_chunk", content: { type: "text", text: "남은 일을 알려 주세요" } },
      { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "둘 남았습니다" } },
    ] });
    await world.server.call("session.resume", { id, entry: { sessionID: "old-compacted", title: "지난 작업", cwd, agent: "claude" } });
    await until(() => live(world).sessions.length === 2);
    const resumed = live(world).sessions[1]!;
    await booted(world, resumed.id);
    expect((await items(world, resumed.id)).some((item) => item.content.kind === "notice" && item.content.notice.kind === "compacted")).toBe(true);
    const agent = world.agents[1]!;
    await world.server.call("session.submit", { id: resumed.id, text: "다음 일을 해 주세요", images: [] });
    await turnsDone(world, resumed.id, agent);
    expect(texts(agent)).toEqual(["다음 일을 해 주세요"]);

    agent.emit({ kind: "compaction", id: "c2", status: "in_progress" });
    agent.emit({ kind: "compaction", id: "c2", status: "completed" });
    await until(() => world.engine.session(resumed.id)!.controller.snapshot.items.filter((item) => item.content.kind === "notice" && item.content.notice.kind === "compacted").length === 2);
    await synced(world, resumed.id);
    await world.server.call("session.submit", { id: resumed.id, text: "계속해 주세요", images: [] });
    await turnsDone(world, resumed.id, agent, 2);
    expect(texts(agent)[1]).toBe(`${compactLanguageContext("한국어 (Korean)")}\n\n계속해 주세요`);
  });

  test("이 앱이 이미 쥐고 도는 세션이면 새로 띄우지 않고 그리로 간다", async () => {
    const world = await makeWorld();
    const first = await openTab(world, "alpha", { init: { sessionID: "S-held" } });
    const second = await openTab(world, "soguem");
    expect(live(world).focusedSessionID).toBe(second.id);
    await world.server.call("session.resume", { id: second.id, entry: { sessionID: "S-held", title: "쥔 세션" } });
    await settle();
    expect(world.agents).toHaveLength(2);
    expect(live(world).focusedSessionID).toBe(first.id);
  });

  test("다른 곳에서 살아 있는 세션은 재개하지 않는다 — 기동 오류로 남는다", async () => {
    const world = await makeWorld({ liveElsewhere: new Set(["S-terminal"]) });
    const { id } = await openTab(world);
    await world.server.call("session.resume", { id, entry: { sessionID: "S-terminal", title: "터미널" } });
    await until(() => live(world).sessions.length === 2);
    const row = live(world).sessions[1]!;
    expect(row.isRunning).toBe(false);
    expect(row.startError).toBe("세션을 띄우지 못했습니다: 이 세션은 다른 곳에서 열려 있습니다. 그쪽을 닫은 뒤 다시 여십시오.");
    expect(world.agents[1]!.isRunning).toBe(false);
    expect(world.agents[1]!.calls).toEqual([]);
  });

  test("session.resume 은 세션 id 만 있어도 된다 — 끝난 세션의 「이어서 계속」은 붙여 둔 제목을 잇는다", async () => {
    const world = await makeWorld();
    const cwd = join(world.workspace, "alpha");
    const { id, agent } = await openTab(world, "alpha", { init: { sessionID: "S-ended" } });
    await world.server.call("session.rename", { id, title: "붙여 둔 제목" });
    agent.exit(0);
    await until(() => head(world, id)?.phase.kind === "exited");
    await world.server.call("session.resume", { id, entry: { sessionID: "S-ended", title: "" } });
    await until(() => live(world).sessions.length === 2);
    expect(world.specs[1]!.cwd).toBe(cwd);
    expect(world.agents[1]!.opens[0]).toMatchObject({ kind: "load", sessionID: "S-ended" });
    await until(() => live(world).sessions[1]!.title === "붙여 둔 제목");
    await world.server.call("session.resume", { id, entry: { sessionID: "S-ended" } });
    await expect(world.server.call("session.resume", { id, entry: { sessionID: "" } })).rejects.toThrow("잘못된 인자입니다");
  });
});

describe("세션 탭 — 모델 목록", () => {
  test("설정에서 에이전트 실행 파일을 바꾸면 모델을 다시 물어 목록에 그 에이전트가 선다", async () => {
    const asked: string[] = [];
    const world = await makeWorld({
      probeAgent: async (agent) => {
        asked.push(agent);
        if (agent !== "local" || world.host.settings.localExecutable === "") return undefined;
        return { modes: [], configOptions: [{ id: "model", name: "모델", category: "model", currentValue: "qwen4", options: [{ value: "qwen4", name: "qwen4" }] }] };
      },
    });
    await until(() => asked.includes("local"));
    expect(world.engine.models.models("local")).toEqual([]);
    const before = asked.length;
    await world.host.saveSettings({ ...world.host.settings });
    await Bun.sleep(20);
    expect(asked).toHaveLength(before);
    await world.host.saveSettings({ ...world.host.settings, localExecutable: "/Users/dev/.local/bin/qwen4" });
    await until(() => world.engine.models.models("local").length > 0);
    expect(world.engine.models.models("local").map((choice) => choice.value)).toEqual(["qwen4"]);
  });
});

describe("세션 탭 — 그 밖의 의도", () => {
  test("앱이 깨운 턴은 모델에 그 글을 보내고 화면에는 무슨 일인지 보인다 — 사람의 턴으로 치지 않는다", async () => {
    const world = await makeWorld();
    const { id, agent } = await openTab(world);
    const session = world.engine.session(id)!;
    expect(session.wakeAutomatically("<ci-monitor-event>build failed</ci-monitor-event>", "CI 실패를 고칩니다")).toBe(true);
    await turnsDone(world, id, agent);
    expect(texts(agent)).toEqual(["<ci-monitor-event>build failed</ci-monitor-event>"]);
    const user = session.model.items.find((item) => item.content.kind === "user")!;
    expect(user.content).toEqual({ kind: "user", text: "CI 실패를 고칩니다" });
    expect(session.controller.isAppTurn(user.id)).toBe(true);
  });

  test("interrupt 는 턴이 돌 때만 session/cancel 을 보낸다", async () => {
    const world = await makeWorld();
    const held = heldTurns();
    const { id, agent } = await openTab(world, "alpha", { script: held.script });
    await world.server.call("session.interrupt", { id });
    expect(agent.cancelled).toBe(0);
    await world.server.call("session.submit", { id, text: "오래 걸리는 일", images: [] });
    await until(() => held.open === 1);
    await world.server.call("session.interrupt", { id });
    await until(() => agent.cancelled === 1);
    await turnsDone(world, id, agent);
    expect(JSON.stringify(await items(world, id))).toContain("중단했습니다.");
  });

  test("addNotice·setModel·setEffort", async () => {
    const world = await makeWorld();
    const { id, agent } = await openTab(world);
    await world.server.call("session.addNotice", { id, notice: { kind: "info", text: "붙여 넣었습니다" } });
    await world.server.call("session.setModel", { id, value: "haiku" });
    await world.server.call("session.setEffort", { id, value: "low" });
    await until(() => agent.configChanges.length === 2);
    expect(agent.configChanges).toEqual([{ configId: "model", value: "haiku" }, { configId: "effort", value: "low" }]);
    await until(() => head(world, id)?.status.effort === "low");
    expect((await items(world, id)).map((item) => item.content)).toEqual([{ kind: "notice", notice: { kind: "info", text: "붙여 넣었습니다" } }]);
  });

  test("끝난 세션의 지난 대화 목록은 비어 있다", async () => {
    const world = await makeWorld();
    const { id, agent } = await openTab(world, "alpha", { listed: [{ sessionId: "old" }] });
    agent.exit(0);
    await until(() => head(world, id)?.phase.kind === "exited");
    expect(await world.server.call<unknown[]>("session.history", { id })).toEqual([]);
  });

  test("session.files 는 세션 폴더의 파일을 순위대로 돌려준다", async () => {
    const world = await makeWorld();
    mkdirSync(join(world.workspace, "alpha", "src"));
    writeFileSync(join(world.workspace, "alpha", "src", "app.ts"), "");
    const { id } = await openTab(world);
    expect(await world.server.call<string[]>("session.files", { id, query: "app.ts" })).toContain("src/app.ts");
    expect(await world.server.call<string[]>("session.files", { id, query: "zzz-없는-파일" })).toEqual([]);
  });

  test("세션이 부르는 soguem CLI 가 이 앱에 붙도록 데이터 폴더를 CLI 전용 변수로 건넨다", async () => {
    const world = await makeWorld();
    await openTab(world);
    const env = world.specs.at(-1)!.env;
    expect(env.SOGUEM_CLI_APP_HOME).toBe(supportDirectory());
    expect(env.SOGUEM_HOME).toBe(process.env.SOGUEM_HOME!);
  });

  test("세션이 부르는 soguem 는 이 서버가 깐 CLI 다 — 깐 것이 없으면 팩의 shim 이 다음 자리를 찾게 비운다", async () => {
    const saved = process.env.SOGUEM_HOME;
    const home = mkdtempSync(join(tmpdir(), "inv-cli-home-"));
    process.env.SOGUEM_HOME = home;
    try {
      const world = await makeWorld();
      await openTab(world);
      expect(world.specs.at(-1)!.env.SOGUEM_CLI_BIN).toBeUndefined();
      mkdirSync(join(home, "server", "bin"), { recursive: true });
      writeFileSync(serverCliPath(), "#!/bin/sh\n");
      await openTab(world);
      expect(world.specs.at(-1)!.env.SOGUEM_CLI_BIN).toBe(join(home, "server", "bin", "soguem"));
      expect(world.specs.at(-1)!.gateCommand).toBe(`'${join(home, "server", "bin", "soguem")}'`);
    } finally {
      if (saved === undefined) delete process.env.SOGUEM_HOME;
      else process.env.SOGUEM_HOME = saved;
      rmSync(home, { recursive: true, force: true });
    }
  });

  test("이름뿐인 실행 파일은 로그인 셸 PATH 에서 찾아 절대 경로로 넘긴다 — 세션마다", async () => {
    const asked: [string, string | undefined][] = [];
    const world = await makeWorld({
      resolveExecutable: (name, path) => {
        asked.push([name, path]);
        return `/login/bin/${name}`;
      },
    });
    await openTab(world);
    await openTab(world, "soguem");
    const lookups = asked.filter(([name]) => name === "claude");
    expect(lookups.length).toBeGreaterThanOrEqual(2);
    expect(new Set(lookups.map(([, path]) => path))).toEqual(new Set(["/login/bin"]));
    expect(world.specs.map((spec) => spec.executable)).toEqual(["/login/bin/claude", "/login/bin/claude"]);
  });

  test("이미지는 나갈 때도 base64 다 — 쌓인 글·꺼낸 글·입력란 사건", async () => {
    const world = await makeWorld();
    const held = heldTurns((text) => text === "첫 글");
    const { id } = await openTab(world, "alpha", { script: held.script });
    const data = Buffer.from([1, 2, 3, 250]).toString("base64");
    await world.server.call("session.items", { id });
    await world.server.call("session.submit", { id, text: "첫 글", images: [] });
    await world.server.call("session.submit", { id, text: "그림과 함께", images: [{ id: "img-1", mediaType: "image/png", data }] });
    await until(() => head(world, id)?.queued.length === 1);
    const queued = head(world, id)!.queued[0]!;
    expect(queued.images).toEqual([{ id: "img-1", mediaType: "image/png", data }]);
    const taken = await world.server.call("session.editQueued", { id, messageID: queued.id });
    expect(taken).toEqual({ id: queued.id, text: "그림과 함께", images: [{ id: "img-1", mediaType: "image/png", data }] });
    expect(world.server.events<ComposerInjection>(sessionComposerTopic(id))).toEqual([
      { draft: "그림과 함께", prepend: true, images: [{ id: "img-1", mediaType: "image/png", data }] },
    ]);
    held.release();
  });
});

describe("종료", () => {
  test("shutdown 은 모든 세션 프로세스를 기다리지 않고 내린다", async () => {
    const world = await makeWorld();
    await openTab(world);
    await openTab(world, "soguem");
    const seen = world.agents.map((agent) => {
      const record = { inputClosed: false, signals: [] as number[] };
      agent.closeInput = () => { record.inputClosed = true; };
      agent.signal = (signal) => { record.signals.push(signal); };
      return record;
    });
    await world.host.shutdown();
    expect(seen).toEqual([{ inputClosed: true, signals: [15] }, { inputClosed: true, signals: [15] }]);
  });

  test("꺼질 때 사람이 말을 건 적 없는 탭을 버리며 닫은 뒤에 모든 세션을 내린다 — 말을 건 탭은 닫지 않는다(다음 실행이 이어 연다)", async () => {
    const world = await makeWorld();
    const blank = await openTab(world);
    const talked = await talk(world, "S-talked", "남길 대화", "soguem");
    const order: string[] = [];
    blank.agent.close = async (options) => {
      await Bun.sleep(10);
      order.push(`blank 닫기:${options?.discard === true}`);
    };
    blank.agent.signal = () => { order.push("blank 내리기"); };
    talked.agent.signal = () => { order.push("talked 내리기"); };
    await world.host.shutdown();
    expect(order[0]).toBe("blank 닫기:true");
    expect(order.slice(1).sort()).toEqual(["blank 내리기", "talked 내리기"]);
    expect(talked.agent.calls).not.toContain("close");
  });

  test("버리는 세션의 닫기가 끝나지 않아도 꺼지는 것을 붙들지 않는다 — 시한 뒤에 그대로 내린다", async () => {
    const world = await makeWorld();
    const stuck = await openTab(world);
    stuck.agent.close = () => new Promise<void>(() => undefined);
    const started = Date.now();
    await world.host.shutdown();
    expect(Date.now() - started).toBeLessThan(2_500);
    expect(stuck.agent.isRunning).toBe(false);
  });

  test("동시에 띄운 세션이 상한을 넘으면 오래 쉰 세션부터 멈춘다 — 일하는 세션은 두고 목록에는 남긴다", async () => {
    const world = await makeWorld({ sessionCap: 2 });
    const oldest = await openTab(world);
    await Bun.sleep(5);
    const held = heldTurns();
    const working = await openTab(world, "soguem", { script: held.script });
    await world.server.call("session.submit", { id: working.id, text: "일하는 중", images: [] });
    await until(() => held.open === 1);
    await Bun.sleep(5);
    const third = await openTab(world, "alpha");
    await until(() => !oldest.agent.isRunning);
    expect(working.agent.isRunning).toBe(true);
    expect(third.agent.isRunning).toBe(true);
    expect(live(world).sessions.map((session) => session.id)).toContain(oldest.id);
    held.release();
  });

  test("턴이 도는 중에 꺼진 탭은 다음 기동이 데스크톱과 같은 문장으로 이어 간다 — 쉬던 탭은 휴면으로 남는다", async () => {
    const first = await makeWorld();
    const held = heldTurns();
    const busy = await openTab(first, "alpha", { init: { sessionID: "S-busy" }, script: held.script });
    await first.server.call("session.submit", { id: busy.id, text: "긴 작업", images: [] });
    await until(() => held.open === 1);
    await talk(first, "S-idle", "짧은 질문", "soguem");
    await synced(first, busy.id);
    await first.host.shutdown();

    const second = await makeWorld({ store: first.store, workspace: first.workspace });
    await until(() => second.agents.length === 1);
    expect(second.agents[0]!.opens[0]).toMatchObject({ kind: "load", sessionID: "S-busy" });
    await until(() => second.agents[0]!.prompts.length === 1);
    expect(texts(second.agents[0]!)).toEqual([QUIT_CONTINUATION.prompt]);
    expect(live(second).dormant.map((hit) => hit.sessionID)).toEqual(["S-idle"]);
    const resumed = live(second).sessions[0]!;
    await turnsDone(second, resumed.id, second.agents[0]!);
    expect((await items(second, resumed.id)).find((item) => item.content.kind === "user")?.content).toEqual({ kind: "user", text: QUIT_CONTINUATION.display });
  });

  test("잠든 사이 끊긴 턴은 깨어난 뒤 조용하면 멈추고 데스크톱과 같은 문장으로 이어 간다", async () => {
    const world = await makeWorld();
    const held = heldTurns((text) => text === "긴 작업");
    const { id, agent } = await openTab(world, "alpha", { script: held.script });
    await world.server.call("session.submit", { id, text: "긴 작업", images: [] });
    await until(() => held.open === 1);
    await synced(world, id);
    const sleptAt = Date.now() + 1_000;
    const wokeAt = sleptAt + 40 * 60_000;
    world.engine.sleepWatch.tick(sleptAt);
    for (let at = wokeAt; at < wokeAt + 60_000; at += 5_000) world.engine.sleepWatch.tick(at);
    expect(agent.cancelled).toBe(0);
    world.engine.sleepWatch.tick(wokeAt + 60_000);
    expect(agent.cancelled).toBe(1);
    await turnsDone(world, id, agent, 2);
    expect(texts(agent)).toEqual(["긴 작업", SLEEP_CONTINUATION.prompt]);
    const users = world.engine.session(id)!.model.items.filter((item) => item.content.kind === "user");
    expect(users.map((item) => item.content.kind === "user" && item.content.text)).toEqual(["긴 작업", SLEEP_CONTINUATION.display]);
  });
});

describe("세션 확장", () => {
  test("꽂은 확장의 몫이 세션 탭 세션의 명세에 실리고, 그 관문이 그 세션의 훅에 답한다", async () => {
    const world = await makeWorld();
    const contexts: { sessionID?: string; cwd?: string }[] = [];
    world.engine.extend({
      name: "probe",
      contribute: (context) => {
        contexts.push(context);
        return {
          pluginDirs: ["/packs/probe"], systemPrompt: "probe 의 규칙", environment: { PROBE: "1" },
          gates: [{ decide: (call) => (call.toolName === "Grep" ? { kind: "deny", reason: "probe 가 막는다" } : undefined) }],
        };
      },
    });
    const { id } = await openTab(world);
    const spec = world.specs.at(-1)!;
    expect(spec.packs).toEqual(["/packs/probe"]);
    expect(spec.env.PROBE).toBe("1");
    expect(spec.systemPromptAppend).toContain("probe 의 규칙");
    expect(contexts).toEqual([{ sessionID: id, cwd: join(world.workspace, "alpha") }]);
    expect(spec.mcpServers.map((server) => server.name)).toContain("turn");
    expect(spec.systemPromptAppend).toContain("mcp__turn__wrap_up");
    expect(world.engine.gate(id, "claude", { tool_name: "Grep", tool_input: { pattern: "x" } }))
      .toEqual({ hookSpecificOutput: { hookEventName: "PreToolUse", permissionDecision: "deny", permissionDecisionReason: "probe 가 막는다" } });
  });

  test("확장이 턴 상자를 끈 세션에는 turn 도구와 그 안내가 실리지 않고, 다른 세션은 그대로다", async () => {
    const world = await makeWorld();
    const quiet = join(world.workspace, "alpha");
    world.engine.extend({ name: "probe", contribute: (context) => (context.cwd === quiet ? { systemPrompt: "튜터 지시", turnBox: false } : {}) });
    await openTab(world);
    const spec = world.specs.at(-1)!;
    expect(spec.cwd).toBe(quiet);
    expect(spec.mcpServers.map((server) => server.name)).not.toContain("turn");
    expect(spec.systemPromptAppend).toContain("튜터 지시");
    expect(spec.systemPromptAppend).not.toContain("mcp__turn__");
    expect(spec.mcpServers.map((server) => server.name)).toContain("preview");

    await openTab(world, "soguem");
    expect(world.specs.at(-1)!.mcpServers.map((server) => server.name)).toContain("turn");
    expect(world.specs.at(-1)!.systemPromptAppend).toContain("mcp__turn__wrap_up");
  });

  test("범위 밖 작업 칩을 누르면 그 지시를 첫 턴으로 보낸 새 세션이 뜬다 — 레포가 아니면 그 폴더에서", async () => {
    const world = await makeWorld();
    await openTab(world);
    expect(world.specs.at(-1)!.mcpServers.map((server) => server.name)).toContain("session");
    const { id } = await world.server.call<{ id: string }>("sessions.spawnTask", {
      taskID: "task_abcdef12", title: "낡은 문서 고치기", prompt: "docs/a.md 의 낡은 설명을 고쳐 주십시오.", cwd: join(world.workspace, "alpha"),
    });
    expect(world.specs.at(-1)!.cwd).toBe(join(world.workspace, "alpha"));
    await until(() => world.agents.at(-1)!.prompts.length === 1);
    expect(texts(world.agents.at(-1)!)).toEqual(["docs/a.md 의 낡은 설명을 고쳐 주십시오."]);
    expect(head(world, id)?.title).toBe("낡은 문서 고치기");
  });

  test("같은 칩을 두 번 눌러도 세션은 하나다 — 띄우기 전에 선점하고, 띄우지 못하면 되돌린다", async () => {
    const world = await makeWorld();
    await openTab(world);
    const spawned = (world.module as unknown as { spawned: { tasks: Map<string, SpawnedTaskRecord> } }).spawned;
    const cwd = join(world.workspace, "alpha");
    spawned.tasks.set("task_00000001", { taskID: "task_00000001", title: "문서", prompt: "고쳐 주십시오.", status: "offered", cwd });
    const args = { taskID: "task_00000001", title: "문서", prompt: "고쳐 주십시오.", cwd };
    const before = world.agents.length;
    const results = await Promise.allSettled([world.server.call("sessions.spawnTask", args), world.server.call("sessions.spawnTask", args)]);
    expect(results.map((result) => result.status).sort()).toEqual(["fulfilled", "rejected"]);
    expect(world.agents.length).toBe(before + 1);
    expect(spawned.tasks.get("task_00000001")!.status).toBe("started");
  });

  test("세션 간 메시지 — 다른 세션에 그 출처를 밝힌 턴으로 가고 화면에는 보낸 세션이 보인다", async () => {
    const world = await makeWorld();
    const sender = await openTab(world);
    const receiver = await openTab(world, "soguem");
    const peers = peerSessions(world.engine, world.host.clients);
    expect(peers.list(sender.id, 20)).toEqual([expect.stringMatching(new RegExp(`^${receiver.id}\\t`))]);
    expect(peers.send(sender.id, receiver.id, "빌드 끝났습니까?")).toEqual({ ok: true, text: "Delivered." });
    await turnsDone(world, receiver.id, receiver.agent);
    expect(texts(receiver.agent)[0]).toContain(`id ${sender.id}`);
    expect(texts(receiver.agent)[0]).toContain("빌드 끝났습니까?");
    const user = world.engine.session(receiver.id)!.model.items.find((item) => item.content.kind === "user")!;
    expect(user.content).toEqual({ kind: "user", text: "↪ alpha: 빌드 끝났습니까?" });
    expect(world.engine.session(receiver.id)!.controller.isAppTurn(user.id)).toBe(true);
    expect(peers.read(receiver.id, 5)).toContain("User: ↪ alpha: 빌드 끝났습니까?");
  });

  test("앱이 닫혀 있으면 세션 간 메시지는 앱이 붙을 때 간다", async () => {
    const world = await makeWorld({ unattended: true });
    const sender = await openTab(world);
    const receiver = await openTab(world, "soguem");
    const peers = peerSessions(world.engine, world.host.clients);
    expect(peers.send(sender.id, receiver.id, "빌드 끝났습니까?")).toMatchObject({ ok: true, text: expect.stringContaining("Queued") });
    await settle();
    expect(receiver.agent.prompts).toHaveLength(0);
    world.host.clients.attach({ pid: 2, spawnHelper: () => { throw new Error("헬퍼 없음"); } });
    await until(() => receiver.agent.prompts.length === 1);
    expect(texts(receiver.agent)[0]).toContain("빌드 끝났습니까?");
  });

  test("엔진 팩은 엔진이 모든 세션에 싣는다 — 레포에 없으면 싣지 않는다", async () => {
    const world = await makeWorld({ enginePacks: true });
    const packs = ENGINE_PACKS.map((pack) => join(world.workspace, "soguem", "server", "packs", pack));
    await openTab(world);
    await openTab(world, "soguem");
    expect(world.specs.map((spec) => spec.packs)).toEqual([packs, packs]);
    expect(claudeArgv(world, world.specs[0]!).filter((_arg, index, argv) => argv[index - 1] === "--plugin-dir")).toEqual(packs);
    world.engine.extend({ name: "probe", contribute: () => ({ pluginDirs: ["/packs/probe"] }) });
    await openTab(world, "alpha");
    expect(world.specs.at(-1)!.packs).toEqual([...packs, "/packs/probe"]);

    const bare = await makeWorld();
    await openTab(bare);
    expect(bare.specs.at(-1)!.packs).toEqual([]);
    expect(claudeArgv(bare, bare.specs[0]!)).not.toContain("--plugin-dir");
  });

  test("설정에서 끈 팩은 엔진 팩이든 확장이 얹은 팩이든 다음 세션부터 싣지 않는다 — 레포 밖 폴더는 끄지 않는다", async () => {
    const world = await makeWorld({ enginePacks: true });
    const packsRoot = join(world.workspace, "soguem", "server", "packs");
    world.engine.extend({ name: "probe", contribute: () => ({ pluginDirs: [join(packsRoot, "soguem-meeting"), "/elsewhere/soguem-meeting"] }) });
    await openTab(world);
    expect(world.specs.at(-1)!.packs).toContain(join(packsRoot, "soguem"));

    await world.host.saveSettings({ ...world.host.settings, packsOff: [...ENGINE_PACKS, "soguem-meeting"] });
    await openTab(world, "soguem");
    await openTab(world, "alpha");
    const expected = ["/elsewhere/soguem-meeting"];
    expect(world.specs.slice(-2).map((spec) => spec.packs)).toEqual([expected, expected]);
  });

  test("뗀 확장은 다음 세션에 실리지 않는다", async () => {
    const world = await makeWorld();
    world.engine.extend({ name: "probe", contribute: () => ({ pluginDirs: ["/packs/probe"] }) });
    world.engine.unextend("probe");
    await openTab(world);
    expect(world.specs.at(-1)!.packs).toEqual([]);
  });
});

describe("세션 탭 — 갈래·되감기·곁가지 질문", () => {
  const answering: PromptScript = (fake, { sessionID }) => {
    fake.update(sessionID, { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "답" }, messageId: `msg-${fake.prompts.length}` });
  };
  const userTexts = (list: ConversationItem[]): string[] => list.flatMap((item) => (item.content.kind === "user" ? [item.content.text] : []));

  test("가르기를 알린 에이전트의 /fork 는 원본 그대로 갈라 새 탭에서 이어 연다 — 원본은 그대로 돈다", async () => {
    const world = await makeWorld();
    const tab = await openTab(world, "alpha", { init: { sessionID: "sid-fork", fork: true }, script: answering });
    await world.server.call("session.submit", { id: tab.id, text: "첫 요청", images: [] });
    await turnsDone(world, tab.id, tab.agent);
    world.plans.push({ replay: [{ sessionUpdate: "user_message_chunk", content: { type: "text", text: "첫 요청" }, messageId: "u-1" }] });
    await world.server.call("session.submit", { id: tab.id, text: "/fork", images: [] });
    await until(() => live(world).sessions.length === 2);
    const next = live(world).sessions[1]!;
    await booted(world, next.id);
    expect(tab.agent.forks).toEqual([undefined]);
    expect(world.agents[1]!.opens[0]).toMatchObject({ kind: "load", sessionID: "fork-1" });
    expect(next.title).toBe("첫 요청 (갈래)");
    expect(live(world).focusedSessionID).toBe(next.id);
    expect(world.engine.session(tab.id)!.isRunning).toBe(true);
    expect(texts(tab.agent)).toEqual(["첫 요청"]);
  });

  test("가르기를 알리지 않은 에이전트는 앞 대화를 글로 넘겨받은 새 세션이 된다", async () => {
    const world = await makeWorld();
    const tab = await talk(world, "sid-plain", "첫 요청");
    await world.server.call("session.fork", { id: tab.id });
    await until(() => live(world).sessions.length === 2);
    const next = live(world).sessions[1]!.id;
    await booted(world, next);
    expect(world.agents[1]!.opens[0]!.kind).toBe("new");
    await world.server.call("session.submit", { id: next, text: "다르게 해 보자", images: [] });
    await turnsDone(world, next, world.agents[1]!);
    expect(world.agents[1]!.prompts[0]!.text).toContain("<previous-conversation>");
    expect(world.agents[1]!.prompts[0]!.text).toContain("## User\n\n첫 요청");
    const shown = await items(world, next);
    expect(userTexts(shown)).toEqual(["첫 요청", "다르게 해 보자"]);
    expect(shown.filter((item) => item.carried === true).map((item) => item.content.kind).slice(0, 2)).toEqual(["user", "notice"]);
  });

  test("대화 되감기는 그 메시지 앞까지 갈라 갈아탄다 — 원본 탭은 닫히고 그 메시지는 새 탭의 입력란으로 돌아온다", async () => {
    const world = await makeWorld();
    const tab = await openTab(world, "alpha", { init: { sessionID: "sid-rewind", fork: true }, script: answering });
    await world.server.call("session.submit", { id: tab.id, text: "첫 요청", images: [] });
    await turnsDone(world, tab.id, tab.agent, 1);
    await world.server.call("session.submit", { id: tab.id, text: "둘째 요청", images: [] });
    await turnsDone(world, tab.id, tab.agent, 2);
    const points = await world.server.call<{ itemID: string; text: string; code: boolean }[]>("session.rewindPoints", { id: tab.id });
    expect(points.map((point) => [point.text, point.code])).toEqual([["둘째 요청", false], ["첫 요청", false]]);
    const second = points[0]!.itemID;
    expect(await world.server.call("session.rewindPreview", { id: tab.id, itemID: second })).toEqual({ turns: 1, native: true });
    await expect(world.server.call("session.rewind", { id: tab.id, itemID: second, scope: "both" })).rejects.toThrow("되돌릴 코드 상태가 없습니다");
    expect(tab.agent.forks).toHaveLength(0);

    world.plans.push({ replay: [
      { sessionUpdate: "user_message_chunk", content: { type: "text", text: "첫 요청" }, messageId: "u-1" },
      { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "답" }, messageId: "msg-1" },
    ] });
    await world.server.call("session.rewind", { id: tab.id, itemID: second, scope: "conversation" });
    await until(() => live(world).sessions.length === 1 && live(world).sessions[0]!.id !== tab.id);
    const next = live(world).sessions[0]!.id;
    await booted(world, next);
    expect(tab.agent.forks).toEqual([{ turn: 1 }]);
    expect(world.engine.session(tab.id)).toBeUndefined();
    expect(userTexts(await items(world, next))).toEqual(["첫 요청"]);
    await until(() => world.server.events<ComposerInjection>(sessionComposerTopic(next)).length === 1);
    expect(world.server.events<ComposerInjection>(sessionComposerTopic(next))[0]).toMatchObject({ draft: "둘째 요청" });
    await world.server.call("session.submit", { id: next, text: "셋째 요청", images: [] });
    await turnsDone(world, next, world.agents[1]!);
    const replayed = (await world.server.call<{ itemID: string; text: string }[]>("session.rewindPoints", { id: next })).find((point) => point.text === "첫 요청")!;
    expect(await world.server.call("session.rewindPreview", { id: next, itemID: replayed.itemID })).toEqual({ turns: 2, native: true });
  });

  const noticed = (world: World, id: string, text: string): boolean =>
    world.engine.session(id)!.controller.snapshot.items.some((item) => item.content.kind === "notice" && item.content.notice.text.includes(text));

  test("다른 에이전트의 모델로 갈아탄 세션도 되감는다 — 갈아탄 뒤의 첫 메시지는 앞 대화를 다시 넘겨받고, 갈아타기 전의 메시지는 그 앞까지만 넘겨받는다", async () => {
    const world = await makeWorld();
    const tab = await talk(world, "sid-before", "첫 요청");
    await world.server.call("session.submit", { id: tab.id, text: "둘째 요청", images: [] });
    await turnsDone(world, tab.id, tab.agent, 2);
    const agy = await switchToAgy(world, tab.id, { init: { fork: true }, script: answering });
    await world.server.call("session.submit", { id: agy, text: "셋째 요청", images: [] });
    await turnsDone(world, agy, world.agents[1]!);
    type Point = { itemID: string; text: string; code: boolean };
    const points = await world.server.call<Point[]>("session.rewindPoints", { id: agy });
    expect(points.map((point) => point.text)).toEqual(["셋째 요청", "둘째 요청", "첫 요청"]);
    expect(await world.server.call("session.rewindPreview", { id: agy, itemID: points[0]!.itemID })).toEqual({ turns: 1, native: false });
    world.plans.push({ init: { configOptions: [AGY_MODEL], fork: true }, script: answering });
    await world.server.call("session.rewind", { id: agy, itemID: points[0]!.itemID, scope: "conversation" });
    await until(() => live(world).sessions.length === 1 && live(world).sessions[0]!.id !== agy);
    const again = live(world).sessions[0]!.id;
    await booted(world, again);
    expect(world.agents[1]!.forks).toEqual([]);
    expect(world.agents[2]!.opens[0]!.kind).toBe("new");
    expect(shownUsers(await items(world, again))).toEqual([["첫 요청", true], ["둘째 요청", true]]);
    expect(world.engine.session(again)!.earlier).toEqual([{ sessionID: "sid-before", agent: "claude", cwd: join(world.workspace, "alpha") }]);
    await until(() => world.server.events<ComposerInjection>(sessionComposerTopic(again)).length === 1);
    expect(world.server.events<ComposerInjection>(sessionComposerTopic(again))[0]).toMatchObject({ draft: "셋째 요청" });
    await world.server.call("session.submit", { id: again, text: "셋째 요청을 고쳐서", images: [] });
    await turnsDone(world, again, world.agents[2]!);
    expect(world.agents[2]!.prompts[0]!.text).toStartWith("<previous-conversation>");
    expect(world.agents[2]!.prompts[0]!.text).toContain("## User\n\n둘째 요청");
    expect(world.agents[2]!.prompts[0]!.text).not.toContain("셋째 요청\n");

    const earlier = (await world.server.call<Point[]>("session.rewindPoints", { id: again })).find((point) => point.text === "둘째 요청")!;
    world.plans.push({ init: { configOptions: [AGY_MODEL], fork: true }, script: answering });
    await world.server.call("session.rewind", { id: again, itemID: earlier.itemID, scope: "conversation" });
    await until(() => live(world).sessions.length === 1 && live(world).sessions[0]!.id !== again);
    const back = live(world).sessions[0]!.id;
    await booted(world, back);
    expect(shownUsers(await items(world, back))).toEqual([["첫 요청", true]]);
    expect(world.engine.session(back)!.earlier).toEqual([]);
    await world.server.call("session.submit", { id: back, text: "둘째 요청을 고쳐서", images: [] });
    await turnsDone(world, back, world.agents[3]!);
    expect(world.agents[3]!.prompts[0]!.text).toContain("## User\n\n첫 요청");
    expect(world.agents[3]!.prompts[0]!.text).not.toContain("## User\n\n둘째 요청");
  });

  test("갈아탄 뒤 말을 걸기 전에 세션을 다시 띄워도 앞 대화와 넘겨줄 글을 그대로 든다", async () => {
    const world = await makeWorld();
    const tab = await talk(world, "sid-reload-carry", "다시 띄우기 전의 대화");
    const agy = await switchToAgy(world, tab.id);
    world.plans.push({ init: { configOptions: [AGY_MODEL] } });
    await world.server.call("session.submit", { id: agy, text: "/reload-plugins", images: [] });
    await until(() => live(world).sessions.length === 1 && live(world).sessions[0]!.id !== agy && world.agents.length === 3);
    const reopened = live(world).sessions[0]!.id;
    await booted(world, reopened);
    expect(world.agents[2]!.opens[0]!.kind).toBe("new");
    expect(shownUsers(await items(world, reopened))).toEqual([["다시 띄우기 전의 대화", true]]);
    world.module.publishLive();
    expect(live(await makeWorld({ store: world.store })).dormant.map((hit) => hit.sessionID)).toEqual(["sid-reload-carry"]);
    await world.server.call("session.submit", { id: reopened, text: "이제 이어서", images: [] });
    await turnsDone(world, reopened, world.agents[2]!);
    const prompt = world.agents[2]!.prompts[0]!.text;
    expect(prompt.split("<previous-conversation>").length).toBe(2);
    expect(prompt).toContain("## User\n\n다시 띄우기 전의 대화");
    expect(prompt).toEndWith("이제 이어서");
  });

  test("앱의 지점이 없는 메시지는 에이전트의 지점으로 코드를 되돌린다", async () => {
    const world = await makeWorld();
    const tab = await openTab(world, "alpha", { init: { sessionID: "sid-agent-rewind", fork: true, abilities: { fileRewind: true } }, script: answering });
    await world.server.call("session.submit", { id: tab.id, text: "첫 요청", images: [] });
    await turnsDone(world, tab.id, tab.agent, 1);
    await world.server.call("session.submit", { id: tab.id, text: "둘째 요청", images: [] });
    await turnsDone(world, tab.id, tab.agent, 2);
    const cwd = world.engine.session(tab.id)!.cwd;
    tab.agent.fileRewind = {
      canRewind: true, files: [join(cwd, "src/a.ts"), "/elsewhere/b.ts", join(cwd, "new.ts"), join(cwd, "gone.ts")],
      removed: [join(cwd, "new.ts")], restored: [join(cwd, "gone.ts")], insertions: 12, deletions: 3,
    };
    const points = await world.server.call<{ itemID: string; text: string; code: boolean }[]>("session.rewindPoints", { id: tab.id });
    expect(points.map((point) => [point.text, point.code])).toEqual([["둘째 요청", true], ["첫 요청", true]]);
    const second = points[0]!.itemID;
    expect(await world.server.call("session.rewindPreview", { id: tab.id, itemID: second })).toEqual({
      turns: 1, native: true,
      changes: [
        { path: "src/a.ts", status: "modified" }, { path: "/elsewhere/b.ts", status: "modified" },
        { path: "new.ts", status: "added" }, { path: "gone.ts", status: "deleted" },
      ],
      stat: { insertions: 12, deletions: 3 },
    });
    await world.server.call("session.rewind", { id: tab.id, itemID: second, scope: "code" });
    expect(tab.agent.fileRewinds).toEqual([{ point: { turn: 1 }, dryRun: true }, { point: { turn: 1 }, dryRun: false }]);
    expect(noticed(world, tab.id, "코드를 그 지점으로 되돌렸습니다 · 파일 4개")).toBe(true);
    tab.agent.fileRewind = undefined;
    await expect(world.server.call("session.rewind", { id: tab.id, itemID: second, scope: "code" })).rejects.toThrow("지점이 없습니다");
  });

  test("백그라운드 작업의 출력은 출력 끝을 읽어 주는 연결에 먼저 묻는다", async () => {
    const world = await makeWorld();
    const tab = await openTab(world, "alpha", { init: { sessionID: "sid-task-output", abilities: { taskOutput: true } } });
    await booted(world, tab.id);
    tab.agent.backgroundTask({ id: "b1", title: "tick", state: "running", backgrounded: true });
    await until(() => world.engine.session(tab.id)!.controller.snapshot.background.length === 1);
    tab.agent.taskOutputs.b1 = "tick 1\ntick 2\n";
    expect(await world.server.call("session.backgroundOutput", { id: tab.id, taskID: "b1" })).toEqual({ text: "tick 1\ntick 2\n" });
    tab.agent.taskOutputTruncated = true;
    expect(await world.server.call("session.backgroundOutput", { id: tab.id, taskID: "b1" })).toEqual({ text: "tick 1\ntick 2\n", truncated: true });
    delete tab.agent.taskOutputs.b1;
    expect(await world.server.call("session.backgroundOutput", { id: tab.id, taskID: "b1" })).toEqual({ text: "" });
  });

  test("/reload-plugins 는 다시 읽기를 알린 연결이면 세션을 내리지 않고 그 자리에서 한다", async () => {
    const world = await makeWorld();
    const tab = await openTab(world, "alpha", { init: { sessionID: "sid-reload", abilities: { reload: true } } });
    await booted(world, tab.id);
    await world.server.call("session.submit", { id: tab.id, text: "/reload-plugins", images: [] });
    await until(() => noticed(world, tab.id, "플러그인 1개를 다시 읽었습니다"));
    expect(tab.agent.reloads).toBe(1);
    expect(world.agents).toHaveLength(1);
    tab.agent.reloadOutcome = new Error("턴이 도는 중에는 다시 읽지 못합니다.");
    await world.server.call("session.submit", { id: tab.id, text: "/reload-plugins", images: [] });
    await until(() => noticed(world, tab.id, "다시 읽지 못했습니다 · 턴이 도는 중에는 다시 읽지 못합니다."));
  });

  test("프로젝트 MCP 서버의 승인·거부는 떠 있는 세션에도 바로 건다 — 못 걸면 다음 세션부터라고 알린다", async () => {
    const world = await makeWorld();
    writeFileSync(join(world.workspace, "alpha", ".mcp.json"), JSON.stringify({ mcpServers: { probe: { command: "x" }, other: { command: "y" } } }));
    const tab = await openTab(world, "alpha", { init: { sessionID: "sid-mcp-approval", abilities: { mcpControl: true } } });
    await booted(world, tab.id);
    const session = world.engine.session(tab.id)!;
    const asked = (server: string): string => session.controller.snapshot.pending.find((pending) => pending.kind === "mcpApproval" && pending.server === server)!.requestID;
    await until(() => session.controller.snapshot.pending.filter((pending) => pending.kind === "mcpApproval").length === 2);
    await world.server.call("session.mcpApproval", { id: tab.id, requestID: asked("probe"), choice: "reject" });
    await until(() => noticed(world, tab.id, "「probe」을(를) 사용하지 않도록 거부했습니다. 이 세션에도 바로 적용했습니다."));
    expect(tab.agent.mcpActions).toEqual([{ action: "disable", server: "probe" }]);
    tab.agent.mcpFailing = "other";
    await world.server.call("session.mcpApproval", { id: tab.id, requestID: asked("other"), choice: "use" });
    await until(() => noticed(world, tab.id, "「other」을(를) 사용하도록 허용했습니다. 다음 세션부터 적용됩니다."));
  });

  test("/mcp — 인증이 필요한 서버에는 「인증」 줄이 서고, 고르면 연결이 연 로그인 주소를 브라우저로 연다", async () => {
    const world = await makeWorld();
    const tab = await openTab(world, "alpha", { init: { sessionID: "sid-mcp-signin", abilities: { mcpControl: true } } });
    await booted(world, tab.id);
    tab.agent.mcpServerStates = [{ name: "plugin:cf:cf", status: "needs-auth", detail: "plugin" }, { name: "linear", status: "connected" }];
    type Row = { id: string; title: string; detail?: string; trailing?: string; enabled: boolean };
    const rows = async (row?: string): Promise<Row[]> =>
      (await world.server.call<{ rows: Row[] }>("session.panel", { id: tab.id, panel: "mcp", ...(row !== undefined ? { row } : {}) })).rows;
    const server = (name: string): string => `server:${encodeURIComponent(name)}`;
    expect((await rows()).map((row) => [row.title, row.trailing]).slice(0, 2)).toEqual([["plugin:cf:cf", "인증 필요"], ["linear", "연결됨"]]);
    expect((await rows(server("plugin:cf:cf"))).map((row) => row.title)).toEqual(["다시 연결", "끄기"]);
    tab.agent.mcpSignIn = { url: "https://mcp.example.com/authorize?state=s", reconnects: true };
    expect((await rows(server("plugin:cf:cf"))).map((row) => row.title)).toEqual(["인증", "다시 연결", "끄기"]);
    expect((await rows(server("linear"))).map((row) => row.title)).toEqual(["다시 연결", "끄기"]);
    const signIn = `signin:${encodeURIComponent("plugin:cf:cf")}`;
    expect(await world.server.call("session.panelAction", { id: tab.id, panel: "mcp", rowID: signIn })).toEqual({ kind: "openURL", url: "https://mcp.example.com/authorize?state=s" });
    expect(tab.agent.mcpSignIns).toEqual(["plugin:cf:cf"]);
    expect(noticed(world, tab.id, "MCP 서버 plugin:cf:cf · 브라우저에서 로그인을 마치면 이 세션에 붙습니다.")).toBe(true);
    tab.agent.mcpSignIn = { url: "http://127.0.0.1:9000/authorize", reconnects: true };
    expect(await world.server.call("session.panelAction", { id: tab.id, panel: "mcp", rowID: signIn })).toEqual({ kind: "copy", text: "http://127.0.0.1:9000/authorize" });
    tab.agent.mcpSignIn = { url: "https://claude.ai/settings/connectors", reconnects: false };
    await world.server.call("session.panelAction", { id: tab.id, panel: "mcp", rowID: signIn });
    expect(noticed(world, tab.id, "연결을 마친 뒤 /mcp 에서 「다시 연결」을 고르세요.")).toBe(true);
  });

  test("세션 정보 카드와 권한·훅 패널은 세션이 스스로 아는 줄을 제 줄 뒤에 붙인다", async () => {
    const world = await makeWorld();
    const tab = await openTab(world, "alpha", { init: { sessionID: "sid-inspect", abilities: { inspect: true } } });
    await booted(world, tab.id);
    tab.agent.inspected = {
      status: [{ title: "에이전트가 알린 것", rows: [{ title: "CLI 판", trailing: "2.1.332" }] }],
      permissions: [{ title: "설정 파일 밖의 규칙", rows: [{ title: "허용 · Bash(git push:*)", trailing: "이 세션" }] }],
      hooks: [{ title: "플러그인과 세션의 훅", rows: [{ title: "PostToolUse (Edit)", detail: "검증", trailing: "plug" }] }],
    };
    type Row = { id: string; title: string; detail?: string; trailing?: string; enabled: boolean };
    const rows = async (panel: string): Promise<Row[]> => (await world.server.call<{ rows: Row[] }>("session.panel", { id: tab.id, panel })).rows;
    await world.server.call("session.submit", { id: tab.id, text: "/status", images: [] });
    const cards = () => world.engine.session(tab.id)!.controller.snapshot.items.flatMap((item) => (item.content.kind === "card" ? [item.content.card] : []));
    await until(() => cards().some((card) => card.loading !== true));
    const card = cards()[0]!;
    expect(card.command).toBe("/status");
    expect(card.title).toBe("세션 정보");
    expect(card.sections.map((section) => section.heading).slice(0, 2)).toEqual(["세션", "환경"]);
    expect(card.sections.find((section) => section.heading === "세션")!.rows).toContainEqual({ label: "세션 ID", value: "sid-inspect", copy: true });
    expect(card.sections.find((section) => section.heading === "에이전트가 알린 것")!.rows).toEqual([{ label: "CLI 판", value: "2.1.332" }]);
    expect(card.sections.at(-1)!.rows!.map((row) => row.label)).toEqual(["도는 판", "검증한 판"]);
    expect(card.actions?.[0]).toMatchObject({ kind: "copy", label: "세션 정보 복사" });
    expect(texts(tab.agent)).toEqual([]);
    expect((await rows("permissions")).find((row) => row.id === "seen:agent:0")).toEqual({ id: "seen:agent:0", title: "허용 · Bash(git push:*)", trailing: "이 세션", enabled: false });
    expect((await rows("hooks")).at(-1)).toEqual({ id: "seen:agent:0", title: "PostToolUse (Edit)", detail: "검증", trailing: "plug", enabled: false });
  });

  test("/btw 는 도구 없는 런에 대화를 실어 묻고 답을 곁가지 대화에만 남긴다 — 본 세션에는 아무것도 보내지 않는다", async () => {
    const world = await makeWorld();
    const tab = await talk(world, "sid-aside", "배포는 목요일이야");
    world.plans.push({ script: (fake, { sessionID }) => { fake.say(sessionID, "목요일입니다."); } });
    expect(await world.server.call("session.submit", { id: tab.id, text: "/btw 배포가 언제였지?", images: [] })).toEqual({ kind: "sideQuestion", question: "배포가 언제였지?" });
    await until(() => world.agents.length === 2 && world.agents[1]!.prompts.length === 1);
    const asked = world.agents[1]!.prompts[0]!.text;
    expect(asked).toContain("## User\n\n배포는 목요일이야");
    expect(asked).toContain("<side-question>");
    expect(asked).toEndWith("배포가 언제였지?\n</side-question>");
    expect(world.specs[1]!.noBuiltinTools).toBe(true);
    const asides = () => world.engine.session(tab.id)!.head().asides ?? [];
    await until(() => asides()[0]?.answer === "목요일입니다.");
    expect(asides().map((exchange) => exchange.question)).toEqual(["배포가 언제였지?"]);
    expect(world.engine.session(tab.id)!.controller.snapshot.items.some((item) => item.content.kind === "notice" && item.content.notice.kind === "info")).toBe(false);
    expect(texts(tab.agent)).toEqual(["배포는 목요일이야"]);
    expect(userTexts(await items(world, tab.id))).toEqual(["배포는 목요일이야"]);
  });

  test("곁가지 질문을 가진 연결의 /btw 는 그 세션에 바로 묻는다 — 따로 띄우지 않는다", async () => {
    const world = await makeWorld();
    const tab = await openTab(world, "alpha", { init: { sessionID: "sid-aside-native", abilities: { sideQuestion: true } } });
    await world.server.call("session.submit", { id: tab.id, text: "배포는 목요일이야", images: [] });
    await turnsDone(world, tab.id, tab.agent);
    const session = world.engine.session(tab.id)!;
    tab.agent.sideAnswer = "목요일입니다.";
    await world.server.call("session.submit", { id: tab.id, text: "/btw 배포가 언제였지?", images: [] });
    await until(() => session.head().asides?.[0]?.answer === "목요일입니다.");
    expect(tab.agent.asked).toEqual(["배포가 언제였지?"]);
    tab.agent.sideAnswer = "오후 세 시입니다.";
    await world.server.call("session.aside", { id: tab.id, question: "몇 시에?" });
    await until(() => session.head().asides?.[1]?.answer === "오후 세 시입니다.");
    expect(tab.agent.asked[1]).toBe("Earlier in this side thread:\n\nQ: 배포가 언제였지?\nA: 목요일입니다.\n\nNow answer this follow-up: 몇 시에?");
    await world.server.call("session.aside.clear", { id: tab.id });
    expect(session.head().asides).toBeUndefined();
    expect(world.agents).toHaveLength(1);
    expect(texts(tab.agent)).toEqual(["배포는 목요일이야"]);
  });

  test("/export 는 대화를 마크다운으로 내보낸다", async () => {
    const world = await makeWorld();
    const tab = await talk(world, "sid-export", "내보낼 대화");
    expect(await world.server.call("session.submit", { id: tab.id, text: "/export", images: [] })).toEqual({ kind: "panel", panel: "export" });
    await world.server.call("session.panelAction", { id: tab.id, panel: "export", rowID: "save" });
    const session = world.engine.session(tab.id)!;
    await until(() => session.controller.snapshot.items.some((item) => item.content.kind === "notice" && item.content.notice.text.startsWith("대화를 내보냈습니다")));
    const notice = session.controller.snapshot.items.flatMap((item) => (item.content.kind === "notice" ? [item.content.notice.text] : [])).find((text) => text.startsWith("대화를 내보냈습니다"))!;
    const path = notice.slice(notice.indexOf("· ") + 2);
    expect(path).toStartWith(join(world.root, "home", "Downloads"));
    expect(readFileSync(path, "utf8")).toContain("## 사람\n\n내보낼 대화");
  });
});

describe("세션 탭 — 예비 세션", () => {
  const spareBooted = async (world: World, count: number): Promise<FakeAgent> => {
    await until(() => world.agents.length === count && world.agents[count - 1]!.opens.length === 1);
    return world.agents[count - 1]!;
  };

  test("새 세션을 열면 같은 폴더의 예비를 띄워 두고 다음 새 세션이 그것을 탭으로 올린다 — 예비인 동안은 목록에 서지 않는다", async () => {
    const world = await makeWorld({ prewarm: true });
    const first = await openTab(world);
    const spare = await spareBooted(world, 2);
    expect(world.specs[1]).toMatchObject({ agent: "claude", cwd: join(world.workspace, "alpha") });
    expect(live(world).sessions.map((session) => session.id)).toEqual([first.id]);
    const topicsBefore = world.server.published.filter((entry) => entry.topic.startsWith("session:") && entry.topic !== sessionTopic(first.id)).length;
    expect(topicsBefore).toBe(0);

    const { id } = await world.server.call<{ id: string }>("sessions.open", { directory: join(world.workspace, "alpha") });
    await booted(world, id);
    expect(world.engine.session(id)!.controller.sessionID).toBe(spare.sessionID);
    expect(live(world).sessions.map((session) => session.id)).toEqual([first.id, id]);
    expect(live(world).focusedSessionID).toBe(id);
    expect(head(world, id)).toBeDefined();
    await world.server.call("session.submit", { id, text: "예비에서 시작", images: [] });
    await turnsDone(world, id, spare);
    expect(texts(spare)).toEqual(["예비에서 시작"]);
    await spareBooted(world, 3);
  });

  test("다른 폴더의 새 세션은 예비를 쓰지 않는다 — 설정을 끄면 예비를 띄우지 않고 있던 예비도 쓰지 않는다", async () => {
    const world = await makeWorld({ prewarm: true });
    await openTab(world);
    const spare = await spareBooted(world, 2);
    const other = await world.server.call<{ id: string }>("sessions.open", { directory: join(world.workspace, "soguem") });
    await booted(world, other.id);
    expect(world.engine.session(other.id)!.controller.sessionID).not.toBe(spare.sessionID);
    await spareBooted(world, 4);
    await until(() => !spare.isRunning);
    expect(spare.discards).toEqual([true]);

    await world.host.saveSettings({ ...world.host.settings, sessionPrewarm: false });
    const off = await world.server.call<{ id: string }>("sessions.open", { directory: join(world.workspace, "soguem") });
    await booted(world, off.id);
    expect(world.engine.session(off.id)!.controller.sessionID).not.toBe(world.agents[3]!.sessionID);
    await settle(60);
    expect(world.agents).toHaveLength(5);
  });

  test("꺼질 때 쓰지 않은 예비도 버린다고 알린 뒤 내린다", async () => {
    const world = await makeWorld({ prewarm: true });
    await openTab(world);
    const spare = await spareBooted(world, 2);
    await world.host.shutdown();
    expect(spare.discards).toEqual([true]);
    expect(spare.isRunning).toBe(false);
  });
});

describe("세션 탭 — 다른 에이전트에게 맡기기", () => {
  const workersOf = (world: World): SessionWorkers => (world.module as unknown as { workers: SessionWorkers }).workers;
  const sessionServer = (world: World, index: number) => world.specs[index]!.mcpServers.find((server) => server.name === "session");
  const toolNames = async (world: World, index: number): Promise<string[]> => {
    const { body } = await mcpRequest(sessionServer(world, index)!, { jsonrpc: "2.0", id: 1, method: "tools/list" });
    return (body as { result: { tools: { name: string }[] } }).result.tools.map((tool) => tool.name);
  };
  const answers = (answer: string | ((text: string) => string)): PromptScript => async (fake, { sessionID, text }) => {
    fake.say(sessionID, typeof answer === "string" ? answer : answer(text));
    await working();
  };
  const answersHeld = (answer: string): { script: PromptScript; release: (stop?: string) => void } => {
    const held = heldTurns();
    return {
      script: (fake, input) => {
        fake.say(input.sessionID, answer);
        return held.script(fake, input);
      },
      release: held.release,
    };
  };
  const row = (world: World, id: string) => live(world).sessions.find((session) => session.id === id);

  test("맡긴 일은 고른 에이전트의 일꾼 탭에서 돌고 그 답이 맡긴 세션에 새 턴으로 돌아온다", async () => {
    const world = await makeWorld();
    let reply: { text: string; isError: boolean } | undefined;
    const parent = await openTab(world, "alpha", {
      script: async (fake, { sessionID, text }) => {
        if (!text.startsWith("agy 에게")) return;
        fake.update(sessionID, { sessionUpdate: "tool_call", toolCallId: "d1", name: "mcp__session__delegate", status: "pending", rawInput: {} });
        reply = await callHttpTool(sessionServer(world, 0), "delegate", { title: "검토", prompt: "src/a.ts 를 검토해 주십시오.", agent: "agy" });
      },
    });
    world.engine.session(parent.id)!.customTitle = "조율";
    const held = answersHeld("문제 없습니다.");
    world.plans.push({ script: held.script });
    await world.server.call("session.submit", { id: parent.id, text: "agy 에게 검토를 맡겨 줘", images: [] });
    await until(() => reply !== undefined);
    expect(reply!.isError).toBe(false);
    const workerID = delegatedWorkerID(reply!.text)!;
    const worker = world.engine.session(workerID)!;
    expect(worker.agent).toBe("agy");
    expect(worker.workerOf).toBe(parent.id);
    expect(world.specs.at(-1)).toMatchObject({ agent: "agy", cwd: join(world.workspace, "alpha") });
    expect(live(world).focusedSessionID).toBe(parent.id);
    const workerAgent = world.agents.at(-1)!;
    await until(() => workerAgent.prompts.length === 1);
    expect(texts(workerAgent)[0]).toContain(`("조율", id ${parent.id})`);
    expect(texts(workerAgent)[0]).toEndWith("\n\nsrc/a.ts 를 검토해 주십시오.");
    await synced(world, workerID);
    const task = worker.model.items.find((item) => item.content.kind === "user")!;
    expect(task.content).toEqual({ kind: "user", text: "↪ 조율 에서 맡긴 일: src/a.ts 를 검토해 주십시오." });
    expect(worker.controller.isAppTurn(task.id)).toBe(true);
    expect(head(world, workerID)?.title).toBe("검토");
    await turnsDone(world, parent.id, parent.agent);
    await until(() => row(world, parent.id)?.backgroundRunning === 1);
    expect(row(world, workerID)).toMatchObject({ parentID: parent.id, agent: "agy" });
    held.release();
    await until(() => parent.agent.prompts.length === 2);
    expect(texts(parent.agent)[1]).toBe(`Result from worker session "검토" (id ${workerID}, agent agy) — finished:\n\n문제 없습니다.`);
    await turnsDone(world, parent.id, parent.agent, 2);
    const shown = world.engine.session(parent.id)!.model.items.filter((item) => item.content.kind === "user").at(-1)!;
    expect(shown.content).toEqual({ kind: "user", text: "↩ 검토 결과: 문제 없습니다." });
    expect(world.engine.session(parent.id)!.controller.isAppTurn(shown.id)).toBe(true);
    await until(() => row(world, parent.id)?.backgroundRunning === undefined);
    expect(workerPromptDisplay(texts(parent.agent)[1]!)).toBe("↩ 검토 결과: 문제 없습니다.");
    expect(workerPromptDisplay(texts(workerAgent)[0]!)).toBe("↪ 조율 에서 맡긴 일: src/a.ts 를 검토해 주십시오.");
  });

  test("일을 맡긴 세션이 다른 에이전트의 모델로 갈아타도 일꾼의 끝은 갈아탄 세션에 돌아온다 — 넘겨받은 앞 대화와 함께", async () => {
    const world = await makeWorld();
    const parent = await talk(world, "sid-boss", "일을 나눠서 하자");
    const held = answersHeld("검토를 마쳤습니다.");
    world.plans.push({ script: held.script });
    const started = await workersOf(world).delegate(parent.id, { title: "검토", prompt: "src/a.ts 를 검토해 주십시오.", agent: "claude" });
    expect(started.ok).toBe(true);
    const workerID = delegatedWorkerID(started.text)!;
    const worker = world.engine.session(workerID)!;
    await until(() => world.agents[1]!.prompts.length === 1);
    const next = await switchToAgy(world, parent.id, { others: 1 });
    expect(worker.workerOf).toBe(next);
    expect(workersOf(world).outstanding(world.engine.session(next)!)).toBe(1);
    held.release();
    const boss = world.agents[2]!;
    await until(() => boss.prompts.length === 1);
    expect(boss.prompts[0]!.text).toStartWith("<previous-conversation>");
    expect(boss.prompts[0]!.text).toContain("## User\n\n일을 나눠서 하자");
    expect(boss.prompts[0]!.text).toEndWith(`Result from worker session "검토" (id ${workerID}, agent claude) — finished:\n\n검토를 마쳤습니다.`);
    await turnsDone(world, next, boss);
    expect(shownUsers(await items(world, next))).toEqual([["일을 나눠서 하자", true], ["↩ 검토 결과: 검토를 마쳤습니다.", false]]);
  });

  test("agy 세션도 같은 길로 Claude 에게 맡긴다 — 에이전트를 고르지 않으면 제 에이전트다", async () => {
    const world = await makeWorld();
    const { id } = await openAgyTab(world);
    world.plans.push({ script: answers("구현했습니다.") }, { script: answers("저도 했습니다.") });
    const toClaude = await workersOf(world).delegate(id, { title: "구현", prompt: "함수를 구현해 주십시오.", agent: "claude" });
    expect(toClaude.ok).toBe(true);
    expect(world.engine.session(delegatedWorkerID(toClaude.text)!)!.agent).toBe("claude");
    const same = await workersOf(world).delegate(id, { title: "둘째", prompt: "같은 일을 해 주십시오." });
    expect(world.engine.session(delegatedWorkerID(same.text)!)!.agent).toBe("agy");
    await until(() => world.agents[0]!.prompts.length === 2);
    expect(texts(world.agents[0]!).map((text) => text.split("\n\n")[1]).sort()).toEqual(["구현했습니다.", "저도 했습니다."]);
    const peers = peerSessions(world.engine, world.host.clients, workersOf(world));
    expect(peers.list(id, 20).map((line) => line.split("\t").slice(2).filter((_part, index) => index !== 1))).toEqual([
      ["claude", "idle", "your worker"], ["agy", "idle", "your worker"],
    ]);
  });

  test("일꾼은 다시 맡기지 못하고 한 세션이 돌리는 일꾼 수에는 한도가 있다", async () => {
    const world = await makeWorld();
    const parent = await openTab(world);
    await world.host.saveSettings({ ...world.host.settings, sessionWorkerLimit: 1 });
    const held = answersHeld("하는 중");
    world.plans.push({ script: held.script });
    const first = await workersOf(world).delegate(parent.id, { title: "하나", prompt: "일 하나", agent: "agy" });
    const workerID = delegatedWorkerID(first.text)!;
    await booted(world, workerID);
    expect(await toolNames(world, 0)).toEqual(expect.arrayContaining(["delegate", "stop_worker", "consult", "send_message"]));
    const workerTools = await toolNames(world, 1);
    expect(workerTools).toContain("consult");
    expect(workerTools).not.toContain("delegate");
    expect(workerTools).not.toContain("stop_worker");
    expect(world.specs[0]!.systemPromptAppend).toContain("mcp__session__delegate");
    expect(world.specs[1]!.systemPromptAppend).toContain("Task from another session");
    expect(world.specs[1]!.systemPromptAppend).not.toContain("mcp__session__delegate");
    expect(await workersOf(world).delegate(workerID, { title: "되맡기기", prompt: "다시 맡긴다" })).toMatchObject({ ok: false, text: expect.stringContaining("cannot delegate further") });
    const before = world.agents.length;
    expect(await workersOf(world).delegate(parent.id, { title: "둘", prompt: "일 둘" })).toMatchObject({ ok: false, text: expect.stringContaining("limit") });
    expect(world.agents.length).toBe(before);
    held.release();
    await until(() => parent.agent.prompts.length === 1);
    world.plans.push({ script: answers("둘째 끝") });
    expect((await workersOf(world).delegate(parent.id, { title: "둘", prompt: "일 둘" })).ok).toBe(true);
  });

  test("다시 건 말의 끝도 돌려주고, 사람이 일꾼 탭에서 직접 건 턴의 끝은 돌려주지 않는다", async () => {
    const world = await makeWorld();
    const parent = await openTab(world);
    world.plans.push({ script: answers((text) => (text.includes("다시") ? "둘째 답" : text.includes("사람") ? "사람에게 한 답" : "첫 답")) });
    const workerID = delegatedWorkerID((await workersOf(world).delegate(parent.id, { title: "조사", prompt: "조사해 주십시오." })).text)!;
    await until(() => parent.agent.prompts.length === 1);
    expect(texts(parent.agent)[0]).toEndWith("finished:\n\n첫 답");
    await turnsDone(world, parent.id, parent.agent);
    const workerAgent = world.agents[1]!;
    await world.server.call("session.submit", { id: workerID, text: "사람이 묻는다", images: [] });
    await turnsDone(world, workerID, workerAgent, 2);
    await settle();
    expect(parent.agent.prompts).toHaveLength(1);
    const peers = peerSessions(world.engine, world.host.clients, workersOf(world));
    expect(peers.send(parent.id, workerID, "다시 봐 주십시오").ok).toBe(true);
    await until(() => row(world, parent.id)?.backgroundRunning === 1 || parent.agent.prompts.length === 2);
    await until(() => parent.agent.prompts.length === 2);
    expect(texts(parent.agent)[1]).toEndWith("finished:\n\n둘째 답");
  });

  test("멈춘 일꾼의 끝은 돌려주지 않는다 — 제 일꾼만 멈춘다", async () => {
    const world = await makeWorld();
    const parent = await openTab(world);
    const other = await openTab(world, "soguem");
    const held = answersHeld("하다 만 답");
    world.plans.push({ script: held.script });
    const workerID = delegatedWorkerID((await workersOf(world).delegate(parent.id, { title: "긴 일", prompt: "오래 걸리는 일" })).text)!;
    const workerAgent = world.agents.at(-1)!;
    await until(() => workerAgent.prompts.length === 1);
    expect(workersOf(world).stop(other.id, workerID)).toMatchObject({ ok: false });
    expect(workersOf(world).stop(parent.id, workerID)).toEqual({ ok: true, text: "Stopped. The worker session stays open for the user." });
    await until(() => workerAgent.cancelled === 1);
    await turnsDone(world, workerID, workerAgent);
    await settle();
    expect(parent.agent.prompts).toHaveLength(0);
    expect(world.engine.session(workerID)!.isRunning).toBe(true);
    expect(row(world, parent.id)?.backgroundRunning).toBeUndefined();
  });

  test("맡긴 세션이 닫혔으면 돌려줄 곳이 없다 — 일꾼은 여느 세션으로 남는다. 내려간 일꾼은 그 끝을 알린다", async () => {
    const world = await makeWorld();
    const parent = await openTab(world);
    const held = answersHeld("답");
    world.plans.push({ script: held.script });
    const orphan = delegatedWorkerID((await workersOf(world).delegate(parent.id, { title: "남는 일", prompt: "일" })).text)!;
    await until(() => world.agents[1]!.prompts.length === 1);
    await world.server.call("sessions.close", { id: parent.id });
    held.release();
    await turnsDone(world, orphan, world.agents[1]!);
    await settle();
    expect(world.engine.session(orphan)!.isRunning).toBe(true);

    const second = await openTab(world, "soguem");
    const stuck = heldTurns();
    world.plans.push({ script: stuck.script });
    const dying = delegatedWorkerID((await workersOf(world).delegate(second.id, { title: "죽는 일", prompt: "일" })).text)!;
    const dyingAgent = world.agents.at(-1)!;
    await until(() => dyingAgent.prompts.length === 1);
    await world.server.call("sessions.close", { id: dying });
    await until(() => second.agent.prompts.length === 1);
    expect(texts(second.agent)[0]).toContain(`(id ${dying}, agent claude) — ended:`);
  });

  test("맡긴 일의 끝을 기다리는 세션은 세션 상한이 내리지 않는다", async () => {
    const world = await makeWorld({ sessionCap: 2 });
    const parent = await openTab(world);
    const held = answersHeld("답");
    world.plans.push({ script: held.script });
    await workersOf(world).delegate(parent.id, { title: "일", prompt: "일" });
    await until(() => world.agents[1]!.prompts.length === 1);
    await openTab(world, "soguem");
    await settle(60);
    expect(world.engine.session(parent.id)!.isRunning).toBe(true);
    held.release();
    await until(() => parent.agent.prompts.length === 1);
  });

  test("일꾼은 맡긴 세션의 권한 모드로 뜬다 — 계획 모드의 세션이 맡기면 기본 모드다", async () => {
    const world = await makeWorld();
    const parent = await openTab(world);
    await world.server.call("session.setPermissionMode", { id: parent.id, value: "acceptEdits" });
    await until(() => head(world, parent.id)?.status.permissionMode === "acceptEdits");
    world.engine.permissionModes.remember(`${join(world.workspace, "alpha")}\nagy`, "bypassPermissions");
    world.plans.push({ script: answers("끝") });
    const edits = delegatedWorkerID((await workersOf(world).delegate(parent.id, { title: "편집", prompt: "일", agent: "agy" })).text)!;
    await booted(world, edits);
    expect(world.agents[1]!.configChanges).toContainEqual({ configId: "mode", value: "acceptEdits" });
    expect(world.specs[1]!.skipPermissions).toBeUndefined();
    await until(() => parent.agent.prompts.length === 1);
    await turnsDone(world, parent.id, parent.agent);

    await world.server.call("session.setPermissionMode", { id: parent.id, value: "plan" });
    await until(() => head(world, parent.id)?.status.permissionMode === "plan");
    world.plans.push({ script: answers("끝") });
    const planned = delegatedWorkerID((await workersOf(world).delegate(parent.id, { title: "계획", prompt: "일" })).text)!;
    await booted(world, planned);
    expect(world.agents[2]!.configChanges.filter((change) => change.configId === "mode")).toEqual([]);
    expect(head(world, planned)?.status.permissionMode).toBe("default");
  });

  test("앱이 닫혀 있으면 일꾼의 첫 턴과 돌려줄 결과를 앱이 붙을 때까지 미룬다", async () => {
    const world = await makeWorld({ unattended: true });
    const parent = await openTab(world);
    world.plans.push({ script: answers("답") });
    const started = await workersOf(world).delegate(parent.id, { title: "일", prompt: "일" });
    expect(started.ok).toBe(true);
    expect(started.text).toContain("Queued");
    await booted(world, delegatedWorkerID(started.text)!);
    await settle();
    expect(world.agents[1]!.prompts).toHaveLength(0);
    world.host.clients.attach({ pid: 2, spawnHelper: () => { throw new Error("헬퍼 없음"); } });
    await until(() => world.agents[1]!.prompts.length === 1);
    await until(() => parent.agent.prompts.length === 1);
  });

  test("세션 간 메시지를 받지 않는 폴더에는 일꾼을 띄우지 않고, 레포가 아닌 폴더에서는 worktree 일꾼을 띄우지 않는다", async () => {
    const world = await makeWorld();
    const parent = await openTab(world);
    const before = world.agents.length;
    expect(await workersOf(world).delegate(parent.id, { title: "격리", prompt: "일", isolation: "worktree" }))
      .toMatchObject({ ok: false, text: expect.stringContaining("git 저장소가 아니라") });
    mkdirSync(join(world.workspace, "alpha", ".claude"), { recursive: true });
    writeFileSync(join(world.workspace, "alpha", ".claude", "settings.json"), JSON.stringify({ crossSessionInbound: "refuse" }));
    expect(await workersOf(world).delegate(parent.id, { title: "거절", prompt: "일" }))
      .toMatchObject({ ok: false, text: expect.stringContaining("crossSessionInbound") });
    expect(world.agents.length).toBe(before);
    expect(row(world, parent.id)?.backgroundRunning).toBeUndefined();
  });

  test("목록은 일꾼을 맡긴 세션 아래에 세우고 앱을 다시 켜도 그 관계가 남는다 — 이어 연 일꾼은 일꾼으로 뜨고 다시 건 말의 끝을 돌려준다", async () => {
    const first = await makeWorld();
    const parent = await talk(first, "sid-parent", "조율하자");
    const held = answersHeld("답");
    first.plans.push({ init: { sessionID: "sid-worker" }, script: held.script });
    const workerID = delegatedWorkerID((await workersOf(first).delegate(parent.id, { title: "일꾼", prompt: "일", agent: "agy" })).text)!;
    await until(() => first.agents[1]!.prompts.length === 1);
    await synced(first, workerID);
    const rows = (world: World) => world.server.last<SessionListState>(SESSIONS_LIST_TOPIC)!.groups[0]?.rows ?? [];
    await until(() => rows(first).length === 2 && rows(first)[0]!.statusLabel === "맡긴 일 1개 진행 중");
    expect(rows(first).map((row) => [row.key, row.parentKey, row.indicator, row.meta])).toEqual([
      [`live:${parent.id}`, undefined, "working", undefined],
      [`live:${workerID}`, `live:${parent.id}`, "working", "Antigravity"],
    ]);
    held.release();
    await until(() => parent.agent.prompts.length === 2);
    await turnsDone(first, parent.id, parent.agent, 2);
    await until(() => rows(first)[0]!.indicator === "none");

    const second = await makeWorld({ store: first.store });
    expect(rows(second).map((row) => [row.key, row.parentKey])).toEqual([["past:sid-parent", undefined], ["past:sid-worker", "past:sid-parent"]]);
    second.plans.push({ init: { sessionID: "sid-worker" }, script: answers("다시 한 답") });
    const worker = await second.server.call<{ id: string }>("sessions.resumePast", { sessionID: "sid-worker", cwd: join(second.workspace, "alpha") });
    await booted(second, worker.id);
    expect(second.engine.session(worker.id)!.agent).toBe("agy");
    expect(second.engine.session(worker.id)!.workerOf).toBe("sid-parent");
    expect(await toolNames(second, 0)).not.toContain("delegate");
    expect(rows(second).map((row) => [row.key, row.parentKey])).toEqual([["past:sid-parent", undefined], [`live:${worker.id}`, "past:sid-parent"]]);
    second.plans.push({ init: { sessionID: "sid-parent" } });
    const resumed = await second.server.call<{ id: string }>("sessions.resumePast", { sessionID: "sid-parent", cwd: join(second.workspace, "alpha") });
    await booted(second, resumed.id);
    expect(rows(second).map((row) => [row.key, row.parentKey])).toEqual([[`live:${resumed.id}`, undefined], [`live:${worker.id}`, `live:${resumed.id}`]]);
    const peers = peerSessions(second.engine, second.host.clients, workersOf(second));
    expect(peers.send(resumed.id, worker.id, "다시 봐 주십시오").ok).toBe(true);
    await until(() => second.agents[1]!.prompts.length === 1);
    expect(texts(second.agents[1]!)[0]).toEndWith("finished:\n\n다시 한 답");
  });

  test("세션 도구의 절차 스킬 팩은 세션 탭 모듈이 싣는다 — 일꾼에게도 싣고, 레포에 없으면 싣지 않는다", async () => {
    const bare = await makeWorld();
    await openTab(bare);
    expect(bare.specs[0]!.packs).toEqual([]);

    const workspace = mkdtempSync(join(tmpdir(), "sessions-pack-"));
    roots.push(workspace);
    const pack = join(workspace, "soguem", "server", "packs", "soguem-sessions");
    mkdirSync(pack, { recursive: true });
    const world = await makeWorld({ workspace });
    const parent = await openTab(world);
    world.plans.push({ script: answers("끝") });
    await workersOf(world).delegate(parent.id, { title: "일", prompt: "일", agent: "agy" });
    expect(world.specs.map((spec) => spec.packs)).toEqual([[pack], [pack]]);
    await world.host.saveSettings({ ...world.host.settings, packsOff: ["soguem-sessions"] });
    await openTab(world, "soguem");
    expect(world.specs.at(-1)!.packs).toEqual([]);
  });

  test("일꾼의 턴이 끝난 꼴 — 답·멈춤·오류를 마지막 사람 줄 뒤의 본 대화에서 읽는다", () => {
    const item = (content: ConversationItem["content"], extra: Partial<ConversationItem> = {}): ConversationItem =>
      newConversationItem({ id: crypto.randomUUID(), content, ...extra });
    const user = item({ kind: "user", text: "일" });
    expect(workerTurnResult([
      item({ kind: "assistant", text: "지난 답", isStreaming: false }), user,
      item({ kind: "assistant", text: "하위 에이전트의 글", isStreaming: false }, { parentToolUseID: "t1" }),
      item({ kind: "assistant", text: "첫 문단", isStreaming: false }), item({ kind: "assistant", text: "둘째 문단", isStreaming: false }),
    ])).toEqual({ outcome: "finished", text: "첫 문단\n\n둘째 문단" });
    expect(workerTurnResult([user, item({ kind: "assistant", text: "하다 만 답", isStreaming: false }), item({ kind: "notice", notice: { kind: "interrupted", text: "중단했습니다." } })]))
      .toEqual({ outcome: "stopped", text: "하다 만 답" });
    expect(workerTurnResult([user, item({ kind: "notice", notice: { kind: "error", text: "한도 초과" } })]))
      .toEqual({ outcome: "failed", text: "[Error] 한도 초과" });
  });

  test("묻기 — 세션을 띄우지 않고 도구 없는 런 한 번으로 다른 에이전트의 답을 그 호출의 결과로 받는다", async () => {
    const world = await makeWorld();
    let reply: { text: string; isError: boolean } | undefined;
    const asker = await openTab(world, "alpha", {
      script: async (fake, { sessionID }) => {
        fake.update(sessionID, { sessionUpdate: "tool_call", toolCallId: "c1", name: "mcp__session__consult", status: "pending", rawInput: {} });
        reply = await callHttpTool(sessionServer(world, 0), "consult", { prompt: "이 설계가 맞습니까?", agent: "agy" });
      },
    });
    world.plans.push({ script: answers("대체로 맞습니다.") });
    await world.server.call("session.submit", { id: asker.id, text: "agy 에게 물어봐 줘", images: [] });
    await until(() => reply !== undefined);
    expect(reply).toEqual({ text: "Answer from Antigravity:\n\n대체로 맞습니다.", isError: false });
    expect(world.specs.at(-1)).toMatchObject({ agent: "agy", noBuiltinTools: true, packs: [] });
    expect(world.specs.at(-1)!.cwd).not.toBe(join(world.workspace, "alpha"));
    expect(world.specs.at(-1)!.systemPromptAppend).toContain("You have no tools");
    expect(texts(world.agents.at(-1)!)).toEqual(["이 설계가 맞습니까?"]);
    expect(live(world).sessions.map((session) => session.id)).toEqual([asker.id]);
    world.plans.push({});
    expect(await workersOf(world).consult(asker.id, { prompt: "다시 묻는다" }, undefined)).toEqual({ ok: false, text: "Claude ended without a text answer." });
  });
});

describe("세션 탭 — 다른 모듈이 자리를 정해 여는 세션", () => {
  test("openPlace 는 그 폴더에 새 세션을 열어 첫 말을 보내고, 보던 탭은 그대로 둔다. 다시 부르면 도는 세션을 돌려준다", async () => {
    const world = await makeWorld();
    const front = await openTab(world);
    const place = join(world.workspace, "study");
    mkdirSync(place, { recursive: true });

    const opened = await world.module.openPlace({ directory: place, initialPrompt: "경로 짜기를 시작하자", display: "시작합니다", title: "선형대수" });
    await booted(world, opened.id);
    const agent = world.agents.at(-1)!;
    await turnsDone(world, opened.id, agent);
    expect(opened.id).not.toBe(front.id);
    expect(texts(agent)).toEqual(["경로 짜기를 시작하자"]);
    expect(world.engine.session(opened.id)!.cwd).toBe(place);
    expect(head(world, opened.id)!.title).toBe("선형대수");
    expect(live(world).focusedSessionID).toBe(front.id);
    expect(live(world).sessions.map((session) => session.id)).toEqual([front.id, opened.id]);

    expect((await world.module.openPlace({ directory: place, initialPrompt: "다시" })).id).toBe(opened.id);
    expect(texts(agent)).toEqual(["경로 짜기를 시작하자"]);
    expect(world.agents).toHaveLength(2);
    await expect(world.module.openPlace({ directory: join(world.root, "없는-폴더") })).rejects.toThrow("시작할 폴더를 찾지 못했습니다.");
  });

  test("reservePlaces 로 맡아 둔 폴더 아래의 세션은 사이드바 목록에 나오지 않는다", async () => {
    const world = await makeWorld();
    const front = await openTab(world);
    const reserved = join(world.workspace, "places");
    const place = join(reserved, "study");
    mkdirSync(place, { recursive: true });
    const opened = await world.module.openPlace({ directory: place, title: "튜터" });
    await booted(world, opened.id);
    const keys = (): string[] => world.server.last<SessionListState>(SESSIONS_LIST_TOPIC)!.groups.flatMap((group) => group.rows.map((row) => row.key)).sort();
    expect(keys()).toEqual([`live:${opened.id}`, `live:${front.id}`].sort());

    world.module.reservePlaces(reserved);
    expect(keys()).toEqual([`live:${front.id}`]);
    expect(live(world).sessions.map((session) => session.id)).toEqual([front.id, opened.id]);
  });

  test("맡아 둔 폴더의 세션은 고른 모델만 받고 기억한 모델·노력도를 물려받지 않으며, 거기서 바꾼 설정은 다른 세션으로 번지지 않는다", async () => {
    const world = await makeWorld();
    const front = await openTab(world);
    await world.server.call("session.submit", { id: front.id, text: "/model haiku", images: [] });
    await world.server.call("session.submit", { id: front.id, text: "/effort high", images: [] });
    await until(() => head(world, front.id)?.status.effort === "high" && head(world, front.id)?.status.model === "haiku");
    const reserved = join(world.workspace, "places");
    const plain = join(reserved, "plain");
    const picked = join(reserved, "picked");
    mkdirSync(plain, { recursive: true });
    mkdirSync(picked, { recursive: true });
    world.module.reservePlaces(reserved);

    const first = await world.module.openPlace({ directory: plain });
    await booted(world, first.id);
    const firstAgent = world.agents.at(-1)!;
    expect(firstAgent.configChanges).toEqual([]);
    expect(head(world, first.id)!.status).toMatchObject({ model: "sonnet", effort: "medium" });

    const second = await world.module.openPlace({ directory: picked, model: "claude:haiku" });
    await booted(world, second.id);
    const secondAgent = world.agents.at(-1)!;
    await until(() => secondAgent.configChanges.length === 1);
    expect(secondAgent.configChanges).toEqual([{ configId: "model", value: "haiku" }]);

    await world.server.call("session.submit", { id: first.id, text: "/effort low", images: [] });
    await until(() => head(world, first.id)?.status.effort === "low");
    const next = await openTab(world, "soguem");
    expect(next.agent.configChanges).toEqual([{ configId: "model", value: "haiku" }, { configId: "effort", value: "high" }]);

    await world.module.closePlace(plain);
    expect(live(world).sessions.map((session) => session.id)).toEqual([front.id, second.id, next.id]);
  });
});
