import { describe, expect, test } from "bun:test";
import { parseVaultRules, vaultFrame } from "../wiki/vault-rules.ts";

const WIKI = {
  stylesheet: "kb.css", types: { source: "sources" }, typeLabels: { source: "원본" }, slug: "^[a-z0-9-]+\\.html$",
  meta: { type: "kb:type", created: "kb:created", updated: "kb:updated", raw: "kb:raw" }, requiredMeta: ["description"], sourceType: "source", rels: [],
  html: { globalAttributes: ["id"], tags: { p: [] }, codeClass: "^language-", svg: { tags: {}, paintAttributes: ["fill"], paint: "^none$", classes: [] } },
};

describe("vault.json", () => {
  test("빠진 키는 기본값으로 채우고 틀 자리가 없으면 내지 않는다", () => {
    const parsed = parseVaultRules(JSON.stringify({ wiki: WIKI }));
    if (!("rules" in parsed)) throw new Error(parsed.error);
    expect(parsed.rules.wiki.dir).toBe("wiki");
    expect(parsed.rules.wiki.index).toBe("index.html");
    expect(parsed.rules.wiki.lint).toEqual({ duplicate: 0.94, near: 0.8, mentionTypes: [] });
    expect(parsed.rules.raw).toBeUndefined();
    expect(vaultFrame(parsed.rules)).toBeUndefined();
  });

  test("틀 자리는 지식 검색 인자의 꼴로 낸다", () => {
    const parsed = parseVaultRules(JSON.stringify({ wiki: { ...WIKI, frame: { headTypes: ["source"] } } }));
    if (!("rules" in parsed)) throw new Error(parsed.error);
    expect(vaultFrame(parsed.rules)).toEqual({ frameHeadTypes: ["source"] });
  });

  test("틀리면 어느 키가 왜 틀렸는지 알린다", () => {
    expect(parseVaultRules("{")).toEqual({ error: expect.stringContaining("JSON 이 아닙니다") });
    expect(parseVaultRules(JSON.stringify({ wiki: { ...WIKI, slug: "([" } }))).toEqual({ error: expect.stringContaining("wiki.slug") });
    expect(parseVaultRules(JSON.stringify({}))).toEqual({ error: expect.stringContaining("wiki") });
  });
});
