import { cliActionCheck } from "./cli-shell.ts";

export const hasDesktopAction = cliActionCheck({
  program: "agent-desktop",
  reads: new Set([
    "snapshot", "find", "get", "is", "screenshot", "list-surfaces", "list-apps", "list-windows", "list-displays", "list-notifications",
    "wait", "clipboard-get", "status", "permissions", "version", "skills", "session", "trace", "cursor-overlay", "help",
  ]),
  valueFlags: new Set(["--session", "--agent-id", "--trace", "--wait-for", "-w", "--wait-for-gone", "--wait-timeout", "--screenshot"]),
});
