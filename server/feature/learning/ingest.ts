import { getDocument } from "pdfjs-dist/legacy/build/pdf.mjs";
import * as pdfWorker from "pdfjs-dist/legacy/build/pdf.worker.mjs";
import { pdfAssetFolder } from "./resources.ts";

export interface OutlineEntry {
  title: string;
  unit: number;
  level: number;
}

export interface IngestedDocument {
  units: string[];
  outline: OutlineEntry[];
  title?: string;
}

const UNIT_TARGET = 2_400;
const OUTLINE_MAX = 400;

interface PdfOutlineNode {
  title: string;
  dest: unknown;
  items?: PdfOutlineNode[];
}

interface PdfTextItem {
  str?: string;
  hasEOL?: boolean;
  transform?: number[];
  width?: number;
  height?: number;
}

export interface PdfLine {
  text: string;
  left: number;
  right: number;
  y: number;
  height: number;
}

const WRAP_GAP = 2.2;
const WRAP_EDGE = 0.12;
const WIDE = /[\u1100-\u11ff\u2e80-\u9fff\uac00-\ud7af\uf900-\ufaff\uff00-\uffef]/;

function pdfLines(items: readonly PdfTextItem[]): PdfLine[] {
  const lines: PdfLine[] = [];
  let line: PdfLine | undefined;
  for (const item of items) {
    if (item.str === undefined) continue;
    const x = item.transform?.[4] ?? 0;
    const y = item.transform?.[5] ?? 0;
    if (item.str !== "") {
      line ??= { text: "", left: x, right: x, y, height: 0 };
      line.text += item.str;
      line.left = Math.min(line.left, x);
      line.right = Math.max(line.right, x + (item.width ?? 0));
      line.height = Math.max(line.height, item.height ?? 0);
    }
    if (item.hasEOL === true && line !== undefined) {
      lines.push(line);
      line = undefined;
    }
  }
  if (line !== undefined) lines.push(line);
  return lines;
}

export function joinPdfLines(lines: readonly PdfLine[]): string {
  const left = Math.min(...lines.map((line) => line.left));
  const right = Math.max(...lines.map((line) => line.right));
  const edge = right - (right - left) * WRAP_EDGE;
  let text = "";
  let previous: PdfLine | undefined;
  for (const line of lines) {
    if (previous === undefined) {
      text = line.text;
    } else {
      const gap = previous.y - line.y;
      const height = Math.max(previous.height, line.height);
      const even = height > 0 && Math.abs(previous.height - line.height) <= height * 0.15;
      const wrapped = even && gap > 0 && gap <= height * WRAP_GAP && previous.right >= edge;
      if (!wrapped) text += `\n${line.text}`;
      else if (/\s$/.test(text)) text = `${text.trimEnd()} ${line.text.trimStart()}`;
      else if (WIDE.test(text.slice(-1)) && WIDE.test(line.text.trimStart().slice(0, 1))) text += line.text.trimStart();
      else text += ` ${line.text.trimStart()}`;
    }
    previous = line;
  }
  return text;
}

export async function extractPDF(bytes: Uint8Array): Promise<IngestedDocument> {
  (globalThis as { pdfjsWorker?: unknown }).pdfjsWorker ??= pdfWorker;
  const task = getDocument({
    data: bytes.slice(), useSystemFonts: true, disableFontFace: true, verbosity: 0,
    cMapUrl: pdfAssetFolder("cmap"), cMapPacked: true, standardFontDataUrl: pdfAssetFolder("font"),
  });
  const document = await task.promise;
  try {
    const units: string[] = [];
    for (let number = 1; number <= document.numPages; number += 1) {
      const page = await document.getPage(number);
      const content = await page.getTextContent();
      const lines = pdfLines(content.items as PdfTextItem[]).map((line) => ({ ...line, text: line.text.replace(/[\u0001-\u0008\u000b-\u001f\u007f]/g, " ") }));
      units.push(tidy(lines.length === 0 ? "" : joinPdfLines(lines)));
      page.cleanup();
    }
    const outline: OutlineEntry[] = [];
    const walk = async (nodes: readonly PdfOutlineNode[], level: number): Promise<void> => {
      for (const node of nodes) {
        if (outline.length >= OUTLINE_MAX) return;
        const unit = await pageOf(document, node.dest);
        if (unit !== undefined && node.title.trim() !== "") outline.push({ title: node.title.trim(), unit, level });
        if (node.items !== undefined && node.items.length > 0) await walk(node.items, level + 1);
      }
    };
    const root = await document.getOutline().catch(() => null) as PdfOutlineNode[] | null;
    if (root !== null) await walk(root, 1);
    const metadata = await document.getMetadata().catch(() => undefined);
    const title = (metadata?.info as { Title?: unknown } | undefined)?.Title;
    const named = typeof title === "string" ? pdfTitle(title) : "";
    return { units, outline, ...(named !== "" ? { title: named } : {}) };
  } finally {
    await task.destroy();
  }
}

