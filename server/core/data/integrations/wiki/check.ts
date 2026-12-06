import { existsSync, openSync, readSync, closeSync, readdirSync, statSync } from "node:fs";
import { basename, dirname, join, relative, resolve, sep } from "node:path";
import { spawnSync } from "node:child_process";
import { IMAGE_HEAD_BYTES, imageSize } from "../core/image.ts";
import { splitUrl, unquote } from "./html.ts";
import { indexPath, renderIndex } from "./index-page.ts";
import { cssClasses, parsePage, type Page } from "./page.ts";
import { filesUnder, readText, relativePath, suffixOf, typeOfFolder, type Vault } from "./vault.ts";
import { errorMessage } from "../../../../../shared/strings.ts";
import { VAULT_RULES_FILE } from "../../../../../shared/wiki/vault-rules.ts";

export interface Problem {
  path: string;
  line: number;
  msg: string;
}

export function problemText(problem: Problem): string {
  return problem.line > 0 ? `${problem.path}:${problem.line}: ${problem.msg}` : `${problem.path}: ${problem.msg}`;
}

const DATE = /^\d{4}-\d{2}-\d{2}$/;

export function isDate(value: unknown): boolean {
  if (typeof value !== "string" || !DATE.test(value)) return false;
  const [year, month, day] = value.split("-").map(Number) as [number, number, number];
  const date = new Date(Date.UTC(year, month - 1, day));
  return date.getUTCFullYear() === year && date.getUTCMonth() === month - 1 && date.getUTCDate() === day;
}

function grouped(value: number): string {
  return value.toLocaleString("en-US");
}

function pyList(values: Iterable<string>): string {
  return `[${[...values].sort().map((value) => `'${value}'`).join(", ")}]`;
}

export function checkVault(vault: Vault, options: { git?: boolean } = {}): Problem[] {
  const items = manifestItems(vault);
  let problems = checkRaw(vault, items);
  if (options.git !== false) problems = problems.concat(checkRawImmutable(vault));
  return problems.concat(checkWiki(vault, new Set(items.keys())));
}

export function manifestItems(vault: Vault): Map<string, number> {
  const out = new Map<string, number>();
  const raw = vault.rules.raw;
  if (raw === undefined) return out;
  const text = readText(join(vault.root, raw.dir, raw.manifest));
  if (text === undefined) return out;
  lines(text).forEach((line, at) => {
    let record: unknown;
    try {
      record = JSON.parse(line);
    } catch {
      return;
    }
    if (record === null || typeof record !== "object" || Array.isArray(record)) return;
    const item = (record as Record<string, unknown>).item;
    const key = item === undefined ? "" : String(item);
    if (!out.has(key)) out.set(key, at + 1);
  });
  return out;
}

function lines(text: string): string[] {
  const out = text.split(/\r?\n/);
  if (out.at(-1) === "") out.pop();
  return out;
}

function imageEdge(path: string): number | null | undefined {
  let fd: number;
  try {
    fd = openSync(path, "r");
  } catch {
    return undefined;
  }
  try {
    const head = new Uint8Array(IMAGE_HEAD_BYTES);
    const read = readSync(fd, head, 0, head.length, 0);
    const size = imageSize(head.subarray(0, read));
    return size === undefined ? null : Math.max(size.width, size.height);
  } finally {
    closeSync(fd);
  }
}

