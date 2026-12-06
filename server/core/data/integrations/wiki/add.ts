import { createHash } from "node:crypto";
import {
  appendFileSync, copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, renameSync, rmSync, statSync, writeFileSync,
} from "node:fs";
import { basename, dirname, join, posix, relative, resolve, sep } from "node:path";
import { spawn } from "node:child_process";
import { WtError } from "../../../../../shared/protocol/cli-errors.ts";
import { expandTilde } from "../../home-path.ts";
import { userToolPath } from "../../process-runner.ts";
import { imageSize } from "../core/image.ts";
import { runTool } from "./python.ts";
import { filesUnder, relativePath, suffixOf, type Vault } from "./vault.ts";
import { localDayStamp } from "../../../../../shared/time-text.ts";
import type { WikiAddResult } from "../../../../../tools/src/app/gateway/wiki.ts";

const SOFFICE = process.env.SOGUEM_SOFFICE ?? "/Applications/LibreOffice.app/Contents/MacOS/soffice";

const AUDIO = new Set([".mp3", ".m4a", ".wav", ".aac", ".flac", ".ogg", ".opus", ".aiff", ".aif", ".caf"]);
const VIDEO = new Set([".mp4", ".mov", ".m4v", ".avi", ".mkv", ".webm"]);
const IMAGES = new Set([".png", ".jpg", ".jpeg", ".webp", ".gif", ".heic", ".tif", ".tiff", ".bmp"]);
const SLIDES = new Set([".pptx", ".ppt", ".odp"]);
const OFFICE_HTML = new Set([".xlsx", ".xls", ".ods", ".doc", ".odt", ".rtf"]);
export const TEXT = new Set([".md", ".txt", ".csv", ".tsv", ".json", ".jsonl", ".html", ".htm", ".xml", ".yaml", ".yml",
  ".py", ".ts", ".tsx", ".js", ".kt", ".kts", ".swift", ".java", ".go", ".rs", ".sh", ".sql", ".toml"]);
const REFUSE: Readonly<Record<string, string>> = {
  ".hwp": "HWP 는 변환 수단이 없다", ".hwpx": "HWPX 는 변환 수단이 없다",
  ".key": "Keynote 는 PDF 로 내보낸 뒤 넣는다", ".zip": "압축은 풀어서 하나씩 넣는다",
};
const KOREAN_FONT_HINTS = ["AppleSDGothic", "Nanum", "Noto", "Malgun", "Pretendard", "CJK", "Gothic", "Myeongjo", "Batang", "Gulim", "Dotum"];
const HANGUL = /[가-힣]/;
const GITHUB_REPO = /^\/([A-Za-z0-9-]+)\/([A-Za-z0-9._-]+?)(?:\.git)?(?:\/tree\/(.+?))?\/?$/;
const SAFE_NAME = /^[A-Za-z0-9_][A-Za-z0-9._-]*$/;
const LINK_SPOT = String.raw`(\]\(<)([^<>\n]+)|(\]\()([^\s()<>]+)|(\b(?:src|href)\s*=\s*["'])([^"'\n]+)`;
const SLUG = /^[a-z0-9]+(?:-[a-z0-9]+)*$/;

export class IngestError extends WtError {}

export type AddResult = WikiAddResult;

export interface AddOptions {
  slug?: string;
  origin?: string;
  ocr?: boolean;
  rename?: Record<string, string>;
  today?: Date;
  signal?: AbortSignal;
}

export function slugify(text: string): string {
  return text.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "").replace(/-{2,}/g, "-");
}

function githubRepo(url: string): [string, string, string | undefined] | undefined {
  let parsed: URL;
  try {
    parsed = new URL(url);
  } catch {
    return undefined;
  }
  if (!["github.com", "www.github.com"].includes(parsed.hostname.toLowerCase())) return undefined;
  const match = GITHUB_REPO.exec(parsed.pathname);
  return match === null ? undefined : [match[1]!, match[2]!, match[3]];
}

export function urlStem(url: string): string {
  const repo = githubRepo(url);
  if (repo !== undefined) return repo[1];
  let path = "";
  try {
    path = new URL(url).pathname;
  } catch {
    path = url;
  }
  const last = path.split("/").at(-1) ?? "";
  const dot = last.lastIndexOf(".");
  return dot < 0 ? last : last.slice(0, dot);
}

