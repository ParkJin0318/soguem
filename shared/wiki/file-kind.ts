import { pathExtension } from "../strings.ts";

export const WIKI_DOCUMENT_FORMATS = ["markdown", "html"] as const;
export type WikiDocumentFormat = (typeof WIKI_DOCUMENT_FORMATS)[number];

export const WIKI_FILE_KINDS = ["image", "text"] as const;
export type WikiFileKind = (typeof WIKI_FILE_KINDS)[number];

export const WIKI_TREE_FILE_KINDS: readonly WikiFileKind[] = ["image"];

const DOCUMENT_EXTENSIONS: Readonly<Record<string, WikiDocumentFormat>> = {
  md: "markdown",
  html: "html",
  htm: "html",
};

const IMAGE_MEDIA_TYPES: Readonly<Record<string, string>> = {
  png: "image/png",
  jpg: "image/jpeg",
  jpeg: "image/jpeg",
  gif: "image/gif",
  webp: "image/webp",
  avif: "image/avif",
  bmp: "image/bmp",
  svg: "image/svg+xml",
};

const TEXT_LANGUAGES: Readonly<Record<string, string>> = {
  json: "json",
  jsonl: "json",
  py: "python",
  sh: "bash",
  zsh: "bash",
  js: "javascript",
  mjs: "javascript",
  ts: "typescript",
  css: "css",
  xml: "xml",
  yaml: "yaml",
  yml: "yaml",
  toml: "toml",
  ini: "ini",
  sql: "sql",
  csv: "text",
  tsv: "text",
  txt: "text",
  log: "text",
};

export function wikiDocumentFormat(path: string): WikiDocumentFormat | undefined {
  const extension = pathExtension(path).toLowerCase();
  return Object.hasOwn(DOCUMENT_EXTENSIONS, extension) ? DOCUMENT_EXTENSIONS[extension] : undefined;
}

export function wikiFileKind(path: string): WikiFileKind | undefined {
  const extension = pathExtension(path).toLowerCase();
  if (Object.hasOwn(IMAGE_MEDIA_TYPES, extension)) return "image";
  if (Object.hasOwn(TEXT_LANGUAGES, extension)) return "text";
  return undefined;
}

export function textLanguage(path: string): string | undefined {
  const extension = pathExtension(path).toLowerCase();
  return Object.hasOwn(TEXT_LANGUAGES, extension) ? TEXT_LANGUAGES[extension] : undefined;
}

export function imageMediaType(path: string): string | undefined {
  const extension = pathExtension(path).toLowerCase();
  return Object.hasOwn(IMAGE_MEDIA_TYPES, extension) ? IMAGE_MEDIA_TYPES[extension] : undefined;
}
