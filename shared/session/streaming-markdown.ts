import { trimWhitespaces, trimWhitespacesAndNewlines } from "../strings.ts";

export interface MarkdownChunks {
  done: string[];
  tail: string;
}

const isBlank = (text: string): boolean => trimWhitespacesAndNewlines(text) === "";
const isBlankLine = (line: string): boolean => trimWhitespaces(line) === "";
const dropLeadingSpaces = (line: string): string => line.replace(/^ +/, "");

const DETAILS_TAG = /<(\/?)details(?=[\s>])/g;
function detailsDepthChange(line: string): number {
  let change = 0;
  for (const match of line.replace(/`[^`]*`/g, "").matchAll(DETAILS_TAG)) change += match[1] === "/" ? -1 : 1;
  return change;
}

const FOOTNOTE_DEFINITION = /^ {0,3}\[\^[^\]\s]+\]:/m;

function split(text: string): MarkdownChunks {
  if (FOOTNOTE_DEFINITION.test(text)) return { done: [], tail: isBlank(text) ? "" : text };
  const done: string[] = [];
  let current = "";
  let fence: string | undefined;
  let details = 0;
  for (const line of text.split("\n")) {
    const trimmed = dropLeadingSpaces(line);
    let closedFence = false;
    if (fence !== undefined) {
      if (trimmed.startsWith(fence)) {
        fence = undefined;
        closedFence = true;
      }
    } else if (trimmed.startsWith("```") || trimmed.startsWith("~~~")) {
      if (!isBlank(current) && details === 0) {
        done.push(current);
        current = "";
      }
      fence = trimmed.slice(0, 3);
    } else {
      details = Math.max(0, details + detailsDepthChange(line));
    }
    if (fence === undefined && !closedFence && isBlankLine(line) && isBlank(current)) {
      current = "";
      continue;
    }
    current += line;
    current += "\n";
    if (details === 0 && (closedFence || (fence === undefined && isBlankLine(line) && !isBlank(current)))) {
      done.push(current);
      current = "";
    }
  }
  if (current.endsWith("\n") && !text.endsWith("\n")) current = current.slice(0, -1);
  if (isBlank(current)) current = "";
  return { done, tail: current };
}

function fencedCode(block: string): { language: string; code: string } | undefined {
  const trimmed = trimWhitespacesAndNewlines(block);
  if (!trimmed.startsWith("```") && !trimmed.startsWith("~~~")) return undefined;
  const marker = trimmed.slice(0, 3);
  const lines = trimmed.split("\n");
  const opening = lines.shift() ?? "";
  const language = trimWhitespaces(opening.slice(3)).split(" ").find((part) => part !== "") ?? "";
  const last = lines.at(-1);
  if (last !== undefined && trimWhitespaces(last).startsWith(marker)) lines.pop();
  return { language, code: lines.join("\n") };
}

function autoClose(tail: string): string {
  let text = tail;
  const lines = text.split("\n");
  let fenceOpen = false;
  for (const line of lines) {
    const trimmed = dropLeadingSpaces(line);
    if (trimmed.startsWith("```") || trimmed.startsWith("~~~")) fenceOpen = !fenceOpen;
  }
  if (fenceOpen) {
    if (!text.endsWith("\n")) text += "\n";
    text += "```";
    return text;
  }
  const last = lines.at(-1) ?? "";
  let closers = "";
  if ((last.split("`").length - 1) % 2 === 1) {
    closers += "`";
  } else if (last.split("**").length % 2 === 0) {
    closers += "**";
  }
  return text + closers;
}

export const StreamingMarkdown = { split, fencedCode, autoClose };
