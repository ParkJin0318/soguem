export const SERVER_SERVICE = "soguem.server";

export const SERVER_APP = { bundle: "soguem-server.app", executable: "soguem-server" } as const;

export function serverAppExecutable(app: string): string {
  return `${app}/Contents/MacOS/${SERVER_APP.executable}`;
}

export const SERVER_BUILD_STAMP = "build-id";

export function parseBuildStamp(text: string): string | undefined {
  const id = text.trim();
  return /^[0-9a-f]{12}$/.test(id) ? id : undefined;
}

export const SERVER_EXIT = {
  stop: 0,
  config: 2,
  restart: 75,
} as const;

const SOCKET_PATH_LIMIT = 100;

export function folderKey(path: string): string {
  let hash = 0x811c9dc5;
  for (const byte of new TextEncoder().encode(path)) {
    hash ^= byte;
    hash = Math.imul(hash, 0x01000193) >>> 0;
  }
  return hash.toString(16).padStart(8, "0");
}

export function serviceLabel(home: string, liveHome: string): string {
  return home === liveHome ? SERVER_SERVICE : `${SERVER_SERVICE}.${folderKey(home)}`;
}

export function controlSocketPath(home: string, temporaryDirectory: string): string {
  const inside = `${home}/server.sock`;
  if (new TextEncoder().encode(inside).length <= SOCKET_PATH_LIMIT) return inside;
  return `${temporaryDirectory.replace(/\/$/, "")}/soguem-server-${folderKey(home)}.sock`;
}

export type ControlRequest =
  | { op: "hello" }
  | { op: "ping" }
  | { op: "quitting"; relaunch?: boolean }
  | { op: "restart" }
  | { op: "helper.stdout"; id: string; data: string }
  | { op: "helper.exit"; id: string; code: number; error?: string };

export type ControlMessage =
  | { event: "welcome"; port: number; token: string; pid: number; build?: string }
  | { event: "refused"; reason: string }
  | { event: "pong"; pid: number; build?: string; attended: number; startedAt: string }
  | { event: "quit-ready" }
  | { event: "restart"; accepted: boolean; reason?: string }
  | { event: "helper.spawn"; id: string; args: string[] }
  | { event: "helper.stdin"; id: string; data: string }
  | { event: "helper.close"; id: string };

export function parseControlLine<T extends object>(line: string): T | undefined {
  try {
    const value: unknown = JSON.parse(line);
    return typeof value === "object" && value !== null && !Array.isArray(value) ? (value as T) : undefined;
  } catch {
    return undefined;
  }
}
