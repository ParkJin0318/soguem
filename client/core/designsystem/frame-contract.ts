import { t } from "../../../shared/i18n.ts";

const SCRIPT_HOSTS = ["https://cdnjs.cloudflare.com", "https://esm.sh", "https://cdn.jsdelivr.net", "https://unpkg.com"];

export const HTML_FRAME_CSP = [
  "default-src 'none'",
  `script-src 'unsafe-inline' 'unsafe-eval' ${SCRIPT_HOSTS.join(" ")}`,
  "style-src 'unsafe-inline'",
  "img-src data: blob:",
  "font-src data:",
  "media-src data: blob:",
  `connect-src ${SCRIPT_HOSTS.join(" ")}`,
].join("; ");

export const HTML_FRAME_MESSAGE = {
  loader: "html-frame:loader",
  size: "html-frame:size",
  link: "html-frame:link",
  navigate: "html-frame:navigate",
  hover: "html-frame:hover",
  scroll: "html-frame:scroll",
  found: "html-frame:found",
  key: "html-frame:key",
  pointer: "html-frame:pointer",
  document: "html-frame:document",
  find: "html-frame:find",
  reveal: "html-frame:reveal",
} as const;

export const APP_LINK = /^#[a-z][a-z-]*:/;

export type FrameKeyAction = "back" | "forward" | "find" | "escape";

const KEY_ACTIONS: readonly FrameKeyAction[] = ["back", "forward", "find", "escape"];

const LABEL_MAX = 300;

function message(data: unknown, type: string): Record<string, unknown> | undefined {
  if (typeof data !== "object" || data === null) return undefined;
  const record = data as Record<string, unknown>;
  return record.type === type ? record : undefined;
}

function label(value: unknown): string | undefined {
  if (typeof value !== "string") return undefined;
  const text = value.trim();
  if (text === "") return undefined;
  return text.length > LABEL_MAX ? `${text.slice(0, LABEL_MAX)}…` : text;
}

export function frameKey(data: unknown): FrameKeyAction | undefined {
  const action = message(data, HTML_FRAME_MESSAGE.key)?.action;
  return KEY_ACTIONS.find((known) => known === action);
}

export interface FrameRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface FrameHover {
  text: string;
  missing: boolean;
  preview?: { href: string; rect: FrameRect };
}

function rect(value: unknown): FrameRect | undefined {
  if (typeof value !== "object" || value === null) return undefined;
  const record = value as Record<string, unknown>;
  const numbers = [record.x, record.y, record.width, record.height];
  if (!numbers.every((side) => typeof side === "number" && Number.isFinite(side) && Math.abs(side) <= CONTENT_MAX)) return undefined;
  return { x: record.x as number, y: record.y as number, width: record.width as number, height: record.height as number };
}

export function frameHover(data: unknown): FrameHover | null | undefined {
  const record = message(data, HTML_FRAME_MESSAGE.hover);
  if (record === undefined) return undefined;
  if (typeof record.href !== "string") return null;
  const href = record.href;
  if (APP_LINK.test(href)) {
    if (href.length > NAVIGATION_MAX) return null;
    const missing = label(record.missing);
    if (missing !== undefined) return { text: t("Missing page · {missing}", { missing }), missing: true };
    const title = label(record.title);
    if (title === undefined) return null;
    const at = rect(record.rect);
    return at === undefined ? { text: title, missing: false } : { text: title, missing: false, preview: { href, rect: at } };
  }
  const link = frameExternalLink({ type: HTML_FRAME_MESSAGE.link, url: href });
  return link === undefined ? null : { text: label(link.url) ?? link.url, missing: false };
}

export function frameScroll(data: unknown): { y: number; section?: string } | undefined {
  const record = message(data, HTML_FRAME_MESSAGE.scroll);
  if (record === undefined || typeof record.y !== "number" || !Number.isFinite(record.y) || record.y < 0 || record.y > CONTENT_MAX * 10) return undefined;
  const section = typeof record.section === "string" && record.section.length <= NAVIGATION_MAX ? record.section : undefined;
  return section === undefined ? { y: record.y } : { y: record.y, section };
}

export function frameFound(data: unknown, query: string): { count: number; index: number; capped: boolean } | undefined {
  const record = message(data, HTML_FRAME_MESSAGE.found);
  if (record === undefined || record.query !== query) return undefined;
  const count = record.count;
  const index = record.index;
  if (typeof count !== "number" || typeof index !== "number" || !Number.isInteger(count) || !Number.isInteger(index)) return undefined;
  if (count < 0 || index < 0 || (count > 0 && index >= count)) return undefined;
  return { count, index, capped: record.capped === true };
}

