import type { SessionCardName } from "../../../shared/session/command-card.ts";
import { sideThreadQuestion, type SideExchange } from "../../../shared/session/side-question.ts";
import { CommandCatalog, type CommandEntry, type NativeCommand } from "../../../shared/session/command-catalog.ts";
import { peerMessageDisplay, peerMessagePrompt } from "../../../shared/session/spawn-task.ts";
import { SESSION_MODE, type AgentKind, type ImageAttachment, type PermissionDecision } from "../../../shared/session/agent-protocol.ts";
import type { ModelRef, SessionExtraOption, SessionModelMenu } from "../../../shared/session/agent-models.ts";
import { sessionExtraOptions } from "./model-menu.ts";
import {
  cloneModel, hasExited, hasOwnUserTurn, newConversationModel, newToolCall, USER_SHELL_TOOL,
  type ConversationItem, type ConversationModel, type Notice,
} from "../../../shared/session/conversation-model.ts";
import { displayTitle, phase, type LiveSessionPhase } from "../../../shared/session/conversation-presentation.ts";
import { editExternally } from "./external-editor.ts";
import type { FileRewind, PromptOutcome, PromptSettle, SessionClose } from "@parkjin/agent-drivers";
import {
  allow, choose, deny, elicitationAnswer, elicitationContent, isPermissionPending,
} from "../../../shared/session/pending-interaction.ts";
import { codeRewindContext, type RewindChange, type RewindPoint, type RewindPreview, type RewindStat, type SessionHistoryEntry } from "../../../shared/session/history.ts";
import { handoffNotice, type ConversationHandoff, type EarlierSession } from "../../../shared/session/handoff.ts";
import type { TerminalLaunchTarget } from "../../../shared/session/launch-target.ts";
import { newID } from "../../../shared/time.ts";
import type {
  ComposerInjection, PromptHistoryItem, SessionAnswer, SessionHead, SessionItemsPatch, WireImage, WireQueuedMessage,
} from "../../../shared/protocol/sessions.ts";
import { errorMessage, trimWhitespacesAndNewlines } from "../../../shared/strings.ts";
import { SessionFeed, wireQueued } from "./session-feed.ts";
import type { PromptHistory } from "./prompt-history.ts";
import { conversationMarkdown, exportFileName, lastReplyText } from "../../../shared/session/conversation-export.ts";
import { SLEEP_CONTINUATION } from "../../../shared/session/auto-continuation.ts";
import { existsSync, mkdirSync, realpathSync, statSync, writeFileSync } from "node:fs";
import { shownBackgroundTasks, type BackgroundTask } from "../../../shared/session/background-task.ts";
import { backgroundTaskList } from "../../../shared/session/background-work.ts";
import { dirname, isAbsolute, join, resolve } from "node:path";
import { composeAttachments, splitAttachments, type AttachedFile, type AttachedSnippet } from "../../../shared/session/attachments.ts";
import { keybindingsFile, runUserShell, shellContext, toggleVimMode, type LocalCommandTools } from "./local-commands.ts";
import { compactLanguageContext, detectConversationLanguage } from "./compact-language.ts";
import { acceptsPeerMessages } from "./desktop-parity.ts";
import { recordMcpApproval } from "./mcp-approval.ts";
import { t } from "../../../shared/i18n.ts";
import type { CarriedConversation, LiveSessionController } from "./live-session-controller.ts";

export type LiveSessionRequest =
  | { kind: "newSession" }
  | { kind: "resume"; entry: SessionHistoryEntry }
  | { kind: "close" }
  | { kind: "renamed"; title: string }
  | { kind: "archive" }
  | { kind: "switchAgent"; ref: ModelRef; carry?: ComposerInjection }
  | { kind: "fork"; beforeItemID?: string }
  | { kind: "rewind"; itemID: string }
  | { kind: "changeCwd"; directory: string }
  | { kind: "reload" };

export interface SessionModels {
  menu(session: LiveSession): SessionModelMenu;
  resolve(value: string, session: LiveSession): ModelRef;
  chosen(ref: ModelRef): void;
}

export interface LiveSessionSink {
  head(session: LiveSession): void;
  items(session: LiveSession, patch: SessionItemsPatch): void;
  composer(session: LiveSession, injection: ComposerInjection): void;
  request(session: LiveSession, request: LiveSessionRequest): void;
}

export interface LiveSessionInit {
  id?: string;
  target: TerminalLaunchTarget;
  controller: LiveSessionController;
  sink: LiveSessionSink;
  workerOf?: string;
  earlier?: readonly EarlierSession[];
  publishIntervalMs?: number;
  localTools?: LocalCommandTools;
  promptHistory?: PromptHistory;
  onInputPreferencesChanged?: () => void;
  onTurnSent?: () => void;
  models?: SessionModels;
  sideQuestion?: (session: LiveSession, question: string) => Promise<string>;
  showCard?: (session: LiveSession, card: SessionCardName, command: string) => void;
}

const sleep = (milliseconds: number): Promise<void> => new Promise((resolve) => setTimeout(resolve, milliseconds));

const NO_BACKGROUND: BackgroundTask[] = [];

const SENT_PASTES_LIMIT = 8;

export class LiveSession {
  readonly id: string;
  readonly launchTarget: TerminalLaunchTarget;
  readonly controller: LiveSessionController;
  workerOf: string | undefined;
  readonly earlier: readonly EarlierSession[];