function day(date: Date): { compact: string; iso: string } {
  const iso = localDayStamp(date);
  return { compact: iso.replaceAll("-", ""), iso };
}

function pythonJson(record: Record<string, string | number>): string {
  return `{${Object.entries(record).map(([key, value]) => `${JSON.stringify(key)}: ${JSON.stringify(value)}`).join(", ")}}`;
}

function sha256(path: string): string {
  return createHash("sha256").update(readFileSync(path)).digest("hex");
}

async function run(command: string[], capture = false, signal?: AbortSignal, cwd?: string): Promise<string> {
  const [name, ...args] = command;
  const env = { ...process.env, PATH: userToolPath(process.env.PATH) };
  const result = await new Promise<{ status: number | null; stdout: string; stderr: string; error?: unknown }>((resolve) => {
    let stdout = "";
    let stderr = "";
    const child = spawn(name!, args, { env, stdio: ["ignore", "pipe", "pipe"], ...(cwd !== undefined ? { cwd } : {}), ...(signal !== undefined ? { signal } : {}) });
    child.stdout.setEncoding("utf8").on("data", (chunk: string) => { stdout += chunk; });
    child.stderr.setEncoding("utf8").on("data", (chunk: string) => { stderr += chunk; });
    child.on("error", (error) => resolve({ status: null, stdout, stderr, error }));
    child.on("close", (code) => resolve({ status: code, stdout, stderr }));
  });
  if (result.status !== 0) {
    const tail = (result.stderr || result.stdout || String(result.error ?? "")).trim().split("\n").slice(-5).join("\n  ");
    throw new IngestError(`${basename(name!)} 실패 (exit ${result.status ?? "?"}):\n  ${tail}`);
  }
  return capture ? result.stdout : "";
}

function read(path: string): string {
  return existsSync(path) ? readFileSync(path, "utf8") : "";
}

