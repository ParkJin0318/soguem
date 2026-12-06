import { copyFileSync, mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { openVault, type Vault } from "../../wiki/vault.ts";
import { writeIndex } from "../../wiki/index-page.ts";

const GOOD_PAGE = `<!doctype html>
<html lang="ko">
<head>
<meta charset="utf-8">
<title>{title}</title>
<meta name="description" content="한 줄 요약">
<meta name="kb:type" content="{type}">
<meta name="kb:created" content="2026-10-26">
<meta name="kb:updated" content="2026-10-26">
{extra}
<link rel="stylesheet" href="../kb.css">
</head>
<body>
<article>
<h1>{title}</h1>
<p>{body}</p>
</article>
</body>
</html>
`;

export function page(options: { title?: string; type?: string; extra?: string; body?: string } = {}): string {
  return GOOD_PAGE.replaceAll("{title}", options.title ?? "하이브리드 검색").replace("{type}", options.type ?? "concept")
    .replace("{extra}", options.extra ?? "").replace("{body}", options.body ?? "본문");
}

export const SAMPLE_RECORD = {
  item: "20261026-sample", added: "2026-10-26", origin: "https://example.com/a.pdf",
  kind: "pdf", via: "doc-extract", original_sha256: "0".repeat(64), original_bytes: 10,
};

const roots: string[] = [];

export function cleanupVaults(): void {
  for (const root of roots.splice(0)) rmSync(root, { recursive: true, force: true });
}

export function makeVault(): Vault {
  const root = realpathSync(mkdtempSync(join(tmpdir(), "wiki-vault-")));
  roots.push(root);
  copyFileSync(join(import.meta.dir, "..", "fixtures", "wiki", "vault.json"), join(root, "vault.json"));
  mkdirSync(join(root, "raw", "20261026-sample"), { recursive: true });
  writeFileSync(join(root, "raw", "20261026-sample", "sample.md"), "# 원본\n");
  writeFileSync(join(root, "raw", "manifest.jsonl"), `${JSON.stringify(SAMPLE_RECORD)}\n`);
  for (const folder of ["sources", "concepts"]) mkdirSync(join(root, "wiki", folder), { recursive: true });
  writeFileSync(join(root, "wiki", "kb.css"), "");
  writeFileSync(join(root, "wiki", "concepts", "hybrid-search.html"), page({ body: '<a rel="uses" href="../sources/sample.html">원본</a>' }));
  writeFileSync(join(root, "wiki", "sources", "sample.html"), page({
    title: "표본", type: "source", extra: '<meta name="kb:raw" content="20261026-sample">', body: '<a href="../../raw/20261026-sample/sample.md">추출본</a>',
  }));
  const vault = openVault(root, root);
  writeIndex(vault);
  return vault;
}

export function pngBytes(width: number, height: number): Uint8Array {
  const bytes = new Uint8Array(33);
  bytes.set([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, 0x49, 0x48, 0x44, 0x52]);
  const view = new DataView(bytes.buffer);
  view.setUint32(16, width);
  view.setUint32(20, height);
  return bytes;
}

export function webpBytes(width: number, height: number): Uint8Array {
  const bytes = new Uint8Array(40);
  bytes.set([...Buffer.from("RIFF"), 32, 0, 0, 0, ...Buffer.from("WEBPVP8L"), 13, 0, 0, 0, 0x2f]);
  new DataView(bytes.buffer).setUint32(21, ((width - 1) & 0x3fff) | (((height - 1) & 0x3fff) << 14), true);
  return bytes;
}
