import { t } from "../../../shared/i18n.ts";

export interface HelperProcess {
  stdout: ReadableStream<Uint8Array>;
  exited: Promise<number>;
  write(data: string): void;
  close(): void;
}

export interface AttachedClient {
  pid: number;
  spawnHelper(args: string[]): HelperProcess;
}

export class ClientRegistry {
  private readonly clients: AttachedClient[] = [];
  private readonly listeners = new Set<(attended: boolean) => void>();
  private waiting: (() => void)[] = [];

  attach(client: AttachedClient): void {
    this.clients.push(client);
    if (this.clients.length === 1) this.changed(true);
    const queued = this.waiting;
    this.waiting = [];
    for (const run of queued) run();
  }

  detach(client: AttachedClient): void {
    const index = this.clients.indexOf(client);
    if (index < 0) return;
    this.clients.splice(index, 1);
    if (this.clients.length === 0) this.changed(false);
  }

  get attended(): number {
    return this.clients.length;
  }

  current(): AttachedClient | undefined {
    return this.clients.at(-1);
  }

  whenAttended(run: () => void): void {
    if (this.clients.length > 0) run();
    else this.waiting.push(run);
  }

  onChange(listener: (attended: boolean) => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  private changed(attended: boolean): void {
    for (const listener of this.listeners) listener(attended);
  }
}

export class NoClientError extends Error {
  constructor() {
    super(t("Can't record because the soguem app isn't open. Open the app and try again."));
  }
}
