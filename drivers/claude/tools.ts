import { realpathSync } from "node:fs";
import { isAbsolute, relative } from "node:path";
import type { PlanEntry, SubagentLaunch, ToolDiff, ToolImage, ToolKind, ToolLocation } from "../../shared/session/agent-protocol.ts";
import { jarr, jget, jint, jobj, jstr, type JSONValue } from "../../shared/session/json-value.ts";

export interface ToolFacts {
  kind: ToolKind;
  title: string;
  locations?: ToolLocation[];
  diffs?: ToolDiff[];
  subagent?: SubagentLaunch;
}

function subagentLaunch(input: JSONValue | undefined): SubagentLaunch {
  const type = text(input, "subagent_type");
  const prompt = text(input, "prompt");
  const task = text(input, "description") ?? prompt?.trim().split("\n")[0];
  const model = text(input, "model");
  return {
    ...(type !== undefined ? { type } : {}), ...(task !== undefined && task !== "" ? { task } : {}),
    ...(prompt !== undefined ? { prompt } : {}), ...(model !== undefined ? { model } : {}),
  };
}

export const PLAN_TOOLS: ReadonlySet<string> = new Set(["TodoWrite", "TaskCreate", "TaskUpdate", "TaskList", "TaskGet"]);

const REAL_PATHS = new Map<string, string>();

function realCwd(cwd: string): string {
  let real = REAL_PATHS.get(cwd);
  if (real === undefined) {
    try {
      real = realpathSync(cwd);
    } catch {
      real = cwd;
    }
    REAL_PATHS.set(cwd, real);
  }
  return real;
}

function displayPath(path: string, cwd: string): string {
  if (!isAbsolute(path) || cwd === "") return path;
  for (const base of [cwd, realCwd(cwd)]) {
    const inside = relative(base, path);
    if (inside !== "" && !inside.startsWith("..")) return inside;
  }
  return path;
}

function text(input: JSONValue | undefined, key: string): string | undefined {
  const value = jstr(jget(input, key));
  return value === undefined || value === "" ? undefined : value;
}

function grepTitle(input: JSONValue | undefined): string {
  let label = "grep";
  if (jget(input, "-i") === true) label += " -i";
  if (jget(input, "-n") === true) label += " -n";
  for (const flag of ["-A", "-B", "-C"]) {
    const value = jint(jget(input, flag));
    if (value !== undefined) label += ` ${flag} ${value}`;
  }
  const mode = text(input, "output_mode");
  if (mode === "files_with_matches") label += " -l";
  else if (mode === "count") label += " -c";
  const head = jint(jget(input, "head_limit"));
  if (head !== undefined) label += ` | head -${head}`;
  const glob = text(input, "glob");
  if (glob !== undefined) label += ` --include="${glob}"`;
  const type = text(input, "type");
  if (type !== undefined) label += ` --type=${type}`;
  const pattern = text(input, "pattern");
  if (pattern !== undefined) label += ` "${pattern}"`;
  const path = text(input, "path");
  if (path !== undefined) label += ` ${path}`;
  return label;
}

