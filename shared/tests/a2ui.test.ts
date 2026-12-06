import { describe, expect, test } from "bun:test";
import { BASIC_COMPONENTS } from "../genui/a2ui/basic-catalog.ts";
import { buildAction, catalogReference, validateRender, type A2UICatalog } from "../genui/a2ui/catalog.ts";
import { parsePartialJSON } from "../genui/a2ui/partial-json.ts";
import { pointerFrom, pointerTokens, readPointer, writePointer } from "../genui/a2ui/pointer.ts";
import { previewMessages, previewSurfaces } from "../genui/a2ui/stream.ts";
import { applyMessages, reachableComponents, surfaceProblems } from "../genui/a2ui/surface.ts";
import type { A2UIServerMessage } from "../genui/a2ui/messages.ts";
import {
  ONBOARDING_CATALOG_ID, onboardingAction, onboardingCatalog, redactSecrets, surfaceCommits,
} from "../onboarding/catalog.ts";

const BASIC: A2UICatalog = { id: "test/1", components: BASIC_COMPONENTS };

const question = (surfaceId = "work", catalogId = "test/1"): unknown[] => [
  { createSurface: { surfaceId, catalogId } },
  { updateDataModel: { surfaceId, path: "/work", value: ["review"] } },
  {
    updateComponents: {
      surfaceId, components: [
        { id: "root", component: "Column", children: ["q", "pick", "next"] },
        { id: "q", component: "Text", text: "주로 어떤 일을 하십니까?" },
        {
          id: "pick", component: "ChoicePicker", selection: "multiple", value: { path: "/work" },
          options: [{ value: "review", label: "코드·PR 리뷰" }, { value: "meeting", label: "회의 정리" }],
        },
        { id: "next", component: "Button", label: "다음", action: { event: { name: "answer", context: { work: { path: "/work" } } } } },
      ],
    },
  },
];

describe("JSON Pointer", () => {
  test("토큰과 이스케이프", () => {
    expect(pointerTokens("/")).toEqual([]);
    expect(pointerTokens("/a~1b/c~0d")).toEqual(["a/b", "c~d"]);
    expect(pointerTokens("a")).toBeUndefined();
    expect(pointerFrom(["a/b", "c~d"])).toBe("/a~1b/c~0d");
  });

  test("읽기·쓰기는 새 값을 짓는다", () => {
    const root = { a: { list: [1, 2] } };
    expect(readPointer(root, "/a/list/1")).toBe(2);
    const next = writePointer(root, "/a/list/1", 9);
    expect(readPointer(next, "/a/list/1")).toBe(9);
    expect(root.a.list[1]).toBe(2);
    expect(writePointer({}, "/x/y", "v")).toEqual({ x: { y: "v" } });
    expect(writePointer({ x: 1, y: 2 }, "/x", undefined)).toEqual({ y: 2 });
    expect(writePointer({ list: [1] }, "/list/-", 2)).toEqual({ list: [1, 2] });
  });
});

describe("덜 온 JSON", () => {
  test("열린 문자열과 괄호를 닫는다", () => {
    expect(parsePartialJSON('{"messages":[{"a":"안녕')).toEqual({ messages: [{ a: "안녕" }] });
  });

  test("덜 온 열쇠·낱말은 버린다", () => {
    expect(parsePartialJSON('{"a":1,"b')).toEqual({ a: 1 });
    expect(parsePartialJSON('{"a":1,"b":tru')).toEqual({ a: 1 });
    expect(parsePartialJSON('{"a":[1,2,')).toEqual({ a: [1, 2] });
    expect(parsePartialJSON('{"a":"x\\')).toEqual({ a: "x" });
  });

  test("읽을 것이 없으면 undefined", () => {
    expect(parsePartialJSON("")).toBeUndefined();
  });
});

