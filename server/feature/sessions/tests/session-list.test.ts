import { describe, expect, test } from "bun:test";
import { buildSessionList, type ListEntry } from "../session-list.ts";
import { DEFAULT_SESSION_LIST_VIEW, type SessionListView } from "../../../../shared/session/session-list.ts";

const HOME = "/Users/dev";
const NOW = new Date(2026, 9, 19, 15, 0).getTime();
const HOUR = 3_600_000;

function entry(key: string, init: Partial<ListEntry> = {}): ListEntry {
  return {
    key, target: { kind: "live", id: key }, title: key, folder: `${HOME}/soguem`, worktree: false,
    state: "review", indicator: "none", statusLabel: "대기", badge: 0, archived: false,
    createdAt: NOW - 10 * HOUR, activeAt: NOW - HOUR, actions: ["rename", "archive", "close"],
    ...init,
  };
}

const view = (patch: Partial<SessionListView> = {}): SessionListView => ({ ...DEFAULT_SESSION_LIST_VIEW, ...patch });
const build = (entries: ListEntry[], patch: Partial<SessionListView> = {}) =>
  buildSessionList({ entries, view: view(patch), home: HOME, now: NOW });

describe("buildSessionList — 폴더로 묶기(기본)", () => {
  test("원본 레포마다 한 묶음 — 묶음은 가장 최근 활동 순, 묶음 안도 최근 활동 순이다", () => {
    const list = build([
      entry("a", { activeAt: NOW - 3 * HOUR }),
      entry("b", { folder: `${HOME}/meeting`, activeAt: NOW - 2 * HOUR }),
      entry("c", { activeAt: NOW - HOUR }),
    ]);
    expect(list.groups.map((group) => [group.key, group.title, group.directory, group.rows.map((row) => row.key)])).toEqual([
      [`folder:${HOME}/soguem`, "soguem", `${HOME}/soguem`, ["c", "a"]],
      [`folder:${HOME}/meeting`, "meeting", `${HOME}/meeting`, ["b"]],
    ]);
    expect(list.filtered).toBe(false);
  });

  test("폴더 안에서는 둘째 줄에 폴더를 싣지 않는다 — 브랜치만, worktree 의 분리된 HEAD 는 「worktree」", () => {
    const list = build([
      entry("task", { branch: "ABC-1/sort", worktree: true }),
      entry("wt", { worktree: true }),
      entry("plain"),
    ]);
    const rows = Object.fromEntries(list.groups[0]!.rows.map((row) => [row.key, row]));
    expect(rows.task!.meta).toBe("ABC-1/sort");
    expect(rows.task!.branch).toBe("ABC-1/sort");
    expect(rows.wt).toMatchObject({ meta: "worktree", worktree: true });
    expect(rows.plain!.meta).toBeUndefined();
  });

  test("이름이 겹치는 폴더는 `~` 경로로 가르고 홈은 「홈」, 폴더를 모르는 세션은 끝의 「폴더 없음」", () => {
    const { folder: _folder, ...unknownFolder } = entry("d", { activeAt: NOW });
    const list = build([
      entry("a", { folder: `${HOME}/work/app`, activeAt: NOW - 4 * HOUR }),
      entry("b", { folder: `${HOME}/side/app`, activeAt: NOW - 3 * HOUR }),
      entry("c", { folder: HOME, activeAt: NOW - 2 * HOUR }),
      unknownFolder,
    ]);
    expect(list.groups.map((group) => group.title)).toEqual(["홈", "~/side/app", "~/work/app", "폴더 없음"]);
    expect(list.groups.at(-1)!.directory).toBeUndefined();
  });

  test("이름순이면 묶음도 이름순이다", () => {
    const list = build([
      entry("z", { folder: `${HOME}/zeta`, title: "가", activeAt: NOW }),
      entry("a", { folder: `${HOME}/alpha`, title: "나", activeAt: NOW - 5 * HOUR }),
    ], { sortBy: "name" });
    expect(list.groups.map((group) => group.title)).toEqual(["alpha", "zeta"]);
    expect(list.filtered).toBe(true);
  });

  test("[모두 보관]의 수는 보관할 수 있는 행만 센다", () => {
    const list = build([entry("a"), entry("unrecorded", { actions: ["reveal", "close"] })]);
    expect(list.groups[0]!.archivable).toBe(1);
  });
});

describe("buildSessionList — 고정·상태 거르기", () => {
  test("고정한 세션은 고정한 차례로 위에 서고 최근에는 다시 나오지 않는다 — 고정 묶음의 둘째 줄은 폴더를 싣는다", () => {
    const list = build([
      entry("late", { pinnedAt: NOW - HOUR, branch: "main" }),
      entry("early", { pinnedAt: NOW - 2 * HOUR }),
      entry("free"),
    ]);
    expect(list.pinned.map((row) => [row.key, row.meta])).toEqual([["early", "soguem"], ["late", "main · soguem"]]);
    expect(list.groups.flatMap((group) => group.rows.map((row) => row.key))).toEqual(["free"]);
  });

  test("활성은 보관된 것을 빼고, 보관됨은 보관된 것만, 전체는 다", () => {
    const entries = [entry("on"), entry("off", { archived: true, actions: ["reveal", "unarchive"] })];
    const keys = (patch: Partial<SessionListView>) => build(entries, patch).groups.flatMap((group) => group.rows.map((row) => row.key));
    expect(keys({})).toEqual(["on"]);
    expect(keys({ status: "archived" })).toEqual(["off"]);
    expect(keys({ status: "all" }).sort()).toEqual(["off", "on"]);
    expect(build(entries, { status: "all" }).groups[0]!.rows.find((row) => row.key === "off")!.archived).toBe(true);
  });
});

