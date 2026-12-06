import { describe, expect, test } from "bun:test";
import { copyFileSync, existsSync, mkdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { spawnSync } from "node:child_process";
import { deflateSync } from "node:zlib";
import { imageSize } from "../core/image.ts";
import { Ingest, slugify, urlStem } from "../wiki/add.ts";
import { checkVault } from "../wiki/check.ts";
import { openVault, type Vault } from "../wiki/vault.ts";
import { runCli } from "../../../../../tools/tests/support/cli.ts";
import { wikiGateway } from "./support/wiki-gateway.ts";
import { tempFolders } from "../../../../tests/support/temp.ts";

wikiGateway();

const DAY = new Date(2026, 9, 26);
const temp = tempFolders();

function vault(): Vault {
  const root = temp("wiki-add-");
  copyFileSync(join(import.meta.dir, "fixtures", "wiki", "vault.json"), join(root, "vault.json"));
  mkdirSync(join(root, "raw"));
  writeFileSync(join(root, "raw", "manifest.jsonl"), "");
  return openVault(root, root);
}

function manifest(v: Vault): Record<string, unknown>[] {
  return readFileSync(join(v.root, "raw", "manifest.jsonl"), "utf8").split("\n").filter(Boolean).map((line) => JSON.parse(line));
}

const CRC = Array.from({ length: 256 }, (_, n) => {
  let c = n;
  for (let k = 0; k < 8; k += 1) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});

function crc32(bytes: Uint8Array): number {
  let c = 0xffffffff;
  for (const byte of bytes) c = CRC[(c ^ byte) & 0xff]! ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

function png(width: number, height: number): Uint8Array {
  const chunk = (type: string, data: Uint8Array) => {
    const out = new Uint8Array(12 + data.length);
    const view = new DataView(out.buffer);
    view.setUint32(0, data.length);
    out.set(Buffer.from(type), 4);
    out.set(data, 8);
    view.setUint32(8 + data.length, crc32(out.subarray(4, 8 + data.length)));
    return out;
  };
  const header = new Uint8Array(13);
  const view = new DataView(header.buffer);
  view.setUint32(0, width);
  view.setUint32(4, height);
  header.set([8, 2, 0, 0, 0], 8);
  const row = new Uint8Array(1 + width * 3).fill(255);
  row[0] = 0;
  const raw = new Uint8Array(row.length * height);
  for (let y = 0; y < height; y += 1) raw.set(row, y * row.length);
  return Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]), chunk("IHDR", header), chunk("IDAT", deflateSync(raw)), chunk("IEND", new Uint8Array())]);
}

const hasUv = spawnSync("/usr/bin/which", ["uv"], { stdio: "ignore" }).status === 0;
const hasPandoc = spawnSync("/usr/bin/which", ["pandoc"], { stdio: "ignore" }).status === 0;

describe("이름", () => {
  test("slug 와 주소의 줄기 — GitHub 레포는 가지가 붙어도 레포 이름", () => {
    expect(slugify("Hybrid Search (2026)")).toBe("hybrid-search-2026");
    expect(urlStem("https://www.sqlite.org/fts5.html")).toBe("fts5");
    expect(urlStem("https://github.com/bab2min/Kiwi")).toBe("Kiwi");
    expect(urlStem("https://github.com/o/r/tree/feature/x")).toBe("r");
    expect(urlStem("https://github.com/o/r/blob/main/README.md")).toBe("README");
  });
});

