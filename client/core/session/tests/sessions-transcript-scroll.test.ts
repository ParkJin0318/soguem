import { describe, expect, test } from "bun:test";
import type { VirtualItem } from "@tanstack/react-virtual";
import { BOTTOM_SLACK, followsBottom, recallScroll, rememberScroll, restoredTop, type TranscriptScroll } from "../transcript-scroll.ts";

const VIEWPORT = 604;

describe("바닥을 따라갈지", () => {
  test("바닥에 닿았으면 따라간다 — 놓고 있었어도", () => {
    const atBottom = { top: 1000, height: 1000 + VIEWPORT, viewport: VIEWPORT };
    expect(followsBottom(false, 400, atBottom)).toBe(true);
    expect(followsBottom(false, 400, { ...atBottom, top: atBottom.top - BOTTOM_SLACK })).toBe(true);
  });

  test("위로 움직여 바닥을 떠나면 놓는다", () => {
    expect(followsBottom(true, 1000, { top: 1000 - BOTTOM_SLACK - 1, height: 1000 + VIEWPORT, viewport: VIEWPORT })).toBe(false);
  });

  test("영역이 먼저 늘어 바닥에서 멀어진 것은 사람이 떠난 것이 아니다", () => {
    const grown = { top: 23930, height: 24955, viewport: VIEWPORT };
    expect(grown.height - grown.top - grown.viewport).toBeGreaterThan(BOTTOM_SLACK);
    expect(followsBottom(true, 23746, grown)).toBe(true);
    expect(followsBottom(true, grown.top, grown)).toBe(true);
  });

  test("놓은 채 아래로 움직여도 바닥에 닿기 전에는 놓은 채다", () => {
    expect(followsBottom(false, 200, { top: 500, height: 5000, viewport: VIEWPORT })).toBe(false);
  });
});

function measured(sizes: Record<string, number>): VirtualItem[] {
  return Object.entries(sizes).map(([key, size], index) => ({ key, index, start: 0, size, end: size, lane: 0 }));
}

function place(scroll: TranscriptScroll, rows: readonly (readonly [string, number])[], margin = 24): number {
  return restoredTop(scroll, rows.length, (index) => rows[index]![0], (index) => rows[index]![1], margin);
}

describe("돌아와서 설 자리", () => {
  const rows = [["a", 100], ["b", 100], ["c", 100], ["d", 100]] as const;

  test("걸쳐 있던 행 앞의 높이를 더한다 — 잰 행은 잰 높이로, 아닌 행은 어림으로", () => {
    const scroll: TranscriptScroll = { pinned: false, top: 9999, anchor: { key: "c", offset: 30 }, measured: measured({ a: 250, c: 400 }) };
    expect(place(scroll, rows)).toBe(24 + 250 + 100 + 30);
  });

  test("앞의 행이 사라져도 같은 행에 선다", () => {
    const scroll: TranscriptScroll = { pinned: false, top: 9999, anchor: { key: "c", offset: 30 }, measured: measured({ a: 250, b: 80, c: 400 }) };
    expect(place(scroll, rows)).toBe(24 + 250 + 80 + 30);
    expect(place(scroll, rows.filter(([key]) => key !== "a"))).toBe(24 + 80 + 30);
  });

  test("행이 짧아졌으면 그 행을 넘어가지 않는다", () => {
    const scroll: TranscriptScroll = { pinned: false, top: 9999, anchor: { key: "b", offset: 500 }, measured: measured({ a: 100 }) };
    expect(place(scroll, [["a", 100], ["b", 30], ["c", 100]])).toBe(24 + 100 + 30);
  });

  test("맨 위 여백에 서 있었으면 맨 위다", () => {
    const scroll: TranscriptScroll = { pinned: false, top: 10, anchor: { key: "a", offset: 10 - 24 }, measured: [] };
    expect(place(scroll, rows)).toBe(10);
    expect(place({ ...scroll, anchor: { key: "a", offset: -40 } }, rows)).toBe(0);
  });

  test("그 행이 없으면 떠날 때의 위치를 그대로 쓴다", () => {
    const scroll: TranscriptScroll = { pinned: false, top: 777, anchor: { key: "gone", offset: 30 }, measured: measured({ a: 250 }) };
    expect(place(scroll, rows)).toBe(777);
    expect(place({ pinned: false, top: 777, measured: [] }, rows)).toBe(777);
  });
});

describe("자리 기억", () => {
  const scroll = (top: number): TranscriptScroll => ({ pinned: false, top, measured: [] });

  test("남긴 적 없는 대화는 없다", () => {
    expect(recallScroll("scroll-test:none")).toBeUndefined();
  });

  test("마지막에 남긴 자리를 돌려준다", () => {
    rememberScroll("scroll-test:one", scroll(10));
    rememberScroll("scroll-test:one", scroll(20));
    expect(recallScroll("scroll-test:one")?.top).toBe(20);
  });

  test("오래 안 본 대화부터 잊는다 — 다시 남기면 새것이 된다", () => {
    rememberScroll("scroll-test:first", scroll(1));
    rememberScroll("scroll-test:second", scroll(2));
    rememberScroll("scroll-test:first", scroll(3));
    for (let index = 0; index < 31; index += 1) rememberScroll(`scroll-test:fill-${index}`, scroll(index));
    expect(recallScroll("scroll-test:second")).toBeUndefined();
    expect(recallScroll("scroll-test:first")?.top).toBe(3);
    rememberScroll("scroll-test:fill-last", scroll(0));
    expect(recallScroll("scroll-test:first")).toBeUndefined();
  });
});
