import { readFileSync, readdirSync, statSync, existsSync } from "node:fs";
import { resolve } from "node:path";
import { WikiScope, type WikiGraphSnapshot } from "../../../../shared/wiki/graph.ts";
import { WIKI_TREE_FILE_KINDS, wikiDocumentFormat, wikiFileKind } from "../../../../shared/wiki/file-kind.ts";
import type { WikiFileSummary, WikiFolderNode, WikiPageSummary, WikiSearchHit } from "./models.ts";
import { parseDocument } from "./page-parser.ts";
import { deriveState } from "./derived-state.ts";
import { expandTilde } from "../home-path.ts";
import { resolveSymlinks, stableKey } from "./paths.ts";
import { graphSnapshot, type WikiGraphFilter } from "./wiki-graph.ts";
import { WikiStore, type WikiCacheTarget } from "./store.ts";
import { temporarySchema } from "../postgres/temporary.ts";
import { deletingPathExtension, lastPathComponent, nfc, splitOnWhitespace, trimWhitespaces, trimWhitespacesAndNewlines } from "../../../../shared/strings.ts";
import { t } from "../../../../shared/i18n.ts";

export interface RefreshDelta {
  added: number;
  updated: number;
  removed: number;
  files: number;
  isEmpty: boolean;
}

interface DiskEntry {
  path: string;
  mtime: number;
  size: number;
}

interface ParsedPage extends DiskEntry {
  title: string;
  headings: string;
  body: string;
  links: string[];
  wikilinks: string[];
}

type ParsedMeta = Omit<ParsedPage, "headings" | "body">;

const REFRESH_SLICE_SIZE = 16;

const REFRESH_SLICE_BUDGET_MS = 20;

const EMPTY_DELTA: RefreshDelta = Object.freeze({ added: 0, updated: 0, removed: 0, files: 0, isEmpty: true });

function refreshDelta(added: number, updated: number, removed: number, files: number): RefreshDelta {
  return { added, updated, removed, files, isEmpty: added === 0 && updated === 0 && removed === 0 && files === 0 };
}

const nextMacrotask = (): Promise<void> => new Promise((resolve) => { setTimeout(resolve, 0); });

export interface WikiIndexOptions {
  locale?: string;
}

export function environmentLocale(env: Record<string, string | undefined> = process.env): string | undefined {
  const raw = env.LC_ALL || env.LC_COLLATE || env.LANG;
  if (!raw) return undefined;
  const tag = raw.split(".")[0]!.split("@")[0]!.replaceAll("_", "-");
  if (tag === "" || tag === "C" || tag === "POSIX") return undefined;
  try {
    return Intl.getCanonicalLocales(tag)[0];
  } catch {
    return undefined;
  }
}

function standardCollator(locale: string | undefined): Intl.Collator {
  return new Intl.Collator(locale, { numeric: true });
}

const strictUTF8 = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });

export class WikiIndex {
  readonly vaultRoot: string;
  private readonly store: WikiStore | null;
  private readonly pages = new Map<string, WikiPageSummary>();
  private readonly outgoing = new Map<string, string[]>();
  private readonly wikilinks = new Map<string, string[]>();
  private files = new Map<string, WikiFileSummary>();
  private filesGeneration = 0;
  private linkTargets = new Map<string, string[]>();
  private unresolvedWikilinks = new Map<string, string[]>();
  private backlinkMap = new Map<string, string[]>();
  private lowercaseMap = new Map<string, string>();
  private cachedTree: WikiFolderNode | undefined;
  private yieldingQueue: Promise<void> = Promise.resolve();
  private closed = false;
  private readonly collator: Intl.Collator;

  constructor(vaultRoot: string, cache: WikiCacheTarget | null, options: WikiIndexOptions = {}) {
    this.collator = standardCollator(options.locale ?? environmentLocale());
    this.vaultRoot = resolveSymlinks(vaultRoot) ?? resolve(vaultRoot);
    this.store = openStore(cache, stableKey(resolve(vaultRoot)));
    for (const row of this.store?.loadAll() ?? []) {
      const path = nfc(row.path);
      this.pages.set(path, { id: path, title: row.title, modifiedAt: row.mtime, size: row.size });
      this.outgoing.set(path, row.links.map(nfc));
      this.wikilinks.set(path, row.wikilinks.map(nfc));
    }
    this.rebuildDerived();
  }

  close(): void {
    this.closed = true;
    this.store?.close();
  }

  tree(): WikiFolderNode {
    return this.cachedTree ?? { name: "", relPath: "", folders: [], pages: [], files: [] };
  }