const NAVIGATION_MAX = 4096;

export function frameNavigation(data: unknown): string | undefined {
  if (typeof data !== "object" || data === null) return undefined;
  const message = data as Record<string, unknown>;
  if (message.type !== HTML_FRAME_MESSAGE.navigate || typeof message.href !== "string") return undefined;
  const href = message.href;
  return APP_LINK.test(href) && href.length <= NAVIGATION_MAX ? href : undefined;
}

const EXTERNAL_PROTOCOLS: Readonly<Record<string, string>> = {
  "https:": t("Open in browser"),
  "http:": t("Open in browser"),
  "mailto:": t("Open in Mail"),
};

export function frameExternalLink(data: unknown): { url: string; action: string } | undefined {
  if (typeof data !== "object" || data === null) return undefined;
  const message = data as Record<string, unknown>;
  if (message.type !== HTML_FRAME_MESSAGE.link || typeof message.url !== "string" || message.url.length > NAVIGATION_MAX) return undefined;
  let parsed: URL;
  try {
    parsed = new URL(message.url);
  } catch {
    return undefined;
  }
  const action = EXTERNAL_PROTOCOLS[parsed.protocol];
  return action === undefined ? undefined : { url: parsed.href, action };
}

export interface FrameSize {
  width: number;
  height: number;
}

export interface FrameContent extends FrameSize {
  viewportWidth: number;
  viewportHeight: number;
  locked: boolean;
}

export interface FrameLayout extends FrameSize {
  scale: number;
  left: number;
}

const CONTENT_MAX = 20_000;
const MIN_SCALE = 0.1;
const SAME_SIZE = 2;

export function frameContent(data: unknown): FrameContent | undefined {
  if (typeof data !== "object" || data === null) return undefined;
  const message = data as Record<string, unknown>;
  if (message.type !== HTML_FRAME_MESSAGE.size) return undefined;
  const side = (value: unknown): number | undefined =>
    typeof value === "number" && Number.isFinite(value) && value >= 1 && value <= CONTENT_MAX ? value : undefined;
  const width = side(message.width);
  const height = side(message.height);
  const viewportWidth = side(message.viewportWidth);
  const viewportHeight = side(message.viewportHeight);
  if (width === undefined || height === undefined || viewportWidth === undefined || viewportHeight === undefined) return undefined;
  return { width, height, viewportWidth, viewportHeight, locked: message.locked === true };
}

export function measuredAtPane(content: FrameContent, pane: FrameSize): boolean {
  return Math.abs(content.viewportWidth - pane.width) <= SAME_SIZE && Math.abs(content.viewportHeight - pane.height) <= SAME_SIZE;
}

export function frameLayout(pane: FrameSize, content: FrameContent | undefined): FrameLayout | undefined {
  if (content === undefined || !content.locked || pane.width < 1 || pane.height < 1) return undefined;
  const ownWidth = content.width > content.viewportWidth + 1 ? content.width : undefined;
  const ownHeight = content.height > content.viewportHeight + 1 ? content.height : undefined;
  if (ownWidth === undefined && ownHeight === undefined) return undefined;
  const width = ownWidth ?? pane.width;
  let scale = Math.min(1, pane.width / width);
  if (ownHeight !== undefined) scale = Math.min(scale, pane.height / ownHeight);
  if (scale >= 1) return undefined;
  scale = Math.max(MIN_SCALE, scale);
  return {
    width,
    height: ownHeight ?? pane.height / scale,
    scale,
    left: Math.max(0, (pane.width - width * scale) / 2),
  };
}

export const PREVIEW_WIDTH = 340;
const PREVIEW_ROOM = 180;
const PREVIEW_GAP = 6;
const PREVIEW_EDGE = 8;

export function previewPlace(rect: FrameRect, pane: FrameSize, layout: FrameLayout | undefined): { left: number; top: number; above: boolean } {
  const scale = layout?.scale ?? 1;
  const x = (layout?.left ?? 0) + rect.x * scale;
  const top = rect.y * scale;
  const bottom = top + rect.height * scale;
  const roomBelow = pane.height - bottom - PREVIEW_GAP;
  const roomAbove = top - PREVIEW_GAP;
  const above = roomBelow < PREVIEW_ROOM && roomAbove > roomBelow;
  const left = Math.max(PREVIEW_EDGE, Math.min(x, pane.width - PREVIEW_WIDTH - PREVIEW_EDGE));
  return { left, top: above ? top - PREVIEW_GAP : bottom + PREVIEW_GAP, above };
}