describe("buildSessionList — 날짜·상태·없음", () => {
  test("날짜는 마지막 활동일로 오늘 · 어제 · 요일 · 이전 — 둘째 줄에는 폴더를 싣는다", () => {
    const list = build([
      entry("today", { activeAt: NOW - HOUR }),
      entry("yesterday", { activeAt: NOW - 24 * HOUR }),
      entry("thursday", { activeAt: NOW - 4 * 24 * HOUR }),
      entry("old", { activeAt: NOW - 30 * 24 * HOUR }),
    ], { groupBy: "date" });
    expect(list.groups.map((group) => group.title)).toEqual(["오늘", "어제", "목요일", "이전"]);
    expect(list.groups[0]!.rows[0]!.meta).toBe("soguem");
    expect(list.groups[0]!.directory).toBeUndefined();
  });

  test("상태는 입력 필요 · 검토 대기 · 작업 중 · 완료 차례다", () => {
    const list = build([
      entry("done", { state: "done" }),
      entry("working", { state: "working" }),
      entry("needs", { state: "needsInput" }),
      entry("review", { state: "review" }),
    ], { groupBy: "state" });
    expect(list.groups.map((group) => [group.title, group.rows.map((row) => row.key)])).toEqual([
      ["입력 필요", ["needs"]], ["검토 대기", ["review"]], ["작업 중", ["working"]], ["완료", ["done"]],
    ]);
  });

  test("없음은 이름 없는 묶음 하나다 — 만든 날 순이면 최근에 만든 것이 위", () => {
    const list = build([
      entry("old", { createdAt: NOW - 9 * HOUR, activeAt: NOW }),
      entry("new", { createdAt: NOW - HOUR, activeAt: NOW - 5 * HOUR }),
    ], { groupBy: "none", sortBy: "created" });
    expect(list.groups).toHaveLength(1);
    expect(list.groups[0]).toMatchObject({ key: "all", title: "" });
    expect(list.groups[0]!.rows.map((row) => row.key)).toEqual(["new", "old"]);
  });
});

describe("buildSessionList — 다른 세션이 맡긴 일의 일꾼", () => {
  test("일꾼은 맡긴 세션의 행 바로 아래에 맡긴 차례로 선다 — 묶음과 자리는 맡긴 세션을 따르고 둘째 줄에 에이전트가 붙는다", () => {
    const list = build([
      entry("parent", { activeAt: NOW - 5 * HOUR }),
      entry("other", { activeAt: NOW - HOUR }),
      entry("late", { parentKey: "parent", agentLabel: "Antigravity", createdAt: NOW - HOUR, activeAt: NOW, folder: `${HOME}/elsewhere` }),
      entry("early", { parentKey: "parent", agentLabel: "Claude", createdAt: NOW - 2 * HOUR, branch: "main" }),
    ]);
    expect(list.groups).toHaveLength(1);
    expect(list.groups[0]!.rows.map((row) => [row.key, row.parentKey, row.meta])).toEqual([
      ["other", undefined, undefined],
      ["parent", undefined, undefined],
      ["early", "parent", "Claude · main"],
      ["late", "parent", "Antigravity"],
    ]);
    expect(list.groups[0]!.archivable).toBe(4);
  });

  test("맡긴 세션이 목록에 없으면 여느 행이고, 고정한 일꾼은 고정 묶음에 따로 선다 — 고정한 세션의 일꾼은 그 아래에 선다", () => {
    const orphan = build([entry("worker", { parentKey: "gone", agentLabel: "Claude" }), entry("plain")]);
    expect(orphan.groups[0]!.rows.map((row) => [row.key, row.parentKey, row.meta])).toEqual([["plain", undefined, undefined], ["worker", undefined, undefined]]);
    const filtered = build([entry("parent", { archived: true }), entry("worker", { parentKey: "parent" })]);
    expect(filtered.groups[0]!.rows.map((row) => [row.key, row.parentKey])).toEqual([["worker", undefined]]);
    const pinned = build([
      entry("parent", { pinnedAt: NOW - 2 * HOUR }), entry("child", { parentKey: "parent", agentLabel: "Claude" }),
      entry("free", {}), entry("pinnedChild", { parentKey: "free", pinnedAt: NOW - HOUR }),
    ]);
    expect(pinned.pinned.map((row) => [row.key, row.parentKey])).toEqual([["parent", undefined], ["child", "parent"], ["pinnedChild", undefined]]);
    expect(pinned.groups[0]!.rows.map((row) => row.key)).toEqual(["free"]);
  });
});
