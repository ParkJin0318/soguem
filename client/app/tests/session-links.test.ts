import { describe, expect, test } from "bun:test";
import type { InAppLinkOpener } from "../../core/session/links.ts";
import { sessionLinks } from "../session-links.ts";

describe("sessionLinks — 대화 속 링크를 받는 탭의 조립", () => {
  test("켠 모듈에 명세 순서로 묻고 처음 받은 모듈이 연다", () => {
    const opened: string[] = [];
    const taking = (id: string, prefix: string): InAppLinkOpener => (url, { beside }) => {
      if (!url.startsWith(prefix)) return false;
      opened.push(`${id}:${url}:${beside}`);
      return true;
    };
    const table = { meetings: taking("meetings", "https://meet.example/"), wiki: taking("wiki", "https://") };
    const open = sessionLinks([
      { id: "wiki" as const, enabled: false },
      { id: "meetings" as const, enabled: true },
    ], table);
    expect(open?.("https://meet.example/x", { beside: true })).toBe(true);
    expect(open?.("https://github.com/a/b", { beside: false })).toBe(false);
    expect(opened).toEqual(["meetings:https://meet.example/x:true"]);
  });

  test("받을 모듈이 없으면 자리를 비운다", () => {
    expect(sessionLinks([{ id: "meetings" as const, enabled: false }])).toBeUndefined();
    expect(sessionLinks([])).toBeUndefined();
  });
});
