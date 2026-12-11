import { SERVER_SESSION_ENV, SESSION_GATE_ENV } from "../../../tools/src/app/protocol.ts";
import { existsSync } from "node:fs";
import { homedir } from "node:os";
import { SESSION_MODE, agentLabel, canonicalModeID, configByCategory, type AgentKind } from "../../../shared/session/agent-protocol.ts";
import { runningBackgroundCount } from "../../../shared/session/background-work.ts";
import { phaseDisplayName, type LiveSessionPhase } from "../../../shared/session/conversation-presentation.ts";
import {
  GateHooks, LiveSessionController, McpHttpEndpoints, ModelCatalog, probeAgentOptions, probePlanUsage, wireSession,
  type AgentConnection, type AgentDefinition, type AgentOptions, type AgentRunResult, type AgentSessionSpec, type Agents, type CarriedConversation,
  type SessionClaims, type SessionOpen, type SessionPreferences,
} from "../../../drivers/index.ts";
import type { EarlierSession } from "../../../shared/session/handoff.ts";
import { newConversationItem } from "../../../shared/session/conversation-model.ts";
import type { PlanUsage } from "../../../shared/session/plan-usage.ts";
import type { CardSection, SessionCardName } from "../../../shared/session/command-card.ts";
import { parseModelKey, type ModelRef } from "../../../shared/session/agent-models.ts";
import type { IntegrationSettings } from "../../../shared/models/integration-settings.ts";
import { EXECUTABLE_SETTING, agentExecutablesKey, followLocalModelURL, headlessRunner, serverAgents } from "../engine/agents.ts";
import { sessionModelMenu } from "./model-menu.ts";
import { FileMention, FileMentionIndex } from "../engine/history/session-history.ts";
import type { TerminalLaunchTarget } from "../../../shared/session/launch-target.ts";
import { ShellProcessRunner, type ProcessRunning } from "../data/process-runner.ts";
import { newID } from "../../../shared/time.ts";
import { errorMessage } from "../../../shared/strings.ts";
import type { BaseServices } from "../host/services.ts";
import type { AppHost, AppModule } from "../host/host.ts";
import {
  SESSIONS_ATTENTION_TOPIC, SESSIONS_INPUT_TOPIC, SESSIONS_LIVE_TOPIC, SESSIONS_MOOD_TOPIC,
  sessionChangesTopic, sessionComposerTopic, sessionItemsTopic, sessionTopic,
  type LiveSessionSummary, type LiveSessionsState, type SessionCloseReply, type SessionHead, type SessionTranscript,
} from "../../../shared/protocol/sessions.ts";
import type { SessionMentionCandidate } from "../../../shared/protocol/sessions.ts";
import type { AttachedSnippet } from "../../../shared/session/attachments.ts";
import { SessionChanges } from "./changes.ts";
import { SessionCheckpoints } from "./checkpoints.ts";
import { thinkingDisplay } from "./desktop-parity.ts";
import { pendingProjectMcpServers } from "./mcp-approval.ts";
import { mcpApprovalRequestID } from "../../../shared/session/pending-interaction.ts";
import { sessionPanel, sessionPanelAction, type PanelContext } from "./panels.ts";
import { cardTitle, pendingCard, planSection, sessionCard, type CardContext } from "./cards.ts";
import { peerMentionSnippet } from "./peer-transcript.ts";
import type { SessionPanel, SessionPanelName, SessionPanelResult } from "../../../shared/session/session-panel.ts";
import type { RewindPoint, RewindPreview, RewindScope, SessionHistoryEntry, SessionSearchHit, SessionSearchResult } from "../../../shared/session/history.ts";
import { enginePackDirectories, isPackOff } from "./packs.ts";
import { mergeContributions, runGates, type SessionExtension, type SessionExtensionContext } from "./extensions.ts";
import { LiveSession, type LiveSessionRequest, type LiveSessionSink } from "./live-session.ts";
import type { LocalCommandTools } from "./local-commands.ts";
import { PromptHistory } from "./prompt-history.ts";
import { PermissionModeMemory } from "./permission-memory.ts";
import { readInputPreferences, watchInputPreferences } from "./input-preferences.ts";
import { SessionAttention } from "./attention.ts";
import { attentionRequest } from "./attention-request.ts";
import { sessionIndicator, sessionMood } from "./mood.ts";
import { registerSessionIntents } from "./intents.ts";
import { turnMcpServer } from "./turn-tools.ts";
import { PreviewService, type PreviewServiceInit } from "./preview.ts";
import { PREVIEW_ALLOWED_TOOLS, PREVIEW_SYSTEM_PROMPT, previewMcpServer } from "./preview-tools.ts";
import { BrowserShim } from "./browser-shim.ts";
import { sendGate } from "./send-gate.ts";
import { SessionTimes, defaultSessionCap, sessionsOverCap } from "./session-times.ts";
import { previewTopic } from "../../../shared/session/preview.ts";
import { TURN_MCP_SERVER, TURN_SYSTEM_PROMPT, UPDATE_PLAN_FULL_NAME, WRAP_UP_FULL_NAME } from "../../../shared/session/turn-box.ts";
import { runInTerminal } from "../data/terminal-launch.ts";
import { SessionShellContext, resolveExecutable as realResolveExecutable } from "./shell-environment.ts";
import { QUIT_RESUME, SleepWatch, pickInterrupted, type InterruptedTurn, type SleepWatchInit, type SleepWatchTarget } from "./auto-continue.ts";
import { serverCliPath, supportDirectory } from "../data/paths.ts";
import { t } from "../../../shared/i18n.ts";

export const SESSION_ENGINE = "sessionEngine";

export interface SessionLaunch {
  agent: AgentKind;
  open?: SessionOpen;
  mode?: string;
  model?: string;
  ownChoices?: boolean;
  workerOf?: string;
  earlier?: readonly EarlierSession[];
  carried?: CarriedConversation;
}

