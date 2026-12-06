import { AsyncLocalStorage } from "node:async_hooks";
import type { CliIO } from "../core/io.ts";
import type { AppTransport } from "./client.ts";

export interface CallScope {
  io: CliIO;
  quiet: boolean;
  cwd: string;
  transport?: AppTransport;
}

const storage = new AsyncLocalStorage<CallScope>();

export function withCallScope<T>(scope: CallScope, work: () => Promise<T>): Promise<T> {
  return storage.run(scope, work);
}

export function callScope(): CallScope | undefined {
  return storage.getStore();
}