export function checkRaw(vault: Vault, items: ReadonlyMap<string, number>): Problem[] {
  const rules = vault.rules.raw;
  if (rules === undefined) return [];
  const raw = join(vault.root, rules.dir);
  if (!existsSync(raw)) return [];
  const out: Problem[] = [];
  const rel = (path: string) => relativePath(vault, path);
  const ignore = new Set(rules.ignore);
  const forbidden = new Set(rules.forbiddenExtensions);
  const images = new Set(rules.imageExtensions);
  const item = new RegExp(rules.item);

  const manifest = join(raw, rules.manifest);
  const seen = new Set<string>();
  const text = readText(manifest);
  if (text !== undefined) lines(text).forEach((line, at) => out.push(...manifestLine(rel(manifest), at + 1, line, raw, seen, vault)));

  let names: string[] = [];
  try {
    names = readdirSync(raw).sort();
  } catch {
    names = [];
  }
  for (const name of names) {
    if (name === rules.manifest || name === ".gitkeep" || ignore.has(name)) continue;
    const entry = join(raw, name);
    let isDirectory: boolean;
    try {
      isDirectory = statSync(entry).isDirectory();
    } catch {
      continue;
    }
    if (!isDirectory) {
      out.push({ path: rel(entry), line: 0, msg: "raw/ 바로 아래에는 원본 디렉터리만 둔다" });
      continue;
    }
    if (!item.test(name)) out.push({ path: rel(entry), line: 0, msg: "원본 디렉터리 이름은 YYYYMMDD-slug(영문 소문자·숫자·하이픈)" });
    if (!items.has(name)) out.push({ path: rel(entry), line: 0, msg: "manifest.jsonl 에 이 원본의 줄이 없다" });
  }

  for (const file of filesUnder(raw)) {
    const name = basename(file);
    if (ignore.has(name)) continue;
    if ((name === rules.manifest || name === ".gitkeep") && dirname(file) === raw) continue;
    let size: number;
    try {
      size = statSync(file).size;
    } catch {
      continue;
    }
    const ext = suffixOf(name).toLowerCase();
    if (forbidden.has(ext)) {
      out.push({ path: rel(file), line: 0, msg: `${ext} 는 raw/ 에 둘 수 없다 — 추출·전사·변환한 결과만 둔다` });
    } else if (images.has(ext)) {
      const edge = imageEdge(file);
      if (edge === undefined) continue;
      if (size > rules.imageMaxBytes) out.push({ path: rel(file), line: 0, msg: `이미지 ${grouped(size)}바이트 > 상한 ${grouped(rules.imageMaxBytes)}` });
      if (edge === null) out.push({ path: rel(file), line: 0, msg: "이미지를 열 수 없다" });
      else if (edge > rules.imageMaxEdge) out.push({ path: rel(file), line: 0, msg: `이미지 긴 변 ${edge}px > ${rules.imageMaxEdge}px` });
    } else if (size > rules.fileMaxBytes) {
      out.push({ path: rel(file), line: 0, msg: `파일 ${grouped(size)}바이트 > 상한 ${grouped(rules.fileMaxBytes)}` });
    }
  }
  return out;
}

function manifestLine(path: string, n: number, line: string, raw: string, seen: Set<string>, vault: Vault): Problem[] {
  const rules = vault.rules.raw!;
  let record: unknown;
  try {
    record = JSON.parse(line);
  } catch (error) {
    return [{ path, line: n, msg: `JSON 이 아니다: ${errorMessage(error)}` }];
  }
  if (record === null || typeof record !== "object" || Array.isArray(record)) return [{ path, line: n, msg: "한 줄은 JSON 객체 하나다" }];
  const rec = record as Record<string, unknown>;
  const out: Problem[] = rules.manifestFields.filter((key) => !(key in rec)).map((key) => ({ path, line: n, msg: `${key} 가 없다` }));
  const item = typeof rec.item === "string" ? rec.item : rec.item === undefined ? "" : String(rec.item);
  if (seen.has(item)) out.push({ path, line: n, msg: `item ${item} 이 두 번 나온다` });
  seen.add(item);
  if (item !== "") {
    let isDirectory = false;
    try {
      isDirectory = statSync(join(raw, item)).isDirectory();
    } catch {
      isDirectory = false;
    }
    if (!isDirectory) out.push({ path, line: n, msg: `raw/${item} 디렉터리가 없다` });
  }
  if ("kind" in rec && !rules.kinds.includes(rec.kind as string)) out.push({ path, line: n, msg: `kind 는 ${pyList(rules.kinds)} 중 하나` });
  if ("via" in rec && !rules.vias.includes(rec.via as string)) out.push({ path, line: n, msg: `via 는 ${pyList(rules.vias)} 중 하나` });
  if ("added" in rec && !isDate(rec.added)) out.push({ path, line: n, msg: "added 는 YYYY-MM-DD" });
  const sha = rec.original_sha256;
  if ("original_sha256" in rec && !(typeof sha === "string" && sha.length === 64)) out.push({ path, line: n, msg: "original_sha256 은 16진수 64글자" });
  return out;
}

