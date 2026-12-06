import { t } from "../i18n.ts";

export const SESSION_PANELS = [
  "help", "memory", "permissions", "mcp", "export",
  "plugins", "skills", "hooks", "agents", "sandbox", "releaseNotes", "cd",
] as const;
export type SessionPanelName = (typeof SESSION_PANELS)[number];

export function isSessionPanel(value: string): value is SessionPanelName {
  return (SESSION_PANELS as readonly string[]).includes(value);
}

export interface SessionPanelRow {
  id: string;
  title: string;
  detail?: string;
  trailing?: string;
  enabled: boolean;
}

export interface SessionPanel {
  title: string;
  note?: string;
  rows: SessionPanelRow[];
  empty: string;
}

export type SessionPanelResult =
  | { kind: "done" }
  | { kind: "refresh" }
  | { kind: "sub"; row: string }
  | { kind: "openPath"; path: string }
  | { kind: "openURL"; url: string }
  | { kind: "copy"; text: string }
  | { kind: "insert"; text: string };

export interface McpServerState {
  name: string;
  status: string;
  detail?: string;
}

const mcpStatusLabels = (): Record<string, string> => ({
  connected: t("Connected"), failed: t("Failed"), "needs-auth": t("Needs authentication"),
  pending: t("Connecting"), disabled: t("Off"), enabled: t("On"),
});

export function mcpWarning(servers: readonly McpServerState[] | undefined): string | undefined {
  const broken = (servers ?? []).filter((server) => server.status === "failed" || server.status === "needs-auth");
  const first = broken[0];
  if (first === undefined) return undefined;
  if (broken.length > 1) return t("{brokenCount, plural, one {# MCP server} other {# MCP servers}} need attention · /mcp", { brokenCount: broken.length });
  return first.status === "needs-auth"
    ? t("MCP server {name} · Needs authentication · /mcp", { name: first.name })
    : t("MCP server {name} · Couldn't connect · /mcp", { name: first.name });
}

export function mcpStatusLabel(status: string): string {
  return mcpStatusLabels()[status] ?? status;
}

export const MCP_ACTIONS = ["reconnect", "enable", "disable"] as const;
export type McpAction = (typeof MCP_ACTIONS)[number];

export const MCP_ACTION_LABELS: Record<McpAction, string> = {
  get reconnect() { return t("Reconnect"); },
  get enable() { return t("Turn on"); },
  get disable() { return t("Turn off"); },
};

export function mcpSignInLabel(): string {
  return t({ message: "Sign in", context: "mcp" });
}
