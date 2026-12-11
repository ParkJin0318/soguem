import { existsSync, realpathSync, statSync } from "node:fs";
import { isAbsolute, resolve } from "node:path";
import type { BranchCarry, CarriedConversation, SessionOpen } from "../../../drivers/index.ts";
import type { ComposerInjection, SessionCloseReply } from "../../../shared/protocol/sessions.ts";
import type { ModelRef } from "../../../shared/session/agent-models.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { LEGACY_AGENT_KIND, agentLabel, type AgentKind } from "../../../shared/session/agent-protocol.ts";
import { hasOwnUserTurn } from "../../../shared/session/conversation-model.ts";
import type { TerminalLaunchTarget } from "../../../shared/session/launch-target.ts";
import { ClaudeSessionSoguem } from "../../core/engine/terminal/claude-session-registry.ts";
import { TerminalLaunchTargets } from "../../core/engine/terminal/terminal-launch.ts";
import type { AppHost } from "../../core/host/host.ts";
import type { SessionPlaceInput } from "../../core/host/seams.ts";
import type { InterruptedTurn } from "../../core/session/auto-continue.ts";
import type { SessionEngine } from "../../core/session/engine.ts";
import type { LiveSession, LiveSessionRequest } from "../../core/session/live-session.ts";
import { conversationHandoff, isHandoff, switchNotice, type EarlierSession } from "../../../shared/session/handoff.ts";
import type { SpawnedTasks } from "./spawn-tasks.ts";
import type { OpenWorkerInput } from "./workers.ts";
import type { TabRecords } from "./tab-records.ts";
import type { TabWorktrees, WorktreeUser } from "./tab-worktrees.ts";
import { t } from "../../../shared/i18n.ts";

export interface OpenTabInput {
  agent?: AgentKind;
  resumeSessionID?: string;
  fork?: SessionOpen;
  initialPrompt?: string;
  automatic?: { display: string };
  permissionMode?: string;
  model?: string;
  ownChoices?: boolean;
  background?: boolean;
  workerOf?: string;
  earlier?: readonly EarlierSession[];
  carried?: CarriedConversation;
}

export interface SessionTabsInit {
  host: AppHost;
  engine: SessionEngine;
  records: TabRecords;
  worktrees: TabWorktrees;
  spawned: SpawnedTasks;
  publish: () => void;
  prewarm?: { delayMs: number };
  workers?: {
    parentSessionOf(workerID: string): string | undefined;
    relink(worker: LiveSession, parentSessionID: string): void;
    succeed(from: LiveSession, to: LiveSession): void;
  };
}

const SPARE_IDLE_MS = 15 * 60_000;

interface SpareTab {
  session: LiveSession;
  directory: string;
  agent: AgentKind;
  signature: string;
  preferences: string;
  expiry: ReturnType<typeof setTimeout>;
}

export class SessionTabs {
  private tab: LiveSession[] = [];
  private focusedSessionID: string | undefined;

  private launchTargets: TerminalLaunchTarget[] = [];
  private launchTargetsTitle = "";

  private readonly resuming = new Set<string>();
  private readonly ownChoiceRoots = new Set<string>();
  private readonly standing = new Map<string, { sessionID: string; agent: AgentKind }>();
  private spare: SpareTab | undefined;
  private spareTimer: ReturnType<typeof setTimeout> | undefined;

  constructor(private readonly init: SessionTabsInit) {}

  private get engine(): SessionEngine {
    return this.init.engine;
  }

  private get records(): TabRecords {
    return this.init.records;
  }

  private get worktrees(): TabWorktrees {
    return this.init.worktrees;
  }

  get sessions(): readonly LiveSession[] {
    return this.tab;
  }

  get focused(): string | undefined {
    return this.focusedSessionID;
  }

  standingRecord(id: string): string | undefined {
    return this.standing.get(id)?.sessionID;
  }

  get places(): { targets: TerminalLaunchTarget[]; title: string } {
    return { targets: this.launchTargets, title: this.launchTargetsTitle };
  }

  refreshPlaces(): void {
    const root = TerminalLaunchTargets.workspaceRoot(this.init.host.settings.soguemRepoPath, this.engine.home);
    this.launchTargets = TerminalLaunchTargets.workspaceTargets(root);
    this.launchTargetsTitle = ClaudeSessionSoguem.directoryLabel(root, this.engine.home);
  }

