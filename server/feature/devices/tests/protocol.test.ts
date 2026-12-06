import { describe, expect, test } from "bun:test";
import { ProtoMessage, ProtoWriter } from "../protobuf.ts";
import { GrpcFrameReader } from "../emulator-grpc.ts";
import { avcCodec, decodeScreenFrame, parseScreenInput, rgbFrame, rgbToRgba, screenFrame, ScreenTag } from "../../../../shared/devices/screen.ts";

describe("protobuf", () => {
  test("짓고 읽으면 같은 값이다 — 중첩·반복·글·음수", () => {
    const touch = (x: number) => new ProtoWriter().varint(1, x).varint(2, 20).varint(4, 1);
    const bytes = new ProtoWriter().message(1, touch(10)).message(1, touch(300)).varint(2, -1).string(5, "한글 text").finish();
    const message = ProtoMessage.decode(bytes);
    expect(message.messages(1).map((entry) => [entry.int(1), entry.int(2), entry.int(4)])).toEqual([[10, 20, 1], [300, 20, 1]]);
    expect(message.int(2)).toBe(-1);
    expect(message.string(5)).toBe("한글 text");
    expect(message.int(9)).toBe(0);
    expect(message.bytes(9).length).toBe(0);
  });

  test("필드 번호와 varint 를 규격대로 쓴다 — ImageFormat{format:2, width:540}", () => {
    expect([...new ProtoWriter().varint(1, 2).varint(3, 540).finish()]).toEqual([0x08, 0x02, 0x18, 0x9c, 0x04]);
  });

  test("잘린 메시지는 던진다", () => {
    expect(() => ProtoMessage.decode(Uint8Array.from([0x22, 0x05, 0x01]))).toThrow();
  });
});

describe("gRPC 틀", () => {
  const frame = (payload: number[]) => {
    const out = new Uint8Array(payload.length + 5);
    new DataView(out.buffer).setUint32(1, payload.length);
    out.set(payload, 5);
    return out;
  };

  test("조각이 틀 경계와 어긋나 와도 메시지를 온전히 떼어 낸다", () => {
    const stream = new Uint8Array([...frame([1, 2, 3]), ...frame([]), ...frame([9, 8, 7, 6])]);
    const reader = new GrpcFrameReader();
    const messages: number[][] = [];
    let offset = 0;
    for (const size of [1, 4, 2, 7, 100]) {
      reader.push(stream.subarray(offset, offset + size), (message) => messages.push([...message]));
      offset += size;
    }
    expect(messages).toEqual([[1, 2, 3], [], [9, 8, 7, 6]]);
  });
});

describe("화면 흐름 형식", () => {
  test("RGB 프레임은 크기를 앞에 싣고 그대로 풀린다", () => {
    const pixels = Uint8Array.from({ length: 2 * 3 * 3 }, (_, index) => index);
    const decoded = decodeScreenFrame(rgbFrame(2, 3, pixels));
    expect(decoded).toEqual({ kind: "rgb", width: 2, height: 3, pixels });
    expect(decodeScreenFrame(rgbFrame(3, 3, pixels))).toBeNull();
  });

  test("avcC 에서 WebCodecs 코덱 이름을 짓는다", () => {
    const description = Uint8Array.from([0x01, 0x64, 0x00, 0x1f, 0xff, 0xe1]);
    expect(avcCodec(description)).toBe("avc1.64001f");
    expect(decodeScreenFrame(screenFrame(ScreenTag.config, description))).toMatchObject({ kind: "config", codec: "avc1.64001f" });
    expect(avcCodec(Uint8Array.from([0x02, 0x64]))).toBeNull();
    expect(decodeScreenFrame(screenFrame(ScreenTag.delta, Uint8Array.from([5])))).toEqual({ kind: "delta", data: Uint8Array.from([5]) });
    expect(decodeScreenFrame(Uint8Array.from([0x7f, 1]))).toBeNull();
  });

  test("RGB 를 RGBA 로 펼치고 맞는 버퍼는 다시 쓴다", () => {
    const first = rgbToRgba(Uint8Array.from([1, 2, 3, 4, 5, 6]));
    expect([...first]).toEqual([1, 2, 3, 255, 4, 5, 6, 255]);
    expect(rgbToRgba(Uint8Array.from([7, 8, 9, 1, 1, 1]), first)).toBe(first);
  });

  test("입력은 모양을 검사한다 — 좌표는 0~1, 모르는 버튼과 종류는 버린다", () => {
    expect(parseScreenInput(JSON.stringify({ type: "touch", phase: "down", x: 0.5, y: 0.25 }))).toEqual({ type: "touch", phase: "down", x: 0.5, y: 0.25 });
    expect(parseScreenInput(JSON.stringify({ type: "touch", phase: "down", x: 1.5, y: 0 }))).toBeNull();
    expect(parseScreenInput(JSON.stringify({ type: "button", button: "siri" }))).toBeNull();
    expect(parseScreenInput(JSON.stringify({ type: "key", key: "a", code: "KeyA", modifiers: ["shift"] }))).toMatchObject({ type: "key" });
    expect(parseScreenInput("{")).toBeNull();
    expect(parseScreenInput(JSON.stringify({ type: "eval", code: "x" }))).toBeNull();
  });
});
