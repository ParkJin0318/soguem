import { jget, jobj, jstr, type JSONObject, type JSONValue } from "../../shared/session/json-value.ts";
import { AgentError } from "../connection/errors.ts";
import type { AgentTransport } from "../connection/process.ts";
import { t } from "../../shared/i18n.ts";

export interface ClaudeWireHandlers {
  message(message: JSONObject): void;
  request(request: JSONObject, signal: AbortSignal): Promise<JSONValue>;
  exited(code: number, stderrTail: string): void;
}

export class ClaudeWireClosed extends AgentError {
  constructor(message = t("The Claude process ended.")) {
    super("closed", message);
    this.name = "ClaudeWireClosed";
  }
}

interface Waiting {
  resolve(value: JSONValue): void;
  reject(error: Error): void;
  timer: ReturnType<typeof setTimeout> | undefined;
}

export class ClaudeWire {
  private readonly waiting = new Map<string, Waiting>();
  private readonly incoming = new Map<string, AbortController>();
  private counter = 0;
  private closed: string | undefined;

  constructor(private readonly transport: AgentTransport, private readonly handlers: ClaudeWireHandlers) {}

  get isRunning(): boolean {
    return this.transport.isRunning;
  }

  start(): number | undefined {
    return this.transport.start({
      line: (line) => this.receive(line),
      exited: (code, stderrTail) => {
        const tail = stderrTail.trim();
        this.close(tail === "" ? undefined : t("Claude ended: {tail}", { tail: tail.slice(-300) }));
        this.handlers.exited(code, stderrTail);
      },
    });
  }

  send(message: JSONObject): void {
    this.transport.write(JSON.stringify(message));
  }

  request(request: JSONObject, timeoutMs = 60_000): Promise<JSONValue> {
    if (this.closed !== undefined) return Promise.reject(new ClaudeWireClosed(this.closed));
    this.counter += 1;
    const id = `soguem_${this.counter}`;
    return new Promise<JSONValue>((resolve, reject) => {
      const timer = timeoutMs <= 0 ? undefined : setTimeout(() => {
        this.waiting.delete(id);
        reject(new AgentError("timeout", t("Claude didn't answer the {subtype} request.", { subtype: String(request.subtype) })));
      }, timeoutMs);
      this.waiting.set(id, { resolve, reject, timer });
      this.send({ type: "control_request", request_id: id, request });
    });
  }

  closeInput(): void {
    this.transport.closeInput();
  }

  signal(signal: number): void {
    this.transport.signal(signal);
  }

  private close(reason: string | undefined): void {
    if (this.closed !== undefined) return;
    this.closed = reason ?? t("The Claude process ended.");
    for (const waiting of this.waiting.values()) {
      if (waiting.timer !== undefined) clearTimeout(waiting.timer);
      waiting.reject(new ClaudeWireClosed(this.closed));
    }
    this.waiting.clear();
    for (const controller of this.incoming.values()) controller.abort();
    this.incoming.clear();
  }

  private receive(line: string): void {
    let parsed: JSONValue;
    try {
      parsed = JSON.parse(line) as JSONValue;
    } catch {
      return;
    }
    const message = jobj(parsed);
    if (message === undefined) return;
    switch (jstr(message.type)) {
      case "control_response": {
        const response = message.response;
        const id = jstr(jget(response, "request_id"));
        const waiting = id === undefined ? undefined : this.waiting.get(id);
        if (id === undefined || waiting === undefined) return;
        this.waiting.delete(id);
        if (waiting.timer !== undefined) clearTimeout(waiting.timer);
        if (jstr(jget(response, "subtype")) === "error") waiting.reject(new AgentError("rejected", jstr(jget(response, "error")) ?? t("Claude rejected the request.")));
        else waiting.resolve(jget(response, "response") ?? {});
        return;
      }
      case "control_request": {
        const id = jstr(message.request_id);
        const request = jobj(message.request);
        if (id === undefined || request === undefined) return;
        const controller = new AbortController();
        this.incoming.set(id, controller);
        void this.handlers.request(request, controller.signal).then(
          (response) => ({ subtype: "success", request_id: id, response }),
          (error: unknown) => ({ subtype: "error", request_id: id, error: error instanceof Error ? error.message : String(error) }),
        ).then((response) => {
          this.incoming.delete(id);
          if (!controller.signal.aborted && this.closed === undefined) this.send({ type: "control_response", response });
        });
        return;
      }
      case "control_cancel_request": {
        const id = jstr(message.request_id);
        if (id !== undefined) this.incoming.get(id)?.abort();
        return;
      }
      case "keep_alive":
        return;
      default:
        this.handlers.message(message);
    }
  }
}