export interface SessionEngineOptions {
  makeConnection?: (spec: AgentSessionSpec, open: SessionOpen) => AgentConnection;
  resumeDelayMs?: number;
  modelProbeDelayMs?: number;
  sleepWatch?: Pick<SleepWatchInit, "now" | "tickMs" | "gapMs" | "graceMs">;
  attentionTiming?: { summaryWaitMs: number; pollMs: number };
  sessionCap?: number;
  preview?: Pick<PreviewServiceInit, "seams" | "timeouts">;
  browserShimRoot?: string;
  shell?: SessionShellContext;
  home?: string;
  claims?: SessionClaims;
  fileIndex?: FileMentionIndex;
  resolveExecutable?: (name: string, path: string | undefined) => string | undefined;
  publishIntervalMs?: number;
  runner?: ProcessRunning;
  changesDebounceMs?: number;
  localTools?: Partial<LocalCommandTools>;
  agyWorkspace?: string;
  probeModels?: boolean;
  probeAgent?: (agent: AgentKind) => Promise<AgentOptions | undefined>;
  modelsChanged?: () => void;
}

export interface TranscriptInput {
  sessionID: string;
  cwd: string;
  agent: AgentKind;
  title?: string;
  earlier?: readonly EarlierSession[];
}

const TRANSCRIPT_CACHE_MS = 120_000;
const TRANSCRIPT_CACHE_SIZE = 4;
const TRANSCRIPT_TIMEOUT_MS = 60_000;

const MODEL_PROBE_DELAY_MS = 3_000;
const SHUTDOWN_DISCARD_MS = 1_000;

export interface SessionSource {
  sessions(): Iterable<LiveSession>;
  request(session: LiveSession, request: LiveSessionRequest): void;
  close(session: LiveSession, options?: { discardWorktree?: boolean }): void;
  closeConfirmation?(session: LiveSession): Promise<string | undefined>;
  beforeShutdown?(): void | LiveSession[];
  interruptedTurns?(): InterruptedTurn[] | Promise<InterruptedTurn[]>;
  outstanding?(session: LiveSession): number;
}

export type SessionPhaseListener = (session: LiveSession, head: SessionHead, previous: LiveSessionPhase["kind"]) => void;

export type LiveExtras = Partial<Pick<LiveSessionsState, "focusedSessionID" | "launchTargets" | "launchTargetsTitle" | "dormant" | "archived">>;

export class SessionEngine implements AppModule {
  readonly name = SESSION_ENGINE;

  private closed = false;
  private resumedAtLaunch = false;
  private probedExecutables: string | undefined;
  private readonly resumeDelayMs: number;
  private readonly modelProbeDelayMs: number;
  readonly sleepWatch: SleepWatch;
  private readonly sources: SessionSource[] = [];
  private readonly extensions = new Map<string, SessionExtension>();
  private enginePacks: string[] = [];
  private packsRoot: string | undefined;
  private liveExtras: (() => LiveExtras) | undefined;
  private readonly runner: ProcessRunning;

  private readonly makeConnection: ((spec: AgentSessionSpec, open: SessionOpen) => AgentConnection) | undefined;
  private readonly shell: SessionShellContext;
  readonly home: string;
  private readonly claims: SessionClaims | undefined;
  private readonly fileIndex: FileMentionIndex;
  private readonly publishIntervalMs: number | undefined;
  private readonly resolveExecutable: (name: string, path: string | undefined) => string | undefined;
  private readonly localTools: LocalCommandTools;
  private readonly promptHistory: PromptHistory;
  readonly permissionModes: PermissionModeMemory;
  private readonly mcp: McpHttpEndpoints;
  readonly agents: Agents;
  readonly models: ModelCatalog;
  private readonly probesModels: boolean;

  readonly changes: SessionChanges;
  readonly checkpoints: SessionCheckpoints;
  private readonly lastPhase = new Map<string, LiveSessionPhase["kind"]>();
  readonly attention: SessionAttention;
  private readonly times = new SessionTimes();
  private readonly ownChoices = new Set<string>();
  private readonly sessionCap: number;
  readonly previews: PreviewService;
  private readonly browserShim: BrowserShim;
  private stopWatchingInput: (() => void) | undefined;
  private readonly transcripts = new Map<string, { at: number; reading: Promise<SessionTranscript> }>();

  private readonly spares = new Set<string>();
  private readonly phaseListeners = new Set<SessionPhaseListener>();

  private readonly sink: LiveSessionSink = {
    head: (session) => {
      if (this.spares.has(session.id)) return;
      const head = session.head();
      this.host.publish(sessionTopic(session.id), head);
      this.noteAttention(session, head);
      this.noteActivity(session, head);
      this.noteChoices(session, head);
      this.publishLive();
    },
    items: (session, patch) => { if (!this.spares.has(session.id)) this.host.emit(sessionItemsTopic(session.id), patch); },
    composer: (session, injection) => { if (!this.spares.has(session.id)) this.host.emit(sessionComposerTopic(session.id), injection); },
    request: (session, request) => this.owner(session)?.request(session, request),
  };

