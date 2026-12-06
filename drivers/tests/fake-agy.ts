import type { AgentTransport, AgentTransportEvents } from "../connection/process.ts";
import type { JSONObject, JSONValue } from "../../shared/session/json-value.ts";

export interface FakeAgyInit {
  sessionID?: string;
  modes?: { current: string; ids: string[] };
  configOptions?: JSONObject[];
  newSessionError?: { code: number; message: string };
  modeOnly?: boolean;
}

export type AgyPromptScript = (agent: FakeAgy, input: { sessionID: string; prompt: JSONValue[]; text: string }) => Promise<string | void> | string | void;

const DEFAULT_MODES = { current: "default", ids: ["default", "acceptEdits", "plan", "bypassPermissions"] };

function defaultConfig(modes: { current: string; ids: string[] }): JSONObject[] {
  return [
    {
      id: "model", name: "Model", category: "model", type: "select", currentValue: "sonnet",
      options: [{ value: "sonnet", name: "Sonnet" }, { value: "haiku", name: "Haiku" }],
    },
    {
      id: "effort", name: "Effort", category: "thought_level", type: "select", currentValue: "medium",
      options: [{ value: "low", name: "Low" }, { value: "medium", name: "Medium" }, { value: "high", name: "High" }],
    },
    {
      id: "mode", name: "Mode", category: "mode", type: "select", currentValue: modes.current,
      options: modes.ids.map((id) => ({ value: id, name: id })),
    },
  ];
}

export class FakeAgy implements AgentTransport {
  readonly received: JSONObject[] = [];
  readonly sessionParams: { method: string; params: JSONObject }[] = [];
  readonly prompts: { sessionID: string; text: string; prompt: JSONValue[] }[] = [];
  readonly configChanges: { configId: string; value: string }[] = [];
  readonly closed: string[] = [];
  clientCapabilities: JSONValue | undefined;
  private running_ = 0;
  cancelled = 0;
  replay: JSONObject[] = [];
  readonly replays = new Map<string, JSONObject[]>();
  listed: JSONObject[] = [];
  script: AgyPromptScript | undefined;

  configError: { code: number; message: string } | undefined;

  private events: AgentTransportEvents | undefined;
  private running = false;
  private nextID = 1;
  private readonly waiting = new Map<number, (result: JSONValue) => void>();
  private config: JSONObject[];
  private sessions = 0;

  constructor(private readonly init: FakeAgyInit = {}) {
    this.config = init.configOptions ?? defaultConfig(init.modes ?? DEFAULT_MODES).filter((option) => init.modeOnly !== true || option.id !== "mode");
  }

  get isRunning(): boolean {
    return this.running;
  }

  start(events: AgentTransportEvents): number | undefined {
    this.events = events;
    this.running = true;
    return undefined;
  }

  write(line: string): void {
    const message = JSON.parse(line) as JSONObject;
    this.received.push(message);
    const id = message.id;
    const method = typeof message.method === "string" ? message.method : undefined;
    if (method === undefined) {
      if (typeof id === "number") {
        const resolve = this.waiting.get(id);
        this.waiting.delete(id);
        resolve?.((message.result ?? null) as JSONValue);
      }
      return;
    }
    const params = (message.params ?? {}) as JSONObject;
    if (id === undefined) {
      if (method === "session/cancel") this.cancelled += 1;
      return;
    }
    void this.answer(id as JSONValue, method, params);
  }

  closeInput(): void {
    this.exit(0);
  }

  signal(_signal: number): void {
    this.exit(143);
  }

  exit(code: number, stderrTail = ""): void {
    if (!this.running) return;
    this.running = false;
    queueMicrotask(() => this.events?.exited(code, stderrTail));
  }

  update(sessionID: string, update: JSONObject): void {
    this.send({ jsonrpc: "2.0", method: "session/update", params: { sessionId: sessionID, update } });
  }

