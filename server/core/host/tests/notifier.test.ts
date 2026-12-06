import { describe, expect, test } from "bun:test";
import { AppNotifier } from "../notifier.ts";
import type { NotificationEvent } from "../../../../shared/protocol/app.ts";

function recorder() {
  const emitted: { topic: string; value: NotificationEvent }[] = [];
  let reloads = 0;
  const notifier = new AppNotifier({
    emit: (topic, value) => { emitted.push({ topic, value: value as NotificationEvent }); },
    reload: () => { reloads += 1; },
  });
  return { notifier, emitted, reloads: () => reloads };
}

describe("AppNotifier", () => {
  test("실행 알림은 본문이 완결된 문장이라 제목은 종류 표시뿐이다", async () => {
    const { notifier, emitted, reloads } = recorder();
    await notifier.notice("미팅 정리가 끝났습니다.");
    expect(emitted).toEqual([{ topic: "notification", value: { kind: "notice", title: "실행 알림", body: "미팅 정리가 끝났습니다." } }]);
    expect(reloads()).toBe(1);
  });

  test("세션 알림은 세션 탭의 그 세션을 가리킨다", () => {
    const { notifier, emitted, reloads } = recorder();
    notifier.sessionAttention({ title: "응답 완료", body: "로그 정리 — 정리했습니다", sessionID: "s1" });
    notifier.sessionAttention({ title: "권한 요청", body: "배포 준비 — Bash 사용을 허락해 주십시오", sessionID: "s2" });
    expect(emitted.map((entry) => entry.value)).toEqual([
      { kind: "session", title: "응답 완료", body: "로그 정리 — 정리했습니다", sessionID: "s1", section: "session", group: "session:s1" },
      { kind: "session", title: "권한 요청", body: "배포 준비 — Bash 사용을 허락해 주십시오", sessionID: "s2", section: "session", group: "session:s2" },
    ]);
    expect(reloads()).toBe(0);
  });

  test("세션 알림을 거두면 그 세션의 묶음을 닫는 사건을 낸다", () => {
    const { notifier, emitted } = recorder();
    notifier.retractSession("s1");
    expect(emitted.map((entry) => [entry.topic, entry.value as unknown])).toEqual([["notification.retract", { group: "session:s1" }]]);
  });

  test("스냅샷 갱신이 실패해도 알림을 보낸 쪽으로 던지지 않는다", async () => {
    const notifier = new AppNotifier({ emit: () => {}, reload: () => Promise.reject(new Error("reload")) });
    await notifier.notice("알림");
    await Bun.sleep(0);
  });
});
