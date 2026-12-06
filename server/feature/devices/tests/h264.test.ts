import { describe, expect, test } from "bun:test";
import { ScreenTag, avcCodec, decodeScreenFrame } from "../../../../shared/devices/screen.ts";
import { AnnexBReader, avcConfig } from "../h264.ts";

const START = [0, 0, 0, 1];
const SPS = [0x67, 0x42, 0xc0, 0x29, 0x8d, 0x68, 0x08, 0x41];
const PPS = [0x68, 0xce, 0x01, 0xa8];
const idr = (tag: number) => [0x65, 0xb8, tag];
const slice = (tag: number, first = true) => [0x41, first ? 0x9a : 0x1a, tag];
const sei = [0x06, 0x05, 0x06];
const bytes = (...nals: number[][]) => Uint8Array.from(nals.flatMap((nal) => [...START, ...nal]));

function read(): { reader: AnnexBReader; frames: string[] } {
  const frames: string[] = [];
  const reader = new AnnexBReader((frame) => {
    const decoded = decodeScreenFrame(frame);
    if (decoded === null) frames.push("bad");
    else if (decoded.kind === "config") frames.push(`config:${decoded.codec}`);
    else if (decoded.kind === "key" || decoded.kind === "delta") {
      const tags: number[] = [];
      for (let at = 0; at < decoded.data.length;) {
        const length = new DataView(decoded.data.buffer, decoded.data.byteOffset + at, 4).getUint32(0);
        tags.push(decoded.data[at + 4 + length - 1]!);
        at += 4 + length;
      }
      frames.push(`${decoded.kind}:${tags.join("+")}`);
    }
  });
  return { reader, frames };
}

describe("Annex-B → 화면 프레임", () => {
  test("SPS·PPS 를 avcC 로 내고 그림 한 장은 다음 그림의 머리가 오면 낸다. 마지막 그림은 조용해질 때 낸다", () => {
    const { reader, frames } = read();
    reader.push(bytes(SPS, PPS, idr(1), slice(2), slice(3)));
    expect(frames).toEqual(["config:avc1.42c029", "key:1", "delta:2"]);
    reader.flush();
    expect(frames).toEqual(["config:avc1.42c029", "key:1", "delta:2", "delta:3"]);
    expect(reader.pictures).toBe(3);
  });

  test("조각 경계가 시작 부호·NAL 어디에 걸려도 같은 프레임이 나온다", () => {
    const stream = bytes(SPS, PPS, sei, idr(1), slice(2), slice(3, false), slice(4));
    const whole = read();
    whole.reader.push(stream);
    whole.reader.flush();
    for (const size of [1, 2, 3, 5, 7]) {
      const split = read();
      for (let at = 0; at < stream.length; at += size) split.reader.push(stream.subarray(at, at + size));
      split.reader.flush();
      expect(split.frames).toEqual(whole.frames);
    }
    expect(whole.frames).toEqual(["config:avc1.42c029", "key:6+1", "delta:2+3", "delta:4"]);
  });

  test("한 그림의 여러 조각(first_mb_in_slice 가 0 이 아닌 것)과 앞의 SEI 를 한 장으로 묶는다", () => {
    const { reader, frames } = read();
    reader.push(bytes(SPS, PPS, sei, idr(1), [0x65, 0x38, 2], slice(3)));
    reader.flush();
    expect(frames).toEqual(["config:avc1.42c029", "key:6+1+2", "delta:3"]);
  });

  test("같은 SPS·PPS 가 다시 오면 config 를 다시 내지 않는다", () => {
    const { reader, frames } = read();
    reader.push(bytes(SPS, PPS, idr(1), SPS, PPS, idr(2)));
    reader.flush();
    expect(frames).toEqual(["config:avc1.42c029", "key:1", "key:2"]);
  });

  test("첫 시작 부호 앞의 글은 머리 글로 모은다 — 셸이 찍은 pid", () => {
    const { reader, frames } = read();
    reader.push(new TextEncoder().encode("28604\n"));
    reader.push(bytes(SPS, PPS, idr(1)));
    reader.flush();
    expect(reader.preamble).toBe("28604\n");
    expect(frames).toEqual(["config:avc1.42c029", "key:1"]);
  });

  test("flush 뒤에 그림의 나머지가 오면 잘린 것이라 다음 키프레임까지 델타를 버린다", () => {
    const { reader, frames } = read();
    reader.push(bytes(SPS, PPS, idr(1), slice(2)));
    reader.flush();
    reader.push(Uint8Array.from([0x7f, 0x7f, ...START, ...slice(3), ...START, ...idr(4), ...START, ...slice(5)]));
    reader.flush();
    expect(frames).toEqual(["config:avc1.42c029", "key:1", "delta:2", "key:4", "delta:5"]);
  });

  test("config 전의 그림은 풀 수 없어 버린다", () => {
    const { reader, frames } = read();
    reader.push(bytes(idr(1), SPS, PPS, idr(2)));
    reader.flush();
    expect(frames).toEqual(["config:avc1.42c029", "key:2"]);
  });

  test("하이 프로파일 avcC 는 4:2:0·8비트 확장 칸을 붙인다", () => {
    const high = Uint8Array.from([0x67, 0x64, 0x00, 0x28, 0xac]);
    const config = avcConfig(high, Uint8Array.from(PPS));
    expect(avcCodec(config)).toBe("avc1.640028");
    expect([...config.slice(-4)]).toEqual([0xfd, 0xf8, 0xf8, 0]);
    expect(avcConfig(Uint8Array.from(SPS), Uint8Array.from(PPS)).length).toBe(11 + SPS.length + PPS.length);
    expect(ScreenTag.png).toBe(0x05);
  });
});