describe("화면 상태", () => {
  test("메시지를 차례로 먹인다", () => {
    const applied = applyMessages({}, question() as A2UIServerMessage[]);
    expect(applied.errors).toEqual([]);
    const surface = applied.surfaces.work!;
    expect(surface.dataModel).toEqual({ work: ["review"] });
    expect(reachableComponents(surface).map((component) => component.id)).toEqual(["root", "q", "pick", "next"]);
    expect(surfaceProblems(surface)).toEqual([]);
  });

  test("있는 자리를 다시 열거나 없는 자리를 고치면 오류다", () => {
    const first = applyMessages({}, question() as A2UIServerMessage[]);
    expect(applyMessages(first.surfaces, [{ createSurface: { surfaceId: "work", catalogId: "test/1" } }]).errors[0]).toContain("이미 있습니다");
    expect(applyMessages({}, [{ updateDataModel: { surfaceId: "x", value: 1 } }]).errors[0]).toContain("없습니다");
  });

  test("뿌리·자식·고리를 본다", () => {
    const { surfaces } = applyMessages({}, [
      { createSurface: { surfaceId: "s", catalogId: "test/1" } },
      { updateComponents: { surfaceId: "s", components: [
        { id: "root", component: "Column", children: ["a", "ghost"] },
        { id: "a", component: "Column", children: ["root"] },
      ] } },
    ]);
    const problems = surfaceProblems(surfaces.s!);
    expect(problems.some((problem) => problem.includes("ghost"))).toBe(true);
    expect(problems.some((problem) => problem.includes("고리"))).toBe(true);
  });
});

describe("카탈로그 검증", () => {
  test("맞는 화면은 받는다", () => {
    const result = validateRender(BASIC, {}, question());
    expect(result.errors).toEqual([]);
    expect(result.touched).toEqual(["work"]);
  });

  test("모르는 부품·카탈로그·속성은 고칠 말을 돌려준다", () => {
    expect(validateRender(BASIC, {}, question("work", "other/1")).errors[0]).toContain('catalogId 는 "test/1"');
    const bad = question();
    (bad[2] as { updateComponents: { components: unknown[] } }).updateComponents.components.push({ id: "x", component: "Slider" });
    expect(validateRender(BASIC, {}, bad).errors.join("\n")).toContain("카탈로그에 없는 부품");
    const missing = [
      { createSurface: { surfaceId: "s", catalogId: "test/1" } },
      { updateComponents: { surfaceId: "s", components: [{ id: "root", component: "Text" }] } },
    ];
    expect(validateRender(BASIC, {}, missing).errors.join("\n")).toContain("부품 root(Text).text");
    expect(validateRender(BASIC, {}, []).errors[0]).toContain("하나 이상");
  });

  test("실패하면 받은 화면을 바꾸지 않는다", () => {
    const before = validateRender(BASIC, {}, question()).surfaces;
    const result = validateRender(BASIC, before, [{ updateComponents: { surfaceId: "work", components: [{ id: "root", component: "Nope" }] } }]);
    expect(result.errors.length).toBeGreaterThan(0);
    expect(result.surfaces.work!.components.root!.component).toBe("Column");
  });

  test("안내는 부품마다 한 줄이다", () => {
    expect(catalogReference(BASIC).split("\n")).toHaveLength(Object.keys(BASIC_COMPONENTS).length);
  });

  test("단추의 맥락은 지금 값으로 풀린다", () => {
    const surface = validateRender(BASIC, {}, question()).surfaces.work!;
    const action = buildAction(BASIC, surface, "next", { work: ["review", "meeting"] }, "2026-11-10T00:00:00Z");
    expect(action).toEqual({
      name: "answer", surfaceId: "work", sourceComponentId: "next", timestamp: "2026-11-10T00:00:00Z", context: { work: ["review", "meeting"] },
    });
    expect(buildAction(BASIC, surface, "q", {}, "t")).toBeUndefined();
  });
});