  constructor(private readonly host: AppHost, options: SessionEngineOptions = {}) {
    this.makeConnection = options.makeConnection;
    this.home = options.home ?? homedir();
    this.resumeDelayMs = options.resumeDelayMs ?? 1_500;
    this.modelProbeDelayMs = options.modelProbeDelayMs ?? MODEL_PROBE_DELAY_MS;
    this.sleepWatch = new SleepWatch({
      ...options.sleepWatch,
      sessions: () => this.allSessions().filter((session) => session.isRunning).map((session) => sleepTarget(session, (run) => this.host.clients.whenAttended(run))),
    });
    this.shell = options.shell ?? new SessionShellContext();
    this.claims = options.claims;
    this.fileIndex = options.fileIndex ?? new FileMentionIndex();
    this.publishIntervalMs = options.publishIntervalMs;
    this.resolveExecutable = options.resolveExecutable ?? realResolveExecutable;
    followLocalModelURL(() => this.host.settings.localModelURL);
    this.agents = serverAgents(options.agyWorkspace);
    this.probesModels = options.probeModels === true;
    const runner = options.runner ?? new ShellProcessRunner();
    this.runner = runner;
    this.changes = new SessionChanges({
      runner,
      publish: (sessionID, state) => this.host.publish(sessionChangesTopic(sessionID), state),
      ...(options.changesDebounceMs !== undefined ? { debounceMs: options.changesDebounceMs } : {}),
    });
    this.checkpoints = new SessionCheckpoints(runner);
    this.promptHistory = PromptHistory.at(this.home);
    this.permissionModes = new PermissionModeMemory(host.store);
    this.models = new ModelCatalog({
      agents: this.agents,
      probe: options.probeAgent ?? ((agent) => this.probeAgent(agent)),
      restore: () => this.permissionModes.catalog(),
      persist: (entry) => this.permissionModes.rememberCatalog(entry),
      changed: () => {
        for (const session of this.allSessions()) session.modelsChanged();
        options.modelsChanged?.();
      },
    });
    this.sessionCap = options.sessionCap ?? defaultSessionCap();
    this.mcp = McpHttpEndpoints.shared;
    this.previews = new PreviewService({
      publish: (sessionID, state) => this.host.publish(previewTopic(sessionID), state),
      environment: () => this.environment(),
      ...options.preview,
    });
    this.browserShim = new BrowserShim({
      openPreview: (sessionID, url) => this.previews.open(sessionID, url),
      openExternal: (url) => { void new ShellProcessRunner().run("/usr/bin/open", [url]).catch(() => undefined); },
      ...(options.browserShimRoot !== undefined ? { root: options.browserShimRoot } : {}),
    });
    this.attention = new SessionAttention({
      levels: () => this.host.settings.sessionNotifications,
      publish: (state) => {
        this.host.publish(SESSIONS_ATTENTION_TOPIC, state);
        this.publishMood();
      },
      notify: (notice) => this.host.notifier.sessionAttention({ title: notice.title, body: notice.body, sessionID: notice.sessionID }),
      retract: (sessionID) => this.host.notifier.retractSession(sessionID),
      ...options.attentionTiming,
    });
    this.localTools = {
      home: this.home,
      runner: new ShellProcessRunner(),
      environment: () => this.environment(),
      openTerminal: (command) => runInTerminal(command),
      resolve: (name, environment) => this.resolveExecutable(name, environment.PATH),
      ...options.localTools,
    };
    registerSessionIntents(host, this);
  }

  assembled(services: BaseServices): void {
    this.shell.invalidate();
    this.enginePacks = enginePackDirectories(services.packsRoot);
    this.packsRoot = services.packsRoot;
    this.publishLive();
    this.publishInput();
    this.host.publish(SESSIONS_ATTENTION_TOPIC, this.attention.state());
    this.stopWatchingInput ??= watchInputPreferences(this.home, () => this.publishInput());
    this.sleepWatch.start();
    const executables = agentExecutablesKey(this.host.settings);
    if (this.resumedAtLaunch && executables !== this.probedExecutables) void this.models.refresh();
    this.probedExecutables = executables;
    if (!this.resumedAtLaunch) {
      this.resumedAtLaunch = true;
      const probe = setTimeout(() => { if (!this.closed) void this.models.refresh(); }, this.modelProbeDelayMs);
      probe.unref?.();
      const timer = setTimeout(() => this.host.clients.whenAttended(() => void this.resumeInterruptedTurns()), this.resumeDelayMs);
      timer.unref?.();
    }
  }

  async resumeInterruptedTurns(): Promise<void> {
    if (this.closed) return;
    const turns = (await Promise.all(this.sources.map(async (source) => {
      try {
        return (await source.interruptedTurns?.()) ?? [];
      } catch {
        return [];
      }
    }))).flat();
    const { resume, dismiss } = pickInterrupted(turns, Date.now());
    for (const turn of dismiss) {
      try {
        turn.dismiss();
      } catch {
      }
    }
    for (const turn of resume) {
      if (this.closed) return;
      try {
        await turn.resume({ prompt: QUIT_RESUME.prompt, display: QUIT_RESUME.display });
      } catch {
      }
    }
  }

  publishInput(): void {
    if (this.closed) return;
    this.host.publish(SESSIONS_INPUT_TOPIC, readInputPreferences(this.home));
  }

  reload(): void {
    this.publishLive();
  }

  async shutdown(): Promise<void> {
    this.closed = true;
    const sessions: LiveSession[] = [];
    for (const source of this.sources) {
      try {
        sessions.push(...(source.beforeShutdown?.() ?? []));
      } catch {
      }
    }
    this.attention.shutdown();
    this.previews.shutdown();
    this.sleepWatch.stop();
    this.browserShim.close();
    this.stopWatchingInput?.();
    this.stopWatchingInput = undefined;
    sessions.push(...this.allSessions());
    let timer: ReturnType<typeof setTimeout> | undefined;
    await Promise.race([
      Promise.allSettled(sessions.map((session) => session.closeBlank())),
      new Promise<void>((resolve) => { timer = setTimeout(resolve, SHUTDOWN_DISCARD_MS); }),
    ]);
    clearTimeout(timer);
    for (const session of sessions) session.terminateNow();
  }

  attach(source: SessionSource): void {
    this.sources.push(source);
  }

  decorateLive(extras: () => LiveExtras): void {
    this.liveExtras = extras;
  }

  allSessions(): LiveSession[] {
    return this.sources.flatMap((source) => [...source.sessions()]);
  }

