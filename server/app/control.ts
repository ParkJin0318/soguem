import { chmodSync, existsSync, mkdirSync, unlinkSync } from "node:fs";
import { createServer, type Server, type Socket } from "node:net";
import { dirname } from "node:path";
import { randomUUID } from "node:crypto";
import { LineBuffer } from "../../shared/line-buffer.ts";
import { parseControlLine, type ControlMessage, type ControlRequest } from "../../shared/protocol/server.ts";
import { toISO } from "../../shared/time.ts";
import { t } from "../../shared/i18n.ts";
import type { AttachedClient, ClientRegistry, HelperProcess } from "../core/host/clients.ts";
import { peerPid, type PeerVerifying } from "./peer.ts";

export interface ControlServerOptions {
  path: string;
  verifier: PeerVerifying;
  clients: ClientRegistry;
  endpoint(): { port: number; token: string };
  build?: string;
  quitting(client: AttachedClient, relaunch: boolean): Promise<void>;
  restart(): string | undefined;
  pidOf?(socket: Socket): number | undefined;
}

interface PendingHelper {
  stream: ReadableStreamDefaultController<Uint8Array>;
  exit(code: number): void;
}

export class ControlServer {
  private server: Server | undefined;
  private readonly startedAt = toISO(new Date());

  constructor(private readonly options: ControlServerOptions) {}

  async listen(): Promise<void> {
    const { path } = this.options;
    mkdirSync(dirname(path), { recursive: true });
    if (existsSync(path)) unlinkSync(path);
    const server = createServer((socket) => this.accept(socket));
    await new Promise<void>((resolve, reject) => {
      server.once("error", reject);
      server.listen(path, () => {
        server.off("error", reject);
        resolve();
      });
    });
    chmodSync(path, 0o600);
    this.server = server;
  }

  close(): void {
    this.server?.close();
    this.server = undefined;
    try {
      unlinkSync(this.options.path);
    } catch {
    }
  }

  private accept(socket: Socket): void {
    const helpers = new Map<string, PendingHelper>();
    let client: AttachedClient | undefined;
    let verifying: Promise<void> | undefined;
    const lines = new LineBuffer();
    const send = (message: ControlMessage) => {
      if (!socket.destroyed) socket.write(`${JSON.stringify(message)}\n`);
    };

    const hello = async () => {
      if (client !== undefined) return this.welcome(send);
      const pid = (this.options.pidOf ?? peerPid)(socket);
      const reason = pid === undefined ? t("Couldn't read the peer's pid") : await this.options.verifier.verify(pid);
      if (reason !== undefined || pid === undefined) {
        send({ event: "refused", reason: reason ?? t("Couldn't verify the peer") });
        socket.end();
        return;
      }
      client = {
        pid,
        spawnHelper: (args) => spawnRemote(args),
      };
      this.options.clients.attach(client);
      this.welcome(send);
    };

    const spawnRemote = (args: string[]): HelperProcess => {
      const id = randomUUID();
      let exit!: (code: number) => void;
      const exited = new Promise<number>((resolve) => { exit = resolve; });
      const stdout = new ReadableStream<Uint8Array>({
        start: (controller) => { helpers.set(id, { stream: controller, exit }); },
      });
      send({ event: "helper.spawn", id, args });
      return {
        stdout,
        exited,
        write: (data) => send({ event: "helper.stdin", id, data }),
        close: () => send({ event: "helper.close", id }),
      };
    };

    const handle = (request: ControlRequest) => {
      switch (request.op) {
        case "hello":
          verifying ??= hello().finally(() => { verifying = undefined; });
          return;
        case "ping":
          send({
            event: "pong", pid: process.pid, attended: this.options.clients.attended, startedAt: this.startedAt,
            ...(this.options.build === undefined ? {} : { build: this.options.build }),
          });
          return;
        case "quitting":
          if (client === undefined) return;
          void this.options.quitting(client, request.relaunch === true).catch(() => {}).finally(() => send({ event: "quit-ready" }));
          return;
        case "restart": {
          if (client === undefined) return;
          const reason = this.options.restart();
          send({ event: "restart", accepted: reason === undefined, ...(reason === undefined ? {} : { reason }) });
          return;
        }
        case "helper.stdout": {
          const helper = helpers.get(request.id);
          helper?.stream.enqueue(new TextEncoder().encode(request.data));
          return;
        }
        case "helper.exit": {
          const helper = helpers.get(request.id);
          if (helper === undefined) return;
          helpers.delete(request.id);
          try {
            helper.stream.close();
          } catch {
          }
          helper.exit(request.code);
          return;
        }
      }
    };

    socket.setEncoding("utf8");
    socket.on("data", (chunk: string) => {
      for (const line of lines.push(chunk)) {
        const request = parseControlLine<ControlRequest>(line);
        if (request !== undefined && typeof request.op === "string") handle(request);
      }
    });
    socket.on("error", () => {});
    socket.on("close", () => {
      if (client !== undefined) this.options.clients.detach(client);
      for (const helper of helpers.values()) {
        try {
          helper.stream.close();
        } catch {
        }
        helper.exit(-1);
      }
      helpers.clear();
    });
  }

  private welcome(send: (message: ControlMessage) => void): void {
    const { port, token } = this.options.endpoint();
    send({ event: "welcome", port, token, pid: process.pid, ...(this.options.build === undefined ? {} : { build: this.options.build }) });
  }
}
