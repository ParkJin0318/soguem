import { STREAM_PATH, type ClientMessage, type ServerMessage } from "../../../shared/protocol/daemon.ts";
import type { DaemonEndpoint } from "../../../shared/shell/contract.ts";

export type { DaemonEndpoint };

export type ClientEndpoint = DaemonEndpoint | { url: string };

function socketURL(endpoint: ClientEndpoint): string {
  return "url" in endpoint ? endpoint.url : `ws://127.0.0.1:${endpoint.port}/?token=${encodeURIComponent(endpoint.token)}`;
}

export type ConnectionStatus = "idle" | "connecting" | "open" | "down";

interface Outstanding {
  message: ClientMessage;
  resolve: (value: unknown) => void;
  reject: (error: Error) => void;
}

const RECONNECT_DELAYS = [200, 500, 1000, 2000, 5000];

export class DaemonClient {
  status: ConnectionStatus = "idle";

  private endpoint: ClientEndpoint | null = null;
  private socket: WebSocket | null = null;
  private attempts = 0;
  private closed = false;
  private retryTimer: ReturnType<typeof setTimeout> | null = null;
  private readonly topics = new Map<string, { rev: number; value: unknown }>();
  private readonly topicListeners = new Map<string, Set<() => void>>();
  private readonly eventListeners = new Map<string, Set<(value: unknown) => void>>();
  private readonly statusListeners = new Set<() => void>();
  private readonly outstanding = new Map<string, Outstanding>();
  private readonly pendingKeys = new Map<string, Promise<unknown>>();

  connect(endpoint: ClientEndpoint): void {
    const same = this.endpoint !== null && socketURL(this.endpoint) === socketURL(endpoint);
    this.endpoint = endpoint;
    this.closed = false;
    if (same && this.socket !== null) return;
    if (this.retryTimer) clearTimeout(this.retryTimer);
    this.retryTimer = null;
    this.open();
  }

  close(): void {
    this.closed = true;
    if (this.retryTimer) clearTimeout(this.retryTimer);
    this.socket?.close();
    this.socket = null;
    this.setStatus("idle");
  }

  dropConnection(): void {
    this.socket?.close();
  }

  state<T = unknown>(topic: string): T | undefined {
    return this.topics.get(topic)?.value as T | undefined;
  }

  subscribe(topic: string, listener: () => void): () => void {
    return add(this.topicListeners, topic, listener);
  }

  onEvent(topic: string, listener: (value: unknown) => void): () => void {
    return add(this.eventListeners, topic, listener);
  }

  onStatus(listener: () => void): () => void {
    this.statusListeners.add(listener);
    return () => this.statusListeners.delete(listener);
  }

  resetRevisions(): void {
    for (const entry of this.topics.values()) entry.rev = 0;
  }

  receive(message: ServerMessage): void {
    switch (message.type) {
      case "state": {
        const known = this.topics.get(message.topic);
        if (known && known.rev >= message.rev) return;
        this.topics.set(message.topic, { rev: message.rev, value: message.value });
        for (const listener of this.topicListeners.get(message.topic) ?? []) listener();
        return;
      }
      case "event":
        for (const listener of this.eventListeners.get(message.topic) ?? []) listener(message.value);
        return;
      case "reply": {
        const waiting = this.outstanding.get(message.id);
        if (!waiting) return;
        this.outstanding.delete(message.id);
        if (message.ok) waiting.resolve(message.value);
        else waiting.reject(new Error(message.error));
        return;
      }
    }
  }

  intent<T = unknown>(name: string, args: unknown, options: { key?: string } = {}): Promise<T> {
    const { key } = options;
    if (key !== undefined) {
      const running = this.pendingKeys.get(key);
      if (running) return running as Promise<T>;
    }
    const message: ClientMessage = { type: "intent", id: crypto.randomUUID(), name, args };
    const promise = new Promise<unknown>((resolve, reject) => {
      this.outstanding.set(message.id, { message, resolve, reject });
      this.send(message);
    });
    if (key !== undefined) {
      this.pendingKeys.set(key, promise);
      const release = () => {
        if (this.pendingKeys.get(key) === promise) this.pendingKeys.delete(key);
        this.notifyStatus();
      };
      promise.then(release, release);
      this.notifyStatus();
    }
    return promise as Promise<T>;
  }

  isPending(key: string): boolean {
    return this.pendingKeys.has(key);
  }

  openStream(name: string, params: Record<string, string>): WebSocket | null {
    if (!this.endpoint || "url" in this.endpoint) return null;
    const query = new URLSearchParams({ ...params, token: this.endpoint.token });
    const socket = new WebSocket(`ws://127.0.0.1:${this.endpoint.port}${STREAM_PATH}${encodeURIComponent(name)}?${query}`);
    socket.binaryType = "arraybuffer";
    return socket;
  }

  private open(): void {
    if (!this.endpoint || this.closed) return;
    this.setStatus("connecting");
    const socket = new WebSocket(socketURL(this.endpoint));
    const previous = this.socket;
    this.socket = socket;
    previous?.close();
    socket.onopen = () => {
      if (this.socket !== socket) return;
      this.attempts = 0;
      this.resetRevisions();
      this.setStatus("open");
      for (const { message } of this.outstanding.values()) socket.send(JSON.stringify(message));
    };
    socket.onmessage = (event) => {
      if (this.socket !== socket) return;
      try {
        this.receive(JSON.parse(String(event.data)) as ServerMessage);
      } catch {
      }
    };
    socket.onclose = () => {
      if (this.socket !== socket) return;
      this.socket = null;
      if (this.closed) return;
      this.setStatus("down");
      const delay = RECONNECT_DELAYS[Math.min(this.attempts++, RECONNECT_DELAYS.length - 1)]!;
      this.retryTimer = setTimeout(() => this.open(), delay);
    };
  }

  private send(message: ClientMessage): void {
    if (this.socket?.readyState === WebSocket.OPEN) this.socket.send(JSON.stringify(message));
  }

  private setStatus(status: ConnectionStatus): void {
    if (this.status === status) return;
    this.status = status;
    this.notifyStatus();
  }

  private notifyStatus(): void {
    for (const listener of this.statusListeners) listener();
  }
}

function add<L>(map: Map<string, Set<L>>, topic: string, listener: L): () => void {
  let set = map.get(topic);
  if (!set) map.set(topic, (set = new Set()));
  set.add(listener);
  return () => set.delete(listener);
}