describe("흘러오는 인자", () => {
  test("온 데까지의 화면을 그린다", () => {
    const text = JSON.stringify({ messages: question() });
    const cut = text.slice(0, text.lastIndexOf('"pick"') + 4);
    const messages = previewMessages(cut);
    expect(messages.map((message) => Object.keys(message)[0])).toEqual(["createSurface", "updateDataModel", "updateComponents"]);
    const [surface] = previewSurfaces({}, cut);
    expect(Object.keys(surface!.components)).toEqual(["root", "q"]);
  });
});

describe("온보딩 카탈로그", () => {
  const catalog = onboardingCatalog();
  const modules = (value: unknown, reasons: Record<string, string> = {}): unknown[] => [
    { createSurface: { surfaceId: "m", catalogId: ONBOARDING_CATALOG_ID } },
    { updateDataModel: { surfaceId: "m", path: "/modules", value } },
    { updateComponents: { surfaceId: "m", components: [
      { id: "root", component: "Column", children: ["picker", "secret", "next"] },
      { id: "picker", component: "ModulePicker", value: { path: "/modules" }, reasons },
      { id: "secret", component: "SecretField", field: "calendarICSURL", value: { path: "/ics" } },
      { id: "next", component: "Button", label: "다음", action: { event: { name: "done", context: { modules: { path: "/modules" }, ics: { path: "/ics" } } } } },
    ] } },
  ];

  test("모르는 모듈은 거절한다", () => {
    expect(validateRender(catalog, {}, modules(["sessions", "slack"])).errors.join("\n")).toContain("모르는 모듈 slack");
    expect(validateRender(catalog, {}, modules(["sessions"], { nope: "x" })).errors.join("\n")).toContain("모르는 모듈 nope");
    expect(validateRender(catalog, {}, modules(["sessions", "git"], { git: "git 이 있습니다" })).errors).toEqual([]);
    expect(validateRender(catalog, {}, modules(["sessions", "pr"])).errors.join("\n")).toContain("모르는 모듈 pr");
  });

  test("미리 채운 비밀 칸을 거절한다", () => {
    const prefilled = modules(["sessions"]);
    prefilled.splice(1, 0, { updateDataModel: { surfaceId: "m", path: "/ics", value: "https://x" } });
    expect(validateRender(catalog, {}, prefilled).errors.join("\n")).toContain("비밀 칸은 미리 채우지 않습니다");
    const blank = modules(["sessions"]);
    blank.splice(1, 0, { updateDataModel: { surfaceId: "m", path: "/ics", value: "" } });
    expect(validateRender(catalog, {}, blank).errors).toEqual([]);
  });

  test("입력이 있으면 단추가 있어야 한다", () => {
    const result = validateRender(catalog, {}, [
      { createSurface: { surfaceId: "t", catalogId: ONBOARDING_CATALOG_ID } },
      { updateComponents: { surfaceId: "t", components: [{ id: "root", component: "ThemePicker", value: { path: "/theme" } }] } },
    ]);
    expect(result.errors.join("\n")).toContain("Button 이 있어야 합니다");
  });

  test("단추를 누르면 묶인 값이 초안으로, 비밀은 가려서 에이전트로 간다", () => {
    const surface = validateRender(catalog, {}, modules(["sessions"])).surfaces.m!;
    const data = { modules: ["sessions", "git"], ics: "https://calendar.example/private-key/basic.ics" };
    expect(surfaceCommits(surface, data)).toEqual([
      { field: "modules", value: ["sessions", "git"], secret: false },
      { field: "calendarICSURL", value: data.ics, secret: true },
    ]);
    expect(redactSecrets(surface, data).ics).toBe("(적혀 있음 — 값은 보이지 않습니다)");
    const action = onboardingAction(catalog, surface, "next", data, "t");
    expect(action?.context).toEqual({ modules: ["sessions", "git"], ics: "(적혀 있음 — 값은 보이지 않습니다)" });
    expect(JSON.stringify(action)).not.toContain("private-key");
  });
});
