import { jget, jobj, jstr, type JSONObject, type JSONValue } from "../../shared/session/json-value.ts";
import { t } from "../../shared/i18n.ts";
import type { AgentTransport } from "../connection/process.ts";
import { JsonRpcClosed, JsonRpcConnection, JsonRpcError } from "./json-rpc.ts";

export const STDIO_PROTOCOL_VERSION = 1;

export const CLIENT_CAPABILITIES: JSONObject = {
  fs: { readTextFile: false, writeTextFile: false },
  terminal: false,
  elicitation: { form: {} },
};

export interface AgyStdioHandlers {
  update(update: JSONValue | undefined, sessionID: string | undefined): void;
  permission(params: JSONValue | undefined): Promise<JSONValue>;
  elicitation(params: JSONValue | undefined): Promise<JSONValue>;
  exited(code: number, stderrTail: string): void;
}

export interface AgyStdioInitialize {
  agentName?: string;
  agentVersion?: string;
  loadSession: boolean;
  resume: boolean;
  images: boolean;
  authMethods: string[];
}

export interface AgyStdioPromptResult {
  stopReason: string;
  usage?: JSONValue;
}

export const AUTH_REQUIRED = -32000;

export class AgyStdioClient {
  private readonly connection: JsonRpcConnection;
  private pid: number | undefined;

  constructor(
    private readonly transport: AgentTransport, private readonly handlers: AgyStdioHandlers,
    private readonly capabilities: JSONObject = CLIENT_CAPABILITIES,
  ) {
    this.connection = new JsonRpcConnection((line) => this.transport.write(line));
    this.connection.onNotification((method, params) => {
      if (method !== "session/update") return;
      this.handlers.update(jget(params, "update"), jstr(jget(params, "sessionId")));
    });
    this.connection.onRequest(async (method, params) => {
      switch (method) {
        case "session/request_permission":
          return this.handlers.permission(params);
        case "elicitation/create":
          return this.handlers.elicitation(params);
        default:
          throw new JsonRpcError(-32601, `이 앱은 ${method} 를 받지 않습니다.`);
      }
    });
  }

  get processID(): number | undefined {
    return this.pid;
  }

  get isRunning(): boolean {
    return this.transport.isRunning;
  }

  start(): number | undefined {
    this.pid = this.transport.start({
      line: (line) => this.connection.receive(line),
      exited: (code, stderrTail) => {
        this.connection.close(stderrTail.trim() === "" ? undefined : t("The agent ended: {stderrTail}", { stderrTail: stderrTail.trim().slice(-300) }));
        this.handlers.exited(code, stderrTail);
      },
    });
    return this.pid;
  }

  async initialize(timeoutMs = 60_000): Promise<AgyStdioInitialize> {
    const result = await this.connection.request("initialize", {
      protocolVersion: STDIO_PROTOCOL_VERSION, clientCapabilities: this.capabilities,
      clientInfo: { name: "soguem", version: "1" },
    }, timeoutMs);
    const capabilities = jget(result, "agentCapabilities");
    const methods = (jget(result, "authMethods") as JSONValue[] | undefined ?? []).flatMap((method) => {
      const id = jstr(jget(method, "id"));
      return id === undefined ? [] : [id];
    });
    const name = jstr(jget(result, "agentInfo", "name"));
    const version = jstr(jget(result, "agentInfo", "version"));
    return {
      loadSession: jget(capabilities, "loadSession") === true,
      resume: jobj(jget(capabilities, "sessionCapabilities", "resume")) !== undefined,
      images: jget(capabilities, "promptCapabilities", "image") === true,
      authMethods: methods,
      ...(name !== undefined ? { agentName: name } : {}),
      ...(version !== undefined ? { agentVersion: version } : {}),
    };
  }

  newSession(params: JSONObject, timeoutMs = 120_000): Promise<JSONValue> {
    return this.connection.request("session/new", params, timeoutMs);
  }

  loadSession(params: JSONObject, timeoutMs = 180_000): Promise<JSONValue> {
    return this.connection.request("session/load", params, timeoutMs);
  }

  resumeSession(params: JSONObject, timeoutMs = 120_000): Promise<JSONValue> {
    return this.connection.request("session/resume", params, timeoutMs);
  }

  async prompt(sessionID: string, prompt: JSONValue[]): Promise<AgyStdioPromptResult> {
    const result = await this.connection.request("session/prompt", { sessionId: sessionID, prompt });
    const usage = jget(result, "usage");
    return { stopReason: jstr(jget(result, "stopReason")) ?? "end_turn", ...(usage !== undefined ? { usage } : {}) };
  }

  cancel(sessionID: string): void {
    this.connection.notify("session/cancel", { sessionId: sessionID });
  }

  setMode(sessionID: string, modeID: string): Promise<JSONValue> {
    return this.connection.request("session/set_mode", { sessionId: sessionID, modeId: modeID }, 30_000);
  }

  setConfigOption(sessionID: string, configID: string, value: string): Promise<JSONValue> {
    return this.connection.request("session/set_config_option", { sessionId: sessionID, configId: configID, value }, 30_000);
  }

  async listSessions(cwd: string): Promise<{ sessionID: string; title?: string; updatedAt?: string; cwd?: string }[]> {
    const result = await this.connection.request("session/list", { cwd }, 30_000);
    const sessions = jget(result, "sessions");
    return (Array.isArray(sessions) ? sessions : []).flatMap((entry) => {
      const sessionID = jstr(jget(entry, "sessionId"));
      if (sessionID === undefined) return [];
      const title = jstr(jget(entry, "title"));
      const updatedAt = jstr(jget(entry, "updatedAt"));
      const where = jstr(jget(entry, "cwd"));
      return [{ sessionID, ...(title !== undefined ? { title } : {}), ...(updatedAt !== undefined ? { updatedAt } : {}), ...(where !== undefined ? { cwd: where } : {}) }];
    });
  }

  async closeSession(sessionID: string): Promise<void> {
    try {
      await this.connection.request("session/close", { sessionId: sessionID }, 10_000);
    } catch {
    }
  }

  closeInput(): void {
    this.transport.closeInput();
  }

  signal(signal: number): void {
    this.transport.signal(signal);
  }
}

export function stdioErrorText(error: unknown): string {
  if (error instanceof JsonRpcError) {
    const detail = jstr(jget(error.data, "details")) ?? jstr(error.data ?? undefined);
    return detail !== undefined && detail !== "" && !error.message.includes(detail) ? `${error.message} (${detail})` : error.message;
  }
  if (error instanceof JsonRpcClosed) return error.message;
  return error instanceof Error ? error.message : String(error);
}

export function isAuthRequired(error: unknown): boolean {
  return error instanceof JsonRpcError && (error.code === AUTH_REQUIRED || /auth/i.test(error.message));
}
