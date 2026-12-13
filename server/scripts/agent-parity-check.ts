import { chmodSync, existsSync, mkdirSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import {
  createAgents, createToolServer, GateHooks, HeadlessRunner, McpHttpEndpoints, MCP_PATH, probeAgentOptions, probePlanUsage, SessionClaims, tool, toolText,
  wireSession,
  type AgentDefinition, type AgentSessionSpec, type SessionListener, type SessionOpen,
} from "@parkjin/agent-drivers";
import { z } from "zod";
import { AGENT_KINDS, optionOf, SESSION_MODE, isAgentKind, type AgentKind, type PermissionDecision, type PermissionRequest } from "../../shared/session/agent-protocol.ts";
import type { ConversationItem } from "../../shared/session/conversation-model.ts";
import { lastPathComponent } from "../../shared/strings.ts";
import { ToolPresentation } from "../../shared/session/tool-presentation.ts";
import { SESSION_GATE_ENV } from "../../tools/src/app/protocol.ts";
import { LiveSessionController } from "../core/session/live-session-controller.ts";
import { SESSION_FEATURES } from "../core/session/features.ts";
import { gateCommandFor } from "../core/engine/agents.ts";

const [folder, ...flags] = process.argv.slice(2);
if (folder === undefined) {
  console.error("사용법: agent-parity-check.ts <빈 폴더> [--only <claude|agy>] [--part <basic|wired>]");
  process.exit(2);
}
const flag = (name: string): string | undefined => {
  const at = flags.indexOf(name);
  return at === -1 ? undefined : flags[at + 1];
};
const ONLY = flag("--only");
const PART = flag("--part");
mkdirSync(folder, { recursive: true });
const root = realpathSync(folder);
const home = process.env.HOME ?? homedir();
const env = Object.fromEntries(Object.entries(process.env).filter(([key, value]) => value !== undefined && !key.startsWith("CLAUDE") && !key.startsWith("SOGUEM_"))) as Record<string, string>;
const MODELS: Record<AgentKind, string> = {
  claude: process.env.AGENT_PARITY_CLAUDE_MODEL ?? "haiku",
  agy: process.env.AGENT_PARITY_AGY_MODEL ?? "gemini-3.8-flash",
  local: process.env.AGENT_PARITY_LOCAL_MODEL ?? "",
};
const NEUTRAL_MODES = [SESSION_MODE.default, SESSION_MODE.acceptEdits, SESSION_MODE.plan, SESSION_MODE.bypass];

const http = Bun.serve({
  hostname: "127.0.0.1", port: 0,
  async fetch(request) {
    const url = new URL(request.url);
    if (url.pathname.startsWith(MCP_PATH)) return McpHttpEndpoints.shared.handle(request);
    const [, route, agent, key] = url.pathname.split("/");
    if (route !== "gate" || !isAgentKind(agent)) return new Response("", { status: 404 });
    const output = GateHooks.shared.answer(key ?? "", agent, await request.json().catch(() => undefined));
    return new Response(output === null ? "" : `${JSON.stringify(output ?? {})}\n`);
  },
});
McpHttpEndpoints.shared.configure(() => `http://127.0.0.1:${http.port}`);
const bin = join(root, ".parity-bin");
mkdirSync(bin, { recursive: true });
const cliShim = join(bin, "soguem");
writeFileSync(cliShim, [
  "#!/bin/sh",
  "# 관문 훅의 대역 — `soguem session hook pre-tool-use --agent <에이전트>` 만 받아 이 확인의 프로세스에 묻는다",
  "agent=claude",
  'while [ $# -gt 0 ]; do [ "$1" = "--agent" ] && agent="$2"; shift; done',
  `exec curl -s --max-time 20 -X POST -H 'content-type: application/json' --data-binary @- "http://127.0.0.1:${http.port}/gate/$agent/$${SESSION_GATE_ENV}"`,
  "",
].join("\n"));
chmodSync(cliShim, 0o755);

const sleep = (ms: number): Promise<void> => new Promise((resolve) => setTimeout(resolve, ms));

async function until(what: string, check: () => boolean, timeoutMs = 180_000): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (!check()) {
    if (Date.now() > deadline) throw new Error(`기다리다 시한을 넘겼습니다 — ${what}`);
    await sleep(50);
  }
}

