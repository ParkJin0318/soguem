import { parseFrontmatter, splitFrontmatter } from "../../../shared/frontmatter.ts";
import type { WikiLinkPreview } from "../../../shared/protocol/wiki.ts";
import { wikiDocumentFormat } from "../../../shared/wiki/file-kind.ts";
import { htmlMetadata, parseHtmlPage } from "../../core/data/wiki/html-page.ts";
import type { WikiIndex } from "../../core/data/wiki/wiki-index.ts";
import { trimWhitespacesAndNewlines } from "../../../shared/strings.ts";
import { linkTarget } from "./wiki-render.ts";
import { t } from "../../../shared/i18n.ts";

const SUMMARY_MAX = 280;

const SUMMARY_KEYS: ReadonlySet<string> = new Set(["description", "summary"]);

export function linkPreview(index: WikiIndex, from: string, href: string): WikiLinkPreview {
  const target = linkTarget(from, href);
  if (target === null) throw new Error(t("This link isn't inside the vault."));
  const id = index.resolveExisting(target.path);
  const page = id === null ? undefined : index.page(id);
  if (id === null || page === undefined) throw new Error(t("Link target not found: {path}", { path: target.path }));
  let text: string | undefined;
  try {
    text = index.content(id);
  } catch {
    text = undefined;
  }
  const summary = text === undefined ? undefined : pageSummary(id, page.title, text);
  return summary === undefined ? { id, title: page.title } : { id, title: page.title, summary };
}

function pageSummary(id: string, title: string, text: string): string | undefined {
  const raw = wikiDocumentFormat(id) === "html" ? htmlSummary(id, title, text) : markdownSummary(text);
  if (raw === undefined) return undefined;
  const collapsed = trimWhitespacesAndNewlines(raw.replace(/\s+/g, " "));
  if (collapsed === "") return undefined;
  return collapsed.length > SUMMARY_MAX ? `${collapsed.slice(0, SUMMARY_MAX).trimEnd()}…` : collapsed;
}

function htmlSummary(id: string, title: string, text: string): string | undefined {
  const described = htmlMetadata(text).find((field) => field.key.toLowerCase() === "description")?.values[0];
  if (described !== undefined) return described;
  const lines = parseHtmlPage(text, id).body.split("\n").map((line) => line.trim()).filter((line) => line !== "");
  if (lines[0] === title) lines.shift();
  return lines.length === 0 ? undefined : lines.join(" ");
}

function markdownSummary(text: string): string | undefined {
  const split = splitFrontmatter(text);
  if (split.frontmatterText !== null) {
    for (const field of parseFrontmatter(split.frontmatterText).fields) {
      if (SUMMARY_KEYS.has(field.key.toLowerCase()) && field.value.kind !== "list" && field.value.value !== "") return field.value.value;
    }
  }
  let inFence = false;
  for (const block of split.body.split(/\n\s*\n/)) {
    const lines = block.split("\n");
    const first = lines[0]?.trim() ?? "";
    const fences = lines.filter((line) => line.trim().startsWith("```")).length;
    if (inFence || first.startsWith("```")) {
      if (fences % 2 === 1) inFence = !inFence;
      continue;
    }
    if (first === "" || first.startsWith("#") || first.startsWith("|") || first.startsWith(">") || first.startsWith("<") || /^(-{3,}|\*{3,})$/.test(first)) continue;
    return lines
      .join(" ")
      .replace(/!\[[^\]]*\]\([^)]*\)/g, "")
      .replace(/\[([^\]]*)\]\([^)]*\)/g, "$1")
      .replace(/\[\[([^\]|]*)\|([^\]]*)\]\]/g, "$2")
      .replace(/\[\[([^\]]*)\]\]/g, "$1")
      .replace(/^\s*(?:[-*+]|\d+\.)\s+/, "")
      .replace(/[*_`~]/g, "");
  }
  return undefined;
}
