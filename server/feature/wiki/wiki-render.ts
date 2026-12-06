import { existsSync, statSync } from "node:fs";
import { wikiDocumentFormat, wikiFileKind } from "../../../shared/wiki/file-kind.ts";
import {
  WIKI_HREF_PREFIX, codeSegments, normalize, normalizeFromRoot, rewriteDestination, renderedURLString, stemKey, targetFromRendered,
  wikilinkTarget,
} from "../../../shared/wiki/link.ts";
import { parseDocument } from "../../core/data/wiki/page-parser.ts";
import type { WikiIndex } from "../../core/data/wiki/wiki-index.ts";
import type { WikiLinkResolution, WikiPageRef } from "../../../shared/protocol/wiki.ts";
import { deletingPathExtension, nfc, splitOmittingEmpty, swiftCompare, trimWhitespaces } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";

const LINK_PATTERN = /(!?)\[[^\]]*\]\(([^)]*)\)/g;
const WIKILINK_PATTERN = /(!?)\[\[([^\]\n]+)\]\]/g;

export type WikilinkResolver = (target: string) => string | null;

export function rewriteForView(markdown: string, pagePath: string, resolveWikilink: WikilinkResolver): string {
  const out: string[] = [];
  let inFence = false;
  for (const line of markdown.split("\n")) {
    if (trimWhitespaces(line).startsWith("```")) {
      inFence = !inFence;
      out.push(line);
      continue;
    }
    if (inFence) {
      out.push(line);
      continue;
    }
    let result = "";
    for (const [segment, isCode] of codeSegments(line)) {
      result += isCode ? segment : rewriteSegment(segment, pagePath, resolveWikilink);
    }
    out.push(result);
  }
  return out.join("\n");
}

function rewriteSegment(segment: string, pagePath: string, resolveWikilink: WikilinkResolver): string {
  const images: string[] = [];
  const held = holdImages(segment, pagePath, images);
  const rewritten = rewriteWikilinks(rewriteLinks(held, pagePath), resolveWikilink);
  return images.length === 0 ? rewritten : rewritten.replace(HELD_IMAGE, (_whole, index: string) => images[Number(index)] ?? "");
}

const HOLD_OPEN = "\uE000";
const HOLD_CLOSE = "\uE001";
const HELD_IMAGE = /\uE000(\d+)\uE001/g;

const IMAGE_ALT_MAX = 500;
const IMAGE_DESTINATION_MAX = 1000;

function holdImages(segment: string, pagePath: string, held: string[]): string {
  if (!segment.includes("![") || segment.includes(HOLD_OPEN) || segment.includes(HOLD_CLOSE)) return segment;
  let out = "";
  let index = 0;
  for (;;) {
    const start = segment.indexOf("![", index);
    if (start < 0) break;
    const image = imageAt(segment, start);
    if (image === null) {
      out += segment.slice(index, start + 2);
      index = start + 2;
      continue;
    }
    out += `${segment.slice(index, start)}${HOLD_OPEN}${held.length}${HOLD_CLOSE}`;
    const destination = imageDestination(image.destination, pagePath);
    held.push(destination === null ? segment.slice(start, image.end) : `![${image.alt}](${destination})`);
    index = image.end;
  }
  return out + segment.slice(index);
}

function imageAt(segment: string, start: number): { alt: string; destination: string; end: number } | null {
  let depth = 0;
  let altEnd = start + 2;
  const altLimit = Math.min(segment.length, altEnd + IMAGE_ALT_MAX + 1);
  for (; altEnd < altLimit; altEnd += 1) {
    const ch = segment[altEnd];
    if (ch === "\\") altEnd += 1;
    else if (ch === "[") depth += 1;
    else if (ch === "]") {
      if (depth === 0) break;
      depth -= 1;
    }
  }
  if (altEnd >= altLimit || segment[altEnd + 1] !== "(") return null;
  const open = altEnd + 2;
  const limit = Math.min(segment.length, open + IMAGE_DESTINATION_MAX + 1);
  let parens = 0;
  let quote: string | undefined;
  for (let index = open; index < limit; index += 1) {
    const ch = segment[index]!;
    if (ch === "\\") {
      index += 1;
    } else if (quote !== undefined) {
      if (ch === quote) quote = undefined;
    } else if ((ch === '"' || ch === "'") && /[ \t]/.test(segment[index - 1] ?? "")) {
      quote = ch;
    } else if (ch === "(") {
      parens += 1;
    } else if (ch === ")") {
      if (parens === 0) return { alt: segment.slice(start + 2, altEnd), destination: segment.slice(open, index), end: index + 1 };
      parens -= 1;
    }
  }
  return null;
}

