import { randomUUID } from "node:crypto";
import { homedir } from "node:os";
import type { PromptOrigin, SessionConfigOption, TurnUsage } from "../../shared/session/agent-protocol.ts";
import { contextUsageFromResponse } from "../../shared/session/context-usage.ts";
import { jarr, jget, jnum, jobj, jstr, type JSONObject, type JSONValue } from "../../shared/session/json-value.ts";
import type { GateDecision } from "../gate/gate-call.ts";
import { t } from "../../shared/i18n.ts";
import { planResetLabel, type PlanUsage, type PlanUsageLimit } from "../../shared/session/plan-usage.ts";
import type { McpAction, McpServerState } from "../../shared/session/session-panel.ts";
import type { AgentSessionSpec } from "../agents/agent.ts";
import {
  AgentAuthRequired, AgentError, AgentUnsupported, NO_SESSION_ABILITIES,
  type AgentConnection, type AgentConnectionEvents, type AgentInspectTopic, type AgentMcpControl, type AgentOptions, type FileRewind, type ForkPoint,
  type InspectSection, type ListedSession, type McpSignIn, type PromptInput, type ReloadOutcome, type SessionOpen, type SessionOpened, type SteerOutcome,
  type TaskOutput, type TurnResult,
} from "../connection/connection.ts";
import { AgentProcess, type AgentLaunchCommand, type AgentTransport } from "../connection/process.ts";
import { CLAUDE_GATED_TOOLS, claudeGate, type ClaudeLaunchSession } from "./agent.ts";
import { titleOfFile } from "./history.ts";
import { hookSections, permissionSections, statusSections } from "./inspect.ts";
import { ClaudeStream, decodeCommands, decodeMcpServers } from "./messages.ts";
import { availableModes, changeRequests, configOptions, currentModel, decodeModels, type ClaudeChoices } from "./options.ts";
import { askUserQuestion, claudePermission, mcpElicitation } from "./permissions.ts";
import {
  claudeForkTarget, claudeHumanTurn, claudeTranscriptPath, listClaudeSessions, readClaudeChain, readClaudeSubagents, readClaudeTranscript,
} from "./transcript.ts";
import { ClaudeWire } from "./wire.ts";

export interface ClaudeConnectionInit {
  spec: AgentSessionSpec;
  open: SessionOpen;
  command(session: ClaudeLaunchSession): AgentLaunchCommand;
  transport?: AgentTransport;
}

const GATE_CALLBACK = "soguem_gate";
const SKILL_SHELL_GATE_CALLBACK = "soguem_gate_skill_shell";
const GATE_EVENTS: Readonly<Record<string, string>> = { [GATE_CALLBACK]: "PreToolUse", [SKILL_SHELL_GATE_CALLBACK]: "PreSkillShellCommand" };

const usageWindows = (): readonly (readonly [string, string])[] => [
  ["five_hour", t("5-hour limit")], ["seven_day", t("Weekly · All models")],
  ["seven_day_opus", t("Weekly · Opus")], ["seven_day_sonnet", t("Weekly · Sonnet")],
];
const GATE_TIMEOUT_SECONDS = 60;

function fileLink(file: { path: string; directory: boolean }): string {
  const name = file.path.split("/").filter((part) => part !== "").at(-1) ?? file.path;
  return `[@${file.directory ? `${name}/` : name}](file://${encodeURI(file.path)})`;
}

export function claudeContent(input: PromptInput): JSONValue[] {
  const blocks: JSONValue[] = [];
  for (const image of input.images) {
    blocks.push({ type: "image", source: { type: "base64", media_type: image.mediaType, data: Buffer.from(image.data).toString("base64") } });
  }
  if (input.text.trim() !== "") blocks.push({ type: "text", text: input.text });
  for (const file of input.files) blocks.push({ type: "text", text: fileLink(file) });
  if (blocks.length === 0) blocks.push({ type: "text", text: "" });
  return blocks;
}

