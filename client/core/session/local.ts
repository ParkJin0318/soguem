import type { WireImage } from "../../../shared/protocol/sessions.ts";
import type { JSONValue } from "../../../shared/session/json-value.ts";
import { intlLocale } from "../../../shared/i18n.ts";
import { timeText } from "../designsystem/time-text.ts";

export function activeMentionQuery(draft: string, caret: number = draft.length): string | undefined {
  return mentionAt(draft, caret)?.query;
}

export function mentionAt(draft: string, caret: number = draft.length): { start: number; end: number; query: string } | undefined {
  const end = Math.max(0, Math.min(caret, draft.length));
  const after = draft[end];
  if (after !== undefined && after !== " " && after !== "\n") return undefined;
  const before = draft.slice(0, end);
  const at = before.lastIndexOf("@");
  if (at === -1) return undefined;
  if (at !== 0) {
    const previous = before[at - 1];
    if (previous !== " " && previous !== "\n") return undefined;
  }
  const fragment = before.slice(at + 1);
  if (fragment.includes(" ") || fragment.includes("\n")) return undefined;
  return { start: at, end, query: fragment };
}

const segmenter = new Intl.Segmenter(undefined, { granularity: "grapheme" });

export function firstLine(text: string): string {
  const line = text.split("\n").find((part) => part !== "") ?? text;
  let count = 0;
  for (const segment of segmenter.segment(line)) {
    if (count === 80) return `${line.slice(0, segment.index)}…`;
    count += 1;
  }
  return line;
}

export function percentLabel(value: number): string {
  if (value > 0 && value < 0.01) return "<1%";
  return `${Math.round(value * 100)}%`;
}

export function tildePath(path: string): string {
  const match = /^\/(?:Users|home)\/[^/]+/.exec(path);
  return match ? `~${path.slice(match[0].length)}` : path;
}

export function fileName(path: string): string {
  const trimmed = path.replace(/\/+$/, "");
  return trimmed.slice(trimmed.lastIndexOf("/") + 1);
}

export interface PixelSize {
  width: number;
  height: number;
}

export function fittedImageSize(natural: PixelSize, bounds: PixelSize): PixelSize {
  if (!(natural.width > 0) || !(natural.height > 0)) return { width: 0, height: 0 };
  const scale = Math.min(1, bounds.width / natural.width, bounds.height / natural.height);
  return { width: Math.max(1, Math.round(natural.width * scale)), height: Math.max(1, Math.round(natural.height * scale)) };
}

export function timeLabel(epochMs: number | undefined): string | undefined {
  return epochMs === undefined ? undefined : timeText(epochMs);
}

const relative = new Intl.RelativeTimeFormat(intlLocale(), { numeric: "always", style: "short" });

export function pickerTime(epochMs: number | undefined, now: number = Date.now()): string {
  if (epochMs === undefined) return "";
  const seconds = Math.round((epochMs - now) / 1000);
  const abs = Math.abs(seconds);
  if (abs < 60) return relative.format(seconds, "second");
  if (abs < 3600) return relative.format(Math.trunc(seconds / 60), "minute");
  if (abs < 86400) return relative.format(Math.trunc(seconds / 3600), "hour");
  if (abs < 86400 * 30) return relative.format(Math.trunc(seconds / 86400), "day");
  if (abs < 86400 * 365) return relative.format(Math.trunc(seconds / (86400 * 30)), "month");
  return relative.format(Math.trunc(seconds / (86400 * 365)), "year");
}

export function prettyJSON(value: JSONValue): string {
  const sorted = (input: JSONValue): JSONValue => {
    if (Array.isArray(input)) return input.map(sorted);
    if (input !== null && typeof input === "object") {
      const out: { [key: string]: JSONValue } = {};
      for (const key of Object.keys(input).sort()) out[key] = sorted(input[key]!);
      return out;
    }
    return input;
  };
  return JSON.stringify(sorted(value), null, 2);
}

const LANGUAGE_BY_EXTENSION: Record<string, string> = {
  kt: "kotlin", kts: "kotlin", ts: "typescript", tsx: "tsx", js: "javascript", jsx: "jsx", py: "python", rb: "ruby",
  rs: "rust", yml: "yaml", md: "markdown", sh: "bash", zsh: "bash", m: "objectivec", h: "c", gradle: "groovy", hpp: "cpp",
  cc: "cpp", mm: "objectivec",
};

export function languageForPath(path: string | undefined): string {
  if (path === undefined) return "";
  const name = fileName(path);
  const dot = name.lastIndexOf(".");
  if (dot <= 0) return "";
  const extension = name.slice(dot + 1).toLowerCase();
  return Object.hasOwn(LANGUAGE_BY_EXTENSION, extension) ? LANGUAGE_BY_EXTENSION[extension]! : extension;
}

export interface LocalImage {
  id: string;
  mediaType: string;
  data: Uint8Array;
  previewURL: string;
}

export function previewURL(data: Uint8Array, mediaType: string): string {
  return `data:${mediaType};base64,${base64FromBytes(data)}`;
}

export function base64FromBytes(bytes: Uint8Array): string {
  let binary = "";
  const chunk = 0x8000;
  for (let offset = 0; offset < bytes.length; offset += chunk) {
    binary += String.fromCharCode(...bytes.subarray(offset, offset + chunk));
  }
  return btoa(binary);
}

export function bytesFromBase64(text: string): Uint8Array {
  const binary = atob(text);
  const bytes = new Uint8Array(binary.length);
  for (let index = 0; index < binary.length; index += 1) bytes[index] = binary.charCodeAt(index);
  return bytes;
}

export function bytesFromWire(data: unknown): Uint8Array {
  if (data instanceof Uint8Array) return data;
  if (typeof data === "string") return bytesFromBase64(data);
  if (Array.isArray(data)) return Uint8Array.from(data as number[]);
  if (data !== null && typeof data === "object") {
    const record = data as Record<string, number>;
    const length = Object.keys(record).length;
    const bytes = new Uint8Array(length);
    for (let index = 0; index < length; index += 1) bytes[index] = record[index] ?? 0;
    return bytes;
  }
  return new Uint8Array();
}

export function wireImages(images: readonly LocalImage[]): WireImage[] {
  return images.map((image) => ({ id: image.id, mediaType: image.mediaType, data: base64FromBytes(image.data) }));
}
