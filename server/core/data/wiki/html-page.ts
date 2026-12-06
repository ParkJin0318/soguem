import { wikiDocumentFormat } from "../../../../shared/wiki/file-kind.ts";
import { hrefTarget } from "../../../../shared/wiki/link.ts";
import { nfc, trimWhitespacesAndNewlines } from "../../../../shared/strings.ts";
import type { WikiPageParseResult } from "./page-parser.ts";

export interface WikiHtmlParseResult extends WikiPageParseResult {
  body: string;
}

const SKIPPED_TAGS: ReadonlySet<string> = new Set(["script", "style", "template", "noscript", "title"]);

const BLOCK_TAGS: ReadonlySet<string> = new Set([
  "address", "article", "aside", "blockquote", "br", "caption", "dd", "details", "div", "dl", "dt", "figcaption", "figure",
  "footer", "h1", "h2", "h3", "h4", "h5", "h6", "header", "hr", "li", "main", "nav", "ol", "p", "pre", "section", "summary",
  "table", "td", "th", "tr", "ul",
]);

const HEADING_TAG = /^h[1-6]$/;

export function parseHtmlPage(text: string, pagePath: string): WikiHtmlParseResult {
  const body: string[] = [];
  const headings: string[] = [];
  const links: string[] = [];
  const seen = new Set<string>();
  let title: string[] | undefined;
  let inTitle = false;
  let firstH1: string | undefined;
  let heading: string[] | undefined;
  let skipped = 0;

  new HTMLRewriter()
    .on("*", {
      element(element) {
        const tag = element.tagName.toLowerCase();
        if (BLOCK_TAGS.has(tag)) body.push("\n");
        if (SKIPPED_TAGS.has(tag)) {
          skipped += 1;
          const firstTitle = tag === "title" && title === undefined;
          if (firstTitle) {
            title = [];
            inTitle = true;
          }
          element.onEndTag(() => {
            skipped = Math.max(0, skipped - 1);
            if (firstTitle) inTitle = false;
          });
        } else if (HEADING_TAG.test(tag)) {
          const buffer: string[] = [];
          heading = buffer;
          element.onEndTag(() => {
            const text = collapse(decodeHtmlEntities(buffer.join("")));
            if (heading === buffer) heading = undefined;
            if (text === "") return;
            headings.push(text);
            if (tag === "h1" && firstH1 === undefined) firstH1 = text;
          });
        } else if (tag === "a") {
          const href = element.getAttribute("href");
          if (href === null) return;
          const target = hrefTarget(decodeHtmlEntities(href), pagePath);
          if (target === null || target.path.startsWith("..") || wikiDocumentFormat(target.path) === undefined) return;
          const key = nfc(target.path);
          if (seen.has(key)) return;
          seen.add(key);
          links.push(target.path);
        }
      },
    })
    .onDocument({
      text(chunk) {
        if (chunk.text === "") return;
        if (inTitle) title?.push(chunk.text);
        if (skipped > 0) return;
        body.push(chunk.text);
        heading?.push(chunk.text);
      },
    })
    .transform(text);

  const titleText = title === undefined ? "" : collapse(decodeHtmlEntities(title.join("")));
  const resolvedTitle = titleText !== "" ? titleText : firstH1;
  const plain = decodeHtmlEntities(body.join(""))
    .replace(/[ \t\f\v ]+/g, " ")
    .replace(/ *\n[\s]*/g, "\n");
  const result = { headings, links, wikilinks: [], body: trimWhitespacesAndNewlines(plain) };
  return resolvedTitle === undefined ? result : { ...result, title: resolvedTitle };
}

export function htmlMetadata(text: string): { key: string; values: string[] }[] {
  const fields = new Map<string, string[]>();
  new HTMLRewriter()
    .on("meta[name][content]", {
      element(element) {
        const key = trimWhitespacesAndNewlines(decodeHtmlEntities(element.getAttribute("name") ?? ""));
        if (key === "" || IGNORED_META.has(key.toLowerCase())) return;
        const value = trimWhitespacesAndNewlines(decodeHtmlEntities(element.getAttribute("content") ?? ""));
        const values = fields.get(key) ?? [];
        if (value !== "") values.push(value);
        fields.set(key, values);
      },
    })
    .transform(text);
  return [...fields].map(([key, values]) => ({ key, values }));
}

const IGNORED_META: ReadonlySet<string> = new Set(["viewport", "color-scheme"]);

const NAMED_ENTITIES: Readonly<Record<string, string>> = {
  amp: "&", lt: "<", gt: ">", quot: "\"", apos: "'", nbsp: " ",
  middot: "·", hellip: "…", ndash: "–", mdash: "—", lsquo: "‘", rsquo: "’", ldquo: "“", rdquo: "”",
  larr: "←", rarr: "→", uarr: "↑", darr: "↓", times: "×", copy: "©", reg: "®", bull: "•",
};

export function decodeHtmlEntities(text: string): string {
  if (!text.includes("&")) return text;
  return text.replace(/&(#[0-9]{1,7}|#[xX][0-9a-fA-F]{1,6}|[A-Za-z][A-Za-z0-9]{1,31});/g, (whole, name: string) => {
    if (name.startsWith("#")) {
      const code = name[1] === "x" || name[1] === "X" ? Number.parseInt(name.slice(2), 16) : Number.parseInt(name.slice(1), 10);
      return code > 0 && code <= 0x10ffff && (code < 0xd800 || code > 0xdfff) ? String.fromCodePoint(code) : whole;
    }
    return Object.hasOwn(NAMED_ENTITIES, name) ? NAMED_ENTITIES[name]! : whole;
  });
}

function collapse(text: string): string {
  return trimWhitespacesAndNewlines(text.replace(/\s+/g, " "));
}
