import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { basename, dirname, join } from "node:path";
import { jget, jstr, parseJSON } from "../../shared/session/json-value.ts";
import type { LocalTokenUsage } from "../../shared/session/plan-usage.ts";
import { eachLineFrom, tokenCount, type TokenEvent, type TokenLedgerFile, type TokenLedgers } from "../agents/token-ledger.ts";
import { dateFormatter } from "../../shared/i18n.ts";

export function readAgyMonthlyUsage(home: string, now: Date = new Date()): LocalTokenUsage {
  const year = now.getFullYear();
  const month = now.getMonth();
  const monthStart = new Date(year, month, 1).getTime();
  const monthLabel = dateFormatter({ month: "long" }).format(new Date(year, month, 1));
  const summary: LocalTokenUsage = {
    inputTokens: 0,
    cacheReadTokens: 0,
    outputTokens: 0,
    totalTokens: 0,
    turns: 0,
    models: [],
    monthLabel,
  };
  const brainDir = join(home, ".gemini", "antigravity-cli", "brain");
  if (!existsSync(brainDir)) return summary;
  let dirs: string[];
  try { dirs = readdirSync(brainDir); } catch { return summary; }
  const modelSet = new Set<string>();
  for (const dir of dirs) {
    const transcript = join(brainDir, dir, ".system_generated", "logs", "transcript.jsonl");
    if (!existsSync(transcript)) continue;
    try {
      if (statSync(transcript).mtimeMs < monthStart) continue;
      const lines = readFileSync(transcript, "utf8").split("\n");
      for (const raw of lines) {
        if (raw.trim() === "" || !raw.includes("PLANNER_RESPONSE")) continue;
        let obj: Record<string, unknown>;
        try { obj = JSON.parse(raw) as Record<string, unknown>; } catch { continue; }
        if (obj.type !== "PLANNER_RESPONSE") continue;
        const createdAt = typeof obj.created_at === "string" ? Date.parse(obj.created_at) : Number.NaN;
        if (!Number.isNaN(createdAt) && createdAt < monthStart) continue;
        const input = typeof obj.input_tokens === "number" && Number.isFinite(obj.input_tokens) ? obj.input_tokens : 0;
        const cache = typeof obj.cache_read_tokens === "number" && Number.isFinite(obj.cache_read_tokens) ? obj.cache_read_tokens : 0;
        const output = typeof obj.output_tokens === "number" && Number.isFinite(obj.output_tokens) ? obj.output_tokens : 0;
        if (input === 0 && cache === 0 && output === 0) continue;
        summary.inputTokens += input;
        summary.cacheReadTokens += cache;
        summary.outputTokens += output;
        summary.totalTokens += input + cache + output;
        summary.turns += 1;
        if (typeof obj.model === "string" && obj.model !== "") modelSet.add(obj.model);
      }
    } catch {
    }
  }
  summary.models = [...modelSet].sort();
  return summary;
}

const PLANNER_MARK = Buffer.from("PLANNER_RESPONSE");

export function agyTokenEvent(line: string, conversation: string, fallbackAt: number): TokenEvent | undefined {
  const json = parseJSON(line);
  if (json === undefined || jstr(jget(json, "type")) !== "PLANNER_RESPONSE") return undefined;
  const input = tokenCount(jget(json, "input_tokens"));
  const cacheRead = tokenCount(jget(json, "cache_read_tokens"));
  const output = tokenCount(jget(json, "output_tokens"));
  if (input + cacheRead + output === 0) return undefined;
  const created = Date.parse(jstr(jget(json, "created_at")) ?? "");
  const step = jget(json, "step_index");
  return {
    at: Number.isNaN(created) ? fallbackAt : created,
    model: jstr(jget(json, "model")) || "agy",
    input, cacheRead, cacheWrite: 0, output,
    ...(typeof step === "number" ? { key: `${conversation}:${step}` } : {}),
  };
}

export function agyTokenLedgers(options: { home: string; root?: string }): TokenLedgers {
  const root = options.root ?? join(options.home, ".gemini", "antigravity-cli", "brain");
  return {
    list() {
      let conversations: string[];
      try {
        conversations = readdirSync(root);
      } catch {
        return [];
      }
      const files: TokenLedgerFile[] = [];
      for (const conversation of conversations) {
        const path = join(root, conversation, ".system_generated", "logs", "transcript.jsonl");
        try {
          const stats = statSync(path);
          if (stats.isFile()) files.push({ path, size: stats.size, modifiedAt: stats.mtimeMs });
        } catch {
        }
      }
      return files;
    },
    read(file, from, feed) {
      const conversation = basename(dirname(dirname(dirname(file.path))));
      return eachLineFrom(file.path, from, (line) => {
        if (line.indexOf(PLANNER_MARK) === -1) return;
        const event = agyTokenEvent(line.toString("utf8"), conversation, file.modifiedAt);
        if (event !== undefined) feed(event);
      });
    },
  };
}