function loggedOut(account: JSONValue | undefined): boolean {
  if (jobj(account) === undefined) return false;
  const source = (key: string): boolean => {
    const value = jstr(jget(account, key));
    return value !== undefined && value !== "none";
  };
  const provider = jstr(jget(account, "apiProvider"));
  return jstr(jget(account, "email")) === undefined && !source("tokenSource") && !source("apiKeySource")
    && (provider === undefined || provider === "firstParty");
}

function gateAnswer(event: string, decision: GateDecision | undefined): JSONValue {
  const output = claudeGate.output(decision) as JSONObject;
  const specific = jobj(output.hookSpecificOutput);
  return specific === undefined ? output : { hookSpecificOutput: { ...specific, hookEventName: event } };
}

function wireOrigin(origin: PromptOrigin | undefined): JSONObject | undefined {
  return origin?.kind === "human" ? { kind: "human" } : undefined;
}

interface OpenPrompt {
  id: string;
  resolve(result: TurnResult): void;
  reject(error: Error): void;
  ran: boolean;
}

function turnUsage(usage: JSONValue | undefined): TurnUsage | undefined {
  if (jobj(usage) === undefined) return undefined;
  const input = jnum(jget(usage, "input_tokens"));
  const output = jnum(jget(usage, "output_tokens"));
  const cached = jnum(jget(usage, "cache_read_input_tokens"));
  const created = jnum(jget(usage, "cache_creation_input_tokens"));
  return {
    ...(input !== undefined ? { inputTokens: input } : {}),
    ...(output !== undefined ? { outputTokens: output } : {}),
    ...(cached !== undefined ? { cachedReadTokens: cached } : {}),
    totalTokens: (input ?? 0) + (output ?? 0) + (cached ?? 0) + (created ?? 0),
  };
}

const mcpNeedsAuth = (): string => t("This server needs authentication. Sign in, then reconnect.");

export class ClaudeConnection implements AgentConnection {
  private wire: ClaudeWire | undefined;
  private events: AgentConnectionEvents | undefined;
  private stream: ClaudeStream | undefined;
  private readonly sessionID: string;
  private currentSessionID: string;
  private readonly home: string;
  private choices: ClaudeChoices | undefined;
  private prompts: OpenPrompt[] = [];
  private lastResult: TurnResult = { stopReason: "end_turn" };
  private ownTurn = false;
  private cancelling = false;
  private title: string | undefined;
  private opened = false;
  private initialized = false;
  private version: string | undefined;

  constructor(private readonly init: ClaudeConnectionInit) {
    this.sessionID = init.open.kind === "resume" ? init.open.sessionID : randomUUID();
    this.currentSessionID = this.sessionID;
    this.home = init.spec.env.HOME || homedir();
  }

  get isRunning(): boolean {
    return this.wire?.isRunning ?? false;
  }

  start(events: AgentConnectionEvents): number | undefined {
    this.events = events;
    const { spec } = this.init;
    this.stream = new ClaudeStream({
      update: (update) => {
        if (update.kind === "conversationReset") this.currentSessionID = update.sessionID;
        if (update.kind === "mode" && this.choices !== undefined) {
          if (this.choices.mode === update.modeID) return;
          this.choices = { ...this.choices, mode: update.modeID };
          events.update({ kind: "configOptions", options: configOptions(this.choices) });
          return;
        }
        events.update(update);
      },
      backgroundTask: (update) => events.backgroundTask?.(update),
      mcpServers: (servers) => events.mcpServers?.(servers),
    }, spec.cwd);
    const transport = this.init.transport ?? new AgentProcess(this.init.command({ sessionID: this.sessionID, open: this.init.open }));
    const wire = new ClaudeWire(transport, {
      message: (message) => this.receive(message),
      request: (request, signal) => this.answer(request, signal),
      exited: (code, stderrTail) => {
        const failed = this.prompts.splice(0);
        for (const prompt of failed) prompt.reject(new AgentError("closed", t("The Claude process ended.")));
        events.exited(code, stderrTail);
      },
    });
    this.wire = wire;
    return wire.start();
  }

  private requireWire(): ClaudeWire {
    if (this.wire === undefined) throw new AgentError("closed", t("The agent hasn't been started."));
    return this.wire;
  }

