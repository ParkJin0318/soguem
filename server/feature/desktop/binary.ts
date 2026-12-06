import { existsSync } from "node:fs";
import { join } from "node:path";
import { isExecutableFile } from "../../core/data/process-runner.ts";

export const AGENT_DESKTOP_VERSION = "1.3.1";

const RELEASE = `https://github.com/vercel-labs/agent-desktop/releases/download/v${AGENT_DESKTOP_VERSION}`;

const ARCHIVES: Readonly<Record<string, { file: string; sha256: string }>> = {
  arm64: {
    file: `agent-desktop-v${AGENT_DESKTOP_VERSION}-aarch64-apple-darwin.tar.gz`,
    sha256: "9b7b7cfc74892eab46c2c85d6cb7dc4863bf8dab0a222cfcfb8ae4604c69c86c",
  },
  x64: {
    file: `agent-desktop-v${AGENT_DESKTOP_VERSION}-x86_64-apple-darwin.tar.gz`,
    sha256: "469da10cfb68928c58caff88b92b30526e0ca895ac06bc86b7f533b1d9b309b3",
  },
};

const EXECUTABLE = "agent-desktop";
const HELPER = "agent-desktop-macos-helper";

export function desktopArchive(arch: string = process.arch): { url: string; sha256: string } | undefined {
  const archive = Object.hasOwn(ARCHIVES, arch) ? ARCHIVES[arch] : undefined;
  return archive === undefined ? undefined : { url: `${RELEASE}/${archive.file}`, sha256: archive.sha256 };
}

export function desktopToolDirectory(dataDirectory: string): string {
  return join(dataDirectory, "tools", "agent-desktop", AGENT_DESKTOP_VERSION);
}

export function desktopBinary(dataDirectory: string): string | undefined {
  const directory = desktopToolDirectory(dataDirectory);
  const binary = join(directory, EXECUTABLE);
  return isExecutableFile(binary) && existsSync(join(directory, HELPER)) ? binary : undefined;
}

export function desktopStateRoot(dataDirectory: string): string {
  return join(dataDirectory, "agent-desktop");
}
