import { existsSync, readFileSync, readdirSync, realpathSync, statSync } from "node:fs";
import { join } from "node:path";
import { jarr, jget, jobj, jstr, type JSONObject, type JSONValue } from "../../shared/session/json-value.ts";
import type { ForkPoint, ListedSession } from "../connection/connection.ts";
import { projectDirectoryName, titleOfFile } from "./history.ts";
import { isClaudeHumanTurn } from "./human-turn.ts";

function projectDirectory(home: string, cwd: string): string {
  let real = cwd;
  try {
    real = realpathSync(cwd);
  } catch {
  }
  return join(home, ".claude", "projects", projectDirectoryName(real));
}

export function claudeTranscriptPath(home: string, cwd: string, sessionID: string): string | undefined {
  if (!/^[A-Za-z0-9-]+$/.test(sessionID)) return undefined;
  const direct = join(projectDirectory(home, cwd), `${sessionID}.jsonl`);
  if (existsSync(direct)) return direct;
  const root = join(home, ".claude", "projects");
  try {
    for (const directory of readdirSync(root)) {
      const candidate = join(root, directory, `${sessionID}.jsonl`);
      if (existsSync(candidate)) return candidate;
    }
  } catch {
  }
  return undefined;
}

const CHAIN_TYPES: ReadonlySet<string> = new Set(["user", "assistant", "attachment", "system", "progress"]);

interface ClaudeChain {
  entries: Map<string, JSONObject>;
  chain: JSONObject[];
}

function readChain(path: string, upTo?: string, sidechain = false): ClaudeChain {
  let text: string;
  try {
    text = readFileSync(path, "utf8");
  } catch {
    return { entries: new Map(), chain: [] };
  }
  const entries = new Map<string, JSONObject>();
  let leaf: string | undefined;
  for (const line of text.split("\n")) {
    if (!line.includes('"uuid"')) continue;
    let entry: JSONObject | undefined;
    try {
      entry = jobj(JSON.parse(line) as JSONValue);
    } catch {
      continue;
    }
    const uuid = jstr(entry?.uuid);
    const type = jstr(entry?.type);
    if (entry === undefined || uuid === undefined || type === undefined || !CHAIN_TYPES.has(type) || (entry.isSidechain === true) !== sidechain) continue;
    entries.set(uuid, entry);
    leaf = uuid;
  }
  const chain: JSONObject[] = [];
  const seen = new Set<string>();
  let cursor = upTo !== undefined && entries.has(upTo) ? upTo : leaf;
  while (cursor !== undefined && !seen.has(cursor)) {
    seen.add(cursor);
    const entry = entries.get(cursor);
    if (entry === undefined) break;
    chain.push(entry);
    cursor = jstr(entry.parentUuid) ?? jstr(entry.logicalParentUuid);
  }
  return { entries, chain: chain.reverse() };
}

function blockIDs(entry: JSONObject, kind: "assistant" | "user"): string[] {
  if (jstr(entry.type) !== kind) return [];
  const [block, key] = kind === "assistant" ? ["tool_use", "id"] : ["tool_result", "tool_use_id"];
  return (jarr(jget(entry.message, "content")) ?? []).flatMap((each) => {
    const id = jstr(jget(each, "type")) === block ? jstr(jget(each, key)) : undefined;
    return id === undefined ? [] : [id];
  });
}

function recoverParallelCalls({ entries, chain }: ClaudeChain): JSONObject[] {
  const anchors = new Map<string, number>();
  const onChain = new Set<string>();
  const resolved = new Set<string>();
  chain.forEach((entry, index) => {
    onChain.add(jstr(entry.uuid)!);
    const message = jstr(entry.type) === "assistant" ? jstr(jget(entry.message, "id")) : undefined;
    if (message !== undefined) anchors.set(message, index);
    for (const id of blockIDs(entry, "user")) resolved.add(id);
  });
  if (anchors.size === 0 || onChain.size === entries.size) return chain;
  const callMessage = new Map<string, string>();
  const recovered = new Map<string, JSONObject[]>();
  const recover = (message: string, entry: JSONObject): void => {
    const list = recovered.get(message);
    if (list === undefined) recovered.set(message, [entry]);
    else list.push(entry);
  };
  for (const [uuid, entry] of entries) {
    const message = jstr(entry.type) === "assistant" ? jstr(jget(entry.message, "id")) : undefined;
    if (message !== undefined && anchors.has(message)) {
      for (const id of blockIDs(entry, "assistant")) callMessage.set(id, message);
      if (!onChain.has(uuid)) recover(message, entry);
      continue;
    }
    if (onChain.has(uuid)) continue;
    const owner = blockIDs(entry, "user").map((id) => (resolved.has(id) ? undefined : callMessage.get(id))).find((found) => found !== undefined);
    if (owner === undefined) continue;
    for (const id of blockIDs(entry, "user")) resolved.add(id);
    recover(owner, entry);
  }
  if (recovered.size === 0) return chain;
  const anchored = new Map<number, JSONObject[]>();
  for (const [message, lines] of recovered) anchored.set(anchors.get(message)!, lines);
  return chain.flatMap((entry, index) => [entry, ...(anchored.get(index) ?? [])]);
}

