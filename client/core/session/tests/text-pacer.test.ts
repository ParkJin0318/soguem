import { describe, expect, test } from "bun:test";
import { PACE, paceStep } from "../text-pacer.ts";

const words = (count: number): string => Array.from({ length: count }, (_, index) => `낱말${index}`).join(" ");

describe("paceStep", () => {
  test("22자 남짓을 낱말 경계에서 끊고, 밀린 글이 550ms 안에 나오게 간격을 고른다", () => {
    const text = words(40);
    const step = paceStep(text, 0);
    expect(step.end).toBeGreaterThanOrEqual(PACE.stepChars);
    expect(text[step.end]).toBe(" ");
    expect(step.wait).toBeCloseTo((PACE.targetLagMs * PACE.stepChars) / text.length, 5);
  });

  test("간격은 25~150ms 사이다", () => {
    expect(paceStep("짧은 글", 0).wait).toBe(PACE.maxStepMs);
    expect(paceStep(words(400), 0).wait).toBe(PACE.minStepMs);
  });

  test("가장 짧은 간격으로도 못 따라가면 한 걸음을 키운다", () => {
    const text = words(400);
    expect(paceStep(text, 0).end).toBeGreaterThanOrEqual(Math.ceil((text.length * PACE.minStepMs) / PACE.targetLagMs));
  });

  test("아직 덜 온 낱말은 앞 낱말 끝까지만 낸다 — 긴 덩어리는 가운데서 끊는다", () => {
    const done = "가나다라마바사아자차카타파하 가나다라마바사아자차카타파하 다음";
    expect(paceStep(done, 0).end).toBe(done.lastIndexOf(" "));
    const partial = "가나다 라마바사아자차카타파하가나다라마바사아자";
    expect(paceStep(partial, 0).end).toBe(4);
    const token = "a".repeat(120);
    expect(paceStep(token, 0).end).toBe(PACE.stepChars);
  });

  test("남은 것이 없으면 그대로, 이모지의 앞 반쪽에서 끊지 않는다", () => {
    expect(paceStep("끝", 1)).toEqual({ end: 1, wait: 0 });
    const emoji = `${"a".repeat(PACE.stepChars - 1)}😀${"b".repeat(100)}`;
    expect(paceStep(emoji, 0).end).toBe(PACE.stepChars + 1);
  });
});