  private launchTarget(path: string): TerminalLaunchTarget | undefined {
    if (!isAbsolute(path)) return undefined;
    const directory = resolve(path);
    try {
      if (!statSync(directory).isDirectory()) return undefined;
    } catch {
      return undefined;
    }
    this.refreshPlaces();
    const home: TerminalLaunchTarget = { kind: "home", label: t("Home"), directory: this.engine.home };
    return [...this.launchTargets, home].find((candidate) => candidate.directory === directory) ?? this.worktrees.all.targetAt(directory);
  }

  async openIn(directory: string, worktree: boolean): Promise<LiveSession> {
    const picked = this.launchTarget(directory);
    if (picked === undefined) throw new Error(t("Couldn't find the folder to start in."));
    return worktree ? this.openInWorktree(picked.directory) : this.open(picked);
  }

  async continueIn(directory: string): Promise<LiveSession> {
    const picked = this.launchTarget(directory);
    if (picked === undefined) throw new Error(t("Couldn't find the folder to start in."));
    const excluding = new Set<string>();
    for (const session of this.engine.allSessions()) {
      const sessionID = session.sessionID;
      if (session.isRunning && sessionID !== undefined) excluding.add(sessionID);
    }
    const latest = this.engine.latestSessionIn(picked.directory, excluding);
    if (latest === undefined) throw new Error(t("There's no conversation to continue in this folder."));
    return this.resumePast(latest.sessionID, picked.directory, latest.title, undefined, latest.agent);
  }

  async openPlace(input: SessionPlaceInput): Promise<LiveSession> {
    const picked = this.launchTarget(input.directory);
    if (picked === undefined) throw new Error(t("Couldn't find the folder to start in."));
    const running = this.tab.find((candidate) => candidate.isRunning && candidate.cwd === picked.directory);
    if (running !== undefined) return running;
    const focused = this.focusedSessionID;
    const found = this.engine.latestSessionIn(picked.directory, new Set());
    const model = input.model === undefined ? undefined : this.engine.resolveModel(input.model, found?.agent ?? await this.engine.defaultAgent());
    const latest = found !== undefined && (model === undefined || model.agent === found.agent) ? found : undefined;
    const prompt = input.initialPrompt;
    const session = latest !== undefined
      ? await this.resumePast(latest.sessionID, picked.directory, input.title ?? latest.title, undefined, latest.agent, model?.model)
      : await this.open(picked, {
        background: true,
        ...(model !== undefined ? { agent: model.agent, model: model.model } : {}),
        ...(prompt === undefined ? {} : { initialPrompt: prompt, ...(input.display === undefined ? {} : { automatic: { display: input.display } }) }),
      });
    if (latest === undefined && input.title !== undefined) session.rename(input.title);
    if (this.focusedSessionID !== focused) {
      this.focusedSessionID = focused;
      this.init.publish();
    }
    return session;
  }

  private async openInWorktree(directory: string, input: OpenTabInput = {}): Promise<LiveSession> {
    const { worktree, cwd } = await this.worktrees.all.create(directory);
    try {
      return await this.open(this.worktrees.all.targetAt(cwd), input);
    } catch (error) {
      await this.worktrees.all.remove(worktree).catch(() => undefined);
      throw error;
    }
  }

