import { createHash } from "node:crypto";
import { statSync } from "node:fs";
import { basename, posix } from "node:path";
import { WikiScope } from "../../../shared/wiki/graph.ts";
import { vaultFrame, type VaultRules } from "../../../shared/wiki/vault-rules.ts";
import { htmlChunks, markdownChunks } from "../../core/data/retrieval/chunk.ts";
import type { IndexDocument } from "../../core/data/retrieval/knowledge-index.ts";
import type { WikiIndex } from "../../core/data/wiki/wiki-index.ts";
import type { KnowledgeSource } from "../../core/host/seams.ts";
import { VaultWikis } from "./vault-rules.ts";
import { t } from "../../../shared/i18n.ts";

export const WIKI_SOURCE = "wiki";

const ROOT_INDEX = /^index\.(html?|md|markdown)$/i;
const ORIGINAL_FILE = /\.(md|markdown|txt|html?)$/i;
const ANCHOR = /<a\b[^>]*>/gi;

function isFile(path: string): boolean {
  try {
    return statSync(path).isFile();
  } catch {
    return false;
  }
}

export function contentHash(text: string): string {
  return createHash("sha256").update(text).digest("hex");
}

export function wikiDocument(ref: string, text: string, path: string): IndexDocument | undefined {
  const lower = ref.toLowerCase();
  const name = ref.split("/").pop() ?? ref;
  if (lower.endsWith(".html") || lower.endsWith(".htm")) {
    const doc = htmlChunks(text);
    return {
      source: WIKI_SOURCE, ref, title: doc.title !== "" ? doc.title : name, hash: contentHash(text),
      info: {
        ...(doc.meta.description !== undefined && doc.meta.description !== "" ? { description: doc.meta.description } : {}),
        ...(doc.meta["kb:type"] !== undefined ? { type: doc.meta["kb:type"] } : {}),
        ...(doc.meta["kb:updated"] !== undefined ? { updated: doc.meta["kb:updated"] } : {}),
        location: path,
      },
      chunks: doc.chunks.map((chunk) => ({ ...chunk, dense: true })),
    };
  }
  if (lower.endsWith(".md") || lower.endsWith(".markdown")) {
    const doc = markdownChunks(text, name.replace(/\.(md|markdown)$/i, ""));
    return {
      source: WIKI_SOURCE, ref, title: doc.title, hash: contentHash(text), info: { location: path },
      chunks: doc.chunks.map((chunk) => ({ ...chunk, dense: true })),
    };
  }
  return undefined;
}

function attribute(tag: string, name: string): string | undefined {
  const match = new RegExp(`\\b${name}\\s*=\\s*(?:"([^"]*)"|'([^']*)')`, "i").exec(tag);
  return match === null ? undefined : (match[1] ?? match[2]);
}

