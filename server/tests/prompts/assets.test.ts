import { describe, expect, test } from "bun:test";
import { readFileSync, readdirSync, statSync } from "node:fs";
import { basename, dirname, join, relative } from "node:path";
import { promptAsset } from "../../../drivers/index.ts";

const ROOT = join(import.meta.dir, "..", "..", "..");

function walk(directory: string, out: string[] = []): string[] {
  for (const name of readdirSync(directory)) {
    if (name === "node_modules" || name === "tests" || name === "dist") continue;
    const path = join(directory, name);
    if (statSync(path).isDirectory()) walk(path, out);
    else out.push(path);
  }
  return out;
}

const files = [...walk(join(ROOT, "server")), ...walk(join(ROOT, "drivers"))];
const assets = files.filter((path) => path.endsWith(".md") && ["prompts", "prompt"].includes(basename(dirname(path))));
const sources = files.filter((path) => /\.tsx?$/.test(path)).map((path) => ({ path, text: readFileSync(path, "utf8") }));

describe("프롬프트 자산 목록", () => {
  test("자산이 있다", () => {
    expect(assets.length).toBeGreaterThan(5);
  });

  for (const path of assets) {
    const name = relative(ROOT, path);
    test(`${name} 는 읽히고 실린다`, () => {
      expect(() => promptAsset(basename(path, ".md"), readFileSync(path, "utf8"))).not.toThrow();
      const near = (source: { path: string }) => [dirname(path), dirname(dirname(path))].includes(dirname(source.path));
      const importers = sources.filter((source) => near(source) && source.text.includes(`/${basename(path)}" with { type: "text" }`));
      expect(importers.length).toBeGreaterThan(0);
    });
  }
});
