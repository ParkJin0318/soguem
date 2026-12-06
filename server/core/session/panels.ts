import { existsSync, mkdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { dirname, isAbsolute, join, resolve } from "node:path";
import type { AgentDefinition, AgentFile, AgentInspectTopic, AgentPluginAction } from "../../../drivers/index.ts";
import { agentLabel } from "../../../shared/session/agent-protocol.ts";
import { backgroundStateLabel } from "../../../shared/session/background-task.ts";
import { categoryLabel, listedCategories, tokensLabel } from "../../../shared/session/context-usage.ts";
import { conversationMarkdown, exportFileName } from "../../../shared/session/conversation-export.ts";
import { costLabel, modelLabel, permissionModeLabel, rateLimitWarning } from "../../../shared/session/conversation-presentation.ts";
import {
  MCP_ACTIONS, MCP_ACTION_LABELS, mcpSignInLabel, mcpStatusLabel,
  type McpAction, type SessionPanel, type SessionPanelName, type SessionPanelResult, type SessionPanelRow,
} from "../../../shared/session/session-panel.ts";
import { subscriptionLabel, type LocalTokenUsage, type PlanUsage } from "../../../shared/session/plan-usage.ts";
import type { ProcessRunning } from "../data/process-runner.ts";
import type { LiveSession } from "./live-session.ts";
import { editPermissionRule, type PermissionBehavior } from "./settings-files.ts";
import { t } from "../../../shared/i18n.ts";

export interface PanelContext {
  session: LiveSession;
  definition: AgentDefinition;
  home: string;
  executable: string;
  environment: Readonly<Record<string, string>>;
  runner: ProcessRunning;
  planUsage?: () => Promise<PlanUsage | undefined>;
  localUsage?: () => LocalTokenUsage;
}

const BEHAVIORS: readonly PermissionBehavior[] = ["allow", "ask", "deny"];
const behaviorLabels = (): Record<PermissionBehavior, string> => ({ allow: t("Allow"), ask: t("Ask"), deny: t("Deny") });

function roots(context: PanelContext): { home: string; cwd: string } {
  return { home: context.home, cwd: context.session.launchTarget.directory };
}

function shown(path: string, home: string): string {
  return path === home ? "~" : path.startsWith(`${home}/`) ? `~${path.slice(home.length)}` : path;
}

export async function sessionPanel(context: PanelContext, name: SessionPanelName, row?: string, argument?: string): Promise<SessionPanel> {
  switch (name) {
    case "help": return helpPanel(context);
    case "memory": return memoryPanel(context);
    case "permissions":
      if (row !== undefined) return permissionRulePanel(context, row);
      return parseRuleArgument(argument) !== undefined ? permissionsPanel(context, argument) : withInspected(context, "permissions", permissionsPanel(context, argument));
    case "mcp": return row === undefined ? mcpPanel(context) : mcpServerPanel(context, row);
    case "export": return exportPanel(context);
    case "plugins": return row === undefined ? pluginsPanel(context, argument) : pluginItemPanel(context, row);
    case "skills": return skillsPanel(context);
    case "hooks": return withInspected(context, "hooks", hooksPanel(context));
    case "agents": return agentsPanel(context);
    case "sandbox": return sandboxPanel(context);
    case "releaseNotes": return releaseNotesPanel(context);
    case "cd": return cdPanel(context, argument);
  }
}

async function inspectedRows(context: PanelContext, topic: AgentInspectTopic, copy = false): Promise<SessionPanelRow[]> {
  const sections = await context.session.controller.inspect(topic);
  let index = 0;
  return sections.flatMap((section) => section.rows.map((row): SessionPanelRow => ({
    id: `${copy ? "copy" : "seen"}:agent:${index++}`, title: row.title,
    ...(row.detail !== undefined ? { detail: row.detail } : {}),
    ...(row.trailing !== undefined ? { trailing: row.trailing } : {}),
    enabled: copy && row.trailing !== undefined,
  })));
}

async function withInspected(context: PanelContext, topic: AgentInspectTopic, panel: SessionPanel): Promise<SessionPanel> {
  const rows = await inspectedRows(context, topic);
  return rows.length === 0 ? panel : { ...panel, rows: [...panel.rows, ...rows] };
}

function helpPanel(context: PanelContext): SessionPanel {
  return {
    title: t("Commands · ⏎ puts it in the input"),
    note: t("Start with ! for a shell command, and use @ to mention a file. Messages you send during a turn are queued and go out after it."),
    empty: t("No commands."),
    rows: context.session.head().commands.map((command) => ({
      id: `cmd:${command.name}`, title: `/${command.name}${command.argumentHint === "" ? "" : ` ${command.argumentHint}`}`,
      ...(command.description !== "" ? { detail: command.description } : {}), enabled: true,
    })),
  };
}

function memoryPanel(context: PanelContext): SessionPanel {
  const files = context.definition.places.instructionFiles(roots(context));
  return {
    title: t("Instruction files · ⏎ opens"),
    note: t("Files the agent reads when it opens a session. Your edits apply from the next session."),
    empty: t("This agent's instruction file locations are unknown."),
    rows: files.map((file, index) => ({
      id: `file:${index}`, title: file.label, detail: shown(file.path, context.home),
      ...(existsSync(file.path) ? {} : { trailing: t("Missing · choose to create") }), enabled: true,
    })),
  };
}

function permissionRules(file: AgentFile): { behavior: PermissionBehavior; rule: string }[] {
  try {
    const parsed: unknown = JSON.parse(readFileSync(file.path, "utf8"));
    const permissions = typeof parsed === "object" && parsed !== null ? (parsed as { permissions?: unknown }).permissions : undefined;
    if (typeof permissions !== "object" || permissions === null) return [];
    return BEHAVIORS.flatMap((behavior) => {
      const list = (permissions as Record<string, unknown>)[behavior];
      return Array.isArray(list) ? list.filter((rule): rule is string => typeof rule === "string").map((rule) => ({ behavior, rule })) : [];
    });
  } catch {
    return [];
  }
}

function ruleID(fileIndex: number, behavior: PermissionBehavior, rule: string): string {
  return `rule:${fileIndex}:${behavior}:${encodeURIComponent(rule)}`;
}

function parseRuleID(id: string): { fileIndex: number; behavior: PermissionBehavior; rule: string } | undefined {
  const match = /^(?:rule|add|remove):(\d+):(allow|ask|deny):(.*)$/.exec(id);
  if (match === null) return undefined;
  try {
    return { fileIndex: Number(match[1]), behavior: match[2] as PermissionBehavior, rule: decodeURIComponent(match[3]!) };
  } catch {
    return undefined;
  }
}

function parseRuleArgument(argument: string | undefined): { behavior: PermissionBehavior; rule: string } | undefined {
  const trimmed = argument?.trim() ?? "";
  const match = /^(allow|ask|deny)\s+(.+)$/i.exec(trimmed);
  if (match === null) return undefined;
  return { behavior: match[1]!.toLowerCase() as PermissionBehavior, rule: match[2]!.trim() };
}

function permissionsPanel(context: PanelContext, argument?: string): SessionPanel {
  const files = context.definition.places.settingsFiles(roots(context));
  const rows: SessionPanelRow[] = [];
  const adding = parseRuleArgument(argument);
  if (adding !== undefined) {
    files.forEach((file, fileIndex) => {
      rows.push({
        id: `add:${fileIndex}:${adding.behavior}:${encodeURIComponent(adding.rule)}`,
        title: t("Add to {label} settings · {behavior} · {rule}", { label: file.label, behavior: behaviorLabels()[adding.behavior], rule: adding.rule }),
        detail: shown(file.path, context.home),
        enabled: true,
      });
    });
    return {
      title: t("Add permission rule · {behavior} · {rule}", { behavior: behaviorLabels()[adding.behavior], rule: adding.rule }),
      note: t("Choose the settings file to add it to."),
      empty: t("This agent's settings file locations are unknown."),
      rows,
    };
  }
  files.forEach((file, fileIndex) => {
    for (const { behavior, rule } of permissionRules(file)) {
      rows.push({ id: ruleID(fileIndex, behavior, rule), title: `${behaviorLabels()[behavior]} · ${rule}`, trailing: file.label, enabled: true });
    }
  });
  files.forEach((file, fileIndex) => {
    rows.push({ id: `open:${fileIndex}`, title: t("Open {label} settings file", { label: file.label }), detail: shown(file.path, context.home), enabled: true });
  });
  return {
    title: t("Permission rules · ⏎ to choose what to do with a rule"),
    note: t("Rules from the settings files. Add one directly with `/permissions allow|ask|deny <rule>`."),
    empty: t("This agent's settings file locations are unknown."), rows,
  };
}

function exportPanel(context: PanelContext): SessionPanel {
  const items = context.session.controller.snapshot.items;
  if (!items.some((item) => item.content.kind === "user")) {
    return { title: t("Export conversation"), rows: [], empty: t("No conversation to export.") };
  }
  const file = exportFileName(context.session.title(), Date.now());
  return {
    title: t("Export conversation · ⏎ to choose"),
    note: t("You can also save straight to a file with `/export <path>`."),
    empty: t("No conversation to export."),
    rows: [
      {
        id: "copy", title: t("Copy Markdown to clipboard"),
        detail: t("Copies your messages, replies and one line per tool as Markdown"), enabled: true,
      },
      { id: "save", title: t("Save to file"), detail: `~/Downloads/${file}`, enabled: true },
    ],
  };
}

function permissionRulePanel(context: PanelContext, row: string): SessionPanel {
  const parsed = parseRuleID(row);
  const file = parsed === undefined ? undefined : context.definition.places.settingsFiles(roots(context))[parsed.fileIndex];
  if (parsed === undefined || file === undefined) return { title: t("Permission rule"), rows: [], empty: t("Couldn't find that rule.") };
  return {
    title: `${behaviorLabels()[parsed.behavior]} · ${parsed.rule}`, empty: "",
    rows: [
      {
        id: `remove:${parsed.fileIndex}:${parsed.behavior}:${encodeURIComponent(parsed.rule)}`, title: t("Delete this rule"),
        detail: t("Removes it from the {label} settings file", { label: file.label }), enabled: true,
      },
      { id: `open:${parsed.fileIndex}`, title: t("Open settings file"), detail: shown(file.path, context.home), enabled: true },
    ],
  };
}

async function mcpPanel(context: PanelContext): Promise<SessionPanel> {
  const servers = await context.session.controller.mcpServers();
  return {
    title: t("MCP servers · ⏎ to choose what to do with a server"),
    empty: servers !== undefined
      ? t("No MCP servers attached.")
      : t("This agent reports MCP server status after the first turn."),
    rows: (servers ?? []).map((server) => ({
      id: `server:${encodeURIComponent(server.name)}`, title: server.name, trailing: mcpStatusLabel(server.status),
      ...(server.detail !== undefined ? { detail: server.detail } : {}), enabled: true,
    })),
  };
}

function serverName(id: string, prefix: string): string | undefined {
  if (!id.startsWith(prefix)) return undefined;
  try {
    return decodeURIComponent(id.slice(prefix.length));
  } catch {
    return undefined;
  }
}

async function mcpServerPanel(context: PanelContext, row: string): Promise<SessionPanel> {
  const name = serverName(row, "server:");
  const server = name === undefined ? undefined : (await context.session.controller.mcpServers() ?? []).find((candidate) => candidate.name === name);
  if (name === undefined || server === undefined) return { title: t("MCP server"), rows: [], empty: t("Couldn't find that server.") };
  const off = server.status === "disabled";
  const signIn: SessionPanelRow[] = server.status === "needs-auth" && context.session.controller.mcpCanSignIn
    ? [{ id: `signin:${encodeURIComponent(name)}`, title: mcpSignInLabel(), detail: t("Signs in in your browser · attaches to this session when done"), enabled: true }]
    : [];
  const actions = MCP_ACTIONS.flatMap((action): SessionPanelRow[] => {
    if (off ? action !== "enable" : action === "enable") return [];
    const reach = context.session.controller.mcpReach(action, name);
    if (reach === "none") return [];
    return [{
      id: `act:${action}:${encodeURIComponent(name)}`, title: MCP_ACTION_LABELS[action],
      detail: reach === "live" ? t("Applies to this session now") : t("Applies from the next session"), enabled: true,
    }];
  });
  return { title: `${name} · ${mcpStatusLabel(server.status)}`, rows: [...signIn, ...actions], empty: t("Nothing to do with this server.") };
}

function cliContext(context: PanelContext) {
  return { executable: context.executable, env: context.environment, cwd: context.session.cwd };
}

async function pluginsPanel(context: PanelContext, argument?: string): Promise<SessionPanel> {
  const extras = context.definition.extras;
  if (extras === undefined) return { title: t("Plugins"), rows: [], empty: t("This agent doesn't provide a plugin list.") };
  const plugins = await extras.listPlugins(cliContext(context));
  const rows: SessionPanelRow[] = [];
  const trimmed = argument?.trim() ?? "";
  if (trimmed !== "") {
    rows.push({
      id: `install:${encodeURIComponent(trimmed)}`,
      title: t("Install plugin · {trimmed}", { trimmed }),
      detail: t("Installs with the CLI · applies from the next session"),
      enabled: true,
    });
  }
  for (const plugin of plugins) {
    const meta = [plugin.version, plugin.source, plugin.description].filter((part): part is string => part !== undefined && part !== "").join(" · ");
    rows.push({
      id: `plugin:${encodeURIComponent(plugin.name)}`,
      title: plugin.name,
      ...(meta !== "" ? { detail: meta } : {}),
      trailing: plugin.enabled ? t("On") : t("Off"),
      enabled: true,
    });
  }
  return {
    title: t("Plugins · ⏎ to manage"),
    note: t("You can also install directly with `/plugin <name>`. Changes apply after `/reload-plugins` or from the next session."),
    empty: t("No plugins installed."),
    rows,
  };
}

async function pluginItemPanel(context: PanelContext, row: string): Promise<SessionPanel> {
  const extras = context.definition.extras;
  const name = serverName(row, "plugin:");
  if (extras === undefined || name === undefined) return { title: t("Plugins"), rows: [], empty: t("Couldn't find that plugin.") };
  const plugins = await extras.listPlugins(cliContext(context));
  const plugin = plugins.find((candidate) => candidate.name === name);
  if (plugin === undefined) return { title: t("Plugins"), rows: [], empty: t("Couldn't find that plugin.") };
  const toggleAction: AgentPluginAction = plugin.enabled ? "disable" : "enable";
  const rows: SessionPanelRow[] = [
    {
      id: `act:${toggleAction}:${encodeURIComponent(name)}`,
      title: plugin.enabled ? t("Turn off plugin") : t("Turn on plugin"),
      detail: t("Applies from the next session or after `/reload-plugins`"),
      enabled: true,
    },
    {
      id: `act:uninstall:${encodeURIComponent(name)}`,
      title: t("Delete plugin"),
      detail: t("Removes the plugin from this device"),
      enabled: true,
    },
  ];
  if (plugin.path !== undefined && existsSync(plugin.path)) {
    rows.push({ id: `open:${encodeURIComponent(plugin.path)}`, title: t("Open install folder"), detail: shown(plugin.path, context.home), enabled: true });
  }
  return { title: `${name} · ${plugin.enabled ? t("On") : t("Off")}`, rows, empty: "" };
}

function skillsPanel(context: PanelContext): SessionPanel {
  const extras = context.definition.extras;
  if (extras === undefined) return { title: t("Skills"), rows: [], empty: t("This agent's skill locations are unknown.") };
  const skills = extras.listSkills(roots(context));
  return {
    title: t("Skills · ⏎ opens SKILL.md"),
    empty: t("No skills installed."),
    rows: skills.map((skill, index) => ({
      id: `skill:${index}`,
      title: skill.name,
      ...(skill.description !== undefined ? { detail: skill.description } : { detail: shown(skill.path, context.home) }),
      trailing: skill.source,
      enabled: true,
    })),
  };
}

function hooksPanel(context: PanelContext): SessionPanel {
  const extras = context.definition.extras;
  if (extras === undefined) return { title: t("Hooks"), rows: [], empty: t("This agent's hook settings location is unknown.") };
  const hooks = extras.listHooks(roots(context));
  return {
    title: t("Hooks · ⏎ opens the settings file"),
    note: t("Hooks attached to the agent lifecycle."),
    empty: t("No hooks registered."),
    rows: hooks.map((hook, index) => ({
      id: `hook:${index}`,
      title: `${hook.event}${hook.matcher !== undefined ? ` (${hook.matcher})` : ""}`,
      detail: hook.command,
      trailing: hook.source,
      enabled: true,
    })),
  };
}

async function agentsPanel(context: PanelContext): Promise<SessionPanel> {
  const extras = context.definition.extras;
  if (extras === undefined) return { title: t("Subagents"), rows: [], empty: t("Couldn't read this agent's subagent list.") };
  const agents = await extras.listAgents(cliContext(context), roots(context));
  return {
    title: t("Subagents · ⏎ opens or puts it in the input"),
    empty: t("No subagents defined."),
    rows: agents.map((agent, index) => ({
      id: `agent:${index}`,
      title: agent.name,
      ...(agent.description !== undefined ? { detail: agent.description } : agent.path !== undefined ? { detail: shown(agent.path, context.home) } : {}),
      trailing: agent.source,
      enabled: true,
    })),
  };
}

function sandboxPanel(context: PanelContext): SessionPanel {
  const extras = context.definition.extras;
  if (extras === undefined) return { title: t("Sandbox"), rows: [], empty: t("This agent doesn't support sandbox settings.") };
  const state = extras.sandboxState(roots(context));
  return {
    title: t("Sandbox · ⏎ changes the mode"),
    note: t("Settings file: {path} · a new mode applies from the next session.", { path: shown(state.path, context.home) }),
    empty: "",
    rows: [
      ...state.choices.map((choice) => ({
        id: `mode:${choice.value}`,
        title: choice.label,
        detail: choice.detail,
        ...(choice.value === state.mode ? { trailing: t("Current") } : {}),
        enabled: true,
      })),
      { id: "open", title: t("Open settings file"), detail: shown(state.path, context.home), enabled: true },
    ],
  };
}

async function releaseNotesPanel(context: PanelContext): Promise<SessionPanel> {
  const extras = context.definition.extras;
  if (extras === undefined) return { title: t("Release notes"), rows: [], empty: t("Couldn't read the release notes.") };
  const notes = await extras.releaseNotes(cliContext(context), roots(context));
  return {
    title: notes.version !== undefined
      ? t("Release notes · {version} · ⏎ to copy", { version: notes.version })
      : t("Release notes · ⏎ to copy"),
    empty: t("No release notes."),
    rows: notes.lines.map((line, index) => ({
      id: `note:${index}`,
      title: line.text,
      trailing: line.version,
      enabled: true,
    })),
  };
}

function resolveDirectory(raw: string, home: string, cwd: string): string {
  const trimmed = raw.trim();
  const expanded = trimmed === "~" ? home : trimmed.startsWith("~/") ? join(home, trimmed.slice(2)) : trimmed;
  return isAbsolute(expanded) ? resolve(expanded) : resolve(cwd, expanded);
}

function cdPanel(context: PanelContext, argument?: string): SessionPanel {
  const raw = argument?.trim() ?? "";
  if (raw === "") {
    return {
      title: t("Change working folder"),
      note: t("Current folder: ") + shown(context.session.cwd, context.home),
      empty: t("Add the path to move to · `/cd <path>`"),
      rows: [],
    };
  }
  const target = resolveDirectory(raw, context.home, context.session.cwd);
  let exists = false;
  try { exists = statSync(target).isDirectory(); } catch { exists = false; }
  if (!exists) {
    return {
      title: t("Change working folder"),
      empty: t("Couldn't find the folder · {target}", { target: shown(target, context.home) }),
      rows: [],
    };
  }
  return {
    title: t("Change working folder · {target}", { target: shown(target, context.home) }),
    note: t("A session is tied to its folder, so this moves to a new session that takes over the conversation so far."),
    empty: "",
    rows: [
      { id: `cd:${encodeURIComponent(target)}`, title: t("Trust and move to this folder"), detail: shown(target, context.home), enabled: true },
      { id: "cancel", title: t({ message: "Cancel", context: "git" }), enabled: true },
    ],
  };
}

export async function sessionPanelAction(context: PanelContext, name: SessionPanelName, rowID: string): Promise<SessionPanelResult> {
  const { session, definition } = context;
  switch (name) {
    case "help":
      return rowID.startsWith("cmd:") ? { kind: "insert", text: `/${rowID.slice("cmd:".length)} ` } : { kind: "done" };
    case "memory": {
      const file = definition.places.instructionFiles(roots(context))[Number(rowID.slice("file:".length))];
      if (!rowID.startsWith("file:") || file === undefined) throw new Error(t("Couldn't find that file."));
      if (!existsSync(file.path)) {
        mkdirSync(dirname(file.path), { recursive: true });
        writeFileSync(file.path, "", { flag: "wx" });
      }
      return { kind: "openPath", path: file.path };
    }
    case "permissions": {
      const files = definition.places.settingsFiles(roots(context));
      if (rowID.startsWith("open:")) {
        const file = files[Number(rowID.slice("open:".length))];
        if (file === undefined) throw new Error(t("Couldn't find that settings file."));
        if (!existsSync(file.path)) {
          mkdirSync(dirname(file.path), { recursive: true });
          writeFileSync(file.path, "{}\n", { flag: "wx" });
        }
        return { kind: "openPath", path: file.path };
      }
      const parsed = parseRuleID(rowID);
      const file = parsed === undefined ? undefined : files[parsed.fileIndex];
      if (parsed === undefined || file === undefined) throw new Error(t("Couldn't find that rule."));
      if (rowID.startsWith("rule:")) return { kind: "sub", row: rowID };
      if (rowID.startsWith("add:")) {
        const added = editPermissionRule(file.path, parsed.behavior, parsed.rule, "add");
        session.addNotice({
          kind: "info",
          text: added
            ? t("Added permission rule · {behavior} · {rule}", { behavior: behaviorLabels()[parsed.behavior], rule: parsed.rule })
            : t("Permission rule already exists · {rule}", { rule: parsed.rule }),
        });
        return { kind: "done" };
      }
      editPermissionRule(file.path, parsed.behavior, parsed.rule, "remove");
      session.addNotice({
        kind: "info",
        text: t("Deleted permission rule · {behavior} · {rule}", { behavior: behaviorLabels()[parsed.behavior], rule: parsed.rule }),
      });
      return { kind: "refresh" };
    }
    case "export": {
      const items = session.controller.snapshot.items;
      const now = Date.now();
      const markdown = conversationMarkdown({ title: session.title(), cwd: session.cwd, exportedAt: now, items });
      if (rowID === "copy") {
        session.addNotice({ kind: "info", text: t("Copied the conversation to the clipboard as Markdown.") });
        return { kind: "copy", text: markdown };
      }
      const directory = join(context.home, "Downloads");
      mkdirSync(directory, { recursive: true });
      const path = join(directory, exportFileName(session.title(), now));
      writeFileSync(path, markdown);
      session.addNotice({ kind: "info", text: t("Exported the conversation · {path}", { path }) });
      return { kind: "done" };
    }
    case "mcp": {
      if (rowID.startsWith("server:")) return { kind: "sub", row: rowID };
      if (rowID.startsWith("signin:")) {
        const name = serverName(rowID, "signin:");
        if (name === undefined) throw new Error(t("Couldn't find that server."));
        const opened = await session.controller.mcpSignIn(name);
        if (opened.url === undefined) return { kind: "refresh" };
        const opens = /^https:\/\//i.test(opened.url);
        const after = opened.reconnects
          ? t("It attaches to this session once you finish signing in.")
          : t("After you connect, choose \"{reconnect}\" in /mcp.", { reconnect: MCP_ACTION_LABELS.reconnect });
        session.addNotice({
          kind: "info",
          text: opens
            ? t("MCP server {name} · Sign in in your browser. {after}", { name, after })
            : t("MCP server {name} · Copied the sign-in URL to the clipboard. Paste it into your browser. {after}", { name, after }),
        });
        return opens ? { kind: "openURL", url: opened.url } : { kind: "copy", text: opened.url };
      }
      const match = /^act:([a-z]+):(.*)$/.exec(rowID);
      const action = match === null ? undefined : (MCP_ACTIONS as readonly string[]).includes(match[1]!) ? match[1] as McpAction : undefined;
      const name = match === null ? undefined : serverName(`server:${match[2]}`, "server:");
      if (action === undefined || name === undefined) throw new Error(t("Couldn't find that server."));
      if (await session.controller.mcpAct(action, name) === "next-session") {
        session.addNotice({
          kind: "info",
          text: t("MCP server {name} · {action}. Applies from the next session.", { name, action: MCP_ACTION_LABELS[action] }),
        });
      }
      return { kind: "refresh" };
    }
    case "plugins": {
      const extras = definition.extras;
      if (extras === undefined) throw new Error(t("This agent can't manage plugins."));
      if (rowID.startsWith("plugin:")) return { kind: "sub", row: rowID };
      if (rowID.startsWith("open:")) {
        const path = serverName(rowID, "open:");
        if (path === undefined) throw new Error(t("Couldn't find that path."));
        return { kind: "openPath", path };
      }
      if (rowID.startsWith("install:")) {
        const target = serverName(rowID, "install:");
        if (target === undefined) throw new Error(t("The plugin name to install is empty."));
        const { argv } = extras.pluginAction("install", target);
        const result = await context.runner.run(context.executable, argv, { currentDirectory: session.cwd, environment: { ...context.environment }, timeout: 60 });
        if (result.exitCode !== 0) throw new Error((result.stderr || result.stdout).trim().split("\n").at(-1) ?? t("Couldn't install the plugin."));
        session.addNotice({
          kind: "info",
          text: t("Installed plugin · {target}. Load it now with `/reload-plugins`.", { target }),
        });
        return { kind: "done" };
      }
      const match = /^act:(enable|disable|uninstall):(.*)$/.exec(rowID);
      const action = match?.[1] as AgentPluginAction | undefined;
      const target = match === null ? undefined : serverName(`plugin:${match[2]}`, "plugin:");
      if (action === undefined || target === undefined) throw new Error(t("Couldn't find that plugin."));
      const { argv } = extras.pluginAction(action, target);
      const result = await context.runner.run(context.executable, argv, { currentDirectory: session.cwd, environment: { ...context.environment }, timeout: 60 });
      if (result.exitCode !== 0) throw new Error((result.stderr || result.stdout).trim().split("\n").at(-1) ?? t("The plugin command failed."));
      const actionLabel = action === "enable" ? "켰습니다" : action === "disable" ? "껐습니다" : "지웠습니다";
      const actionDone = action === "enable" ? "Turned on" : action === "disable" ? "Turned off" : "Deleted";
      session.addNotice({
        kind: "info",
        text: t("{actionDone} plugin {target}. Applies after `/reload-plugins` or from the next session.", { actionDone, target, actionLabel }),
      });
      return { kind: "refresh" };
    }
    case "skills": {
      const extras = definition.extras;
      const skill = extras?.listSkills(roots(context))[Number(rowID.slice("skill:".length))];
      if (!rowID.startsWith("skill:") || skill === undefined) throw new Error(t("Couldn't find that skill."));
      return { kind: "openPath", path: skill.path };
    }
    case "hooks": {
      const extras = definition.extras;
      const hook = extras?.listHooks(roots(context))[Number(rowID.slice("hook:".length))];
      if (!rowID.startsWith("hook:") || hook === undefined) throw new Error(t("Couldn't find that hook."));
      return { kind: "openPath", path: hook.path };
    }
    case "agents": {
      const extras = definition.extras;
      const agent = (await extras?.listAgents(cliContext(context), roots(context)))?.[Number(rowID.slice("agent:".length))];
      if (!rowID.startsWith("agent:") || agent === undefined) throw new Error(t("Couldn't find that subagent."));
      if (agent.path !== undefined && existsSync(agent.path)) return { kind: "openPath", path: agent.path };
      return { kind: "insert", text: `@${agent.name} ` };
    }
    case "sandbox": {
      const extras = definition.extras;
      if (extras === undefined) throw new Error(t("This agent doesn't support sandbox settings."));
      const state = extras.sandboxState(roots(context));
      if (rowID === "open") {
        if (!existsSync(state.path)) {
          mkdirSync(dirname(state.path), { recursive: true });
          writeFileSync(state.path, "{}\n", { flag: "wx" });
        }
        return { kind: "openPath", path: state.path };
      }
      if (!rowID.startsWith("mode:")) return { kind: "done" };
      const mode = rowID.slice("mode:".length);
      const choice = state.choices.find((candidate) => candidate.value === mode);
      if (choice === undefined) throw new Error(t("Unknown sandbox mode."));
      extras.setSandboxMode(roots(context), mode);
      session.addNotice({
        kind: "info",
        text: t("Changed the sandbox to \"{label}\" · applies from the next session.", { label: choice.label }),
      });
      return { kind: "refresh" };
    }
    case "releaseNotes": {
      const panel = await releaseNotesPanel(context);
      const row = panel.rows.find((candidate) => candidate.id === rowID);
      return row === undefined ? { kind: "done" } : { kind: "copy", text: `${row.trailing ? `[${row.trailing}] ` : ""}${row.title}` };
    }
    case "cd": {
      if (!rowID.startsWith("cd:")) return { kind: "done" };
      const target = serverName(rowID, "cd:");
      if (target === undefined) throw new Error(t("Couldn't find the folder to move to."));
      session.requestChangeCwd(target);
      return { kind: "done" };
    }
  }
}
