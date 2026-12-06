import { describe, expect, test } from "bun:test";
import {
  clampRatio, closePane, cycleFocus, focusedSection, normalizePanes, openSection, ratioBounds, singlePane, startPanes, type PaneLayout,
} from "../panes.ts";

const split = (left: PaneLayout["sections"][number], right: PaneLayout["sections"][number], focus = 0): PaneLayout =>
  ({ sections: [left, right], focus, ratio: 0.5 });

describe("startPanes", () => {
  test("켜면 첫 화면(세션)이 앞에 선다 — 남긴 탭이 다른 것이어도", () => {
    expect(startPanes(undefined, undefined, "session")).toEqual(singlePane("session"));
    expect(startPanes({ sections: ["wiki"], ratio: 0.3 }, undefined, "session")).toEqual({ sections: ["session"], focus: 0, ratio: 0.3 });
    expect(startPanes({ sections: ["wiki", "git"], ratio: 0.3 }, undefined, "session")).toEqual({ sections: ["session"], focus: 0, ratio: 0.3 });
  });

  test("남긴 분할에 첫 화면이 있으면 그 배치 그대로 그 칸이 포커스를 받는다", () => {
    expect(startPanes({ sections: ["wiki", "session"], ratio: 0.4 }, undefined, "session")).toEqual({ sections: ["wiki", "session"], focus: 1, ratio: 0.4 });
    expect(startPanes({ sections: ["session", "git"], ratio: 0.6 }, undefined, "session")).toEqual({ sections: ["session", "git"], focus: 0, ratio: 0.6 });
  });

  test("주소의 탭이 있으면 그 탭이 첫 화면을 대신한다", () => {
    expect(startPanes(undefined, "git", "session")).toEqual(singlePane("git"));
    expect(startPanes({ sections: ["session", "git"], ratio: 0.5 }, "git", "session")).toEqual({ sections: ["session", "git"], focus: 1, ratio: 0.5 });
    expect(startPanes({ sections: ["session", "wiki"], ratio: 0.5 }, "git", "session")).toEqual({ sections: ["git"], focus: 0, ratio: 0.5 });
  });
});

describe("openSection", () => {
  test("그냥 열면 포커스 칸의 탭을 바꾼다", () => {
    expect(openSection(singlePane("git"), "session", false)).toEqual(singlePane("session"));
    expect(openSection(split("git", "session", 1), "meetings", false)).toEqual(split("git", "meetings", 1));
  });

  test("옆에 열면 다른 칸에 열고 그 칸이 포커스를 받는다", () => {
    expect(openSection(singlePane("git"), "session", true)).toEqual(split("git", "session", 1));
    expect(openSection(split("git", "session", 0), "meetings", true)).toEqual(split("git", "meetings", 1));
    expect(openSection(split("git", "session", 1), "meetings", true)).toEqual(split("meetings", "session", 0));
  });

  test("이미 어느 칸에 열린 탭이면 바꾸지 않고 그 칸으로 포커스만 옮긴다", () => {
    expect(openSection(split("git", "session", 0), "session", false)).toEqual(split("git", "session", 1));
    expect(openSection(split("git", "session", 0), "session", true)).toEqual(split("git", "session", 1));
    const single = singlePane("git");
    expect(openSection(single, "git", true)).toBe(single);
  });
});

describe("closePane", () => {
  test("칸을 빼면 남은 칸이 주 칸이 되고 포커스를 받는다", () => {
    expect(closePane(split("git", "session", 1), 0)).toEqual(singlePane("session"));
    expect(closePane(split("git", "session", 1), 1)).toEqual(singlePane("git"));
    const single = singlePane("git");
    expect(closePane(single, 0)).toBe(single);
  });
});

test("포커스는 끝에서 처음으로 돈다", () => {
  expect(cycleFocus(split("git", "session", 1), 1).focus).toBe(0);
  expect(cycleFocus(split("git", "session", 0), -1).focus).toBe(1);
  expect(focusedSection(split("git", "session", 1))).toBe("session");
});

describe("normalizePanes", () => {
  test("켜지 않은 탭을 빼고 포커스는 남은 탭을 따라간다", () => {
    const shows = (id: string) => id !== "git";
    expect(normalizePanes(split("git", "session", 1), shows, "settings")).toEqual(singlePane("session"));
    expect(normalizePanes(singlePane("git"), shows, "settings")).toEqual(singlePane("settings"));
  });

  test("겹친 탭은 하나로 접는다", () => {
    expect(normalizePanes(split("session", "session", 1), () => true, "settings")).toEqual(singlePane("session"));
  });
});

describe("비율", () => {
  test("두 칸이 모두 320px 이상이고 0.15~0.85 안이다", () => {
    expect(ratioBounds(600)).toBeUndefined();
    expect(ratioBounds(1000)).toEqual({ min: 0.32, max: 0.6799999999999999 });
    expect(ratioBounds(4000)).toEqual({ min: 0.15, max: 0.85 });
    expect(clampRatio(0.05, 1000)).toBe(0.32);
    expect(clampRatio(0.95, 4000)).toBe(0.85);
    expect(clampRatio(Number.NaN, 1000)).toBe(0.5);
  });
});
