import { existsSync } from "node:fs";
import { dirname, join } from "node:path";

export function repoRoot(): string {
  let dir = import.meta.dir;
  while (dir !== "/") {
    if (existsSync(join(dir, "server", "packs")) && existsSync(join(dir, "package.json"))) return dir;
    dir = dirname(dir);
  }
  return "/nonexistent";
}
