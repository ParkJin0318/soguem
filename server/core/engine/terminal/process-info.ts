import { dlopen, FFIType, ptr } from "bun:ffi";

const PROC_PIDTBSDINFO = 3;
const PROC_BSDINFO_SIZE = 136;
const OFFSET_PID = 12;
const OFFSET_PPID = 16;
const OFFSET_START_SEC = 120;

type ProcPidInfo = (pid: number, flavor: number, arg: bigint, buffer: ReturnType<typeof ptr>, size: number) => number;

let cached: ProcPidInfo | null | undefined;

function procPidInfo(): ProcPidInfo | null {
  if (cached !== undefined) return cached;
  try {
    const library = dlopen("/usr/lib/libproc.dylib", {
      proc_pidinfo: {
        args: [FFIType.i32, FFIType.i32, FFIType.u64, FFIType.ptr, FFIType.i32],
        returns: FFIType.i32,
      },
    });
    cached = library.symbols.proc_pidinfo as unknown as ProcPidInfo;
  } catch {
    cached = null;
  }
  return cached;
}

function bsdInfo(pid: number): DataView | undefined {
  if (!Number.isInteger(pid) || pid <= 0 || pid > 0x7fffffff) return undefined;
  const call = procPidInfo();
  if (!call) return undefined;
  const buffer = new Uint8Array(PROC_BSDINFO_SIZE);
  const read = call(pid, PROC_PIDTBSDINFO, 0n, ptr(buffer), PROC_BSDINFO_SIZE);
  if (read !== PROC_BSDINFO_SIZE) return undefined;
  const view = new DataView(buffer.buffer);
  return view.getUint32(OFFSET_PID, true) === pid ? view : undefined;
}

export function processStart(pid: number): number | undefined {
  const view = bsdInfo(pid);
  return view ? Number(view.getBigUint64(OFFSET_START_SEC, true)) * 1000 : undefined;
}

export function parentPID(pid: number): number | undefined {
  return bsdInfo(pid)?.getUint32(OFFSET_PPID, true);
}