describe("wiki add", () => {
  test("글은 slug 이름으로 옮기고 장부에 한 줄을 더한다 — 한글 이름은 --slug 가 있어야 한다", async () => {
    const v = vault();
    const src = join(temp("src-"), "메모.md");
    writeFileSync(src, "# 메모\n한글 본문\n");
    await expect(new Ingest(v).add(src, { today: DAY })).rejects.toThrow("--slug");
    const result = await new Ingest(v).add(src, { slug: "memo", today: DAY });
    expect(result.item).toBe("20261026-memo");
    expect(result.files).toEqual(["raw/20261026-memo/memo.md"]);
    const [record] = manifest(v);
    expect([record!.kind, record!.via, record!.original_bytes, record!.origin, record!.added]).toEqual(["text", "copy", statSync(src).size, src, "2026-10-26"]);
    expect(readFileSync(join(v.root, "raw", "manifest.jsonl"), "utf8")).toStartWith('{"item": "20261026-memo", "added": "2026-10-26", ');
    expect(checkVault(v, { git: false })).toEqual([]);
  });

  test("같은 원본을 두 번 넣지 않는다", async () => {
    const v = vault();
    const src = join(temp("src-"), "a.txt");
    writeFileSync(src, "x");
    await new Ingest(v).add(src, { today: DAY });
    await expect(new Ingest(v).add(src, { today: DAY })).rejects.toThrow("이미 있다");
    expect(manifest(v).length).toBe(1);
  });

  test("끊긴 호출(CLI 의 Ctrl-C)은 변환이 끝나도 넣지 않는다", async () => {
    const v = vault();
    const src = join(temp("src-"), "a.txt");
    writeFileSync(src, "x");
    const stop = new AbortController();
    stop.abort();
    await expect(new Ingest(v).add(src, { today: DAY, signal: stop.signal })).rejects.toThrow("끊겨서 넣지 않았다");
    expect(manifest(v)).toEqual([]);
  });

  test("HWP 는 거절하고 아무것도 남기지 않는다", async () => {
    const v = vault();
    const src = join(temp("src-"), "report.hwp");
    writeFileSync(src, "x");
    await expect(new Ingest(v).add(src, { today: DAY })).rejects.toThrow("HWP");
    expect(manifest(v)).toEqual([]);
    expect(spawnSync("ls", [join(v.root, ".cache", "ingest")], { encoding: "utf8" }).stdout.trim()).toBe("");
  });

  test.skipIf(!hasPandoc)("docx 는 pandoc 으로 HTML 이 된다", async () => {
    const v = vault();
    const dir = temp("src-");
    writeFileSync(join(dir, "in.html"), "<h1>지식 저장소</h1><table><tr><td>모델</td><td>64.9</td></tr></table>");
    spawnSync("pandoc", [join(dir, "in.html"), "-o", join(dir, "notes.docx")]);
    const result = await new Ingest(v).add(join(dir, "notes.docx"), { today: DAY });
    const html = readFileSync(join(v.root, "raw", result.item, "notes.html"), "utf8");
    expect(html).toContain("지식 저장소");
    expect(html).toContain("<table");
    expect(manifest(v)[0]!.via).toBe("pandoc");
    expect(checkVault(v, { git: false })).toEqual([]);
  });

  test.skipIf(!hasPandoc)("docx 의 그림은 HTML 옆 <slug>_media/ 로 꺼내고 src 는 그 상대 경로다", async () => {
    const v = vault();
    const dir = temp("src-");
    writeFileSync(join(dir, "dot.png"), png(8, 8));
    writeFileSync(join(dir, "in.html"), "<p>그림</p><img src=\"dot.png\">");
    spawnSync("pandoc", ["in.html", "-o", "notes.docx"], { cwd: dir });
    const result = await new Ingest(v).add(join(dir, "notes.docx"), { today: DAY });
    const item = join(v.root, "raw", result.item);
    const srcs = [...readFileSync(join(item, "notes.html"), "utf8").matchAll(/<img\b[^>]*\bsrc="([^"]+)"/g)].map((match) => match[1]!);
    expect(srcs.length).toBe(1);
    for (const src of srcs) {
      expect(src).toStartWith("notes_media/");
      expect(existsSync(join(item, src))).toBe(true);
    }
    expect(result.files).toContain(`raw/${result.item}/${srcs[0]}`);
    expect(checkVault(v, { git: false })).toEqual([]);
  });

  test.skipIf(!hasUv)("그림은 긴 변 2000px 의 webp 로 줄인다", async () => {
    const v = vault();
    const src = join(temp("src-"), "screen.png");
    writeFileSync(src, png(3000, 1200));
    const result = await new Ingest(v).add(src, { today: DAY });
    expect(result.files).toEqual(["raw/20261026-screen/screen.webp"]);
    const size = imageSize(new Uint8Array(readFileSync(join(v.root, result.files[0]!))));
    expect(size).toEqual({ width: 2000, height: 800 });
    expect(manifest(v)[0]!.via).toBe("resize");
    expect(checkVault(v, { git: false })).toEqual([]);
  }, 120_000);
});