  page(id: string): WikiPageSummary | undefined {
    return this.pages.get(nfc(id));
  }

  pageCount(): number {
    return this.pages.size;
  }

  documents(): WikiPageSummary[] {
    return [...this.pages.values()];
  }

  file(id: string): WikiFileSummary | undefined {
    return this.files.get(nfc(id));
  }

  content(id: string): string {
    const path = this.filePath(id);
    if (path === null) throw new Error(t("Can't read the wiki page: {id}", { id }));
    return strictUTF8.decode(readFileSync(path));
  }

  filePath(id: string): string | null {
    const root = resolveSymlinks(this.vaultRoot);
    const target = resolveSymlinks(`${this.vaultRoot}/${id}`);
    if (root === null || target === null) return null;
    if (target !== root && !target.startsWith(`${root}/`)) return null;
    return target;
  }

  pageID(path: string): string | null {
    const resolved = resolveSymlinks(path);
    if (resolved === null) return null;
    const target = nfc(resolved);
    const root = nfc(this.vaultRoot);
    if (!target.startsWith(`${root}/`)) return null;
    return target.slice(root.length + 1);
  }

  linksOf(id: string): string[] {
    return [...(this.linkTargets.get(nfc(id)) ?? [])];
  }

  backlinks(id: string): WikiPageSummary[] {
    const sources = this.backlinkMap.get(nfc(id)) ?? [];
    const result: WikiPageSummary[] = [];
    for (const source of sources) {
      const page = this.pages.get(source);
      if (page) result.push(page);
    }
    return result.sort((a, b) => this.collator.compare(a.title, b.title));
  }

  graph(scope?: string | readonly string[], includeUnresolved = true, filter: WikiGraphFilter = {}): WikiGraphSnapshot {
    return graphSnapshot(
      { pages: this.pages, linkTargets: this.linkTargets, unresolvedWikilinks: this.unresolvedWikilinks },
      scope, includeUnresolved, filter,
    );
  }

  resolveExisting(path: string): string | null {
    const key = nfc(path);
    if (this.pages.has(key)) return key;
    return this.lowercaseMap.get(key.toLowerCase()) ?? null;
  }

  resolveVaultDocument(content: string): string | null {
    const lines = content.split(/(?<!\r)\n/).filter((line) => line.length > 0);
    for (const raw of lines.slice(0, 20)) {
      let line = trimWhitespaces(raw);
      for (const bullet of ["- ", "* "]) {
        if (line.startsWith(bullet)) line = line.slice(bullet.length);
      }
      if (line === "" || !line.toLowerCase().endsWith(".md")) continue;
      const resolved = this.resolveVaultPath(line);
      if (resolved !== null) return resolved;
    }
    return null;
  }

  private resolveVaultPath(trimmed: string): string | null {
    const expanded = expandTilde(trimmed);
    let candidates: string[];
    if (expanded.startsWith("/")) {
      const root = nfc(`${this.vaultRoot}/`);
      const resolved = resolveSymlinks(expanded);
      if (resolved === null) return null;
      const full = nfc(resolved);
      if (!full.startsWith(root)) return null;
      candidates = [full.slice(root.length)];
    } else {
      let rel = trimmed;
      while (rel.startsWith("./")) rel = rel.slice(2);
      candidates = [rel, `${WikiScope.root}/${rel}`];
    }
    for (const candidate of candidates) {
      const existing = this.resolveExisting(candidate);
      if (existing !== null) return existing;
    }
    for (const candidate of candidates) {
      const path = this.filePath(candidate);
      if (path !== null && existsSync(path)) {
        this.refresh();
        return this.resolveExisting(candidate);
      }
    }
    return null;
  }

  refresh(): RefreshDelta {
    const { pages: disk, files: diskFiles } = this.scanDisk();
    const { toParse, added, updated } = this.changedEntries(disk);
    const removedPaths = [...this.pages.keys()].filter((path) => !disk.has(path));
    const files = this.replaceFiles(diskFiles);

    const parsed: ParsedPage[] = [];
    for (const entry of toParse) {
      const page = this.parseFile(entry);
      if (page) parsed.push(page);
    }

    if (parsed.length > 0 || removedPaths.length > 0) {
      this.transact(() => {
        for (const page of parsed) {
          this.adopt(page);
          this.cache(page);
        }
        for (const path of removedPaths) this.forget(path);
      });
    }
    if (parsed.length > 0 || removedPaths.length > 0 || files > 0) this.rebuildDerived();
    return refreshDelta(added, updated, removedPaths.length, files);
  }

