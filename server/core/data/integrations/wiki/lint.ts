import { join } from "node:path";
import type { AppKnowledgePair, AppKnowledgeSync, KnowledgePairsArgs, KnowledgeSyncArgs } from "../../../../../tools/src/app/protocol.ts";
import { chunksOf } from "./chunk.ts";
import { manifestItems } from "./check.ts";
import { parsePage, wikiTarget } from "./page.ts";
import { readText, wikiPages, type Vault } from "./vault.ts";
import { errorMessage } from "../../../../../shared/strings.ts";

export interface LintPair {
  a: string;
  b: string;
  score: number;
  a_heading: string;
  b_heading: string;
}

export interface LintMention {
  src: string;
  dst: string;
  title: string;
  count: number;
}

export interface LintReport {
  orphans: string[];
  unsourced: string[];
  mentions: LintMention[];
  one_way: [string, string][];
  same_title: [string, string][];
  duplicates: LintPair[];
  near: LintPair[];
  notes: string[];
}

export type PairsSource = (min: number) => Promise<{ pairs: AppKnowledgePair[]; notes: string[] }>;

export interface LintKnowledge {
  sync(args: KnowledgeSyncArgs): Promise<AppKnowledgeSync>;
  pairs(args: KnowledgePairsArgs): Promise<AppKnowledgePair[]>;
}

export const PAIRS_LIMIT = 20_000;
const NEEDS_SERVER = "겹치는 쪽·가까운 쪽은 soguem 서버의 지식 검색이 있어야 센다";

interface WikiRead {
  title: Map<string, string>;
  kind: Map<string, string | undefined>;
  raw: Map<string, string>;
  links: [string, string, string][];
  text: Map<string, string>;
}

function readWiki(vault: Vault): WikiRead {
  const rules = vault.rules.wiki;
  const wiki = join(vault.root, rules.dir);
  const out: WikiRead = { title: new Map(), kind: new Map(), raw: new Map(), links: [], text: new Map() };
  for (const [rel, path] of [...wikiPages(vault)].sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))) {
    const text = readText(path);
    if (text === undefined) continue;
    const page = parsePage(path, text, rules);
    out.title.set(rel, page.title);
    out.kind.set(rel, page.meta.get(rules.meta.type));
    out.raw.set(rel, page.meta.get(rules.meta.raw) ?? "");
    for (const link of page.links) {
      if (link.tag !== "a") continue;
      const dst = wikiTarget(wiki, path, link.href, rules);
      if (dst === undefined) continue;
      const rels = (link.rel ?? "").split(/\s+/).filter((rel) => rel !== "");
      for (const relation of rels.length > 0 ? rels : [""]) out.links.push([rel, dst, relation]);
    }
    const frame = new Set(rules.frame.headings.map((name) => `${page.title} > ${name}`));
    out.text.set(rel, chunksOf(text, page.title).filter((chunk) => !frame.has(chunk.heading)).map((chunk) => chunk.text).join("\n"));
  }
  return out;
}

function adjacency(wiki: WikiRead): Map<string, Set<string>> {
  const out = new Map<string, Set<string>>();
  const add = (a: string, b: string) => {
    if (!out.has(a)) out.set(a, new Set());
    out.get(a)!.add(b);
  };
  for (const [a, b] of wiki.links) {
    if (a !== b && wiki.title.has(b)) {
      add(a, b);
      add(b, a);
    }
  }
  return out;
}