function anchors(ref: string, html: string): { path: string; rel?: string }[] {
  const out: { path: string; rel?: string }[] = [];
  for (const [tag] of html.matchAll(ANCHOR)) {
    const href = attribute(tag, "href");
    if (href === undefined || href === "" || href.startsWith("#") || /^[a-z][a-z0-9+.-]*:/i.test(href)) continue;
    let target = href.replace(/[?#].*$/, "");
    try {
      target = decodeURI(target);
    } catch {
    }
    const path = posix.normalize(posix.join(posix.dirname(ref), target));
    const rel = attribute(tag, "rel")?.trim();
    out.push({ path, ...(rel === undefined || rel === "" ? {} : { rel }) });
  }
  return out;
}

function scopePrefix(wiki: WikiIndex): string {
  const prefix = `${WikiScope.root}/`;
  return wiki.documents().some((page) => page.id.startsWith(prefix)) ? prefix : "";
}

function isRootIndex(scopes: readonly string[], id: string): boolean {
  return scopes.some((prefix) => id.startsWith(prefix) && ROOT_INDEX.test(id.slice(prefix.length)));
}

export function wikiKnowledgeSource(wiki: () => WikiIndex | undefined, vaults: VaultWikis = new VaultWikis()): KnowledgeSource {
  const vaultRules = (index: WikiIndex): VaultRules | undefined => vaults.rules(index.vaultRoot);
  const scopes = (index: WikiIndex): string[] =>
    [scopePrefix(index), ...vaults.subWikiFolders(index.vaultRoot).map((folder) => `${folder}/`)];
  return {
    name: WIKI_SOURCE,
    get label() {
      return t("Wiki");
    },
    section: "wiki",
    async entries() {
      const index = wiki();
      if (index === undefined) return [];
      await index.refreshYielding();
      const inScope = scopes(index);
      return index.documents()
        .filter((page) => inScope.some((prefix) => page.id.startsWith(prefix)) && !isRootIndex(inScope, page.id))
        .map((page) => ({ ref: page.id, hash: `${page.modifiedAt}:${page.size}` }));
    },
    load(ref) {
      const index = wiki();
      const summary = index?.page(ref);
      const path = index?.filePath(ref);
      if (index === undefined || summary === undefined || path === null || path === undefined) return undefined;
      let text: string;
      try {
        text = index.content(ref);
      } catch {
        return undefined;
      }
      const doc = wikiDocument(ref, text, path);
      return doc === undefined ? undefined : { ...doc, hash: `${summary.modifiedAt}:${summary.size}` };
    },
    target: (ref) => ({ section: "wiki", args: { pageID: ref } }),
    describe: (ref) => {
      const at = ref.lastIndexOf("/");
      return at < 0 ? undefined : ref.slice(0, at);
    },
    resolve: (text) => {
      const index = wiki();
      if (index === undefined) return undefined;
      const clean = text.trim().replace(/^\.\//, "");
      const direct = index.resolveExisting(clean) ?? index.resolveExisting(`${WikiScope.root}/${clean}`);
      if (direct !== null) return direct;
      const stem = clean.replace(/\.(html?|md|markdown)$/i, "").split("/").pop()?.toLowerCase();
      if (stem === undefined || stem === "") return undefined;
      const found = index.documents().filter((page) => (page.id.split("/").pop() ?? "").replace(/\.(html?|md|markdown)$/i, "").toLowerCase() === stem);
      return found.length === 1 ? found[0]!.id : undefined;
    },
    graph: {
      links: (ref) => {
        const index = wiki();
        if (index === undefined || index.page(ref) === undefined) return undefined;
        const relsOf = (source: string): Map<string, string> => {
          const rels = new Map<string, string>();
          let text = "";
          try {
            text = /\.html?$/i.test(source) ? index.content(source) : "";
          } catch {
            return rels;
          }
          for (const anchor of anchors(source, text)) {
            const resolved = index.resolveExisting(anchor.path) ?? anchor.path;
            if (anchor.rel !== undefined && !rels.has(resolved)) rels.set(resolved, anchor.rel);
          }
          return rels;
        };
        const mine = relsOf(ref);
        const outgoing = index.linksOf(ref).filter((target) => target !== ref).map((target) => {
          const existing = index.resolveExisting(target);
          const rel = mine.get(existing ?? target);
          return { ref: existing ?? target, ...(rel === undefined ? {} : { rel }), ...(existing === null ? { missing: true } : {}) };
        });
        const inScope = scopes(index);
        const incoming = index.backlinks(ref).filter((page) => page.id !== ref && !isRootIndex(inScope, page.id)).map((page) => {
          const rel = relsOf(page.id).get(ref);
          return { ref: page.id, ...(rel === undefined ? {} : { rel }) };
        });
        return { outgoing, incoming };
      },
      originals: (ref) => {
        const index = wiki();
        if (index === undefined || index.page(ref) === undefined || !/\.html?$/i.test(ref)) return [];
        let text = "";
        try {
          text = index.content(ref);
        } catch {
          return [];
        }
        const rawFolders = vaults.rawFolders(index.vaultRoot).map((folder) => `${folder}/`);
        const found = new Map<string, string>();
        for (const anchor of anchors(ref, text)) {
          if (found.has(anchor.path) || !ORIGINAL_FILE.test(anchor.path) || !rawFolders.some((folder) => anchor.path.startsWith(folder))) continue;
          const path = index.filePath(anchor.path);
          if (path !== null && isFile(path)) found.set(anchor.path, path);
        }
        return [...found].map(([original, path]) => ({ ref: original, path }));
      },
      frame: () => {
        const index = wiki();
        if (index === undefined) return undefined;
        const value = vaultRules(index);
        return value === undefined ? undefined : vaultFrame(value);
      },
      parse: (path, text) => wikiDocument(basename(path), text, path),
    },
  };
}