  session(id: string): LiveSession | undefined {
    return this.allSessions().find((session) => session.id === id);
  }

  activity(id: string): { createdAt?: number; activeAt?: number } {
    return this.times.activity(id);
  }

  need(id: string): LiveSession {
    const session = this.session(id);
    if (session === undefined) throw new Error(t("Couldn't find the session. It may already be closed."));
    return session;
  }

  private owner(session: LiveSession): SessionSource | undefined {
    return this.sources.find((source) => [...source.sessions()].includes(session));
  }

  async close(id: string, discardWorktree: boolean): Promise<SessionCloseReply> {
    const session = this.session(id);
    if (session === undefined) return null;
    const owner = this.owner(session);
    if (!discardWorktree) {
      const confirmation = await owner?.closeConfirmation?.(session);
      if (confirmation !== undefined) return { confirmation };
    }
    owner?.close(session, { discardWorktree });
    return null;
  }

  async resumableHistory(id: string): Promise<SessionHistoryEntry[]> {
    const session = this.need(id);
    const excluding = new Set<string>();
    for (const candidate of this.allSessions()) {
      const sessionID = candidate.sessionID;
      if (candidate.isRunning && sessionID !== undefined) excluding.add(sessionID);
    }
    return session.resumableHistory(excluding);
  }

  async searchSessions(query: string, directory?: string, limit = 40): Promise<SessionSearchResult> {
    const wanted = directory === undefined ? limit : limit * 5;
    const inScope = (cwd: string | undefined): boolean => directory === undefined || (cwd !== undefined && (cwd === directory || cwd.startsWith(`${directory}/`)));
    const results = await Promise.all(
      this.agents.all().map((definition) =>
        definition.history?.search(query, { home: this.home, limit: wanted }).catch((): SessionSearchResult => ({ hits: [] }))
          ?? Promise.resolve<SessionSearchResult>({ hits: [] }),
      ),
    );
    const seen = new Set<string>();
    const hits: SessionSearchHit[] = [];
    let partial = false;
    for (const result of results) {
      if (result.partial === true) partial = true;
      for (const hit of result.hits) {
        if (seen.has(hit.sessionID) || !inScope(hit.cwd)) continue;
        seen.add(hit.sessionID);
        hits.push(hit);
      }
    }
    hits.sort((lhs, rhs) => rhs.modifiedAt - lhs.modifiedAt);
    return { hits: hits.slice(0, limit), ...(partial ? { partial: true } : {}) };
  }

  latestSessionIn(cwd: string, excluding: ReadonlySet<string>): SessionHistoryEntry | undefined {
    let best: { entry: SessionHistoryEntry; time: number } | undefined;
    for (const definition of this.agents.all()) {
      const entry = definition.history?.latestIn(cwd, { home: this.home, excluding });
      if (entry === undefined) continue;
      const time = entry.updatedAt === undefined ? 0 : Date.parse(entry.updatedAt);
      const valid = Number.isNaN(time) ? 0 : time;
      if (best === undefined || valid > best.time) best = { entry, time: valid };
    }
    return best?.entry;
  }

  private async panelContext(id: string): Promise<PanelContext> {
    const session = this.need(id);
    const environment = await this.environment();
    const definition = this.agents.get(session.agent);
    const usage = definition.usage;
    return {
      session, definition, home: this.home, environment, runner: this.runner,
      executable: this.executable(session.agent, environment) ?? this.host.settings[EXECUTABLE_SETTING[session.agent]],
      ...(usage?.plan === true ? { planUsage: () => this.probePlanUsage(definition) } : {}),
      ...(usage?.localTokens !== undefined ? { localUsage: () => usage.localTokens!(this.home) } : {}),
    };
  }

  private async probePlanUsage(definition: AgentDefinition): Promise<PlanUsage | undefined> {
    const environment = await this.environment();
    const executable = this.executable(definition.kind, environment);
    if (executable === undefined) return undefined;
    return probePlanUsage({
      definition, spec: { cwd: supportDirectory(), env: { ...environment }, executable },
      ...(this.makeConnection !== undefined ? { connection: this.makeConnection } : {}),
    });
  }

  async showCard(session: LiveSession, name: SessionCardName, command: string): Promise<void> {
    const id = `card-${newID()}`;
    session.controller.showCard(id, pendingCard(name, command));
    try {
      const context: CardContext = { ...await this.panelContext(session.id), promptActivity: (since) => this.promptHistory.activity(since) };
      session.controller.showCard(id, await sessionCard(context, name, command));
    } catch (error) {
      session.controller.showCard(id, {
        command, title: cardTitle(name), sections: [], empty: t("Couldn't load · {error}", { error: errorMessage(error) }),
      });
    }
  }

  async planMeters(id: string): Promise<CardSection | null> {
    return await planSection(await this.panelContext(id)) ?? null;
  }

  async panel(id: string, name: SessionPanelName, row?: string, argument?: string): Promise<SessionPanel> {
    return sessionPanel(await this.panelContext(id), name, row, argument);
  }

  async panelAction(id: string, name: SessionPanelName, rowID: string): Promise<SessionPanelResult> {
    return sessionPanelAction(await this.panelContext(id), name, rowID);
  }

  readTranscript(input: TranscriptInput): Promise<SessionTranscript> {
    const live = this.allSessions().find((session) => session.sessionID === input.sessionID);
    if (live !== undefined) return Promise.resolve({ head: live.head(), items: live.itemsSnapshot().items });
    const now = Date.now();
    for (const [key, entry] of this.transcripts) if (now - entry.at > TRANSCRIPT_CACHE_MS) this.transcripts.delete(key);
    const cached = this.transcripts.get(input.sessionID);
    if (cached !== undefined) return cached.reading;
    const reading = this.loadTranscript(input);
    this.transcripts.set(input.sessionID, { at: now, reading });
    while (this.transcripts.size > TRANSCRIPT_CACHE_SIZE) this.transcripts.delete(this.transcripts.keys().next().value!);
    reading.catch(() => { if (this.transcripts.get(input.sessionID)?.reading === reading) this.transcripts.delete(input.sessionID); });
    return reading;
  }

