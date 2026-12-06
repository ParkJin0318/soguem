import type { JSONObject, JSONValue } from "../../shared/session/json-value.ts";
import type { AgentTransport, AgentTransportEvents } from "../connection/process.ts";

export type ClaudeScript = (fake: FakeClaude, message: JSONObject) => Promise<void> | void;

export const FAKE_MODELS: JSONObject[] = [
  { value: "default", resolvedModel: "claude-opus-5-5", displayName: "Default", description: "Opus", supportsEffort: true, supportedEffortLevels: ["low", "medium", "high", "xhigh"], supportsFastMode: true, supportsAutoMode: true },
  { value: "sonnet", resolvedModel: "claude-sonnet-5-5", displayName: "Sonnet", description: "Sonnet", supportsEffort: true, supportedEffortLevels: ["low", "medium", "high"], supportsAutoMode: true },
  { value: "haiku", resolvedModel: "claude-haiku-5-5", displayName: "Haiku", description: "Haiku" },
];

export class FakeClaude implements AgentTransport {
  readonly sent: JSONObject[] = [];
  readonly requests: JSONObject[] = [];
  readonly users: JSONObject[] = [];
  initialize: JSONObject = {};
  settings: JSONObject = { applied: { model: "claude-sonnet-5-5", effort: "medium", ultracode: false, ultracodeAvailable: true }, effective: { model: "sonnet" } };
  replies: Record<string, JSONValue | ((request: JSONObject) => JSONValue)> = {};
  script: ClaudeScript | undefined;

  private events: AgentTransportEvents | undefined;
  private running = false;
  private busy = false;
  private counter = 0;
  private readonly waiting = new Map<string, (response: JSONObject) => void>();

  get isRunning(): boolean {
    return this.running;
  }

  start(events: AgentTransportEvents): number | undefined {
    this.events = events;
    this.running = true;
    return undefined;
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

  emit(message: JSONObject): void {
    const line = JSON.stringify(message);
    queueMicrotask(() => this.events?.line(line));
  }

  ask(request: JSONObject): Promise<JSONObject> {
    this.counter += 1;
    const id = `cli_${this.counter}`;
    return new Promise((resolve) => {
      this.waiting.set(id, resolve);
      this.emit({ type: "control_request", request_id: id, request });
    });
  }

  result(patch: JSONObject = {}): void {
    this.resultOnly(patch);
    this.idle();
  }

  resultOnly(patch: JSONObject = {}): void {
    this.emit({
      type: "result", subtype: "success", is_error: false, stop_reason: "end_turn", total_cost_usd: 0.25,
      usage: { input_tokens: 10, output_tokens: 5, cache_read_input_tokens: 100, cache_creation_input_tokens: 0 },
      modelUsage: { "claude-sonnet-5-5": { contextWindow: 200_000 } },
      ...patch,
    });
  }

  idle(): void {
    this.busy = false;
    this.emit({ type: "system", subtype: "session_state_changed", state: "idle" });
  }

  write(line: string): void {
    const message = JSON.parse(line) as JSONObject;
    this.sent.push(message);
    switch (message.type) {
      case "control_request": {
        const request = message.request as JSONObject;
        this.requests.push(request);
        let response: JSONObject;
        try {
          response = { subtype: "success", request_id: message.request_id as string, response: this.reply(request) };
        } catch (error) {
          response = { subtype: "error", request_id: message.request_id as string, error: error instanceof Error ? error.message : String(error) };
        }
        this.emit({ type: "control_response", response });
        return;
      }
      case "control_response": {
        const response = message.response as JSONObject;
        const resolve = this.waiting.get(response.request_id as string);
        this.waiting.delete(response.request_id as string);
        resolve?.(response.subtype === "error" ? { error: response.error as string } : (response.response ?? {}) as JSONObject);
        return;
      }
      case "user": {
        this.users.push(message);
        if (!this.busy) {
          this.busy = true;
          this.emit({ type: "system", subtype: "session_state_changed", state: "running" });
        }
        this.emit({ ...message, isReplay: true });
        void (async () => {
          if (this.script === undefined) this.result();
          else await this.script(this, message);
        })();
        return;
      }
      default:
        return;
    }
  }

  private reply(request: JSONObject): JSONValue {
    const subtype = request.subtype as string;
    const custom = this.replies[subtype];
    if (custom !== undefined) return typeof custom === "function" ? custom(request) : custom;
    switch (subtype) {
      case "initialize":
        return {
          models: FAKE_MODELS, commands: [{ name: "compact", description: "Compact the conversation", argumentHint: "[instructions]" }],
          current_permission_mode: "default", fast_mode_state: "off", account: { email: "dev@example.com", apiProvider: "firstParty" },
          ...this.initialize,
        };
      case "get_settings":
        return this.settings;
      case "get_context_usage":
        return { totalTokens: 1200, maxTokens: 200_000 };
      case "mcp_status":
        return { mcpServers: [{ name: "knowledge", status: "connected", scope: "user" }] };
      default:
        return {};
    }
  }
}

export function streamText(fake: FakeClaude, id: string, text: string, parent: string | null = null): void {
  const event = (body: JSONObject): void => fake.emit({ type: "stream_event", event: body, parent_tool_use_id: parent });
  event({ type: "message_start", message: { id } });
  event({ type: "content_block_start", index: 0, content_block: { type: "text", text: "" } });
  event({ type: "content_block_delta", index: 0, delta: { type: "text_delta", text } });
  fake.emit({ type: "assistant", parent_tool_use_id: parent, uuid: `uuid-${id}`, message: { id, model: "claude-sonnet-5-5", content: [{ type: "text", text }], usage: { input_tokens: 900, output_tokens: 100 } } });
  event({ type: "content_block_stop", index: 0 });
}

export function streamTool(fake: FakeClaude, id: string, toolID: string, name: string, input: JSONObject): void {
  const event = (body: JSONObject): void => fake.emit({ type: "stream_event", event: body, parent_tool_use_id: null });
  event({ type: "message_start", message: { id } });
  event({ type: "content_block_start", index: 0, content_block: { type: "tool_use", id: toolID, name, input: {} } });
  fake.emit({ type: "assistant", parent_tool_use_id: null, uuid: `uuid-${id}`, message: { id, model: "claude-sonnet-5-5", content: [{ type: "tool_use", id: toolID, name, input }] } });
}

export function toolResult(fake: FakeClaude, toolID: string, content: string, extra: JSONObject = {}): void {
  fake.emit({ type: "user", parent_tool_use_id: null, message: { role: "user", content: [{ type: "tool_result", tool_use_id: toolID, content, is_error: false }] }, ...extra });
}