  private modelValue: ConversationModel;
  pid: number | undefined;
  private startErrorValue: string | undefined;
  private customTitleValue: string | undefined;
  private modeBeforePlan: string | undefined;

  private readonly feed: SessionFeed;
  private readonly sentPastes = new Map<string, Record<number, string>>();

  private readonly sink: LiveSessionSink;
  private readonly publishIntervalMs: number;
  private readonly promptHistoryFile: PromptHistory | undefined;
  private readonly localTools: LocalCommandTools | undefined;
  private readonly onInputPreferencesChanged: (() => void) | undefined;
  private readonly onTurnSent: (() => void) | undefined;
  private readonly models: SessionModels | undefined;
  private readonly sideQuestion: ((session: LiveSession, question: string) => Promise<string>) | undefined;
  private readonly showCard: ((session: LiveSession, card: SessionCardName, command: string) => void) | undefined;
  private asides: SideExchange[] = [];
  private modelMenuMemo: { key: string; source: ConversationModel["status"]["configOptions"]; menu: SessionModelMenu } | undefined;
  private extraOptionsMemo: { source: ConversationModel["status"]["configOptions"]; options: SessionExtraOption[] } | undefined;
  private catalogRevision = 0;
  private pumping: Promise<void> | undefined;
  private readonly laterContext: string[] = [];
  private compactedCount = 0;
  private readonly extraDirectories = new Set<string>();

  static readonly publishIntervalMs = 33;

  constructor(init: LiveSessionInit) {
    this.id = init.id ?? newID();
    this.launchTarget = init.target;
    this.controller = init.controller;
    this.workerOf = init.workerOf;
    this.earlier = init.earlier ?? [];
    this.sink = init.sink;
    this.publishIntervalMs = init.publishIntervalMs ?? LiveSession.publishIntervalMs;
    this.promptHistoryFile = init.promptHistory;
    this.localTools = init.localTools;
    this.onInputPreferencesChanged = init.onInputPreferencesChanged;
    this.onTurnSent = init.onTurnSent;
    this.models = init.models;
    this.sideQuestion = init.sideQuestion;
    this.showCard = init.showCard;
    this.modelValue = cloneModel(this.controller.snapshot ?? newConversationModel());
    this.feed = new SessionFeed(this.modelValue.items);
  }

  get model(): ConversationModel {
    return this.modelValue;
  }

  get agent(): AgentKind {
    return this.controller.agent;
  }

  get startError(): string | undefined {
    return this.startErrorValue;
  }

  get customTitle(): string | undefined {
    return this.customTitleValue;
  }

  set customTitle(title: string | undefined) {
    if (this.customTitleValue === title) return;
    this.customTitleValue = title;
    this.sink.head(this);
  }

  get phase(): LiveSessionPhase {
    return phase(this.modelValue);
  }

  get cwd(): string {
    return this.modelValue.status.cwd ?? this.launchTarget.directory;
  }

  get isRunning(): boolean {
    if (hasExited(this.modelValue.status)) return false;
    return this.startErrorValue === undefined;
  }

  get sessionID(): string | undefined {
    return this.modelValue.status.sessionID ?? this.controller.sessionID;
  }

  title(fallback: string = this.launchTarget.label): string {
    return this.customTitleValue ?? displayTitle(this.modelValue, fallback);
  }

  start(initialPrompt?: string, automatic?: { display: string }, settle?: PromptSettle): void {
    try {
      this.controller.start(initialPrompt, automatic, settle);
    } catch (error) {
      settle?.("dropped");
      this.startErrorValue = t("Couldn't start the session: {error}", { error: errorMessage(error) });
      this.sink.head(this);
      return;
    }
    if (initialPrompt !== undefined && initialPrompt.trim() !== "") this.onTurnSent?.();
    this.pid = this.controller.pid;
    this.sink.head(this);
    this.pumping = this.pump();
  }

  private async pump(): Promise<void> {
    for await (const snapshot of this.controller.snapshots()) {
      this.accept(snapshot);
      await sleep(this.publishIntervalMs);
    }
    const tail = trimWhitespacesAndNewlines(this.controller.stderrTail);
    const code = this.modelValue.status.exitCode;
    if (code !== undefined && code !== 0 && tail !== "") {
      this.startErrorValue = [...tail].slice(-600).join("");
    }
    this.sink.head(this);
  }

  private accept(snapshot: ConversationModel): void {
    if (snapshot.revision === this.modelValue.revision) return;
    const previous = this.modelValue;
    this.modelValue = snapshot;
    const nowCompacted = snapshot.items.filter((item) => item.content.kind === "notice" && item.content.notice.kind === "compacted").length;
    const replayed = snapshot.replaying === true || previous.replaying === true;
    const finishedCompacting = !replayed && ((previous.status.isCompacting === true && snapshot.status.isCompacting !== true)
      || nowCompacted > this.compactedCount);
    this.compactedCount = nowCompacted;
    if (finishedCompacting) {
      const language = detectConversationLanguage(snapshot.items);
      if (language !== undefined) this.appendContext(compactLanguageContext(language));
    }
    const patch = this.feed.accept(previous, snapshot);
    if (patch !== undefined) this.sink.items(this, patch);
    this.sink.head(this);
  }

