import { existsSync } from "node:fs";
import { homedir } from "node:os";
import { optionOf, type AgentKind, type SessionUpdate } from "../../../shared/session/agent-protocol.ts";
import {
  AgentAuthRequired, AgentSession, AgentUnsupported, SessionClaims, connectionErrorText, createToolServer, tool, toolText, wireSession,
  type AgentConnection, type AgentDefinition, type AgentSessionSpec, type AppToolServer, type SessionListener,
} from "@parkjin/agent-drivers";
import { gateCommandFor, serverAgents } from "../../core/engine/agents.ts";
import { resolveExecutable } from "../../core/session/shell-environment.ts";
import { serverCliPath, supportDirectory } from "../../core/data/paths.ts";
import { SESSION_GATE_ENV } from "../../../tools/src/app/protocol.ts";
import type { A2UICatalog, RenderCheck } from "../../../shared/genui/a2ui/catalog.ts";
import { messageSurfaceID, type A2UIServerMessage } from "../../../shared/genui/a2ui/messages.ts";
import { previewSurfaces } from "../../../shared/genui/a2ui/stream.ts";
import type { A2UISurface } from "../../../shared/genui/a2ui/surface.ts";
import { boundPath } from "../../../shared/genui/a2ui/catalog.ts";
import { readPointer, writePointer } from "../../../shared/genui/a2ui/pointer.ts";
import { committedField, onboardingAction, onboardingCatalog, surfaceCommits } from "../../../shared/onboarding/catalog.ts";
import type {
  OnboardingChatActionArgs, OnboardingChatAvailability, OnboardingChatItem, OnboardingChatStatus, OnboardingChatStreamEvent, OnboardingChatValue,
} from "../../../shared/protocol/onboarding.ts";
import type { SettingsCheckItem } from "../../../shared/protocol/app.ts";
import type { JSONObject, JSONValue } from "../../../shared/session/json-value.ts";
import { A2UI_RENDER_TOOL, a2uiRenderTool } from "../../core/genui/a2ui-tool.ts";
import { chatSteps, checklistCount, remainingLines } from "./checklist.ts";
import type { OnboardingDraft } from "./draft.ts";
import { onboardingActionTurn, onboardingKickoff, onboardingSystemPrompt } from "./prompts.ts";
import { draftSummary, type OnboardingScan } from "./scan.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { toISO } from "../../../shared/time.ts";
import { t } from "../../../shared/i18n.ts";

export type ConnectionFactory = (spec: AgentSessionSpec) => AgentConnection;

function honors(agent: AgentDefinition, spec: AgentSessionSpec): boolean {
  try {
    agent.validate(spec);
    return true;
  } catch (error) {
    if (error instanceof AgentUnsupported) return false;
    throw error;
  }
}

export const ONBOARDING_MODEL = "sonnet";
const ONBOARDING_MODELS: Record<AgentKind, string | undefined> = { claude: ONBOARDING_MODEL, agy: undefined, local: undefined };

const ONBOARDING_CANDIDATE: Record<AgentKind, boolean> = { claude: true, agy: true, local: false };

const AGENT_NAMES: Record<AgentKind, () => string> = { claude: () => "Claude Code", agy: () => "Antigravity", local: () => t("Local model") };
const loginHint = (kind: AgentKind): string => ({
  claude: t("You're not signed in to Claude Code. Open claude in Terminal and sign in to set up soguem in a conversation."),
  agy: t("You're not signed in to Antigravity. Open agy in Terminal and sign in to set up soguem in a conversation."),
  local: t("The local model server isn't ready. Check the local model address and launch command in Settings."),
})[kind];
export const noAgentReason = (): string => t("Couldn't find Claude Code or Antigravity. Install one and sign in to set up soguem in a conversation.");
const launchFailed = (kind: AgentKind, error: unknown): string => t("Couldn't launch {kind}: {error}", { kind: AGENT_NAMES[kind](), error: connectionErrorText(error) });

