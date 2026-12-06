import { decodeHtmlEntities } from "../wiki/html-page.ts";

export const MAX_CHARS = 1500;

export interface Chunk {
  ord: number;
  anchor?: string;
  heading: string;
  text: string;
}

export interface HtmlDocument {
  title: string;
  meta: Record<string, string>;
  chunks: Chunk[];
}

const BLOCK: ReadonlySet<string> = new Set([
  "p", "li", "tr", "pre", "blockquote", "dt", "dd", "figcaption", "caption", "h1", "h2", "h3", "h4", "br",
  "table", "ul", "ol", "section", "details", "summary", "aside",
]);
const CELL: ReadonlySet<string> = new Set(["td", "th"]);
const SKIP: ReadonlySet<string> = new Set(["script", "style", "svg", "nav"]);
const RAW_TEXT: ReadonlySet<string> = new Set(["script", "style"]);

type Token =
  | { kind: "start"; tag: string; attrs: Record<string, string> }
  | { kind: "end"; tag: string }
  | { kind: "text"; text: string };

const MARKUP = /<!--[\s\S]*?-->|<!\[CDATA\[[\s\S]*?\]\]>|<![^>]*>|<\?[^>]*>|<\/\s*([A-Za-z][A-Za-z0-9-]*)\s*>|<([A-Za-z][A-Za-z0-9-]*)((?:\s+[^\s"'>/=]+(?:\s*=\s*(?:"[^"]*"|'[^']*'|[^\s"'=<>`]+))?)*)\s*(\/?)>/g;
const ATTRIBUTE = /([^\s"'>/=]+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`]+)))?/g;

export function* htmlTokens(html: string): Generator<Token> {
  MARKUP.lastIndex = 0;
  let at = 0;
  for (let match = MARKUP.exec(html); match !== null; match = MARKUP.exec(html)) {
    if (match.index > at) yield { kind: "text", text: decodeHtmlEntities(html.slice(at, match.index)) };
    at = MARKUP.lastIndex;
    const [, endTag, startTag, rawAttributes, selfClosing] = match;
    if (endTag !== undefined) {
      yield { kind: "end", tag: endTag.toLowerCase() };
    } else if (startTag !== undefined) {
      const tag = startTag.toLowerCase();
      yield { kind: "start", tag, attrs: attributes(rawAttributes ?? "") };
      if (selfClosing === "/") {
        yield { kind: "end", tag };
      } else if (RAW_TEXT.has(tag)) {
        const close = html.toLowerCase().indexOf(`</${tag}`, at);
        const stop = close < 0 ? html.length : close;
        if (stop > at) yield { kind: "text", text: html.slice(at, stop) };
        at = stop;
        MARKUP.lastIndex = stop;
      }
    }
  }
  if (at < html.length) yield { kind: "text", text: decodeHtmlEntities(html.slice(at)) };
}

function attributes(raw: string): Record<string, string> {
  const out: Record<string, string> = {};
  for (const match of raw.matchAll(ATTRIBUTE)) {
    const name = match[1]!.toLowerCase();
    if (Object.hasOwn(out, name)) continue;
    out[name] = decodeHtmlEntities(match[2] ?? match[3] ?? match[4] ?? "");
  }
  return out;
}

interface Section {
  anchor: string | undefined;
  heading: string | undefined;
  parts: string[];
}