  head(): SessionHead {
    const model = this.modelValue;
    const backgroundTasks = backgroundTaskList(model);
    return {
      id: this.id,
      title: this.title(),
      phase: this.phase,
      agent: this.agent,
      capabilities: this.controller.definition.capabilities,
      models: this.modelMenu(),
      extraOptions: this.extraOptions(),
      ...(this.startErrorValue !== undefined ? { startError: this.startErrorValue } : {}),
      itemsSeq: this.feed.seq,
      itemCount: model.items.length,
      commands: this.commands(),
      pending: model.pending,
      tasks: model.tasks,
      status: model.status,
      background: this.background(),
      ...(backgroundTasks !== undefined ? { backgroundTasks } : {}),
      queued: this.feed.queued(model.queued),
      revision: model.revision,
      ...(this.asides.length > 0 ? { asides: this.asides } : {}),
    };
  }

  subagentItems(toolUseID: string): Promise<ConversationItem[]> {
    return this.controller.subagentItems(toolUseID);
  }

  private background(): BackgroundTask[] {
    const source = this.modelValue.background;
    if (source.length === 0) return NO_BACKGROUND;
    return shownBackgroundTasks(source, Date.now());
  }

  backgroundOutput(taskID: string): Promise<{ text: string; truncated: boolean }> {
    return this.controller.backgroundOutput(taskID);
  }

  stopBackground(taskID: string): void {
    this.controller.stopBackground(taskID);
  }

  get hasConversation(): boolean {
    const model = this.modelValue;
    return model.status.isTurnActive || model.queued.length > 0 || model.items.some((item) => item.content.kind === "user");
  }

  get hasOwnConversation(): boolean {
    return hasOwnUserTurn(this.controller.snapshot.items);
  }

  get conversation(): CarriedConversation {
    return this.controller.conversation;
  }

  private modelMenu(): SessionModelMenu {
    if (this.models === undefined) return { groups: [] };
    const status = this.modelValue.status;
    const key = `${this.catalogRevision}|${status.model ?? ""}`;
    const memo = this.modelMenuMemo;
    if (memo !== undefined && memo.key === key && memo.source === status.configOptions) return memo.menu;
    const menu = this.models.menu(this);
    this.modelMenuMemo = { key, source: status.configOptions, menu };
    return menu;
  }

  private extraOptions(): SessionExtraOption[] {
    const source = this.modelValue.status.configOptions;
    const memo = this.extraOptionsMemo;
    if (memo !== undefined && memo.source === source) return memo.options;
    const options = sessionExtraOptions(this.modelValue.status);
    this.extraOptionsMemo = { source, options };
    return options;
  }

  modelsChanged(): void {
    this.catalogRevision += 1;
    this.sink.head(this);
  }

  private commands(): CommandEntry[] {
    return this.feed.commands(this.modelValue.status);
  }

  image(imageID: string): WireImage | undefined {
    const stored = this.modelValue.images.get(imageID);
    return stored === undefined ? undefined : { id: imageID, mediaType: stored.mediaType, data: stored.data };
  }

  itemsSnapshot(now: number = Date.now()): { seq: number; items: ConversationItem[] } {
    if (this.pumping !== undefined) this.accept(this.controller.snapshot);
    const view = this.feed.view(now);
    const { held } = view;
    if (held !== undefined) setTimeout(() => this.sink.composer(this, held), 50);
    return { seq: view.seq, items: view.items };
  }

  injectComposer(input: ComposerInjection, now: number = Date.now()): void {
    const split = splitAttachments(input.draft);
    const attached: ComposerInjection = split.files.length === 0 && split.snippets.length === 0 ? input : {
      ...input, draft: split.text,
      files: [...(input.files ?? []), ...split.files], snippets: [...(input.snippets ?? []), ...split.snippets],
    };
    const pastes = attached.pastes ?? this.sentPastes.get(attached.draft.trim());
    const injection: ComposerInjection = pastes === undefined ? attached : { ...attached, pastes };
    if (this.feed.hold(injection, now)) this.sink.composer(this, injection);
  }

  private rememberPastes(display: string, pastes: Record<string, string>): void {
    const kept: Record<number, string> = {};
    for (const [key, body] of Object.entries(pastes)) {
      if (display.includes(`[Pasted text #${key}`)) kept[Number(key)] = body;
    }
    if (Object.keys(kept).length === 0) return;
    const key = display.trim();
    this.sentPastes.delete(key);
    this.sentPastes.set(key, kept);
    while (this.sentPastes.size > SENT_PASTES_LIMIT) this.sentPastes.delete(this.sentPastes.keys().next().value!);
  }

  rename(title: string | undefined): void {
    const trimmed = title?.trim();
    this.customTitle = trimmed === undefined || trimmed === "" ? undefined : trimmed;
    if (this.customTitle === undefined) return;
    this.sink.request(this, { kind: "renamed", title: this.customTitle });
    void this.controller.rename(this.customTitle);
  }

  private isAgentCommand(text: string): boolean {
    const name = /^\/([^\s/]+)(?:\s|$)/.exec(text)?.[1];
    return name !== undefined && this.modelValue.status.commands.some((command) => command.name === name);
  }

  private withContext(text: string): string {
    if (this.laterContext.length === 0 || this.isAgentCommand(text)) return text;
    const context = this.laterContext.splice(0).join("\n");
    return text === "" ? context : `${context}\n\n${text}`;
  }

  send(text: string, images: ImageAttachment[] = []): void {
    this.onTurnSent?.();
    const body = this.withContext(text);
    this.controller.send(body, images, body === text ? undefined : text);
  }