export const ONBOARDING_MCP_SERVER = "onboarding";
const INSPECT_TOOL = "inspect";
const qualified = (name: string) => `mcp__${ONBOARDING_MCP_SERVER}__${name}`;
const ALLOWED_TOOLS = [qualified(A2UI_RENDER_TOOL), qualified(INSPECT_TOOL)];

const STREAM_INTERVAL_MS = 50;
const PROBE_TIMEOUT_MS = 20_000;
const STDERR_TAIL = 4_000;

const SECRET_PATTERNS: readonly RegExp[] = [
  /\bATATT[A-Za-z0-9_\-=]{20,}/, /\bfigd_[A-Za-z0-9_-]{20,}/, /\bgh[pousr]_[A-Za-z0-9]{30,}/, /\bgithub_pat_[A-Za-z0-9_]{30,}/,
  /\bxox[abpsr]-[A-Za-z0-9-]{10,}/, /\bsk-ant-[A-Za-z0-9_-]{20,}/, /calendar\/ical\/[^\s]*\/private-[^\s]*/i,
];

export function secretLike(text: string): boolean {
  return SECRET_PATTERNS.some((pattern) => pattern.test(text));
}

export interface OnboardingLaunch {
  executable: string;
  environment: Readonly<Record<string, string>>;
}

export interface OnboardingLaunchProblem {
  problem: string;
  missing?: boolean;
}

export interface OnboardingChatInit {
  draft: OnboardingDraft;
  scan(): Promise<OnboardingScan>;
  readiness(): SettingsCheckItem[];
  launch(agent: AgentKind): Promise<OnboardingLaunch | OnboardingLaunchProblem>;
  publish(value: OnboardingChatValue): void;
  emit(value: OnboardingChatStreamEvent): void;
  connection?: ConnectionFactory;
  agent?: AgentKind;
  observe?: SessionListener;
  model?: string;
  now?: () => Date;
}

interface Session {
  agent: AgentSession;
  opened?: boolean;
  inFlight: boolean;
  queued: string[];
  release: () => void;
  closed: boolean;
}

interface Streaming {
  text?: { id: string; text: string };
  tools: Map<string, { id: string; json: string }>;
  timer: ReturnType<typeof setTimeout> | undefined;
}

let keys = 0;

export class OnboardingChat {
  private availability: OnboardingChatAvailability = { state: "checking" };
  private status: OnboardingChatStatus = "idle";
  private failure: string | undefined;
  private items: OnboardingChatItem[] = [];
  private surfaces: Record<string, A2UISurface> = {};
  private surfaceItems = new Map<string, string>();
  private turnSurface: string | undefined;
  private turnText: string | undefined;
  private session: Session | undefined;
  private opening: Promise<void> | undefined;
  private readonly stream: Streaming = { tools: new Map(), timer: undefined };
  private sequence = 0;
  private stderr = "";
  private turnSaid = "";
  private textAfterTool = false;
  private readonly now: () => Date;
  private readonly candidates: readonly AgentDefinition[];
  private agent: AgentDefinition;

  constructor(private readonly init: OnboardingChatInit) {
    this.now = init.now ?? (() => new Date());
    const agents = serverAgents();
    this.candidates = init.agent === undefined ? agents.all().filter((definition) => ONBOARDING_CANDIDATE[definition.kind]) : [agents.get(init.agent)];
    this.agent = this.candidates[0]!;
  }

  get value(): OnboardingChatValue {
    const { draft, checklist } = this.init.draft.topic;
    const { filled, fields } = checklistCount(checklist);
    const availability: OnboardingChatAvailability = this.availability.state === "ready"
      ? { ...this.availability, account: t({ message: "Signed in", context: "chat" }) }
      : this.availability;
    return {
      availability, status: this.status, items: this.items,
      ...(this.failure === undefined ? {} : { failure: this.failure }),
      progress: { modules: draft.modules.length, filled, fields, steps: chatSteps(this.items) },
    };
  }

  refresh(): void {
    this.init.publish(this.value);
  }