async function pageOf(document: Awaited<ReturnType<typeof getDocument>["promise"]>, dest: unknown): Promise<number | undefined> {
  try {
    const resolved = typeof dest === "string" ? await document.getDestination(dest) : dest;
    if (!Array.isArray(resolved) || resolved[0] === null || typeof resolved[0] !== "object") return undefined;
    return await document.getPageIndex(resolved[0] as Parameters<typeof document.getPageIndex>[0]);
  } catch {
    return undefined;
  }
}

const TITLE_PREFIX = /^(microsoft\s+(word|powerpoint|excel)\s+-\s+)/i;
const TITLE_PLACEHOLDER = /^(untitled|no\s*title|제목\s*없음|slide\s*1|powerpoint\s+presentation|powerpoint\s+프레젠테이션)$/i;

export function pdfTitle(raw: string): string {
  const title = tidy(raw).replace(TITLE_PREFIX, "").replace(/\.(pptx?|docx?|hwpx?|pdf|key)$/i, "").trim();
  return TITLE_PLACEHOLDER.test(title) ? "" : title;
}

export function tidy(text: string): string {
  return text
    .replace(/\u0000/g, "")
    .replace(/[\u0001-\u0008\u000b-\u001f\u007f]/g, " ")
    .replace(/ {2,}/g, " ")
    .replace(/[ \t]+\n/g, "\n")
    .replace(/\n{3,}/g, "\n\n")
    .trim();
}

const HEADING = /^(#{1,6})\s+(.+?)\s*#*$/;

export function splitText(raw: string): IngestedDocument {
  const text = raw.replace(/\r\n?/g, "\n");
  const blocks = text.split(/\n{2,}/).map((block) => block.trim()).filter((block) => block !== "");
  const units: string[] = [];
  const outline: OutlineEntry[] = [];
  let current: string[] = [];
  let size = 0;
  let body = 0;
  let title: string | undefined;
  const flush = () => {
    if (current.length === 0) return;
    units.push(current.join("\n\n"));
    current = [];
    size = 0;
    body = 0;
  };
  for (const block of blocks) {
    const heading = HEADING.exec(block.split("\n")[0] ?? "");
    if (heading !== null) {
      const level = heading[1]!.length;
      if (level <= 2 && body > UNIT_TARGET / 3) flush();
      if (outline.length < OUTLINE_MAX) outline.push({ title: heading[2]!, unit: units.length, level });
      title ??= level === 1 ? heading[2]! : undefined;
    } else if (size + block.length > UNIT_TARGET && body > 0) {
      flush();
    }
    const bare = heading !== null && !block.includes("\n");
    for (const piece of pieces(block)) {
      if (size + piece.length > UNIT_TARGET * 1.5 && body > 0) flush();
      current.push(piece);
      size += piece.length;
      if (!bare) body += piece.length;
    }
  }
  flush();
  return { units, outline, ...(title === undefined ? {} : { title }) };
}

function pieces(block: string): string[] {
  if (block.length <= UNIT_TARGET * 1.5) return [block];
  const out: string[] = [];
  let rest = block;
  while (rest.length > UNIT_TARGET * 1.5) {
    const window = rest.slice(0, UNIT_TARGET);
    const cut = Math.max(window.lastIndexOf("\n"), window.lastIndexOf(". "), window.lastIndexOf("다. "));
    const at = cut > UNIT_TARGET / 2 ? cut + 1 : UNIT_TARGET;
    out.push(rest.slice(0, at).trim());
    rest = rest.slice(at).trim();
  }
  if (rest !== "") out.push(rest);
  return out;
}

const ENTITIES: Record<string, string> = { amp: "&", lt: "<", gt: ">", quot: "\"", apos: "'", nbsp: " " };

export function htmlToText(html: string): string {
  return html
    .replace(/<(script|style|head|nav)\b[\s\S]*?<\/\1>/gi, "")
    .replace(/<h([1-6])\b[^>]*>([\s\S]*?)<\/h\1>/gi, (_match, level: string, inner: string) => `\n\n${"#".repeat(Number(level))} ${inner.replace(/<[^>]+>/g, "").trim()}\n\n`)
    .replace(/<li\b[^>]*>/gi, "\n- ")
    .replace(/<(br|\/p|\/div|\/tr|\/li|\/section|\/article|\/blockquote|\/pre|\/table)\b[^>]*>/gi, "\n\n")
    .replace(/<\/t[dh]>/gi, " | ")
    .replace(/<[^>]+>/g, "")
    .replace(/&(#x?[0-9a-f]+|[a-z]+);/gi, (match, name: string) => {
      if (name.startsWith("#")) {
        const code = name[1]?.toLowerCase() === "x" ? Number.parseInt(name.slice(2), 16) : Number.parseInt(name.slice(1), 10);
        return Number.isFinite(code) && code > 0 && code <= 0x10ffff ? String.fromCodePoint(code) : match;
      }
      return ENTITIES[name.toLowerCase()] ?? match;
    })
    .replace(/[ \t]+\n/g, "\n")
    .replace(/\n{3,}/g, "\n\n")
    .trim();
}
