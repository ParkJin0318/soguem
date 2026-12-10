import { jarr, jget, jnum, jobj, jstr, parseJSON, type JSONObject, type JSONValue } from "../../shared/session/json-value.ts";
import { t } from "../../shared/i18n.ts";
import { AgentError } from "../connection/errors.ts";

export const DEFAULT_LOCAL_MODEL_URL = "http://127.0.0.1:8181/v1";
export const DEFAULT_CONTEXT_SIZE = 32_768;
export const LOCAL_TESTED_BUILD = "b13145";

export interface ChatToolCall {
  id: string;
  type: "function";
  function: { name: string; arguments: string };
}

export type ChatContentPart = { type: "text"; text: string } | { type: "image_url"; image_url: { url: string } };

export type ChatMessage =
  | { role: "system"; content: string }
  | { role: "user"; content: string | ChatContentPart[] }
  | { role: "assistant"; content: string | null; reasoning_content?: string; tool_calls?: ChatToolCall[] }
  | { role: "tool"; tool_call_id: string; content: string };

export interface ChatTool {
  type: "function";
  function: { name: string; description: string; parameters: JSONObject };
}

export interface ChatRequest {
  model: string;
  messages: readonly ChatMessage[];
  tools?: readonly ChatTool[];
  thinking: boolean;
}

export type ChatDelta = { kind: "reasoning"; text: string } | { kind: "text"; text: string } | { kind: "toolCall"; id: string; name: string };

export interface ChatUsage {
  prompt: number;
  completion: number;
  cached?: number;
}

export interface ChatOutcome {
  text: string;
  reasoning: string;
  toolCalls: ChatToolCall[];
  finishReason: string;
  usage?: ChatUsage;
}

export interface ServerFacts {
  contextSize?: number;
  build?: string;
}

export class ContextOverflow extends AgentError {
  constructor(message: string, readonly promptTokens?: number, readonly contextSize?: number) {
    super("rejected", message);
    this.name = "ContextOverflow";
  }
}

export function normalizeBaseURL(url: string | undefined): string {
  const trimmed = (url ?? "").trim().replace(/\/+$/, "");
  if (trimmed === "") return DEFAULT_LOCAL_MODEL_URL;
  return /\/v\d+$/.test(trimmed) ? trimmed : `${trimmed}/v1`;
}

export function modelDisplayName(id: string): string {
  const base = id.split("/").at(-1) ?? id;
  return base.replace(/\.gguf$/i, "").replace(/-\d{5}-of-\d{5}$/, "") || id;
}

function timeoutSignal(ms: number, outer?: AbortSignal): AbortSignal {
  const timer = AbortSignal.timeout(ms);
  return outer === undefined ? timer : AbortSignal.any([timer, outer]);
}

async function errorText(response: Response): Promise<{ message: string; body: JSONValue | undefined }> {
  const raw = await response.text().catch(() => "");
  const body = parseJSON(raw);
  const message = jstr(jget(body, "error", "message")) ?? jstr(jget(body, "message")) ?? (raw.trim() || `HTTP ${response.status}`);
  return { message, body };
}

function overflowFrom(message: string, body: JSONValue | undefined): ContextOverflow | undefined {
  const type = jstr(jget(body, "error", "type")) ?? "";
  if (type !== "exceed_context_size_error" && !/context (size|length|window)/i.test(message)) return undefined;
  return new ContextOverflow(message, jnum(jget(body, "error", "n_prompt_tokens")), jnum(jget(body, "error", "n_ctx")));
}

interface PartialCall {
  id: string;
  name: string;
  arguments: string;
}

export class ModelEndpoint {
  readonly baseURL: string;

  constructor(url: string | undefined, private readonly fetcher: typeof fetch = fetch) {
    this.baseURL = normalizeBaseURL(url);
  }

  get origin(): string {
    return this.baseURL.replace(/\/v\d+$/, "");
  }

  async models(timeoutMs = 3_000): Promise<string[]> {
    const response = await this.fetcher(`${this.baseURL}/models`, { signal: timeoutSignal(timeoutMs) });
    if (!response.ok) throw new AgentError("rejected", (await errorText(response)).message);
    const body = parseJSON(await response.text());
    return (jarr(jget(body, "data")) ?? []).flatMap((entry) => {
      const id = jstr(jget(entry, "id"));
      return id === undefined || id === "" ? [] : [id];
    });
  }

  async reachable(timeoutMs = 1_500): Promise<boolean> {
    try {
      await this.models(timeoutMs);
      return true;
    } catch {
      return false;
    }
  }

  async facts(timeoutMs = 3_000): Promise<ServerFacts> {
    try {
      const response = await this.fetcher(`${this.origin}/props`, { signal: timeoutSignal(timeoutMs) });
      if (!response.ok) return {};
      const body = parseJSON(await response.text());
      const contextSize = jnum(jget(body, "default_generation_settings", "n_ctx")) ?? jnum(jget(body, "n_ctx"));
      const build = jstr(jget(body, "build_info"));
      return { ...(contextSize !== undefined && contextSize > 0 ? { contextSize } : {}), ...(build !== undefined && build !== "" ? { build } : {}) };
    } catch {
      return {};
    }
  }

