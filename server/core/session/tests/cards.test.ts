import { describe, expect, test } from "bun:test";
import { cardText } from "../../../../shared/session/command-card.ts";
import { lastReplyText } from "../../../../shared/session/conversation-export.ts";
import { newConversationItem, type ConversationItem } from "../../../../shared/session/conversation-model.ts";
import { activityStats } from "../cards.ts";

const at = (year: number, month: number, day: number, hour = 12): number => new Date(year, month - 1, day, hour).getTime();

describe("활동 통계", () => {
  const now = new Date(2026, 10, 26, 15);

  test("26주를 일요일부터 오늘까지 날마다 세고 농도를 다섯 단계로 나눈다", () => {
    const stats = activityStats([
      { timestamp: at(2026, 11, 26, 9), project: "/w/alpha", sessionID: "a" },
      { timestamp: at(2026, 11, 26, 10), project: "/w/alpha", sessionID: "a" },
      { timestamp: at(2026, 11, 26, 11), project: "/w/beta", sessionID: "b" },
      { timestamp: at(2026, 11, 26, 12), project: "/w/beta", sessionID: "b" },
      { timestamp: at(2026, 11, 25), project: "/w/alpha", sessionID: "c" },
      { timestamp: at(2026, 5, 1), project: "/w/old" },
      { timestamp: at(2026, 11, 27), project: "/w/future" },
    ], now);
    const { days } = stats.heatmap;
    expect(new Date(`${days[0]!.date}T12:00:00`).getDay()).toBe(0);
    expect(days.at(-1)!.date).toBe("2026-11-26");
    expect(days).toHaveLength(25 * 7 + 5);
    expect(days.at(-1)).toMatchObject({ level: 4, label: "11월 26일 · 보낸 글 4개" });
    expect(days.at(-2)).toMatchObject({ level: 1, label: "11월 25일 · 보낸 글 1개" });
    expect(days.at(-3)).toMatchObject({ level: 0, label: "11월 24일 · 활동 없음" });
    expect(stats.heatmap.summary).toBe("지난 26주 · 활동한 날 2일 · 가장 활발했던 날 11월 26일");
    expect(stats.rows).toEqual([
      { label: "보낸 글", value: "5개" },
      { label: "활동한 날", value: `2일 / ${days.length}일` },
      { label: "가장 활발했던 날", value: "11월 26일 · 4개" },
      { label: "세션", value: "3개" },
      { label: "폴더", value: "2곳" },
    ]);
  });

  test("활동이 없으면 줄 없이 그 한 줄만 남는다", () => {
    const stats = activityStats([], now);
    expect(stats.rows).toEqual([]);
    expect(stats.heatmap.summary).toBe("지난 26주 동안 활동이 없습니다.");
    expect(stats.heatmap.days.every((day) => day.level === 0)).toBe(true);
  });
});

describe("카드의 글", () => {
  test("머리·묶음·막대·줄을 차례대로 적는다 — 보고서 복사가 이 글이다", () => {
    expect(cardText({
      command: "/usage", title: "사용량", sections: [
        { heading: "요금제 한도", meters: [{ label: "주간 · 전체 모델", fraction: 0.41, value: "41% 사용", detail: "12월 3일 00:00 초기화" }] },
        { heading: "이 세션", rows: [{ label: "비용", value: "$1.20" }], note: "안내" },
      ],
    })).toBe("사용량\n\n요금제 한도\n주간 · 전체 모델: 41% 사용 (12월 3일 00:00 초기화)\n\n이 세션\n비용: $1.20\n안내");
  });
});

describe("/copy N", () => {
  const item = (id: string, kind: "user" | "assistant", text: string): ConversationItem =>
    newConversationItem({ id, content: kind === "user" ? { kind, text } : { kind, text, isStreaming: false } });
  const items = [
    item("u1", "user", "첫 질문"), item("a1", "assistant", "첫 답"),
    item("u2", "user", "둘째 질문"), item("a2", "assistant", "둘째 답 앞"), item("a3", "assistant", "둘째 답 뒤"),
    item("u3", "user", "아직 답이 없는 질문"),
  ];

  test("뒤에서 N번째 답 덩어리 — 사람 줄이 답을 가른다", () => {
    expect(lastReplyText(items)).toBe("둘째 답 앞\n\n둘째 답 뒤");
    expect(lastReplyText(items, 2)).toBe("첫 답");
    expect(lastReplyText(items, 3)).toBeUndefined();
    expect(lastReplyText([])).toBeUndefined();
  });
});
