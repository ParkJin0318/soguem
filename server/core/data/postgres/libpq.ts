import { dlopen, FFIType, ptr, type Pointer } from "bun:ffi";

const SYMBOLS = {
  PQconnectdb: { args: [FFIType.ptr], returns: FFIType.ptr },
  PQstatus: { args: [FFIType.ptr], returns: FFIType.i32 },
  PQerrorMessage: { args: [FFIType.ptr], returns: FFIType.cstring },
  PQfinish: { args: [FFIType.ptr], returns: FFIType.void },
  PQreset: { args: [FFIType.ptr], returns: FFIType.void },
  PQexec: { args: [FFIType.ptr, FFIType.ptr], returns: FFIType.ptr },
  PQexecParams: {
    args: [FFIType.ptr, FFIType.ptr, FFIType.i32, FFIType.ptr, FFIType.ptr, FFIType.ptr, FFIType.ptr, FFIType.i32],
    returns: FFIType.ptr,
  },
  PQresultStatus: { args: [FFIType.ptr], returns: FFIType.i32 },
  PQresultErrorMessage: { args: [FFIType.ptr], returns: FFIType.cstring },
  PQresultErrorField: { args: [FFIType.ptr, FFIType.i32], returns: FFIType.cstring },
  PQntuples: { args: [FFIType.ptr], returns: FFIType.i32 },
  PQnfields: { args: [FFIType.ptr], returns: FFIType.i32 },
  PQfname: { args: [FFIType.ptr, FFIType.i32], returns: FFIType.cstring },
  PQgetvalue: { args: [FFIType.ptr, FFIType.i32, FFIType.i32], returns: FFIType.cstring },
  PQgetisnull: { args: [FFIType.ptr, FFIType.i32, FFIType.i32], returns: FFIType.i32 },
  PQcmdTuples: { args: [FFIType.ptr], returns: FFIType.cstring },
  PQclear: { args: [FFIType.ptr], returns: FFIType.void },
  PQtransactionStatus: { args: [FFIType.ptr], returns: FFIType.i32 },
} as const;

type Library = ReturnType<typeof dlopen<typeof SYMBOLS>>["symbols"];

const libraries = new Map<string, Library>();

export function libpq(path: string): Library {
  let library = libraries.get(path);
  if (library === undefined) {
    library = dlopen(path, SYMBOLS).symbols;
    libraries.set(path, library);
  }
  return library;
}

export const CONNECTION_OK = 0;
export const PGRES_COMMAND_OK = 1;
export const PGRES_TUPLES_OK = 2;
export const PG_DIAG_SQLSTATE = 67;
export const PQTRANS_IDLE = 0;

const encoder = new TextEncoder();

export function cString(text: string): Uint8Array {
  return encoder.encode(`${text}\0`);
}

export function pointerOf(view: Uint8Array | BigUint64Array): Pointer {
  return ptr(view);
}

export function primitive(value: string | null): string | null {
  return value === null ? null : String(value);
}
