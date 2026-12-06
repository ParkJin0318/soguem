import { readdirSync, statSync } from "node:fs";
import { join } from "node:path";
import { jget, jstr, parseJSON } from "../../shared/session/json-value.ts";
import { eachLineFrom, tokenCount, type TokenEvent, type TokenLedgerFile, type TokenLedgers } from "../agents/token-ledger.ts";

const USAGE_MARK = Buffer.from(`"usage":{`);
const ASSISTANT_MARK = Buffer.from(`"type":"assistant"`);
const SYNTHETIC_MODEL = "<synthetic>";

export function claudeTokenEvent(line: string): TokenEvent | undefined {
  const json = parseJSON(line);
  if (json === undefined || jstr(jget(json, "type")) !== "assistant") return undefined;
  const message = jget(json, "message");
  const model = jstr(jget(message, "model"));
  if (model === undefined || model === "" || model === SYNTHETIC_MODEL) return undefined;
  const usage = jget(message, "usage");
  const input = tokenCount(jget(usage, "input_tokens"));
  const cacheRead = tokenCount(jget(usage, "cache_read_input_tokens"));
  const cacheWrite = tokenCount(jget(usage, "cache_creation_input_tokens"));
  const output = tokenCount(jget(usage, "output_tokens"));
  if (input + cacheRead + cacheWrite + output === 0) return undefined;
  const at = Date.parse(jstr(jget(json, "timestamp")) ?? "");
  if (Number.isNaN(at)) return undefined;
  const id = jstr(jget(message, "id"));
  const cwd = jstr(jget(json, "cwd"));
  return {
    at, model, input, cacheRead, cacheWrite, output,
    ...(cwd !== undefined && cwd !== "" ? { project: cwd } : {}),
    ...(id !== undefined && id !== "" ? { key: `${id}:${jstr(jget(json, "requestId")) ?? ""}` } : {}),
  };
}

function names(directory: string): string[] {
  try {
    return readdirSync(directory).filter((name) => !name.startsWith("."));
  } catch {
    return [];
  }
}

export function claudeTokenLedgers(options: { home: string; root?: string }): TokenLedgers {
  const root = options.root ?? join(options.home, ".claude", "projects");
  return {
    list() {
      const files: TokenLedgerFile[] = [];
      const add = (path: string): void => {
        try {
          const stats = statSync(path);
          if (stats.isFile()) files.push({ path, size: stats.size, modifiedAt: stats.mtimeMs });
        } catch {
        }
      };
      for (const project of names(root)) {
        for (const name of names(join(root, project))) {
          if (name.endsWith(".jsonl")) {
            add(join(root, project, name));
            continue;
          }
          const subagents = join(root, project, name, "subagents");
          for (const child of names(subagents)) if (child.endsWith(".jsonl")) add(join(subagents, child));
        }
      }
      return files;
    },
    read(file, from, feed) {
      return eachLineFrom(file.path, from, (line) => {
        if (line.indexOf(USAGE_MARK) === -1 || line.indexOf(ASSISTANT_MARK) === -1) return;
        const event = claudeTokenEvent(line.toString("utf8"));
        if (event !== undefined) feed(event);
      });
    },
  };
}