export function htmlChunks(html: string, limit = MAX_CHARS): HtmlDocument {
  const hasArticle = /<article[\s>]/i.test(html);
  const container = hasArticle ? "article" : "body";
  let inside = false;
  let skip = 0;
  let heading: string | undefined;
  let headingParts: string[] = [];
  const titleParts: string[] = [];
  let inTitle = false;
  let sawTitle = false;
  let h1 = "";
  const meta: Record<string, string> = {};
  const sections: Section[] = [{ anchor: undefined, heading: undefined, parts: [] }];
  const last = (): Section => sections[sections.length - 1]!;

  for (const token of htmlTokens(html)) {
    if (token.kind === "start") {
      const { tag, attrs } = token;
      if (tag === "title") {
        inTitle = true;
        sawTitle = true;
      }
      if (tag === "meta" && attrs.name !== undefined) meta[attrs.name] = (attrs.content ?? "").trim();
      if (tag === container) inside = true;
      if (!inside) continue;
      if (SKIP.has(tag)) skip += 1;
      if (tag === "h1" || tag === "h2") {
        heading = tag;
        headingParts = [];
        if (tag === "h2") sections.push({ anchor: attrs.id, heading: undefined, parts: [] });
      } else if (BLOCK.has(tag)) {
        last().parts.push("\n");
      } else if (CELL.has(tag)) {
        last().parts.push(" | ");
      }
    } else if (token.kind === "end") {
      const { tag } = token;
      if (tag === "title") inTitle = false;
      if (tag === container) inside = false;
      if (SKIP.has(tag)) skip = Math.max(0, skip - 1);
      if (tag === heading) {
        const text = collapse(headingParts.join(""));
        if (tag === "h1") h1 = text;
        else last().heading = text;
        heading = undefined;
      } else if (BLOCK.has(tag)) {
        last().parts.push("\n");
      }
    } else {
      if (inTitle) titleParts.push(token.text);
      if (!inside || skip > 0) continue;
      if (heading !== undefined) headingParts.push(token.text);
      else last().parts.push(token.text);
    }
  }

  const title = titleParts.join("");
  const pageTitle = sawTitle && title !== "" ? title : h1;
  const chunks: Chunk[] = [];
  for (const section of sections) {
    const text = clean(section.parts);
    if (text === "" && section.heading === undefined) continue;
    const label = section.heading !== undefined ? `${pageTitle} > ${section.heading}` : pageTitle;
    const pieces = splitText(text, limit);
    for (const piece of pieces.length > 0 ? pieces : [""]) {
      chunks.push({ ord: chunks.length, ...(section.anchor !== undefined ? { anchor: section.anchor } : {}), heading: label, text: piece });
    }
  }
  return { title: pageTitle, meta, chunks };
}

const MD_HEADING = /^(#{1,6})\s+(.*?)\s*#*\s*$/;
const FENCE = /^\s*(```|~~~)/;

export function markdownChunks(markdown: string, fallbackTitle: string, limit = MAX_CHARS): { title: string; chunks: Chunk[] } {
  const body = markdown.replace(/^---\n[\s\S]*?\n---\n?/, "");
  let title: string | undefined;
  const sections: { heading: string | undefined; lines: string[] }[] = [{ heading: undefined, lines: [] }];
  let fenced = false;
  for (const line of body.split("\n")) {
    if (FENCE.test(line)) fenced = !fenced;
    const match = fenced ? null : MD_HEADING.exec(line);
    if (match !== null && match[1] === "#" && title === undefined) {
      title = match[2]!;
      continue;
    }
    if (match !== null && match[1] === "##") {
      sections.push({ heading: match[2]!, lines: [] });
      continue;
    }
    sections[sections.length - 1]!.lines.push(match !== null ? match[2]! : line);
  }
  const pageTitle = title ?? fallbackTitle;
  return { title: pageTitle, chunks: textChunks(pageTitle, sections.map((s) => ({ heading: s.heading, text: s.lines.join("\n") })), limit) };
}

export function textChunks(title: string, sections: readonly { heading?: string | undefined; text: string }[], limit = MAX_CHARS): Chunk[] {
  const chunks: Chunk[] = [];
  for (const section of sections) {
    const text = clean([section.text]);
    if (text === "") continue;
    const label = section.heading !== undefined && section.heading !== "" ? `${title} > ${section.heading}` : title;
    for (const piece of splitText(text, limit)) chunks.push({ ord: chunks.length, heading: label, text: piece });
  }
  return chunks;
}

function collapse(text: string): string {
  return text.split(/\s+/u).filter((word) => word !== "").join(" ");
}

function clean(parts: readonly string[]): string {
  return parts.join("").split("\n").map(collapse).filter((line) => line !== "").join("\n");
}

export function splitText(text: string, limit: number): string[] {
  if (Array.from(text).length <= limit) return text === "" ? [] : [text];
  const out: string[] = [];
  let current: string[] = [];
  for (const paragraph of text.split("\n")) {
    let letters = Array.from(paragraph);
    while (letters.length > limit) {
      if (current.length > 0) {
        out.push(current.join(""));
        current = [];
      }
      out.push(letters.slice(0, limit).join(""));
      letters = letters.slice(limit);
    }
    if (current.length > 0 && current.length + 1 + letters.length > limit) {
      out.push(current.join(""));
      current = letters;
    } else {
      current = current.length > 0 ? [...current, "\n", ...letters] : letters;
    }
  }
  if (current.length > 0) out.push(current.join(""));
  return out;
}