  request(method: string, params: JSONObject): Promise<JSONValue> {
    const id = 10_000 + this.nextID;
    this.nextID += 1;
    return new Promise((resolve) => {
      this.waiting.set(id, resolve);
      this.send({ jsonrpc: "2.0", id, method, params });
    });
  }

  say(sessionID: string, text: string): void {
    this.update(sessionID, { sessionUpdate: "agent_message_chunk", content: { type: "text", text } });
  }

  get sessionID(): string {
    return this.init.sessionID ?? `fake-session-${this.sessions}`;
  }

  private send(message: JSONObject): void {
    const line = JSON.stringify(message);
    queueMicrotask(() => this.events?.line(line));
  }

  private reply(id: JSONValue, result: JSONValue): void {
    this.send({ jsonrpc: "2.0", id, result });
  }

  private async answer(id: JSONValue, method: string, params: JSONObject): Promise<void> {
    switch (method) {
      case "initialize":
        this.clientCapabilities = params.clientCapabilities;
        this.reply(id, {
          protocolVersion: 1,
          agentCapabilities: {
            loadSession: true, promptCapabilities: { image: true },
            sessionCapabilities: { resume: {}, close: {}, load: {}, list: {}, additionalDirectories: {} },
          },
          authMethods: [],
        });
        return;
      case "session/new":
      case "session/load":
      case "session/resume": {
        this.sessionParams.push({ method, params });
        if (method === "session/new" && this.init.newSessionError !== undefined) {
          this.send({ jsonrpc: "2.0", id, error: this.init.newSessionError });
          return;
        }
        if (method === "session/new") this.sessions += 1;
        const sessionID = method === "session/new" ? this.sessionID : String(params.sessionId);
        if (method === "session/load") for (const update of this.replays.get(sessionID) ?? this.replay) this.update(sessionID, update);
        const modes = this.init.modes ?? DEFAULT_MODES;
        this.reply(id, {
          ...(method === "session/new" ? { sessionId: sessionID } : {}),
          modes: { currentModeId: modes.current, availableModes: modes.ids.map((mode) => ({ id: mode, name: mode })) },
          configOptions: this.config,
        });
        return;
      }
      case "session/prompt": {
        const prompt = (params.prompt ?? []) as JSONValue[];
        const text = promptText(prompt);
        const sessionID = String(params.sessionId);
        this.prompts.push({ sessionID, text, prompt });
        let stop: string;
        this.running_ += 1;
        try {
          stop = (await this.script?.(this, { sessionID, prompt, text })) ?? "end_turn";
        } catch (error) {
          this.send({ jsonrpc: "2.0", id, error: { code: -32603, message: error instanceof Error ? error.message : String(error) } });
          return;
        } finally {
          this.running_ -= 1;
        }
        this.reply(id, { stopReason: stop, usage: { inputTokens: 10, outputTokens: 5, totalTokens: 15 } });
        return;
      }
      case "session/set_config_option": {
        if (this.configError !== undefined) {
          this.send({ jsonrpc: "2.0", id, error: this.configError });
          return;
        }
        const configId = String(params.configId);
        const value = String(params.value);
        this.configChanges.push({ configId, value });
        this.config = this.config.map((option) => (option.id === configId ? { ...option, currentValue: value } : option));
        this.reply(id, { configOptions: this.config });
        return;
      }
      case "session/set_mode":
        this.configChanges.push({ configId: "mode", value: String(params.modeId) });
        this.reply(id, {});
        return;
      case "session/list":
        this.reply(id, { sessions: this.listed });
        return;
      case "session/close":
        this.closed.push(String(params.sessionId));
        this.reply(id, {});
        return;
      default:
        this.send({ jsonrpc: "2.0", id, error: { code: -32601, message: `fake: ${method}` } });
    }
  }
}

function promptText(prompt: JSONValue[]): string {
  return prompt.flatMap((block) => (typeof block === "object" && block !== null && !Array.isArray(block) && block.type === "text" ? [String(block.text)] : [])).join("\n");
}
