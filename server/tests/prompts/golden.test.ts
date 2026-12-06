import { describe, expect, test } from "bun:test";
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { PROMPT_CASES, renderParts } from "./cases.ts";

const GOLDEN = join(import.meta.dir, "golden");
const UPDATE = process.env.UPDATE_GOLDEN === "1";

describe("프롬프트 골든", () => {
  for (const promptCase of PROMPT_CASES) {
    test(promptCase.name, async () => {
      const actual = renderParts(await promptCase.build());
      const path = join(GOLDEN, `${promptCase.name}.txt`);
      if (UPDATE) {
        mkdirSync(GOLDEN, { recursive: true });
        writeFileSync(path, actual);
        return;
      }
      if (!existsSync(path)) throw new Error(`골든이 없습니다: ${path} — UPDATE_GOLDEN=1 로 만든다`);
      expect(actual).toBe(readFileSync(path, "utf8"));
    });
  }

  test("골든 폴더에 사례 없는 파일이 남지 않는다", () => {
    const names = new Set(PROMPT_CASES.map((promptCase) => `${promptCase.name}.txt`));
    expect(PROMPT_CASES.length).toBe(names.size);
    if (UPDATE) return;
    expect(readdirSync(GOLDEN).filter((file) => !names.has(file))).toEqual([]);
  });
});