export function toolFacts(name: string, input: JSONValue | undefined, cwd: string): ToolFacts {
  switch (name) {
    case "Read": {
      const path = text(input, "file_path");
      const offset = jint(jget(input, "offset"));
      const limit = jint(jget(input, "limit"));
      const range = limit !== undefined && limit > 0 ? ` (${offset ?? 1} - ${(offset ?? 1) + limit - 1})` : offset !== undefined ? ` (from line ${offset})` : "";
      return {
        kind: "read", title: `Read ${path === undefined ? "File" : displayPath(path, cwd)}${range}`,
        ...(path !== undefined ? { locations: [{ path, line: Math.max(offset ?? 1, 1) }] } : {}),
      };
    }
    case "Write": {
      const path = text(input, "file_path");
      const content = jstr(jget(input, "content"));
      return {
        kind: "edit", title: path === undefined ? "Write" : `Write ${displayPath(path, cwd)}`,
        ...(path !== undefined ? { locations: [{ path }] } : {}),
        ...(path !== undefined && content !== undefined ? { diffs: [{ path, newText: content }] } : {}),
      };
    }
    case "Edit": {
      const path = text(input, "file_path");
      const oldText = jstr(jget(input, "old_string"));
      const newText = jstr(jget(input, "new_string"));
      return {
        kind: "edit", title: path === undefined ? "Edit" : `Edit ${displayPath(path, cwd)}`,
        ...(path !== undefined ? { locations: [{ path }] } : {}),
        ...(path !== undefined && (oldText !== undefined || newText !== undefined)
          ? { diffs: [{ path, newText: newText ?? "", ...(oldText !== undefined && oldText !== "" ? { oldText } : {}) }] } : {}),
      };
    }
    case "NotebookEdit": {
      const path = text(input, "notebook_path");
      return { kind: "edit", title: path === undefined ? "Edit notebook" : `Edit ${displayPath(path, cwd)}`, ...(path !== undefined ? { locations: [{ path }] } : {}) };
    }
    case "Bash":
    case "PowerShell":
      return { kind: "execute", title: text(input, "command") ?? "Terminal" };
    case "Monitor":
      return { kind: "execute", title: text(input, "command") ?? text(input, "description") ?? "Monitor" };
    case "Glob": {
      const path = text(input, "path");
      const pattern = text(input, "pattern");
      return {
        kind: "search", title: ["Find", path, pattern].filter((part) => part !== undefined).join(" "),
        ...(path !== undefined ? { locations: [{ path }] } : {}),
      };
    }
    case "Grep":
      return { kind: "search", title: grepTitle(input) };
    case "ToolSearch":
      return { kind: "search", title: `Tools ${text(input, "query") ?? ""}`.trim() };
    case "WebFetch": {
      const url = text(input, "url");
      return { kind: "fetch", title: url === undefined ? "Fetch" : `Fetch ${url}` };
    }
    case "WebSearch": {
      const query = text(input, "query");
      return { kind: "fetch", title: query === undefined ? "Web search" : `Search "${query}"` };
    }
    case "Agent":
    case "Task":
      return { kind: "think", title: text(input, "description") ?? "Task", subagent: subagentLaunch(input) };
    case "Skill":
      return { kind: "other", title: `Skill ${text(input, "skill") ?? ""}`.trim() };
    case "ExitPlanMode":
      return { kind: "switch_mode", title: "Ready to code?" };
    case "EnterPlanMode":
      return { kind: "switch_mode", title: "Enter plan mode" };
    default:
      return { kind: "other", title: name };
  }
}

export function contentText(content: JSONValue | undefined): string | undefined {
  if (typeof content === "string") return content;
  const blocks = jarr(content);
  if (blocks === undefined) return undefined;
  const texts = blocks.flatMap((block) => {
    if (jstr(jget(block, "type")) !== "text") return [];
    const value = jstr(jget(block, "text"));
    return value === undefined ? [] : [value];
  });
  return texts.length === 0 ? undefined : texts.join("\n");
}

export function toolResultText(name: string, content: JSONValue | undefined, structured: JSONValue | undefined): string | undefined {
  if (name === "Bash" || name === "PowerShell") {
    const stdout = jstr(jget(structured, "stdout"));
    const stderr = jstr(jget(structured, "stderr"));
    if (stdout !== undefined && stderr !== undefined && jget(structured, "isImage") !== true && jget(structured, "backgroundTaskId") === undefined) {
      const parts = [stdout, stderr].filter((part) => part !== "");
      if (jget(structured, "interrupted") === true) parts.push("[Command was aborted before completion]");
      const persisted = jstr(jget(structured, "persistedOutputPath"));
      if (persisted !== undefined) parts.push(`[Output truncated: full output saved to ${persisted}]`);
      return parts.join("\n");
    }
  }
  return contentText(content);
}

