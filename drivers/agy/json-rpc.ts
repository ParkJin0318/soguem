import { jget, jint, jobj, jstr, parseJSON, type JSONValue } from "../../shared/session/json-value.ts";
import { t } from "../../shared/i18n.ts";

export class JsonRpcError extends Error {
  constructor(readonly code: number, message: string, readonly data?: JSONValue) {
    super(message);
    this.name = "JsonRpcError";
  }
}

export class JsonRpcClosed extends Error {
  constructor(message = t("Lost the connection to the agent.")) {
    super(message);
    this.name = "JsonRpcClosed";
  }
}

export type RequestHandler = (method: string, params: JSONValue | undefined) => Promise<JSONValue>;
export type NotificationHandler = (method: string, params: JSONValue | undefined) => void;

interface Waiter {
  resolve: (value: JSONValue) => void;
  reject: (error: Error) => void;
  timer?: ReturnType<typeof setTimeout>;
}

export class JsonRpcConnection {
  private nextID = 1;
  private readonly waiters = new Map<number, Waiter>();
  private closed = false;
  private requestHandler: RequestHandler | undefined;
  private notificationHandler: NotificationHandler | undefined;

  constructor(private readonly write: (line: string) => void) {}

  onRequest(handler: RequestHandler): void {
    this.requestHandler = handler;
  }

  onNotification(handler: NotificationHandler): void {
    this.notificationHandler = handler;
  }

  get isClosed(): boolean {
    return this.closed;
  }

  request(method: string, params: JSONValue, timeoutMs?: number): Promise<JSONValue> {
    if (this.closed) return Promise.reject(new JsonRpcClosed());
    const id = this.nextID;
    this.nextID += 1;
    return new Promise((resolve, reject) => {
      const waiter: Waiter = { resolve, reject };
      if (timeoutMs !== undefined) {
        waiter.timer = setTimeout(() => {
          if (this.waiters.delete(id)) reject(new JsonRpcClosed(t("The agent didn't answer {method} within {timeoutMs, plural, one {# second} other {# seconds}}.", { method, timeoutMs: Math.round(timeoutMs / 1000) })));
        }, timeoutMs);
      }
      this.waiters.set(id, waiter);
      this.send({ jsonrpc: "2.0", id, method, params });
    });
  }

  notify(method: string, params: JSONValue): void {
    if (this.closed) return;
    this.send({ jsonrpc: "2.0", method, params });
  }

  receive(line: string): void {
    const message = parseJSON(line.trim());
    if (jobj(message) === undefined) return;
    const method = jstr(jget(message, "method"));
    const id = jget(message, "id");
    if (method !== undefined && id !== undefined && id !== null) {
      void this.answer(id, method, jget(message, "params"));
      return;
    }
    if (method !== undefined) {
      this.notificationHandler?.(method, jget(message, "params"));
      return;
    }
    const numeric = jint(id);
    if (numeric === undefined) return;
    const waiter = this.waiters.get(numeric);
    if (waiter === undefined) return;
    this.waiters.delete(numeric);
    if (waiter.timer !== undefined) clearTimeout(waiter.timer);
    const error = jget(message, "error");
    if (jobj(error) !== undefined) {
      waiter.reject(new JsonRpcError(jint(jget(error, "code")) ?? -32603, jstr(jget(error, "message")) ?? t("The request failed."), jget(error, "data")));
      return;
    }
    waiter.resolve(jget(message, "result") ?? null);
  }

  close(reason?: string): void {
    if (this.closed) return;
    this.closed = true;
    const waiters = [...this.waiters.values()];
    this.waiters.clear();
    for (const waiter of waiters) {
      if (waiter.timer !== undefined) clearTimeout(waiter.timer);
      waiter.reject(new JsonRpcClosed(reason));
    }
  }

  private async answer(id: JSONValue, method: string, params: JSONValue | undefined): Promise<void> {
    const handler = this.requestHandler;
    if (handler === undefined) {
      this.send({ jsonrpc: "2.0", id, error: { code: -32601, message: `지원하지 않는 요청입니다: ${method}` } });
      return;
    }
    try {
      const result = await handler(method, params);
      this.send({ jsonrpc: "2.0", id, result });
    } catch (error) {
      const code = error instanceof JsonRpcError ? error.code : -32603;
      this.send({ jsonrpc: "2.0", id, error: { code, message: error instanceof Error ? error.message : String(error) } });
    }
  }

  private send(message: JSONValue): void {
    if (this.closed) return;
    try {
      this.write(JSON.stringify(message));
    } catch {
    }
  }
}
