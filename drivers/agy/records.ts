import { existsSync, statSync } from "node:fs";
import { join } from "node:path";
import { jget, jstr, parseJSON } from "../../shared/session/json-value.ts";
import { lastPathComponent } from "../../shared/strings.ts";
import {
  TEMP_CWD, eachLine, type SessionRecord, type SessionRecordTranscript, type SessionRecordTurn, type SessionRecords,
} from "../agents/session-records.ts";
import { agyWorkspacePaths } from "./history.ts";
import { openAgySummaries } from "./summaries-db.ts";

const USER_REQUEST = /<USER_REQUEST>\s*([\s\S]*?)\s*<\/USER_REQUEST>/;
const META_BLOCKS = /<(?:ADDITIONAL_METADATA|USER_SETTINGS_CHANGE)>[\s\S]*?<\/(?:ADDITIONAL_METADATA|USER_SETTINGS_CHANGE)>/g;

async function readAgyRecord(record: SessionRecord): Promise<SessionRecordTranscript> {
  const turns: SessionRecordTurn[] = [];
  let startedAt: string | undefined;
  let endedAt: string | undefined;
  let firstPrompt: string | undefined;
  await eachLine(record.path, (line) => {
    if (!line.includes(`"USER_INPUT"`) && !line.includes(`"PLANNER_RESPONSE"`)) return;
    const json = parseJSON(line);
    if (json === undefined) return;
    const type = jstr(jget(json, "type"));
    const at = jstr(jget(json, "created_at"));
    const content = jstr(jget(json, "content"))?.trim() ?? "";
    if (content === "") return;
    if (at !== undefined) {
      startedAt ??= at;
      endedAt = at;
    }
    if (type === "USER_INPUT") {
      const inner = USER_REQUEST.exec(content)?.[1] ?? content.replace(META_BLOCKS, "");
      const text = inner.trim();
      if (text === "") return;
      firstPrompt ??= text.split("\n")[0]!.slice(0, 80);
      turns.push({ ...(at !== undefined ? { at } : {}), human: text, reply: "" });
    } else if (type === "PLANNER_RESPONSE") {
      const turn = turns.at(-1);
      if (turn === undefined) return;
      turn.reply = turn.reply === "" ? content : `${turn.reply}\n\n${content}`;
    }
  });
  const title = record.title !== undefined && record.title !== "" ? record.title : firstPrompt;
  return {
    turns: turns.filter((turn) => turn.human !== ""),
    ...(title !== undefined ? { title } : {}),
    ...(record.cwd !== undefined ? { cwd: record.cwd } : {}),
    ...(startedAt !== undefined ? { startedAt } : {}),
    ...(endedAt !== undefined ? { endedAt } : {}),
  };
}

export function agySessionRecords(options: { home: string; root?: string }): SessionRecords {
  const root = options.root ?? join(options.home, ".gemini", "antigravity-cli");
  return {
    list(since) {
      const brainRoot = join(root, "brain");
      if (!existsSync(brainRoot)) return [];
      const db = openAgySummaries(join(root, "conversation_summaries.db"));
      if (db === undefined) return [];
      const found: SessionRecord[] = [];
      try {
        const rows = db.query<{ conversation_id: string; title: string; workspace_uris: string }, []>(
          `SELECT conversation_id, title, workspace_uris
           FROM conversation_summaries
           WHERE parent_conversation_id = ''`,
        ).all();
        for (const row of rows) {
          const path = join(brainRoot, row.conversation_id, ".system_generated", "logs", "transcript.jsonl");
          try {
            const stats = statSync(path);
            if (!stats.isFile() || stats.mtimeMs < since) continue;
            const cwd = agyWorkspacePaths(row.workspace_uris)[0];
            if (cwd !== undefined && TEMP_CWD.test(cwd)) continue;
            found.push({
              ref: row.conversation_id, path, modifiedAt: stats.mtimeMs, size: stats.size,
              directory: cwd === undefined ? "Antigravity" : lastPathComponent(cwd),
              ...(row.title.trim() !== "" ? { title: row.title.trim() } : {}),
              ...(cwd !== undefined ? { cwd } : {}),
            });
          } catch {
          }
        }
      } catch {
      } finally {
        db.close();
      }
      return found;
    },
    head: (record) => ({ ...(record.title !== undefined ? { title: record.title } : {}), ...(record.cwd !== undefined ? { cwd: record.cwd } : {}) }),
    read: readAgyRecord,
  };
}