  receivePeer(from: { id: string; title: string }, message: string): boolean {
    if (this.localTools !== undefined && !acceptsPeerMessages(this.controller.definition, { home: this.localTools.home, cwd: this.cwd })) {
      this.addNotice({
        kind: "info",
        text: t("Refused a message from another session ({title}) because of the setting crossSessionInbound: refuse.", { title: from.title }),
      });
      return false;
    }
    this.onTurnSent?.();
    return this.controller.sendFrom(
      this.withContext(peerMessagePrompt(from, message)),
      { kind: "peer", from: from.id, name: from.title },
      peerMessageDisplay(from.title, message),
    );
  }

  receiveWorkerResult(from: { id: string; title: string }, prompt: string, display: string): boolean {
    this.onTurnSent?.();
    return this.controller.sendFrom(this.withContext(prompt), { kind: "peer", from: from.id, name: from.title }, display);
  }

  get acceptsPeers(): boolean {
    return this.localTools === undefined || acceptsPeerMessages(this.controller.definition, { home: this.localTools.home, cwd: this.cwd });
  }

  continueAfterSleep(): void {
    this.controller.interrupt();
    this.onTurnSent?.();
    this.controller.sendFrom(SLEEP_CONTINUATION.prompt, "auto-continuation", SLEEP_CONTINUATION.display);
  }

  wakeAutomatically(text: string, display: string): boolean {
    this.onTurnSent?.();
    return this.controller.sendFrom(text, "auto-continuation", display);
  }

  appendContext(text: string): void {
    this.laterContext.push(text);
  }

  takeContext(): string[] {
    return this.laterContext.splice(0);
  }

  sendAs(text: string, display: string): Promise<PromptOutcome> {
    this.onTurnSent?.();
    return new Promise((resolve) => this.controller.send(this.withContext(text), [], display, resolve));
  }

  submit(
    text: string, images: ImageAttachment[],
    options: {
      now?: boolean; display?: string; pastes?: Record<string, string>; files?: readonly string[]; snippets?: readonly AttachedSnippet[];
    } = {},
  ): NativeCommand | undefined {
    this.recordPrompt(options.display ?? text, options.pastes);
    if (options.display !== undefined && options.pastes !== undefined) this.rememberPastes(options.display, options.pastes);
    const files = this.attachedFiles(options.files ?? []);
    const snippets = options.snippets ?? [];
    const attached = images.length > 0 || files.length > 0 || snippets.length > 0;
    const parsed = CommandCatalog.native(text);
    const command = !attached || parsed?.kind === "plan" ? parsed : undefined;
    const compose = (body: string): string => composeAttachments(body, files, snippets);
    if (command === undefined) {
      const unknown = attached ? undefined : CommandCatalog.unknown(text, this.commands());
      if (unknown !== undefined) {
        this.addNotice({
          kind: "warning",
          text: unknown.closest === undefined
            ? t("This command isn't available here: /{name}", { name: unknown.name })
            : t("This command isn't available here: /{name} · there is a /{closest} command", { name: unknown.name, closest: unknown.closest }),
        });
      }
      const shown = options.display === undefined ? compose(text) : compose(options.display);
      const body = this.withContext(compose(text));
      this.onTurnSent?.();
      const display = body === compose(text) && options.display === undefined ? undefined : shown;
      if (options.now === true) this.controller.sendNow(body, images, display);
      else this.controller.send(body, images, display);
      return undefined;
    }
    switch (command.kind) {
      case "shell":
        void this.shell(command.command);
        return undefined;
      case "copy": {
        const reply = lastReplyText(this.modelValue.items, command.back ?? 1);
        if (reply === undefined) {
          this.addNotice({
            kind: "info",
            text: command.back === undefined
              ? t("No reply to copy.")
              : t("There is no reply {back} back from the latest.", { back: command.back }),
          });
          return undefined;
        }
        return { kind: "copy", text: reply };
      }
      case "diff":
      case "tasks":
        return command;
      case "vim":
        this.toggleVim();
        return undefined;
      case "keybindings": {
        const tools = this.localTools;
        if (tools === undefined) return undefined;
        try {
          return { kind: "keybindings", path: keybindingsFile(tools.home) };
        } catch (error) {
          this.addNotice({ kind: "error", text: t("Couldn't create the keybindings file · {error}", { error: errorMessage(error) }) });
          return undefined;
        }
      }
      case "setModel":
        this.setModel(command.model);
        return undefined;
      case "setEffort":
        this.setEffort(command.level);
        return undefined;
      case "rename":
        this.rename(command.title);
        return undefined;
      case "plan":
        this.plan(attached ? compose(command.prompt) : command.prompt, images);
        return undefined;
      case "clear":
        if (this.controller.snapshot.status.isTurnActive) {
          this.addNotice({
            kind: "info",
            text: t("You can clear the conversation once the reply finishes. Stop it with esc, then try again."),
          });
        }
        else this.sink.request(this, { kind: "newSession" });
        return undefined;
      case "fork":
        this.fork();
        return undefined;
      case "rewind":
        return command;
      case "sideQuestion":
        void this.askAside(command.question);
        return command;
      case "card":
        if (this.showCard === undefined) this.addNotice({ kind: "info", text: t("That command isn't available in this session.") });
        else this.showCard(this, command.card, command.command);
        return undefined;
      case "unavailable":
        this.addNotice({ kind: "info", text: t("The /{name} command isn't available in the app.", { name: command.name }) });
        return undefined;
      case "option":
        return this.chooseOption(command);
      case "fast":
        this.toggleFastMode(command.on);
        return undefined;
      case "export":
        this.exportConversation(command.path);
        return undefined;
      case "compactConfirm":
        return command;
      case "addDir":
        if (command.path !== "") {
          this.addDirectory(command.path);
          return undefined;
        }
        return command;
      case "reloadPlugins":
        void this.controller.reload().then((outcome) => {
          if (outcome !== undefined) {
            this.addNotice({ kind: "info", text: outcome.summary });
            return;
          }
          this.addNotice({ kind: "info", text: t("Reloading plugins and settings…") });
          this.sink.request(this, { kind: "reload" });
        }, (error: unknown) => this.addNotice({ kind: "error", text: t("Couldn't reload · {error}", { error: errorMessage(error) }) }));
        return undefined;
      case "doctor":
        void this.runDoctor();
        return undefined;
      case "panel":
        return command;
      case "close":
        this.sink.request(this, { kind: "close" });
        return undefined;
      case "modelPicker":
      case "effortPicker":
      case "modePicker":
      case "settings":
      case "resume":
        return command;
    }
  }