function git(root: string, ...args: string[]): string {
  const result = spawnSync("git", ["-C", root, ...args], { encoding: "utf8" });
  return result.status === 0 ? result.stdout : "";
}

export function checkRawImmutable(vault: Vault): Problem[] {
  const rules = vault.rules.raw;
  if (rules === undefined) return [];
  if (git(vault.root, "rev-parse", "--verify", "-q", "HEAD").trim() === "") return [];
  const manifest = `${rules.dir}/${rules.manifest}`;
  const out: Problem[] = [];
  for (const line of git(vault.root, "diff", "HEAD", "--name-status", "--no-renames", "--", `${rules.dir}/`).split("\n")) {
    const [status, path] = line.split("\t");
    if (path === undefined || path === manifest) continue;
    if (status === "M" || status === "D" || status === "T") {
      out.push({ path, line: 0, msg: `커밋한 원본을 ${status === "D" ? "지웠다" : "고쳤다"} — 원본은 고치지 않는다, 다시 뽑으면 새 디렉터리로` });
    }
  }
  const diff = git(vault.root, "diff", "HEAD", "-U0", "--", manifest);
  if (diff.split("\n").some((line) => line.startsWith("-") && !line.startsWith("---"))) {
    out.push({ path: manifest, line: 0, msg: "manifest 의 기존 줄을 고치거나 지웠다 — 줄을 더하기만 한다" });
  }
  return out;
}

export function checkWiki(vault: Vault, items: ReadonlySet<string>): Problem[] {
  const rules = vault.rules.wiki;
  const wiki = join(vault.root, rules.dir);
  if (!existsSync(wiki)) return [];
  const out: Problem[] = [];
  const folders = typeOfFolder(vault.rules);
  const slug = new RegExp(rules.slug);
  const ignore = new Set(vault.rules.raw?.ignore ?? [".DS_Store"]);
  const pages: Page[] = [];
  const css = readText(join(wiki, rules.stylesheet));
  const classes = css === undefined ? new Set<string>() : cssClasses(css);

  for (const file of filesUnder(wiki)) {
    const name = basename(file);
    if (ignore.has(name)) continue;
    const parts = relative(wiki, file).split(sep);
    if ((parts.length === 1 && (parts[0] === rules.stylesheet || parts[0] === rules.index)) || name === ".gitkeep") continue;
    if (parts.length !== 2 || !folders.has(parts[0]!)) {
      out.push({ path: relativePath(vault, file), line: 0, msg: `위키 쪽은 ${rules.dir}/<${[...folders.keys()].join("|")}>/<slug>.html 에 둔다` });
      continue;
    }
    if (!slug.test(name)) {
      out.push({ path: relativePath(vault, file), line: 0, msg: "파일 이름은 영문 소문자·숫자·하이픈 slug + .html" });
      continue;
    }
    const text = readText(file);
    if (text === undefined) continue;
    const page = parsePage(file, text, rules);
    pages.push(page);
    out.push(...checkPage(vault, page, folders.get(parts[0]!)!, items), ...checkClasses(vault, page, classes));
  }

  const index = indexPath(vault);
  const text = readText(index);
  const indexName = `${rules.dir}/${rules.index}`;
  if (text !== undefined) {
    const page = parsePage(index, text, rules);
    out.push(...page.violations.map(([line, msg]) => ({ path: indexName, line, msg })), ...checkLinks(vault, page));
    if (text !== renderIndex(pages, rules)) out.push({ path: indexName, line: 0, msg: "쪽 목록과 다르다 — soguem wiki index 로 다시 만든다" });
  } else if (pages.length > 0) {
    out.push({ path: indexName, line: 0, msg: "없다 — soguem wiki index 로 만든다" });
  }
  return out;
}

