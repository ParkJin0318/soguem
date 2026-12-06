import { createHash } from "node:crypto";
import { existsSync, readdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { isExecutableFile } from "../../core/data/process-runner.ts";

export const AGENT_BROWSER_VERSION = "0.45.0";

const RELEASE = `https://github.com/vercel-labs/agent-browser/releases/download/v${AGENT_BROWSER_VERSION}`;

const BINARIES: Readonly<Record<string, { file: string; sha256: string }>> = {
  arm64: { file: "agent-browser-darwin-arm64", sha256: "bdd665cddefcc61488e0ffe383d7aee33d47b7a6b5b36dc75ae10d1e827826f7" },
  x64: { file: "agent-browser-darwin-x64", sha256: "4696167af4c90394c1cd1da78d461f39bd074d3e0d686ac57cf67b29e28b2171" },
};

const EXECUTABLE = "agent-browser";
const CHROME_APP = "Google Chrome for Testing.app";

export function browserArchive(arch: string = process.arch): { url: string; sha256: string } | undefined {
  const binary = Object.hasOwn(BINARIES, arch) ? BINARIES[arch] : undefined;
  return binary === undefined ? undefined : { url: `${RELEASE}/${binary.file}`, sha256: binary.sha256 };
}

export function browserToolDirectory(dataDirectory: string): string {
  return join(dataDirectory, "tools", "agent-browser", AGENT_BROWSER_VERSION);
}

export function browserBinary(dataDirectory: string): string | undefined {
  const binary = join(browserToolDirectory(dataDirectory), EXECUTABLE);
  return isExecutableFile(binary) ? binary : undefined;
}

export function browserStateRoot(dataDirectory: string): string {
  return join(dataDirectory, "agent-browser");
}

export function browserHome(dataDirectory: string): string {
  return join(browserStateRoot(dataDirectory), "home");
}

export function browserProfile(dataDirectory: string): string {
  return join(browserStateRoot(dataDirectory), "profile");
}

export function browserChrome(dataDirectory: string): string | undefined {
  const root = join(browserHome(dataDirectory), ".agent-browser", "browsers");
  let names: string[];
  try {
    names = readdirSync(root).filter((name) => name.startsWith("chrome-")).sort().reverse();
  } catch {
    return undefined;
  }
  for (const name of names) {
    const binary = join(root, name, CHROME_APP, "Contents", "MacOS", "Google Chrome for Testing");
    if (existsSync(binary)) return binary;
  }
  return undefined;
}

export function browserSocketDirectory(dataDirectory: string): string {
  const tag = createHash("sha1").update(dataDirectory).digest("hex").slice(0, 8);
  const preferred = join(tmpdir(), `soguem-ab-${tag}`);
  return preferred.length <= 80 ? preferred : join("/tmp", `soguem-ab-${process.getuid?.() ?? 0}-${tag}`);
}