  private async shell(command: string): Promise<void> {
    if (command === "") return;
    if (this.controller.snapshot.status.isTurnActive) {
      this.addNotice({ kind: "info", text: t("You can run shell commands once the reply finishes.") });
      return;
    }
    const tools = this.localTools;
    if (tools === undefined) {
      this.addNotice({ kind: "error", text: t("Shell commands can't run in this session.") });
      return;
    }
    const run = await runUserShell(tools, command, this.cwd);
    const output = [run.stdout, run.stderr].filter((part) => part !== "").join("\n");
    this.controller.addLocalTool(newToolCall({
      toolUseID: `shell-${newID()}`, name: USER_SHELL_TOOL, kind: "execute", input: { command },
      state: run.exitCode === 0 ? "succeeded" : "failed", result: output,
    }));
    this.appendContext(shellContext(command, run));
  }

  private chooseOption(command: Extract<NativeCommand, { kind: "option" }>): NativeCommand | undefined {
    const option = this.modelValue.status.configOptions.find((candidate) => candidate.category === command.category && candidate.options.length >= 2);
    if (option === undefined) {
      this.addNotice({ kind: "info", text: t("This agent's sessions don't have that setting.") });
      return undefined;
    }
    if (command.value === undefined) return command;
    const wanted = command.value.toLowerCase();
    const choice = option.options.find((candidate) => candidate.value.toLowerCase() === wanted || candidate.name.toLowerCase() === wanted);
    if (choice === undefined) {
      const values = option.options.map((candidate) => candidate.value).join(", ");
      this.addNotice({ kind: "info", text: t("That's not one of the choices · {values}", { values }) });
      return undefined;
    }
    this.setOption(option.id, choice.value);
    this.addNotice({ kind: "info", text: t("{name} · {name2}. Applies to this session only.", { name: option.name, name2: choice.name }) });
    return undefined;
  }

  private toggleVim(): void {
    const tools = this.localTools;
    if (tools === undefined) return;
    try {
      const on = toggleVimMode(tools.home, this.cwd);
      this.onInputPreferencesChanged?.();
      this.addNotice({
        kind: "info",
        text: on ? t("Turned on vim mode in the input.") : t("Turned off vim mode in the input."),
      });
    } catch (error) {
      this.addNotice({ kind: "error", text: t("Couldn't change vim mode · {error}", { error: errorMessage(error) }) });
    }
  }

  private attachedFiles(paths: readonly string[]): AttachedFile[] {
    const files: AttachedFile[] = [];
    for (const path of new Set(paths)) {
      let directory: boolean | undefined;
      try {
        if (isAbsolute(path)) directory = statSync(path).isDirectory();
      } catch {
        directory = undefined;
      }
      if (directory === undefined) {
        this.addNotice({ kind: "error", text: t("Couldn't find an attached file, so it was left out · {path}", { path }) });
      }
      else files.push({ path, directory });
    }
    return files;
  }

  async editExternally(text: string): Promise<void> {
    const tools = this.localTools;
    if (tools === undefined) throw new Error(t("An external editor can't be opened in this session."));
    const environment = await tools.environment();
    await editExternally(text, {
      runner: tools.runner, environment, openTerminal: tools.openTerminal,
      resolve: (name) => tools.resolve?.(name, environment),
    }, (edited) => this.injectComposer({ draft: edited }));
  }

  promptHistory(scope: "project" | "everywhere" = "project"): PromptHistoryItem[] {
    const file = this.promptHistoryFile;
    if (file === undefined) return [];
    return scope === "everywhere" ? file.everywhere() : file.recent(this.cwd);
  }

  private recordPrompt(text: string, pastes?: Record<string, string>): void {
    const display = text.trim();
    if (display === "" || this.promptHistoryFile === undefined) return;
    try {
      this.promptHistoryFile.append({
        display, project: this.cwd, timestamp: Date.now(),
        ...(this.sessionID !== undefined ? { sessionID: this.sessionID } : {}),
        ...(pastes !== undefined ? { pastes: Object.fromEntries(Object.entries(pastes).map(([key, value]) => [Number(key), value])) } : {}),
      });
    } catch {
    }
  }