  async checkAvailability(): Promise<void> {
    this.availability = { state: "checking" };
    this.refresh();
    const problems: string[] = [];
    const missing: string[] = [];
    for (const candidate of this.candidates) {
      const outcome = await this.probe(candidate);
      if (outcome === undefined) {
        this.agent = candidate;
        this.availability = { state: "ready", account: t({ message: "Signed in", context: "chat" }), agent: AGENT_NAMES[candidate.kind]() };
        this.refresh();
        return;
      }
      (outcome.missing === true ? missing : problems).push(outcome.problem);
    }
    const reasons = problems.length > 0 ? problems : this.candidates.length > 1 ? [noAgentReason()] : missing;
    this.availability = { state: "unavailable", reason: [...new Set(reasons)].join(" ") };
    this.refresh();
  }

  private async probe(candidate: AgentDefinition): Promise<OnboardingLaunchProblem | undefined> {
    const launch = await this.init.launch(candidate.kind);
    if ("problem" in launch) return launch;
    let probe: { agent: AgentSession; release: () => void } | undefined;
    try {
      probe = this.connect(candidate, launch, `onboarding-probe-${++keys}`, [], () => undefined);
      await withTimeout(probe.agent.opened(), PROBE_TIMEOUT_MS);
      await probe.agent.dismiss();
      return undefined;
    } catch (error) {
      return { problem: error instanceof AgentAuthRequired ? loginHint(candidate.kind) : launchFailed(candidate.kind, error) };
    } finally {
      if (probe !== undefined) this.shutProbe(probe);
    }
  }

  start(): Promise<void> {
    this.opening ??= this.open().finally(() => {
      this.opening = undefined;
    });
    return this.opening;
  }

  private async open(): Promise<void> {
    if (this.availability.state !== "ready") throw new Error(t("Setup by conversation isn't available on this Mac. Continue with the form."));
    if (this.session !== undefined && this.status !== "failed") return;
    if (this.session !== undefined) this.closeSession();
    const launch = await this.init.launch(this.agent.kind);
    if ("problem" in launch) throw new Error(launch.problem);
    this.failure = undefined;
    this.closeOpenSurfaces();
    this.surfaces = {};
    this.surfaceItems.clear();
    if (this.items.length > 0) this.push({ kind: "notice", id: this.nextID(), text: t("Starting a new conversation."), tone: "info" });
    this.status = "thinking";
    this.refresh();

    const scan = await this.init.scan().catch(() => undefined);
    const key = `onboarding-${++keys}`;
    let session: Session;
    try {
      const connected = this.connect(this.agent, launch, key, [this.tools()], (update) => this.receive(update), this.init.model ?? ONBOARDING_MODELS[this.agent.kind]);
      session = { agent: connected.agent, inFlight: false, queued: [], release: connected.release, closed: false };
      this.session = session;
      await connected.agent.opened();
      session.opened = true;
    } catch (error) {
      this.fail(launchFailed(this.agent.kind, error));
      return;
    }
    this.turn(session, onboardingKickoff(scan ?? { machine: [] }, this.summary(), this.remaining()));
  }

  send(text: string): void {
    const trimmed = text.trim();
    if (trimmed === "") return;
    if (secretLike(trimmed)) {
      throw new Error(t("Text that looks like a token or a private URL isn't sent to the conversation. Enter the ICS URL in its field."));
    }
    const session = this.liveSession();
    this.push({ kind: "human", id: this.nextID(), text: trimmed });
    this.turn(session, trimmed);
    this.refresh();
  }

  async action(args: OnboardingChatActionArgs): Promise<void> {
    const session = this.liveSession();
    const itemID = this.surfaceItems.get(args.surfaceId);
    const item = this.items.find((each) => each.id === itemID);
    const surface = this.surfaces[args.surfaceId];
    if (item?.kind !== "surface" || item.state !== "open" || surface === undefined) throw new Error(t("This screen was already answered or closed."));
    const catalog = this.catalog();
    const action = onboardingAction(catalog, surface, args.componentId, args.dataModel, toISO(this.now()));
    if (action === undefined) throw new Error(t("This control can't be pressed."));
    const changes = await this.init.draft.commit(surfaceCommits(surface, args.dataModel));
    const component = surface.components[args.componentId];
    const label = typeof component?.label === "string" ? component.label : action.name;
    this.replace(item.id, { ...item, surface: { ...surface, dataModel: args.dataModel }, state: "answered" });
    this.push({ kind: "action", id: this.nextID(), label, changes });
    this.turn(session, onboardingActionTurn(label, action, changes, this.summary(), this.remaining()));
    this.refresh();
  }