function closePairs(vault: Vault, raw: readonly AppKnowledgePair[], adj: Map<string, Set<string>>, kind: Map<string, string | undefined>): { duplicates: LintPair[]; near: LintPair[] } {
  const { duplicate, near } = vault.rules.wiki.lint;
  const frame = vault.rules.wiki.frame;
  const prefix = `wiki:${vault.rules.wiki.dir}/`;
  const page = (id: string) => (id.startsWith(prefix) ? id.slice(prefix.length) : undefined);
  const framed = (side: AppKnowledgePair["a"], type: string | undefined) =>
    frame.headings.some((name) => side.heading === `${side.title} > ${name}`) || (frame.headTypes.includes(side.type ?? type ?? "") && side.heading === side.title);
  const best = new Map<string, LintPair>();
  for (const pair of raw) {
    let a = page(pair.a.id);
    let b = page(pair.b.id);
    if (a === undefined || b === undefined || a === b || !kind.has(a) || !kind.has(b)) continue;
    if (pair.score < near || (framed(pair.a, kind.get(a)) && framed(pair.b, kind.get(b)))) continue;
    let ha = pair.a.heading;
    let hb = pair.b.heading;
    if (b < a) [a, b, ha, hb] = [b, a, hb, ha];
    const key = `${a}\n${b}`;
    const old = best.get(key);
    if (old === undefined || pair.score > old.score) best.set(key, { a, b, score: Math.round(pair.score * 1000) / 1000, a_heading: ha, b_heading: hb });
  }
  const duplicates: LintPair[] = [];
  const close: LintPair[] = [];
  for (const pair of best.values()) {
    const around = adj.get(pair.a) ?? new Set<string>();
    if (pair.score >= duplicate && kind.get(pair.a) === kind.get(pair.b)) duplicates.push(pair);
    else if (!around.has(pair.b) && ![...around].some((page) => adj.get(pair.b)?.has(page))) close.push(pair);
  }
  const order = (x: LintPair, y: LintPair) => y.score - x.score || (x.a < y.a ? -1 : x.a > y.a ? 1 : 0) || (x.b < y.b ? -1 : x.b > y.b ? 1 : 0);
  return { duplicates: duplicates.sort(order), near: close.sort(order) };
}