  async open(target: TerminalLaunchTarget, input: OpenTabInput = {}): Promise<LiveSession> {
    const resolved: TerminalLaunchTarget = existsSync(target.directory)
      ? target
      : { kind: "home", label: t("Home"), directory: this.engine.home };
    const model = input.model === undefined ? undefined : this.engine.resolveModel(input.model, input.agent ?? await this.engine.defaultAgent());
    const agent = input.agent ?? model?.agent ?? await this.engine.defaultAgent();
    const parentRef = input.workerOf ?? (input.resumeSessionID !== undefined ? this.records.parentOf(input.resumeSessionID) : undefined);
    const parent = parentRef === undefined ? undefined : this.tab.find((candidate) => candidate.id === parentRef || candidate.sessionID === parentRef);
    const workerOf = parent?.id ?? parentRef;
    const earlier = input.earlier ?? (input.resumeSessionID !== undefined ? this.records.earlierOf(input.resumeSessionID) : undefined);
    const ownChoices = input.ownChoices === true || this.keepsOwnChoices(resolved.directory);
    const plain = input.resumeSessionID === undefined && input.fork === undefined && input.model === undefined && input.permissionMode === undefined
      && !ownChoices && workerOf === undefined && input.background !== true && input.carried === undefined && (earlier === undefined || earlier.length === 0);
    const claimed = plain ? this.claimSpare(resolved, agent) : undefined;
    if (claimed !== undefined) {
      this.tab.push(claimed);
      this.focusedSessionID = claimed.id;
      this.engine.adopt(claimed);
      if (input.initialPrompt !== undefined && input.initialPrompt.trim() !== "") {
        if (input.automatic === undefined) claimed.send(input.initialPrompt);
        else claimed.wakeAutomatically(input.initialPrompt, input.automatic.display);
      }
      this.init.publish();
      this.parkSpare(resolved, agent);
      return claimed;
    }
    const session = await this.engine.createSession({
      target: resolved,
      launch: {
        agent,
        ...(input.fork !== undefined ? { open: input.fork }
          : input.resumeSessionID !== undefined ? { open: { kind: "resume" as const, sessionID: input.resumeSessionID, replay: true } } : {}),
        ...(input.permissionMode !== undefined ? { mode: input.permissionMode } : {}),
        ...(model !== undefined ? { model: model.model } : {}),
        ...(ownChoices ? { ownChoices: true } : {}),
        ...(workerOf !== undefined ? { workerOf } : {}),
        ...(earlier !== undefined && earlier.length > 0 ? { earlier } : {}),
        ...(input.carried !== undefined ? { carried: input.carried } : {}),
      },
    });
    this.tab.push(session);
    if (input.background !== true) this.focusedSessionID = session.id;
    if (input.resumeSessionID !== undefined && parentRef !== undefined) this.init.workers?.relink(session, parent?.sessionID ?? parentRef);
    session.start(input.initialPrompt, input.automatic);
    this.init.publish();
    if (input.resumeSessionID === undefined && input.fork === undefined && input.background !== true) this.parkSpare(resolved, agent);
    return session;
  }

  async openWorker(input: OpenWorkerInput): Promise<LiveSession> {
    const { parent } = input;
    const options: OpenTabInput = {
      agent: input.agent, permissionMode: input.permissionMode, background: true, workerOf: parent.id,
      ...(input.model !== undefined ? { model: input.model } : {}),
    };
    const target = parent.launchTarget;
    const session = input.worktree
      ? await this.openInWorktree(target.worktreeOf ?? target.directory, options)
      : await this.worktrees.whileOpening(target.directory, () => this.open(target, options));
    session.rename(input.title);
    return session;
  }

  private claimSpare(target: TerminalLaunchTarget, agent: AgentKind): LiveSession | undefined {
    const spare = this.spare;
    if (spare === undefined) return undefined;
    if (spare.directory !== target.directory || spare.agent !== agent) return undefined;
    this.spare = undefined;
    clearTimeout(spare.expiry);
    if (!this.init.host.settings.sessionPrewarm || !spare.session.isRunning || spare.signature !== this.engine.spareSignature(target, agent)) {
      void spare.session.close({ discard: true });
      return undefined;
    }
    const preferences = this.engine.sparePreferences(target, agent);
    if (JSON.stringify(preferences) !== spare.preferences) {
      const status = spare.session.controller.snapshot.status;
      if (status.sessionID === undefined || status.isStarting === true) {
        void spare.session.close({ discard: true });
        return undefined;
      }
      this.engine.alignSpare(spare.session, preferences);
    }
    return spare.session;
  }

  private parkSpare(target: TerminalLaunchTarget, agent: AgentKind): void {
    const prewarm = this.init.prewarm;
    if (prewarm === undefined || target.worktreeOf !== undefined) return;
    clearTimeout(this.spareTimer);
    this.spareTimer = setTimeout(() => void this.warmSpare(target, agent), prewarm.delayMs);
    this.spareTimer.unref?.();
  }

  private async warmSpare(target: TerminalLaunchTarget, agent: AgentKind): Promise<void> {
    if (!this.init.host.settings.sessionPrewarm || !existsSync(target.directory)) {
      this.dropSpare();
      return;
    }
    const signature = this.engine.spareSignature(target, agent);
    const preferences = JSON.stringify(this.engine.sparePreferences(target, agent));
    const current = this.spare;
    if (current !== undefined && current.directory === target.directory && current.agent === agent && current.signature === signature && current.session.isRunning) return;
    this.dropSpare();
    try {
      const session = await this.engine.createSession({ target, launch: { agent }, spare: true });
      session.start();
      const expiry = setTimeout(() => { if (this.spare?.session === session) this.dropSpare(); }, SPARE_IDLE_MS);
      expiry.unref?.();
      this.spare = { session, directory: target.directory, agent, signature, preferences, expiry };
    } catch {
    }
  }