  private async handshake(): Promise<{ choices: ClaudeChoices; initialized: JSONValue }> {
    const wire = this.requireWire();
    const { spec } = this.init;
    const bare = spec.bare === true;
    const append = spec.systemPromptAppend;
    this.initialized = true;
    const initialized = await wire.request({
      subtype: "initialize",
      ...(bare ? {} : {
        promptSuggestions: true,
        perTaskStopAffordance: true,
        ...(append !== undefined && append !== "" ? { appendSystemPrompt: append } : {}),
        ...(spec.gate !== undefined ? {
          hooks: {
            PreToolUse: [{ matcher: CLAUDE_GATED_TOOLS, hookCallbackIds: [GATE_CALLBACK], timeout: GATE_TIMEOUT_SECONDS }],
            PreSkillShellCommand: [{ hookCallbackIds: [SKILL_SHELL_GATE_CALLBACK], timeout: GATE_TIMEOUT_SECONDS }],
          },
        } : {}),
      }),
    }, 120_000);
    const [settings, binary] = await Promise.all([
      wire.request({ subtype: "get_settings" }, 30_000).catch((): JSONValue => ({})),
      bare ? Promise.resolve(undefined) : wire.request({ subtype: "get_binary_version" }, 10_000).catch(() => undefined),
    ]);
    this.version = jstr(jget(binary, "version"));
    const models = decodeModels(jget(initialized, "models"));
    const model = currentModel(models, jstr(jget(settings, "applied", "model")), jstr(jget(settings, "effective", "model")));
    const choices: ClaudeChoices = {
      models, model,
      effort: jstr(jget(settings, "applied", "effort")) ?? "default",
      fast: jstr(jget(initialized, "fast_mode_state")) === "on",
      ultracode: jget(settings, "applied", "ultracode") === true,
      ultracodeAvailable: jget(settings, "applied", "ultracodeAvailable") === true,
      mode: jstr(jget(initialized, "current_permission_mode")) ?? "default",
      allowBypass: process.getuid?.() !== 0,
    };
    const styles = (jarr(jget(initialized, "available_output_styles")) ?? []).flatMap((style): string[] => (typeof style === "string" && style !== "" ? [style] : []));
    if (styles.length > 0) {
      choices.outputStyles = styles;
      choices.outputStyle = jstr(jget(settings, "effective", "outputStyle")) ?? jstr(jget(initialized, "output_style")) ?? styles[0]!;
    }
    if (jstr(jget(settings, "effective", "effortLevel")) === undefined) choices.effort = "default";
    return { choices, initialized };
  }

  async open(): Promise<SessionOpened> {
    const { choices, initialized } = await this.handshake();
    if (loggedOut(jget(initialized, "account"))) throw new AgentAuthRequired();
    this.choices = choices;
    const events = this.events!;
    const { open, spec } = this.init;
    events.update({ kind: "commands", commands: decodeCommands(jget(initialized, "commands")) });
    if ((open.kind === "resume" && open.replay) || open.kind === "fork") {
      const path = claudeTranscriptPath(this.home, spec.cwd, open.sessionID);
      if (path !== undefined) {
        for (const entry of readClaudeTranscript(path, open.kind === "fork" ? open.at : undefined)) this.stream!.receive(entry, true);
        for (const subagent of readClaudeSubagents(path)) {
          for (const entry of subagent.entries) this.stream!.receive(entry, true);
        }
        this.stream!.replayed();
        if (open.kind === "resume") this.announceTitle(path);
      }
    }
    this.opened = true;
    void this.refreshContext();
    void this.requireWire().request({ subtype: "mcp_status" }, 30_000)
      .then((status) => events.mcpServers?.(decodeMcpServers(jget(status, "mcpServers"))), () => undefined);
    return {
      sessionID: this.sessionID,
      ...(this.version !== undefined ? { agentVersion: this.version } : {}),
      modes: { current: choices.mode, modes: availableModes(choices) },
      configOptions: configOptions(choices),
      abilities: {
        ...NO_SESSION_ABILITIES, fork: true, steering: true, denyFeedback: true, sideQuestion: true, stopTask: true, mcpControl: true,
        taskOutput: true, reload: true, inspect: true, background: true, rename: true,
        fileRewind: spec.bare !== true,
      },
    };
  }

