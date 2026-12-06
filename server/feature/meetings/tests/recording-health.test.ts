import { describe, expect, test } from "bun:test";
import { recordingHealth } from "../module/presentation.ts";
import { RecordingHealthMonitor, SOUND_HOLD_SECONDS, STALL_SECONDS } from "../module/recording-health.ts";

function make() {
  let now = 1_000_000;
  let ticker: (() => void) | undefined;
  let changes = 0;
  const monitor = new RecordingHealthMonitor({
    onChange: () => { changes += 1; },
    now: () => now,
    every: (callback) => {
      ticker = callback;
      return () => { ticker = undefined; };
    },
  });
  return {
    monitor,
    changes: () => changes,
    ticking: () => ticker !== undefined,
    pass(seconds: number, feed?: { mic: number; system?: number }) {
      for (let elapsed = 0; elapsed < seconds * 10; elapsed += 1) {
        now += 100;
        if (feed !== undefined) monitor.sample(feed);
        if ((elapsed + 1) % 10 === 0) ticker?.();
      }
    },
    sleep(seconds: number) {
      now += seconds * 1000;
    },
    tick: () => ticker?.(),
  };
}

describe("RecordingHealthMonitor", () => {
  test("돌기 전에는 판정이 없고, 시작하면 정상·조용함에서 출발한다", () => {
    const h = make();
    expect(h.monitor.state).toBeUndefined();
    h.monitor.sample({ mic: 0.5 });
    expect(h.monitor.state).toBeUndefined();

    h.monitor.start();
    expect(h.monitor.state).toEqual({ condition: "ok", micActive: false });
    expect(h.changes()).toBe(1);
  });

  test("소리가 난 트랙은 한동안 「들어옴」으로 남고, 조용한 채 그 시간이 지나면 조용함이 된다", () => {
    const h = make();
    h.monitor.start();
    h.monitor.sample({ mic: 0.4, system: 0 });
    expect(h.monitor.state).toEqual({ condition: "ok", micActive: true, systemActive: false });

    h.pass(SOUND_HOLD_SECONDS - 1, { mic: 0, system: 0 });
    expect(h.monitor.state!.micActive).toBe(true);
    h.pass(1, { mic: 0, system: 0 });
    expect(h.monitor.state).toEqual({ condition: "ok", micActive: false, systemActive: false });

    h.monitor.sample({ mic: 0, system: 0.2 });
    expect(h.monitor.state).toEqual({ condition: "ok", micActive: false, systemActive: true });
  });

  test("시스템 트랙은 녹음기가 그 레벨을 재서 보낼 때만 싣는다", () => {
    const h = make();
    h.monitor.start();
    h.pass(2, { mic: 0.3 });
    expect(h.monitor.state).toEqual({ condition: "ok", micActive: true });
  });

  test("판정이 그대로면 표본이 아무리 와도 알리지 않는다", () => {
    const h = make();
    h.monitor.start();
    h.pass(3, { mic: 0.3, system: 0.3 });
    expect(h.changes()).toBe(2);
  });

  test("표본이 멎으면 마이크 입력이 끊긴 것이고, 다시 오면 풀린다", () => {
    const h = make();
    h.monitor.start();
    h.pass(2, { mic: 0.3 });
    h.pass(STALL_SECONDS - 1);
    expect(h.monitor.state!.condition).toBe("ok");
    h.pass(1);
    expect(h.monitor.state!.condition).toBe("micLost");

    h.monitor.sample({ mic: 0 });
    expect(h.monitor.state!.condition).toBe("ok");
  });

  test("녹음기가 마이크를 포기하면 끊김이 포기로 바뀌고, 다시 시도하면 끊김으로, 표본이 오면 정상으로 돌아간다", () => {
    const h = make();
    h.monitor.start();
    h.pass(1, { mic: 0 });
    h.pass(STALL_SECONDS + 1);
    h.monitor.micGaveUp();
    expect(h.monitor.state!.condition).toBe("micGaveUp");
    h.pass(3);
    expect(h.monitor.state!.condition).toBe("micGaveUp");
    h.monitor.retrying();
    expect(h.monitor.state!.condition).toBe("micLost");
    h.monitor.micGaveUp();
    h.pass(1, { mic: 0 });
    expect(h.monitor.state!.condition).toBe("ok");
    h.monitor.micGaveUp();
    h.monitor.stop();
    h.monitor.start();
    h.pass(STALL_SECONDS + 1);
    expect(h.monitor.state!.condition).toBe("micLost");
  });

  test("조용한 것은 끊긴 것이 아니다 — 0 인 표본이 오는 한 정상이다", () => {
    const h = make();
    h.monitor.start();
    h.pass(STALL_SECONDS * 4, { mic: 0, system: 0 });
    expect(h.monitor.state).toEqual({ condition: "ok", micActive: false, systemActive: false });
  });

  test("첫 표본이 끝내 오지 않아도 끊긴 것으로 읽는다", () => {
    const h = make();
    h.monitor.start();
    h.pass(STALL_SECONDS);
    expect(h.monitor.state!.condition).toBe("micLost");
  });

  test("프로세스가 잠들었다 깬 사이의 공백은 끊긴 것으로 치지 않는다", () => {
    const h = make();
    h.monitor.start();
    h.pass(2, { mic: 0.3 });
    h.sleep(600);
    h.tick();
    expect(h.monitor.state!.condition).toBe("ok");
    h.pass(STALL_SECONDS);
    expect(h.monitor.state!.condition).toBe("micLost");
  });

  test("녹음기가 죽으면 되살아나지 않는다 — 뒤늦은 표본도 틱도 판정을 바꾸지 않는다", () => {
    const h = make();
    h.monitor.start();
    h.pass(1, { mic: 0.3 });
    h.monitor.interrupted();
    expect(h.monitor.state!.condition).toBe("interrupted");
    expect(h.ticking()).toBe(false);

    const changes = h.changes();
    h.monitor.sample({ mic: 0.5 });
    h.monitor.interrupted();
    expect(h.monitor.state!.condition).toBe("interrupted");
    expect(h.changes()).toBe(changes);
  });

  test("멈추면 판정을 비우고 틱을 거둔다. 다시 시작하면 지난 녹음의 판정을 물려받지 않는다", () => {
    const h = make();
    h.monitor.start();
    h.pass(1, { mic: 0.3, system: 0.3 });
    h.monitor.interrupted();
    h.monitor.stop();
    expect(h.monitor.state).toBeUndefined();
    expect(h.ticking()).toBe(false);
    const changes = h.changes();
    h.monitor.stop();
    expect(h.changes()).toBe(changes);

    h.monitor.start();
    expect(h.monitor.state).toEqual({ condition: "ok", micActive: false });
    expect(h.ticking()).toBe(true);
  });
});