  dropSpare(): void {
    void this.takeSpare()?.session.close({ discard: true });
  }

  handOverSpare(): LiveSession[] {
    const spare = this.takeSpare();
    return spare === undefined ? [] : [spare.session];
  }

  private takeSpare(): SpareTab | undefined {
    clearTimeout(this.spareTimer);
    const spare = this.spare;
    if (spare === undefined) return undefined;
    this.spare = undefined;
    clearTimeout(spare.expiry);
    return spare;
  }

  async openSpawned(input: { taskID: string; title: string; prompt: string; cwd?: string }): Promise<LiveSession> {
    const spawned = this.init.spawned;
    const record = spawned.get(input.taskID);
    if (record?.status === "dismissed") throw new Error(t("The session withdrew this task."));
    if (!spawned.claim(input.taskID)) throw new Error(t("This task has already started."));
    try {
      const directory = record?.worktreeOf ?? record?.cwd ?? input.cwd ?? this.engine.home;
      const picked = this.launchTarget(directory) ?? this.worktrees.all.targetAt(directory);
      let target = picked;
      try {
        target = this.worktrees.all.targetAt((await this.worktrees.all.create(picked.directory)).cwd);
      } catch {
      }
      const session = await this.open(target, { initialPrompt: record?.prompt ?? input.prompt });
      session.rename(record?.title ?? input.title);
      return session;
    } catch (error) {
      spawned.release(input.taskID);
      throw error;
    }
  }


  async closePlace(directory: string): Promise<void> {
    const target = this.launchTarget(directory)?.directory ?? directory;
    await Promise.all(this.tab.filter((candidate) => candidate.isRunning && candidate.cwd === target).map((session) => this.shut(session.id, { succeeded: true })));
  }

  reserve(root: string): void {
    this.ownChoiceRoots.add(root);
    try {
      this.ownChoiceRoots.add(realpathSync.native(root));
    } catch {
      return;
    }
  }

  private keepsOwnChoices(directory: string): boolean {
    for (const root of this.ownChoiceRoots) if (directory === root || directory.startsWith(`${root}/`)) return true;
    return false;
  }

  async resumePast(
    sessionID: string, cwd: string, title: string | undefined, automatic?: { prompt: string; display: string }, agent?: AgentKind, model?: string,
  ): Promise<LiveSession> {
    const existing = this.tab.find((candidate) => candidate.sessionID === sessionID && candidate.isRunning);
    if (existing !== undefined) {
      this.focusedSessionID = existing.id;
      this.init.publish();
      return existing;
    }
    const known = this.records.dormantOf(sessionID)?.agent;
    this.records.reopened(sessionID);
    const resumed = await this.worktrees.whileOpening(cwd, () => this.open(this.worktrees.all.targetAt(cwd), {
      resumeSessionID: sessionID, agent: agent ?? known ?? LEGACY_AGENT_KIND,
      ...(model !== undefined ? { model } : {}),
      ...(automatic !== undefined ? { initialPrompt: automatic.prompt, automatic: { display: automatic.display } } : {}),
    }));
    if (title !== undefined && title !== "") resumed.customTitle = title;
    return resumed;
  }

  handleRequest(request: LiveSessionRequest, session: LiveSession): void {
    switch (request.kind) {
      case "newSession":
        void this.clear(session);
        return;
      case "resume": {
        const entry = request.entry;
        const existing = this.tab.find((candidate) => candidate.model.status.sessionID === entry.sessionID && candidate.isRunning);
        if (existing !== undefined) {
          this.focusedSessionID = existing.id;
          this.init.publish();
          return;
        }
        if (this.resuming.has(entry.sessionID)) return;
        this.resuming.add(entry.sessionID);
        void this.worktrees.whileOpening(session.launchTarget.directory, async () => {
          try {
            const resumed = await this.open(session.launchTarget, { resumeSessionID: entry.sessionID, agent: entry.agent });
            resumed.customTitle = entry.title !== "" ? entry.title : session.customTitle;
          } finally {
            this.resuming.delete(entry.sessionID);
          }
        });
        return;
      }
      case "archive":
        this.archive({ id: session.id });
        return;
      case "switchAgent":
        void this.switchAgent(session, request.ref, request.carry);
        return;
      case "fork":
        void this.fork(session, { ...(request.beforeItemID !== undefined ? { beforeItemID: request.beforeItemID } : {}), replace: false });
        return;
      case "rewind":
        void this.fork(session, { beforeItemID: request.itemID, replace: true });
        return;
      case "changeCwd":
        void this.changeCwd(session, request.directory);
        return;
      case "reload":
        void this.reloadSession(session);
        return;
      case "close":
        if (this.worktrees.all.owning(session.launchTarget.directory) === undefined) this.close(session.id);
        else void this.closeByRequest(session);
        return;
    }
  }

