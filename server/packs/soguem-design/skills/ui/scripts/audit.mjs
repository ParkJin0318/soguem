#!/usr/bin/env node
import { execFileSync } from "node:child_process";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { basename, extname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const RULES = {
  "color-raw": ["높음", "날 색이다 — 토큰(var(--color-…)·bg-…·text-… 유틸리티)으로 칠한다"],
  "color-palette": ["높음", "Tailwind 기본 팔레트다 — skin 이 바꾸지 못한다. 토큰 유틸리티(text-ink-secondary·bg-panel…)로"],
  "color-dark-variant": ["높음", "dark: 변형이다 — 색은 skin(data-skin)이 정한다. 토큰 하나로 두 skin 이 다 맞는다"],
  "type-scale": ["중간", "글자 단계 밖의 크기다 — text-key·meta·body·item·chat·section·title·code(var(--text-…))로"],
  "type-weight": ["중간", "굵기 700 이상이다 — 415(normal)·500(medium)·600(semibold)만"],
  "type-family": ["중간", "서체를 정했다 — 화면·부품은 var(--font-sans|mono) 나 inherit 만"],
  "shape-radius": ["중간", "반경 임의 값이다 — 역할의 단계(rounded-md·lg·xl·full, var(--radius-…))로"],
  "shape-spacing": ["낮음", "간격 임의 값이다 — 4px 눈금(p-2·gap-3, var(--spacing-…))으로"],
  "shape-blur": ["높음", "흐림이다 — 위에 덮는 것은 불투명하거나 scrim 이다"],
  "comp-native-select": ["중간", "네이티브 <select> 다 — Select(단추 + 후보 판)로"],
  "motion-loop": ["중간", "끝없이 도는데 스위치가 없다 — animation 끝에 var(--loop-play-state, running), 또는 --animate-* 토큰"],
  "motion-duration": ["낮음", "300ms 를 넘는 움직임이다 — 토큰 시간(var(--duration-…)·--animate-*)으로. 넘는 것은 첫 실행과 흘러드는 답의 페이드뿐이다"],
  "touch-hover": ["높음", ":hover 가 @media (hover: hover) 밖이다 — 탭한 뒤 올림 면이 남는다. :active(pressed) 짝도 둔다"],
  "touch-zoom": ["높음", "확대를 막았다 — user-scalable=no·maximum-scale=1 을 뺀다"],
  "a11y-focus": ["낮음", "포커스 표시를 지웠다 — 대신할 것(테두리 색·올림 면)을 뒀는지 본다"],
};

const CODE = new Set([".rs", ".tsx", ".jsx", ".ts", ".js", ".mjs", ".html", ".vue", ".svelte"]);
const STYLE = new Set([".css"]);
const SELF = fileURLToPath(import.meta.url);
const FIXTURE = /(?:^|[-_.])fixtures?(?:[-_.]|$)/;
const SKIP_DIRS = new Set(["node_modules", "dist", "build", ".git", "coverage", "vendor", ".next", "out", "target"]);
const RUST_TEST = /(?:^|\/)tests\/.*\.rs$/;

const HEX = /(?<![\w&#])#(?:[0-9a-fA-F]{8}|[0-9a-fA-F]{6}|[0-9a-fA-F]{3,4})\b/;
const FUNC_COLOR = /\b(?:rgba?|hsla?|oklch|oklab|lab|lch)\(\s*[\d.]/;
const PALETTE = /(?:^|[\s"'`:])(?:[a-z-]+:)*(?:bg|text|border(?:-[trblxyse])?|ring(?:-offset)?|fill|stroke|from|via|to|outline|divide|decoration|accent|caret|placeholder|shadow)-(?:slate|gray|zinc|neutral|stone|red|orange|amber|yellow|lime|green|emerald|teal|cyan|sky|blue|indigo|violet|purple|fuchsia|pink|rose)-(?:50|[1-9]00|950)\b|(?:^|[\s"'`:])(?:[a-z-]+:)*(?:bg|text|border|fill|stroke|ring)-(?:white|black)\b/;
const ARBITRARY_COLOR = /\b(?:bg|text|border|fill|stroke|ring|from|via|to|shadow|outline|decoration)-\[(?:#|rgb|hsl|oklch)/;
const STYLE_CONTEXT = /className|class=|style|color|fill|stroke|background|border|shadow|Color/;

const TEXT_STEPS = new Set([11, 12, 13, 14, 15, 16, 17, 20]);
const RADIUS_STEPS = new Set([2, 4, 6, 8, 12, 14, 16, 18, 34]);
const SPACE_STEPS = new Set([0, 2, 4, 6, 8, 12, 16, 20, 24, 32, 40, 48]);

function lengths(value) {
  return [...value.matchAll(/(-?\d*\.?\d+)(px|rem)\b/g)].map(([, n, unit]) => Math.abs(Number(n)) * (unit === "rem" ? 16 : 1));
}

function offScale(text, pattern, steps) {
  return [...text.matchAll(pattern)].some(([, value]) => lengths(value).some((px) => !steps.has(px)));
}

function usage() {
  console.log("사용: node audit.mjs [--mobile] [--json] (--changed | <파일·폴더…>)");
}

function changedFiles() {
  const root = execFileSync("git", ["rev-parse", "--show-toplevel"], { encoding: "utf8" }).trim();
  const git = (args) => execFileSync("git", args, { encoding: "utf8", cwd: root }).split("\n").filter(Boolean);
  const names = new Set([...git(["diff", "--name-only", "HEAD"]), ...git(["ls-files", "--others", "--exclude-standard"])]);
  return [...names].map((name) => join(root, name));
}

function walk(path, out) {
  let stat;
  try {
    stat = statSync(path);
  } catch {
    return;
  }
  if (stat.isDirectory()) {
    for (const name of readdirSync(path)) if (!SKIP_DIRS.has(name) && !name.startsWith(".")) walk(join(path, name), out);
  } else if ((CODE.has(extname(path)) || STYLE.has(extname(path))) && !/\.(test|spec)\.[a-z]+$/.test(path) && !RUST_TEST.test(path) && !FIXTURE.test(basename(path)) && resolve(path) !== SELF) {
    out.push(path);
  }
}

function blankComments(text, style) {
  const pattern = style ? /\/\*[\s\S]*?\*\//g : /\/\*[\s\S]*?\*\/|(?<![:"'`\\])\/\/[^\n]*/g;
  return text.replace(pattern, (match) => match.replace(/[^\n]/g, " "));
}

function excused(lines, index, id) {
  for (const line of [lines[index], lines[index - 1]]) {
    const match = line === undefined ? null : /design-ok(?::\s*([^\n*]*))?/.exec(line);
    if (match === null) continue;
    const named = (match[1] ?? "").split(/[\s,]+/).filter((word) => word in RULES);
    if (named.length === 0 || named.includes(id)) return true;
  }
  return false;
}

function timeMs(value) {
  return [...value.matchAll(/(\d*\.?\d+)(ms|s)\b/g)].map(([, n, unit]) => Number(n) * (unit === "s" ? 1000 : 1));
}

function auditStyle(source, report, options) {
  const text = blankComments(source, true);
  const contexts = [];
  let line = 1;
  let buffer = "";
  let bufferLine = 1;
  const inside = (test) => contexts.some(test);
  const flush = (end) => {
    const chunk = buffer.trim();
    buffer = "";
    if (chunk === "") return;
    if (end === "{") {
      contexts.push(chunk);
      if (options.mobile && /:hover\b/.test(chunk) && !chunk.includes("::-webkit-scrollbar") && !inside((c) => /^@media[^{]*hover\s*:\s*hover/.test(c))) report(bufferLine, "touch-hover");
      return;
    }
    const decl = /^([-\w]+)\s*:\s*([\s\S]+)$/.exec(chunk);
    if (decl === null) return;
    const [, prop, value] = decl;
    if (prop.startsWith("--")) {
      if (/\binfinite\b/.test(value) && !value.includes("--loop-play-state")) report(bufferLine, "motion-loop");
      return;
    }
    const colorProp = /color|background|border|fill|stroke|outline|shadow|caret|accent/.test(prop);
    if ((HEX.test(value) || FUNC_COLOR.test(value) || (colorProp && /(?:^|\s)(?:white|black)(?:\s|$)/.test(value))) && !/^(?:font|src|content)/.test(prop)) report(bufferLine, "color-raw");
    if (prop === "font-size" && !value.includes("var(") && lengths(value).some((px) => !TEXT_STEPS.has(px))) report(bufferLine, "type-scale");
    if (prop === "font-weight" && /^(?:bold|bolder|[7-9]00)\b/.test(value)) report(bufferLine, "type-weight");
    if (prop === "font-family" && !inside((c) => c.startsWith("@font-face")) && !/var\(--font-|^inherit\b/.test(value)) report(bufferLine, "type-family");
    if (/^border(?:-[a-z]+)*-radius$/.test(prop) && !value.includes("var(") && lengths(value).some((px) => px > 0 && px < 999 && !RADIUS_STEPS.has(px))) report(bufferLine, "shape-radius");
    if ((/backdrop-filter$/.test(prop) && !/^none\b/.test(value)) || (prop === "filter" && /blur\(/.test(value))) report(bufferLine, "shape-blur");
    if (/^animation(?:-iteration-count)?$/.test(prop) && /\binfinite\b/.test(value) && !value.includes("--loop-play-state")) report(bufferLine, "motion-loop");
    if (/^(?:transition|animation)(?:-duration)?$/.test(prop) && !/\binfinite\b/.test(value) && !value.includes("var(") && timeMs(value).some((ms) => ms > 300)) report(bufferLine, "motion-duration");
    if (prop === "outline" && /^(?:none|0)\b/.test(value)) report(bufferLine, "a11y-focus");
  };
  for (const char of text) {
    if (char === "\n") line++;
    if (char === "{" || char === ";") flush(char);
    else if (char === "}") {
      flush("}");
      contexts.pop();
    } else {
      if (buffer.trim() === "" && !/\s/.test(char)) bufferLine = line;
      buffer += char;
    }
  }
}

function camelStyles(text) {
  return text.replace(/\b(font|border|backdrop)[-_](size|weight|family|radius|filter)(?=:)/g, (_, head, tail) => head + tail[0].toUpperCase() + tail.slice(1));
}

function auditCode(source, report, ext) {
  const lines = blankComments(source, false).split("\n");
  const nativeSelect = ext === ".rs" ? /(?:^|[{},"])\s*select\s*\{/ : /<select[\s>]/;
  lines.forEach((line, index) => {
    const text = ext === ".rs" ? camelStyles(line) : line;
    const at = index + 1;
    if (PALETTE.test(text)) report(at, "color-palette");
    if (/(?:^|[\s"'`])dark:[a-z[]/.test(text)) report(at, "color-dark-variant");
    if (ARBITRARY_COLOR.test(text) || (STYLE_CONTEXT.test(text) && (HEX.test(text) || FUNC_COLOR.test(text)))) report(at, "color-raw");
    if (/(?:^|[\s"'`:])text-(?:xs|sm|base|lg|xl|[2-9]xl)\b/.test(text) || offScale(text, /text-\[([\d.]+(?:px|rem))\]/g, TEXT_STEPS) || offScale(text, /fontSize:\s*["'`]?([\d.]+(?:px|rem)?)/g, TEXT_STEPS)) report(at, "type-scale");
    if (/(?:^|[\s"'`:])font-(?:bold|extrabold|black)\b|fontWeight:\s*["'`]?(?:bold|[7-9]00)/.test(text)) report(at, "type-weight");
    if (/(?:^|[\s"'`:])font-\[|fontFamily:/.test(text)) report(at, "type-family");
    if (offScale(text, /(?:^|[\s"'`:])rounded(?:-[trblse]{1,2})?-\[([\d.]+(?:px|rem))\]/g, RADIUS_STEPS) || offScale(text, /borderRadius:\s*["'`]?([\d.]+(?:px|rem))/g, RADIUS_STEPS)) report(at, "shape-radius");
    if (offScale(text, /(?:^|[\s"'`:])-?(?:p[xytrblse]?|m[xytrblse]?|gap(?:-[xy])?|space-[xy]|inset(?:-[xy])?|top|right|bottom|left|start|end)-\[([\d.]+(?:px|rem))\]/g, SPACE_STEPS)) report(at, "shape-spacing");
    if (/(?:^|[\s"'`:])backdrop-blur\b|(?:^|[\s"'`:])blur-(?:xs|sm|md|lg|xl|2xl|3xl)\b|backdropFilter/.test(text)) report(at, "shape-blur");
    if (ext !== ".ts" && ext !== ".js" && ext !== ".mjs" && nativeSelect.test(text)) report(at, "comp-native-select");
    if ((/animate-\[[^\]]*infinite/.test(text) || /animation:\s*["'`][^"'`]*\binfinite\b/.test(text)) && !text.includes("--loop-play-state")) report(at, "motion-loop");
    if (/user-scalable\s*=\s*(?:no|0)|maximum-scale\s*=\s*1(?:\.0)?\b/.test(text)) report(at, "touch-zoom");
    if (/(?:^|[\s"'`:])outline-none\b|outline:\s*["'`]?(?:none|0)\b/.test(text) && !/focus(?:-visible|-within)?:/.test(text)) report(at, "a11y-focus");
  });
  if (ext === ".html" || ext === ".vue" || ext === ".svelte") {
    for (const match of source.matchAll(/<style[^>]*>([\s\S]*?)<\/style>/g)) {
      const offset = source.slice(0, match.index).split("\n").length - 1 + (match[0].slice(0, match[0].indexOf(">") + 1).split("\n").length - 1);
      auditStyle(match[1], (line, id) => report(line + offset, id), { mobile: false });
    }
  }
}

function main(argv) {
  const options = { mobile: argv.includes("--mobile"), json: argv.includes("--json") };
  const targets = argv.filter((arg) => !arg.startsWith("--"));
  if (argv.includes("--help") || (!argv.includes("--changed") && targets.length === 0)) {
    usage();
    return argv.includes("--help") ? 0 : 2;
  }
  const files = [];
  for (const target of argv.includes("--changed") ? changedFiles() : targets.map((path) => resolve(path))) walk(target, files);
  const findings = [];
  for (const file of files) {
    const source = readFileSync(file, "utf8");
    const lines = source.split("\n");
    const seen = new Set();
    const report = (line, id) => {
      const key = `${line}:${id}`;
      if (seen.has(key) || excused(lines, line - 1, id)) return;
      seen.add(key);
      findings.push({ file: relative(process.cwd(), file) || file, line, id, weight: RULES[id][0], message: RULES[id][1] });
    };
    if (STYLE.has(extname(file))) auditStyle(source, report, options);
    else auditCode(source, report, extname(file));
  }
  const order = { 높음: 0, 중간: 1, 낮음: 2 };
  findings.sort((a, b) => order[a.weight] - order[b.weight] || a.file.localeCompare(b.file) || a.line - b.line);
  if (options.json) for (const finding of findings) console.log(JSON.stringify(finding));
  else {
    for (const finding of findings) console.log(`${finding.file}:${finding.line} — ${finding.id} — ${finding.message} [${finding.weight}]`);
    const count = (weight) => findings.filter((finding) => finding.weight === weight).length;
    console.log(findings.length === 0
      ? `어긋난 것이 없습니다(파일 ${files.length}개)`
      : `${findings.length}건(높음 ${count("높음")} · 중간 ${count("중간")} · 낮음 ${count("낮음")}), 파일 ${files.length}개`);
  }
  return findings.length === 0 ? 0 : 1;
}

process.exitCode = main(process.argv.slice(2));