  private async loadTranscript(input: TranscriptInput): Promise<SessionTranscript> {
    const environment = await this.environment();
    const executable = this.executable(input.agent, environment) ?? this.host.settings[EXECUTABLE_SETTING[input.agent]];
    const cwd = existsSync(input.cwd) ? input.cwd : this.home;
    const definition = this.agents.get(input.agent);
    const spec: AgentSessionSpec = {
      agent: input.agent, cwd, env: { ...environment }, executable, packs: [], mcpServers: [], additionalDirectories: [], bare: true,
      thinkingDisplay: thinkingDisplay(definition, { home: this.home, cwd }),
    };
    const reading: SessionOpen = { kind: "resume", sessionID: input.sessionID, replay: true };
    const recorded = definition.sessions({ home: this.home }).read(input.sessionID, cwd);
    const controller = new LiveSessionController({
      id: newID(),
      start: {
        agent: definition, spec, open: reading,
        ...(recorded === undefined && this.makeConnection !== undefined ? { connection: this.makeConnection(spec, reading) } : {}),
      },
      ...(this.claims !== undefined ? { claims: this.claims } : {}),
    });
    this.carryInto(controller, input);
    const transcript = (): SessionTranscript => {
      const target: TerminalLaunchTarget = { kind: "home", label: input.title ?? "", directory: cwd };
      const session = new LiveSession({ target, controller, sink: { head: () => undefined, items: () => undefined, composer: () => undefined, request: () => undefined } });
      if (input.title !== undefined && input.title !== "") session.customTitle = input.title;
      return { head: { ...session.head(), phase: { kind: "exited", code: 0 } }, items: [...controller.snapshot.items] };
    };
    if (recorded !== undefined) {
      controller.replayRecorded(recorded);
      return transcript();
    }
    controller.start();
    try {
      const deadline = Date.now() + TRANSCRIPT_TIMEOUT_MS;
      for (;;) {
        const status = controller.snapshot.status;
        if (status.exitCode !== undefined) {
          const reason = controller.snapshot.items.flatMap((item) => (item.content.kind === "notice" && item.content.notice.kind === "error" ? [item.content.notice.text] : [])).at(-1);
          throw new Error(reason ?? t("Couldn't read the earlier conversation."));
        }
        if (controller.snapshot.replaying !== true && this.loaded(controller)) break;
        if (Date.now() > deadline) throw new Error(t("Reading the earlier conversation is taking too long."));
        await new Promise((resolve) => setTimeout(resolve, 20));
      }
      return transcript();
    } finally {
      void controller.close();
    }
  }

  private loaded(controller: LiveSessionController): boolean {
    const status = controller.snapshot.status;
    return status.sessionID !== undefined && status.isStarting !== true;
  }

  sideQuestion(session: LiveSession, question: string): Promise<string> {
    return session.controller.sideQuestion(question);
  }

  async consult(input: { agent: AgentKind; model?: string; prompt: string; systemPrompt: string; timeoutSeconds: number }): Promise<AgentRunResult> {
    const environment = await this.environment();
    const executable = this.executable(input.agent, environment) ?? this.host.settings[EXECUTABLE_SETTING[input.agent]];
    if (executable.trim() === "") throw new Error(`${agentLabel(input.agent)} 실행 파일이 설정에 없습니다.`);
    const makeConnection = this.makeConnection;
    const runner = headlessRunner({
      agents: this.agents, environment: () => this.environment(), resolveExecutable: this.resolveExecutable,
      ...(makeConnection !== undefined ? { connection: (run) => makeConnection(run, { kind: "new" }) } : {}),
    });
    return runner.run({
      runID: `consult-${newID()}`, executable, timeout: input.timeoutSeconds,
      plan: {
        agent: input.agent, prompt: input.prompt,
        model: input.model ?? this.permissionModes.config(input.agent).model ?? "",
        builtinTools: [], pluginDirs: [], addDirs: [], appendSystemPrompt: input.systemPrompt,
      },
    });
  }

  async rewindPoints(id: string): Promise<RewindPoint[]> {
    const session = this.need(id);
    return session.rewindPoints(await this.checkpoints.pointIDs(id));
  }

  async rewindPreview(id: string, itemID: string): Promise<RewindPreview> {
    const session = this.need(id);
    const own = await this.checkpoints.preview(id, itemID);
    if (own !== undefined) return session.rewindPreview(itemID, own);
    const agent = await session.agentRewindPreview(itemID);
    return session.rewindPreview(itemID, agent?.changes, agent?.stat);
  }

  async rewind(id: string, itemID: string, scope: RewindScope): Promise<void> {
    const session = this.need(id);
    if (scope !== "conversation") {
      if (session.model.status.isTurnActive) session.interrupt();
      const changes = (await this.checkpoints.pointIDs(id)).has(itemID)
        ? await this.checkpoints.restore(id, itemID)
        : await session.agentRewind(itemID);
      this.changes.touch(id);
      if (scope === "code") session.codeRewound(changes);
    }
    if (scope !== "code") session.rewindConversation(itemID);
  }

  peerCandidates(id: string, query: string): SessionMentionCandidate[] {
    const self = this.need(id);
    const wanted = query.trim().toLowerCase();
    return this.allSessions()
      .filter((session) => session.id !== self.id && session.isRunning && session.hasConversation)
      .filter((session) => wanted === "" || session.title().toLowerCase().includes(wanted) || session.launchTarget.label.toLowerCase().includes(wanted))
      .sort((lhs, rhs) => (this.activity(rhs.id).activeAt ?? 0) - (this.activity(lhs.id).activeAt ?? 0))
      .slice(0, wanted === "" ? 3 : 8)
      .map((session) => ({ id: session.id, title: session.title(), detail: `${session.launchTarget.label} · ${phaseDisplayName(session.phase)}` }));
  }