  private async clear(session: LiveSession): Promise<void> {
    if (!session.hasConversation) return;
    try {
      await this.worktrees.whileOpening(session.launchTarget.directory, async () => {
        const model = session.model.status.model;
        const opened = await this.open(session.launchTarget, { agent: session.agent, ...(model !== undefined ? { model } : {}) });
        opened.addNotice({ kind: "info", text: t("Cleared the conversation. Reopen the earlier one with /resume.") });
        this.close(session.id);
      });
    } catch (error) {
      session.addNotice({ kind: "error", text: t("Couldn't clear the conversation · {error}", { error: errorMessage(error) }) });
    }
  }

  private async switchAgent(session: LiveSession, ref: ModelRef, carry: ComposerInjection | undefined): Promise<void> {
    const typed = carry !== undefined && (carry.draft !== "" || (carry.files?.length ?? 0) > 0 || (carry.snippets?.length ?? 0) > 0) ? carry : undefined;
    try {
      const now = session.controller.snapshot;
      if (now.status.isTurnActive) {
        session.addNotice({
          kind: "info",
          text: t("You can switch to this model once the reply finishes. Stop it with esc, then choose again."),
        });
        return;
      }
      if (!now.items.some((item) => item.content.kind === "user")) {
        await this.worktrees.whileOpening(session.launchTarget.directory, async () => {
          const opened = await this.open(session.launchTarget, { agent: ref.agent, model: ref.model });
          if (session.customTitle !== undefined) opened.customTitle = session.customTitle;
          if (typed !== undefined) opened.injectComposer(typed);
          this.close(session.id);
        });
        return;
      }
      const directory = session.launchTarget.directory;
      const sessionID = session.sessionID;
      const own = session.hasOwnConversation;
      const earlier: EarlierSession[] = [
        ...session.earlier, ...(own && sessionID !== undefined ? [{ sessionID, agent: session.agent, cwd: directory }] : []),
      ];
      const conversation = session.conversation;
      const handoff = own ? conversationHandoff(conversation.items) : undefined;
      const status = now.status;
      const mode = status.permissionMode;
      const title = session.customTitle ?? session.title();
      const row = this.standing.get(session.id)
        ?? (sessionID !== undefined && this.records.isSaved(sessionID) ? { sessionID, agent: session.agent } : undefined);
      const picked = this.engine.models.models(ref.agent).find((choice) => choice.value === ref.model)?.name ?? agentLabel(ref.agent);
      await this.worktrees.whileOpening(directory, async () => {
        const opened = await this.open(session.launchTarget, {
          agent: ref.agent, model: ref.model, carried: conversation,
          ...(earlier.length > 0 ? { earlier } : {}),
          ...(mode !== undefined ? { permissionMode: mode } : {}),
          ...(session.workerOf !== undefined ? { workerOf: session.workerOf } : {}),
        });
        const unsent = session.takeContext();
        if (handoff !== undefined) opened.appendContext(handoff.prompt);
        for (const line of unsent) if (handoff === undefined || !isHandoff(line)) opened.appendContext(line);
        opened.addNotice({ kind: "info", text: switchNotice(picked, handoff) });
        opened.customTitle = title;
        if (typed !== undefined) opened.injectComposer(typed);
        this.engine.inherit(session, opened);
        this.init.workers?.succeed(session, opened);
        this.standing.delete(session.id);
        if (row !== undefined) this.standing.set(opened.id, row);
        this.close(session.id, { succeeded: true });
        void opened.controller.exited.then(() => {
          if (opened.controller.snapshot.status.sessionID !== undefined || !this.tab.includes(opened)) return;
          return this.revertSwitch(opened, {
            agent: session.agent, picked, title, unsent, earlier: session.earlier,
            ...(status.model !== undefined ? { model: status.model } : {}),
            ...(mode !== undefined ? { mode } : {}),
            ...(own && sessionID !== undefined ? { resumeSessionID: sessionID } : { carried: conversation }),
            ...(typed !== undefined ? { typed } : {}),
          });
        });
      });
    } catch (error) {
      session.addNotice({ kind: "error", text: t("Couldn't start a session with that model · {error}", { error: errorMessage(error) }) });
    }
  }