  async stop(): Promise<void> {
    const session = this.session;
    if (session?.opened === true) session.agent.cancel();
  }

  shutdown(): void {
    this.closeSession();
  }

  private turn(session: Session, text: string): void {
    this.status = "thinking";
    if (session.inFlight) {
      session.queued.push(text);
      return;
    }
    session.inFlight = true;
    this.turnSurface = undefined;
    this.turnText = undefined;
    this.turnSaid = "";
    this.textAfterTool = false;
    if (session.opened !== true) return;
    void session.agent.prompt({ text, images: [], files: [] }).then((result) => {
      if (this.session !== session) return;
      this.turnEnded(session, result.stopReason);
    }, (error: unknown) => {
      if (this.session === session && !session.closed) this.fail(connectionErrorText(error), false);
    });
  }

  private catalog(): A2UICatalog {
    return onboardingCatalog();
  }

  private summary(): Record<string, unknown> {
    return draftSummary(this.init.draft.draft, this.init.readiness(), this.init.draft.topic.checklist);
  }

  private remaining(): string[] {
    return remainingLines(this.init.draft.topic.checklist, this.init.readiness());
  }

  private withDraftValues(surface: A2UISurface): A2UISurface {
    const { draft } = this.init.draft;
    let dataModel: JSONValue = surface.dataModel;
    for (const component of Object.values(surface.components)) {
      const field = committedField(component);
      const path = boundPath(component);
      if (field === undefined || path === undefined || component.component === "SecretField" || readPointer(dataModel, path) !== undefined) continue;
      const value: JSONValue = field === "modules" ? [...draft.modules]
        : field === "theme" ? { mode: draft.theme.mode }
        : draft[field];
      dataModel = writePointer(dataModel, path, value);
    }
    return dataModel === surface.dataModel ? surface : { ...surface, dataModel: dataModel as JSONObject };
  }

  private connect(
    definition: AgentDefinition, launch: OnboardingLaunch, key: string, servers: AppToolServer[], onUpdate: (update: SessionUpdate) => void, model?: string,
  ): { agent: AgentSession; release: () => void } {
    const cli = serverCliPath();
    const env: Record<string, string> = {
      ...Object.fromEntries(Object.entries(process.env).filter((entry): entry is [string, string] => entry[1] !== undefined)),
      ...launch.environment,
      ENABLE_CLAUDEAI_MCP_SERVERS: "false", CLAUDE_CODE_DISABLE_BACKGROUND_TASKS: "1",
      SOGUEM_CLI_APP_HOME: supportDirectory(), [SESSION_GATE_ENV]: key,
      ...(launch.environment.SOGUEM_CLI_BIN || !existsSync(cli) ? {} : { SOGUEM_CLI_BIN: cli }),
    };
    const wiring = wireSession({
      key, servers, gateCommand: gateCommandFor(env, resolveExecutable),
      gate: {
        judge: (call) => (ALLOWED_TOOLS.includes(call.toolName) ? undefined
          : { kind: "deny", reason: "온보딩 대화에는 이 도구가 없습니다. render 로 화면을 띄웁니다." }),
      },
    });
    const base: AgentSessionSpec = {
      agent: definition.kind, cwd: homedir(), env, executable: launch.executable, packs: [], additionalDirectories: [], ...wiring.spec,
      systemPromptAppend: onboardingSystemPrompt(this.catalog()),
      noBuiltinTools: true, isolated: true,
    };
    const quiet: AgentSessionSpec = { ...base, thinkingOff: true };
    const spec = honors(definition, quiet) ? quiet : base;
    const connection = this.init.connection?.(spec);
    const agent = new AgentSession({
      id: key, agent: definition, spec,
      ...(model !== undefined ? { preferences: { model } } : {}),
      policy: {
        permission: (request) => {
          const option = optionOf(request.options, ALLOWED_TOOLS.includes(request.toolName) ? "allow" : "reject");
          return option === undefined ? { kind: "cancelled" } : { kind: "selected", optionId: option.optionId };
        },
        elicitation: () => ({ action: "decline" }),
      },
      claims: new SessionClaims(() => false),
      ...(connection !== undefined ? { connection } : {}),
    });
    if (this.init.observe !== undefined) agent.listen(this.init.observe);
    agent.listen((event) => {
      if (event.kind === "update") onUpdate(event.update);
      else if (event.kind === "exited") {
        this.stderr = event.stderrTail.slice(-STDERR_TAIL);
        wiring.release();
        const session = this.session;
        if (session !== undefined && session.agent === agent && !session.closed) {
          const last = this.stderr.trim().split("\n").at(-1);
          this.fail(this.stderr.trim() === "" ? t("The conversation ended.") : t("The conversation ended: {last}", { last }));
        }
      }
    });
    try {
      agent.start();
    } catch (error) {
      wiring.release();
      throw error;
    }
    return { agent, release: () => wiring.release() };
  }