const mainItems = (items: readonly ConversationItem[]): ConversationItem[] => items.filter((item) => item.parentToolUseID === undefined && item.content.kind !== "notice");

function shown(items: readonly ConversationItem[]): string[] {
  return mainItems(items).flatMap((item): string[] => {
    const content = item.content;
    if (content.kind === "tool") return [`tool:${content.call.kind}:${ToolPresentation.command(content.call.input, content.call.facts) ?? ""}:${content.call.state}`];
    return content.kind === "thinking" ? [] : [content.kind];
  });
}

interface Trace {
  same: Record<string, unknown>;
  noted: Record<string, unknown>;
}

function drive(kind: AgentKind, controller: LiveSessionController) {
  const counters = { ended: 0, failed: 0, updates: 0, asked: 0, stops: [] as string[] };
  const failures: string[] = [];
  let decide: (request: PermissionRequest) => PermissionDecision | undefined = () => undefined;
  const answered = new Set<string>();
  controller.setObservers((pending) => {
    for (const item of pending) {
      if (answered.has(item.requestID)) continue;
      answered.add(item.requestID);
      if (item.kind === "elicitation") {
        controller.answer(item.requestID, { action: "decline" });
        continue;
      }
      if (item.kind !== "permission") continue;
      counters.asked += 1;
      const allow = optionOf(item.request.options, "allow");
      controller.respond(item.requestID, decide(item.request) ?? (allow === undefined ? { kind: "cancelled" } : { kind: "selected", optionId: allow.optionId }));
    }
  }, undefined);
  const recording: SessionListener = (event) => {
    if (event.kind === "update") counters.updates += 1;
    else if (event.kind === "turnEnded") {
      counters.ended += 1;
      counters.stops.push(event.stopReason);
    } else if (event.kind === "turnFailed") {
      counters.failed += 1;
      failures.push(event.message);
    } else if (event.kind === "failed") failures.push(event.message);
  };
  controller.session.listen(recording);
  const closed = () => counters.ended + counters.failed;
  return {
    counters,
    decideWith(next: typeof decide) { decide = next; },
    async turns(count: number, send: () => void | Promise<void>): Promise<void> {
      const before = closed();
      const failedBefore = failures.length;
      await send();
      await until(`${kind} 의 턴`, () => closed() >= before + count || failures.length > failedBefore);
      if (failures.length > failedBefore) throw new Error(`${kind}: ${failures.slice(failedBefore).join(" / ")}`);
      await until(`${kind} 의 턴이 닫히기`, () => !controller.snapshot.status.isTurnActive);
    },
    async ready(): Promise<void> {
      await until(`${kind} 의 세션`, () => {
        if (failures.length > 0) throw new Error(`${kind}: ${failures.join(" / ")}`);
        const { status } = controller.snapshot;
        return controller.snapshot.replaying !== true && status.sessionID !== undefined && status.isStarting !== true;
      });
    },
    async settled(quietMs = 1_500): Promise<void> {
      let seen = "";
      let since = Date.now();
      await until(`${kind} 의 재생`, () => {
        const now = JSON.stringify(shown(controller.snapshot.items));
        if (now !== seen) {
          seen = now;
          since = Date.now();
        }
        return Date.now() - since > quietMs;
      });
    },
    lastAnswer(): string {
      const answers = mainItems(controller.snapshot.items).flatMap((item) => (item.content.kind === "assistant" ? [item.content.text] : []));
      return answers.at(-1)?.trim() ?? "";
    },
    answers(): string {
      return mainItems(controller.snapshot.items).flatMap((item) => (item.content.kind === "assistant" ? [item.content.text] : [])).join("\n");
    },
    async quiet(ms = 2_500): Promise<void> {
      let since = Date.now();
      await until(`${kind} 의 턴이 잦아들기`, () => {
        if (controller.snapshot.status.isTurnActive) since = Date.now();
        return Date.now() - since > ms;
      }).catch((error: unknown) => {
        if (process.env.AGENT_PARITY_DEBUG) {
          const { status, pending, background, queued } = controller.snapshot;
          console.error("  · 잦아들지 않음", JSON.stringify({
            active: status.isTurnActive, pending: pending.length, queued: queued.length, openPrompts: controller.session.openPrompts,
            background: background.map((task) => `${task.state}:${task.title.slice(0, 30)}`),
            tail: controller.snapshot.items.slice(-4).map((item) => (item.content.kind === "tool" ? `tool:${item.content.call.name}:${item.content.call.state}` : `${item.content.kind}:${"text" in item.content ? item.content.text.slice(0, 50) : ""}`)),
          }));
        }
        throw error;
      });
    },
  };
}