  private async revertSwitch(failed: LiveSession, back: {
    agent: AgentKind; model?: string; mode?: string; picked: string; title: string; unsent: string[]; earlier: readonly EarlierSession[];
    resumeSessionID?: string; carried?: CarriedConversation; typed?: ComposerInjection;
  }): Promise<void> {
    const reason = failed.startError ?? failed.controller.snapshot.items.flatMap((item) =>
      (item.carried !== true && item.content.kind === "notice" && item.content.notice.kind === "error" ? [item.content.notice.text] : [])).at(-1);
    try {
      await this.worktrees.whileOpening(failed.launchTarget.directory, async () => {
        const restored = await this.open(failed.launchTarget, {
          agent: back.agent,
          ...(back.model !== undefined ? { model: back.model } : {}),
          ...(back.mode !== undefined ? { permissionMode: back.mode } : {}),
          ...(failed.workerOf !== undefined ? { workerOf: failed.workerOf } : {}),
          ...(back.resumeSessionID !== undefined ? { resumeSessionID: back.resumeSessionID } : {}),
          ...(back.carried !== undefined ? { carried: back.carried } : {}),
          ...(back.earlier.length > 0 ? { earlier: back.earlier } : {}),
        });
        for (const line of back.unsent) restored.appendContext(line);
        restored.addNotice({
          kind: "error",
          text: (reason === undefined ? t("Couldn't start a session with {picked}, so you're back in the previous session.", { picked: back.picked }) : t("Couldn't start a session with {picked}, so you're back in the previous session · {reason}", { picked: back.picked, reason })),
        });
        restored.customTitle = back.title;
        if (back.typed !== undefined) restored.injectComposer(back.typed);
        this.engine.inherit(failed, restored);
        this.init.workers?.succeed(failed, restored);
        const row = this.standing.get(failed.id);
        this.standing.delete(failed.id);
        if (row !== undefined && back.resumeSessionID === undefined) this.standing.set(restored.id, row);
        this.close(failed.id, { succeeded: true });
      });
    } catch {
    }
  }

  private async fork(session: LiveSession, options: { beforeItemID?: string; replace: boolean }): Promise<void> {
    try {
      const snapshot = session.controller.snapshot;
      session.controller.branchPlan(options.beforeItemID);
      const rewound = options.beforeItemID === undefined ? undefined : snapshot.items.find((item) => item.id === options.beforeItemID);
      if (options.replace && snapshot.status.isTurnActive) session.interrupt();
      await this.worktrees.whileOpening(session.launchTarget.directory, async () => {
        const branch = await session.controller.branch(options.beforeItemID);
        const carried = branch.kind === "empty" ? undefined : branch.carried;
        const earlier = carried === undefined ? [] : this.earlierOfBranch(session, carried);
        const opened = await this.open(session.launchTarget, {
          agent: session.agent,
          ...(branch.kind === "native" ? { fork: branch.open } : {}),
          ...(carried !== undefined && carried.items.length > 0 ? { carried: { ...session.conversation, items: carried.items } } : {}),
          ...(earlier.length > 0 ? { earlier } : {}),
        });
        if (branch.kind === "handoff") opened.adoptHandoff(branch.handoff);
        if (!options.replace) {
          opened.customTitle = t("{title} (fork)", { title: session.title() });
          return;
        }
        opened.customTitle = session.customTitle ?? session.title();
        if (rewound !== undefined && rewound.content.kind === "user") {
          opened.injectComposer({
            draft: rewound.content.text,
            ...(rewound.files !== undefined ? { files: rewound.files } : {}),
            ...(rewound.snippets !== undefined ? { snippets: rewound.snippets } : {}),
          });
        }
        this.close(session.id);
      });
    } catch (error) {
      session.addNotice({
        kind: "error",
        text: (options.replace ? t("Couldn't rewind the conversation · {error}", { error: errorMessage(error) }) : t("Couldn't fork the conversation · {error}", { error: errorMessage(error) })),
      });
    }
  }

