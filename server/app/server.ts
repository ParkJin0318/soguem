import {
  CLI_CALL_HEADERS, CLI_INTENT_PREFIX, CLI_PROTOCOL, CLI_PROTOCOL_HEADER, CLI_STREAM_TYPE, STREAM_PATH, parseClientMessage,
  type CliCall, type CliStreamLine, type IntentHandler, type RemoteListener, type RemoteListenerOptions, type ReplyMessage, type ServerMessage,
  type StreamHandler, type StreamSession,
} from "../../shared/protocol/daemon.ts";
import { cliFailure } from "../../shared/protocol/cli-errors.ts";
import { characters, errorMessage } from "../../shared/strings.ts";
import { t } from "../../shared/i18n.ts";

const REPLY_CACHE_LIMIT = 2000;

const REPLY_CACHE_CHARACTERS = 32_000_000;

const CLI_PATH = "/cli/";

const TICK_MS = 4_000;

function cliCallOf(request: Request, log: (text: string) => void): CliCall {
  const header = (key: string): string | undefined => {
    const raw = request.headers.get(key);
    if (raw === null || raw === "") return undefined;
    try {
      return decodeURIComponent(raw);
    } catch {
      return undefined;
    }
  };
  const cwd = header(CLI_CALL_HEADERS.cwd);
  return {
    log,
    signal: request.signal,
    ...(cwd !== undefined ? { cwd } : {}),
  };
}

interface RemoteFilter {
  allowsTopic(topic: string): boolean;
  allowsIntent(name: string): boolean;
}

interface SocketData {
  stream?: { name: string; params: Record<string, string> };
  remote?: RemoteFilter;
}

const REMOTE_REPLY_PREFIX = "remote:";

export interface DaemonServerOptions {
  token: string;
  intents: Record<string, IntentHandler>;
  cliToken?: string;
  port?: number;
  replyCacheCharacters?: number;
  backpressureLimit?: number;
}

export class DaemonServer {
  private readonly server: Bun.Server<SocketData>;
  private readonly sockets = new Set<Bun.ServerWebSocket<SocketData>>();
  private readonly streamHandlers = new Map<string, StreamHandler>();
  private readonly routes = new Map<string, (request: Request) => Response | Promise<Response>>();
  private readonly streams = new Map<Bun.ServerWebSocket<SocketData>, Promise<StreamSession | undefined>>();
  private readonly topics = new Map<string, { rev: number; value: unknown }>();
  private readonly replies = new Map<string, Promise<ReplyMessage>>();
  private readonly replySizes = new Map<string, number>();
  private replyCharacters = 0;
  private readonly replyCacheCharacters: number;
  private readonly lagging = new Map<Bun.ServerWebSocket<SocketData>, Set<string>>();
  private readonly intents: Record<string, IntentHandler>;
  private readonly backpressureLimit: number | undefined;

  constructor(options: DaemonServerOptions) {
    if (!options.token) throw new Error("토큰 없이 데몬 서버를 열 수 없습니다");
    this.intents = options.intents;
    this.replyCacheCharacters = options.replyCacheCharacters ?? REPLY_CACHE_CHARACTERS;
    this.backpressureLimit = options.backpressureLimit;
    const { token, cliToken } = options;
    this.server = Bun.serve<SocketData>({
      port: options.port ?? 0,
      hostname: "127.0.0.1",
      fetch: (request, server) => {
        const url = new URL(request.url);
        if (url.pathname.startsWith(CLI_PATH)) return this.serveCli(request, url.pathname.slice(CLI_PATH.length), cliToken);
        for (const [prefix, handler] of this.routes) {
          if (url.pathname.startsWith(prefix)) return handler(request);
        }
        if (url.searchParams.get("token") !== token) {
          return new Response("unauthorized", { status: 401 });
        }
        let data: SocketData = {};
        if (url.pathname.startsWith(STREAM_PATH)) {
          const name = url.pathname.slice(STREAM_PATH.length);
          if (!this.streamHandlers.has(name)) return new Response("no such stream", { status: 404 });
          const params = Object.fromEntries([...url.searchParams].filter(([key]) => key !== "token"));
          data = { stream: { name, params } };
        }
        return server.upgrade(request, { data }) ? undefined : new Response("websocket only", { status: 426 });
      },
      websocket: this.websocket(),
    });
  }

  get port(): number {
    return this.server.port ?? 0;
  }

