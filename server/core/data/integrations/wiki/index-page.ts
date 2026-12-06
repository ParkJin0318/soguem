import { basename, dirname, join } from "node:path";
import { writeFileSync } from "node:fs";
import type { WikiRules } from "../../../../../shared/wiki/vault-rules.ts";
import { escapeHtml } from "./html.ts";
import { parsePage, type Page } from "./page.ts";
import { readText, wikiPages, type Vault } from "./vault.ts";

export function collectPages(vault: Vault): Page[] {
  const out: Page[] = [];
  for (const path of wikiPages(vault).values()) {
    const text = readText(path);
    if (text !== undefined) out.push(parsePage(path, text, vault.rules.wiki));
  }
  return out;
}

export function renderIndex(pages: readonly Page[], rules: WikiRules): string {
  const lines = [
    "<!doctype html>",
    `<html lang="${rules.lang}">`,
    "<head>",
    '<meta charset="utf-8">',
    '<meta name="viewport" content="width=device-width, initial-scale=1">',
    `<title>${rules.indexTitle}</title>`,
    `<link rel="stylesheet" href="${rules.stylesheet}">`,
    "</head>",
    "<body>",
    "<article>",
    `<h1>${rules.indexTitle}</h1>`,
    `<p>쪽 ${pages.length}개. <code>soguem wiki index</code> 가 만든다.</p>`,
  ];
  const byType = new Map<string, Page[]>(Object.keys(rules.types).map((type) => [type, []]));
  for (const page of pages) {
    const type = page.meta.get(rules.meta.type) ?? "";
    if (!byType.has(type)) byType.set(type, []);
    byType.get(type)!.push(page);
  }
  for (const [type, group] of byType) {
    if (group.length === 0 || !(type in rules.types)) continue;
    lines.push(`<section id="${type}">`, `<h2>${rules.typeLabels[type] ?? type} (${group.length})</h2>`, "<ul>");
    const sorted = [...group].sort((a, b) => (a.title === b.title ? (basename(a.path) < basename(b.path) ? -1 : 1) : a.title < b.title ? -1 : 1));
    for (const page of sorted) {
      const href = `${basename(dirname(page.path))}/${basename(page.path)}`;
      const description = escapeHtml(page.meta.get("description") ?? "");
      const updated = escapeHtml(page.meta.get(rules.meta.updated) ?? "");
      lines.push(`<li><a href="${href}">${escapeHtml(page.title)}</a> — ${description} <time datetime="${updated}">${updated}</time></li>`);
    }
    lines.push("</ul>", "</section>");
  }
  lines.push("</article>", "</body>", "</html>", "");
  return lines.join("\n");
}

export function indexPath(vault: Vault): string {
  return join(vault.root, vault.rules.wiki.dir, vault.rules.wiki.index);
}

export function writeIndex(vault: Vault): { path: string; pages: number } {
  const pages = collectPages(vault);
  const path = indexPath(vault);
  writeFileSync(path, renderIndex(pages, vault.rules.wiki), "utf8");
  return { path, pages: pages.length };
}
