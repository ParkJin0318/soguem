import { describe, expect, test } from "bun:test";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { DESIGN_SKILL, groupedTokens, renderCSS, renderMarkdown, TOKENS_CSS, TOKENS_MD } from "../server/scripts/design-tokens.ts";

const REPO = join(import.meta.dir, "..");
const DESIGNSYSTEM = join(REPO, "client", "core", "designsystem");
const AUDIT = join(DESIGN_SKILL, "scripts", "audit.mjs");

describe("토큰 표와 이식용 CSS", () => {
  test("소스에서 지은 것과 같다 — 다르면 bun server/scripts/design-tokens.ts 로 다시 짓는다", () => {
    expect(readFileSync(TOKENS_MD, "utf8")).toBe(renderMarkdown());
    expect(readFileSync(TOKENS_CSS, "utf8")).toBe(renderCSS());
  });

  test("모든 토큰이 묶음에 든다 — 새 토큰은 server/scripts/design-tokens.ts 의 GROUPS 에 쓰임과 함께 넣는다", () => {
    const rest = groupedTokens().filter((group) => group.spec === undefined).flatMap((group) => group.tokens.map((token) => token.name));
    expect(rest).toEqual([]);
  });

  test("이식용 CSS 의 모든 var() 가 그 파일 안에서 풀린다 — 다른 레포에 한 장만 들여도 선다", () => {
    const css = readFileSync(TOKENS_CSS, "utf8");
    const declared = new Set([...css.matchAll(/(--[\w-]+)\s*:/g)].map(([, name]) => name!));
    const used = [...css.matchAll(/var\((--[\w-]+)(\s*,)?/g)].filter(([, , fallback]) => fallback === undefined).map(([, name]) => name!);
    expect([...new Set(used.filter((name) => !declared.has(name)))]).toEqual([]);
  });
});

describe("스킬 문서", () => {
  const skill = readFileSync(join(DESIGN_SKILL, "SKILL.md"), "utf8");

  test("SKILL.md 가 가리키는 팩 안의 파일이 있다", () => {
    const named = [...skill.matchAll(/`((?:references|assets|scripts|evals)\/[\w.-]+)`/g)].map(([, path]) => path!);
    expect(named.length).toBeGreaterThan(5);
    expect(named.filter((path) => !existsSync(join(DESIGN_SKILL, path)))).toEqual([]);
  });

  test("부품 표의 file:line 은 그 부품의 export 줄이다 — 옮겨 갔으면 components.md 를 고친다", () => {
    const text = readFileSync(join(DESIGN_SKILL, "references", "components.md"), "utf8");
    const wrong: string[] = [];
    let checked = 0;
    for (const row of text.split("\n").filter((line) => line.startsWith("|"))) {
      let file: string | undefined;
      for (const [, path, line] of row.matchAll(/`(?:([\w/-]+\.tsx?))?:(\d+)`/g)) {
        file = path ?? file;
        if (file === undefined) continue;
        const source = readFileSync(join(DESIGNSYSTEM, file), "utf8").split("\n")[Number(line) - 1] ?? "";
        checked++;
        if (!source.startsWith("export ")) wrong.push(`${file}:${line} — ${source.trim().slice(0, 60)}`);
      }
    }
    expect(checked).toBeGreaterThan(80);
    expect(wrong).toEqual([]);
  });

  test("evals 는 읽히는 JSON 이고 기대가 있다", () => {
    const evals = JSON.parse(readFileSync(join(DESIGN_SKILL, "evals", "evals.json"), "utf8")) as { evals: { id: string; prompt: string; expectations: string[] }[] };
    expect(evals.evals.length).toBeGreaterThanOrEqual(5);
    for (const item of evals.evals) expect(item.expectations.length, item.id).toBeGreaterThan(0);
  });
});

describe("점검 스크립트", () => {
  function audit(files: Record<string, string>, flags: string[] = []): { code: number; ids: string[] } {
    const dir = mkdtempSync(join(tmpdir(), "design-audit-"));
    try {
      for (const [name, text] of Object.entries(files)) writeFileSync(join(dir, name), text);
      const run = Bun.spawnSync({ cmd: [process.execPath, AUDIT, "--json", ...flags, dir], stdout: "pipe", stderr: "pipe" });
      const ids = run.stdout.toString().split("\n").filter(Boolean).map((line) => (JSON.parse(line) as { id: string; line: number }))
        .map((finding) => `${finding.id}@${finding.line}`);
      return { code: run.exitCode, ids };
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  }

  test("토큰만 쓴 화면은 지나간다", () => {
    const result = audit({
      "ok.tsx": `export const Row = () => <div className="bg-panel text-ink-secondary text-meta rounded-xl p-2 text-[13px]">3분 전</div>;\n`,
      "ok.css": `.tile { background: var(--color-card); border-radius: var(--radius-xl); font-size: var(--text-body); --us-series: #257de0; }\n@media (hover: hover) { .tile:hover { background: var(--color-hover); } }\n`,
    }, ["--mobile"]);
    expect(result).toEqual({ code: 0, ids: [] });
  });

  test("기계로 잡는 규칙을 그 줄에서 잡는다", () => {
    const result = audit({
      "bad.tsx": [
        `<p className="text-gray-500 text-sm">3분 전</p>`,
        `<div className="backdrop-blur dark:bg-black rounded-[10px] p-[7px] font-bold" />`,
        `<select><option>하나</option></select>`,
        `<meta name="viewport" content="width=device-width, user-scalable=no" />`,
      ].join("\n"),
      "bad.css": [
        `.a { color: #333; }`,
        `.b { font-size: 28px; border-radius: 10px; }`,
        `.c { animation: pulse 1s infinite; transition: opacity 500ms; }`,
        `.d:hover { background: var(--color-hover); }`,
      ].join("\n"),
    }, ["--mobile"]);
    expect(result.code).toBe(1);
    expect(result.ids.sort()).toEqual([
      "color-dark-variant@2", "color-palette@1", "color-palette@2", "color-raw@1", "comp-native-select@3", "motion-duration@3", "motion-loop@3",
      "shape-blur@2", "shape-radius@2", "shape-radius@2", "shape-spacing@2", "touch-hover@4", "touch-zoom@4",
      "type-scale@1", "type-scale@2", "type-weight@2",
    ].sort());
  });

  test("design-ok 는 그 규칙만 넘긴다", () => {
    const result = audit({ "excused.css": `.a { color: #333; font-size: 28px; } /* design-ok: color-raw 사진 위의 글 */\n` });
    expect(result.ids).toEqual(["type-scale@1"]);
  });
});
