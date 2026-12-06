import { readFileSync, renameSync, unlinkSync, writeFileSync } from "node:fs";
import type { AppEndpoint } from "../../tools/src/app/protocol.ts";

export function writeCliEndpoint(path: string, endpoint: AppEndpoint): void {
  const temporary = `${path}.${endpoint.pid}.tmp`;
  writeFileSync(temporary, JSON.stringify(endpoint), { mode: 0o600 });
  renameSync(temporary, path);
}

export function removeCliEndpoint(path: string, pid: number): void {
  try {
    const written = JSON.parse(readFileSync(path, "utf8")) as Partial<AppEndpoint>;
    if (written.pid === pid) unlinkSync(path);
  } catch {
  }
}