  peerSnippet(id: string, peerID: string): AttachedSnippet {
    this.need(id);
    const peer = this.session(peerID);
    if (peer === undefined || peer.id === id) throw new Error(t("Couldn't find that session."));
    return peerMentionSnippet(peer);
  }

  async fileCandidates(id: string, query: string): Promise<string[]> {
    const session = this.need(id);
    return FileMention.rank(query, await this.fileIndex.files(session.cwd));
  }

  gate(key: string, agent: AgentKind, payload: unknown): unknown {
    return GateHooks.shared.answer(key, agent, payload);
  }

  private summary(session: LiveSession): LiveSessionSummary {
    const phase = session.phase;
    const backgroundRunning = runningBackgroundCount(session.model) + this.outstanding(session);
    return {
      id: session.id,
      title: session.title(),
      target: session.launchTarget,
      agent: session.agent,
      ...(session.workerOf !== undefined ? { parentID: session.workerOf } : {}),
      ...(session.pid !== undefined ? { pid: session.pid } : {}),
      isRunning: session.isRunning,
      phase,
      phaseLabel: phaseDisplayName(phase),
      ...(session.startError !== undefined ? { startError: session.startError } : {}),
      pendingCount: session.model.pending.length,
      ...(backgroundRunning > 0 ? { backgroundRunning } : {}),
    };
  }

  private noteAttention(session: LiveSession, head: SessionHead): void {
    const next = head.phase.kind;
    const previous = this.lastPhase.get(session.id);
    if (next === "exited") this.lastPhase.delete(session.id);
    else this.lastPhase.set(session.id, next);
    if (previous === undefined || previous === next) return;
    if (next === "working" || next === "exited") this.attention.cancel(session.id);
    const request = attentionRequest(session, head, previous);
    if (request !== undefined) this.attention.raise(request);
    for (const listener of this.phaseListeners) {
      try {
        listener(session, head, previous);
      } catch {
      }
    }
  }

  onPhaseChange(listener: SessionPhaseListener): () => void {
    this.phaseListeners.add(listener);
    return () => { this.phaseListeners.delete(listener); };
  }

  outstanding(session: LiveSession): number {
    return this.owner(session)?.outstanding?.(session) ?? 0;
  }

  private noteActivity(session: LiveSession, head: SessionHead): void {
    if (!this.times.note(session.id, head)) return;
    this.changes.touch(session.id);
  }

  private noteChoices(session: LiveSession, head: SessionHead): void {
    const status = head.status;
    if (status.sessionID === undefined || status.isStarting === true) return;
    this.models.observe(session.agent, status.configOptions, session);
    if (status.permissionMode !== undefined) {
      this.permissionModes.remember(PermissionModeMemory.key(session.launchTarget, session.agent), status.permissionMode);
    }
    if (!this.ownChoices.has(session.id) && (status.model !== undefined || status.effort !== undefined)) {
      this.permissionModes.rememberConfig(session.agent, {
        ...(status.model !== undefined ? { model: status.model } : {}),
        ...(status.effort !== undefined ? { effort: status.effort } : {}),
      });
    }
  }

  private enforceSessionCap(keep: LiveSession): void {
    for (const session of sessionsOverCap(this.allSessions(), keep, this.sessionCap, this.times, (candidate) => this.outstanding(candidate) > 0)) {
      session.addNotice({
        kind: "info",
        text: t("Too many sessions are open at once, so this idle session was stopped. Continue to pick up the same conversation."),
      });
      void session.close();
    }
  }

  publishLive(): void {
    if (this.closed) return;
    const sessions = this.allSessions();
    const ids = new Set(sessions.map((session) => session.id));
    for (const session of sessions) this.changes.track(session.id, session.launchTarget.directory);
    this.changes.retain(ids);
    this.checkpoints.retain(ids);
    this.attention.retain(ids);
    this.times.retain(ids);
    this.previews.retain(ids);
    for (const extension of this.extensions.values()) {
      try {
        extension.retain?.(ids);
      } catch {
      }
    }
    const state: LiveSessionsState = {
      sessions: sessions.map((session) => this.summary(session)),
      launchTargets: [],
      dormant: [],
      ...this.liveExtras?.(),
    };
    this.host.publish(SESSIONS_LIVE_TOPIC, state);
    this.publishMood();
  }

  private publishMood(): void {
    if (this.closed) return;
    const sessions = this.allSessions().map((session) => ({ id: session.id, indicator: sessionIndicator(session) }));
    this.host.publish(SESSIONS_MOOD_TOPIC, sessionMood(sessions, new Set(this.attention.state().unseen)));
  }