  private earlierOfBranch(session: LiveSession, carried: BranchCarry): EarlierSession[] {
    if (carried.span === "part") return [];
    const sessionID = session.sessionID;
    if (carried.span === "earlier" || sessionID === undefined) return [...session.earlier];
    return [...session.earlier, { sessionID, agent: session.agent, cwd: session.launchTarget.directory }];
  }

  private async changeCwd(session: LiveSession, directory: string): Promise<void> {
    const target = this.launchTarget(directory) ?? this.worktrees.all.targetAt(directory);
    const replaces = !session.hasConversation;
    try {
      const opened = await this.open(target, { agent: session.agent, ...(session.model.status.model !== undefined ? { model: session.model.status.model } : {}) });
      if (!replaces) {
        const handoff = conversationHandoff(session.model.items);
        if (handoff !== undefined) opened.adoptHandoff(handoff);
        opened.customTitle = session.title();
      } else {
        if (session.customTitle !== undefined) opened.customTitle = session.customTitle;
        this.close(session.id);
      }
    } catch (error) {
      session.addNotice({ kind: "error", text: t("Couldn't change the folder · {error}", { error: errorMessage(error) }) });
    }
  }

  private async reloadSession(session: LiveSession): Promise<void> {
    const own = session.hasOwnConversation;
    const resumeSessionID = own ? session.sessionID : undefined;
    const carried = own ? undefined : session.conversation;
    const awaiting = carried !== undefined && carried.items.some((item) => item.carried === true);
    try {
      await this.worktrees.whileOpening(session.launchTarget.directory, async () => {
        const title = session.customTitle;
        const target = session.launchTarget;
        const agent = session.agent;
        const workerOf = this.init.workers?.parentSessionOf(session.id) ?? session.workerOf;
        const context = awaiting ? session.takeContext() : [];
        const row = awaiting ? this.standing.get(session.id) : undefined;
        this.standing.delete(session.id);
        this.close(session.id, awaiting ? { succeeded: true } : {});
        const reopened = await this.open(target, {
          agent,
          ...(workerOf !== undefined ? { workerOf } : {}),
          ...(resumeSessionID !== undefined ? { resumeSessionID } : {}),
          ...(session.earlier.length > 0 ? { earlier: session.earlier } : {}),
          ...(awaiting && carried !== undefined ? { carried } : {}),
        });
        for (const line of context) reopened.appendContext(line);
        if (row !== undefined) this.standing.set(reopened.id, row);
        if (title !== undefined) reopened.customTitle = title;
        reopened.addNotice({ kind: "info", text: t("Reloaded plugins and settings.") });
      });
    } catch (error) {
      session.addNotice({ kind: "error", text: t({ message: "Couldn't reload · {error}", context: "sessions" }, { error: errorMessage(error) }) });
    }
  }

  private async closeByRequest(session: LiveSession): Promise<void> {
    const unsaved = await this.worktrees.unsavedIfLast(session.launchTarget.directory, { session });
    if (unsaved === undefined) {
      this.close(session.id);
      return;
    }
    session.addNotice({
      kind: "info",
      text: t("{unsaved} Ended the session but kept the tab. Closing the tab asks whether to delete the worktree.", { unsaved }),
    });
    await session.close();
  }

  async closeConfirmation(session: LiveSession): Promise<string | undefined> {
    const unsaved = await this.worktrees.unsavedIfLast(session.launchTarget.directory, { session });
    return unsaved === undefined ? undefined : t("{unsaved} Closing deletes them along with the worktree.", { unsaved });
  }

  close(id: string, options: { discardWorktree?: boolean; succeeded?: boolean } = {}): void {
    void this.shut(id, options);
  }

  private shut(id: string, options: { discardWorktree?: boolean; succeeded?: boolean }): Promise<void> {
    const index = this.tab.findIndex((session) => session.id === id);
    if (index === -1) return Promise.resolve();
    const [session] = this.tab.splice(index, 1);
    if (options.succeeded !== true) {
      this.records.forget(session?.model.status.sessionID);
      this.records.forget(this.standing.get(id)?.sessionID);
    }
    this.standing.delete(id);
    const closed = session === undefined ? Promise.resolve() : session.close({ discard: true }).then(
      () => this.worktrees.release(session.launchTarget.directory, options.discardWorktree === true),
      () => undefined,
    );
    this.init.publish();
    return closed.then(() => undefined);
  }

