import { existsSync, readFileSync, statSync } from "node:fs";
import { basename, dirname, join, relative, resolve, sep } from "node:path";
import { spawnSync } from "node:child_process";
import { checkVault } from "./check.ts";
import { splitUrl, unescapeHtml, unquote } from "./html.ts";
import { parsePage } from "./page.ts";
import { comparePaths, filesUnder, readText, relativePath, suffixOf, typeOfFolder, type Vault } from "./vault.ts";
import { localDayStamp } from "../../../../../shared/time-text.ts";
import type { WikiFinding } from "../../../../../tools/src/app/gateway/wiki.ts";

export type Finding = WikiFinding;

interface Line {
  n: number;
  raw: string;
  kind: string | undefined;
  section: string;
  table: number | undefined;
  hrefs: string[];
  linked: boolean;
}

const TEXT_EXT = new Set([".md", ".html", ".htm", ".txt", ".csv", ".rst", ".json", ".jsonl", ".xml", ".py", ".toml"]);

const TAG = /<\/?[A-Za-z][^<>]*>|<!--[\s\S]*?-->/g;
const LATEX = /\\[A-Za-z]+/g;
const HREF = /href="([^"]*)"/g;
const H = /<h([1-4])\b[^>]*>(.*?)<\/h\1>/;
const QUOTE = /<q>(.*?)<\/q>/g;
const DROP = /<(code|kbd|del|a)\b[^>]*>.*?<\/\1>/g;
const MD_LINK = /!?\[([^\]]*)\]\([^)]*\)/g;
const WS = /\s+/gu;
const ISO_DATE = /(?<!\d)\d{4}-\d{2}-\d{2}(?!\d)/g;
const CAND = /(?<![\p{L}\p{N}_@.#/\-+])(\d{1,3}(?:,\d{3})+(?:\.\d+)?|\d+\.\d+|\.\d+|\d+)(?![.,]?\d)(\s?%p?|[A-Za-z]+)?/gu;
const UNITS = new Set(["K", "M", "B", "k", "G", "GB", "MB", "KB", "TB", "GiB", "MiB", "ms", "s", "px", "x", "tok"]);
const NUM = /\d{1,3}(?:,\d{3})+(?:\.\d+)?|\d+(?:\.\d+)?|(?<!\d)\.\d+/g;
const BLOCK = /^\s*<(p|li|tr|dd|dt|figcaption|caption|blockquote|h[1-4])\b/;
const HEADING_KINDS = new Set(["h1", "h2", "h3", "h4"]);
const NUMBER_LINE_KINDS = new Set(["p", "li", "tr", "dd", "figcaption"]);

const REPLACEMENTS: [string, string][] = [
  ["’", "'"], ["‘", "'"], ["“", '"'], ["”", '"'], ["–", "-"], ["—", "-"], ["−", "-"], [" ", " "], ["…", "..."], ["**", ""], ["__", ""], ["`", ""],
];

export function normalize(text: string): string {
  let out = unescapeHtml(text);
  for (const [from, to] of REPLACEMENTS) out = out.split(from).join(to);
  return out.replace(WS, " ").trim().toLowerCase();
}

export function strip(text: string): string {
  return unescapeHtml(text.replace(TAG, " ")).replace(WS, " ").trim();
}

function alnum(text: string): string {
  return text.replace(/[^\p{L}\p{N}]+/gu, "");
}

function numericPart(candidate: string): string {
  return /^[\d,.]+/.exec(candidate)![0];
}

function tolerance(num: string): number {
  const decimals = num.includes(".") ? num.split(".")[1]!.length : 0;
  return 0.5 * 10 ** -decimals + 1e-9;
}

function lines(text: string): string[] {
  const out = text.split(/\r\n|\r|\n/);
  if (out.at(-1) === "") out.pop();
  return out;
}

export function candidates(raw: string): string[] {
  const text = strip(raw.replace(DROP, " ")).replace(ISO_DATE, " ");
  const keep: string[] = [];
  for (const match of text.matchAll(CAND)) {
    const num = match[1]!;
    const suffix = (match[2] ?? "").trim();
    if (suffix !== "" && /\p{L}/u.test(suffix[0]!) && !UNITS.has(suffix)) continue;
    if (suffix !== "" || num.includes(".") || num.includes(",") || num.length >= 4) keep.push(num + suffix);
  }
  return keep;
}

export function derived(raw: string, candidate: string): boolean {
  const num = numericPart(candidate);
  const value = Number(num.replaceAll(",", ""));
  const tol = tolerance(num);
  const xs = [...strip(raw.replace(DROP, " ")).matchAll(NUM)].map((match) => Number(match[0].replaceAll(",", "")));
  if (xs.length > 8) return false;
  for (let i = 0; i < xs.length; i += 1) {
    for (let j = i + 1; j < xs.length; j += 1) {
      const a = xs[i]!;
      const b = xs[j]!;
      if (value === a || value === b) continue;
      if (Math.abs(Math.abs(a - b) - value) <= tol || Math.abs(a + b - value) <= tol) return true;
    }
  }
  return false;
}

function quoteList(items: readonly string[]): string {
  const shown = items.slice(0, 6).map((item) => `「${item}」`).join(" ");
  return shown + (items.length > 6 ? ` 외 ${items.length - 6}개` : "");
}

export function localDay(date = new Date()): string {
  return localDayStamp(date);
}

export class Verifier {
  private readonly folders: Map<string, string>;
  private readonly wiki: string;
  private readonly raw: string;
  private readonly texts = new Map<string, string>();
  private readonly alnums = new Map<string, string>();
  private readonly numbers = new Map<string, number[]>();

  constructor(private readonly vault: Vault, private readonly today = localDay()) {
    this.folders = typeOfFolder(vault.rules);
    this.wiki = join(vault.root, vault.rules.wiki.dir);
    this.raw = join(vault.root, vault.rules.raw?.dir ?? "raw");
  }

  private rel(path: string): string {
    return relativePath(this.vault, path);
  }

  isPage(path: string): boolean {
    const parts = relative(this.wiki, resolve(path)).split(sep);
    return parts.length === 2 && parts[0] !== ".." && this.folders.has(parts[0]!) && suffixOf(parts[1]!) === ".html";
  }

  private git(...args: string[]): string | undefined {
    const result = spawnSync("git", ["-C", this.vault.root, ...args], { encoding: "utf8" });
    return result.status === 0 ? result.stdout : undefined;
  }

  changedPages(): string[] {
    const dir = this.vault.rules.wiki.dir;
    const diff = this.git("diff", "--name-only", "HEAD", "--", dir) ?? "";
    const fresh = this.git("ls-files", "--others", "--exclude-standard", "--", dir) ?? "";
    const names = [...new Set([...diff.split(/\s+/), ...fresh.split(/\s+/)].filter((name) => name !== ""))];
    return names.map((name) => join(this.vault.root, name)).filter((path) => existsSync(path) && this.isPage(path));
  }

  allPages(): string[] {
    return filesUnder(this.wiki).filter((path) => this.isPage(path));
  }

  private page(path: string) {
    return parsePage(path, readFileSync(path, "utf8"), this.vault.rules.wiki);
  }

  readLines(path: string): Line[] {
    const out: Line[] = [];
    let section = "";
    let skip = false;
    let inArticle = false;
    let table: number | undefined;
    let tables = 0;
    const all = lines(readFileSync(path, "utf8"));
    for (let at = 0; at < all.length; at += 1) {
      const raw = all[at]!;
      const n = at + 1;
      if (raw.includes("<article")) inArticle = true;
      if (!inArticle) continue;
      if (/<(pre|svg)\b/.test(raw)) skip = true;
      if (skip) {
        if (/<\/(pre|svg)>/.test(raw)) skip = false;
        continue;
      }
      if (raw.includes("<table")) {
        tables += 1;
        table = tables;
      }
      const heading = H.exec(raw);
      if (heading !== null && heading[1] === "2") section = strip(heading[2]!);
      const hrefs: string[] = [];
      let linked = false;
      for (const [, href] of raw.matchAll(HREF)) {
        const url = splitUrl(href!);
        if (url.scheme !== "" || url.netloc !== "") {
          linked = true;
          continue;
        }
        if (url.path === "") continue;
        const target = resolve(dirname(path), unquote(url.path));
        const inside = relative(this.vault.root, target);
        if (inside !== ".." && !inside.startsWith(`..${sep}`) && existsSync(target)) {
          hrefs.push(target);
          linked = true;
        }
      }
      out.push({ n, raw, kind: BLOCK.exec(raw)?.[1], section, table, hrefs, linked });
      if (raw.includes("</table>")) table = undefined;
      if (raw.includes("</article>")) break;
    }
    return out;
  }

  private manifest(item: string): string {
    const rules = this.vault.rules.raw;
    const file = join(this.raw, rules?.manifest ?? "manifest.jsonl");
    const key = join(file, item);
    if (!this.texts.has(key)) {
      const text = readText(file) ?? "";
      this.texts.set(key, normalize(lines(text).filter((line) => line.includes(`"item": "${item}"`) || line.includes(`"item":"${item}"`)).join(" ")));
    }
    return key;
  }

  rawFiles(directory: string): string[] {
    try {
      if (!statSync(directory).isDirectory()) return [];
    } catch {
      return [];
    }
    const files = filesUnder(directory).filter((path) => TEXT_EXT.has(suffixOf(basename(path))));
    const stem = (path: string) => basename(path).slice(0, basename(path).length - suffixOf(basename(path)).length);
    const stems = new Set(files.filter((path) => suffixOf(basename(path)) !== ".json").map(stem));
    return files.filter((path) => !(suffixOf(basename(path)) === ".json" && stems.has(stem(path))));
  }

  private filesFor(target: string): string[] {
    try {
      if (statSync(target).isDirectory()) return this.rawFiles(target);
    } catch {
      return [];
    }
    const out = TEXT_EXT.has(suffixOf(basename(target))) ? [target] : [];
    if (this.isPage(target)) {
      for (const item of this.rawItems(this.page(target).meta)) out.push(...this.rawFiles(join(this.raw, item)));
    }
    return out;
  }

  private rawItems(meta: Map<string, string>): string[] {
    return (meta.get(this.vault.rules.wiki.meta.raw) ?? "").split(/\s+/).filter((item) => item !== "");
  }

  private text(file: string): string {
    let value = this.texts.get(file);
    if (value === undefined) {
      let text = new TextDecoder("utf-8", { fatal: false }).decode(readFileSync(file));
      const ext = suffixOf(basename(file));
      if (ext === ".md") text = text.replace(MD_LINK, "$1").replace(LATEX, " ");
      if (ext === ".md" || ext === ".html" || ext === ".htm") text = text.replace(TAG, " ");
      value = normalize(text);
      this.texts.set(file, value);
    }
    return value;
  }

  private nums(file: string): number[] {
    let value = this.numbers.get(file);
    if (value === undefined) {
      const set = new Set<number>();
      for (const match of this.text(file).matchAll(NUM)) {
        const x = Number(match[0].replaceAll(",", ""));
        set.add(x).add(x * 100).add(x / 100);
      }
      value = [...set].sort((a, b) => a - b);
      this.numbers.set(file, value);
    }
    return value;
  }

  private hasNumber(files: readonly string[], candidate: string): boolean {
    const num = numericPart(candidate);
    const value = Number(num.replaceAll(",", ""));
    const tol = tolerance(num);
    for (const file of files) {
      if (this.text(file).includes(num)) return true;
      const xs = this.nums(file);
      let low = 0;
      let high = xs.length;
      while (low < high) {
        const mid = (low + high) >> 1;
        if (xs[mid]! < value - tol) low = mid + 1;
        else high = mid;
      }
      if (low < xs.length && xs[low]! <= value + tol) return true;
    }
    return false;
  }

  private hasText(files: readonly string[], quote: string): boolean {
    const parts = normalize(quote).split("...").map(alnum).filter((part) => part.length >= 8);
    for (const file of files) if (!this.alnums.has(file)) this.alnums.set(file, alnum(this.text(file)));
    return parts.every((part) => files.some((file) => this.alnums.get(file)!.includes(part)));
  }

  private where(files: readonly string[]): string {
    const names = files.map((file) => this.rel(file));
    return names[0]! + (names.length > 1 ? ` 외 ${names.length - 1}` : "");
  }

  private sorted(files: Iterable<string>): string[] {
    return [...new Set(files)].sort((a, b) => comparePaths(a, b));
  }

  layerRules(pages: readonly string[]): Finding[] {
    const want = new Set(pages.map((page) => this.rel(page)));
    return checkVault(this.vault, { git: false }).filter((problem) => want.has(problem.path))
      .map((problem) => ({ path: problem.path, line: problem.line, layer: "규칙", level: "error", msg: problem.msg }));
  }

  private kindOf(path: string): string {
    return this.folders.get(basename(dirname(path)))!;
  }

  private tableContext(all: readonly Line[], line: Line): string[] {
    const out = all.filter((other) => other.table === line.table).flatMap((other) => other.hrefs);
    const first = all.findIndex((other) => other.table === line.table);
    if (first > 0) out.push(...all[first - 1]!.hrefs);
    return out;
  }

  layerStructure(path: string, all: readonly Line[]): Finding[] {
    const rules = this.vault.rules.wiki;
    const rel = this.rel(path);
    const kind = this.kindOf(path);
    const parsed = this.page(path);
    const text = readFileSync(path, "utf8");
    const out: Finding[] = [];
    const warn = (line: number, msg: string) => out.push({ path: rel, line, layer: "짜임", level: "warn", msg });
    const title = parsed.title;
    const h1 = H.exec(text);
    if (h1 !== null && normalize(strip(h1[2]!)) !== normalize(title)) {
      warn(all.find((line) => line.raw.includes("<h1"))?.n ?? 0, `h1 과 title 이 다르다: 「${strip(h1[2]!)}」 / 「${title}」`);
    }
    if (!rules.structure.titleColonTypes.includes(kind) && /[:：]|\s[—–]\s|\s-\s/.test(title)) {
      warn(0, `제목에 콜론·대시로 설명을 붙였다: 「${title}」. 설명은 description 에 쓴다`);
    }
    const h2s = new Set(all.map((line) => line.section));
    for (const name of rules.structure.sections[kind] ?? rules.structure.sections["*"] ?? []) {
      if (!h2s.has(name)) warn(0, `「${name}」 절이 없다`);
    }
    if (kind === rules.sourceType) {
      const raws = this.rawItems(parsed.meta).map((item) => join(this.raw, item));
      const linked = all.some((line) => line.hrefs.some((href) => raws.some((raw) => href === raw || href.startsWith(`${raw}${sep}`))));
      if (!linked) warn(0, `머리 문단에 원본 추출본 링크가 없다(../../${this.vault.rules.raw?.dir ?? "raw"}/<${rules.meta.raw}>/...)`);
    } else {
      for (const line of all) {
        if (line.kind === undefined || !NUMBER_LINE_KINDS.has(line.kind) || line.section === rules.structure.linkSection || line.linked) continue;
        const nums = candidates(line.raw);
        if (nums.length > 0 && !(line.table !== undefined && this.tableContext(all, line).length > 0)) warn(line.n, `근거 링크 없는 수치 줄: ${quoteList(nums)}`);
      }
    }
    return out.concat(this.updatedCheck(path, rel, parsed.meta));
  }

  private updatedCheck(path: string, rel: string, meta: Map<string, string>): Finding[] {
    const name = this.vault.rules.wiki.meta.updated;
    const updated = meta.get(name) ?? "";
    const warn = (msg: string): Finding[] => [{ path: rel, line: 0, layer: "짜임", level: "warn", msg }];
    if (updated > this.today) return warn(`${name} ${updated} 가 오늘(${this.today})보다 늦다`);
    const old = this.git("show", `HEAD:${rel}`);
    if (old === undefined || old === readFileSync(path, "utf8")) return [];
    const match = new RegExp(`<meta name="${name.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}" content="([^"]*)"`).exec(old);
    if (match !== null && match[1] === updated && updated !== this.today) return warn(`고쳤는데 ${name} 가 ${updated} 그대로다(오늘 ${this.today})`);
    return [];
  }

  layerEvidence(path: string, all: readonly Line[]): Finding[] {
    const rules = this.vault.rules.wiki;
    const rel = this.rel(path);
    const kind = this.kindOf(path);
    const own: string[] = [];
    if (kind === rules.sourceType) {
      for (const item of this.rawItems(this.page(path).meta)) own.push(...this.rawFiles(join(this.raw, item)), this.manifest(item));
    }
    const everything = this.sorted([...all.flatMap((line) => line.hrefs.flatMap((href) => this.filesFor(href))), ...own]);
    const out: Finding[] = [];
    for (const line of all) {
      if (line.section === rules.structure.linkSection || (line.kind !== undefined && HEADING_KINDS.has(line.kind))) continue;
      const urls = [...line.raw.matchAll(HREF)].map((match) => match[1]).join(" ");
      const nums = candidates(line.raw).filter((candidate) => !urls.includes(numericPart(candidate)));
      const quotes = [...line.raw.matchAll(QUOTE)].map((match) => strip(match[1]!));
      const dates = kind === rules.sourceType ? [...strip(line.raw.replace(DROP, " ")).matchAll(ISO_DATE)].map((match) => match[0]) : [];
      if (nums.length === 0 && quotes.length === 0 && dates.length === 0) continue;
      const targets = line.hrefs.length > 0 ? line.hrefs : line.table !== undefined ? this.tableContext(all, line) : [];
      const chosen = this.sorted([...targets.flatMap((target) => this.filesFor(target)), ...own]);
      const files = chosen.length > 0 ? chosen : everything;
      if (files.length === 0) continue;
      const missing = nums.filter((candidate) => !this.hasNumber(files, candidate) && !(line.kind !== "tr" && derived(line.raw, candidate)));
      missing.push(...dates.filter((date) => !files.some((file) => this.text(file).includes(date))));
      if (missing.length > 0) {
        const near = targets.length > 0 ? "이 줄·표가 링크한" : "쪽이 링크한";
        out.push({ path: rel, line: line.n, layer: "원본", level: "warn", msg: `${near} 근거(${this.where(files)})에 없다: ${quoteList(missing)}` });
      }
      for (const quote of quotes) {
        if (!this.hasText(files, quote)) {
          out.push({ path: rel, line: line.n, layer: "원본", level: "warn", msg: `<q> 인용이 근거(${this.where(files)})에 그대로 없다: 「${[...quote].slice(0, 60).join("")}」` });
        }
      }
    }
    return out;
  }

  findings(pages: readonly string[]): Finding[] {
    const out = this.layerRules(pages);
    for (const page of pages) {
      const all = this.readLines(page);
      out.push(...this.layerStructure(page, all), ...this.layerEvidence(page, all));
    }
    return out;
  }
}

const ORDER: Record<string, number> = { 규칙: 0, 짜임: 1, 원본: 2 };

export function verifyText(vault: Vault, pages: readonly string[], found: readonly Finding[]): string {
  const out: string[] = [];
  for (const page of pages) {
    const rel = relativePath(vault, page);
    const mine = found.filter((finding) => finding.path === rel).sort((a, b) => (ORDER[a.layer]! - ORDER[b.layer]!) || a.line - b.line);
    out.push(mine.length === 0 ? `${rel}  통과` : rel);
    for (const finding of mine) out.push(`  ${String(finding.line).padStart(4)}  ${finding.level.padEnd(5)} ${finding.layer}  ${finding.msg}`);
  }
  const errors = found.filter((finding) => finding.level === "error").length;
  const warns = found.filter((finding) => finding.level === "warn").length;
  out.push(`쪽 ${pages.length}개 · error ${errors} · warn ${warns}`);
  return out.join("\n");
}
