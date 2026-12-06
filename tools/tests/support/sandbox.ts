import { mkdtempSync, realpathSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const KEYS = [
  "SOGUEM_CLI_CACHE_DIR",
  "SOGUEM_CLI_CA_AUTO",
] as const;

export interface Sandbox {
  cacheDir: string;
  restore(): void;
}

export function sandbox(): Sandbox {
  const saved = KEYS.map((key) => [key, process.env[key]] as const);
  const root = realpathSync(mkdtempSync(join(tmpdir(), "soguem-cli-")));
  const cacheDir = join(root, "cache");

  for (const key of KEYS) delete process.env[key];
  process.env.SOGUEM_CLI_CACHE_DIR = cacheDir;
  process.env.SOGUEM_CLI_CA_AUTO = "0";

  return {
    cacheDir,
    restore() {
      for (const [key, value] of saved) {
        if (value === undefined) delete process.env[key];
        else process.env[key] = value;
      }
      rmSync(root, { recursive: true, force: true });
    },
  };
}

export async function withEnv<T>(patch: Record<string, string | undefined>, body: () => T | Promise<T>): Promise<T> {
  const saved = Object.keys(patch).map((key) => [key, process.env[key]] as const);
  for (const [key, value] of Object.entries(patch)) {
    if (value === undefined) delete process.env[key];
    else process.env[key] = value;
  }
  try {
    return await body();
  } finally {
    for (const [key, value] of saved) {
      if (value === undefined) delete process.env[key];
      else process.env[key] = value;
    }
  }
}
