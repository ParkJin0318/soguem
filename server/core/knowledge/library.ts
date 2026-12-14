import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { basename, extname, isAbsolute, join, resolve, sep } from "node:path";
import { z } from "zod";
import { textChunks } from "../data/retrieval/chunk.ts";
import type { IndexDocument } from "../data/retrieval/knowledge-index.ts";
import type { LocalStore } from "../data/local-store.ts";
import type { KnowledgeSource } from "../host/seams.ts";
import { WtError } from "../../../shared/protocol/cli-errors.ts";
import { now } from "../../../shared/time.ts";
import { t } from "../../../shared/i18n.ts";

export const LIBRARY_SOURCE = "library";
const COLLECTION_KIND = "knowledgeCollection";
const DOCUMENT_EXTENSIONS: ReadonlySet<string> = new Set([".md", ".markdown", ".txt"]);
const MAX_FILE_BYTES = 20 * 1024 * 1024;
const PAGE_HEADING = /^(?:페이지|슬라이드|page|slide)\s+(\d+)$/i;
const FENCE = /^\s*(```|~~~)/;
const HEADING = /^(#{1,6})\s+(.+?)\s*#*\s*$/;

const collectionSchema = z.object({
  id: z.string(),
  root: z.string(),
  label: z.string().optional(),
  addedAt: z.string().optional(),
});

export type LibraryCollection = z.infer<typeof collectionSchema>;

export function libraryPrefix(collection: string): string {
  return `${LIBRARY_SOURCE}:${collection}/`;
}

export function checkCollectionName(name: string): string {
  const trimmed = name.trim();
  if (trimmed === "" || trimmed === "." || trimmed === ".." || /[/:\\\u0000-\u001f]/.test(trimmed) || Array.from(trimmed).length > 128) {
    throw new WtError(`컬렉션 이름으로 쓸 수 없습니다: ${name}`, { hint: "/ : \\ 와 제어 문자 없이 128자 이내로 준다." });
  }
  return trimmed;
}

export class LibraryCollections {
  constructor(private readonly store: LocalStore) {}

  list(): LibraryCollection[] {
    return this.store.fetchAll(COLLECTION_KIND, collectionSchema).sort((a, b) => a.id.localeCompare(b.id));
  }

  get(id: string): LibraryCollection | undefined {
    return this.store.fetch(COLLECTION_KIND, id, collectionSchema) ?? undefined;
  }

  add(id: string, root: string, label?: string): LibraryCollection {
    const name = checkCollectionName(id);
    if (!isAbsolute(root)) throw new WtError(`컬렉션 폴더는 절대 경로여야 합니다: ${root}`);
    const folder = resolve(root);
    if (!existsSync(folder) || !statSync(folder).isDirectory()) throw new WtError(`컬렉션 폴더가 없습니다: ${folder}`);
    const value: LibraryCollection = { id: name, root: folder, ...(label !== undefined && label.trim() !== "" ? { label: label.trim() } : {}), addedAt: now() };
    this.store.upsert(COLLECTION_KIND, value);
    return value;
  }

  remove(id: string): boolean {
    if (this.get(id) === undefined) return false;
    this.store.delete(COLLECTION_KIND, id);
    return true;
  }
}

function documentFiles(root: string): { path: string; rel: string; size: number; mtime: number }[] {
  const out: { path: string; rel: string; size: number; mtime: number }[] = [];
  const walk = (folder: string, rel: string): void => {
    let entries;
    try {
      entries = readdirSync(folder, { withFileTypes: true });
    } catch {
      return;
    }
    for (const entry of entries) {
      if (entry.name.startsWith(".")) continue;
      const path = join(folder, entry.name);
      const childRel = rel === "" ? entry.name : `${rel}/${entry.name}`;
      if (entry.isDirectory()) {
        if (!entry.name.endsWith("_imgs")) walk(path, childRel);
        continue;
      }
      if (!entry.isFile() || !DOCUMENT_EXTENSIONS.has(extname(entry.name).toLowerCase())) continue;
      try {
        const stat = statSync(path);
        if (stat.size > MAX_FILE_BYTES) continue;
        out.push({ path, rel: childRel, size: stat.size, mtime: Math.trunc(stat.mtimeMs) });
      } catch {
        continue;
      }
    }
  };
  walk(root, "");
  return out;
}

export function pageAnchor(heading: string | undefined): string | undefined {
  const match = heading === undefined ? null : PAGE_HEADING.exec(heading.trim());
  return match === null ? undefined : `p${Number(match[1])}`;
}

export function libraryChunks(text: string, fallbackTitle: string, markdown: boolean): { title: string; chunks: IndexDocument["chunks"] } {
  if (!markdown) {
    const title = fallbackTitle;
    return { title, chunks: textChunks(title, [{ text }]).map((chunk) => ({ ...chunk, dense: true })) };
  }
  const body = text.replace(/^---\n[\s\S]*?\n---\n?/, "");
  let title: string | undefined;
  const sections: { heading: string | undefined; lines: string[] }[] = [{ heading: undefined, lines: [] }];
  let fenced = false;
  for (const line of body.split("\n")) {
    if (FENCE.test(line)) fenced = !fenced;
    const match = fenced ? null : HEADING.exec(line);
    if (match !== null && match[1] === "#" && title === undefined) {
      title = match[2]!;
      continue;
    }
    if (match !== null && match[1] === "##") {
      sections.push({ heading: match[2]!, lines: [] });
      continue;
    }
    sections[sections.length - 1]!.lines.push(line);
  }
  const docTitle = title ?? fallbackTitle;
  const chunks: IndexDocument["chunks"] = [];
  let page: string | undefined;
  for (const section of sections) {
    page = pageAnchor(section.heading) ?? page;
    const anchor = page;
    for (const chunk of textChunks(docTitle, [{ heading: section.heading, text: section.lines.join("\n") }])) {
      chunks.push({ ...chunk, ord: chunks.length, ...(anchor !== undefined ? { anchor } : {}), dense: true });
    }
  }
  return { title: docTitle, chunks };
}

export class LibrarySource implements KnowledgeSource {
  readonly name = LIBRARY_SOURCE;
  readonly onRequest = true;

  constructor(readonly collections: LibraryCollections) {}

  get label(): string {
    return t("Library");
  }

  entries(): { ref: string; hash: string }[] {
    return this.collections.list().flatMap((collection) =>
      documentFiles(collection.root).map((file) => ({ ref: `${collection.id}/${file.rel}`, hash: `${file.size}:${file.mtime}` })));
  }

  private file(ref: string): { collection: LibraryCollection; path: string } | undefined {
    const slash = ref.indexOf("/");
    if (slash <= 0) return undefined;
    const collection = this.collections.get(ref.slice(0, slash));
    const rel = ref.slice(slash + 1);
    if (collection === undefined || rel === "" || rel.split("/").some((part) => part === ".." || part === "")) return undefined;
    const path = join(collection.root, ...rel.split("/"));
    if (!path.startsWith(collection.root + sep)) return undefined;
    return { collection, path };
  }

  load(ref: string): IndexDocument | undefined {
    const found = this.file(ref);
    if (found === undefined) return undefined;
    let text: string;
    let stat;
    try {
      stat = statSync(found.path);
      text = readFileSync(found.path, "utf8");
    } catch {
      return undefined;
    }
    const ext = extname(found.path).toLowerCase();
    const { title, chunks } = libraryChunks(text, basename(found.path, ext), ext !== ".txt");
    return {
      source: LIBRARY_SOURCE, ref, title, hash: `${stat.size}:${Math.trunc(stat.mtimeMs)}`,
      info: {
        type: "library", location: found.path, updated: new Date(stat.mtimeMs).toISOString(),
        description: found.collection.label ?? found.collection.id,
      },
      chunks,
    };
  }

  locate(ref: string, anchor: string): string | undefined {
    const found = this.file(ref);
    return found === undefined ? undefined : `${found.path}#${anchor}`;
  }
}
