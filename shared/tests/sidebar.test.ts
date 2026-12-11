import { describe, expect, test } from "bun:test";
import { MODULE_CATALOG, MODULE_IDS } from "../catalog.ts";
import { integrationSettingsSchema } from "../models/integration-settings.ts";
import {
  categorySidebar, defaultSidebar, featureTree, moveGroup, moveSection, normalizeSidebar, removeGroup, visibleSidebar, type SidebarGroup,
} from "../sidebar.ts";

const grouped = (): SidebarGroup[] => [
  { id: "tools", title: "도구", sections: ["calendar", "meetings", "wiki", "learning"] },
  { id: "dev", title: "개발", sections: ["session", "git"] },
  { id: "misc", title: "기타", sections: ["plugins", "usage"] },
];

const ids = (groups: { id: string; sections: string[] }[]) => groups.map((group) => `${group.id}:${group.sections.join(",")}`);

describe("사이드바 구조", () => {
  test("기본 구조는 이름 없는 묶음 하나에 모든 탭을 한 번씩 담는다", () => {
    const all = MODULE_CATALOG.flatMap((spec) => spec.sections.map((section) => section.id)).sort();
    expect(defaultSidebar().map((group) => group.title)).toEqual([""]);
    expect([...defaultSidebar()[0]!.sections].sort()).toEqual(all);
    expect(normalizeSidebar(grouped())).toEqual(grouped());
  });

  test("모르는 탭·겹친 탭은 버리고 빠진 탭은 기본 묶음에 붙인다", () => {
    const groups = normalizeSidebar([
      { id: "tools", title: "도구", sections: ["wiki", "github", "없는-탭", "build", "wiki"] },
      { id: "mine", title: "내 것", sections: ["session"] },
    ]);
    expect(groups[0]).toEqual({ id: "tools", title: "도구", sections: ["wiki", "meetings", "calendar", "learning"] });
    expect(groups[1]).toEqual({ id: "mine", title: "내 것", sections: ["session", "plugins", "git", "usage"] });
    expect(groups.flatMap((group) => group.sections).sort()).toEqual(defaultSidebar().flatMap((group) => group.sections).sort());
  });

  test("묶음이 없거나 모양이 어긋난 저장 값은 기본 구조로 읽는다", () => {
    expect(normalizeSidebar([])).toEqual(defaultSidebar());
    expect(integrationSettingsSchema.parse({}).sidebar).toEqual(defaultSidebar());
    expect(integrationSettingsSchema.parse({ sidebar: "깨진 값" }).sidebar).toEqual(defaultSidebar());
  });

  test("켠 모듈의 탭만 보이고 빈 묶음은 빠진다", () => {
    expect(ids(visibleSidebar(grouped(), ["sessions", "wiki"]))).toEqual(["tools:wiki", "dev:session"]);
    expect(ids(visibleSidebar(defaultSidebar(), ["sessions", "wiki"]))).toEqual(["main:wiki,session"]);
    expect(visibleSidebar(grouped(), [])).toEqual([]);
    expect(ids(visibleSidebar(grouped(), [...MODULE_IDS]))).toEqual(ids(grouped()));
    expect(ids(visibleSidebar([{ id: "old", title: "", sections: ["github", "wiki"] }], ["wiki"]))).toEqual(["old:wiki"]);
  });

  test("탭을 다른 묶음의 탭 앞이나 끝으로 옮긴다", () => {
    const moved = moveSection(grouped(), "session", "tools", "wiki");
    expect(ids(moved).slice(0, 2)).toEqual(["tools:calendar,meetings,session,wiki,learning", "dev:git"]);
    expect(ids(moveSection(moved, "session", "misc", null))[2]).toBe("misc:plugins,usage,session");
    expect(moveSection(grouped(), "session", "없는-묶음", null)).toEqual(grouped());
  });

  test("묶음을 옮기고, 지우면 탭이 이웃 묶음으로 간다", () => {
    expect(moveGroup(grouped(), "misc", "tools").map((group) => group.id)).toEqual(["misc", "tools", "dev"]);
    expect(moveGroup(grouped(), "tools", null).map((group) => group.id)).toEqual(["dev", "misc", "tools"]);
    expect(ids(removeGroup(grouped(), "dev"))).toEqual(["tools:calendar,meetings,wiki,learning,session,git", "misc:plugins,usage"]);
    expect(ids(removeGroup(grouped(), "tools"))[0]).toBe("dev:session,git,calendar,meetings,wiki,learning");
    const one = removeGroup(removeGroup(grouped(), "dev"), "misc");
    expect(removeGroup(one, "tools")).toEqual(one);
  });
});

describe("기능 나무", () => {
  const modules = (groups: ReturnType<typeof featureTree>) =>
    groups.flatMap((group) => group.features.flatMap((feature) => [feature.module, ...feature.children]));

  test("사이드바 탭의 차례를 따르고 탭 없는 모듈은 부모 탭 아래에 선다", () => {
    const tree = featureTree(grouped());
    expect(tree.map((group) => group.title)).toEqual(["도구", "개발", "기타"]);
    expect(tree[1]!.features.map((feature) => feature.section)).toEqual(["session", "git"]);
    expect(tree[1]!.features[0]).toEqual({ module: "sessions", section: "session", children: ["genui", "devices", "desktop", "browser", "remote"] });
    expect([...modules(tree)].sort()).toEqual([...MODULE_IDS].sort());
  });

  test("모든 모듈이 꼭 한 번 나오고 탭이 없는 묶음은 빠진다", () => {
    const tree = featureTree([...grouped(), { id: "empty", title: "빈 묶음", sections: [] }]);
    expect(tree.map((group) => group.id)).toEqual(["tools", "dev", "misc"]);
    expect(modules(featureTree(defaultSidebar()))).toHaveLength(MODULE_IDS.length);
  });

  test("온보딩의 갈래 구조는 갈래마다 기본 구조의 차례로 모든 탭을 담는다", () => {
    expect(ids(categorySidebar())).toEqual([
      "dev:session,git,plugins,usage", "tools:calendar,meetings,wiki,learning",
    ]);
    expect(normalizeSidebar(categorySidebar())).toEqual(categorySidebar());
  });
});