  editQueued(id: string): WireQueuedMessage | undefined {
    const message = this.controller.takeQueued(id);
    if (message === undefined) return undefined;
    const wire = wireQueued(message);
    this.injectComposer({
      draft: wire.text, prepend: true, ...(wire.images.length > 0 ? { images: wire.images } : {}),
      ...(wire.files !== undefined ? { files: wire.files } : {}), ...(wire.snippets !== undefined ? { snippets: wire.snippets } : {}),
    });
    return wire;
  }

  setEffort(level: string): void {
    this.controller.setEffort(level);
  }

  setModel(value: string, carry?: ComposerInjection): void {
    const ref = this.models?.resolve(value, this) ?? { agent: this.agent, model: value };
    this.models?.chosen(ref);
    if (ref.agent === this.agent) {
      this.controller.setModel(ref.model);
      return;
    }
    this.sink.request(this, { kind: "switchAgent", ref, ...(carry !== undefined ? { carry } : {}) });
  }

  setOption(configID: string, value: string): void {
    this.controller.setOption(configID, value);
  }

  requestResume(entry: SessionHistoryEntry): void {
    this.sink.request(this, { kind: "resume", entry });
  }

  async askAside(rawQuestion: string): Promise<void> {
    const question = trimWhitespacesAndNewlines(rawQuestion);
    if (question === "") return;
    const entry: SideExchange = { id: `aside-${newID()}`, question, askedAt: Date.now() };
    const settle = (patch: Partial<SideExchange>): void => {
      this.asides = this.asides.map((exchange) => (exchange.id === entry.id ? { ...exchange, ...patch } : exchange));
      this.sink.head(this);
    };
    const previous = this.asides;
    this.asides = [...previous, entry];
    this.sink.head(this);
    const ask = this.sideQuestion;
    if (ask === undefined) {
      settle({ failed: t("Side questions aren't available in this session.") });
      return;
    }
    try {
      const answer = trimWhitespacesAndNewlines(await ask(this, sideThreadQuestion(previous, question)));
      settle(answer === "" ? { failed: t("No answer came back.") } : { answer });
    } catch (error) {
      settle({ failed: errorMessage(error) });
    }
  }

  clearAsides(): void {
    this.asides = this.asides.filter((exchange) => exchange.answer === undefined && exchange.failed === undefined);
    this.sink.head(this);
  }

  addDirectory(rawPath: string): void {
    const trimmed = rawPath.trim();
    if (trimmed === "") return;
    const home = this.localTools?.home ?? "";
    const expanded = trimmed === "~" && home !== "" ? home : trimmed.startsWith("~/") && home !== "" ? join(home, trimmed.slice(2)) : trimmed;
    const target = isAbsolute(expanded) ? resolve(expanded) : resolve(this.cwd, expanded);
    let isDir = false;
    try { isDir = existsSync(target) && statSync(target).isDirectory(); } catch { isDir = false; }
    if (!isDir) {
      this.addNotice({ kind: "error", text: t("Couldn't find the folder to add · {target}", { target }) });
      return;
    }
    this.extraDirectories.add(target);
    this.appendContext(`<system-reminder>The user added an additional working directory for this session: ${target}</system-reminder>`);
    this.addNotice({ kind: "info", text: t("Added a working folder · {target}", { target }) });
  }

  requestChangeCwd(directory: string): void {
    this.sink.request(this, { kind: "changeCwd", directory });
  }

  private async runDoctor(): Promise<void> {
    const tools = this.localTools;
    const extras = this.controller.definition.extras;
    if (tools === undefined || extras === undefined) {
      this.addNotice({ kind: "info", text: t("Diagnostics can't run in this session.") });
      return;
    }
    try {
      const env = await tools.environment();
      const exe = tools.resolve?.(this.controller.definition.kind, env) ?? this.controller.definition.kind;
      const cmd = extras.doctorCommand(exe);
      const quote = (part: string) => `'${part.replaceAll("'", "'\\''")}'`;
      const line = [cmd.executable, ...cmd.args].map(quote).join(" ");
      await tools.openTerminal(line);
      this.addNotice({ kind: "info", text: t("Opened diagnostics in Terminal · {label}", { label: cmd.label }) });
    } catch (error) {
      this.addNotice({ kind: "error", text: t("Couldn't open diagnostics · {error}", { error: errorMessage(error) }) });
    }
  }

  resolveMcpApproval(requestID: string, choice: "use" | "useAll" | "reject"): void {
    const pending = this.controller.snapshot.pending.find((candidate) => candidate.requestID === requestID);
    if (pending === undefined || pending.kind !== "mcpApproval") return;
    const home = this.localTools?.home;
    if (home !== undefined) {
      recordMcpApproval(this.controller.definition, { home, cwd: this.cwd }, pending.server, choice);
    }
    const servers = choice === "useAll"
      ? this.controller.snapshot.pending.flatMap((candidate) => (candidate.kind === "mcpApproval" ? [candidate.server] : []))
      : [pending.server];
    if (choice === "useAll") {
      for (const candidate of this.controller.snapshot.pending) {
        if (candidate.kind === "mcpApproval") this.controller.resolvePending(candidate.requestID);
      }
    } else {
      this.controller.resolvePending(requestID);
    }
    const text = choice === "useAll"
      ? t("Allowed all project MCP servers in this folder.")
      : choice === "use"
        ? t("Allowed the project MCP server \"{server}\".", { server: pending.server })
        : t("Denied the project MCP server \"{server}\".", { server: pending.server });
    void this.applyMcpApproval(servers, choice !== "reject").then((live) => {
      const when = live ? t("Applied to this session too.") : t("Applies from the next session.");
      this.addNotice({ kind: "info", text: `${text} ${when}` });
    });
  }

