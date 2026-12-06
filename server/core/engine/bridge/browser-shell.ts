import { cliActionCheck } from "./cli-shell.ts";

export const hasBrowserAction = cliActionCheck({
  program: "agent-browser",
  reads: new Set(["snapshot", "screenshot", "get", "is", "console", "errors", "diff", "wait", "read", "skills", "help", "session", "profiles"]),
  valueFlags: new Set([
    "--session", "--namespace", "--profile", "--state", "--headers", "--executable-path", "--extension", "--init-script", "--enable", "--args",
    "--user-agent", "--proxy", "--proxy-bypass", "--ca-cert", "--hide-scrollbars", "-p", "--provider", "--device", "--screenshot-dir",
    "--screenshot-quality", "--screenshot-format", "--input-mode", "--cdp", "--cdp-headers", "--color-scheme", "--download-path", "--max-output",
    "--allowed-domains", "--capture", "--action-policy", "--confirm-actions", "--idle-timeout", "--engine", "--model", "--config", "--session-name",
    "--restore-save", "--restore-check-url", "--restore-check-text", "--restore-check-fn",
  ]),
});
