import { describe, expect, test } from "bun:test";
import { promptAsset, renderPrompt } from "../prompt/prompt-asset.ts";

describe("프롬프트 자산", () => {
  test("머리 없는 글은 매개변수가 없다", () => {
    const asset = promptAsset("plain", "한 줄.\n두 줄.\n");
    expect(asset).toEqual({ name: "plain", params: [], body: "한 줄.\n두 줄." });
    expect(renderPrompt(asset)).toBe("한 줄.\n두 줄.");
  });

  test("본문의 자리표와 선언이 어긋나면 불러올 때 던진다", () => {
    expect(() => promptAsset("a", "---\nparams: a\n---\n{{a}} {{b}}")).toThrow("선언하지 않은 자리표 b");
    expect(() => promptAsset("a", "---\nparams: a, b\n---\n{{a}}")).toThrow("본문에 없는 매개변수 b");
    expect(() => promptAsset("a", "---\ncolor: red\n---\n글")).toThrow("모르는 머리 키");
  });

  test("채울 값이 빠지거나 남으면 그릴 때 던진다", () => {
    const asset = promptAsset("a", "---\nparams: name\n---\n안녕 {{name}}");
    expect(renderPrompt(asset, { name: "진" })).toBe("안녕 진");
    expect(() => renderPrompt(asset)).toThrow("채울 값이 없다 — name");
    expect(() => renderPrompt(asset, { name: "진", extra: "x" })).toThrow("쓰지 않는 값 — extra");
  });

  test("채운 값은 다시 해석하지 않는다 — 바깥 글의 자리표가 그대로 들어간다", () => {
    const asset = promptAsset("a", "---\nparams: body, tail\n---\n{{body}} / {{tail}}");
    expect(renderPrompt(asset, { body: "{{tail}}", tail: "끝" })).toBe("{{tail}} / 끝");
  });

  test("들여쓴 줄과 빈 줄은 지키고 끝의 빈 줄만 뗀다", () => {
    expect(promptAsset("a", "---\n---\n# 제목\n\n  들여쓴 줄\n\n\n").body).toBe("# 제목\n\n  들여쓴 줄");
  });
});
