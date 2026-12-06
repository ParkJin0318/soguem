import { existsSync, readFileSync, statSync } from "node:fs";
import { decodeHtmlEntities } from "../../core/data/wiki/html-page.ts";
import type { WikiIndex } from "../../core/data/wiki/wiki-index.ts";
import { imageMediaType } from "../../../shared/wiki/file-kind.ts";
import { hrefTarget } from "../../../shared/wiki/link.ts";
import type { WikiOutlineItem } from "../../../shared/protocol/wiki.ts";
import { lastPathComponent, nfc, pathExtension, trimWhitespacesAndNewlines } from "../../../shared/strings.ts";
import { wikiImageSource } from "./wiki-files.ts";
import { viewHref } from "./wiki-render.ts";

export const WIKI_HTML_IMAGE_BUDGET_BYTES = 16 * 1024 * 1024;

const STYLESHEET_MAX_BYTES = 1024 * 1024;

const OUTLINE_MAX = 400;

const HEADING_ID_PREFIX = "wiki-heading-";

const OUTLINE_SKIPPED = "nav, aside, footer, template";

export interface WikiHtmlView {
  html: string;
  outline: WikiOutlineItem[];
  htmlPlain?: true;
}

export function htmlForView(index: WikiIndex, pageID: string, html: string): WikiHtmlView {
  let budget = WIKI_HTML_IMAGE_BUDGET_BYTES;
  const self = nfc(pageID);
  const target = (raw: string | null) => hrefTarget(decodeHtmlEntities(raw ?? ""), pageID);
  const titles = new Map<string, string | null>();
  const titleOf = (path: string): string | null => {
    let title = titles.get(path);
    if (title === undefined) titles.set(path, (title = linkTitle(index, path)));
    return title;
  };
  const source = selfReference(html);
  const outline: WikiOutlineItem[] = [];
  let headings = 0;
  let skipped = 0;
  let styled = false;
  let heading: string[] | undefined;
  const rewritten = new HTMLRewriter()
    .on("style", {
      element() {
        styled = true;
      },
    })
    .on(OUTLINE_SKIPPED, {
      element(element) {
        skipped += 1;
        element.onEndTag(() => { skipped = Math.max(0, skipped - 1); });
      },
    })
    .on("link[href]", {
      element(element) {
        const rel = (element.getAttribute("rel") ?? "").toLowerCase().split(/\s+/);
        if (!rel.includes("stylesheet")) return;
        styled = true;
        const sheet = target(element.getAttribute("href"));
        const css = sheet === null ? undefined : stylesheet(index, sheet.path);
        if (css !== undefined) element.replace(`<style>${css.replace(/<\/style/gi, "<\\/style")}</style>`, { html: true });
      },
    })
    .on("img[src]", {
      element(element) {
        const image = target(element.getAttribute("src"));
        if (image === null || imageMediaType(image.path) === undefined) return;
        const path = index.filePath(image.path);
        if (path === null) return;
        let size: number;
        try {
          size = statSync(path).size;
        } catch {
          return;
        }
        if (size > budget) return;
        let src: string;
        try {
          src = wikiImageSource(index, image.path);
        } catch {
          return;
        }
        budget -= size;
        element.setAttribute("src", src);
        element.removeAttribute("srcset");
      },
    })
    .on("a[href]", {
      element(element) {
        const raw = element.getAttribute("href");
        const link = target(raw);
        if (link === null) {
          const inside = source === undefined ? undefined : sectionOf(source, decodeHtmlEntities(raw ?? ""));
          if (inside !== undefined) element.setAttribute("href", `#${encodeURIComponent(inside)}`);
          return;
        }
        if (nfc(link.path) === self) {
          element.setAttribute("href", link.fragment === undefined ? "#" : `#${encodeURIComponent(link.fragment)}`);
          return;
        }
        element.setAttribute("href", viewHref(link.path, link.fragment));
        const title = titleOf(link.path);
        if (title === null) element.setAttribute("data-link-missing", link.path.replaceAll("&", "&amp;"));
        else element.setAttribute("data-link-title", title.replaceAll("&", "&amp;"));
      },
    })
    .on("h1, h2, h3, h4, h5, h6", {
      element(element) {
        headings += 1;
        if (skipped > 0 || outline.length >= OUTLINE_MAX) return;
        const level = Number(element.tagName.slice(1));
        const written = element.getAttribute("id");
        let anchor = written === null ? "" : decodeHtmlEntities(written);
        if (anchor === "") {
          anchor = `${HEADING_ID_PREFIX}${headings}`;
          element.setAttribute("id", anchor);
        }
        const buffer: string[] = [];
        heading = buffer;
        element.onEndTag(() => {
          if (heading === buffer) heading = undefined;
          const text = trimWhitespacesAndNewlines(decodeHtmlEntities(buffer.join("")).replace(/\s+/g, " "));
          if (text !== "") outline.push({ level, text, anchor });
        });
      },
      text(chunk) {
        heading?.push(chunk.text);
      },
    })
    .transform(html);
  return styled ? { html: rewritten, outline } : { html: rewritten, outline, htmlPlain: true };
}

