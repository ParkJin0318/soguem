import { realpathSync } from "node:fs";
import { basename, dirname, isAbsolute, join, resolve } from "node:path";
import { expandTilde } from "../data/home-path.ts";
import type { SessionGate } from "../session/extensions.ts";
import { KNOWLEDGE_GET_TOOL, KNOWLEDGE_LINKS_TOOL, KNOWLEDGE_SEARCH_TOOL } from "./tools.ts";

export interface KnowledgeGateContext {
  roots: readonly string[];
  hasWiki: boolean;
  hasMeeting?: boolean;
  via?: "mcp" | "cli";
}

export function knowledgeDenial(
  toolName: string, input: Record<string, unknown>, cwd: string | undefined, searched: boolean, context: KnowledgeGateContext,
): string | undefined {
  if (searched) return undefined;
  const root = context.hasWiki ? wikiScan(toolName, input, cwd, context.roots) : undefined;
  if (root !== undefined) return grepReason(root, context.via === "cli" ? "`soguem knowledge search <주제>`" : KNOWLEDGE_SEARCH_TOOL);
  const content = contentScan(toolName, input);
  if (content !== undefined && context.hasMeeting === true) return contentReason(content, context.via ?? "mcp");
  return undefined;
}

export function knowledgeGate(context: () => KnowledgeGateContext): SessionGate {
  let searched = false;
  return {
    turnStarted() {
      searched = false;
    },
    decide(call) {
      const { toolName, input } = call;
      if (toolName === KNOWLEDGE_SEARCH_TOOL || toolName === KNOWLEDGE_GET_TOOL || toolName === KNOWLEDGE_LINKS_TOOL
        || (toolName === "Bash" && typeof input.command === "string" && isCliSearch(input.command))) {
        searched = true;
        return undefined;
      }
      const reason = knowledgeDenial(toolName, input, call.cwd, searched, context());
      return reason === undefined ? undefined : { kind: "deny", reason };
    },
  };
}