  private async applyMcpApproval(servers: readonly string[], enable: boolean): Promise<boolean> {
    if (servers.length === 0) return false;
    try {
      for (const server of servers) {
        if (await this.controller.mcpAct(enable ? "enable" : "disable", server, { liveOnly: true }) !== "live") return false;
      }
      return true;
    } catch {
      return false;
    }
  }

  toggleFastMode(on?: boolean): void {
    const option = this.extraOptions().find((candidate) => /fast/i.test(candidate.id) || /fast|빠른/i.test(candidate.label));
    if (option === undefined || option.choices.length < 2) {
      this.addNotice({ kind: "info", text: t("This agent or model doesn't support fast mode.") });
      return;
    }
    const isOnChoice = (value: string) => /^(on|true|enabled|1|fast)$/i.test(value);
    const onChoice = option.choices.find((choice) => isOnChoice(choice.value)) ?? option.choices[1]!;
    const offChoice = option.choices.find((choice) => choice !== onChoice) ?? option.choices[0]!;
    const target = on === undefined ? (option.current === onChoice.value ? offChoice : onChoice) : (on ? onChoice : offChoice);
    if (target.value === option.current) {
      this.addNotice({ kind: "info", text: t("Fast mode is already {label}.", { label: target.label }) });
      return;
    }
    this.setOption(option.id, target.value);
    this.addNotice({ kind: "info", text: t("Changed fast mode to {label}.", { label: target.label }) });
  }

  private exportConversation(rawPath?: string): void {
    const tools = this.localTools;
    const items = this.controller.snapshot.items;
    if (tools === undefined || !items.some((item) => item.content.kind === "user")) {
      this.addNotice({ kind: "info", text: t("No conversation to export.") });
      return;
    }
    try {
      const now = Date.now();
      let path: string;
      const custom = rawPath?.trim() ?? "";
      if (custom !== "") {
        const expanded = custom === "~" ? tools.home : custom.startsWith("~/") ? join(tools.home, custom.slice(2)) : custom;
        path = isAbsolute(expanded) ? expanded : resolve(this.cwd, expanded);
        mkdirSync(dirname(path), { recursive: true });
      } else {
        const directory = join(tools.home, "Downloads");
        mkdirSync(directory, { recursive: true });
        path = join(directory, exportFileName(this.title(), now));
      }
      writeFileSync(path, conversationMarkdown({ title: this.title(), cwd: this.cwd, exportedAt: now, items }));
      this.addNotice({ kind: "info", text: t("Exported the conversation · {path}", { path }) });
    } catch (error) {
      this.addNotice({ kind: "error", text: t("Couldn't export the conversation · {error}", { error: errorMessage(error) }) });
    }
  }

  fork(beforeItemID?: string): void {
    if (!this.hasConversation) {
      this.addNotice({ kind: "info", text: t("No conversation to fork.") });
      return;
    }
    this.sink.request(this, { kind: "fork", ...(beforeItemID !== undefined ? { beforeItemID } : {}) });
  }

  rewindPoints(coded: ReadonlySet<string>): RewindPoint[] {
    const points: RewindPoint[] = [];
    for (const item of this.controller.snapshot.items) {
      if (item.content.kind !== "user" || item.parentToolUseID !== undefined || this.controller.isAppTurn(item.id)) continue;
      const text = item.content.text.trim().split("\n")[0] ?? "";
      const label = text !== "" ? text : (item.files?.length ?? 0) > 0 ? t("Attached files") : item.imageCount > 0 ? t("Image") : "";
      if (label === "") continue;
      const code = coded.has(item.id) || (item.carried !== true && this.agentRewinds);
      points.push({ itemID: item.id, text: label.slice(0, 200), code, ...(item.startedAt !== undefined ? { at: item.startedAt } : {}) });
    }
    return points.reverse();
  }

  private get agentRewinds(): boolean {
    return this.controller.fidelity("fileRewind") === "native";
  }

  private agentChanges(rewind: FileRewind): RewindChange[] {
    const roots = [this.cwd];
    try {
      roots.push(realpathSync(this.cwd));
    } catch {
    }
    const removed = new Set(rewind.removed);
    const restored = new Set(rewind.restored);
    return rewind.files.map((file): RewindChange => {
      const root = roots.find((candidate) => file.startsWith(`${candidate}/`));
      return { path: root === undefined ? file : file.slice(root.length + 1), status: removed.has(file) ? "added" : restored.has(file) ? "deleted" : "modified" };
    });
  }

  async agentRewindPreview(itemID: string): Promise<{ changes: RewindChange[]; stat?: RewindStat } | undefined> {
    try {
      const preview = await this.controller.agentRewind(itemID, { dryRun: true });
      if (preview === undefined || !preview.canRewind) return undefined;
      const counted = preview.insertions !== undefined || preview.deletions !== undefined;
      return {
        changes: this.agentChanges(preview),
        ...(counted ? { stat: { insertions: preview.insertions ?? 0, deletions: preview.deletions ?? 0 } } : {}),
      };
    } catch {
      return undefined;
    }
  }

