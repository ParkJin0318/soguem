import { closeSync, openSync, readdirSync, readSync, statSync } from "node:fs";
import { join } from "node:path";
import { jarr, jbool, jget, jstr, parseJSON, type JSONValue } from "../../shared/session/json-value.ts";
import { eachLine, type SessionRecord, type SessionRecordTranscript, type SessionRecordTurn, type SessionRecords } from "../agents/session-records.ts";
import { titleOfFile } from "./history.ts";
import { COMMAND_ARGS, COMMAND_NAME, INTERRUPTED_PREFIX, MACHINE_PREFIXES } from "./human-turn.ts";

const TEMP_DIRECTORY = /^-(?:private-)?var-folders-.+?-T-/;
const SYSTEM_REMINDER = /<system-reminder>[\s\S]*?<\/system-reminder>/g;
const BASH_INPUT = /^<bash-input>([\s\S]*?)<\/bash-input>$/;
const IMAGE_LINE = /^\[Image(?:[: #][^\]]*)?\]$/;
const CWD_FIELD = /"cwd":("(?:[^"\\]|\\.)*")/;

export function claudeHumanText(content: JSONValue | undefined): string | undefined {
  const raw = typeof content === "string" ? content
    : (jarr(content) ?? []).flatMap((block) => (jstr(jget(block, "type")) === "text" ? [jstr(jget(block, "text")) ?? ""] : [])).join("\n");
  let text = raw.trim();
  if (text === "" || text.startsWith(INTERRUPTED_PREFIX) || MACHINE_PREFIXES.some((prefix) => text.startsWith(prefix))) return undefined;
  const command = COMMAND_NAME.exec(text);
  if (command !== null) {
    const args = COMMAND_ARGS.exec(text)?.[1]?.trim() ?? "";
    return `${command[1]!.trim()}${args === "" ? "" : ` ${args}`}`;
  }
  text = text.replace(SYSTEM_REMINDER, "").trim();
  const bash = BASH_INPUT.exec(text);
  if (bash !== null) return `! ${bash[1]!.trim()}`;
  text = text.split("\n").filter((line) => !IMAGE_LINE.test(line.trim())).join("\n").trim();
  return text === "" ? undefined : text;
}

function replyText(content: JSONValue | undefined): string {
  if (typeof content === "string") return content;
  return (jarr(content) ?? []).flatMap((block) => (jstr(jget(block, "type")) === "text" ? [jstr(jget(block, "text")) ?? ""] : [])).join("\n").trim();
}

export class ClaudeRecordReader {
  private customTitle: string | undefined;
  private aiTitle: string | undefined;
  private firstPrompt: string | undefined;
  private cwd: string | undefined;
  private relocated: string | undefined;
  private startedAt: string | undefined;
  private endedAt: string | undefined;
  private readonly turns: SessionRecordTurn[] = [];

  line(line: string): void {
    const kind = line.includes(`"type":"user"`) ? "user" : line.includes(`"type":"assistant"`) ? "assistant"
      : line.includes(`"ai-title"`) || line.includes(`"custom-title"`) || line.includes(`"relocated"`) ? "meta" : undefined;
    if (kind === undefined) return;
    if (kind === "assistant" && !line.includes(`"type":"text"`)) return;
    if (kind === "user" && line.includes(`"tool_use_id"`) && !line.includes(`"type":"text"`)) return;
    const json = parseJSON(line);
    if (json === undefined) return;
    const type = jstr(jget(json, "type"));
    if (type === "ai-title") {
      this.aiTitle = jstr(jget(json, "aiTitle")) || this.aiTitle;
      return;
    }
    if (type === "custom-title") {
      this.customTitle = jstr(jget(json, "customTitle")) || this.customTitle;
      return;
    }
    if (type === "relocated") {
      this.relocated = jstr(jget(json, "relocatedCwd")) || this.relocated;
      return;
    }
    if (type !== "user" && type !== "assistant") return;
    if (jbool(jget(json, "isSidechain")) === true) return;
    const at = jstr(jget(json, "timestamp"));
    if (at !== undefined) {
      this.startedAt ??= at;
      this.endedAt = at;
    }
    this.cwd ??= jstr(jget(json, "cwd"));
    if (type === "assistant") {
      if (jstr(jget(json, "message", "model")) === "<synthetic>") return;
      const text = replyText(jget(json, "message", "content"));
      if (text === "") return;
      const turn = this.turns.at(-1) ?? this.pushTurn({ human: "", reply: "" });
      turn.reply = turn.reply === "" ? text : `${turn.reply}\n\n${text}`;
      return;
    }
    if (jbool(jget(json, "isMeta")) === true || jbool(jget(json, "isCompactSummary")) === true || jbool(jget(json, "isVisibleInTranscriptOnly")) === true) return;
    const origin = jstr(jget(json, "origin", "kind"));
    if (origin !== undefined && origin !== "human") return;
    const text = claudeHumanText(jget(json, "message", "content"));
    if (text === undefined) return;
    this.firstPrompt ??= text.split("\n")[0]!.slice(0, 80);
    this.pushTurn({ ...(at !== undefined ? { at } : {}), human: text, reply: "" });
  }

  private pushTurn(turn: SessionRecordTurn): SessionRecordTurn {
    this.turns.push(turn);
    return turn;
  }

  transcript(): SessionRecordTranscript {
    const title = this.customTitle ?? this.aiTitle ?? this.firstPrompt;
    const cwd = this.relocated ?? this.cwd;
    return {
      turns: this.turns.filter((turn) => turn.human !== ""),
      ...(title !== undefined ? { title } : {}), ...(cwd !== undefined ? { cwd } : {}),
      ...(this.startedAt !== undefined ? { startedAt: this.startedAt } : {}), ...(this.endedAt !== undefined ? { endedAt: this.endedAt } : {}),
    };
  }
}

function headCwd(path: string): string | undefined {
  let descriptor: number;
  try {
    descriptor = openSync(path, "r");
  } catch {
    return undefined;
  }
  try {
    const head = Buffer.alloc(64 * 1024);
    const read = readSync(descriptor, head, 0, head.length, 0);
    const match = CWD_FIELD.exec(head.subarray(0, read).toString("utf8"));
    const value = match === null ? undefined : parseJSON(match[1]!);
    return typeof value === "string" && value !== "" ? value : undefined;
  } catch {
    return undefined;
  } finally {
    closeSync(descriptor);
  }
}

export function claudeSessionRecords(options: { home: string; root?: string }): SessionRecords {
  const root = options.root ?? join(options.home, ".claude", "projects");
  return {
    list(since) {
      const found = new Map<string, SessionRecord>();
      let directories: string[];
      try {
        directories = readdirSync(root);
      } catch {
        return [];
      }
      for (const directory of directories) {
        if (directory.startsWith(".") || TEMP_DIRECTORY.test(directory)) continue;
        let names: string[];
        try {
          names = readdirSync(join(root, directory));
        } catch {
          continue;
        }
        for (const name of names) {
          if (name.startsWith(".") || !name.endsWith(".jsonl")) continue;
          const path = join(root, directory, name);
          try {
            const stats = statSync(path);
            if (!stats.isFile() || stats.mtimeMs < since) continue;
            const ref = name.slice(0, -".jsonl".length);
            const known = found.get(ref);
            if (known !== undefined && known.modifiedAt >= stats.mtimeMs) continue;
            found.set(ref, { ref, path, directory, modifiedAt: stats.mtimeMs, size: stats.size });
          } catch {
          }
        }
      }
      return [...found.values()];
    },
    head(record) {
      const cwd = headCwd(record.path);
      const title = titleOfFile(record.path);
      return { ...(title !== undefined ? { title } : {}), ...(cwd !== undefined ? { cwd } : {}) };
    },
    async read(record) {
      const reader = new ClaudeRecordReader();
      await eachLine(record.path, (line) => reader.line(line));
      return reader.transcript();
    },
  };
}
