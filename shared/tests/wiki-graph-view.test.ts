import { describe, expect, test } from "bun:test";
import {
  DEFAULT_WIKI_GRAPH_SETTINGS, MAX_SCALE, MIN_SCALE, arrowAlphaAt, clampScale, ease, forcesOf, labelFontSize, nodeScaleAt, nodeSize,
  nodeWeights, parseWikiGraphSettings, textAlphaAt, wheelZoomFactor,
} from "../wiki/graph-view.ts";

describe("그래프 설정", () => {
  test("기본값은 옵시디언의 graph.json 기본값과 같다", () => {
    expect(DEFAULT_WIKI_GRAPH_SETTINGS).toEqual({
      search: "", hideUnresolved: false, showOrphans: true,
      showArrow: false, textFadeMultiplier: 0, nodeSizeMultiplier: 1, lineSizeMultiplier: 1,
      centerStrength: expect.closeTo(0.518713248970312, 12), repelStrength: 10, linkStrength: 1, linkDistance: 250,
    });
  });

  test("슬라이더 값 → 힘: 중심·링크는 지수 곡선, 반발은 세제곱, 거리는 그대로", () => {
    const forces = forcesOf(DEFAULT_WIKI_GRAPH_SETTINGS);
    expect(forces.centerStrength).toBeCloseTo(0.1, 12);
    expect(forces).toMatchObject({ repelStrength: 1000, linkStrength: 1, linkDistance: 250 });
    const edges = forcesOf({ centerStrength: 0, repelStrength: 20, linkStrength: 0.5, linkDistance: 30 });
    expect(edges.centerStrength).toBe(0);
    expect(edges.repelStrength).toBe(8000);
    expect(edges.linkStrength).toBeCloseTo((0.1 - 0.01) / 0.99, 12);
  });

  test("저장된 값 — 범위를 넘으면 자르고, 깨진 값은 기본으로, 모르는 키는 버린다", () => {
    const parsed = parseWikiGraphSettings({ repelStrength: 99, linkDistance: "x", textFadeMultiplier: -9, search: 3, showArrow: true, legacy: 1 });
    expect(parsed).toEqual({ ...DEFAULT_WIKI_GRAPH_SETTINGS, repelStrength: 20, textFadeMultiplier: -3, showArrow: true });
    expect(parseWikiGraphSettings(null)).toEqual(DEFAULT_WIKI_GRAPH_SETTINGS);
    expect(parseWikiGraphSettings("깨진 값")).toEqual(DEFAULT_WIKI_GRAPH_SETTINGS);
  });
});

describe("그래프 그리기 수치", () => {
  test("노드 무게 — 나가는 링크 + 들어오는 링크, 서로 건 쌍은 양쪽에 2", () => {
    expect(nodeWeights(3, [{ source: 0, target: 1, mutual: true }, { source: 2, target: 0 }])).toEqual([3, 2, 1]);
    expect(nodeWeights(1, [{ source: 0, target: 5 }])).toEqual([0]);
  });

  test("노드 크기 — 3·√(무게+1) 을 8~30 으로 자르고 배수를 곱한다", () => {
    expect(nodeSize(0, 1)).toBe(8);
    expect(nodeSize(6, 1)).toBe(8);
    expect(nodeSize(15, 1)).toBe(12);
    expect(nodeSize(99, 1)).toBe(30);
    expect(nodeSize(10_000, 1)).toBe(30);
    expect(nodeSize(15, 2.5)).toBe(30);
  });

  test("노드·글자는 √배율 로만 커진다", () => {
    expect(nodeScaleAt(1)).toBe(1);
    expect(nodeScaleAt(4)).toBe(0.5);
    expect(8 * nodeScaleAt(4) * 4).toBe(16);
    expect(labelFontSize(8)).toBe(16);
    expect(labelFontSize(30)).toBe(21.5);
  });

  test("라벨은 배율 0.5 아래에서 사라지고 1 에서 다 보인다 — 임계값 1 마다 두 배 줌이 든다", () => {
    expect(textAlphaAt(0.5, 0)).toBe(0);
    expect(textAlphaAt(0.25, 0)).toBe(0);
    expect(textAlphaAt(1, 0)).toBe(1);
    expect(textAlphaAt(8, 0)).toBe(1);
    expect(textAlphaAt(Math.SQRT1_2, 0)).toBeCloseTo(0.5, 12);
    expect(textAlphaAt(1, 1)).toBe(0);
    expect(textAlphaAt(2, 1)).toBe(1);
    expect(textAlphaAt(0.25, -3)).toBe(1);
  });

  test("화살표는 배율 0.3 아래에서 그리지 않는다", () => {
    expect(arrowAlphaAt(0.3)).toBe(0);
    expect(arrowAlphaAt(0.55)).toBeCloseTo(0.5, 12);
    expect(arrowAlphaAt(0.8)).toBe(1);
  });

  test("값은 프레임마다 목표로 10% 다가간다 — 줌은 15%", () => {
    expect(ease(0, 1)).toBeCloseTo(0.1, 12);
    expect(ease(1, 0.2)).toBeCloseTo(0.92, 12);
    expect(ease(1, 2, 0.85)).toBeCloseTo(1.15, 12);
  });

  test("휠 한 칸에 1.5배, 배율은 1/128 ~ 8", () => {
    expect(wheelZoomFactor(-120, 0)).toBeCloseTo(1.5, 12);
    expect(wheelZoomFactor(120, 0)).toBeCloseTo(1 / 1.5, 12);
    expect(wheelZoomFactor(-3, 1)).toBeCloseTo(1.5, 12);
    expect(clampScale(100)).toBe(MAX_SCALE);
    expect(clampScale(0)).toBe(MIN_SCALE);
    expect(MAX_SCALE).toBe(8);
    expect(MIN_SCALE).toBe(1 / 128);
  });
});