function imageDestination(raw: string, pagePath: string): string | null {
  let path = trimWhitespaces(raw);
  let title = "";
  if (path.startsWith("<")) {
    const close = path.indexOf(">");
    if (close < 0) return null;
    title = trimWhitespaces(path.slice(close + 1));
    path = path.slice(1, close);
  } else {
    const quoted = /^(.*?)[ \t]+("[^"]*"|'[^']*')$/.exec(path);
    if (quoted) {
      path = trimWhitespaces(quoted[1]!);
      title = quoted[2]!;
    }
  }
  if (path === "" || path.startsWith("#") || path.startsWith("//") || /^[A-Za-z][A-Za-z0-9+.-]*:/.test(path)) return null;
  let decoded = path;
  try {
    decoded = decodeURIComponent(path);
  } catch {
  }
  const resolved = decoded.startsWith("/") ? normalizeFromRoot(decoded) : normalize(decoded, pagePath);
  return `${viewHref(resolved)}${title === "" ? "" : ` ${title}`}`;
}

function rewriteLinks(segment: string, pagePath: string): string {
  let rewritten = segment;
  for (const match of [...segment.matchAll(LINK_PATTERN)].reverse()) {
    if (match[1] === "!") continue;
    const dest = match[2] ?? "";
    const newDest = rewriteDestination(dest, pagePath);
    if (newDest === null) continue;
    const end = match.index + match[0].length - 1;
    const start = end - dest.length;
    const space = newDest.indexOf(" ");
    const url = space < 0 ? newDest : newDest.slice(0, space);
    const title = space < 0 ? "" : newDest.slice(space);
    rewritten = `${rewritten.slice(0, start)}#${url.replaceAll("(", "%28")}${title}${rewritten.slice(end)}`;
  }
  return rewritten;
}

function rewriteWikilinks(segment: string, resolve: WikilinkResolver): string {
  return segment.replace(WIKILINK_PATTERN, (whole, _bang: string, raw: string) => {
    const inner = raw.replaceAll("\\|", "|");
    const target = wikilinkTarget(inner);
    if (target === null) return whole;
    const pipe = /\\?\|/.exec(inner);
    const body = trimWhitespaces(pipe ? inner.slice(0, pipe.index) : inner);
    const alias = pipe ? trimWhitespaces(inner.slice(pipe.index + pipe[0].length)) : "";
    const hash = body.indexOf("#");
    const rawFragment = hash >= 0 ? body.slice(hash + 1) : "";
    const fragment = rawFragment === "" || rawFragment.startsWith("^") ? undefined : rawFragment;
    const resolved = resolve(target);
    const label = (alias === "" ? body : alias).replaceAll("[", "\\[");
    return `[${label}](${viewHref(resolved ?? `${target}.md`, fragment)})`;
  });
}

export function viewHref(path: string, fragment?: string): string {
  return `#${renderedURLString(path, fragment)}`.replaceAll("(", "%28").replaceAll(")", "%29");
}

