import { desktopArchive, desktopBinary, desktopStateRoot, desktopToolDirectory, AGENT_DESKTOP_VERSION } from "./binary.ts";
import setupScript from "./resources/setup-desktop.sh" with { type: "text" };
import { t } from "../../../shared/i18n.ts";
import { permissionHolder } from "./permissions.ts";

export type DesktopSetup = "desktop" | "desktopAccess";

export function isDesktopSetup(id: string): id is DesktopSetup {
  return id === "desktop" || id === "desktopAccess";
}

export interface DesktopSetupCommand {
  executable: string;
  args: string[];
  environment: Record<string, string>;
}

export function desktopSetupCommand(id: DesktopSetup, dataDirectory: string): DesktopSetupCommand {
  if (id === "desktopAccess") {
    const binary = desktopBinary(dataDirectory);
    if (binary === undefined) throw new Error(t("agent-desktop is missing. Install it first."));
    return { executable: binary, args: ["permissions", "--guide"], environment: { AGENT_DESKTOP_HOME: desktopStateRoot(dataDirectory) } };
  }
  const archive = desktopArchive();
  if (archive === undefined) throw new Error(t("There's no agent-desktop release for this Mac's architecture ({arch}).", { arch: process.arch }));
  return {
    executable: "/bin/bash",
    args: ["-c", setupScript],
    environment: { AD_URL: archive.url, AD_SHA256: archive.sha256, AD_DIR: desktopToolDirectory(dataDirectory), AD_VERSION: AGENT_DESKTOP_VERSION },
  };
}

export const DESKTOP_SETUP_NOTES: Record<DesktopSetup, string> = {
  get desktop() {
    return t("Downloads agent-desktop {AGENT_DESKTOP_VERSION} (about 2 MB) from GitHub releases, verifies its checksum and puts it in the app data folder. It isn't added to PATH.", { AGENT_DESKTOP_VERSION });
  },
  get desktopAccess() {
    return t("Opens Accessibility in System Settings. Turn on {app} there. agent-desktop and the built-in browser run inside it, so they need no entries of their own. After allowing it, check the setup status again.", { app: permissionHolder() });
  },
};

export function desktopAccessAllowed(binary: string, dataDirectory: string): boolean {
  const result = Bun.spawnSync([binary, "permissions"], {
    stdout: "pipe", stderr: "ignore", timeout: 3000, env: { ...process.env, AGENT_DESKTOP_HOME: desktopStateRoot(dataDirectory) },
  });
  try {
    const envelope = JSON.parse(result.stdout.toString()) as { ok?: boolean; data?: { accessibility?: { state?: string } } };
    return envelope.ok === true && envelope.data?.accessibility?.state === "granted";
  } catch {
    return false;
  }
}
