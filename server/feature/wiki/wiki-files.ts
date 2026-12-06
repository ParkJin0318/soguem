import { readFileSync, statSync } from "node:fs";
import type { WikiIndex } from "../../core/data/wiki/wiki-index.ts";
import { imageMediaType, textLanguage, type WikiFileKind } from "../../../shared/wiki/file-kind.ts";
import { t } from "../../../shared/i18n.ts";

export const WIKI_FILE_MAX_BYTES = 8 * 1024 * 1024;

export const WIKI_TEXT_MAX_BYTES = 2 * 1024 * 1024;

const strictUTF8 = new TextDecoder("utf-8", { fatal: true });

function oversizeMessage(size: number): string {
  const megabytes = (size / (1024 * 1024)).toFixed(1);
  return t("This file is too large to open here ({megabytes} MB). Open it in its default app.", { megabytes });
}

export interface WikiFileRead {
  filePath?: string;
  modifiedAt?: number;
  image?: { src: string };
  text?: { content: string; language: string };
  unreadableReason?: string;
}

export function readWikiFile(index: WikiIndex, id: string, kind: WikiFileKind): WikiFileRead {
  const filePath = index.filePath(id);
  if (filePath === null) return {};
  let stats;
  try {
    stats = statSync(filePath);
  } catch {
    return { filePath };
  }
  if (!stats.isFile()) return { filePath };
  const head = { filePath, modifiedAt: stats.mtimeMs / 1000 };
  const limit = kind === "text" ? WIKI_TEXT_MAX_BYTES : WIKI_FILE_MAX_BYTES;
  if (stats.size > limit) return { ...head, unreadableReason: oversizeMessage(stats.size) };
  let bytes: Uint8Array;
  try {
    bytes = readFileSync(filePath);
  } catch {
    return head;
  }
  if (kind === "text") {
    try {
      return { ...head, text: { content: strictUTF8.decode(bytes), language: textLanguage(id) ?? "text" } };
    } catch {
      return { ...head, unreadableReason: t("This file isn't UTF-8 text, so it won't open here. Open it in its default app.") };
    }
  }
  const mediaType = kind === "image" ? imageMediaType(id) : undefined;
  return mediaType === undefined ? head : { ...head, image: { src: dataURL(mediaType, bytes) } };
}

export function wikiImageSource(index: WikiIndex, id: string): string {
  if (imageMediaType(id) === undefined) throw new Error(t("Not an image file: {id}", { id }));
  const read = readWikiFile(index, id, "image");
  if (read.image !== undefined) return read.image.src;
  throw new Error(read.unreadableReason ?? t("Image not found: {id}", { id }));
}

function dataURL(mediaType: string, bytes: Uint8Array): string {
  return `data:${mediaType};base64,${Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength).toString("base64")}`;
}
