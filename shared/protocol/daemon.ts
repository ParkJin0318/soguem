export interface StateMessage {
  type: "state";
  topic: string;
  rev: number;
  value: unknown;
}

export interface EventMessage {
  type: "event";
  topic: string;
  value: unknown;
}

export type ReplyMessage =
  | { type: "reply"; id: string; ok: true; value: unknown }
  | { type: "reply"; id: string; ok: false; error: string };

export type ServerMessage = StateMessage | EventMessage | ReplyMessage;

export interface IntentMessage {
  type: "intent";
  id: string;
  name: string;
  args: unknown;
}

export type ClientMessage = IntentMessage;

export type IntentHandler = (args: unknown, call?: CliCall) => Promise<unknown>;

export const STREAM_PATH = "/stream/";

export interface StreamPeer {
  send(data: Uint8Array): void;
  sendText(text: string): void;
  buffered(): number;
  close(reason?: string): void;
}

export interface StreamSession {
  message?(text: string): void;
  drain?(): void;
  close?(): void;
}

export type StreamHandler = (params: Readonly<Record<string, string>>, peer: StreamPeer) => StreamSession | Promise<StreamSession>;

export const CLI_INTENT_PREFIX = "cli:";

export interface CliCall {
  log(text: string): void;
  readonly signal: AbortSignal;
  readonly cwd?: string;
}

export const CLI_CALL_HEADERS = {
  cwd: "x-soguem-cwd",
} as const;

export const CLI_PROTOCOL = 19;
export const CLI_PROTOCOL_HEADER = "x-soguem-protocol";

export const CLI_STREAM_TYPE = "application/x-ndjson";

export type CliStreamLine =
  | { log: string }
  | { tick: true }
  | { ok: true; value: unknown }
  | { ok: false; error: string; hint?: string; exitCode?: number; dryRun?: true };

export function parseClientMessage(raw: string): ClientMessage | null {
  let value: unknown;
  try {
    value = JSON.parse(raw);
  } catch {
    return null;
  }
  if (typeof value !== "object" || value === null) return null;
  const message = value as Record<string, unknown>;
  if (message.type !== "intent" || typeof message.id !== "string" || typeof message.name !== "string") return null;
  return { type: "intent", id: message.id, name: message.name, args: message.args };
}

export interface RemoteListenerOptions {
  port: number;
  socketPath: string;
  admit(request: Request, upgrade: boolean): Response | undefined;
  allowsTopic(topic: string): boolean;
  allowsIntent(name: string): boolean;
  serve(request: Request): Response | Promise<Response>;
}

export interface RemoteListener {
  readonly port: number;
  stop(): void;
}
