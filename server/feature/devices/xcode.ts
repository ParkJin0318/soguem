import { readdirSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { isExecutableFile, succeeded, type ProcessRunning } from "../../core/data/process-runner.ts";

export type XcodeEnvironment = Readonly<Record<string, string>>;

const XCODE_APP = /^Xcode.*\.app$/;

function applicationRoots(): string[] {
  return ["/Applications", join(homedir(), "Applications")];
}

function byPreference(left: string, right: string): number {
  if (left === "Xcode.app" || right === "Xcode.app") return left === "Xcode.app" ? -1 : 1;
  return right.localeCompare(left, undefined, { numeric: true });
}

export function xcodeDeveloperDirs(roots: readonly string[] = applicationRoots()): string[] {
  const dirs: string[] = [];
  for (const root of roots) {
    let names: string[];
    try {
      names = readdirSync(root);
    } catch {
      continue;
    }
    for (const app of names.filter((name) => XCODE_APP.test(name)).sort(byPreference)) {
      const dir = join(root, app, "Contents", "Developer");
      if (isExecutableFile(join(dir, "usr", "bin", "simctl"))) dirs.push(dir);
    }
  }
  return dirs;
}

export async function findXcode(runner: ProcessRunning, dirs: () => string[] = xcodeDeveloperDirs): Promise<XcodeEnvironment | undefined> {
  const selected = await runner.run("xcrun", ["--find", "simctl"], { timeout: 15 }).catch(() => undefined);
  if (selected !== undefined && succeeded(selected)) return {};
  const dir = dirs()[0];
  return dir === undefined ? undefined : { DEVELOPER_DIR: dir };
}

export function hasXcodeSimulator(): boolean {
  const selected = Bun.spawnSync(["xcrun", "--find", "simctl"], { stdout: "ignore", stderr: "ignore" }).exitCode === 0;
  return selected || xcodeDeveloperDirs().length > 0;
}
