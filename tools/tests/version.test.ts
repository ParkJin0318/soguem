import { describe, expect, test } from "bun:test";
import pkg from "../package.json";
import plugin from "../../server/packs/soguem/.claude-plugin/plugin.json";

describe("버전", () => {
  test("plugin.json이 package.json과 같은 버전을 쓴다", () => {
    expect(plugin.version).toBe(pkg.version);
  });

  test("semver 형태다", () => {
    expect(pkg.version).toMatch(/^\d+\.\d+\.\d+$/);
  });
});