  private transact(fn: () => void): void {
    if (this.store === null) return fn();
    try {
      this.store.batch(fn);
    } catch {
    }
  }

  private adopt(page: ParsedMeta): void {
    this.pages.set(page.path, { id: page.path, title: page.title, modifiedAt: page.mtime, size: page.size });
    this.outgoing.set(page.path, page.links);
    this.wikilinks.set(page.path, page.wikilinks);
  }

  private cache(page: ParsedPage): void {
    try {
      this.store?.upsert(
        { path: page.path, mtime: page.mtime, size: page.size, title: page.title, links: page.links, wikilinks: page.wikilinks },
        page.headings,
        page.body,
      );
    } catch {
    }
  }

  private forget(path: string): void {
    this.pages.delete(path);
    this.outgoing.delete(path);
    this.wikilinks.delete(path);
    try {
      this.store?.delete(path);
    } catch {
    }
  }

  private replaceFiles(next: Map<string, WikiFileSummary>): number {
    let changed = 0;
    for (const file of next.values()) {
      const known = this.files.get(file.id);
      if (known === undefined || known.size !== file.size || Math.abs(known.modifiedAt - file.modifiedAt) >= 0.0005) changed += 1;
    }
    for (const id of this.files.keys()) {
      if (!next.has(id)) changed += 1;
    }
    if (changed > 0) {
      this.files = next;
      this.filesGeneration += 1;
    }
    return changed;
  }

  private changedEntries(disk: ReadonlyMap<string, DiskEntry>): { toParse: DiskEntry[]; added: number; updated: number } {
    const toParse: DiskEntry[] = [];
    let added = 0;
    let updated = 0;
    for (const entry of disk.values()) {
      const existing = this.pages.get(entry.path);
      if (existing) {
        const sameTime = Math.abs(existing.modifiedAt - entry.mtime) < 0.0005;
        if (!sameTime || existing.size !== entry.size) {
          toParse.push(entry);
          updated += 1;
        }
      } else {
        toParse.push(entry);
        added += 1;
      }
    }
    return { toParse, added, updated };
  }

  refreshYielding(options: { sliceSize?: number } = {}): Promise<RefreshDelta> {
    const sliceSize = Math.max(1, Math.floor(options.sliceSize ?? REFRESH_SLICE_SIZE));
    const run = this.yieldingQueue.then(() => this.refreshInSlices(sliceSize));
    this.yieldingQueue = run.then(() => {}, () => {});
    return run;
  }

  private async refreshInSlices(sliceSize: number): Promise<RefreshDelta> {
    if (this.closed) return EMPTY_DELTA;
    const { pages: disk, files: diskFiles } = this.scanDisk();
    const { toParse, added, updated } = this.changedEntries(disk);
    const knownAtStart = [...this.pages.keys()];
    const filesGenerationAtStart = this.filesGeneration;
    const planned = new Map(toParse.map((entry) => [entry.path, this.pages.get(entry.path)]));

    const parsed: ParsedMeta[] = [];
    let next = 0;
    while (next < toParse.length) {
      if (next > 0) {
        await nextMacrotask();
        if (this.closed) return EMPTY_DELTA;
      }
      const sliceStarted = performance.now();
      const slice: ParsedPage[] = [];
      let taken = 0;
      while (next < toParse.length && taken < sliceSize && (taken === 0 || performance.now() - sliceStarted < REFRESH_SLICE_BUDGET_MS)) {
        const page = this.parseFile(toParse[next]!);
        if (page) slice.push(page);
        next += 1;
        taken += 1;
      }
      if (slice.length === 0) continue;
      this.transact(() => {
        for (const page of slice) {
          this.cache(page);
          const { headings: _headings, body: _body, ...meta } = page;
          parsed.push(meta);
        }
      });
    }

    const removedPaths = knownAtStart.filter((path) => !disk.has(path) && this.pages.has(path));
    const files = this.filesGeneration === filesGenerationAtStart ? this.replaceFiles(diskFiles) : 0;
    if (parsed.length > 0 || removedPaths.length > 0) {
      for (const page of parsed) {
        if (this.pages.get(page.path) === planned.get(page.path)) this.adopt(page);
      }
      if (removedPaths.length > 0) {
        this.transact(() => {
          for (const path of removedPaths) this.forget(path);
        });
      }
    }
    if (parsed.length > 0 || removedPaths.length > 0 || files > 0) this.rebuildDerived();
    return refreshDelta(added, updated, removedPaths.length, files);
  }

