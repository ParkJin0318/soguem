import { describe, expect, test } from "bun:test";
import { imageSize } from "../core/image.ts";

const bytes = (...parts: (number[] | string)[]): Uint8Array =>
  new Uint8Array(parts.flatMap((part) => (typeof part === "string" ? [...part].map((c) => c.charCodeAt(0)) : part)));

describe("imageSize", () => {
  test("PNG는 IHDR에서 읽는다", () => {
    const png = bytes([0x89], "PNG", [0x0d, 0x0a, 0x1a, 0x0a], [0, 0, 0, 13], "IHDR", [0, 0, 0x04, 0x38], [0, 0, 0x09, 0x60]);
    expect(imageSize(png)).toEqual({ width: 1080, height: 2400 });
  });

  test("GIF는 리틀엔디언 2바이트씩이다", () => {
    expect(imageSize(bytes("GIF89a", [0x40, 0x01], [0xf0, 0x00]))).toEqual({ width: 320, height: 240 });
  });

  test("JPEG는 앞 세그먼트를 건너뛰고 SOF에서 읽는다", () => {
    const jpeg = bytes(
      [0xff, 0xd8],
      [0xff, 0xe0, 0x00, 0x04, 0x00, 0x00],
      [0xff, 0xdb, 0x00, 0x03, 0x00],
      [0xff, 0xc0, 0x00, 0x11, 0x08, 0x02, 0x58, 0x03, 0x20],
    );
    expect(imageSize(jpeg)).toEqual({ width: 800, height: 600 });
  });

  test("JPEG의 DHT(C4)는 SOF가 아니다", () => {
    const jpeg = bytes(
      [0xff, 0xd8],
      [0xff, 0xc4, 0x00, 0x09, 0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06],
      [0xff, 0xc2, 0x00, 0x11, 0x08, 0x00, 0x64, 0x00, 0xc8],
    );
    expect(imageSize(jpeg)).toEqual({ width: 200, height: 100 });
  });

  test("모르는 형식과 잘린 머리는 undefined다", () => {
    expect(imageSize(bytes("RIFF....WEBP"))).toBeUndefined();
    expect(imageSize(bytes([0x89], "PNG", [0x0d, 0x0a, 0x1a, 0x0a]))).toBeUndefined();
    expect(imageSize(bytes([0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10]))).toBeUndefined();
    expect(imageSize(new Uint8Array())).toBeUndefined();
  });
});
