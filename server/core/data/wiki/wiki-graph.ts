import { WikiScope, type WikiGraphEdge, type WikiGraphNode, type WikiGraphSnapshot } from "../../../../shared/wiki/graph.ts";
import { lastPathComponent, nfc, swiftCompare } from "../../../../shared/strings.ts";
import type { WikiPageSummary } from "./models.ts";

export interface WikiGraphFilter {
  only?: ReadonlySet<string>;
  includeOrphans?: boolean;
}

export interface WikiGraphLinks {
  pages: ReadonlyMap<string, WikiPageSummary>;
  linkTargets: ReadonlyMap<string, string[]>;
  unresolvedWikilinks: ReadonlyMap<string, string[]>;
}

export function graphSnapshot(
  links: WikiGraphLinks, scope?: string | readonly string[], includeUnresolved = true, filter: WikiGraphFilter = {},
): WikiGraphSnapshot {
  const { pages, linkTargets, unresolvedWikilinks } = links;
  const prefixes = scope === undefined ? undefined : (typeof scope === "string" ? [scope] : scope).map((folder) => `${nfc(folder)}/`);
  const inScope = (id: string): boolean => prefixes === undefined || prefixes.some((prefix) => id.startsWith(prefix));
  const picked = (id: string): boolean => filter.only === undefined || filter.only.has(id);

  const scoped = [...pages.values()].filter((page) => inScope(page.id) && picked(page.id)).sort((a, b) => swiftCompare(a.id, b.id));
  const rawEdges: [string, string][] = [];
  const unresolvedTitles = new Map<string, string>();

  for (const page of scoped) {
    const source = page.id;
    for (const target of linkTargets.get(source) ?? []) {
      if (target === source) continue;
      if (inScope(target)) {
        if (!pages.has(target) || !picked(target)) continue;
        rawEdges.push([source, target]);
      } else if (includeUnresolved) {
        const outside = pages.get(target);
        if (!outside) continue;
        unresolvedTitles.set(target, outside.title);
        rawEdges.push([source, target]);
      }
    }
    if (!includeUnresolved) continue;
    for (const stem of unresolvedWikilinks.get(source) ?? []) {
      const id = WikiScope.unresolvedIDPrefix + stem;
      unresolvedTitles.set(id, lastPathComponent(stem));
      rawEdges.push([source, id]);
    }
  }

  let ids = scoped.map((page) => page.id);
  ids.push(...[...unresolvedTitles.keys()].sort(swiftCompare));
  if (filter.includeOrphans === false) {
    const linked = new Set(rawEdges.flat());
    ids = ids.filter((id) => linked.has(id));
  }
  const indexByID = new Map(ids.map((id, index) => [id, index]));

  const pairs = new Map<string, { low: number; high: number; up: boolean; down: boolean }>();
  for (const [source, target] of rawEdges) {
    const s = indexByID.get(source);
    const t = indexByID.get(target);
    if (s === undefined || t === undefined || s === t) continue;
    const low = Math.min(s, t);
    const high = Math.max(s, t);
    const key = `${low}:${high}`;
    const pair = pairs.get(key) ?? { low, high, up: false, down: false };
    if (s === low) pair.up = true;
    else pair.down = true;
    pairs.set(key, pair);
  }
  const edges = [...pairs.values()]
    .sort((a, b) => (a.low !== b.low ? a.low - b.low : a.high - b.high))
    .map((pair): WikiGraphEdge => {
      if (pair.up && pair.down) return { source: pair.low, target: pair.high, mutual: true };
      return pair.up ? { source: pair.low, target: pair.high } : { source: pair.high, target: pair.low };
    });

  const degrees = ids.map(() => 0);
  for (const edge of edges) {
    degrees[edge.source]! += 1;
    degrees[edge.target]! += 1;
  }
  const nodes = ids.map((id, index): WikiGraphNode => {
    const page = pages.get(id);
    if (page && inScope(id)) return { id, title: page.title, degree: degrees[index]!, kind: "page" };
    return { id, title: unresolvedTitles.get(id) ?? id, degree: degrees[index]!, kind: "unresolved" };
  });
  return { nodes, edges };
}