export function toolResultImages(content: JSONValue | undefined): ToolImage[] {
  return (jarr(content) ?? []).flatMap((block): ToolImage[] => {
    if (jstr(jget(block, "type")) !== "image" || jstr(jget(block, "source", "type")) !== "base64") return [];
    const data = jstr(jget(block, "source", "data"));
    const mediaType = jstr(jget(block, "source", "media_type"));
    return data === undefined || data === "" || mediaType === undefined ? [] : [{ mediaType, data }];
  });
}

export function withoutImageBody(structured: JSONValue | undefined): JSONValue | undefined {
  const root = jobj(structured);
  const file = jobj(jget(structured, "file"));
  if (root === undefined || file === undefined || typeof file.base64 !== "string") return structured;
  const { base64: _body, ...rest } = file;
  return { ...root, file: rest };
}

interface TaskState {
  subject: string;
  status: PlanEntry["status"];
  activeForm?: string;
}

const PLAN_STATUSES: ReadonlySet<string> = new Set(["pending", "in_progress", "completed"]);

function planStatus(value: string | undefined): PlanEntry["status"] {
  return value !== undefined && PLAN_STATUSES.has(value) ? value as PlanEntry["status"] : "pending";
}

function todoEntries(input: JSONValue | undefined): PlanEntry[] {
  return (jarr(jget(input, "todos")) ?? []).flatMap((todo): PlanEntry[] => {
    const status = planStatus(jstr(jget(todo, "status")));
    const content = (status === "in_progress" ? jstr(jget(todo, "activeForm")) : undefined) ?? jstr(jget(todo, "content"));
    return content === undefined || content.trim() === "" ? [] : [{ content, status }];
  });
}

export class ClaudePlan {
  private readonly tasks = new Map<string, TaskState>();
  private readonly creating = new Map<string, JSONValue>();

  toolUse(name: string, id: string, input: JSONValue | undefined): PlanEntry[] | undefined {
    switch (name) {
      case "TodoWrite":
        return todoEntries(input);
      case "TaskCreate":
        this.creating.set(id, input ?? {});
        return undefined;
      case "TaskUpdate": {
        const taskID = jstr(jget(input, "taskId"));
        if (taskID === undefined) return undefined;
        const status = jstr(jget(input, "status"));
        if (status === "deleted") {
          this.tasks.delete(taskID);
          return this.entries();
        }
        const existing = this.tasks.get(taskID);
        const subject = jstr(jget(input, "subject")) ?? existing?.subject;
        if (subject === undefined) return undefined;
        const activeForm = jstr(jget(input, "activeForm")) ?? existing?.activeForm;
        this.tasks.set(taskID, { subject, status: status === undefined ? existing?.status ?? "pending" : planStatus(status), ...(activeForm !== undefined ? { activeForm } : {}) });
        return this.entries();
      }
      default:
        return undefined;
    }
  }

  toolResult(id: string, content: JSONValue | undefined, structured: JSONValue | undefined): PlanEntry[] | undefined {
    const input = this.creating.get(id);
    if (input === undefined) return undefined;
    this.creating.delete(id);
    const taskID = jstr(jget(structured, "task", "id")) ?? /^Task #(\S+) created successfully/.exec(contentText(content)?.trim() ?? "")?.[1];
    const subject = jstr(jget(structured, "task", "subject")) ?? jstr(jget(input, "subject"));
    if (taskID === undefined || subject === undefined) return undefined;
    const activeForm = jstr(jget(input, "activeForm"));
    this.tasks.set(taskID, { subject, status: "pending", ...(activeForm !== undefined ? { activeForm } : {}) });
    return this.entries();
  }

  private entries(): PlanEntry[] {
    return [...this.tasks.values()].map((task) => ({
      content: task.status === "in_progress" && task.activeForm !== undefined ? task.activeForm : task.subject, status: task.status,
    }));
  }
}

export function inputObject(input: JSONValue | undefined): JSONValue {
  return jobj(input) ?? {};
}