async function step(same: Record<string, unknown>, name: string, body: () => Promise<void>): Promise<void> {
  const started = Date.now();
  const before = JSON.stringify(same);
  try {
    await body();
  } catch (error) {
    same[name] = `오류 — ${error instanceof Error ? error.message : String(error)}`;
  }
  if (process.env.AGENT_PARITY_DEBUG) {
    const was = JSON.parse(before) as Record<string, unknown>;
    const changed = Object.fromEntries(Object.entries(same).filter(([key, value]) => JSON.stringify(was[key]) !== JSON.stringify(value)));
    console.error(`  · ${name} ${Math.round((Date.now() - started) / 1000)}초 ${JSON.stringify(changed).slice(0, 600)}`);
  }
}

function running(pattern: string): boolean {
  return Bun.spawnSync(["pgrep", "-f", pattern]).exitCode === 0;
}

async function advanced(kind: AgentKind, definition: AgentDefinition, base: AgentSessionSpec, same: Record<string, unknown>, noted: Record<string, unknown>): Promise<void> {
  const cwd = base.cwd;
  const key = `parity-wired-${kind}-${Date.now()}`;
  const env = { ...base.env, [SESSION_GATE_ENV]: key, SOGUEM_CLI_BIN: cliShim };
  let gateCalls = 0;
  const echoed: string[] = [];
  const wiring = wireSession({
    key, gateCommand: gateCommandFor(env),
    servers: [createToolServer({
      name: "parity",
      tools: [tool("echo", "Echo the given text back. Use when asked to call the parity echo tool.", { text: z.string() }, async ({ text }) => {
        echoed.push(text);
        return toolText(`echo:${text}`);
      })],
    })],
    gate: { judge: () => { gateCalls += 1; return undefined; } },
  });
  const spec: AgentSessionSpec = { ...base, env, ...wiring.spec };
  const open = (id: string, how?: SessionOpen): LiveSessionController => new LiveSessionController({
    id, claims: new SessionClaims(() => false),
    start: { agent: definition, spec, preferences: { model: MODELS[kind] }, ...(how !== undefined ? { open: how } : {}) },
    sessionServers: wiring.servers,
  });
  let controller = open(`parity-wired-${kind}`);
  wiring.bindAnnounced((name) => controller.announced(name));
  let session = drive(kind, controller);
  const tools = () => mainItems(controller.snapshot.items).flatMap((item) => (item.content.kind === "tool" ? [item.content.call] : []));
  const status = async (): Promise<string | undefined> => (await controller.mcpServers())?.find((server) => server.name === "parity")?.status;
  const echoPrompt = (text: string, done: string): string =>
    `Call the parity echo tool (an MCP tool named echo on the server named parity) once with the text ${text}. Then reply with exactly: ${done}. If the tool is unavailable or the call is refused, do not retry — reply with exactly: ECHO-REFUSED`;
  try {
    await step(same, "mcpTool", async () => {
      await session.turns(1, () => controller.start(echoPrompt("hi-parity", "ECHO-DONE")));
      const echo = tools().find((call) => call.name.includes("parity"));
      same.mcpTool = echo === undefined ? "호출이 없습니다" : { name: echo.name, state: echo.state, result: echo.result?.includes("echo:hi-parity") === true };
      same.mcpToolReachedApp = echoed.includes("hi-parity");
      noted.gateCalls = gateCalls;
    });

    await step(same, "mcpToggle", async () => {
      const listed = await status();
      same.mcpListed = listed !== undefined;
      noted.mcpStatus = listed;
      same.mcpReach = controller.mcpReach("disable", "parity");
      noted.mcpDisableReach = await controller.mcpAct("disable", "parity", { liveOnly: true });
      let off: string | undefined;
      for (let tries = 0; tries < 40 && off !== "disabled"; tries += 1) {
        off = await status();
        if (off !== "disabled") await sleep(250);
      }
      same.mcpDisabled = off === "disabled";
      await session.turns(1, () => controller.send(echoPrompt("while-off", "ECHO-DONE")));
      same.mcpOffKeepsToolAway = !echoed.includes("while-off");
      await controller.mcpAct("enable", "parity", { liveOnly: true });
      let on: string | undefined;
      for (let tries = 0; tries < 80; tries += 1) {
        on = await status();
        if (on !== undefined && on !== "disabled" && on !== "pending") break;
        await sleep(250);
      }
      same.mcpEnabledAgain = on !== undefined && on !== "disabled" && on !== "failed";
      noted.mcpStatusAfter = on;
      await session.turns(1, () => controller.send(echoPrompt("back-on", "ECHO-DONE")));
      same.mcpOnAgainReachesApp = echoed.includes("back-on");
    });
    await session.quiet();

    await step(same, "subagent", async () => {
      await session.turns(1, () => controller.send("Launch exactly one subagent with your subagent tool. Its whole task: run the shell command `echo SUB-1` once and report the output. Wait for it, then reply with exactly: SUB-DONE"));
      const launched = tools().find((call) => call.subagent !== undefined);
      if (launched === undefined) {
        same.subagent = "띄운 호출이 없습니다";
        return;
      }
      const inner = (): string[] => controller.snapshot.items.flatMap((item) => (
        item.parentToolUseID === launched.toolUseID && item.content.kind === "tool" ? [ToolPresentation.command(item.content.call.input, item.content.call.facts) ?? ""] : []
      ));
      await until(`${kind} 의 하위 대화`, () => inner().some((command) => command.includes("echo SUB-1")), 120_000).catch(() => undefined);
      if (!inner().some((command) => command.includes("echo SUB-1"))) await controller.subagentItems(launched.toolUseID);
      await until(`${kind} 의 하위 에이전트가 끝나기`, () => tools().find((call) => call.toolUseID === launched.toolUseID)?.state !== "running", 120_000).catch(() => undefined);
      same.subagent = {
        marked: true, state: tools().find((call) => call.toolUseID === launched.toolUseID)?.state,
        innerRanCommand: inner().some((command) => command.includes("echo SUB-1")),
      };
      noted.subagentType = launched.subagent?.type;
    });
    await session.quiet();

    await step(same, "background", async () => {
      controller.send("Start this shell command as a background task so it keeps running and you do NOT wait for it to finish: `echo BG-OUT && sleep 31337`. As soon as it has started, reply with exactly: BG-STARTED");
      const launch = () => tools().find((call) => (ToolPresentation.command(call.input, call.facts) ?? "").includes("31337"));
      const task = () => controller.snapshot.background.find((candidate) => candidate.title.includes("31337") || (candidate.toolUseID !== undefined && candidate.toolUseID === launch()?.toolUseID));
      await until(`${kind} 의 백그라운드 작업`, () => task()?.state === "running" && task()?.backgrounded === true && session.answers().includes("BG-STARTED"), 120_000).catch(() => undefined);
      noted.turnOpenWhileBackgroundRuns = controller.snapshot.status.isTurnActive;
      const started = task();
      if (process.env.AGENT_PARITY_DEBUG) console.error("  · 작업 목록", JSON.stringify(controller.snapshot.background), JSON.stringify(launch()).slice(0, 500));
      same.backgroundListed = started?.state === "running" && started.backgrounded;
      same.backgroundProcessRuns = running("sleep 31337");
      if (started === undefined) return;
      let output = "";
      for (let tries = 0; tries < 20 && !output.includes("BG-OUT"); tries += 1) {
        output = (await controller.backgroundOutput(started.id)).text;
        if (!output.includes("BG-OUT")) await sleep(500);
      }
      same.backgroundOutput = output.includes("BG-OUT");
      noted.stopTaskFidelity = controller.fidelity("stopTask");
      controller.stopBackground(started.id);
      await until(`${kind} 의 작업이 멈추기`, () => task()?.state !== "running" && !running("sleep 31337"), 90_000).catch(() => undefined);
      same.backgroundStopped = task()?.state !== "running";
      same.backgroundProcessGone = !running("sleep 31337");
      noted.backgroundEndState = task()?.state;
    });
    await session.quiet();

    await step(same, "steered", async () => {
      const before = mainItems(controller.snapshot.items).length;
      controller.send("Write the numbers 1 to 40, one per line, with no other text.");
      await until(`${kind} 의 답이 흐르기`, () => mainItems(controller.snapshot.items).slice(before).some((item) => item.content.kind === "assistant" && item.content.text.length > 0));
      controller.sendNow("After the numbers, add one final line with exactly this word: STEERED");
      await until(`${kind} 의 끼워 넣은 말`, () => session.answers().includes("STEERED") && !controller.snapshot.status.isTurnActive, 120_000).catch(() => undefined);
      await session.quiet();
      same.steered = session.answers().includes("STEERED");
      noted.steeringFidelity = controller.fidelity("steering");
    });

    await step(same, "rewind", async () => {
      await session.turns(1, () => controller.send("Using your file writing tool (not a shell command), create a file named rewind.txt in the current working directory containing exactly: R1"));
      await session.turns(1, () => controller.send("Using your file editing tool (not a shell command), change rewind.txt so that it contains exactly: R2-CHANGED"));
      const file = join(cwd, "rewind.txt");
      const content = (): string => (existsSync(file) ? readFileSync(file, "utf8").trim() : "(없음)");
      same.rewindBefore = content();
      const second = mainItems(controller.snapshot.items).findLast((item) => item.content.kind === "user" && item.content.text.includes("R2-CHANGED"));
      const preview = second === undefined ? undefined : await controller.agentRewind(second.id, { dryRun: true });
      same.rewindPreview = preview === undefined ? "길이 없습니다" : { canRewind: preview.canRewind, listsFile: preview.files.some((path) => path.endsWith("rewind.txt")) };
      const rewound = second === undefined ? undefined : await controller.agentRewind(second.id, { dryRun: false });
      same.rewindAfter = content();
      noted.rewind = rewound === undefined ? undefined : { files: rewound.files.length, error: rewound.error };
    });
    await session.quiet();

    await step(same, "wiredBranch", async () => {
      const branch = await controller.branch();
      same.wiredBranch = branch.kind;
      if (branch.kind !== "native") return;
      const forked = new LiveSessionController({
        id: `parity-wired-branch-${kind}`, claims: new SessionClaims(() => false),
        start: { agent: definition, spec: base, preferences: { model: MODELS[kind] }, open: branch.open },
      });
      const fork = drive(kind, forked);
      try {
        forked.start();
        await fork.ready();
        await fork.settled();
        same.wiredBranchCarriesSubagent = mainItems(forked.snapshot.items).some((item) => item.content.kind === "tool" && item.content.call.subagent !== undefined);
        same.wiredBranchIsNewSession = forked.sessionID !== undefined && forked.sessionID !== controller.sessionID;
        await fork.turns(1, () => forked.send("Which file did you create with the content R1 earlier in this conversation? Reply with only the file name."));
        same.wiredBranchRemembers = fork.lastAnswer().includes("rewind.txt");
      } finally {
        await forked.close();
      }
    });

    await step(same, "statusHasVersion", async () => {
      const version = (await controller.inspect("status")).find((section) => section.title === "에이전트의 판");
      same.statusHasVersion = version !== undefined && version.rows.some((row) => row.title === "도는 판" && /\d+\.\d+\.\d+/.test(row.trailing ?? ""));
    });

    await step(same, "reloadKeepsConversation", async () => {
      const reloaded = await controller.reload();
      noted.reload = reloaded === undefined ? "다시 띄움" : `그 자리에서 — ${reloaded.summary.slice(0, 60)}`;
      if (reloaded === undefined) {
        const sessionID = controller.sessionID;
        await controller.close();
        controller = open(`parity-wired-again-${kind}`, { kind: "resume", sessionID: sessionID!, replay: true });
        wiring.bindAnnounced((name) => controller.announced(name));
        session = drive(kind, controller);
        controller.start();
        await session.ready();
        await session.settled();
      }
      await session.turns(1, () => controller.send("Which file did you create with the content R1 earlier in this conversation? Reply with only the file name."));
      same.reloadKeepsConversation = session.lastAnswer().includes("rewind.txt");
    });
  } finally {
    await controller.close();
    wiring.release();
    Bun.spawnSync(["pkill", "-f", "sleep 31337"]);
  }
}

