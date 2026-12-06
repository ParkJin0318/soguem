import { existsSync, mkdirSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { basename, join } from "node:path";
import { knowledgeDenial, type KnowledgeGateContext } from "../../core/knowledge/gate.ts";
import { KNOWLEDGE_SEARCH_TOOL } from "../../core/knowledge/tools.ts";

const args = process.argv.slice(2);
const flag = (name: string): string | undefined => {
  const at = args.indexOf(name);
  return at >= 0 ? args[at + 1] : undefined;
};
const root = flag("--projects") ?? join(homedir(), ".claude", "projects");
const since = flag("--since") !== undefined ? Date.parse(flag("--since")!) : Date.now() - Number(flag("--days") ?? "30") * 86_400_000;
const label = flag("--label") ?? new Date().toISOString().slice(0, 10);
const wikiRoot = flag("--wiki");
const context: KnowledgeGateContext = {
  roots: wikiRoot === undefined ? [] : [wikiRoot], hasWiki: wikiRoot !== undefined, hasMeeting: true,
};

const SPOOL = /\/soguem-cli\/out\/([a-z][a-z-]*?)-\d{4}-/;
const RANGE = /\bsed\s+-n\b|\bawk\s+['"]\//;

interface Tally {
  sessions: number;
  turns: number;
  topicalBeforeSearch: Record<"meeting" | "wiki", number>;
  topicalAfterSearch: number;
  denied: number;
  spoolRanges: Record<string, number>;
  spoolPartialReads: Record<string, number>;
  searches: Record<string, number>;
  protocolNoticeFilters: number;
  sessionsWithTopical: number;
}

const tally: Tally = {
  sessions: 0, turns: 0, topicalBeforeSearch: { meeting: 0, wiki: 0 }, topicalAfterSearch: 0, denied: 0,
  spoolRanges: {}, spoolPartialReads: {}, searches: {}, protocolNoticeFilters: 0, sessionsWithTopical: 0,
};
const examples: { session: string; kind: string; command: string }[] = [];
const bump = (record: Record<string, number>, key: string) => { record[key] = (record[key] ?? 0) + 1; };

function sourceOf(reason: string): "meeting" | "wiki" {
  return reason.startsWith("미팅") ? "meeting" : "wiki";
}

interface ToolUse { id: string; name: string; input: Record<string, unknown> }

function scan(path: string): void {
  let searched = false;
  let topical = false;
  const pending = new Map<string, boolean>();
  for (const line of readFileSync(path, "utf8").split("\n")) {
    if (line === "") continue;
    let row: { type?: string; message?: { content?: unknown }; cwd?: string };
    try {
      row = JSON.parse(line);
    } catch {
      continue;
    }
    const content = row.message?.content;
    if (row.type === "user") {
      if (typeof content === "string" || (Array.isArray(content) && content.some((part) => part?.type === "text"))) {
        searched = false;
        tally.turns += 1;
      }
      if (Array.isArray(content)) {
        for (const part of content) {
          if (part?.type !== "tool_result" || pending.get(part.tool_use_id) !== true) continue;
          const text = typeof part.content === "string" ? part.content : JSON.stringify(part.content ?? "");
          if (/grep 대신|로 먼저 찾는다/.test(text)) tally.denied += 1;
        }
      }
      continue;
    }
    if (row.type !== "assistant" || !Array.isArray(content)) continue;
    for (const part of content as { type?: string; id?: string; name?: string; input?: Record<string, unknown> }[]) {
      if (part?.type !== "tool_use") continue;
      const use: ToolUse = { id: part.id ?? "", name: part.name ?? "", input: part.input ?? {} };
      const command = typeof use.input.command === "string" ? use.input.command : "";
      if (use.name === KNOWLEDGE_SEARCH_TOOL || (use.name === "Bash" && /\bsoguem\s+knowledge\s+search\b/.test(command))) {
        searched = true;
        const sources = Array.isArray(use.input.sources) ? (use.input.sources as string[]).join(",") : /--source[\s=]([a-z,]+)/.exec(command)?.[1] ?? "all";
        const within = typeof use.input.within === "string" || /--within\s/.test(command) ? " within" : "";
        bump(tally.searches, `${sources}${within}`);
        continue;
      }
      if (use.name === "mcp__knowledge__get" || use.name === "mcp__knowledge__links") {
        searched = true;
        continue;
      }
      if (use.name === "Bash" && /grep -v ['"]\^참고/.test(command)) tally.protocolNoticeFilters += 1;
      const reason = knowledgeDenial(use.name, use.input, row.cwd, false, context);
      if (reason !== undefined) {
        pending.set(use.id, true);
        if (searched) tally.topicalAfterSearch += 1;
        else {
          tally.topicalBeforeSearch[sourceOf(reason)] += 1;
          topical = true;
          if (examples.length < 30) examples.push({ session: basename(path).slice(0, 8), kind: sourceOf(reason), command: command.slice(0, 200) || JSON.stringify(use.input).slice(0, 200) });
        }
      }
      const spool = SPOOL.exec(command || String(use.input.file_path ?? ""));
      if (spool !== null && use.name === "Bash" && RANGE.test(command)) bump(tally.spoolRanges, spool[1]!);
      if (spool !== null && use.name === "Read" && (use.input.offset !== undefined || use.input.limit !== undefined)) bump(tally.spoolPartialReads, spool[1]!);
    }
  }
  tally.sessions += 1;
  if (topical) tally.sessionsWithTopical += 1;
}

for (const folder of readdirSync(root)) {
  if (folder.includes("prompt-eval")) continue;
  const directory = join(root, folder);
  if (!statSync(directory).isDirectory()) continue;
  for (const name of readdirSync(directory)) {
    if (!name.endsWith(".jsonl")) continue;
    const path = join(directory, name);
    if (statSync(path).mtimeMs < since) continue;
    scan(path);
  }
}

const per100 = (value: number) => Math.round((value / Math.max(1, tally.sessions)) * 1000) / 10;
console.log(JSON.stringify({ since: new Date(since).toISOString(), ...tally }, null, 2));
const before = tally.topicalBeforeSearch.meeting + tally.topicalBeforeSearch.wiki;
console.log(`세션 100개당 검색 전 주제 grep ${per100(before)}번(미팅 ${per100(tally.topicalBeforeSearch.meeting)}), `
  + `그런 세션 ${tally.sessionsWithTopical}/${tally.sessions}, 관문 거절 ${tally.denied}`);
const results = join(import.meta.dir, "results");
if (!existsSync(results)) mkdirSync(results, { recursive: true });
writeFileSync(join(results, `session-greps-${label}.json`), JSON.stringify({ since: new Date(since).toISOString(), tally, examples }, null, 2));
