import { describe, expect, test } from "bun:test";
import type { CliCall } from "../../../../../shared/protocol/daemon.ts";
import { withCall } from "../core/call.ts";
import { Lane } from "../core/lane.ts";

function call(signal = new AbortController().signal): { call: CliCall; lines: string[] } {
  const lines: string[] = [];
  return { call: { log: (text) => lines.push(text), signal }, lines };
}

function gate(): { done: Promise<void>; open(): void } {
  let open = (): void => {};
  const done = new Promise<void>((resolve) => (open = resolve));
  return { done, open };
}

describe("Lane", () => {
  test("자리가 차면 차례대로 기다리고, 기다린다는 것을 그 호출의 진행 줄로 알린다", async () => {
    const lane = new Lane("추출", 1);
    const order: string[] = [];
    const first = gate();
    const a = call();
    const b = call();
    const runA = withCall(a.call, () => lane.run(async () => { order.push("a 시작"); await first.done; order.push("a 끝"); }));
    const runB = withCall(b.call, () => lane.run(async () => { order.push("b 시작"); }));
    await Promise.resolve();
    expect(lane.load).toEqual({ running: 1, waiting: 1 });
    expect(a.lines).toEqual([]);
    expect(b.lines).toEqual(["추출: 앞선 1건이 끝나기를 기다립니다"]);
    first.open();
    await Promise.all([runA, runB]);
    expect(order).toEqual(["a 시작", "a 끝", "b 시작"]);
    expect(lane.load).toEqual({ running: 0, waiting: 0 });
  });

  test("기다리다 끊긴 호출은 줄에서 빠지고 뒤의 호출이 그 자리를 받는다", async () => {
    const lane = new Lane("wiki extract", 1);
    const first = gate();
    const quit = new AbortController();
    const ran: string[] = [];
    const runA = lane.run(async () => { await first.done; ran.push("a"); });
    const runB = withCall(call(quit.signal).call, () => lane.run(async () => { ran.push("b"); }, quit.signal));
    const runC = lane.run(async () => { ran.push("c"); });
    quit.abort();
    await expect(runB).rejects.toThrow("차례를 기다리다 끊겼습니다");
    expect(lane.load).toEqual({ running: 1, waiting: 1 });
    first.open();
    await Promise.all([runA, runC]);
    expect(ran).toEqual(["a", "c"]);
  });

  test("일이 던져도 자리를 돌려준다", async () => {
    const lane = new Lane("전사", 1);
    await expect(lane.run(async () => { throw new Error("모델 없음"); })).rejects.toThrow("모델 없음");
    await lane.run(async () => {});
    expect(lane.load).toEqual({ running: 0, waiting: 0 });
  });

  test("상한까지는 기다리지 않고 같이 돈다", async () => {
    const lane = new Lane("둘", 2);
    const first = gate();
    const a = lane.run(() => first.done);
    const b = lane.run(() => first.done);
    expect(lane.load).toEqual({ running: 2, waiting: 0 });
    first.open();
    await Promise.all([a, b]);
  });

  test("이미 끊긴 호출은 줄을 서지 않는다", async () => {
    const quit = new AbortController();
    quit.abort();
    await expect(new Lane("추출").run(async () => "돌았다", quit.signal)).rejects.toThrow("차례를 기다리기 전에 끊겼습니다");
  });
});