  async options(): Promise<AgentOptions> {
    const { choices } = await this.handshake();
    return { modes: availableModes(choices), configOptions: configOptions(choices) };
  }

  private async refreshContext(): Promise<void> {
    try {
      const usage = await this.requireWire().request({ subtype: "get_context_usage" }, 30_000);
      this.stream?.setContext(jnum(jget(usage, "totalTokens")), jnum(jget(usage, "maxTokens")), contextUsageFromResponse(usage));
    } catch {
    }
  }

  private announceTitle(path?: string): void {
    const file = path ?? claudeTranscriptPath(this.home, this.init.spec.cwd, this.currentSessionID);
    if (file === undefined) return;
    const title = titleOfFile(file);
    if (title === undefined || title === this.title) return;
    this.title = title;
    this.events?.update({ kind: "sessionInfo", title });
  }

  private receive(message: JSONObject): void {
    const type = jstr(message.type);
    if (type === "system" && jstr(message.subtype) === "session_state_changed") {
      const state = jstr(message.state);
      if (state === "running") this.running();
      else if (state === "idle") this.settleIdle();
      return;
    }
    this.stream?.receive(message);
    if (type === "result") this.turnEnded(message);
  }

  private running(): void {
    for (const prompt of this.prompts) prompt.ran = true;
    if (!this.opened || this.ownTurn || this.prompts.length > 0) return;
    this.ownTurn = true;
    this.events?.agentTurn?.({ kind: "began" });
  }

  private owners(message: JSONObject): OpenPrompt[] {
    const ids = new Set((Array.isArray(message.user_message_uuids) ? message.user_message_uuids : []).filter((id): id is string => typeof id === "string"));
    if (ids.size > 0) return this.prompts.filter((prompt) => ids.has(prompt.id));
    const origin = jstr(jget(message.origin, "kind"));
    if (origin !== undefined && origin !== "human") return [];
    return this.prompts.slice(0, 1);
  }

  private turnEnded(message: JSONObject): void {
    const usage = turnUsage(message.usage);
    const subtype = jstr(message.subtype) ?? "success";
    const cancelled = this.cancelling;
    this.cancelling = false;
    const owners = this.owners(message);
    this.prompts = this.prompts.filter((prompt) => !owners.includes(prompt));
    for (const waiting of this.prompts) waiting.ran = true;
    let failure: string | undefined;
    let stopReason = jstr(message.stop_reason) ?? "end_turn";
    if (cancelled) stopReason = "cancelled";
    else if (subtype === "error_max_turns") stopReason = "max_turn_requests";
    else if (subtype === "error_max_budget_usd") stopReason = "max_budget";
    else if (subtype !== "success" || message.is_error === true) {
      const errors = Array.isArray(message.errors) ? message.errors.filter((error): error is string => typeof error === "string") : [];
      failure = jstr(message.result) ?? (errors.length > 0 ? errors.join("\n") : t("The turn ended with {subtype}.", { subtype }));
    }
    this.lastResult = { stopReason, ...(usage !== undefined ? { usage } : {}) };
    for (const prompt of owners) {
      if (failure !== undefined) prompt.reject(new Error(failure));
      else prompt.resolve(this.lastResult);
    }
    this.ownTurn = false;
    if (owners.length === 0) this.events?.agentTurn?.({ kind: "ended", result: this.lastResult, ...(failure !== undefined ? { failure } : {}) });
    this.announceTitle();
    void this.refreshContext();
  }

  private settleIdle(): void {
    const merged = this.prompts.filter((prompt) => prompt.ran);
    this.prompts = this.prompts.filter((prompt) => !prompt.ran);
    if (this.prompts.length === 0) this.cancelling = false;
    for (const prompt of merged) prompt.resolve(this.lastResult);
    if (this.ownTurn) {
      this.ownTurn = false;
      this.events?.agentTurn?.({ kind: "ended", result: { stopReason: "end_turn" } });
    }
  }

