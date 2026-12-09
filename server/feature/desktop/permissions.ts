import { SERVER_APP } from "../../../shared/protocol/server.ts";
import type { DesktopEnvelope } from "./cli.ts";

const PERMISSIONS = ["accessibility", "screen_recording", "automation"] as const;
type Permission = (typeof PERMISSIONS)[number];

export function permissionHolder(execPath: string = process.execPath): string {
  const app = /\/([^/]+)\.app\/Contents\/MacOS\/[^/]+$/.exec(execPath);
  if (app === null) return execPath;
  return `${app[1]}.app` === SERVER_APP.bundle ? "soguem" : app[1]!;
}

export function permissionHint(permission: Permission, holder: string): string {
  const ask = permission === "automation"
    ? `Ask the user to let ${holder} control System Events in System Settings > Privacy & Security > Automation.`
    : permission === "screen_recording"
      ? `Ask the user to turn on ${holder} in System Settings > Privacy & Security > Screen Recording.`
      : `Ask the user to turn on ${holder} in System Settings > Privacy & Security > Accessibility; the Accessibility permission row in soguem's setup status opens it.`;
  return `agent-desktop runs inside ${holder}, so macOS checks ${holder}'s permission, not its own. ${ask} Do not ask them to add agent-desktop, a terminal or any other app.`;
}

function deniedPermission(message: string): Permission {
  if (/screen recording/i.test(message)) return "screen_recording";
  if (/automation|apple ?events?/i.test(message)) return "automation";
  return "accessibility";
}

function record(value: unknown): Record<string, unknown> | undefined {
  return typeof value === "object" && value !== null && !Array.isArray(value) ? value as Record<string, unknown> : undefined;
}

function hintStates(value: unknown, holder: string): unknown {
  const states = record(value);
  if (states === undefined || !PERMISSIONS.some((name) => name in states)) return value;
  const hinted: Record<string, unknown> = { ...states };
  for (const name of PERMISSIONS) {
    const state = record(states[name]);
    if (state !== undefined && typeof state.suggestion === "string") hinted[name] = { ...state, suggestion: permissionHint(name, holder) };
  }
  return hinted;
}

export function withPermissionHints(envelope: DesktopEnvelope, holder: string): DesktopEnvelope {
  if (!envelope.ok) {
    if (envelope.error.code !== "PERM_DENIED") return envelope;
    return { ...envelope, error: { ...envelope.error, suggestion: permissionHint(deniedPermission(envelope.error.message), holder) } };
  }
  const data = record(envelope.data);
  if (data === undefined) return envelope;
  const top = hintStates(data, holder) as Record<string, unknown>;
  return { ...envelope, data: "permissions" in top ? { ...top, permissions: hintStates(top.permissions, holder) } : top };
}