  private scanDisk(): { pages: Map<string, DiskEntry>; files: Map<string, WikiFileSummary> } {
    const entries = new Map<string, DiskEntry>();
    const files = new Map<string, WikiFileSummary>();
    const walk = (directory: string, relative: string): void => {
      let children;
      try {
        children = readdirSync(directory, { withFileTypes: true });
      } catch {
        return;
      }
      for (const child of children) {
        if (child.name.startsWith(".")) continue;
        const full = `${directory}/${child.name}`;
        const rel = relative === "" ? child.name : `${relative}/${child.name}`;
        if (child.isDirectory()) {
          walk(full, rel);
          continue;
        }
        if (!child.isFile()) continue;
        const isPage = wikiDocumentFormat(child.name) !== undefined;
        const found = isPage ? undefined : wikiFileKind(child.name);
        const kind = found !== undefined && WIKI_TREE_FILE_KINDS.includes(found) ? found : undefined;
        if (!isPage && kind === undefined) continue;
        let stat;
        try {
          stat = statSync(full);
        } catch {
          continue;
        }
        const id = nfc(rel);
        if (kind === undefined) entries.set(id, { path: id, mtime: stat.mtimeMs / 1000, size: stat.size });
        else files.set(id, { id, name: nfc(child.name), kind, modifiedAt: stat.mtimeMs / 1000, size: stat.size });
      }
    };
    walk(this.vaultRoot, "");
    return { pages: entries, files };
  }

  private parseFile(entry: DiskEntry): ParsedPage | null {
    let text: string;
    try {
      text = strictUTF8.decode(readFileSync(`${this.vaultRoot}/${entry.path}`));
    } catch {
      return null;
    }
    const result = parseDocument(text, entry.path);
    const stem = deletingPathExtension(lastPathComponent(entry.path));
    return {
      ...entry,
      title: result.title ?? stem,
      headings: result.headings.join("\n"),
      body: result.body,
      links: result.links.map(nfc),
      wikilinks: result.wikilinks.map(nfc),
    };
  }

  private rebuildDerived(): void {
    const derived = deriveState(this.pages, this.files, this.outgoing, this.wikilinks, this.collator);
    this.backlinkMap = derived.backlinks;
    this.lowercaseMap = derived.lowercase;
    this.cachedTree = derived.tree;
    this.linkTargets = derived.linkTargets;
    this.unresolvedWikilinks = derived.unresolvedWikilinks;
  }

  search(query: string, limit = 40): WikiSearchHit[] {
    const trimmed = trimWhitespacesAndNewlines(query);
    if (trimmed === "") return [];
    if (this.store !== null) {
      return this.store.search(trimmed, limit).map((row) => ({
        id: row.path,
        title: row.title,
        snippet: row.snippet.replaceAll("\n", " "),
        score: row.score,
      }));
    }
    return this.scanSearch(trimmed, limit);
  }

  private scanSearch(query: string, limit: number): WikiSearchHit[] {
    const tokens = splitOnWhitespace(query.toLowerCase());
    const first = tokens[0];
    if (first === undefined) return [];
    const hits: WikiSearchHit[] = [];
    for (const page of this.pages.values()) {
      let text: string;
      try {
        text = parseDocument(this.content(page.id), page.id).body;
      } catch {
        continue;
      }
      const lower = text.toLowerCase();
      if (!tokens.every((token) => lower.includes(token))) continue;
      const title = page.title.toLowerCase();
      const titleBonus = tokens.some((token) => title.includes(token)) ? 100.0 : 0.0;
      const occurrences = lower.split(first).length - 1;
      hits.push({ id: page.id, title: page.title, snippet: snippet(first, text), score: titleBonus + occurrences });
    }
    return hits.sort((a, b) => b.score - a.score).slice(0, Math.max(0, limit));
  }
}

function snippet(token: string, text: string, radius = 60): string {
  const lowerText = text.toLowerCase();
  const found = token === "" ? -1 : lowerText.indexOf(token.toLowerCase());
  if (found < 0 || lowerText.length !== text.length) {
    return [...text].slice(0, radius * 2).join("").replaceAll("\n", " ");
  }
  const before = [...text.slice(0, found)];
  const after = [...text.slice(found + token.length)];
  const head = before.slice(Math.max(0, before.length - radius)).join("");
  const tail = after.slice(0, radius).join("");
  return (head + text.slice(found, found + token.length) + tail).replaceAll("\n", " ");
}

function openStore(cache: WikiCacheTarget | null, vault: string): WikiStore | null {
  try {
    if (cache === null) {
      const { connection, schema } = temporarySchema("wiki");
      return new WikiStore(connection, vault, schema);
    }
    return new WikiStore(cache.connection, vault, cache.schema);
  } catch {
    return null;
  }
}
