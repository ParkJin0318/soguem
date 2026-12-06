import { realpathSync } from "node:fs";
import { jarr, jget, jstr, type JSONValue } from "../../shared/session/json-value.ts";
import type { InspectSection } from "../connection/connection.ts";
import { t } from "../../shared/i18n.ts";

type Row = InspectSection["rows"][number];

const STATUS_SHOWN = new Set(["Session name", "Session ID", "cwd", "Model", "MCP servers", "Session kind", "Peer address", "Version"]);

const statusLabels = (): Record<string, string> => ({
  "Login method": t("Login"), Organization: t("Organization"), Email: t("Account"),
  "Setting sources": t("Setting sources"), "Auto mode server": t("Auto mode server"),
  "API provider": t("API provider"), "Base URL": t("API URL"), Proxy: t("Proxy"), "Memory": t("Memory"), IDE: "IDE",
});

export function statusSections(status: JSONValue | undefined, version: JSONValue | undefined): InspectSection[] {
  const rows: Row[] = [];
  const cli = jstr(jget(version, "version"));
  const built = jstr(jget(version, "buildTime"));
  if (cli !== undefined) rows.push({ title: t("CLI version"), trailing: built === undefined ? cli : `${cli} · ${built.slice(0, 10)}` });
  const labels = statusLabels();
  for (const section of jarr(jget(status, "sections")) ?? []) {
    for (const row of jarr(jget(section, "rows")) ?? []) {
      const label = jstr(jget(row, "label"));
      const value = jstr(jget(row, "value"));
      if (label === undefined || value === undefined || value.trim() === "" || STATUS_SHOWN.has(label)) continue;
      rows.push({ title: labels[label] ?? label, trailing: value.trim() });
    }
  }
  return rows.length === 0 ? [] : [{ title: t("Reported by the agent"), rows }];
}

const FILE_SOURCES = new Set(["userSettings", "projectSettings", "localSettings"]);

const ruleSources = (): Record<string, string> => ({
  session: t("This session"), cliArg: t("Launch arguments"), flagSettings: t("Settings added by the app"),
  policySettings: t("Managed settings"), command: t("Command"),
});

const behaviors = (): Record<string, string> => ({ allow: t("Allow"), ask: t("Ask"), deny: t("Deny") });

export function permissionSections(rules: JSONValue | undefined, cwd: string): InspectSection[] {
  const state = jget(rules, "state");
  const sections: InspectSection[] = [];
  const session: Row[] = [];
  const sources = ruleSources();
  const behaviorLabels = behaviors();
  for (const entry of jarr(jget(state, "rules")) ?? []) {
    const rule = jstr(jget(entry, "rule"));
    const source = jstr(jget(entry, "source")) ?? "";
    if (rule === undefined || FILE_SOURCES.has(source)) continue;
    const behavior = jstr(jget(entry, "behavior")) ?? "";
    session.push({ title: `${behaviorLabels[behavior] ?? behavior} · ${rule}`, trailing: sources[source] ?? source });
  }
  if (session.length > 0) sections.push({ title: t("Rules outside settings files"), rows: session });
  const directories: Row[] = [];
  const own = new Set([cwd]);
  try {
    own.add(realpathSync(cwd));
  } catch {
  }
  for (const entry of jarr(jget(state, "workspaceDirectories")) ?? []) {
    const path = jstr(jget(entry, "path"));
    if (path === undefined || own.has(path)) continue;
    const source = jstr(jget(entry, "source")) ?? "";
    directories.push({ title: t("Working folder · {path}", { path }), trailing: sources[source] ?? source });
  }
  if (directories.length > 0) sections.push({ title: t("Added working folders"), rows: directories });
  return sections;
}

const HOOK_FILE_SOURCES = new Set(["userSettings", "projectSettings", "localSettings"]);

export function hookSections(listing: JSONValue | undefined): InspectSection[] {
  const rows: Row[] = [];
  for (const hook of jarr(jget(listing, "hooks")) ?? []) {
    const event = jstr(jget(hook, "event"));
    const source = jstr(jget(hook, "source")) ?? "";
    if (event === undefined || HOOK_FILE_SOURCES.has(source)) continue;
    const matcher = jstr(jget(hook, "matcher")) ?? "";
    const text = jstr(jget(hook, "displayText")) ?? jstr(jget(hook, "commandText")) ?? "";
    const plugin = jstr(jget(hook, "pluginName"));
    const origin = plugin ?? jstr(jget(hook, "sourceLabel")) ?? source;
    rows.push({
      title: `${event}${matcher === "" ? "" : ` (${matcher})`}`,
      ...(text !== "" ? { detail: text.slice(0, 300) } : {}),
      trailing: jget(hook, "disabled") === true ? t("{origin} · Off", { origin }) : origin,
    });
  }
  const sections: InspectSection[] = rows.length === 0 ? [] : [{ title: t("Plugin and session hooks"), rows }];
  const policy = jget(listing, "policy");
  const blocked = jget(policy, "disabledByPolicy") === true || jget(policy, "allDisabled") === true ? t("All hooks are turned off")
    : jget(policy, "managedOnly") === true ? t("Only hooks from managed settings run") : undefined;
  if (blocked !== undefined) sections.unshift({ title: t("Policy"), rows: [{ title: blocked }] });
  return sections;
}
