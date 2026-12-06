import type { PermissionRequest } from "./agent-protocol.ts";
import { USER_SHELL_TOOL, newToolCall, type ToolCall } from "./conversation-model.ts";
import { GENERATED_UI_TOOL, TABLE_TOOL, genuiToolName } from "./generated-ui.ts";
import { UPDATE_PLAN_FULL_NAME, WRAP_UP_FULL_NAME } from "./turn-box.ts";
import { DISMISS_TASK_FULL_NAME, SPAWN_TASK_FULL_NAME } from "./spawn-task.ts";
import { CONSULT_FULL_NAME, DELEGATE_FULL_NAME, STOP_WORKER_FULL_NAME } from "./delegate.ts";
import { agentLabel, isAgentKind } from "./agent-protocol.ts";
import { jget, jstr } from "./json-value.ts";
import { ToolPresentation, type DiffLine } from "./tool-presentation.ts";
import { lastPathComponent, prefixCharacters, splitOmittingEmpty, trimWhitespaces, trimWhitespacesAndNewlines } from "../strings.ts";
import { t } from "../i18n.ts";

export type ToolDisplayBody =
  | "shell" | "diff" | "read" | "search" | "tasks" | "web" | "generic" | "generatedUI" | "table"
  | "wrapUp"
  | "taskChip"
  | "workerChip";

export interface ToolDisplay {
  icon: string;
  verb: string;
  target?: string;
  body: ToolDisplayBody;
  isExploration: boolean;
  expandsByDefault: boolean;
  badge?: string;
}

function callPath(call: ToolCall): string | undefined {
  return call.diffs?.[0]?.path ?? call.locations?.[0]?.path ?? ToolPresentation.filePath(call.input, call.facts);
}

function callLine(call: ToolCall): number | undefined {
  const path = callPath(call);
  const line = call.locations?.find((location) => location.path === path)?.line;
  return line !== undefined && line > 1 ? line : undefined;
}

function display(call: ToolCall): ToolDisplay {
  const input = call.input;
  const path = callPath(call);
  const fileName = path === undefined ? undefined : lastPathComponent(path);
  switch (call.name) {
    case USER_SHELL_TOOL:
      return {
        icon: "terminal", verb: t("You ran"), target: firstLine(jstr(jget(input, "command")) ?? ""),
        body: "shell", isExploration: false, expandsByDefault: true,
      };
    case UPDATE_PLAN_FULL_NAME:
      return { icon: "checklist", verb: t("Update tasks"), body: "tasks", isExploration: true, expandsByDefault: false };
    case WRAP_UP_FULL_NAME:
      return { icon: "flag.checkered", verb: t("Next step"), body: "wrapUp", isExploration: false, expandsByDefault: true };
    case SPAWN_TASK_FULL_NAME:
      return { icon: "sparkles", verb: t("Suggest new task"), target: jstr(jget(input, "title")), body: "taskChip", isExploration: false, expandsByDefault: true };
    case DISMISS_TASK_FULL_NAME:
      return { icon: "checklist", verb: t("Withdraw task suggestion"), body: "generic", isExploration: true, expandsByDefault: false };
    case DELEGATE_FULL_NAME:
      return { icon: "person.2", verb: t("Delegate"), target: jstr(jget(input, "title")), body: "workerChip", isExploration: false, expandsByDefault: true };
    case STOP_WORKER_FULL_NAME:
      return { icon: "stop.circle", verb: t("Stop delegated work"), body: "generic", isExploration: false, expandsByDefault: false };
    case CONSULT_FULL_NAME: {
      const asked = jstr(jget(input, "agent"));
      return {
        icon: "bubble.left.and.bubble.right", verb: isAgentKind(asked) ? t("Ask {asked}", { asked: agentLabel(asked) }) : t("Ask another agent"),
        target: firstLine(jstr(jget(input, "prompt")) ?? ""), body: "generic", isExploration: false, expandsByDefault: false,
      };
    }
    default:
      break;
  }
  const generated = genuiToolName(call.name);
  if (generated === GENERATED_UI_TOOL) {
    return { icon: "sparkles", verb: t("Generate UI"), body: "generatedUI", isExploration: false, expandsByDefault: true };
  }
  if (generated === TABLE_TOOL) {
    return { icon: "tablecells", verb: t("Table"), target: jstr(jget(input, "title")), body: "table", isExploration: false, expandsByDefault: true };
  }
  if (call.subagent !== undefined) {
    return {
      icon: "brain", verb: firstLine(call.subagent.task ?? "") ?? call.title ?? t({ message: "Subagent", context: "tool-catalog" }),
      body: call.diffs !== undefined ? "diff" : "generic", isExploration: false, expandsByDefault: false,
    };
  }
  switch (call.kind) {
    case "execute": {
      const command = ToolPresentation.command(input, call.facts) ?? "";
      const readOnly = isReadOnlyShell(command);
      return {
        icon: "terminal", verb: readOnly ? t("Check") : t("Run"),
        target: jstr(jget(input, "description")) ?? firstLine(command) ?? call.title,
        body: "shell", isExploration: readOnly, expandsByDefault: false,
      };
    }
    case "read":
      return { icon: "doc.text", verb: t("Read"), target: fileName ?? call.title, body: "read", isExploration: true, expandsByDefault: false };
    case "edit":
      return {
        icon: "pencil", verb: call.diffs?.[0]?.oldText === undefined && call.diffs !== undefined ? t("Write") : t("Edit"),
        target: fileName ?? call.title, body: call.diffs !== undefined ? "diff" : "generic",
        isExploration: false, expandsByDefault: call.diffs !== undefined, ...badgeOf(call),
      };
    case "delete":
      return { icon: "trash", verb: t({ message: "Delete", context: "meetings" }), target: fileName ?? call.title, body: "generic", isExploration: false, expandsByDefault: false };
    case "move":
      return { icon: "arrow.right.doc.on.clipboard", verb: t({ message: "Move", context: "tool-catalog" }), target: fileName ?? call.title, body: "generic", isExploration: false, expandsByDefault: false };
    case "search":
      return {
        icon: "magnifyingglass", verb: t("Search"), target: ToolPresentation.summary(call.name, input, call.facts) ?? call.title,
        body: "search", isExploration: true, expandsByDefault: false,
      };
    case "fetch": {
      const url = ToolPresentation.url(input, call.facts);
      return {
        icon: "globe", verb: url !== undefined ? t("Fetch") : t("Web search"), target: host(url) ?? ToolPresentation.summary(call.name, input, call.facts) ?? call.title,
        body: "web", isExploration: true, expandsByDefault: false,
      };
    }
    case "think":
      return { icon: "brain", verb: call.title ?? t("Thinking"), body: "generic", isExploration: false, expandsByDefault: false };
    case "switch_mode":
      return { icon: "list.bullet.clipboard", verb: t("Switch mode"), target: call.title, body: "generic", isExploration: false, expandsByDefault: false };
    default: {
      const mcp = call.name.startsWith("mcp__");
      return {
        icon: mcp ? "puzzlepiece.extension" : "wrench",
        verb: mcp ? ToolPresentation.title(call.name) : (call.title ?? call.name),
        target: mcp ? ToolPresentation.summary(call.name, input, call.facts) : undefined,
        body: call.diffs !== undefined ? "diff" : "generic", isExploration: false, expandsByDefault: false,
      };
    }
  }
}