interface SelfReference {
  page: string;
  root: string;
  ids: ReadonlySet<string>;
}

const SELF_URL_HINT = /<meta[^>]+name\s*=\s*["']?url["'\s>]|rel\s*=\s*["']?canonical/i;

function selfReference(html: string): SelfReference | undefined {
  if (!SELF_URL_HINT.test(html)) return undefined;
  let page: string | undefined;
  const ids = new Set<string>();
  const remember = (raw: string | null): void => {
    if (page !== undefined || raw === null) return;
    page = pageKey(decodeHtmlEntities(raw));
  };
  new HTMLRewriter()
    .on("meta[name][content]", {
      element(element) {
        if ((element.getAttribute("name") ?? "").trim().toLowerCase() === "url") remember(element.getAttribute("content"));
      },
    })
    .on("link[rel][href]", {
      element(element) {
        if ((element.getAttribute("rel") ?? "").toLowerCase().split(/\s+/).includes("canonical")) remember(element.getAttribute("href"));
      },
    })
    .on("[id], a[name]", {
      element(element) {
        const id = element.getAttribute("id") ?? element.getAttribute("name");
        if (id !== null) ids.add(decodeHtmlEntities(id));
      },
    })
    .transform(html);
  return page === undefined ? undefined : { page, root: page.split("/")[0]!, ids };
}

function pageKey(url: string): string | undefined {
  try {
    const parsed = new URL(url.trim());
    if (parsed.protocol !== "https:" && parsed.protocol !== "http:") return undefined;
    return `${parsed.host}${parsed.pathname.replace(/\/$/, "")}${parsed.search}`;
  } catch {
    return undefined;
  }
}

function sectionOf(self: SelfReference, href: string): string | undefined {
  const hash = href.indexOf("#");
  const page = hash < 0 ? undefined : pageKey(href.slice(0, hash));
  if (page !== self.page && page !== self.root) return undefined;
  const raw = href.slice(hash + 1);
  let section = raw;
  try {
    section = decodeURIComponent(raw);
  } catch {
  }
  return self.ids.has(section) ? section : self.ids.has(raw) ? raw : undefined;
}

function linkTitle(index: WikiIndex, path: string): string | null {
  const existing = index.resolveExisting(path);
  if (existing !== null) return index.page(existing)?.title ?? lastPathComponent(existing);
  const file = index.filePath(path);
  return file !== null && existsSync(file) ? lastPathComponent(path) : null;
}

function stylesheet(index: WikiIndex, id: string): string | undefined {
  if (pathExtension(id).toLowerCase() !== "css") return undefined;
  const path = index.filePath(id);
  if (path === null) return undefined;
  try {
    if (statSync(path).size > STYLESHEET_MAX_BYTES) return undefined;
    return readFileSync(path, "utf8");
  } catch {
    return undefined;
  }
}
