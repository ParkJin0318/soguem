import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { APP_ENDPOINT_FILE } from "../../../tools/src/app/protocol.ts";
import { controlSocketPath, serviceLabel } from "../../../shared/protocol/server.ts";

const APP_SUPPORT = join(homedir(), "Library", "Application Support");

export const legacySupportDirectory = join(APP_SUPPORT, "soguem");
export const liveSupportDirectory = legacySupportDirectory;

export function supportDirectory(): string {
  return process.env.SOGUEM_HOME || join(APP_SUPPORT, "soguem-ts");
}

export function updatesDirectory(): string {
  return join(supportDirectory(), "updates");
}

export function lockPath(): string {
  return join(supportDirectory(), "daemon.lock");
}

export function cliEndpointPath(): string {
  return join(supportDirectory(), APP_ENDPOINT_FILE);
}

export function controlSocket(home = supportDirectory()): string {
  return controlSocketPath(home, tmpdir());
}

export function serverLabel(home = supportDirectory()): string {
  return serviceLabel(home, liveSupportDirectory);
}

export function serverRuntimeDirectory(home = supportDirectory()): string {
  return join(home, "server");
}

export function serverCliPath(home = supportDirectory()): string {
  return join(serverRuntimeDirectory(home), "bin", "soguem");
}

export function serverLogPath(home = supportDirectory()): string {
  return join(home, "logs", "server.log");
}