  private async answer(request: JSONObject, withdrawn: AbortSignal): Promise<JSONValue> {
    const events = this.events!;
    switch (jstr(request.subtype)) {
      case "can_use_tool": {
        const toolUseID = jstr(request.tool_use_id);
        const stamp = (result: JSONObject): JSONObject => (toolUseID === undefined ? result : { ...result, toolUseID });
        if (jstr(request.tool_name) === "AskUserQuestion") {
          const question = askUserQuestion(request);
          if (question === undefined) return stamp({ behavior: "allow", updatedInput: jobj(request.input) ?? {} });
          return stamp(question.answer(await events.elicitation(question.elicitation, withdrawn)));
        }
        const modes = new Set(this.choices === undefined ? [] : availableModes(this.choices).map((mode) => mode.id));
        const permission = claudePermission(request, this.init.spec.cwd, modes);
        const { result } = permission.answer(await events.permission(permission.request, withdrawn));
        return stamp(result);
      }
      case "hook_callback": {
        const event = GATE_EVENTS[jstr(request.callback_id) ?? ""];
        if (event === undefined) return {};
        const gate = this.init.spec.gate;
        const call = claudeGate.call(request.input);
        if (gate === undefined) return {};
        if (call === undefined) return gateAnswer(event, { kind: "ask", reason: t("Couldn't read the tool call, so asking.") });
        try {
          return gateAnswer(event, gate(call));
        } catch {
          return gateAnswer(event, { kind: "ask", reason: t("The gate couldn't judge this call, so asking.") });
        }
      }
      case "elicitation":
        return events.elicitation(mcpElicitation(request), withdrawn);
      default:
        throw new AgentUnsupported(`이 앱은 ${String(request.subtype)} 요청을 받지 않습니다.`);
    }
  }

  private userMessage(input: PromptInput, id: string, priority?: "next"): JSONObject {
    const origin = wireOrigin(input.origin);
    return {
      type: "user", uuid: id, session_id: this.currentSessionID, parent_tool_use_id: null,
      message: { role: "user", content: claudeContent(input) },
      ...(origin !== undefined ? { origin } : {}),
      ...(priority !== undefined ? { priority } : {}),
    };
  }

  prompt(input: PromptInput): Promise<TurnResult> {
    const wire = this.wire;
    if (wire === undefined || !this.opened) return Promise.reject(new AgentError("closed", t("The session isn't running.")));
    return new Promise<TurnResult>((resolve, reject) => {
      const id = randomUUID();
      this.prompts.push({ id, resolve, reject, ran: false });
      wire.send(this.userMessage(input, id));
    });
  }

  async steer(input: PromptInput): Promise<SteerOutcome> {
    const wire = this.wire;
    if (wire === undefined || this.prompts.length === 0) return "idle";
    wire.send(this.userMessage(input, randomUUID(), "next"));
    return "injected";
  }

  cancel(): void {
    if (this.wire === undefined || (this.prompts.length === 0 && !this.ownTurn)) return;
    this.cancelling = true;
    void this.wire.request({ subtype: "interrupt" }, 15_000).catch(() => undefined);
  }

  async setConfig(configID: string, value: string): Promise<SessionConfigOption[] | undefined> {
    const choices = this.choices;
    if (choices === undefined) throw new AgentError("closed", t("The session isn't running."));
    const change = changeRequests(choices, configID, value);
    if (change === undefined) throw new AgentError("not-found", t("This agent doesn't have that setting or value."));
    const wire = this.requireWire();
    for (const request of change.requests) await wire.request(request, 30_000);
    this.choices = change.next;
    return configOptions(change.next);
  }

  async listSessions(cwd: string): Promise<ListedSession[]> {
    return listClaudeSessions(this.home, cwd);
  }

  async fork(point?: ForkPoint): Promise<SessionOpen> {
    if (point === undefined) return { kind: "fork", sessionID: this.currentSessionID };
    const path = claudeTranscriptPath(this.home, this.init.spec.cwd, this.currentSessionID);
    const at = path === undefined ? undefined : claudeForkTarget(readClaudeChain(path), point);
    if (at === undefined) throw new AgentError("not-found", t("Couldn't find the point to fork from."));
    return { kind: "fork", sessionID: this.currentSessionID, at };
  }

