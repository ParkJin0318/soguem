import { describe, expect, test } from "bun:test";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

const CLIENT = join(import.meta.dir, "..", "..");
const REPO = join(CLIENT, "..");
const SKIPPED = new Set(["node_modules", "dist", "vendor"]);

function stylesheets(folder: string): string[] {
  return readdirSync(folder, { withFileTypes: true }).flatMap((entry) => {
    if (entry.isDirectory()) return SKIPPED.has(entry.name) ? [] : stylesheets(join(folder, entry.name));
    return entry.name.endsWith(".css") ? [join(folder, entry.name)] : [];
  });
}

describe("끝없이 도는 애니메이션", () => {
  test("이 앱의 `infinite` 는 스위치를 단다", () => {
    const missing = stylesheets(CLIENT).flatMap((path) => readFileSync(path, "utf8").split("\n")
      .map((line, index) => ({ line, at: `${path.slice(REPO.length + 1)}:${index + 1}` }))
      .filter(({ line }) => /animation[^;{}]*\binfinite\b/.test(line) && !line.includes("var(--loop-play-state"))
      .map(({ at }) => at));
    expect(missing).toEqual([]);
  });

  test("Tailwind 의 도는 애니메이션 토큰(`--animate-*`)도 스위치를 단다", () => {
    const tokens = readFileSync(join(import.meta.dir, "theme", "tokens.css"), "utf8");
    const looping = tokens.split("\n").filter((line) => /^\s*--animate-[\w-]+:.*\binfinite\b/.test(line));
    expect(looping.length).toBeGreaterThan(0);
    expect(looping.filter((line) => !line.includes("var(--loop-play-state"))).toEqual([]);
  });

  test("화면 코드의 클래스로 끝없는 애니메이션을 짓지 않는다 — 토큰(`animate-spin`·`animate-status-pulse`·`animate-shimmer`)을 쓴다", () => {
    const sources = (folder: string): string[] => readdirSync(folder, { withFileTypes: true }).flatMap((entry) => {
      if (entry.isDirectory()) return SKIPPED.has(entry.name) ? [] : sources(join(folder, entry.name));
      return /\.tsx?$/.test(entry.name) ? [join(folder, entry.name)] : [];
    });
    const inline = sources(CLIENT).filter((path) => /animate-\[[^\]]*infinite/.test(readFileSync(path, "utf8")));
    expect(inline.map((path) => path.slice(REPO.length + 1))).toEqual([]);
  });
});