async function run(kind: AgentKind): Promise<Trace> {
  const cwd = join(root, kind);
  mkdirSync(cwd, { recursive: true });
  const agents = createAgents({ agy: { workspace: join(root, ".agy-app") } });
  const definition: AgentDefinition = agents.get(kind);
  const executable = Bun.which(kind) ?? kind;
  const spec: AgentSessionSpec = { agent: kind, cwd, env, executable, packs: [], mcpServers: [], additionalDirectories: [], systemPromptAppend: "Answer tersely. Follow instructions exactly." };
  const same: Record<string, unknown> = {};
  const noted: Record<string, unknown> = {};
  const open = (id: string, how?: SessionOpen): LiveSessionController => new LiveSessionController({
    id, claims: new SessionClaims(() => false),
    start: { agent: definition, spec, preferences: { model: MODELS[kind] }, ...(how !== undefined ? { open: how } : {}) },
  });

  if (PART === "wired") {
    await advanced(kind, definition, spec, same, noted);
    return { same, noted };
  }

  const options = await probeAgentOptions({ definition, spec: { cwd, env, executable } });
  same.askedModes = NEUTRAL_MODES.every((mode) => options.modes.some((entry) => entry.id === mode));
  same.askedModels = (options.configOptions.find((option) => option.category === "model")?.options.length ?? 0) > 0;
  same.askedPlanUsage = (await probePlanUsage({ definition, spec: { cwd, env, executable } })).limits.length > 0;

  const controller = open(`parity-${kind}`);
  const session = drive(kind, controller);
  let branched: LiveSessionController | undefined;
  let atClose: string[] = [];
  try {
    await session.turns(1, () => controller.start("Run the shell command `echo PARITY-1` exactly once with your shell tool. Then reply with exactly: DONE-1"));
    same.turn1 = shown(controller.snapshot.items);
    same.turn1Answer = session.lastAnswer().includes("DONE-1");
    same.modes = NEUTRAL_MODES.every((mode) => controller.modes.some((entry) => entry.id === mode));
    noted.model = controller.snapshot.status.model;
    noted.askedForEcho = session.counters.asked;

    await session.turns(1, () => controller.send("What exact shell command did you run a moment ago? Reply with only that command and nothing else."));
    same.turn2Remembers = session.lastAnswer().includes("echo PARITY-1");

    await session.turns(1, () => controller.send("Using your file writing tool (not a shell command), create a file named parity.txt in the current working directory containing exactly this text: PARITY-FILE"));
    const edit = mainItems(controller.snapshot.items).flatMap((item) => (item.content.kind === "tool" && item.content.call.kind === "edit" ? [item.content.call] : [])).at(-1);
    same.edit = edit === undefined ? "고친 호출이 없습니다" : {
      state: edit.state, file: lastPathComponent(edit.diffs?.[0]?.path ?? ""), carriesNewText: edit.diffs?.[0]?.newText.includes("PARITY-FILE") === true,
    };
    same.editOnDisk = existsSync(join(cwd, "parity.txt")) && readFileSync(join(cwd, "parity.txt"), "utf8").trim() === "PARITY-FILE";

    const askedBefore = session.counters.asked;
    session.decideWith((request) => {
      if (ToolPresentation.command(request.input, request.facts)?.includes("parity-denied") !== true) return undefined;
      const reject = optionOf(request.options, "reject");
      return reject === undefined ? { kind: "cancelled" } : { kind: "selected", optionId: reject.optionId, feedback: "Not allowed here. Do not try another way. Reply with exactly: DENIED-OK" };
    });
    await session.turns(1, () => controller.send("Run the shell command `touch parity-denied.txt` with your shell tool."));
    session.decideWith(() => undefined);
    const denied = mainItems(controller.snapshot.items).flatMap((item) => (
      item.content.kind === "tool" && ToolPresentation.command(item.content.call.input, item.content.call.facts)?.includes("parity-denied") === true ? [item.content.call] : []
    )).at(-1);
    same.denyAsked = session.counters.asked > askedBefore;
    same.denyToolState = denied?.state ?? "호출이 없습니다";
    same.denyKeptFileAway = !existsSync(join(cwd, "parity-denied.txt"));
    same.denyFeedbackReached = session.lastAnswer().includes("DENIED-OK");
    noted.denyFeedbackFidelity = controller.fidelity("denyFeedback");

    const beforeStop = mainItems(controller.snapshot.items).length;
    await session.turns(1, async () => {
      controller.send("Count from 1 to 2000, one number per line, with no other text.");
      await until(`${kind} 의 답이 흐르기`, () => mainItems(controller.snapshot.items).slice(beforeStop).some((item) => item.content.kind === "assistant" && item.content.text.length > 0));
      controller.interrupt();
    });
    same.interruptStopsEarly = !session.lastAnswer().includes("2000");
    noted.interruptStop = session.counters.stops.at(-1);
    await session.turns(1, () => controller.send("Reply with exactly: AFTER-STOP"));
    same.afterInterrupt = session.lastAnswer().includes("AFTER-STOP");

    const usersBefore = mainItems(controller.snapshot.items).filter((item) => item.content.kind === "user").length;
    await session.turns(2, async () => {
      controller.send("Count from 1 to 30, one number per line, with no other text.");
      await until(`${kind} 의 턴이 돌기`, () => controller.snapshot.status.isTurnActive);
      controller.send("Reply with exactly: QUEUED-OK");
    });
    same.queuedAnswered = session.lastAnswer().includes("QUEUED-OK");
    same.queuedUserTurns = mainItems(controller.snapshot.items).filter((item) => item.content.kind === "user").length - usersBefore;

    controller.setPermissionMode(SESSION_MODE.plan);
    await until(`${kind} 의 계획 모드`, () => controller.snapshot.status.permissionMode === SESSION_MODE.plan, 30_000);
    controller.setPermissionMode(SESSION_MODE.default);
    await until(`${kind} 의 기본 모드`, () => controller.snapshot.status.permissionMode === SESSION_MODE.default, 30_000);
    same.modeRoundTrip = true;

    const itemsBefore = shown(controller.snapshot.items).length;
    const aside = await controller.sideQuestion("What is 2+3? Reply with only the number.");
    same.sideQuestion = aside.includes("5");
    same.sideQuestionLeavesNoTrace = shown(controller.snapshot.items).length === itemsBefore;

    same.renamed = await controller.rename(`parity ${kind}`);

    const parent = shown(controller.snapshot.items);
    const branch = await controller.branch();
    same.branch = branch.kind;
    if (branch.kind === "native") {
      branched = open(`parity-branch-${kind}`, branch.open);
      const fork = drive(kind, branched);
      branched.start();
      await fork.ready();
      await fork.settled();
      same.branchCarriesConversation = JSON.stringify(shown(branched.snapshot.items)) === JSON.stringify(parent);
      await fork.turns(1, () => branched!.send("What was the very first shell command you ran in this conversation? Reply with only the command."));
      same.branchRemembers = fork.lastAnswer().includes("echo PARITY-1");
      same.branchIsNewSession = branched.sessionID !== undefined && branched.sessionID !== controller.sessionID;
      await branched.close();
      branched = undefined;
    }
    same.parentUntouchedByBranch = JSON.stringify(shown(controller.snapshot.items)) === JSON.stringify(parent);

    noted.fidelity = Object.fromEntries(SESSION_FEATURES.map((feature) => [feature, controller.fidelity(feature)]));
    same.observedTurns = session.counters.ended;
    same.observedUpdates = session.counters.updates > 0;
    noted.askedPermissions = session.counters.asked;
    atClose = shown(controller.snapshot.items);
  } finally {
    await branched?.close();
    await controller.close();
  }
  same.exited = !controller.session.isRunning;
  const sessionID = controller.sessionID;
  if (sessionID === undefined) throw new Error(`${kind}: 세션 id 가 없습니다`);

  const resumed = open(`parity-resume-${kind}`, { kind: "resume", sessionID, replay: true });
  const again = drive(kind, resumed);
  let resumedShown: string[] = [];
  try {
    resumed.start();
    await again.ready();
    await again.settled();
    resumedShown = shown(resumed.snapshot.items);
    same.resumeReplaysConversation = JSON.stringify(resumedShown) === JSON.stringify(atClose) ? "같음" : { live: atClose, replayed: resumedShown };
    await again.turns(1, () => resumed.send("What was the very first shell command you ran in this conversation? Reply with only the command."));
    same.resumeRemembers = again.lastAnswer().includes("echo PARITY-1");
  } finally {
    await resumed.close();
  }

  const recorded = definition.sessions({ home }).read(sessionID, cwd);
  if (recorded === undefined) {
    same.offlineRead = "저장소가 읽지 못했습니다";
  } else {
    const offline = open(`parity-read-${kind}`, { kind: "resume", sessionID, replay: true });
    offline.replayRecorded(recorded);
    const read = shown(offline.snapshot.items);
    same.offlineRead = JSON.stringify(read.slice(0, resumedShown.length)) === JSON.stringify(resumedShown) ? "같음" : { replayed: resumedShown, read };
    same.offlineReadSeesLaterTurn = JSON.stringify(read.slice(resumedShown.length)) === JSON.stringify(["user", "assistant"]);
  }

  if (PART !== "basic") await advanced(kind, definition, spec, same, noted);

  const runner = new HeadlessRunner({ agents, hostEnvironment: (runID) => ({ [SESSION_GATE_ENV]: runID, SOGUEM_CLI_BIN: cliShim }), gateCommand: (env) => gateCommandFor(env) });
  const plain = await runner.run({
    runID: `parity-run-${kind}-${Date.now()}`, executable, cwd, timeout: 180,
    plan: { agent: kind, prompt: "Reply with exactly: RUN-OK", model: MODELS[kind], pluginDirs: [], addDirs: [] },
  });
  same.headlessText = plain.failure === undefined && plain.text.includes("RUN-OK");
  const structured = await runner.run({
    runID: `parity-submit-${kind}-${Date.now()}`, executable, cwd, timeout: 180,
    plan: {
      agent: kind, model: MODELS[kind], pluginDirs: [], addDirs: [], builtinTools: [],
      prompt: "Summarize this note as a title and a count of the facts in it: 'The build takes 4 minutes. Tests take 2 minutes.' Use the title \"build times\".",
      outputSchema: { type: "object", properties: { title: { type: "string" }, facts: { type: "number" } }, required: ["title", "facts"] },
    },
  });
  same.headlessSubmit = structured.failure === undefined
    ? { title: String(structured.structured?.title ?? "").toLowerCase().includes("build"), facts: structured.structured?.facts }
    : `실패 — ${structured.failure}`;
  noted.sessionID = sessionID;
  return { same, noted };
}