  async createSession(input: { target: TerminalLaunchTarget; launch: SessionLaunch; spare?: boolean }): Promise<LiveSession> {
    if (this.closed) throw new Error(t("The app is quitting, so no new session will start."));
    const { target, launch } = input;
    const id = newID();
    const cwd = target.directory;
    const agent = launch.agent;
    const definition = this.agents.get(agent);
    const environment = await this.environment();
    const settings = this.host.settings;
    const executable = this.executable(agent, environment) ?? settings[EXECUTABLE_SETTING[agent]];
    this.previews.track(id, cwd);
    const context: SessionExtensionContext = {
      sessionID: id, cwd,
      ...(target.worktreeOf !== undefined ? { worktreeOf: target.worktreeOf } : {}),
      ...(launch.workerOf !== undefined ? { workerOf: launch.workerOf } : {}),
    };
    const contributed = [...this.extensions.values()].map((extension) => extension.contribute(context));
    const turnBox = contributed.every((contribution) => contribution.turnBox !== false);
    const merged = mergeContributions([
      ...(this.enginePacks.length > 0 ? [{ pluginDirs: this.enginePacks }] : []),
      ...contributed,
      { gates: [sendGate()] },
      ...(turnBox ? [{ mcpServers: { [TURN_MCP_SERVER]: turnMcpServer([]) }, autoAllow: [UPDATE_PLAN_FULL_NAME, WRAP_UP_FULL_NAME], systemPrompt: TURN_SYSTEM_PROMPT }] : []),
      { mcpServers: { preview: previewMcpServer(id, this.previews) }, autoAllow: PREVIEW_ALLOWED_TOOLS, systemPrompt: PREVIEW_SYSTEM_PROMPT },
    ]);
    const packs = merged.pluginDirs.filter((path) => !isPackOff(path, this.packsRoot, settings.packsOff));
    const env: Record<string, string> = {
      ...environment, ...merged.environment,
      SOGUEM_CLI_APP_HOME: supportDirectory(),
      ...(environment.SOGUEM_CLI_BIN ? {} : cliExecutable()),
      [SERVER_SESSION_ENV]: "1",
      [SESSION_GATE_ENV]: id,
      ...this.browserShim.environment(id),
    };
    let controller: LiveSessionController | undefined;
    const wiring = wireSession({
      key: id, env, servers: merged.mcpServers, endpoints: this.mcp, resolveExecutable: this.resolveExecutable,
      gate: {
        judge: (call) => runGates(merged.gates, call),
        asked: (call, reason) => controller?.noteGuard(call.toolName, typeof call.input.command === "string" ? call.input.command : undefined, reason),
        passed: (call) => controller?.notePassed(call.toolName, typeof call.input.command === "string" ? call.input.command : undefined),
        mode: () => controller?.session.mode,
      },
    });
    const remembered = this.permissionModes.config(agent);
    const mode = launch.mode ?? this.permissionModes.mode(PermissionModeMemory.key(target, agent));
    const own = launch.ownChoices === true;
    const model = own ? launch.model : launch.model ?? remembered.model;
    const spec: AgentSessionSpec = {
      agent, cwd, env, executable, packs, additionalDirectories: [], ...wiring.spec,
      systemPromptAppend: merged.systemPrompt.join("\n\n"),
      thinkingDisplay: thinkingDisplay(definition, { home: this.home, cwd }),
      ...(mode !== undefined && canonicalModeID(mode) === SESSION_MODE.bypass ? { skipPermissions: true } : {}),
    };
    const preferences: SessionPreferences = {
      ...(mode !== undefined ? { mode } : {}),
      ...(model !== undefined ? { model } : {}),
      ...(!own && remembered.effort !== undefined ? { effort: remembered.effort } : {}),
    };
    const autoAllow = (name: string, input: unknown): boolean =>
      merged.autoAllow.has(name) || merged.autoAllowWhen.some((when) => when(name, input));
    const makeConnection = this.makeConnection;
    const live = new LiveSessionController({
      id: newID(),
      start: {
        agent: definition, spec, preferences, autoAllow,
        ...(launch.open !== undefined ? { open: launch.open } : {}),
        ...(makeConnection !== undefined ? { connection: makeConnection(spec, launch.open ?? { kind: "new" }) } : {}),
      },
      ...(this.claims !== undefined ? { claims: this.claims } : {}),
      onUserTurn: (itemID) => void this.checkpoints.capture(id, cwd, itemID),
      runner: headlessRunner({
        agents: this.agents, environment: () => this.environment(), resolveExecutable: this.resolveExecutable,
        ...(makeConnection !== undefined ? { connection: (run) => makeConnection(run, { kind: "new" }) } : {}),
      }),
      beforeSend: () => { for (const gate of merged.gates) gate.turnStarted?.(); },
      cli: (argv) => this.runner.run(executable, argv, { currentDirectory: cwd, environment: { ...environment }, timeout: 30 }),
      sessionServers: wiring.servers,
    });
    controller = live;
    wiring.bindAnnounced((name) => live.announced(name));
    void live.exited.then(() => wiring.release());
    this.carryInto(live, launch);
    const session = new LiveSession({
      id, target, controller: live, sink: this.sink,
      ...(launch.workerOf !== undefined ? { workerOf: launch.workerOf } : {}),
      ...(launch.earlier !== undefined && launch.earlier.length > 0 ? { earlier: launch.earlier } : {}),
      ...(this.publishIntervalMs !== undefined ? { publishIntervalMs: this.publishIntervalMs } : {}),
      localTools: this.localTools,
      promptHistory: this.promptHistory,
      onInputPreferencesChanged: () => this.publishInput(),
      onTurnSent: () => { for (const gate of merged.gates) gate.turnStarted?.(); },
      sideQuestion: (live, question) => this.sideQuestion(live, question),
      showCard: (live, card, command) => void this.showCard(live, card, command),
      models: {
        menu: (live) => sessionModelMenu({ agents: this.agents, catalog: this.models, agent: live.agent, status: live.model.status }),
        resolve: (value, live) => this.resolveModel(value, live.agent),
        chosen: (ref) => { if (!own) this.permissionModes.rememberAgent(ref.agent); },
      },
    });
    if (own) {
      this.ownChoices.add(session.id);
      void live.exited.then(() => this.ownChoices.delete(session.id));
    }
    if (input.spare === true) {
      this.spares.add(session.id);
      void live.exited.then(() => this.spares.delete(session.id));
      return session;
    }
    this.enqueueProjectMcpApprovals(session);
    this.times.launched(session.id);
    setTimeout(() => this.enforceSessionCap(session), 0);
    return session;
  }