describe("recordingHealth — 문구", () => {
  const quiet = { condition: "ok", micActive: false, systemActive: false } as const;

  test("단계가 먼저다 — 녹음 중이 아니면 없고, 준비·마무리에는 트랙이 없다", () => {
    expect(recordingHealth("idle", quiet)).toBeUndefined();
    expect(recordingHealth("starting", undefined)).toEqual({ level: "ok", label: "녹음을 준비하고 있습니다", brief: "준비 중", tracks: [] });
    expect(recordingHealth("finishing", quiet)).toEqual({ level: "ok", label: "녹음을 마무리하고 있습니다", brief: "마무리 중", tracks: [] });
  });

  test("정상일 때는 트랙마다 소리가 들어오는지를 싣는다 — 조용한 것도 정상이다", () => {
    expect(recordingHealth("recording", { condition: "ok", micActive: true, systemActive: false })).toEqual({
      level: "ok", label: "정상적으로 녹음하고 있습니다",
      tracks: [
        { name: "마이크", state: "active", label: "소리 들어옴" },
        { name: "상대 소리", state: "quiet", label: "조용함" },
      ],
    });
    expect(recordingHealth("recording", { condition: "ok", micActive: false })!.tracks)
      .toEqual([{ name: "마이크", state: "quiet", label: "조용함" }]);
  });

  test("마이크가 끊기면 오류이고 할 일을 함께 말한다. 상대 소리는 그대로 보인다", () => {
    const lost = recordingHealth("recording", { condition: "micLost", micActive: true, systemActive: true })!;
    expect(lost.level).toBe("error");
    expect(lost.label).toBe("마이크 입력이 끊겼습니다");
    expect(lost.detail).toContain(`${STALL_SECONDS}초`);
    expect(lost.tracks).toEqual([
      { name: "마이크", state: "lost", label: "끊김" },
      { name: "상대 소리", state: "active", label: "소리 들어옴" },
    ]);
  });

  test("마이크를 포기하면 오류이고 [다시 시도]를 붙인다. 끊김에는 붙이지 않는다", () => {
    const gaveUp = recordingHealth("recording", { condition: "micGaveUp", micActive: false, systemActive: true })!;
    expect(gaveUp).toMatchObject({ level: "error", label: "마이크 녹음을 포기합니다", retryMic: true });
    expect(gaveUp.tracks.map((item) => item.state)).toEqual(["lost", "active"]);
    expect(recordingHealth("recording", { condition: "micLost", micActive: false })!.retryMic).toBeUndefined();
  });

  test("오류는 일시 중지보다 앞선다", () => {
    expect(recordingHealth("paused", quiet)).toEqual({ level: "ok", label: "일시 중지했습니다", brief: "일시 중지", tracks: [] });
    expect(recordingHealth("paused", { condition: "interrupted", micActive: false })).toMatchObject({
      level: "error", label: "녹음이 중단되었습니다", tracks: [],
    });
    expect(recordingHealth("paused", { condition: "micLost", micActive: false })!.level).toBe("error");
  });

  test("레벨을 주지 않는 녹음기는 돌고 있다는 것까지만 말한다", () => {
    expect(recordingHealth("recording", undefined)).toEqual({ level: "ok", label: "녹음하고 있습니다", tracks: [] });
  });

  test("짧은 말은 녹음이 돌지 않는 단계에만 싣는다 — 도는 동안은 레벨 막대가, 문제일 때는 문구가 그 자리에 선다", () => {
    expect(recordingHealth("recording", { condition: "ok", micActive: true })!.brief).toBeUndefined();
    expect(recordingHealth("recording", { condition: "micLost", micActive: false })!.brief).toBeUndefined();
    expect(recordingHealth("paused", { condition: "interrupted", micActive: false })!.brief).toBeUndefined();
  });
});