  async sideQuestion(question: string): Promise<string | undefined> {
    const answer = await this.requireWire().request({ subtype: "side_question", question }, 180_000);
    const text = jstr(jget(answer, "response"));
    return text === undefined || text.trim() === "" ? undefined : text;
  }

  async planUsage(): Promise<PlanUsage> {
    const wire = this.requireWire();
    if (!this.opened && !this.initialized) {
      this.initialized = true;
      await wire.request({ subtype: "initialize" }, 60_000);
    }
    const usage = await wire.request({ subtype: "get_usage", skip_behaviors: true }, 60_000);
    const limits: PlanUsageLimit[] = [];
    for (const [window, label] of usageWindows()) {
      const utilization = jnum(jget(usage, "rate_limits", window, "utilization"));
      if (utilization === undefined) continue;
      const resetsAt = jstr(jget(usage, "rate_limits", window, "resets_at"));
      limits.push({ label, utilization, ...(resetsAt !== undefined ? { resetsAt: planResetLabel(resetsAt) } : {}) });
    }
    const subscription = jstr(jget(usage, "subscription_type"));
    return {
      limits, fetchedAt: Date.now(),
      ...(subscription !== undefined ? { subscription } : {}),
      ...(limits.length === 0 ? {
        note: jget(usage, "rate_limits_available") === false
          ? t("This plan doesn't report limits.")
          : t("No limits apply right now."),
      } : {}),
    };
  }

  async stopTask(taskID: string): Promise<void> {
    if (taskID.startsWith("tool:")) throw new AgentError("not-found", t("This isn't a task the agent reported."));
    await this.requireWire().request({ subtype: "stop_task", task_id: taskID }, 30_000);
  }

  async taskOutput(taskID: string): Promise<TaskOutput | undefined> {
    try {
      const answer = await this.requireWire().request({ subtype: "get_task_output", task_id: taskID }, 15_000);
      const text = jstr(jget(answer, "output"));
      return text === undefined ? undefined : { text, truncated: jget(answer, "truncated") === true };
    } catch {
      return undefined;
    }
  }

  async rewindFiles(point: ForkPoint, options: { dryRun: boolean }): Promise<FileRewind> {
    const wire = this.requireWire();
    const path = "turn" in point ? claudeTranscriptPath(this.home, this.init.spec.cwd, this.currentSessionID) : undefined;
    const id = claudeHumanTurn(path === undefined ? [] : readClaudeTranscript(path), point);
    if (id === undefined) return { canRewind: false, files: [], error: t("Couldn't find the point to rewind to.") };
    const decode = (answer: JSONValue): FileRewind => {
      const files = (Array.isArray(jget(answer, "filesChanged")) ? jget(answer, "filesChanged") as JSONValue[] : [])
        .filter((file): file is string => typeof file === "string");
      const insertions = jnum(jget(answer, "insertions"));
      const deletions = jnum(jget(answer, "deletions"));
      const error = jstr(jget(answer, "error"));
      return {
        canRewind: jget(answer, "canRewind") === true, files,
        ...(insertions !== undefined ? { insertions } : {}),
        ...(deletions !== undefined ? { deletions } : {}),
        ...(error !== undefined ? { error: /no file checkpoint/i.test(error) ? t("The agent left no file checkpoint for this message.") : error } : {}),
      };
    };
    const preview = decode(await wire.request({ subtype: "rewind_files", user_message_id: id, dry_run: true }, 60_000));
    if (options.dryRun || !preview.canRewind) return preview;
    const done = decode(await wire.request({ subtype: "rewind_files", user_message_id: id }, 120_000));
    return done.canRewind ? { ...preview, canRewind: true } : done;
  }