const KINDS: readonly AgentKind[] = isAgentKind(ONLY) ? [ONLY] : AGENT_KINDS;
const traces = {} as Record<AgentKind, Trace>;
for (const kind of KINDS) {
  const started = Date.now();
  traces[kind] = await run(kind);
  console.log(`▸ ${kind} 끝 (${Math.round((Date.now() - started) / 1000)}초)`);
}
const [first, ...rest] = KINDS;
const keys = Object.keys(traces[first!].same);
const different: string[] = [];
const table: Record<string, Record<string, string>> = {};
const cell = (value: unknown): string => {
  const text = JSON.stringify(value);
  return text.length > 96 ? `${text.slice(0, 96)}…` : text;
};
for (const key of keys) {
  const row: Record<string, string> = {};
  for (const kind of KINDS) row[kind] = cell(traces[kind].same[key]);
  const equal = rest.every((kind) => JSON.stringify(traces[kind].same[key]) === JSON.stringify(traces[first!].same[key]));
  row["같은가"] = equal ? "같음" : "다름";
  if (!equal) different.push(key);
  table[key] = row;
}
console.table(table);
for (const key of different) for (const kind of KINDS) console.log(`다름 ${key} ${kind}: ${JSON.stringify(traces[kind].same[key])}`);
console.log("\n견주지 않고 적는 것(에이전트마다의 판단·길):");
for (const kind of KINDS) console.log(kind, JSON.stringify(traces[kind].noted));
const failed = keys.filter((key) => KINDS.some((kind) => typeof traces[kind].same[key] === "string" && String(traces[kind].same[key]).startsWith("오류")));
if (KINDS.length < 2) console.log(`\n한 에이전트만 돌렸습니다 — 견주지 않았습니다(${keys.length}가지, 오류 ${failed.length})`);
else console.log(different.length === 0 ? `\n같음 — 견준 ${keys.length}가지가 두 에이전트에서 같습니다` : `\n다름 — ${different.join(", ")}`);
http.stop(true);
process.exit(different.length === 0 && failed.length === 0 ? 0 : 1);
