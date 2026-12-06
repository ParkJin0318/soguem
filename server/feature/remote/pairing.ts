import { randomBytes, randomInt, timingSafeEqual } from "node:crypto";
import { z } from "zod";
import type { LocalStore } from "../../core/data/local-store.ts";
import { REMOTE_PAIR_CODE, REMOTE_PAIR_PATH, type RemotePairCode, type RemotePairResult } from "../../../shared/protocol/remote.ts";

export const PAIR_COOKIE = "soguem_remote";
export const PAIR_CODE_TTL_MS = 10 * 60_000;
export const PAIR_MAX_FAILURES = 5;

const COOKIE_MAX_AGE_SECONDS = 400 * 24 * 60 * 60;
const KEY_ID = "default";

const keySchema = z.object({ id: z.literal(KEY_ID), secret: z.string().min(32) });

interface PendingCode {
  code: string;
  expiresAt: number;
  failures: number;
}

export function needsPairing(path: string, upgrade: boolean): boolean {
  return upgrade || (path.startsWith("/api/") && path !== REMOTE_PAIR_PATH);
}

export function cookieValue(header: string | null, name: string): string | undefined {
  if (header === null) return undefined;
  for (const part of header.split(";")) {
    const index = part.indexOf("=");
    if (index !== -1 && part.slice(0, index).trim() === name) return part.slice(index + 1).trim();
  }
  return undefined;
}

function same(left: string, right: string): boolean {
  const a = Buffer.from(left);
  const b = Buffer.from(right);
  return a.length === b.length && timingSafeEqual(a, b);
}

export class RemotePairing {
  private pending: PendingCode | undefined;
  private secret: string | undefined;

  constructor(private readonly deps: { store: LocalStore; now?: () => number }) {}

  private now(): number {
    return (this.deps.now ?? Date.now)();
  }

  private key(): string {
    this.secret ??= this.deps.store.fetch("remoteKey", KEY_ID, keySchema)?.secret ?? this.rotate();
    return this.secret;
  }

  private rotate(): string {
    const secret = randomBytes(32).toString("base64url");
    this.deps.store.upsert("remoteKey", { id: KEY_ID, secret });
    this.secret = secret;
    return secret;
  }

  start(): RemotePairCode {
    this.pending = { code: String(randomInt(0, 1_000_000)).padStart(6, "0"), expiresAt: this.now() + PAIR_CODE_TTL_MS, failures: 0 };
    return this.current()!;
  }

  current(): RemotePairCode | undefined {
    if (this.pending !== undefined && this.pending.expiresAt <= this.now()) this.pending = undefined;
    return this.pending === undefined ? undefined : { code: this.pending.code, expiresAt: new Date(this.pending.expiresAt).toISOString() };
  }

  redeem(code: string): RemotePairResult {
    if (this.current() === undefined) return "expired";
    const pending = this.pending!;
    if (REMOTE_PAIR_CODE.test(code) && same(code, pending.code)) return "paired";
    pending.failures += 1;
    if (pending.failures >= PAIR_MAX_FAILURES) this.pending = undefined;
    return "wrong";
  }

  reset(): void {
    this.pending = undefined;
    this.rotate();
  }

  authorized(cookieHeader: string | null): boolean {
    const value = cookieValue(cookieHeader, PAIR_COOKIE);
    return value !== undefined && same(value, this.key());
  }

  cookie(secure: boolean): string {
    return [
      `${PAIR_COOKIE}=${this.key()}`, "Path=/", `Max-Age=${COOKIE_MAX_AGE_SECONDS}`, "HttpOnly", "SameSite=Strict", ...(secure ? ["Secure"] : []),
    ].join("; ");
  }
}
