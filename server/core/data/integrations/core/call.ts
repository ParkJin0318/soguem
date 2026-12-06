import { AsyncLocalStorage } from "node:async_hooks";
import { resolve } from "node:path";
import type { CliCall } from "../../../../../shared/protocol/daemon.ts";

const storage = new AsyncLocalStorage<CliCall>();

export function withCall<T>(call: CliCall, work: () => T): T {
  return storage.run(call, work);
}

export function currentCall(): CliCall | undefined {
  return storage.getStore();
}

export function callerDirectory(): string {
  return currentCall()?.cwd ?? process.cwd();
}

export function fromCaller(path: string): string {
  return resolve(callerDirectory(), path);
}

export function progress(text: string): void {
  currentCall()?.log(text);
}