  async agentRewind(itemID: string): Promise<RewindChange[]> {
    const result = await this.controller.agentRewind(itemID, { dryRun: false });
    if (result === undefined) throw new Error(t("There's no code state to restore at this point."));
    if (!result.canRewind) throw new Error(result.error ?? t("There's no code state to restore at this point."));
    return this.agentChanges(result);
  }

  rewindPreview(itemID: string, changes: RewindChange[] | undefined, stat?: RewindStat): RewindPreview {
    const model = this.controller.snapshot;
    const main = model.items.filter((item) => item.parentToolUseID === undefined);
    const index = main.findIndex((item) => item.id === itemID);
    if (index === -1) throw new Error(t({ message: "Couldn't find the point to rewind to.", context: "live-session" }));
    const turns = main.slice(index).filter((item) => item.content.kind === "user").length;
    const plan = this.controller.branchPlan(itemID);
    return { turns, native: plan.kind !== "handoff", ...(changes !== undefined ? { changes } : {}), ...(changes !== undefined && stat !== undefined ? { stat } : {}) };
  }

  rewindConversation(itemID: string): void {
    this.sink.request(this, { kind: "rewind", itemID });
  }

  codeRewound(changes: readonly RewindChange[]): void {
    this.addNotice({
      kind: "info",
      text: changes.length === 0
        ? t("The code already matches that point.")
        : t("Restored the code to that point · {changesCount, plural, one {# file} other {# files}}", { changesCount: changes.length }),
    });
    if (changes.length > 0) this.appendContext(codeRewindContext(changes.length));
  }

  adoptHandoff(handoff: ConversationHandoff): void {
    this.appendContext(handoff.prompt);
    this.addNotice({ kind: "info", text: handoffNotice(handoff) });
  }

  async resumableHistory(excluding: ReadonlySet<string>): Promise<SessionHistoryEntry[]> {
    const listed = await this.controller.listSessions(this.cwd);
    return listed
      .filter((entry) => !excluding.has(entry.sessionID) && entry.sessionID !== this.sessionID)
      .map((entry) => ({
        sessionID: entry.sessionID, title: entry.title ?? "", cwd: entry.cwd ?? this.cwd, agent: this.agent,
        ...(entry.updatedAt !== undefined ? { updatedAt: entry.updatedAt } : {}),
      }));
  }

  addNotice(notice: Notice): void {
    this.controller.addNotice(notice);
  }

  respond(requestID: string, answer: { kind: "allow" } | { kind: "deny"; feedback?: string } | { kind: "option"; optionId: string }): void {
    const pending = this.controller.snapshot.pending.find((candidate) => candidate.requestID === requestID);
    if (pending === undefined || !isPermissionPending(pending)) return;
    let decision: PermissionDecision | undefined;
    switch (answer.kind) {
      case "allow": decision = allow(pending); break;
      case "deny": decision = deny(pending); break;
      case "option": decision = choose(pending, answer.optionId); break;
    }
    if (decision === undefined) return;
    const feedback = answer.kind === "deny" ? answer.feedback?.trim() ?? "" : "";
    this.controller.respond(requestID, feedback !== "" && decision.kind === "selected" ? { ...decision, feedback } : decision);
  }

  answer(requestID: string, answer: SessionAnswer): void {
    const pending = this.controller.snapshot.pending.find((candidate) => candidate.requestID === requestID);
    if (pending === undefined || pending.kind !== "elicitation") return;
    if (answer.action !== "accept" || pending.elicitation.mode === "url") {
      this.controller.answer(requestID, elicitationAnswer(answer.action));
      return;
    }
    const built = elicitationContent(pending.fields, answer.values ?? {});
    if ("invalid" in built) throw new Error(t("Fill in the \"{invalid}\" field.", { invalid: built.invalid }));
    this.controller.answer(requestID, elicitationAnswer("accept", built.content));
  }

  interrupt(): void {
    this.controller.interrupt();
  }

  private plan(prompt: string, images: ImageAttachment[]): void {
    const status = this.controller.snapshot.status;
    if (!status.modes.some((mode) => mode.id === SESSION_MODE.plan)) {
      this.addNotice({ kind: "info", text: t("This agent has no plan mode.") });
      if (prompt !== "" || images.length > 0) this.send(prompt, images);
      return;
    }
    if (status.permissionMode !== SESSION_MODE.plan) this.setPermissionMode(SESSION_MODE.plan);
    else if (prompt === "" && images.length === 0) this.addNotice({ kind: "info", text: t("Already in plan mode.") });
    if (prompt !== "" || images.length > 0) this.send(prompt, images);
  }

  setPermissionMode(value: string): void {
    const current = this.controller.snapshot.status.permissionMode;
    if (value === SESSION_MODE.plan && current !== SESSION_MODE.plan) this.modeBeforePlan = current;
    else if (value !== SESSION_MODE.plan) this.modeBeforePlan = undefined;
    this.controller.setPermissionMode(value);
  }

  get previousMode(): string | undefined {
    return this.modeBeforePlan;
  }

  async close(options?: SessionClose): Promise<void> {
    await this.controller.close(options);
  }

  terminateNow(): void {
    this.controller.terminateNow();
  }

  closeBlank(): Promise<void> {
    return this.controller.closeBlank();
  }
}
