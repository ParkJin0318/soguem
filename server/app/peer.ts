import { dlopen, FFIType, ptr } from "bun:ffi";
import type { Socket } from "node:net";
import { ShellProcessRunner, succeeded, type ProcessRunning } from "../core/data/process-runner.ts";
import { t } from "../../shared/i18n.ts";

const SOL_LOCAL = 0;
const LOCAL_PEERPID = 0x002;

let libc: { symbols: { getsockopt(fd: number, level: number, name: number, value: unknown, length: unknown): number } } | undefined;

function system() {
  libc ??= dlopen("/usr/lib/libSystem.B.dylib", {
    getsockopt: { args: [FFIType.i32, FFIType.i32, FFIType.i32, FFIType.ptr, FFIType.ptr], returns: FFIType.i32 },
  }) as unknown as typeof libc;
  return libc!;
}

export function peerPid(socket: Socket): number | undefined {
  const fd = (socket as unknown as { _handle?: { fd?: number } })._handle?.fd;
  if (typeof fd !== "number" || fd < 0) return undefined;
  const value = new Int32Array(1);
  const length = new Uint32Array([4]);
  const code = system().symbols.getsockopt(fd, SOL_LOCAL, LOCAL_PEERPID, ptr(value), ptr(length));
  return code === 0 && value[0]! > 0 ? value[0] : undefined;
}

export interface PeerVerifying {
  verify(pid: number): Promise<string | undefined>;
}

export class CodeSignaturePeer implements PeerVerifying {
  constructor(private readonly requirement: string | undefined, private readonly runner: ProcessRunning = new ShellProcessRunner()) {}

  async verify(pid: number): Promise<string | undefined> {
    if (this.requirement === undefined || this.requirement.trim() === "") {
      return t("The server has no client requirement. Reinstall the server with the app or the install script");
    }
    const result = await this.runner.run("/usr/bin/codesign", ["--verify", `-R=${this.requirement}`, String(pid)], { timeout: 10 });
    if (succeeded(result)) return undefined;
    if (UNSEALED_BUNDLE.test(result.stderr)) {
      return unsealedReason();
    }
    return t("The process isn't the soguem app");
  }
}

const UNSEALED_BUNDLE = /code has no resources but signature indicates they must be present/;
export const unsealedReason = (): string => t("Couldn't verify the connecting app because its bundle isn't fully signed (no resource seal). For a development run, start it with bun run start in client/shell");
