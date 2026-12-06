import { describe, expect, test } from "bun:test";
import {
  activeMentionQuery, base64FromBytes, bytesFromBase64, bytesFromWire, fileName, firstLine, fittedImageSize, languageForPath,
  percentLabel, pickerTime, prettyJSON, tildePath,
} from "../local.ts";

describe("표시 형식", () => {
  test("firstLine — 첫 줄만, 80자를 넘으면 줄인다", () => {
    expect(firstLine("한 줄")).toBe("한 줄");
    expect(firstLine("\n\n둘째가 첫 줄\n셋째")).toBe("둘째가 첫 줄");
    expect(firstLine("가".repeat(80))).toBe("가".repeat(80));
    expect(firstLine("가".repeat(81))).toBe(`${"가".repeat(80)}…`);
    expect(firstLine("👨‍👩‍👧".repeat(81))).toBe(`${"👨‍👩‍👧".repeat(80)}…`);
  });

  test("percentLabel", () => {
    expect(percentLabel(0)).toBe("0%");
    expect(percentLabel(0.004)).toBe("<1%");
    expect(percentLabel(0.375)).toBe("38%");
    expect(percentLabel(1)).toBe("100%");
  });

  test("tildePath·fileName", () => {
    expect(tildePath("/Users/me/work/app")).toBe("~/work/app");
    expect(tildePath("/Users/me")).toBe("~");
    expect(tildePath("/opt/tool")).toBe("/opt/tool");
    expect(fileName("/a/b/c.ts")).toBe("c.ts");
    expect(fileName("/a/b/")).toBe("b");
  });

  test("fittedImageSize — 비율을 지켜 창에 맞추고 실제 크기보다 키우지 않는다", () => {
    const bounds = { width: 1344, height: 764 };
    expect(fittedImageSize({ width: 923, height: 2000 }, bounds)).toEqual({ width: 353, height: 764 });
    expect(fittedImageSize({ width: 2000, height: 1250 }, bounds)).toEqual({ width: 1222, height: 764 });
    expect(fittedImageSize({ width: 4000, height: 1000 }, bounds)).toEqual({ width: 1344, height: 336 });
    expect(fittedImageSize({ width: 420, height: 280 }, bounds)).toEqual({ width: 420, height: 280 });
    expect(fittedImageSize({ width: 10, height: 20000 }, bounds)).toEqual({ width: 1, height: 764 });
    expect(fittedImageSize({ width: 0, height: 0 }, bounds)).toEqual({ width: 0, height: 0 });
  });

  test("pickerTime — 짧은 상대 시각", () => {
    const now = 1_700_000_000_000;
    expect(pickerTime(undefined, now)).toBe("");
    expect(pickerTime(now - 3 * 60_000, now)).toBe("3분 전");
    expect(pickerTime(now - 2 * 3600_000, now)).toBe("2시간 전");
    expect(pickerTime(now + 3 * 86400_000, now)).toBe("3일 후");
  });

  test("prettyJSON — 키 이름순", () => {
    expect(prettyJSON({ b: 1, a: { d: [2, { z: 1, y: 2 }], c: null } })).toBe(
      '{\n  "a": {\n    "c": null,\n    "d": [\n      2,\n      {\n        "y": 2,\n        "z": 1\n      }\n    ]\n  },\n  "b": 1\n}',
    );
  });

  test("languageForPath", () => {
    expect(languageForPath("/a/Main.kt")).toBe("kotlin");
    expect(languageForPath("/a/view.TSX")).toBe("tsx");
    expect(languageForPath("/a/x.swift")).toBe("swift");
    expect(languageForPath("/a/Makefile")).toBe("");
    expect(languageForPath("/a/.env")).toBe("");
    expect(languageForPath(undefined)).toBe("");
  });
});

describe("코어 사본", () => {
  test("activeMentionQuery — 입력란 끝의 @조각", () => {
    expect(activeMentionQuery("@")).toBe("");
    expect(activeMentionQuery("이 파일 @src/ap")).toBe("src/ap");
    expect(activeMentionQuery("줄\n@a")).toBe("a");
    expect(activeMentionQuery("메일 a@b")).toBeUndefined();
    expect(activeMentionQuery("@a 뒤에 글")).toBeUndefined();
    expect(activeMentionQuery("없음")).toBeUndefined();
  });

});

describe("첨부 바이트", () => {
  const bytes = Uint8Array.from([0, 1, 2, 250, 255, 128]);

  test("base64 왕복 — 큰 것도", () => {
    expect(bytesFromBase64(base64FromBytes(bytes))).toEqual(bytes);
    const big = new Uint8Array(100_000).map((_, index) => index % 251);
    expect(bytesFromBase64(base64FromBytes(big))).toEqual(big);
  });

  test("선 위의 여러 꼴을 받는다", () => {
    expect(bytesFromWire(base64FromBytes(bytes))).toEqual(bytes);
    expect(bytesFromWire([...bytes])).toEqual(bytes);
    expect(bytesFromWire(JSON.parse(JSON.stringify(bytes)))).toEqual(bytes);
    expect(bytesFromWire(bytes)).toBe(bytes);
    expect(bytesFromWire(null)).toEqual(new Uint8Array());
  });
});