  openRemote(options: RemoteListenerOptions): RemoteListener {
    const filter: RemoteFilter = { allowsTopic: options.allowsTopic, allowsIntent: options.allowsIntent };
    const server = Bun.serve<SocketData>({
      port: options.port,
      hostname: "127.0.0.1",
      fetch: (request, bunServer) => {
        const url = new URL(request.url);
        const upgrade = url.pathname === options.socketPath;
        const refused = options.admit(request, upgrade);
        if (refused !== undefined) return refused;
        if (!upgrade) return options.serve(request);
        return bunServer.upgrade(request, { data: { remote: filter } }) ? undefined : new Response("websocket only", { status: 426 });
      },
      websocket: this.websocket(),
    });
    return {
      port: server.port ?? options.port,
      stop: () => {
        server.stop(true);
        for (const ws of this.sockets) if (ws.data.remote === filter) this.sockets.delete(ws);
      },
    };
  }

  private websocket(): Bun.WebSocketHandler<SocketData> {
    return {
      ...(this.backpressureLimit !== undefined ? { backpressureLimit: this.backpressureLimit } : {}),
      open: (ws) => {
        if (ws.data.stream !== undefined) {
          this.openStream(ws, ws.data.stream);
          return;
        }
        this.sockets.add(ws);
        this.sendTopics(ws);
      },
      close: (ws) => {
        this.sockets.delete(ws);
        this.lagging.delete(ws);
        const stream = this.streams.get(ws);
        this.streams.delete(ws);
        void stream?.then((session) => session?.close?.());
      },
      drain: (ws) => {
        const stream = this.streams.get(ws);
        if (stream !== undefined) {
          void stream.then((session) => session?.drain?.());
          return;
        }
        this.catchUp(ws);
      },
      message: (ws, raw) => {
        const stream = this.streams.get(ws);
        if (stream !== undefined) {
          if (typeof raw === "string") void stream.then((session) => session?.message?.(raw));
          return;
        }
        const message = parseClientMessage(String(raw));
        if (!message) return;
        const remote = ws.data.remote;
        const key = remote === undefined ? message.id : `${REMOTE_REPLY_PREFIX}${message.id}`;
        const reply = remote !== undefined && !remote.allowsIntent(message.name)
          ? Promise.resolve<ReplyMessage>({ type: "reply", id: message.id, ok: false, error: t("This intent can't be called from the phone: {name}", { name: message.name }) })
          : this.run(message.id, message.name, message.args, key);
        void reply.then((value) => {
          const text = JSON.stringify(value);
          this.weighReply(key, text.length);
          if (this.sockets.has(ws)) this.deliver(ws, text, key);
        });
      },
    };
  }

  registerIntent(name: string, handler: IntentHandler): void {
    if (Object.hasOwn(this.intents, name)) throw new Error(`이미 등록된 의도입니다: ${name}`);
    this.intents[name] = handler;
  }

  registerRoute(prefix: string, handler: (request: Request) => Response | Promise<Response>): void {
    if (this.routes.has(prefix)) throw new Error(`이미 꽂힌 길입니다: ${prefix}`);
    this.routes.set(prefix, handler);
  }

  registerStream(name: string, handler: StreamHandler): void {
    if (this.streamHandlers.has(name)) throw new Error(`이미 등록된 흐름입니다: ${name}`);
    this.streamHandlers.set(name, handler);
  }

  publish(topic: string, value: unknown): void {
    const rev = (this.topics.get(topic)?.rev ?? 0) + 1;
    this.topics.set(topic, { rev, value });
    this.broadcast({ type: "state", topic, rev, value });
  }

  emit(topic: string, value: unknown): void {
    this.broadcast({ type: "event", topic, value });
  }

  stop(): void {
    this.server.stop(true);
    this.sockets.clear();
  }

  private openStream(ws: Bun.ServerWebSocket<SocketData>, stream: { name: string; params: Record<string, string> }): void {
    const handler = this.streamHandlers.get(stream.name)!;
    const peer = {
      send: (data: Uint8Array) => { ws.send(data); },
      sendText: (text: string) => { ws.send(text); },
      buffered: () => ws.getBufferedAmount(),
      close: (reason?: string) => { ws.close(1000, clipReason(reason)); },
    };
    const session = (async () => handler(stream.params, peer))().catch((error: unknown) => {
      ws.close(1011, clipReason(errorMessage(error)));
      return undefined;
    });
    this.streams.set(ws, session);
  }

  private broadcast(message: ServerMessage): void {
    const text = JSON.stringify(message);
    const topic = "topic" in message ? message.topic : undefined;
    for (const ws of this.sockets) {
      if (topic !== undefined && ws.data.remote !== undefined && !ws.data.remote.allowsTopic(topic)) continue;
      this.deliver(ws, text);
    }
  }

  private deliver(ws: Bun.ServerWebSocket<SocketData>, text: string, replyID?: string): void {
    if (ws.send(text) !== 0) return;
    let dropped = this.lagging.get(ws);
    if (dropped === undefined) this.lagging.set(ws, (dropped = new Set()));
    if (replyID !== undefined) dropped.add(replyID);
  }