function requestHead(request: PermissionRequest): { verb: string; target?: string } {
  const shown = display(newToolCall({
    toolUseID: request.toolUseID, name: request.toolName, input: request.input,
    ...(request.kind !== undefined ? { kind: request.kind } : {}),
    ...(request.title !== undefined ? { title: request.title } : {}),
    ...(request.diffs !== undefined ? { diffs: request.diffs } : {}),
    ...(request.facts !== undefined ? { facts: request.facts } : {}),
  }));
  return { verb: shown.verb, ...(shown.target !== undefined && shown.target !== "" ? { target: shown.target } : {}) };
}

function badgeOf(call: ToolCall): { badge?: string } {
  const badge = diffBadge(call);
  return badge === undefined ? {} : { badge };
}

function isAnswerBody(call: ToolCall): boolean {
  const generated = genuiToolName(call.name);
  return generated === GENERATED_UI_TOOL || generated === TABLE_TOOL || call.name === WRAP_UP_FULL_NAME || call.name === SPAWN_TASK_FULL_NAME
    || call.name === DELEGATE_FULL_NAME;
}

const READ_ONLY_COMMANDS: ReadonlySet<string> = new Set([
  "ls", "cat", "head", "tail", "rg", "grep", "find", "wc", "pwd", "which", "tree", "file", "stat",
  "du", "less", "bat", "fd", "jq", "sort", "uniq", "cut", "diff", "date", "env", "echo", "realpath",
]);
const READ_ONLY_GIT_SUBCOMMANDS: ReadonlySet<string> = new Set([
  "status", "log", "diff", "show", "branch", "rev-parse", "ls-files", "blame", "remote", "describe",
]);

function isReadOnlyShell(command: string): boolean {
  const trimmed = trimWhitespacesAndNewlines(command);
  if (trimmed === "" || trimmed.includes(">") || trimmed.includes("`") || trimmed.includes("$(")) return false;
  const segments = trimmed.split(/[|;&\n]/).map(trimWhitespaces).filter((segment) => segment !== "");
  if (segments.length === 0) return false;
  return segments.every((segment) => {
    const words = splitOmittingEmpty(segment, " ");
    while (words[0] === "rtk" || words[0] === "proxy") words.shift();
    const head = words[0];
    if (head === undefined) return true;
    if (head === "cd") return true;
    if (head === "git") return words.length > 1 && READ_ONLY_GIT_SUBCOMMANDS.has(words[1]!);
    if (head === "sed") return words.includes("-n") && !words.includes("-i");
    return READ_ONLY_COMMANDS.has(lastPathComponent(head));
  });
}

function firstLine(text: string): string | undefined {
  const line = splitOmittingEmpty(text, "\n")[0];
  return line === undefined ? undefined : prefixCharacters(line, 120);
}

function host(url: string | undefined): string | undefined {
  if (url === undefined) return url;
  try {
    const parsed = new URL(url);
    return parsed.hostname === "" ? url : parsed.hostname;
  } catch {
    return url;
  }
}

function diffBadge(call: ToolCall): string | undefined {
  const stats = diffStats(call);
  return stats === undefined ? undefined : `+${stats.added} −${stats.removed}`;
}

function diffStats(call: ToolCall): { added: number; removed: number } | undefined {
  const lines = diffLines(call);
  if (lines === undefined || lines.length === 0) return undefined;
  return {
    added: lines.filter((line) => line.kind === "added").length,
    removed: lines.filter((line) => line.kind === "removed").length,
  };
}

function diffLines(call: ToolCall): DiffLine[] | undefined {
  return ToolPresentation.diff(call.diffs);
}

function editedPath(call: ToolCall): string | undefined {
  return call.kind === "edit" || call.diffs !== undefined ? callPath(call) : undefined;
}

export const ToolCatalog = { display, requestHead, isAnswerBody, isReadOnlyShell, diffStats, diffLines, editedPath, callPath, callLine };
