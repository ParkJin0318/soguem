import { characters, nfc, pathExtension, splitOmittingEmpty, trimWhitespaces } from "../strings.ts";

export function normalize(target: string, pagePath: string): string {
  const stack = splitOmittingEmpty(pagePath, "/").slice(0, -1);
  appendResolving(stack, target);
  return stack.join("/");
}

export function normalizeFromRoot(target: string): string {
  const stack: string[] = [];
  appendResolving(stack, target);
  return stack.join("/");
}

export function ancestorDirectories(pageID: string): string[] {
  let path = "";
  return splitOmittingEmpty(pageID, "/")
    .slice(0, -1)
    .map((component) => {
      path = path === "" ? component : `${path}/${component}`;
      return path;
    });
}

function appendResolving(stack: string[], target: string): void {
  for (const component of splitOmittingEmpty(target, "/")) {
    switch (component) {
      case ".":
        continue;
      case "..": {
        const last = stack.at(-1);
        if (last !== undefined && last !== "..") stack.pop();
        else stack.push("..");
        break;
      }
      default:
        stack.push(component);
    }
  }
}

export function slug(heading: string): string {
  let out = "";
  for (const ch of characters(heading.toLowerCase())) {
    if (/^[\p{Alphabetic}\p{N}]/u.test(ch) || ch === "-" || ch === "_") {
      out += ch;
    } else if (/^\p{White_Space}/u.test(ch)) {
      out += "-";
    }
  }
  return out;
}

export function slugsForHeadings(headings: string[]): string[] {
  const seen = new Map<string, number>();
  return headings.map((heading) => {
    const base = slug(heading);
    const key = nfc(base);
    const n = seen.get(key) ?? 0;
    seen.set(key, n + 1);
    return n === 0 ? base : `${base}-${n}`;
  });
}

const LINK_PATTERN = /(!?)\[[^\]]*\]\(([^)]*)\)/g;

export function codeSegments(line: string): [string, boolean][] {
  const segments: [string, boolean][] = [];
  let current = "";
  let index = 0;
  while (index < line.length) {
    if (line[index] === "`") {
      let runEnd = index;
      while (runEnd < line.length && line[runEnd] === "`") runEnd += 1;
      const run = line.slice(index, runEnd);
      const close = line.indexOf(run, runEnd);
      if (close >= 0) {
        if (current !== "") {
          segments.push([current, false]);
          current = "";
        }
        const closeEnd = close + run.length;
        segments.push([line.slice(index, closeEnd), true]);
        index = closeEnd;
      } else {
        current += line.slice(index);
        index = line.length;
      }
    } else {
      current += line[index];
      index += 1;
    }
  }
  if (current !== "") segments.push([current, false]);
  return segments;
}

export function rewriteDestination(rawDest: string, pagePath: string): string | null {
  const parsed = parseLocalDestination(rawDest);
  if (parsed === null) return null;
  const resolved = resolvePath(parsed.path, pagePath);
  return renderedURLString(resolved, parsed.fragment) + parsed.titleSuffix;
}

export function destinations(segment: string): string[] {
  const result: string[] = [];
  for (const match of segment.matchAll(LINK_PATTERN)) {
    if (match[1] === "!") continue;
    result.push(match[2] ?? "");
  }
  return result;
}

const WIKILINK_PATTERN = /!?\[\[([^\]\n]+)\]\]/g;

const ATTACHMENT_EXTENSIONS: ReadonlySet<string> = new Set([
  "png", "jpg", "jpeg", "gif", "svg", "webp", "pdf", "canvas", "mp3", "mp4", "mov", "wav",
]);

export function wikilinkTargets(segment: string): string[] {
  return Array.from(segment.matchAll(WIKILINK_PATTERN), (match) => match[1] ?? "");
}

export function wikilinkTarget(raw: string): string | null {
  let text = trimWhitespaces(raw);
  for (const separator of ["|", "#", "^"]) {
    const index = text.indexOf(separator);
    if (index >= 0) text = text.slice(0, index);
  }
  text = trimWhitespaces(text);
  while (text.startsWith("./")) text = text.slice(2);
  const name = splitOmittingEmpty(text, "/").at(-1);
  if (name === undefined || name === "") return null;
  const ext = pathExtension(name).toLowerCase();
  if (ATTACHMENT_EXTENSIONS.has(ext)) return null;
  const target = ext === "md" ? text.slice(0, -3) : text;
  return target === "" ? null : target;
}