  private shutProbe(probe: { agent: AgentSession; release: () => void }): void {
    probe.agent.terminateNow();
    probe.release();
  }

  private tools(): AppToolServer {
    return createToolServer({
      name: ONBOARDING_MCP_SERVER,
      tools: [
        a2uiRenderTool({
          catalog: () => this.catalog(),
          surfaces: () => this.surfaces,
          guard: (raw) => this.guard(raw),
          accept: (result) => this.accept(result),
          settled: () => this.clearPreview(),
        }),
        tool(INSPECT_TOOL, "지금 초안과 이 맥의 점검(준비 상태)을 다시 읽는다. 설치 뒤에 부른다.", {}, async () => {
          const scan = await this.init.scan().catch(() => undefined);
          return toolText(JSON.stringify({ scan: scan ?? null, draft: this.summary(), remaining: this.remaining() }));
        }, { alwaysLoad: true }),
      ],
    });
  }

  private guard(raw: readonly unknown[]): string[] {
    const problems: string[] = [];
    for (const entry of raw) {
      if (entry === null || typeof entry !== "object") continue;
      const message = entry as A2UIServerMessage;
      if ("createSurface" in message) continue;
      let id: string;
      try {
        id = messageSurfaceID(message);
      } catch {
        continue;
      }
      const itemID = this.surfaceItems.get(id);
      const item = this.items.find((each) => each.id === itemID);
      if (item?.kind === "surface" && item.state !== "open") problems.push(`화면 ${id} 는 이미 답했거나 닫혔습니다. 새 surfaceId 로 엽니다`);
    }
    return problems;
  }

  private accept(result: RenderCheck): string {
    this.surfaces = { ...result.surfaces };
    for (const id of result.touched) {
      const surface = this.surfaces[id];
      if (surface !== undefined) this.surfaces[id] = this.withDraftValues(surface);
    }
    for (const id of result.deleted) {
      const itemID = this.surfaceItems.get(id);
      const item = this.items.find((each) => each.id === itemID);
      if (item?.kind === "surface" && item.state === "open") this.replace(item.id, { ...item, state: "closed" });
    }
    for (const id of result.touched) {
      const surface = this.surfaces[id];
      if (surface === undefined) continue;
      const itemID = this.surfaceItems.get(id);
      const item = this.items.find((each) => each.id === itemID);
      if (item?.kind === "surface") {
        this.replace(item.id, { ...item, surface });
        continue;
      }
      this.closeOpenSurfaces();
      const fresh = this.nextID();
      this.surfaceItems.set(id, fresh);
      this.turnSurface ??= fresh;
      this.push({ kind: "surface", id: fresh, surface, state: "open" });
    }
    this.refresh();
    return `화면 ${result.touched.join(", ")} 를 띄웠습니다. 사람이 단추를 누르면 그 사건이 다음 메시지로 옵니다. 더 쓰지 않고 이 턴을 끝냅니다.`;
  }