  async reload(): Promise<ReloadOutcome> {
    const wire = this.requireWire();
    if (this.prompts.length > 0 || this.ownTurn) throw new AgentError("busy", t("Can't reload while a turn is running. Try again after the turn ends."));
    const skills = await wire.request({ subtype: "reload_skills" }, 60_000).catch((): JSONValue => ({}));
    await wire.request({ subtype: "reload_output_styles" }, 60_000).catch(() => undefined);
    const plugins = await wire.request({ subtype: "reload_plugins", refuse_if_busy: true }, 120_000);
    const commands = jget(plugins, "commands");
    if (Array.isArray(commands)) this.events?.update({ kind: "commands", commands: decodeCommands(commands) });
    const servers = jget(plugins, "mcpServers");
    if (Array.isArray(servers)) this.events?.mcpServers?.(decodeMcpServers(servers));
    const count = (value: JSONValue | undefined): number => (Array.isArray(value) ? value.length : 0);
    const errors = jnum(jget(plugins, "error_count")) ?? 0;
    const counts = { plugins: count(jget(plugins, "plugins")), skills: count(jget(skills, "skills")), commands: count(commands) };
    const parts = [`플러그인 ${counts.plugins}개`, `스킬 ${counts.skills}개`, `명령 ${counts.commands}개`];
    return {
      summary: (errors > 0 ? t("Reloaded {plugins, plural, one {# plugin} other {# plugins}} · {skills, plural, one {# skill} other {# skills}} · {commands, plural, one {# command} other {# commands}} · {errors, plural, one {# error} other {# errors}}", { plugins: counts.plugins, skills: counts.skills, commands: counts.commands, errors, parts: parts.join(" · ") }) : t("Reloaded {plugins, plural, one {# plugin} other {# plugins}} · {skills, plural, one {# skill} other {# skills}} · {commands, plural, one {# command} other {# commands}}", { plugins: counts.plugins, skills: counts.skills, commands: counts.commands, parts: parts.join(" · ") })),
    };
  }

  async sendToBackground(toolUseID?: string): Promise<void> {
    await this.requireWire().request({ subtype: "background_tasks", ...(toolUseID !== undefined ? { tool_use_id: toolUseID } : {}) }, 30_000);
  }

  async rename(title: string): Promise<void> {
    await this.requireWire().request({ subtype: "rename_session", title, source: "host", session_id: this.currentSessionID }, 30_000);
    this.title = title;
  }

  async inspect(topic: AgentInspectTopic): Promise<InspectSection[]> {
    const wire = this.requireWire();
    const ask = (subtype: string): Promise<JSONValue | undefined> => wire.request({ subtype }, 30_000).catch(() => undefined);
    switch (topic) {
      case "status": {
        const [status, version] = await Promise.all([ask("get_status"), ask("get_binary_version")]);
        return statusSections(status, version);
      }
      case "permissions": return permissionSections(await ask("list_permission_rules"), this.init.spec.cwd);
      case "hooks": return hookSections(await ask("get_hooks_listing"));
    }
  }

  get mcp(): AgentMcpControl | undefined {
    const wire = this.wire;
    if (wire === undefined) return undefined;
    const status = async (): Promise<McpServerState[]> =>
      decodeMcpServers(jget(await wire.request({ subtype: "mcp_status" }, 30_000), "mcpServers"));
    return {
      status,
      act: async (action: McpAction, server: string): Promise<void> => {
        if (action === "reconnect") {
          await wire.request({ subtype: "mcp_reconnect", serverName: server }, 60_000).catch((error: unknown) => {
            if (error instanceof AgentError && error.message.includes("needs-auth")) throw new AgentError("rejected", mcpNeedsAuth());
            throw error;
          });
        } else await wire.request({ subtype: "mcp_toggle", serverName: server, enabled: action === "enable" }, 60_000);
        this.events?.mcpServers?.(await status());
      },
      signIn: async (server: string): Promise<McpSignIn> => {
        const answer = await wire.request({ subtype: "mcp_authenticate", serverName: server }, 60_000);
        const url = jstr(jget(answer, "authUrl"));
        return { ...(url !== undefined ? { url } : {}), reconnects: url === undefined || jget(answer, "callbackExpected") === true };
      },
    };
  }

  async close(): Promise<void> {}

  closeInput(): void {
    this.wire?.closeInput();
  }

  signal(signal: number): void {
    this.wire?.signal(signal);
  }
}