describe("디렉터리", () => {
  function bundle(): string {
    const src = join(temp("src-"), "w03");
    mkdirSync(join(src, "slides-역사3_imgs"), { recursive: true });
    writeFileSync(join(src, "slides-역사3_imgs", "p004_01.jpg"), png(40, 30));
    writeFileSync(join(src, "slides-역사3.md"), "그림 1개(`slides-역사3_imgs/`).\n\n![image p4-1](slides-역사3_imgs/p004_01.jpg)\n");
    writeFileSync(join(src, "역사3-전사.md"), "[00:00] 안녕하세요\n");
    mkdirSync(join(src, "강의계획서-그림"));
    writeFileSync(join(src, "강의계획서-그림", "그림1.png"), png(40, 30));
    writeFileSync(join(src, "중간정리-p1.webp"), png(40, 30));
    writeFileSync(join(src, "중간정리.md"), "![](강의계획서-그림/그림1.png)\n\n![](중간정리-p1.webp)\n");
    writeFileSync(join(src, ".DS_Store"), "\0");
    return src;
  }

  const NAMES = {
    "slides-역사3": "slides-history3", "역사3-전사": "history3-transcript", "강의계획서-그림": "syllabus-figures",
    그림1: "fig1", 중간정리: "summary", "중간정리-p1": "summary-p1",
  };

  test("영문이 아닌 이름이 남으면 넣지 않는다", async () => {
    const v = vault();
    await expect(new Ingest(v).add(bundle(), { slug: "sec-w03", today: DAY })).rejects.toThrow("영문이 아닌 이름");
    expect(manifest(v)).toEqual([]);
  });

  test("이름 줄기를 바꿔 옮기고 글 안의 경로도 고친다 — 해시는 문서의 셸 명령과 같다", async () => {
    const v = vault();
    const src = bundle();
    const result = await new Ingest(v).add(src, { slug: "sec-w03", origin: "https://github.com/o/knowledge/tree/abc/raw/w03", rename: NAMES, today: DAY });
    expect(result.files.map((file) => file.replace("raw/20261026-sec-w03/", ""))).toEqual([
      "history3-transcript.md", "slides-history3.md", "slides-history3_imgs/p004_01.jpg", "summary-p1.webp", "summary.md", "syllabus-figures/fig1.png",
    ]);
    const slides = readFileSync(join(v.root, "raw", result.item, "slides-history3.md"), "utf8");
    expect(slides).toContain("(slides-history3_imgs/p004_01.jpg)");
    expect(slides).toContain("`slides-history3_imgs/`");
    expect(slides).not.toContain("역사3_imgs");
    expect(readFileSync(join(v.root, "raw", result.item, "summary.md"), "utf8")).toBe("![](syllabus-figures/fig1.png)\n\n![](summary-p1.webp)\n");
    const [record] = manifest(v);
    expect([record!.kind, record!.via]).toEqual(["folder", "copy"]);
    const shell = spawnSync("sh", ["-c", "find . -type f ! -name .DS_Store -print0 | LC_ALL=C sort -z | xargs -0 shasum -a 256 | shasum -a 256"], { cwd: src, encoding: "utf8" });
    expect(record!.original_sha256).toBe(shell.stdout.split(/\s+/)[0]!);
    expect(checkVault(v, { git: false })).toEqual([]);
  });

  test("밑줄로 시작하는 이름(__init__.py)은 그대로 받고, 「.」「-」로 시작하는 이름은 거절한다", async () => {
    const v = vault();
    const src = join(temp("src-"), "w12");
    mkdirSync(join(src, "code", "pkg"), { recursive: true });
    writeFileSync(join(src, "code", "pkg", "__init__.py"), "from .core import *\n");
    writeFileSync(join(src, "notes.md"), "__init__.py 공통\n");
    const result = await new Ingest(v).add(src, { slug: "lec-w12", today: DAY });
    expect(result.files).toEqual(["raw/20261026-lec-w12/code/pkg/__init__.py", "raw/20261026-lec-w12/notes.md"]);
    expect(checkVault(v, { git: false })).toEqual([]);
    for (const name of [".hidden.md", "-flag.md"]) {
      const bad = join(temp("src-"), "w13");
      mkdirSync(bad);
      writeFileSync(join(bad, name), "x\n");
      await expect(new Ingest(v).add(bad, { slug: "lec-w13", today: DAY })).rejects.toThrow("영문이 아닌 이름");
    }
  });

  test("줄기가 본문 낱말과 겹쳐도 본문은 그대로 두고 경로 자리만 고친다", async () => {
    const v = vault();
    const src = join(temp("src-"), "w12");
    mkdirSync(join(src, "강의_imgs"), { recursive: true });
    mkdirSync(join(src, "code", "pkg"), { recursive: true });
    writeFileSync(join(src, "강의_imgs", "p001_01.jpg"), png(40, 30));
    const init = "from .core import *\n";
    writeFileSync(join(src, "code", "pkg", "__init__.py"), init);
    const md = [
      "그림 1개(`강의_imgs/`).", "", "![image p1-1](강의_imgs/p001_01.jpg)", "", "__init__.py 공통", "강의.md 에 정리했고 강의_imgs 폴더를 본다",
      "[패키지](code/pkg/__init__.py) · [문서](https://example.com/강의.md) · [위](#강의)", "",
    ].join("\n");
    writeFileSync(join(src, "강의.md"), md);
    const json = JSON.stringify({ pages: [{ blocks: [{ label: "image", image: "강의_imgs/p001_01.jpg" }, { label: "text", content: "pkg/__init__.py 공통\n강의.md" }] }] });
    writeFileSync(join(src, "강의.json"), json);
    const layer = "                 __init__.py   공통\n강의 자료\n";
    writeFileSync(join(src, "강의-textlayer.txt"), layer);

    const result = await new Ingest(v).add(src, { slug: "lec-w12", rename: { 강의: "lecture", "강의-textlayer": "lecture-textlayer", __init__: "init" }, today: DAY });
    const at = (name: string) => readFileSync(join(v.root, "raw", result.item, name), "utf8");
    expect(result.files.map((file) => file.replace("raw/20261026-lec-w12/", ""))).toEqual([
      "code/pkg/init.py", "lecture-textlayer.txt", "lecture.json", "lecture.md", "lecture_imgs/p001_01.jpg",
    ]);
    expect(at("lecture.md")).toBe(md
      .replace("(`강의_imgs/`)", "(`lecture_imgs/`)").replace("](강의_imgs/p001_01.jpg)", "](lecture_imgs/p001_01.jpg)")
      .replace("](code/pkg/__init__.py)", "](code/pkg/init.py)"));
    expect(at("lecture.json")).toBe(json.replace('"image":"강의_imgs/', '"image":"lecture_imgs/'));
    expect(at("lecture-textlayer.txt")).toBe(layer);
    expect(at("code/pkg/init.py")).toBe(init);
    expect(checkVault(v, { git: false })).toEqual([]);
  });

  test.skipIf(!hasUv)("상한을 넘는 그림은 같은 이름·형식으로 줄인다", async () => {
    const v = vault();
    const src = join(temp("src-"), "w04");
    mkdirSync(src);
    writeFileSync(join(src, "notes.md"), "![](board.png)\n");
    writeFileSync(join(src, "board.png"), png(3000, 1200));
    const result = await new Ingest(v).add(src, { slug: "sec-w04", today: DAY });
    expect(result.notes).toContain("board.png 를 상한에 맞게 줄였다");
    expect(imageSize(new Uint8Array(readFileSync(join(v.root, "raw", result.item, "board.png"))))).toEqual({ width: 2000, height: 800 });
    expect(checkVault(v, { git: false })).toEqual([]);
  }, 120_000);

  test("바뀌지 않은 파일이 든 디렉터리는 거절한다", async () => {
    const v = vault();
    const src = bundle();
    writeFileSync(join(src, "lecture.pdf"), "%PDF");
    await expect(new Ingest(v).add(src, { slug: "sec-w03", rename: NAMES, today: DAY })).rejects.toThrow(".pdf");
  });
});

describe("CLI", () => {
  test("add 는 넣은 자리·파일·다음 할 일을 알리고, 실패는 까닭과 함께 1 로 끝난다", async () => {
    const v = vault();
    const src = join(temp("src-"), "note.txt");
    writeFileSync(src, "x");
    const out = await runCli(["wiki", "add", src, "--vault", v.root]);
    expect(out.code).toBe(0);
    expect(out.stdout).toStartWith(`raw/${new Date().toISOString().slice(0, 4)}`);
    expect(out.stdout).toContain("(text, copy)");
    expect(out.stdout).toContain("다음: source 쪽을 쓰고 soguem wiki index → soguem wiki check");
    const again = await runCli(["wiki", "add", src, "--vault", v.root]);
    expect(again.code).toBe(1);
    expect(again.stderr).toContain("넣지 못했다");
  });
});