  private receive(update: SessionUpdate): void {
    if (update.kind === "agentText") {
      if (update.parentToolUseID !== undefined) return;
      const chunk = this.textAfterTool && /\S$/.test(this.turnSaid) && /^\S/.test(update.text) ? `\n\n${update.text}` : update.text;
      this.textAfterTool = false;
      this.turnSaid += chunk;
      this.stream.text = { id: this.stream.text?.id ?? `stream-${this.sequence + 1}`, text: (this.stream.text?.text ?? "") + chunk };
      this.schedule();
      return;
    }
    if (update.kind === "toolCall") {
      if (update.update.parentToolUseID === undefined) this.textAfterTool = true;
      const { toolCallId: id, name, rawInput: input } = update.update;
      const known = this.stream.tools.get(id);
      if (known === undefined && name !== qualified(A2UI_RENDER_TOOL)) return;
      if (input !== undefined && input !== null) this.stream.tools.set(id, { id, json: JSON.stringify(input) });
      else if (known === undefined) this.stream.tools.set(id, { id, json: "" });
      this.schedule();
    }
  }

  private turnEnded(session: Session, stopReason: string): void {
    const said = this.turnSaid.trim();
    this.turnSaid = "";
    if (said !== "") {
      const item: OnboardingChatItem = { kind: "agent", id: this.nextID(), text: said };
      this.turnText = item.id;
      const at = this.turnSurface === undefined ? -1 : this.items.findIndex((each) => each.id === this.turnSurface);
      if (at < 0) this.push(item);
      else this.items = [...this.items.slice(0, at), item, ...this.items.slice(at)];
    }
    this.stream.text = undefined;
    this.stream.tools.clear();
    this.flush();
    if (stopReason === "refusal") {
      this.fail(t("Couldn't respond."), false);
      return;
    }
    session.inFlight = false;
    const next = session.queued.shift();
    if (next !== undefined) this.turn(session, next);
    else this.status = "waiting";
    this.refresh();
  }

  private schedule(): void {
    this.stream.timer ??= setTimeout(() => {
      this.stream.timer = undefined;
      this.flush();
    }, STREAM_INTERVAL_MS);
  }

  private flush(): void {
    const event: OnboardingChatStreamEvent = {};
    if (this.stream.text !== undefined && this.stream.text.text.trim() !== "") event.text = this.stream.text;
    const calls = [...this.stream.tools.values()];
    const call = calls.at(-1);
    if (call !== undefined) {
      const [surface] = previewSurfaces(this.surfaces, call.json).slice(-1);
      if (surface !== undefined) event.surface = { id: call.id, surface };
    }
    this.init.emit(event);
  }

  private clearPreview(): void {
    this.stream.tools.clear();
    this.flush();
  }

  private closeOpenSurfaces(): void {
    for (const item of this.items) {
      if (item.kind === "surface" && item.state === "open") this.replace(item.id, { ...item, state: "closed" });
    }
  }

  private liveSession(): Session {
    if (this.session === undefined || this.status === "failed") throw new Error(t("The conversation isn't open. Click [Try again]."));
    return this.session;
  }

  private fail(reason: string, close = true): void {
    this.failure = reason;
    this.status = "failed";
    if (this.session !== undefined) {
      this.session.inFlight = false;
      this.session.queued = [];
    }
    if (close) this.closeSession(false);
    this.stream.text = undefined;
    this.stream.tools.clear();
    this.flush();
    this.refresh();
  }

  private closeSession(forget = true): void {
    const session = this.session;
    if (session === undefined) return;
    if (forget) this.session = undefined;
    session.closed = true;
    void session.agent.dismiss().then(() => session.release());
  }

  private push(item: OnboardingChatItem): void {
    this.items = [...this.items, item];
  }

  private replace(id: string, item: OnboardingChatItem): void {
    this.items = this.items.map((each) => (each.id === id ? item : each));
  }

  private nextID(): string {
    this.sequence += 1;
    return `item-${this.sequence}`;
  }
}

function withTimeout<T>(task: Promise<T>, ms: number): Promise<T> {
  return Promise.race([task, new Promise<never>((_, reject) => setTimeout(() => reject(new Error(t("No response"))), ms))]);
}