export function checkPage(vault: Vault, page: Page, folderType: string, items: ReadonlySet<string>): Problem[] {
  const rules = vault.rules.wiki;
  const meta = rules.meta;
  const path = relativePath(vault, page.path);
  const out: Problem[] = page.violations.map(([line, msg]) => ({ path, line, msg }));
  if (!page.lang) out.push({ path, line: 1, msg: `<html lang="${rules.lang}"> 처럼 lang 을 단다` });
  if (page.charset !== "utf-8") out.push({ path, line: 1, msg: '<meta charset="utf-8"> 이 없다' });
  if (page.title === "") out.push({ path, line: 1, msg: "<title> 이 비었다" });
  if (!page.hasArticle) out.push({ path, line: 0, msg: "본문은 <article> 안에 쓴다" });
  for (const name of rules.requiredMeta) {
    if (!page.meta.get(name)) out.push({ path, line: 0, msg: `<meta name="${name}"> 이 없거나 비었다` });
  }
  const type = page.meta.get(meta.type);
  if (type && type !== folderType) out.push({ path, line: 0, msg: `${meta.type}=${type} 인데 ${rules.types[folderType]}/ 에 있다` });
  const created = page.meta.get(meta.created) ?? "";
  const updated = page.meta.get(meta.updated) ?? "";
  for (const [name, value] of [[meta.created, created], [meta.updated, updated]] as const) {
    if (value && !isDate(value)) out.push({ path, line: 0, msg: `${name} 는 YYYY-MM-DD` });
  }
  if (isDate(created) && isDate(updated) && created > updated) out.push({ path, line: 0, msg: `${meta.created} 가 ${meta.updated} 보다 늦다` });
  if (folderType === rules.sourceType) {
    const refs = (page.meta.get(meta.raw) ?? "").split(/\s+/).filter((ref) => ref !== "");
    if (refs.length === 0) out.push({ path, line: 0, msg: `${rules.sourceType} 쪽은 <meta name="${meta.raw}" content="<원본 디렉터리>"> 를 단다` });
    for (const ref of refs) if (!items.has(ref)) out.push({ path, line: 0, msg: `${meta.raw} ${ref} 가 manifest 에 없다` });
  }
  return out.concat(checkLinks(vault, page));
}

function checkClasses(vault: Vault, page: Page, allowed: ReadonlySet<string>): Problem[] {
  const path = relativePath(vault, page.path);
  const sheet = vault.rules.wiki.stylesheet;
  const code = new RegExp(vault.rules.wiki.html.codeClass);
  return page.classes
    .filter(([, tag, name]) => !allowed.has(name) && !(tag === "code" && code.test(name)))
    .map(([line, , name]) => ({ path, line, msg: `class ${name} 은 ${sheet} 에 없다. 모양은 ${sheet} 에 컴포넌트로 더한다` }));
}

function checkLinks(vault: Vault, page: Page): Problem[] {
  const path = relativePath(vault, page.path);
  const rels = new Set(vault.rules.wiki.rels);
  const out: Problem[] = [];
  for (const link of page.links) {
    if (link.tag === "a" && link.rel) {
      const bad = link.rel.split(/\s+/).filter((rel) => rel !== "" && !rels.has(rel));
      if (bad.length > 0) out.push({ path, line: link.line, msg: `rel ${bad.join(" ")} 은 어휘에 없다 (${[...rels].sort().join(", ")})` });
    }
    const url = splitUrl(link.href);
    if (url.scheme !== "" || url.netloc !== "" || url.path === "") continue;
    if (url.path.startsWith("/")) {
      out.push({ path, line: link.line, msg: `절대 경로 ${link.href} 대신 상대 경로를 쓴다` });
      continue;
    }
    const target = resolve(dirname(page.path), unquote(url.path));
    const inside = relative(vault.root, target);
    if (inside === ".." || inside.startsWith(`..${sep}`)) out.push({ path, line: link.line, msg: `${link.href} 가 저장소 밖을 가리킨다` });
    else if (!existsSync(target) && !inAbsentSubVault(vault, target)) out.push({ path, line: link.line, msg: `${link.href} 가 가리키는 파일이 없다` });
  }
  return out;
}

function inAbsentSubVault(vault: Vault, target: string): boolean {
  for (const folder of Object.values(vault.rules.vaults)) {
    const root = resolve(vault.root, folder);
    const inside = relative(root, target);
    if (inside === "" || inside === ".." || inside.startsWith(`..${sep}`)) continue;
    return !existsSync(join(root, VAULT_RULES_FILE));
  }
  return false;
}