const SEARCH_COMMAND = /(?:^|[\s|;&(`])(?:grep|egrep|fgrep|rg|ag|ack|find|fd)(?=\s)/;
const CLI_SEARCH = /(?:^|[\s|;&(`])soguem\s+knowledge\s+(?:search|get)\b/;

function isCliSearch(command: string): boolean {
  return CLI_SEARCH.test(command);
}

function grepReason(root: string, searchTool: string): string {
  return `위키(${root})는 ${searchTool} 로 먼저 찾는다 — 낱말이 달라도 뜻으로 찾고 문서와 절을 돌려준다. `
    + "질의에는 찾는 주제만 넣는다. 찾은 뒤 어떤 낱말이 실제로 적혔는지 확인하려면 이 호출을 다시 부른다.";
}

interface ContentScan {
  key?: string;
}

const CONTENT_READ = /\bsoguem\s+meeting\s+show\b/;
const CONTENT_SPOOL = /\/soguem-cli\/out\/meeting-show[^\s'"`;|&)]*/;
const GREP = /(?:^|[\s|;&(`])(?<!git\s)(?:grep|egrep|fgrep|rg|ag|ack)\s+/g;
const SEGMENT = /&&|\|\||;|\n/;

function contentScan(toolName: string, input: Record<string, unknown>): ContentScan | undefined {
  if (toolName === "Grep") {
    const match = typeof input.path === "string" ? CONTENT_SPOOL.exec(input.path) : null;
    const pattern = typeof input.pattern === "string" ? input.pattern : "";
    return match !== null && topical(pattern) ? {} : undefined;
  }
  if (toolName !== "Bash" || typeof input.command !== "string") return undefined;
  const command = withoutHeredocs(input.command);
  for (const segment of command.split(SEGMENT)) {
    const read = CONTENT_READ.exec(segment);
    if (read === null) continue;
    const piped = segment.slice(read.index + read[0].length);
    const pipe = piped.search(/\|(?!\|)/);
    if (pipe >= 0 && topicalGrep(piped.slice(pipe))) return scanOf(segment);
  }
  const spool = CONTENT_SPOOL.exec(command);
  if (spool !== null && topicalGrep(command)) return scanOf(command);
  return undefined;
}

function withoutHeredocs(command: string): string {
  return command.replace(/<<-?\s*(["']?)(\w+)\1[^\n]*\n[\s\S]*?\n\s*\2(?=\s|$)/g, "");
}

function scanOf(text: string): ContentScan {
  const key = /\bmeeting\s+show\s+["']?([0-9A-Fa-f-]{4,})/.exec(text)?.[1]?.slice(0, 8);
  return key === undefined ? {} : { key };
}

function topicalGrep(text: string): boolean {
  for (const match of text.matchAll(GREP)) {
    const { patterns, skip } = grepPatterns(untilPipe(text.slice(match.index + match[0].length)));
    if (!skip && patterns.some(topical)) return true;
  }
  return false;
}

function untilPipe(text: string): string {
  let quote: string | undefined;
  for (let at = 0; at < text.length; at += 1) {
    const char = text[at]!;
    if (quote !== undefined) {
      if (char === "\\" && quote === '"') at += 1;
      else if (char === quote) quote = undefined;
    } else if (char === '"' || char === "'") quote = char;
    else if (char === "|" || char === ";" || char === "\n" || (char === "&" && text[at + 1] === "&")) return text.slice(0, at);
  }
  return text;
}

function grepPatterns(rest: string): { patterns: string[]; skip: boolean } {
  const tokens = [...rest.matchAll(/"((?:[^"\\]|\\.)*)"|'([^']*)'|(\S+)/g)].map((token) => ({ text: token[1] ?? token[2] ?? token[3] ?? "", flag: token[3]?.startsWith("-") === true }));
  const patterns: string[] = [];
  let skip = false;
  for (let at = 0; at < tokens.length; at += 1) {
    const token = tokens[at]!;
    if (token.flag) {
      if (token.text === "--") continue;
      if (token.text === "-e" || token.text === "--regexp") {
        const next = tokens[at + 1];
        if (next !== undefined) patterns.push(next.text);
        at += 1;
        continue;
      }
      if (/^-[A-Za-z]*[vcl][A-Za-z]*$/.test(token.text) || /^--(?:invert-match|count|files-with-matches)$/.test(token.text)) skip = true;
      if (/^-[ABCm]$/.test(token.text)) at += 1;
      continue;
    }
    if (patterns.length === 0) patterns.push(token.text);
    break;
  }
  return { patterns, skip };
}

function topical(pattern: string): boolean {
  return pattern.split(/\\?\|/).some((branch) => {
    const trimmed = branch.replace(/^[\s(]+|\\b/g, "");
    const words = trimmed.replace(/\[[^\]]*\]/g, "").replace(/\b[A-Z]{1,5}-\d*/g, "");
    if (!/[가-힣]|[A-Za-z]{2,}|\d{3,}/.test(words)) return false;
    if (/https?|:\/\//.test(trimmed) || /^"[\w.-]+"\s*:/.test(trimmed) || /^\d{4}-\d{1,2}(?:-|\b|$)|^\d{1,2}[/.-]\d{1,2}(?:\b|$)/.test(trimmed)) return false;
    return !/^(?:\^|#|[A-Z]{1,5}-[\d[(])/.test(trimmed);
  });
}

function contentReason(scan: ContentScan, via: "mcp" | "cli"): string {
  const within = `meeting:${scan.key ?? "<id 앞 8자>"}`;
  const search = via === "cli" ? `\`soguem knowledge search <주제> --within ${within}\`` : `${KNOWLEDGE_SEARCH_TOOL} 에 within: ${within}`;
  return `미팅 안은 grep 대신 ${search} 를 주고 먼저 찾는다 — 낱말이 달라도 뜻으로 찾고 그 안의 절·전사를 순위대로 돌려준다. `
    + "스펙의 원천으로 읽을 때는 `--spool-threshold 1` 로 받아 끝까지 Read 한다. 찾은 뒤 낱말이 실제로 적혔는지 확인하려면 이 호출을 다시 부른다.";
}

function expand(path: string, cwd: string | undefined): string {
  const tilde = expandTilde(path);
  return real(isAbsolute(tilde) ? resolve(tilde) : resolve(cwd ?? "/", tilde));
}

function real(path: string): string {
  try {
    return realpathSync(path);
  } catch {
    const parent = dirname(path);
    return parent === path ? path : join(real(parent), basename(path));
  }
}

function inside(path: string, root: string): boolean {
  return path === root || path.startsWith(`${root}/`);
}

function commandTouches(command: string, roots: readonly string[], cwd: string | undefined): string | undefined {
  if (!SEARCH_COMMAND.test(command)) return undefined;
  for (const raw of command.split(/[\s=;|&()`]+/)) {
    const word = raw.replace(/^["']|["']$/g, "");
    if (word === "" || word.startsWith("-")) continue;
    if (!word.includes("/") && !word.startsWith("~") && word !== "." && word !== ".." && cwd === undefined) continue;
    const path = expand(word, cwd);
    const root = roots.find((candidate) => inside(path, candidate));
    if (root !== undefined) return root;
  }
  return undefined;
}

function wikiScan(toolName: string, input: Record<string, unknown>, cwd: string | undefined, roots: readonly string[]): string | undefined {
  if (roots.length === 0) return undefined;
  if (toolName === "Grep" || toolName === "Glob") {
    const path = typeof input.path === "string" && input.path !== "" ? expand(input.path, cwd) : undefined;
    return path === undefined ? undefined : roots.find((candidate) => inside(path, candidate));
  }
  if (toolName === "Bash") return commandTouches(typeof input.command === "string" ? input.command : "", roots, cwd);
  return undefined;
}