  private carryInto(controller: LiveSessionController, launch: Pick<SessionLaunch, "earlier" | "carried">): void {
    if (launch.carried !== undefined) {
      controller.carry(launch.carried);
      return;
    }
    for (const earlier of launch.earlier ?? []) {
      let recorded: ReturnType<ReturnType<AgentDefinition["sessions"]>["read"]>;
      try {
        recorded = this.agents.get(earlier.agent).sessions({ home: this.home }).read(earlier.sessionID, earlier.cwd);
      } catch {
        recorded = undefined;
      }
      if (recorded !== undefined) {
        controller.carryRecorded(recorded);
        continue;
      }
      controller.carry({
        items: [newConversationItem({
          id: `earlier-${earlier.sessionID}`,
          content: {
            kind: "notice",
            notice: {
              kind: "info",
              text: t("Couldn't read the conversation from before the model change ({agent}).", { agent: agentLabel(earlier.agent) }),
            },
          },
        })],
      });
    }
  }

  inherit(from: LiveSession, to: LiveSession): void {
    this.times.inherit(from.id, to.id);
    this.checkpoints.inherit(from.id, to.id);
  }

  private enqueueProjectMcpApprovals(session: LiveSession): void {
    const servers = pendingProjectMcpServers(session.controller.definition, { home: this.home, cwd: session.cwd });
    for (const server of servers) {
      session.controller.addPending({ kind: "mcpApproval", requestID: mcpApprovalRequestID(server), server });
    }
  }

  adopt(session: LiveSession): void {
    if (!this.spares.delete(session.id)) return;
    this.previews.track(session.id, session.launchTarget.directory);
    this.enqueueProjectMcpApprovals(session);
    this.times.launched(session.id);
    this.sink.head(session);
    setTimeout(() => this.enforceSessionCap(session), 0);
  }

  spareSignature(target: TerminalLaunchTarget, agent: AgentKind): string {
    const settings = this.host.settings;
    return JSON.stringify([agent, target.directory, settings[EXECUTABLE_SETTING[agent]], settings.packsOff, this.packsRoot ?? "", [...this.extensions.keys()]]);
  }

  sparePreferences(target: TerminalLaunchTarget, agent: AgentKind): SessionPreferences {
    const remembered = this.permissionModes.config(agent);
    const mode = this.permissionModes.mode(PermissionModeMemory.key(target, agent));
    return {
      ...(mode !== undefined ? { mode } : {}),
      ...(remembered.model !== undefined ? { model: remembered.model } : {}),
      ...(remembered.effort !== undefined ? { effort: remembered.effort } : {}),
    };
  }

  alignSpare(session: LiveSession, preferences: SessionPreferences): void {
    const status = session.controller.snapshot.status;
    const offered = (category: string, value: string): boolean =>
      configByCategory(status.configOptions, category)?.options.some((choice) => choice.value === value) === true;
    if (preferences.model !== undefined && status.model !== preferences.model && offered("model", preferences.model)) session.controller.setModel(preferences.model);
    if (preferences.effort !== undefined && status.effort !== preferences.effort && offered("thought_level", preferences.effort)) session.controller.setEffort(preferences.effort);
    if (preferences.mode !== undefined && status.permissionMode !== preferences.mode && status.modes.some((mode) => mode.id === preferences.mode)) {
      session.setPermissionMode(preferences.mode);
    }
  }

  private executable(agent: AgentKind, environment: Readonly<Record<string, string>>): string | undefined {
    return this.resolveExecutable(this.host.settings[EXECUTABLE_SETTING[agent]], environment.PATH);
  }

  async defaultAgent(): Promise<AgentKind> {
    const environment = await this.environment();
    const kinds = this.agents.all().map((definition) => definition.kind);
    const remembered = this.permissionModes.lastAgent();
    const wanted = remembered !== undefined && kinds.includes(remembered) ? remembered : kinds[0]!;
    if (this.executable(wanted, environment) !== undefined) return wanted;
    return kinds.find((kind) => this.executable(kind, environment) !== undefined) ?? wanted;
  }

  resolveModel(value: string, prefer: AgentKind): ModelRef {
    const keyed = parseModelKey(value);
    if (keyed !== undefined) return keyed;
    return { agent: this.models.agentOf(value, prefer) ?? prefer, model: value };
  }

  private async probeAgent(agent: AgentKind): Promise<AgentOptions | undefined> {
    if (!this.probesModels) return undefined;
    const environment = await this.environment();
    const executable = this.executable(agent, environment);
    if (executable === undefined) return undefined;
    return probeAgentOptions({ definition: this.agents.get(agent), spec: { cwd: supportDirectory(), env: { ...environment }, executable } });
  }

  extend(extension: SessionExtension): void {
    this.extensions.set(extension.name, extension);
  }

  unextend(name: string): void {
    this.extensions.delete(name);
  }

  environment(): Promise<Readonly<Record<string, string>>> {
    return this.shell.environment();
  }

  claudePath(executable: string, environment: Readonly<Record<string, string>>): string | undefined {
    return this.resolveExecutable(executable, environment.PATH);
  }
}

export function install(host: AppHost, options: SessionEngineOptions = {}): SessionEngine {
  return new SessionEngine(host, options);
}

function sleepTarget(session: LiveSession, whenAttended: (run: () => void) => void = (run) => run()): SleepWatchTarget {
  return {
    id: session.id,
    turnStartedAt: () => {
      const { status } = session.model;
      return status.isTurnActive ? (status.turnStartedAt ?? 0) : undefined;
    },
    revision: () => session.model.revision,
    waiting: () => {
      const model = session.model;
      return model.pending.length > 0 || model.queued.length > 0
        || model.items.some((item) => item.content.kind === "tool" && item.content.call.state === "running");
    },
    continueAfterSleep: () => whenAttended(() => session.continueAfterSleep()),
  };
}

function cliExecutable(): { SOGUEM_CLI_BIN?: string } {
  const path = serverCliPath();
  return existsSync(path) ? { SOGUEM_CLI_BIN: path } : {};
}
