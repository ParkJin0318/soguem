import { describe, expect, test } from "bun:test";
import type { TranscriptSegment } from "../meeting.ts";
import type { AudioNormalizing, Transcribing } from "../ports.ts";
import { LocalTranscriptionPipeline, TranscriptGarbage } from "../transcription.ts";
import { FakeProbe, seg } from "./fakes.ts";

class ScriptedTranscriber implements Transcribing {
  calls: string[] = [];
  clipCalls: string[] = [];
  constructor(private readonly first: TranscriptSegment[], private readonly clips: TranscriptSegment[] = []) {}
  async transcribe(path: string): Promise<TranscriptSegment[]> {
    this.calls.push(path);
    return this.first;
  }
  async transcribeClips(path: string): Promise<TranscriptSegment[]> {
    this.clipCalls.push(path);
    return this.clips;
  }
}

class FakeNormalizer implements AudioNormalizing {
  discarded: string[] = [];
  constructor(private readonly failing: string[] = []) {}
  async normalize(path: string): Promise<string> {
    if (this.failing.includes(path)) throw new Error("ffmpeg 없음");
    return `${path}.norm.wav`;
  }
  discard(path: string): void {
    this.discarded.push(path);
  }
}

describe("TranscriptGarbage", () => {
  test("같은 말이 도는 줄·글자가 없는 줄은 알아볼 수 없다", () => {
    expect(TranscriptGarbage.isGarbage("c-A, A, A, A, A, A, A")).toBe(true);
    expect(TranscriptGarbage.isGarbage("감사합니다감사합니다감사합니다감사합니다감사합니다감사합니다감사합니다")).toBe(true);
    expect(TranscriptGarbage.isGarbage("... ... ...")).toBe(true);
    expect(TranscriptGarbage.isGarbage("아아아아아아아아")).toBe(true);
  });

  test("짧은 맞장구와 보통 문장은 그대로다", () => {
    expect(TranscriptGarbage.isGarbage("네 네 네")).toBe(false);
    expect(TranscriptGarbage.isGarbage("1, 2, 3, 4, 5, 6 순서로 갑니다")).toBe(false);
    expect(TranscriptGarbage.isGarbage("다음 주까지 스펙 정리하겠습니다")).toBe(false);
    expect(TranscriptGarbage.isGarbage("")).toBe(false);
  });
});

describe("LocalTranscriptionPipeline — 품질", () => {
  test("알아볼 수 없는 줄이 덮던 시간은 빈 구간으로 세고 2패스가 다시 채운다", async () => {
    const transcriber = new ScriptedTranscriber(
      [seg(0, 5, "시작하겠습니다"), seg(5, 35, "c-A, A, A, A, A, A, A"), seg(35, 40, "마치겠습니다")],
      [seg(10, 20, "중간에 한 말")],
    );
    const pipeline = new LocalTranscriptionPipeline({ transcriber, probe: new FakeProbe(false, 40) });
    const result = await pipeline.run({ mixed: "/r/m.m4a" });
    expect(result.segments.map((segment) => segment.text)).toEqual(["시작하겠습니다", "중간에 한 말", "마치겠습니다"]);
    expect(transcriber.clipCalls).toEqual(["/r/m.m4a"]);
    expect(result.diarizationNote).toContain("알아볼 수 없는 1줄을 빈 구간으로 치고 다시 전사했습니다.");
    expect(result.coverage?.gaps).toEqual([{ start: 20, end: 35 }]);
  });

  test("음량을 맞추면 사본으로 전사하고 끝나면 사본을 지운다 — 화자 구분은 원본으로", async () => {
    const transcriber = new ScriptedTranscriber([seg(0, 5, "안녕하세요")]);
    const normalizer = new FakeNormalizer();
    const pipeline = new LocalTranscriptionPipeline({ transcriber, probe: new FakeProbe(false, 5), normalizer });
    const result = await pipeline.run({ mixed: "/r/m.m4a", mic: "/r/m-mic.m4a", normalize: true });
    expect(transcriber.calls).toEqual(["/r/m.m4a.norm.wav"]);
    expect(normalizer.discarded.sort()).toEqual(["/r/m-mic.m4a.norm.wav", "/r/m.m4a.norm.wav"]);
    expect(result.diarizationNote).toContain("음량을 고르게 맞춘 사본으로 전사했습니다.");
  });

  test("사본을 못 만들면 원본으로 전사하고 까닭을 남긴다", async () => {
    const transcriber = new ScriptedTranscriber([seg(0, 5, "안녕하세요")]);
    const pipeline = new LocalTranscriptionPipeline({ transcriber, probe: new FakeProbe(false, 5), normalizer: new FakeNormalizer(["/r/m.m4a"]) });
    const result = await pipeline.run({ mixed: "/r/m.m4a", normalize: true });
    expect(transcriber.calls).toEqual(["/r/m.m4a"]);
    expect(result.diarizationNote).toContain("m.m4a의 음량을 맞추지 못해 원본으로 전사했습니다: ffmpeg 없음.");
  });
});
