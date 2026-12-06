import { AGENT_BROWSER_VERSION, browserArchive, browserHome, browserToolDirectory } from "./binary.ts";
import setupScript from "./resources/setup-browser.sh" with { type: "text" };
import { t } from "../../../shared/i18n.ts";

export type BrowserSetup = "browser";

export function isBrowserSetup(id: string): id is BrowserSetup {
  return id === "browser";
}

export function browserSetupCommand(dataDirectory: string): { executable: string; args: string[]; environment: Record<string, string> } {
  const archive = browserArchive();
  if (archive === undefined) throw new Error(t("There is no agent-browser release for this Mac's architecture ({arch}).", { arch: process.arch }));
  return {
    executable: "/bin/bash",
    args: ["-c", setupScript],
    environment: {
      AB_URL: archive.url, AB_SHA256: archive.sha256, AB_DIR: browserToolDirectory(dataDirectory),
      AB_VERSION: AGENT_BROWSER_VERSION, AB_HOME: browserHome(dataDirectory),
    },
  };
}

export function browserSetupNote(): string {
  return t(
    "Downloads agent-browser {AGENT_BROWSER_VERSION} (about 20 MB) from GitHub Releases and verifies its checksum, then uses it to download Chrome for Testing (about 190 MB) into the app data folder. Nothing is added to PATH.",
    { AGENT_BROWSER_VERSION },
  );
}