export function readClaudeTranscript(path: string, upTo?: string): JSONObject[] {
  return recoverParallelCalls(readChain(path, upTo));
}

export function readClaudeSubagents(path: string): { toolUseID: string; entries: JSONObject[] }[] {
  const directory = join(path.replace(/\.jsonl$/, ""), "subagents");
  let names: string[];
  try {
    names = readdirSync(directory).filter((name) => /^agent-[A-Za-z0-9_-]+\.meta\.json$/.test(name)).sort();
  } catch {
    return [];
  }
  const subagents: { toolUseID: string; entries: JSONObject[]; at: number }[] = [];
  for (const name of names) {
    try {
      const toolUseID = jstr(jget(JSON.parse(readFileSync(join(directory, name), "utf8")) as JSONValue, "toolUseId"));
      if (toolUseID === undefined) continue;
      const file = join(directory, name.replace(/\.meta\.json$/, ".jsonl"));
      const entries = recoverParallelCalls(readChain(file, undefined, true)).map((entry): JSONObject => ({ ...entry, parent_tool_use_id: toolUseID }));
      if (entries.length > 0) subagents.push({ toolUseID, entries, at: statSync(file).mtimeMs });
    } catch {
    }
  }
  return subagents.sort((lhs, rhs) => lhs.at - rhs.at).map(({ toolUseID, entries }) => ({ toolUseID, entries }));
}

export function readClaudeChain(path: string, upTo?: string): JSONObject[] {
  return readChain(path, upTo).chain;
}

export function queuedTurn(entry: JSONObject): JSONObject | undefined {
  const attachment = entry.attachment;
  if (jstr(jget(attachment, "type")) !== "queued_command" || jstr(jget(attachment, "commandMode")) !== "prompt") return undefined;
  const prompt = jget(attachment, "prompt");
  const id = jstr(jget(attachment, "source_uuid")) ?? jstr(entry.uuid);
  const origin = jget(attachment, "origin");
  return {
    type: "user", message: { role: "user", content: typeof prompt === "string" ? prompt : prompt ?? [] },
    ...(id !== undefined ? { uuid: id } : {}), ...(origin !== undefined ? { origin } : {}),
  };
}

export function humanTurnID(entry: JSONObject): string | undefined {
  const line = jstr(entry.type) === "attachment" ? queuedTurn(entry) : jstr(entry.type) === "user" ? entry : undefined;
  return line !== undefined && isClaudeHumanTurn(line) ? jstr(line.uuid) : undefined;
}

export function claudeForkTarget(chain: readonly JSONObject[], point: ForkPoint): string | undefined {
  if ("message" in point) {
    for (let index = chain.length - 1; index >= 0; index -= 1) {
      const entry = chain[index]!;
      if (jstr(entry.type) === "assistant" && jstr(jget(entry.message, "id")) === point.message) return jstr(entry.uuid);
    }
    return undefined;
  }
  const humans = chain.flatMap((entry, index) => {
    const id = humanTurnID(entry);
    return id === undefined ? [] : [{ index, id }];
  });
  const at = "cursor" in point ? humans.find((human) => human.id === point.cursor)?.index ?? -1 : humans[point.turn]?.index ?? -1;
  for (let index = at - 1; index >= 0; index -= 1) {
    const entry = chain[index]!;
    if (jstr(entry.type) === "assistant") return jstr(entry.uuid);
  }
  return undefined;
}

export function claudeHumanTurn(chain: readonly JSONObject[], point: ForkPoint): string | undefined {
  if ("message" in point) return undefined;
  if ("cursor" in point) return point.cursor;
  return chain.flatMap((entry) => {
    const id = humanTurnID(entry);
    return id === undefined ? [] : [id];
  })[point.turn];
}

export function listClaudeSessions(home: string, cwd: string, limit = 100): ListedSession[] {
  const directory = projectDirectory(home, cwd);
  let names: string[];
  try {
    names = readdirSync(directory).filter((name) => name.endsWith(".jsonl"));
  } catch {
    return [];
  }
  const files = names.flatMap((name) => {
    try {
      return [{ name, modifiedAt: statSync(join(directory, name)).mtimeMs }];
    } catch {
      return [];
    }
  }).sort((lhs, rhs) => rhs.modifiedAt - lhs.modifiedAt).slice(0, limit);
  return files.map((file): ListedSession => {
    const title = titleOfFile(join(directory, file.name));
    return {
      sessionID: file.name.slice(0, -".jsonl".length), updatedAt: new Date(file.modifiedAt).toISOString(), cwd,
      ...(title !== undefined ? { title } : {}),
    };
  });
}