function escapeRegExp(text: string): string {
  return text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

function mentions(vault: Vault, wiki: WikiRead): LintMention[] {
  const types = new Set(vault.rules.wiki.lint.mentionTypes);
  const linked = new Set(wiki.links.map(([a, b]) => `${a}\n${b}`));
  const out: LintMention[] = [];
  for (const [dst, title] of wiki.title) {
    if (!types.has(wiki.kind.get(dst) ?? "") || [...title].length < 2) continue;
    const body = title.split(/\s+/).filter((word) => word !== "").map(escapeRegExp).join("\\s+");
    const pattern = new RegExp(`(?<![0-9A-Za-z])${body}(?![0-9A-Za-z])`, "giu");
    for (const [src, text] of wiki.text) {
      if (src === dst || linked.has(`${src}\n${dst}`)) continue;
      const count = [...text.matchAll(pattern)].length;
      if (count > 0) out.push({ src, dst, title, count });
    }
  }
  return out.sort((x, y) => y.count - x.count || (x.src < y.src ? -1 : x.src > y.src ? 1 : 0) || (x.dst < y.dst ? -1 : x.dst > y.dst ? 1 : 0));
}

export function knowledgePairs(vault: Vault, knowledge: LintKnowledge): PairsSource {
  return async (min) => {
    const notes: string[] = [];
    const synced = await knowledge.sync({ sources: ["wiki"], wait: true });
    if (synced.pendingEmbeddings > 0) notes.push(`soguem 가 아직 벡터를 채우는 조각이 ${synced.pendingEmbeddings}개라 그 조각은 견주지 못했다`);
    const { headings, headTypes } = vault.rules.wiki.frame;
    const pairs = await knowledge.pairs({
      min, source: "wiki", limit: PAIRS_LIMIT, perDocument: true, frameHeadings: headings, frameHeadTypes: headTypes,
    });
    if (pairs.length >= PAIRS_LIMIT) {
      const cut = Math.min(...pairs.map((pair) => pair.score));
      notes.push(`쪽 쌍이 상한 ${PAIRS_LIMIT}개에 닿아 ${cut.toFixed(3)} 아래의 쌍은 견주지 못했다`);
    }
    return { pairs, notes };
  };
}

export async function lintVault(vault: Vault, options: { pairs: PairsSource; top?: number }): Promise<LintReport> {
  const wiki = readWiki(vault);
  const pages = [...wiki.title.keys()];
  const targets = new Set(wiki.links.filter(([a, b]) => a !== b).map(([, b]) => b));
  const orphans = pages.filter((page) => !targets.has(page));
  const cited = new Set([...wiki.raw.values()].flatMap((raw) => raw.split(/\s+/).filter((item) => item !== "")));
  const unsourced = [...manifestItems(vault).keys()].filter((item) => !cited.has(item)).sort();
  const contradicts = new Set(wiki.links.filter(([a, b, rel]) => rel === "contradicts" && a !== b).map(([a, b]) => `${a}\n${b}`));
  const oneWay = [...contradicts].map((key) => key.split("\n") as [string, string]).filter(([a, b]) => !contradicts.has(`${b}\n${a}`))
    .sort((x, y) => (x.join("\n") < y.join("\n") ? -1 : 1));
  const byTitle = new Map<string, string[]>();
  for (const page of pages) {
    const key = wiki.title.get(page)!.toLowerCase().split(/\s+/).filter((word) => word !== "").join(" ");
    if (!byTitle.has(key)) byTitle.set(key, []);
    byTitle.get(key)!.push(page);
  }
  const sameTitle: [string, string][] = [];
  for (const group of byTitle.values()) for (let i = 0; i < group.length; i += 1) for (let j = i + 1; j < group.length; j += 1) sameTitle.push([group[i]!, group[j]!]);

  const { duplicate, near } = vault.rules.wiki.lint;
  const notes: string[] = [];
  let duplicates: LintPair[] = [];
  let close: LintPair[] = [];
  try {
    const got = await options.pairs(Math.min(duplicate, near));
    notes.push(...got.notes);
    ({ duplicates, near: close } = closePairs(vault, got.pairs, adjacency(wiki), wiki.kind));
  } catch (error) {
    notes.push(`${NEEDS_SERVER}: ${errorMessage(error)}`);
  }
  return {
    orphans, unsourced, mentions: mentions(vault, wiki), one_way: oneWay, same_title: sameTitle,
    duplicates, near: close.slice(0, options.top ?? 20), notes,
  };
}

function pairLine(pair: LintPair, dir: string): string {
  return `  ${pair.score.toFixed(3)}  ${dir}/${pair.a} ↔ ${dir}/${pair.b}\n         ${pair.a_heading} ↔ ${pair.b_heading}`;
}

export function lintText(vault: Vault, report: LintReport, top: number): string {
  const dir = vault.rules.wiki.dir;
  const raw = vault.rules.raw?.dir ?? "raw";
  const { duplicate, near } = vault.rules.wiki.lint;
  const sections: [string, string[]][] = [
    ["들어오는 링크가 없는 쪽", report.orphans.map((page) => `  ${dir}/${page}`)],
    ["source 쪽이 없는 원본", report.unsourced.map((item) => `  ${raw}/${item}`)],
    ["제목을 적었는데 링크가 없다", report.mentions.map((m) => `  ${dir}/${m.src} → ${dir}/${m.dst}  「${m.title}」 ${m.count}번`)],
    ["contradicts 가 한쪽에만 있다", report.one_way.map(([a, b]) => `  ${dir}/${a} → ${dir}/${b}`)],
    ["제목이 같은 쪽", report.same_title.map(([a, b]) => `  ${dir}/${a} ↔ ${dir}/${b}`)],
    [`겹치는 쪽 (같은 종류, ${duplicate.toFixed(2)} 이상)`, report.duplicates.map((pair) => pairLine(pair, dir))],
    [`이어지지 않은 가까운 쪽 (${near.toFixed(2)} 이상, 위 ${top}개)`, report.near.map((pair) => pairLine(pair, dir))],
  ];
  const out: string[] = [];
  for (const [title, lines] of sections) out.push(`${title} ${lines.length}`, ...lines);
  for (const note of report.notes) out.push(`주의: ${note}`);
  return out.join("\n");
}
