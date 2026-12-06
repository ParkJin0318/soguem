import { scanHtml } from "./html.ts";

export const MAX_CHARS = 1500;
const BLOCK = new Set(["p", "li", "tr", "pre", "blockquote", "dt", "dd", "figcaption", "caption", "h1", "h2", "h3", "h4", "br",
  "table", "ul", "ol", "section", "details", "summary", "aside"]);
const CELL = new Set(["td", "th"]);
const SKIP = new Set(["script", "style", "svg", "nav"]);

export interface Chunk {
  ord: number;
  anchor: string | null;
  heading: string;
  text: string;
}

function clean(parts: readonly string[]): string {
  return parts.join("").split("\n").map((line) => line.split(/\s+/).filter((word) => word !== "").join(" ")).filter((line) => line !== "").join("\n");
}

function split(text: string, limit: number): string[] {
  if ([...text].length <= limit) return [text];
  const out: string[] = [];
  let current = "";
  for (let paragraph of text.split("\n")) {
    while ([...paragraph].length > limit) {
      if (current !== "") {
        out.push(current);
        current = "";
      }
      const chars = [...paragraph];
      out.push(chars.slice(0, limit).join(""));
      paragraph = chars.slice(limit).join("");
    }
    if (current !== "" && [...current].length + 1 + [...paragraph].length > limit) {
      out.push(current);
      current = paragraph;
    } else {
      current = current !== "" ? `${current}\n${paragraph}` : paragraph;
    }
  }
  if (current !== "") out.push(current);
  return out;
}

export function chunksOf(text: string, title?: string, limit = MAX_CHARS): Chunk[] {
  let inArticle = false;
  let pageTitle = "";
  const sections: [string | null, string | null, string[]][] = [[null, null, []]];
  let heading: string | undefined;
  let headingBuffer: string[] = [];
  let skip = 0;

  const start = (tag: string, attrs: [string, string | null][]) => {
    if (tag === "article") inArticle = true;
    if (!inArticle) return;
    if (SKIP.has(tag)) skip += 1;
    if (tag === "h1" || tag === "h2") {
      heading = tag;
      headingBuffer = [];
      if (tag === "h2") sections.push([new Map(attrs).get("id") ?? null, null, []]);
    } else if (BLOCK.has(tag)) sections.at(-1)![2].push("\n");
    else if (CELL.has(tag)) sections.at(-1)![2].push(" | ");
  };
  const end = (tag: string) => {
    if (tag === "article") inArticle = false;
    if (SKIP.has(tag)) skip = Math.max(0, skip - 1);
    if (tag === heading) {
      const value = headingBuffer.join("").split(/\s+/).filter((word) => word !== "").join(" ");
      if (tag === "h1") pageTitle = value;
      else sections.at(-1)![1] = value;
      heading = undefined;
    } else if (BLOCK.has(tag)) sections.at(-1)![2].push("\n");
  };

  scanHtml(text, {
    start(tag) {
      start(tag.name, tag.attrs);
      if (tag.selfClosing) end(tag.name);
    },
    end,
    data(value) {
      if (!inArticle || skip > 0) return;
      if (heading !== undefined) headingBuffer.push(value);
      else sections.at(-1)![2].push(value);
    },
  });

  const name = title || pageTitle;
  const out: Chunk[] = [];
  for (const [anchor, h2, parts] of sections) {
    const body = clean(parts);
    if (body === "" && !h2) continue;
    const head = h2 ? `${name} > ${h2}` : name;
    const pieces = split(body, limit);
    for (const piece of pieces.length > 0 ? pieces : [""]) out.push({ ord: out.length, anchor, heading: head, text: piece });
  }
  return out;
}
