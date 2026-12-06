import { homedir } from "node:os";
import { join } from "node:path";
import { mkdirSync } from "node:fs";

const XDG_CACHE = process.env.XDG_CACHE_HOME || join(homedir(), ".cache");

const APP_DIR = "soguem-cli";

export function cacheDir(): string {
  return ensure(process.env.SOGUEM_CLI_CACHE_DIR || join(XDG_CACHE, APP_DIR));
}

export function spoolDir(): string {
  return ensure(join(cacheDir(), "out"));
}

function ensure(dir: string): string {
  mkdirSync(dir, { recursive: true, mode: 0o700 });
  return dir;
}