  async closeUnconfirmed(id: string | undefined): Promise<void> {
    const session = this.tab.find((candidate) => candidate.id === id);
    if (session === undefined) return;
    const unsaved = await this.worktrees.unsavedIfLast(session.launchTarget.directory, { session });
    if (unsaved !== undefined) throw new Error(t("{unsaved} Close it from the Sessions tab.", { unsaved }));
    this.close(session.id);
  }

  async dismissDormant(sessionID: string, discardWorktree: boolean): Promise<SessionCloseReply> {
    const cwd = this.records.dormantOf(sessionID)?.cwd;
    if (cwd !== undefined && !discardWorktree) {
      const unsaved = await this.worktrees.unsavedIfLast(cwd, { sessionID });
      if (unsaved !== undefined) return { confirmation: t("{unsaved} Dismissing deletes them along with the worktree.", { unsaved }) };
    }
    this.records.forget(sessionID);
    this.init.publish();
    if (cwd !== undefined) void this.worktrees.release(cwd, discardWorktree);
    return null;
  }

  async requestArchive(input: { id?: string; sessionID?: string; discardWorktree?: boolean }): Promise<SessionCloseReply> {
    const session = input.id === undefined ? undefined : this.tab.find((candidate) => candidate.id === input.id);
    const cwd = session?.launchTarget.directory ?? (input.sessionID === undefined ? undefined : this.records.dormantOf(input.sessionID)?.cwd);
    if (cwd !== undefined && input.discardWorktree !== true) {
      const user: WorktreeUser = session !== undefined ? { session } : input.sessionID !== undefined ? { sessionID: input.sessionID } : {};
      const unsaved = await this.worktrees.unsavedIfLast(cwd, user);
      if (unsaved !== undefined) return { confirmation: t("{unsaved} Archiving deletes them along with the worktree.", { unsaved }) };
    }
    this.archive(input, input.discardWorktree === true);
    return null;
  }

  archive(input: { id?: string; sessionID?: string }, discardWorktree = false): void {
    const session = input.id === undefined ? undefined : this.tab.find((candidate) => candidate.id === input.id);
    const standing = session === undefined ? undefined : this.standing.get(session.id);
    const sessionID = standing?.sessionID ?? session?.sessionID ?? input.sessionID;
    if (sessionID === undefined) throw new Error(t("Couldn't find the session to archive."));
    const record = this.records.archive(sessionID, session === undefined ? {} : {
      cwd: session.launchTarget.directory, title: session.title(), agent: standing?.agent ?? session.agent,
    });
    if (session !== undefined) {
      this.standing.delete(session.id);
      const index = this.tab.indexOf(session);
      if (index !== -1) this.tab.splice(index, 1);
      void session.close().then(() => this.worktrees.release(session.launchTarget.directory, discardWorktree), () => undefined);
    } else if (record.cwd !== undefined) {
      void this.worktrees.release(record.cwd, discardWorktree);
    }
    this.init.publish();
  }

  saveRecords(): void {
    for (const session of this.tab) {
      const sessionID = session.model.status.sessionID;
      if (sessionID === undefined || !hasOwnUserTurn(session.model.items)) continue;
      const standing = this.standing.get(session.id);
      if (standing !== undefined) {
        this.standing.delete(session.id);
        this.records.supersede(standing.sessionID, sessionID);
      }
      this.records.save(
        sessionID, session.launchTarget.directory, session.title(), session.agent, this.init.workers?.parentSessionOf(session.id), session.earlier,
      );
    }
  }

  markInterrupted(): void {
    this.saveRecords();
    for (const session of this.tab) {
      const sessionID = session.sessionID;
      if (sessionID === undefined || !session.controller.snapshot.status.isTurnActive) continue;
      this.records.markInterrupted(sessionID, session.launchTarget.directory, session.title(), session.agent);
    }
  }

  interruptedTurns(): InterruptedTurn[] {
    return this.records.dormantRows().flatMap((record): InterruptedTurn[] => {
      if (record.interruptedAt === undefined || record.cwd === undefined) return [];
      const cwd = record.cwd;
      return [{
        at: Date.parse(record.interruptedAt),
        resume: async (automatic) => { await this.resumePast(record.id, cwd, record.title, automatic, record.agent ?? LEGACY_AGENT_KIND); },
        dismiss: () => this.records.clearInterrupted(record.id),
      }];
    });
  }
}