function relink(text: string, at: string, rename: Readonly<Record<string, string>>, known: ReadonlySet<string>, renamed: (name: string) => string): string {
  const inside = (path: string) => {
    let p = posix.normalize(posix.join(at, path)).replace(/\/+$/, "");
    if (p.startsWith("/") || p === ".." || p.startsWith("../")) return false;
    for (; p !== "." && p !== ""; p = posix.dirname(p)) if (known.has(p)) return true;
    return false;
  };
  const target = (ref: string) => {
    const cut = ref.search(/[#?]/);
    const path = cut < 0 ? ref : ref.slice(0, cut);
    return path !== "" && inside(path) ? path.split("/").map(renamed).join("/") + ref.slice(path.length) : ref;
  };
  const stems = Object.keys(rename).sort((a, b) => b.length - a.length).map((stem) => stem.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
  const folder = stems.length > 0 ? String.raw`|(?<![\p{L}\p{N}._-])(${stems.join("|")})(_imgs|_media)/` : "";
  return text.replace(new RegExp(LINK_SPOT + folder, "gu"), (match: string, ...groups: (string | undefined)[]) => {
    const [mdAngle, mdAngleRef, md, mdRef, attr, attrRef, stem, tail] = groups;
    if (mdAngleRef !== undefined) return mdAngle + target(mdAngleRef);
    if (mdRef !== undefined) return md + target(mdRef);
    if (attrRef !== undefined) return attr + target(attrRef);
    if (stem !== undefined) return `${rename[stem]}${tail}/`;
    return match;
  });
}

export class Ingest {
  private readonly raw: string;
  private readonly rules: NonNullable<Vault["rules"]["raw"]>;
  private signal: AbortSignal | undefined;

  constructor(private readonly vault: Vault) {
    if (vault.rules.raw === undefined) throw new WtError("vault.json 에 raw 규칙이 없어 원본을 넣을 수 없습니다.", { hint: "vault.json 에 raw 를 적으세요." });
    this.rules = vault.rules.raw;
    this.raw = join(vault.root, this.rules.dir);
  }

  private ruleArgs(): string[] {
    return [
      "--image-max-edge", String(this.rules.imageMaxEdge), "--image-max-bytes", String(this.rules.imageMaxBytes),
      "--file-max-bytes", String(this.rules.fileMaxBytes), "--image-ext", this.rules.imageExtensions.join(","),
    ];
  }

  async add(source: string, options: AddOptions = {}): Promise<AddResult> {
    this.signal = options.signal;
    const isUrl = /^https?:\/\//i.test(source);
    const src = isUrl ? undefined : resolve(expandTilde(source));
    let srcStat: { size: number; isDirectory(): boolean } | undefined;
    if (src !== undefined) {
      try {
        srcStat = statSync(src);
      } catch {
        throw new IngestError(`파일이 없다: ${source}`);
      }
    }
    if (options.rename !== undefined && (srcStat === undefined || !srcStat.isDirectory())) throw new IngestError("--rename 은 디렉터리를 넣을 때만 쓴다");

    const base = options.slug ?? slugify(isUrl ? urlStem(source) : basename(src!).slice(0, basename(src!).length - suffixOf(basename(src!)).length));
    if (!base || !SLUG.test(base)) throw new IngestError("파일 이름에서 영문 slug 를 만들 수 없다 — --slug 로 준다(영문 소문자·숫자·하이픈)");
    const today = day(options.today ?? new Date());
    const item = `${today.compact}-${base}`;
    const dest = join(this.raw, item);
    if (existsSync(dest)) throw new IngestError(`${this.rules.dir}/${item} 가 이미 있다. 원본은 고치지 않으니 다른 --slug 로 넣는다`);

    const ingest = join(this.vault.root, ".cache", "ingest");
    const stage = join(ingest, item);
    rmSync(stage, { recursive: true, force: true });
    mkdirSync(stage, { recursive: true });
    const notes: string[] = [];
    try {
      let kind: string;
      let via: string;
      let digest: string;
      let size: number;
      if (isUrl) {
        const got = JSON.parse(await runTool("ingest_helper", [...this.ruleArgs(), "url", source, "--stage", stage, "--base", base], { signal: this.signal })) as {
          kind: string; via: string; digest: string; size: number; fetched: string | null; notes: string[];
        };
        ({ kind, via, digest, size } = got);
        notes.push(...got.notes);
        if (got.fetched !== null) [kind, via] = await this.convert(got.fetched, base, stage, notes, options.ocr === true);
      } else if (srcStat!.isDirectory()) {
        [digest, size] = this.directoryDigest(src!);
        [kind, via] = this.copyDirectory(src!, stage, options.rename ?? {});
      } else {
        digest = sha256(src!);
        size = srcStat!.size;
        [kind, via] = await this.convert(src!, base, stage, notes, options.ocr === true);
      }
      if (this.needsFit(stage)) {
        notes.push(...(JSON.parse(await runTool("ingest_helper", [...this.ruleArgs(), "fit", stage], { signal: this.signal })) as { notes: string[] }).notes);
      }
      const problems = this.checkStage(stage);
      if (problems.length > 0) throw new IngestError(`변환 결과가 raw 규칙을 어긴다:\n  ${problems.join("\n  ")}`);
      const record: Record<string, string | number> = {
        item, added: today.iso, origin: options.origin ?? (isUrl ? source : src!), kind, via, original_sha256: digest, original_bytes: size,
      };
      if (this.signal?.aborted === true) throw new IngestError("끊겨서 넣지 않았다");
      mkdirSync(this.raw, { recursive: true });
      renameSync(stage, dest);
      appendFileSync(join(this.raw, this.rules.manifest), `${pythonJson(record)}\n`);
      return { item, files: filesUnder(dest).map((file) => relativePath(this.vault, file)).sort(), record, notes };
    } finally {
      let names: string[] = [];
      try {
        names = readdirSync(ingest);
      } catch {
        names = [];
      }
      for (const name of names) if (name.startsWith(item)) rmSync(join(ingest, name), { recursive: true, force: true });
    }
  }

  private async convert(src: string, base: string, stage: string, notes: string[], ocr: boolean): Promise<[string, string]> {
    const ext = suffixOf(basename(src)).toLowerCase();
    if (ext in REFUSE) throw new IngestError(REFUSE[ext]!);
    if (ext === ".pdf") {
      await this.docExtract(src, base, stage);
      return ["pdf", "doc-extract"];
    }
    let input = src;
    if (SLIDES.has(ext) || OFFICE_HTML.has(ext)) {
      const named = join(dirname(stage), `${basename(stage)}-src`, `${base}${ext}`);
      mkdirSync(dirname(named), { recursive: true });
      copyFileSync(src, named);
      input = named;
    }
    if (SLIDES.has(ext)) {
      const pdf = await this.sofficePdf(input, join(dirname(stage), `${basename(stage)}-pdf`), stage);
      await this.checkKoreanRendered(pdf);
      await this.docExtract(pdf, base, stage);
      return ["pptx", "doc-extract"];
    }
    if (ext === ".docx") {
      await run(["pandoc", "-f", "docx", "-t", "html", "--wrap=none", `--extract-media=${base}_media`, "-o", `${base}.html`, resolve(input)], false, this.signal, stage);
      return ["docx", "pandoc"];
    }
    if (OFFICE_HTML.has(ext)) {
      await run([SOFFICE, ...this.profileArgs(stage), "--headless", "--convert-to", "html", "--outdir", stage, input], false, this.signal);
      return [[".xlsx", ".xls", ".ods"].includes(ext) ? "xlsx" : "docx", "libreoffice"];
    }
    if (AUDIO.has(ext) || VIDEO.has(ext)) {
      await runTool("transcribe", [src, "--out-dir", stage, "--name", base], { signal: this.signal });
      for (const name of readdirSync(stage)) if (name.endsWith("-전사.md")) renameSync(join(stage, name), join(stage, `${base}-transcript.md`));
      const missing = /^transcript_missing_seconds:\s*(\d+)/m.exec(read(join(stage, `${base}-transcript.md`)));
      if (missing !== null && Number(missing[1]) > 0) notes.push(`전사가 ${missing[1]}초를 채우지 못했다 — 그 구간이 실제로 무음인지 확인한다`);
      return [VIDEO.has(ext) ? "video" : "audio", "transcribe"];
    }
    if (IMAGES.has(ext)) {
      if (ocr) await this.docExtract(src, base, stage);
      await runTool("ingest_helper", [...this.ruleArgs(), "resize", src, join(stage, `${base}.webp`)], { signal: this.signal });
      return ["image", "resize"];
    }
    if (TEXT.has(ext)) {
      if (statSync(src).size > this.rules.fileMaxBytes) throw new IngestError(`${basename(src)} 가 ${this.rules.fileMaxBytes.toLocaleString("en-US")}바이트를 넘는다 — 나눠서 넣는다`);
      copyFileSync(src, join(stage, `${base}${ext}`));
      return ["text", "copy"];
    }
    throw new IngestError(`${ext} 를 어떻게 바꿀지 정하지 않았다 — vault 의 원본 규칙 표에 먼저 더한다`);
  }

  private async docExtract(src: string, base: string, stage: string): Promise<void> {
    await runTool("doc_extract", [src, "--out-dir", stage, "--name", base], { signal: this.signal });
    if (HANGUL.test(basename(src)) && !HANGUL.test(read(join(stage, `${base}.md`)))) throw new IngestError("파일 이름은 한글인데 추출본에 한글이 없다 — 폰트가 빠졌을 수 있다");
  }

  private profileArgs(stage: string): string[] {
    const profile = join(dirname(dirname(stage)), "lo-profile");
    const fonts = join(profile, "user", "fonts");
    const font = join(fonts, "AppleSDGothicNeo.ttc");
    if (!existsSync(font) || statSync(font).size === 0) {
      mkdirSync(fonts, { recursive: true });
      writeFileSync(font, readFileSync("/System/Library/Fonts/AppleSDGothicNeo.ttc"));
    }
    return [`-env:UserInstallation=file://${resolve(profile)}`];
  }

  private async sofficePdf(src: string, outdir: string, stage: string): Promise<string> {
    mkdirSync(outdir, { recursive: true });
    await run([SOFFICE, ...this.profileArgs(stage), "--headless", "--convert-to", "pdf", "--outdir", outdir, src], false, this.signal);
    const name = basename(src);
    const pdf = join(outdir, `${name.slice(0, name.length - suffixOf(name).length)}.pdf`);
    if (!existsSync(pdf)) throw new IngestError("LibreOffice 가 PDF 를 만들지 못했다");
    return pdf;
  }

  private async checkKoreanRendered(pdf: string): Promise<void> {
    const text = await run(["pdftotext", "-l", "5", pdf, "-"], true, this.signal);
    const fonts = await run(["pdffonts", pdf], true, this.signal);
    if (HANGUL.test(text) && !KOREAN_FONT_HINTS.some((hint) => fonts.includes(hint))) throw new IngestError("PDF 에 한글 폰트가 박히지 않았다 — 한글이 빈칸으로 그려졌다");
  }

  private directoryFiles(src: string): string[] {
    const ignore = new Set(this.rules.ignore);
    return filesUnder(src).filter((file) => !ignore.has(basename(file)));
  }

  private directoryDigest(src: string): [string, number] {
    const files = this.directoryFiles(src);
    const rows = files.map((file) => [`./${relative(src, file).split(sep).join("/")}`, sha256(file)] as const)
      .sort(([a], [b]) => Buffer.compare(Buffer.from(a), Buffer.from(b)));
    const text = rows.map(([rel, sha]) => `${sha}  ${rel}\n`).join("");
    return [createHash("sha256").update(text, "utf8").digest("hex"), files.reduce((sum, file) => sum + statSync(file).size, 0)];
  }

  private copyDirectory(src: string, stage: string, rename: Readonly<Record<string, string>>): [string, string] {
    const files = this.directoryFiles(src);
    const images = new Set(this.rules.imageExtensions);
    const other = [...new Set(files.map((file) => suffixOf(basename(file)).toLowerCase() || basename(file)))]
      .filter((ext) => !TEXT.has(ext) && !images.has(ext)).sort();
    if (other.length > 0) throw new IngestError(`디렉터리에는 글과 그림만 둔다 — ${other.join(", ")} 는 파일 하나씩 soguem wiki add 로 바꿔 넣는다`);
    const renamed = (name: string) => {
      const match = /^(.+?)(_imgs|_media|\.[A-Za-z0-9]+)?$/.exec(name);
      return match !== null && Object.hasOwn(rename, match[1]!) ? rename[match[1]!]! + (match[2] ?? "") : name;
    };
    const parts = (file: string) => relative(src, file).split(sep);
    const dest = new Map(files.map((file) => [file, parts(file).map(renamed)]));
    const unsafe = [...new Set([...dest.values()].filter((names) => !names.every((name) => SAFE_NAME.test(name))).map((names) => names.join("/")))].sort();
    if (unsafe.length > 0) {
      const more = unsafe.length > 20 ? `\n  … 외 ${unsafe.length - 20}개` : "";
      throw new IngestError(`영문이 아닌 이름이 남았다(영문·숫자·「_」로 시작하고 영문·숫자·「._-」만 쓴다) — --rename 으로 줄기를 바꾼다:\n  ${unsafe.slice(0, 20).join("\n  ")}${more}`);
    }
    const known = new Set<string>();
    for (const file of files) {
      const olds = parts(file);
      olds.forEach((_, at) => known.add(olds.slice(0, at + 1).join("/")));
    }
    for (const [file, names] of dest) {
      const out = join(stage, ...names);
      mkdirSync(dirname(out), { recursive: true });
      if (Object.keys(rename).length > 0 && TEXT.has(suffixOf(basename(file)).toLowerCase())) {
        const text = readFileSync(file, "utf8");
        const now = relink(text, parts(file).slice(0, -1).join("/"), rename, known, renamed);
        if (now !== text) {
          writeFileSync(out, now, "utf8");
          continue;
        }
      }
      copyFileSync(file, out);
    }
    return ["folder", "copy"];
  }

  private needsFit(stage: string): boolean {
    return filesUnder(stage).some((file) => {
      if (!this.rules.imageExtensions.includes(suffixOf(basename(file)).toLowerCase())) return false;
      if (statSync(file).size > this.rules.imageMaxBytes) return true;
      const size = imageSize(new Uint8Array(readFileSync(file)));
      return size === undefined || Math.max(size.width, size.height) > this.rules.imageMaxEdge;
    });
  }

  private checkStage(stage: string): string[] {
    const out: string[] = [];
    const forbidden = new Set(this.rules.forbiddenExtensions);
    const images = new Set(this.rules.imageExtensions);
    const files = filesUnder(stage);
    for (const file of files) {
      const ext = suffixOf(basename(file)).toLowerCase();
      const size = statSync(file).size;
      if (forbidden.has(ext)) out.push(`${basename(file)}: ${ext} 는 raw/ 에 둘 수 없다`);
      else if (images.has(ext)) {
        if (size > this.rules.imageMaxBytes) out.push(`${basename(file)}: 이미지 ${size.toLocaleString("en-US")}바이트`);
      } else if (size > this.rules.fileMaxBytes) out.push(`${basename(file)}: ${size.toLocaleString("en-US")}바이트`);
    }
    if (files.length === 0) out.push("변환 결과가 비었다");
    return out;
  }
}
