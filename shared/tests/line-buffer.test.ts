import { describe, expect, test } from "bun:test";
import { LineBuffer } from "../line-buffer.ts";

describe("LineBuffer", () => {
  test("조각마다 끝난 줄만 내고 꼬리는 다음 조각과 잇는다", () => {
    const lines = new LineBuffer();
    expect(lines.push("가나")).toEqual([]);
    expect(lines.push("다\n라")).toEqual(["가나다"]);
    expect(lines.push("\n\n마\n")).toEqual(["라", "", "마"]);
    expect(lines.rest()).toBe("");
  });

  test("줄바꿈 없이 끝난 꼬리는 rest 가 한 번 낸다", () => {
    const lines = new LineBuffer();
    expect(lines.push("a\nb")).toEqual(["a"]);
    expect(lines.rest()).toBe("b");
    expect(lines.rest()).toBe("");
  });

  test("바이트 조각은 글자 가운데서 잘려도 잇는다", () => {
    const bytes = new TextEncoder().encode("한글\n끝");
    const lines = new LineBuffer();
    const out: string[] = [];
    for (const byte of bytes) out.push(...lines.push(Uint8Array.of(byte)));
    expect(out).toEqual(["한글"]);
    expect(lines.rest()).toBe("끝");
  });

  test("\\r 은 떼지 않는다", () => {
    expect(new LineBuffer().push("a\r\nb\n")).toEqual(["a\r", "b"]);
  });
});
