import { describe, expect, test } from "bun:test";
import type { TranscriptLine } from "../../../shared/protocol/meetings.ts";
import { elapsedSeconds, fileURL, filterTranscript, jumpIndex, playerTimeText, playingIndex, spokenCount } from "./helpers.ts";

const spoken = (index: number, start: number, text: string, speakerName?: string): TranscriptLine => ({
  kind: "spoken", index, time: "", start, seekable: start >= 0, text,
  ...(speakerName === undefined ? {} : { speaker: speakerName, speakerName }),
});
const missing = (index: number, start: number): TranscriptLine => ({ kind: "missing", index, start, label: "빈 구간" });

describe("playerTimeText", () => {
  test("재생 막대는 반올림한다", () => {
    expect(playerTimeText(59.6)).toBe("01:00");
    expect(playerTimeText(Number.NaN)).toBe("00:00");
  });
});

describe("elapsedSeconds", () => {
  const base = { meetingID: "m", title: "t", startedAt: "2026-10-01T00:00:00Z" };
  const at = (iso: string) => Date.parse(iso);

  test("끝난 일시 중지 구간을 뺀다", () => {
    expect(elapsedSeconds({ ...base, pausedSeconds: 30 }, at("2026-10-01T00:02:00Z"))).toBe(90);
  });

  test("멈춰 있는 동안에는 숫자가 선다", () => {
    const clock = { ...base, pausedSeconds: 30, pausedSince: "2026-10-01T00:02:00.000Z" };
    expect(elapsedSeconds(clock, at("2026-10-01T00:02:00Z"))).toBe(90);
    expect(elapsedSeconds(clock, at("2026-10-01T00:05:00Z"))).toBe(90);
  });

  test("시계가 어긋나도 음수가 되지 않는다", () => {
    expect(elapsedSeconds({ ...base, pausedSeconds: 0 }, at("2026-09-30T23:59:00Z"))).toBe(0);
  });
});

describe("전사 줄", () => {
  const lines = [spoken(0, 0, "위젯 범위를 정합시다", "진행자"), missing(-1, 5), spoken(1, 60, "Widget 일정은 다음 주", "상대"), spoken(2, -1, "형식 미상 줄")];

  test("검색어가 비면 빠진 구간까지 그대로", () => {
    expect(filterTranscript(lines, "  ")).toBe(lines);
    expect(spokenCount(lines)).toBe(3);
  });

  test("본문·화자 이름에서 찾고 빠진 구간은 뺀다. 대소문자를 가리지 않는다", () => {
    expect(filterTranscript(lines, "위젯").map((line) => line.index)).toEqual([0]);
    expect(filterTranscript(lines, "widget").map((line) => line.index)).toEqual([1]);
    expect(filterTranscript(lines, "상대").map((line) => line.index)).toEqual([1]);
    expect(filterTranscript(lines, "없는말")).toEqual([]);
  });

  test("재생 위치의 줄 — 시각을 모르는 줄은 건너뛴다", () => {
    expect(playingIndex(lines, 0)).toBe(0);
    expect(playingIndex(lines, 59.9)).toBe(0);
    expect(playingIndex(lines, 300)).toBe(1);
    expect(playingIndex([spoken(0, 10, "늦게 시작")], 3)).toBeUndefined();
  });

  test("타임코드 링크는 0.5초 여유를 둔다", () => {
    expect(jumpIndex(lines, 59.6)).toBe(1);
    expect(jumpIndex(lines, 59.4)).toBe(0);
  });
});

describe("fileURL", () => {
  test("공백·한글·# 을 주소에 맞게 싼다", () => {
    expect(fileURL("/Users/a/Application Support/녹음 #1.m4a"))
      .toBe("file:///Users/a/Application%20Support/%EB%85%B9%EC%9D%8C%20%231.m4a");
  });
});
