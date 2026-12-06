import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { statSync } from "node:fs";
import { join } from "node:path";
import { cacheDir, spoolDir } from "../src/core/paths.ts";
import { sandbox, type Sandbox } from "./support/sandbox.ts";

let box: Sandbox;

beforeEach(() => {
  box = sandbox();
});
afterEach(() => box.restore());

const modeOf = (dir: string) => statSync(dir).mode & 0o777;

describe("paths", () => {
  test("캐시와 그 아래 스풀 폴더를 부를 때 0700 으로 만든다", () => {
    expect([cacheDir(), spoolDir()]).toEqual([box.cacheDir, join(box.cacheDir, "out")]);
    for (const dir of [box.cacheDir, join(box.cacheDir, "out")]) expect(modeOf(dir)).toBe(0o700);
  });
});
