import { normalize, stemKey } from "../../../../shared/wiki/link.ts";
import { deletingPathExtension, splitOmittingEmpty, swiftCompare } from "../../../../shared/strings.ts";
import type { WikiFileSummary, WikiFolderNode, WikiPageSummary } from "./models.ts";

export interface DerivedState {
  backlinks: Map<string, string[]>;
  lowercase: Map<string, string>;
  tree: WikiFolderNode;
  linkTargets: Map<string, string[]>;
  unresolvedWikilinks: Map<string, string[]>;
}

export function deriveState(
  pages: ReadonlyMap<string, WikiPageSummary>,
  files: ReadonlyMap<string, WikiFileSummary>,
  outgoing: ReadonlyMap<string, string[]>,
  wikilinks: ReadonlyMap<string, string[]>,
  collator: Intl.Collator,
): DerivedState {
  const stemIndex = new Map<string, string[]>();
  for (const id of pages.keys()) {
    const stem = stemKey(deletingPathExtension(id));
    const bucket = stemIndex.get(stem);
    if (bucket) bucket.push(id);
    else stemIndex.set(stem, [id]);
  }
  for (const bucket of stemIndex.values()) bucket.sort(swiftCompare);

  const linkTargets = new Map<string, string[]>();
  for (const [source, targets] of outgoing) linkTargets.set(source, [...targets]);
  const unresolved = new Map<string, string[]>();
  for (const [source, targets] of wikilinks) {
    if (!pages.has(source)) continue;
    const merged = linkTargets.get(source) ?? [];
    const seen = new Set(merged);
    const missing: string[] = [];
    for (const target of targets) {
      const hit = resolveWikilink(target, source, pages, stemIndex);
      if (hit === null) {
        missing.push(target);
        continue;
      }
      if (hit !== source && !seen.has(hit)) {
        seen.add(hit);
        merged.push(hit);
      }
    }
    linkTargets.set(source, merged);
    if (missing.length > 0) unresolved.set(source, missing);
  }

  const backlinks = new Map<string, string[]>();
  for (const [source, targets] of linkTargets) {
    for (const target of targets) {
      if (!pages.has(target) || target === source) continue;
      const bucket = backlinks.get(target);
      if (bucket) bucket.push(source);
      else backlinks.set(target, [source]);
    }
  }
  const lowercase = new Map<string, string>();
  for (const id of pages.keys()) {
    const key = id.toLowerCase();
    if (!lowercase.has(key)) lowercase.set(key, id);
  }
  return { backlinks, lowercase, tree: buildTree(pages, files, collator), linkTargets, unresolvedWikilinks: unresolved };
}

function resolveWikilink(
  target: string,
  source: string,
  pages: ReadonlyMap<string, WikiPageSummary>,
  stemIndex: ReadonlyMap<string, string[]>,
): string | null {
  if (pages.has(target)) return target;
  const withExtension = `${target}.md`;
  if (pages.has(withExtension)) return withExtension;
  const sibling = normalize(withExtension, source);
  if (pages.has(sibling)) return sibling;
  const candidates = stemIndex.get(stemKey(target));
  const first = candidates?.[0];
  if (candidates === undefined || first === undefined) return null;
  if (candidates.length === 1) return first;
  const sourceDirs = splitOmittingEmpty(source, "/").slice(0, -1);
  const rank = (id: string): [number, number, string] => {
    const parts = splitOmittingEmpty(id, "/");
    let shared = 0;
    while (shared < parts.length - 1 && shared < sourceDirs.length && parts[shared] === sourceDirs[shared]) shared += 1;
    return [-shared, parts.length, id];
  };
  let best = first;
  let bestRank = rank(first);
  for (const candidate of candidates.slice(1)) {
    const current = rank(candidate);
    const order = current[0] - bestRank[0] || current[1] - bestRank[1] || swiftCompare(current[2], bestRank[2]);
    if (order < 0) {
      best = candidate;
      bestRank = current;
    }
  }
  return best;
}

function buildTree(
  pages: ReadonlyMap<string, WikiPageSummary>,
  files: ReadonlyMap<string, WikiFileSummary>,
  collator: Intl.Collator,
): WikiFolderNode {
  interface Builder {
    folders: Map<string, Builder>;
    pages: WikiPageSummary[];
    files: WikiFileSummary[];
  }
  const root: Builder = { folders: new Map(), pages: [], files: [] };
  const folderOf = (id: string): Builder => {
    let node = root;
    for (const dir of splitOmittingEmpty(id, "/").slice(0, -1)) {
      let next = node.folders.get(dir);
      if (!next) {
        next = { folders: new Map(), pages: [], files: [] };
        node.folders.set(dir, next);
      }
      node = next;
    }
    return node;
  };
  for (const page of pages.values()) folderOf(page.id).pages.push(page);
  for (const file of files.values()) folderOf(file.id).files.push(file);
  const convert = (builder: Builder, name: string, relPath: string): WikiFolderNode => {
    const folders = [...builder.folders.keys()]
      .sort(collator.compare)
      .map((key) => convert(builder.folders.get(key)!, key, relPath === "" ? key : `${relPath}/${key}`));
    const sortedPages = [...builder.pages].sort((a, b) => collator.compare(a.title, b.title));
    const sortedFiles = [...builder.files].sort((a, b) => collator.compare(a.name, b.name));
    return { name, relPath, folders, pages: sortedPages, files: sortedFiles };
  };
  return convert(root, "", "");
}