  async chat(request: ChatRequest, onDelta: (delta: ChatDelta) => void, signal?: AbortSignal): Promise<ChatOutcome> {
    const body: JSONObject = {
      model: request.model,
      messages: request.messages as unknown as JSONValue[],
      stream: true,
      stream_options: { include_usage: true },
      chat_template_kwargs: { enable_thinking: request.thinking },
      ...(request.tools !== undefined && request.tools.length > 0 ? { tools: request.tools as unknown as JSONValue[] } : {}),
    };
    let response: Response;
    try {
      response = await this.fetcher(`${this.baseURL}/chat/completions`, {
        method: "POST",
        headers: { "content-type": "application/json", accept: "text/event-stream" },
        body: JSON.stringify(body),
        ...(signal !== undefined ? { signal } : {}),
      });
    } catch (error) {
      if (signal?.aborted === true) throw error;
      throw new AgentError("closed", t("Couldn't reach the local model server at {url}.", { url: this.baseURL }));
    }
    if (!response.ok) {
      const { message, body: errorBody } = await errorText(response);
      throw overflowFrom(message, errorBody) ?? new AgentError("rejected", t("The local model server answered with an error: {message}", { message }));
    }
    if (response.body === null) throw new AgentError("rejected", t("The local model server sent an empty answer."));
    return this.readStream(response.body, onDelta);
  }

  private async readStream(stream: ReadableStream<Uint8Array>, onDelta: (delta: ChatDelta) => void): Promise<ChatOutcome> {
    const decoder = new TextDecoder();
    const calls: PartialCall[] = [];
    let text = "";
    let reasoning = "";
    let finishReason = "";
    let usage: ChatUsage | undefined;
    let buffer = "";
    const take = (data: string): boolean => {
      if (data === "[DONE]") return true;
      const chunk = parseJSON(data);
      const failure = jget(chunk, "error");
      if (failure !== undefined && failure !== null) {
        const message = jstr(jget(failure, "message")) ?? JSON.stringify(failure);
        throw overflowFrom(message, { error: failure }) ?? new AgentError("rejected", t("The local model server answered with an error: {message}", { message }));
      }
      const counted = jobj(jget(chunk, "usage"));
      if (counted !== undefined) {
        const cached = jnum(jget(counted, "prompt_tokens_details", "cached_tokens"));
        usage = {
          prompt: jnum(counted.prompt_tokens) ?? 0, completion: jnum(counted.completion_tokens) ?? 0,
          ...(cached !== undefined ? { cached } : {}),
        };
      }
      for (const choice of jarr(jget(chunk, "choices")) ?? []) {
        const delta = jget(choice, "delta");
        const thought = jstr(jget(delta, "reasoning_content")) ?? jstr(jget(delta, "reasoning"));
        if (thought !== undefined && thought !== "") {
          reasoning += thought;
          onDelta({ kind: "reasoning", text: thought });
        }
        const content = jstr(jget(delta, "content"));
        if (content !== undefined && content !== "") {
          text += content;
          onDelta({ kind: "text", text: content });
        }
        for (const call of jarr(jget(delta, "tool_calls")) ?? []) {
          const index = jnum(jget(call, "index")) ?? calls.length;
          let partial = calls[index];
          if (partial === undefined) {
            partial = { id: "", name: "", arguments: "" };
            calls[index] = partial;
          }
          const id = jstr(jget(call, "id"));
          if (id !== undefined && id !== "" && partial.id === "") partial.id = id;
          const name = jstr(jget(call, "function", "name"));
          if (name !== undefined && name !== "" && partial.name === "") {
            partial.name = name;
            if (partial.id === "") partial.id = `call-${crypto.randomUUID().slice(0, 8)}-${index}`;
            onDelta({ kind: "toolCall", id: partial.id, name });
          }
          partial.arguments += jstr(jget(call, "function", "arguments")) ?? "";
        }
        const finish = jstr(jget(choice, "finish_reason"));
        if (finish !== undefined && finish !== "") finishReason = finish;
      }
      return false;
    };
    let done = false;
    for await (const chunk of stream) {
      buffer += decoder.decode(chunk, { stream: true });
      for (;;) {
        const newline = buffer.indexOf("\n");
        if (newline < 0) break;
        const line = buffer.slice(0, newline).trim();
        buffer = buffer.slice(newline + 1);
        if (line.startsWith("data:") && take(line.slice(5).trim())) done = true;
      }
      if (done) break;
    }
    const rest = (buffer + decoder.decode()).trim();
    if (!done && rest.startsWith("data:")) take(rest.slice(5).trim());
    const toolCalls = calls.filter((call) => call !== undefined && call.name !== "").map((call, index): ChatToolCall => ({
      id: call.id !== "" ? call.id : `call-${crypto.randomUUID().slice(0, 8)}-${index}`,
      type: "function",
      function: { name: call.name, arguments: call.arguments === "" ? "{}" : call.arguments },
    }));
    return { text, reasoning, toolCalls, finishReason: finishReason || (toolCalls.length > 0 ? "tool_calls" : "stop"), ...(usage !== undefined ? { usage } : {}) };
  }
}