export function stemKey(target: string): string {
  const name = splitOmittingEmpty(target, "/").at(-1) ?? target;
  return nfc(name).toLowerCase();
}

export function localTarget(rawDest: string, pagePath: string): string | null {
  const parsed = parseLocalDestination(rawDest);
  if (parsed === null) return null;
  return resolvePath(parsed.path, pagePath);
}

export function hrefTarget(href: string, pagePath: string): { path: string; fragment?: string } | null {
  const trimmed = trimWhitespaces(href);
  if (trimmed === "" || trimmed.startsWith("#") || trimmed.startsWith("//") || hasScheme(trimmed)) return null;
  const hash = trimmed.indexOf("#");
  const beforeHash = hash < 0 ? trimmed : trimmed.slice(0, hash);
  const query = beforeHash.indexOf("?");
  const path = query < 0 ? beforeHash : beforeHash.slice(0, query);
  if (path === "") return null;
  const resolved = resolvePath(path, pagePath);
  const fragment = hash < 0 ? "" : trimmed.slice(hash + 1);
  return fragment === "" ? { path: resolved } : { path: resolved, fragment: removingPercentEncoding(fragment) ?? fragment };
}

interface ParsedDestination {
  path: string;
  fragment?: string;
  titleSuffix: string;
}

function parseLocalDestination(rawDest: string): ParsedDestination | null {
  let dest = trimWhitespaces(rawDest);
  if (dest.startsWith("<") && dest.endsWith(">")) dest = dest.slice(1, -1);
  let titleSuffix = "";
  const space = dest.search(/[ \t]/);
  if (space >= 0) {
    titleSuffix = ` ${trimWhitespaces(dest.slice(space + 1))}`;
    dest = dest.slice(0, space);
  }
  if (dest === "") return null;
  if (hasScheme(dest) || dest.startsWith("//")) return null;

  const hash = dest.indexOf("#");
  if (hash >= 0) return { path: dest.slice(0, hash), fragment: dest.slice(hash + 1), titleSuffix };
  return { path: dest, titleSuffix };
}

function resolvePath(path: string, pagePath: string): string {
  if (path === "") return pagePath;
  const decoded = removingPercentEncoding(path) ?? path;
  return decoded.startsWith("/") ? normalizeFromRoot(decoded) : normalize(decoded, pagePath);
}

function hasScheme(dest: string): boolean {
  const chars = characters(dest);
  const first = chars[0];
  if (first === undefined || !/^[A-Za-z]$/.test(first)) return false;
  for (const ch of chars.slice(1)) {
    if (ch === ":") return true;
    if (!/^[A-Za-z0-9+.-]$/.test(ch)) return false;
  }
  return false;
}

export const WIKI_HREF_PREFIX = "#wiki:";

const PATH_ALLOWED = "!$&'()*+,-./:=@_~";
const FRAGMENT_ALLOWED = "!$&'()*+,-./:;=?@_~";

const encoder = new TextEncoder();

function addingPercentEncoding(text: string, allowed: string): string {
  let out = "";
  for (const ch of text) {
    if (/^[A-Za-z0-9]$/.test(ch) || allowed.includes(ch)) {
      out += ch;
      continue;
    }
    for (const byte of encoder.encode(ch)) out += `%${byte.toString(16).toUpperCase().padStart(2, "0")}`;
  }
  return out;
}

function removingPercentEncoding(text: string): string | null {
  try {
    return decodeURIComponent(text);
  } catch {
    return null;
  }
}

export function renderedURLString(path: string, fragment?: string): string {
  let result = `wiki:/${addingPercentEncoding(path, PATH_ALLOWED)}`;
  if (fragment !== undefined) {
    const decoded = removingPercentEncoding(fragment) ?? fragment;
    result += `#${addingPercentEncoding(decoded, FRAGMENT_ALLOWED)}`;
  }
  return result;
}

export function targetFromRendered(url: string): { path: string; fragment?: string } | null {
  if (!url.startsWith("wiki:")) return null;
  let rest = url.slice("wiki:".length);
  while (rest.startsWith("/")) rest = rest.slice(1);
  let fragment: string | undefined;
  const hash = rest.indexOf("#");
  if (hash >= 0) {
    const raw = rest.slice(hash + 1);
    fragment = removingPercentEncoding(raw) ?? raw;
    rest = rest.slice(0, hash);
  }
  const path = removingPercentEncoding(rest) ?? rest;
  if (path === "") return null;
  return fragment === undefined ? { path } : { path, fragment };
}