  private sendTopics(ws: Bun.ServerWebSocket<SocketData>): void {
    for (const [topic, { rev, value }] of this.topics) {
      if (ws.data.remote !== undefined && !ws.data.remote.allowsTopic(topic)) continue;
      this.deliver(ws, JSON.stringify({ type: "state", topic, rev, value } satisfies ServerMessage));
    }
  }

  private catchUp(ws: Bun.ServerWebSocket<SocketData>): void {
    const dropped = this.lagging.get(ws);
    if (dropped === undefined) return;
    this.lagging.delete(ws);
    this.sendTopics(ws);
    for (const id of dropped) {
      void this.replies.get(id)?.then((reply) => {
        if (this.sockets.has(ws)) this.deliver(ws, JSON.stringify(reply), id);
      });
    }
  }

  private async serveCli(request: Request, operation: string, cliToken: string | undefined): Promise<Response> {
    if (cliToken === undefined || cliToken === "" || request.headers.get("authorization") !== `Bearer ${cliToken}`) {
      return new Response("unauthorized", { status: 401 });
    }
    const response = await this.answerCli(request, operation);
    response.headers.set(CLI_PROTOCOL_HEADER, String(CLI_PROTOCOL));
    return response;
  }

  private async answerCli(request: Request, operation: string): Promise<Response> {
    if (request.method !== "POST") return new Response("POST only", { status: 405 });
    let decoded: string | undefined;
    try {
      decoded = decodeURIComponent(operation);
    } catch {
    }
    const name = `${CLI_INTENT_PREFIX}${decoded ?? ""}`;
    const handler = decoded !== undefined && Object.hasOwn(this.intents, name) ? this.intents[name] : undefined;
    if (!handler) return Response.json({ ok: false, error: `알 수 없는 연산입니다: ${operation}` }, { status: 404 });
    const text = await request.text();
    let args: unknown;
    try {
      args = text === "" ? undefined : JSON.parse(text);
    } catch {
      return Response.json({ ok: false, error: "본문이 JSON 이 아닙니다" }, { status: 400 });
    }
    const streams = (request.headers.get("accept") ?? "").includes(CLI_STREAM_TYPE);
    const settle = async (call: CliCall): Promise<CliStreamLine> => {
      try {
        return { ok: true, value: (await handler(args, call)) ?? null };
      } catch (error) {
        return cliFailure(error);
      }
    };
    if (!streams) return Response.json(await settle(cliCallOf(request, () => {})));

    const encoder = new TextEncoder();
    let open = true;
    const body = new ReadableStream<Uint8Array>({
      start: (controller) => {
        const send = (line: CliStreamLine): void => {
          if (open) controller.enqueue(encoder.encode(`${JSON.stringify(line)}\n`));
        };
        const tick = setInterval(() => send({ tick: true }), TICK_MS);
        void settle(cliCallOf(request, (log) => send({ log }))).then((reply) => {
          clearInterval(tick);
          send(reply);
          if (open) controller.close();
          open = false;
        });
      },
      cancel: () => {
        open = false;
      },
    });
    return new Response(body, { headers: { "content-type": CLI_STREAM_TYPE } });
  }

  private run(id: string, name: string, args: unknown, key: string = id): Promise<ReplyMessage> {
    const known = this.replies.get(key);
    if (known) return known;
    const handler = Object.hasOwn(this.intents, name) && !name.startsWith(CLI_INTENT_PREFIX) ? this.intents[name] : undefined;
    const reply: Promise<ReplyMessage> = handler
      ? handler(args).then(
          (value): ReplyMessage => ({ type: "reply", id, ok: true, value: value ?? null }),
          (error): ReplyMessage => ({ type: "reply", id, ok: false, error: errorMessage(error) }),
        )
      : Promise.resolve({ type: "reply", id, ok: false, error: t("Unknown intent: {name}", { name }) });
    this.replies.set(key, reply);
    if (this.replies.size > REPLY_CACHE_LIMIT) {
      const oldest = this.replies.keys().next().value;
      if (oldest !== undefined) this.forgetReply(oldest);
    }
    return reply;
  }

  private weighReply(id: string, size: number): void {
    if (!this.replies.has(id) || this.replySizes.has(id)) return;
    this.replySizes.set(id, size);
    this.replyCharacters += size;
    for (const oldest of this.replies.keys()) {
      if (this.replyCharacters <= this.replyCacheCharacters || oldest === id) break;
      this.forgetReply(oldest);
    }
  }

  private forgetReply(id: string): void {
    this.replies.delete(id);
    this.replyCharacters -= this.replySizes.get(id) ?? 0;
    this.replySizes.delete(id);
  }
}

function clipReason(reason: string | undefined): string | undefined {
  if (reason === undefined) return undefined;
  const encoder = new TextEncoder();
  const parts = characters(reason);
  while (encoder.encode(parts.join("")).length > 123) parts.pop();
  return parts.join("");
}
