import { wikiDocumentFormat } from "../../../../shared/wiki/file-kind.ts";
import { codeSegments, destinations, localTarget, wikilinkTarget, wikilinkTargets } from "../../../../shared/wiki/link.ts";
import { nfc, trimWhitespaces } from "../../../../shared/strings.ts";
import { parseHtmlPage } from "./html-page.ts";

export interface WikiPageParseResult {
  title?: string;
  headings: string[];
  links: string[];
  wikilinks: string[];
}

export function parseDocument(text: string, pagePath: string): WikiPageParseResult & { body: string } {
  if (wikiDocumentFormat(pagePath) === "html") return parseHtmlPage(text, pagePath);
  return { ...parsePage(text, pagePath), body: text };
}

export function parsePage(text: string, pagePath: string): WikiPageParseResult {
  let title: string | undefined;
  const headings: string[] = [];
  const links: string[] = [];
  const wikilinks: string[] = [];
  const seen = new Set<string>();
  const seenWiki = new Set<string>();
  let inFence = false;

  for (const line of text.split("\n")) {
    const trimmed = trimWhitespaces(line);
    if (trimmed.startsWith("```")) {
      inFence = !inFence;
      continue;
    }
    if (inFence) continue;

    if (trimmed.startsWith("#")) {
      const level = /^#+/.exec(trimmed)?.[0].length ?? 0;
      const rest = trimmed.slice(level);
      if (level <= 6 && rest.startsWith(" ")) {
        const heading = trimWhitespaces(rest);
        headings.push(heading);
        if (title === undefined && level === 1) title = heading;
      }
    }

    for (const [segment, isCode] of codeSegments(line)) {
      if (isCode) continue;
      for (const dest of destinations(segment)) {
        const resolved = localTarget(dest, pagePath);
        if (resolved === null || wikiDocumentFormat(resolved) === undefined || resolved.startsWith("..")) continue;
        const key = nfc(resolved);
        if (!seen.has(key)) {
          seen.add(key);
          links.push(resolved);
        }
      }
      for (const raw of wikilinkTargets(segment)) {
        const target = wikilinkTarget(raw);
        if (target === null) continue;
        const key = nfc(target);
        if (!seenWiki.has(key)) {
          seenWiki.add(key);
          wikilinks.push(target);
        }
      }
    }
  }
  return title === undefined ? { headings, links, wikilinks } : { title, headings, links, wikilinks };
}