export function wikilinkResolver(index: WikiIndex, source: string): WikilinkResolver {
  let neighbours: string[] | undefined;
  const loadNeighbours = (): string[] => {
    if (neighbours !== undefined) return neighbours;
    const graph = index.graph(undefined, false);
    const key = nfc(source);
    const self = graph.nodes.findIndex((node) => node.id === key);
    const found: string[] = [];
    if (self >= 0) {
      for (const edge of graph.edges) {
        if (edge.source === self) found.push(graph.nodes[edge.target]!.id);
        else if (edge.target === self) found.push(graph.nodes[edge.source]!.id);
      }
    }
    neighbours = found;
    return found;
  };
  const sourceDirs = splitOmittingEmpty(source, "/").slice(0, -1);
  const rank = (id: string): [number, number] => {
    const parts = splitOmittingEmpty(id, "/");
    let shared = 0;
    while (shared < parts.length - 1 && shared < sourceDirs.length && parts[shared] === sourceDirs[shared]) shared += 1;
    return [-shared, parts.length];
  };
  return (raw) => {
    const target = nfc(raw);
    for (const candidate of [target, `${target}.md`, normalize(`${target}.md`, source)]) {
      const page = index.page(candidate);
      if (page) return page.id;
    }
    const stem = stemKey(target);
    const candidates = loadNeighbours().filter((id) => stemKey(deletingPathExtension(id)) === stem);
    candidates.sort((a, b) => {
      const [sharedA, depthA] = rank(a);
      const [sharedB, depthB] = rank(b);
      return sharedA - sharedB || depthA - depthB || swiftCompare(a, b);
    });
    return candidates[0] ?? null;
  };
}

export function outgoingLinks(index: WikiIndex, pageID: string, text: string): { outgoing: WikiPageRef[]; broken: string[] } {
  const parsed = parseDocument(text, pageID);
  const resolve = wikilinkResolver(index, pageID);
  const self = nfc(pageID);
  const seen = new Set<string>();
  const outgoing: WikiPageRef[] = [];
  const broken: string[] = [];
  const addPage = (id: string): void => {
    if (id === self || seen.has(id)) return;
    seen.add(id);
    const page = index.page(id);
    if (page) outgoing.push({ id: page.id, title: page.title });
  };
  const addBroken = (target: string): void => {
    const key = `?${target}`;
    if (seen.has(key)) return;
    seen.add(key);
    broken.push(target);
  };
  for (const link of parsed.links) {
    const existing = index.resolveExisting(link);
    if (existing !== null) {
      addPage(existing);
      continue;
    }
    const path = index.filePath(link);
    if (path === null || !existsSync(path)) addBroken(link);
  }
  for (const target of parsed.wikilinks) {
    const resolved = resolve(target);
    if (resolved !== null) addPage(resolved);
    else addBroken(target);
  }
  return { outgoing, broken };
}

const brokenLinkMessage = (path: string): string => t("Link target not found: {path}", { path });

export async function classifyLink(
  index: WikiIndex, from: string, href: string, refresh: () => Promise<void>,
): Promise<WikiLinkResolution> {
  const target = linkTarget(from, href);
  if (target === null) return { kind: "external" };
  const page = (id: string): WikiLinkResolution =>
    target.fragment === undefined ? { kind: "page", id } : { kind: "page", id, fragment: target.fragment };
  const broken: WikiLinkResolution = { kind: "broken", message: brokenLinkMessage(target.path) };

  const existing = index.resolveExisting(target.path);
  if (existing !== null) return page(existing);
  const path = index.filePath(target.path);
  if (path === null) return broken;
  let stats;
  try {
    stats = statSync(path);
  } catch {
    return broken;
  }
  if (stats.isDirectory()) return { kind: "reveal", path };
  if (wikiFileKind(path) !== undefined) {
    const id = index.pageID(path);
    return id === null ? broken : page(id);
  }
  if (wikiDocumentFormat(path) === undefined) return { kind: "open", path };
  await refresh();
  const refreshed = index.resolveExisting(target.path);
  return refreshed === null ? broken : page(refreshed);
}

export function linkTarget(from: string, href: string): { path: string; fragment?: string } | null {
  const rendered = href.startsWith(WIKI_HREF_PREFIX) ? href.slice(1) : href;
  const direct = targetFromRendered(rendered);
  if (direct !== null) return direct;
  const rewritten = rewriteDestination(href, from);
  return rewritten === null ? null : targetFromRendered(rewritten.split(/[ \t]/)[0]!);
}
