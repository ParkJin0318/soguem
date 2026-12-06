import { afterAll } from "bun:test";
import { mkdtempSync, realpathSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

export type TempFolder = (prefix?: string) => string;

export function tempFolders(defaultPrefix = "soguem-test-"): TempFolder {
  const created: string[] = [];
  afterAll(() => {
    for (const folder of created.splice(0)) rmSync(folder, { recursive: true, force: true });
  });
  return (prefix = defaultPrefix) => {
    const folder = realpathSync(mkdtempSync(join(tmpdir(), prefix)));
    created.push(folder);
    return folder;
  };
}
