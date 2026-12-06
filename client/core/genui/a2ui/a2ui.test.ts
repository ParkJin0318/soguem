import { describe, expect, test } from "bun:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { BASIC_COMPONENTS } from "../../../../shared/genui/a2ui/basic-catalog.ts";
import { validateRender } from "../../../../shared/genui/a2ui/catalog.ts";
import { previewSurfaces } from "../../../../shared/genui/a2ui/stream.ts";
import type { A2UISurface } from "../../../../shared/genui/a2ui/surface.ts";
import { A2UISurfaceView, BASIC_RENDERERS } from "./index.ts";

const MESSAGES = [
  { createSurface: { surfaceId: "work", catalogId: "test/1" } },
  { updateDataModel: { surfaceId: "work", path: "/work", value: ["review"] } },
  {
    updateComponents: {
      surfaceId: "work", components: [
        { id: "root", component: "Column", children: ["q", "pick", "row"] },
        { id: "q", component: "Text", text: "주로 **어떤 일**을 하십니까?" },
        {
          id: "pick", component: "ChoicePicker", selection: "multiple", value: { path: "/work" },
          options: [{ value: "review", label: "코드·PR 리뷰" }, { value: "meeting", label: "회의 정리", description: "녹음·전사·요약" }],
        },
        { id: "row", component: "Row", children: ["next"] },
        { id: "next", component: "Button", label: "다음", variant: "primary", action: { event: { name: "answer" } } },
      ],
    },
  },
];

const surface = (): A2UISurface => validateRender({ id: "test/1", components: BASIC_COMPONENTS }, {}, MESSAGES).surfaces.work!;
const render = (value: A2UISurface, options: { locked?: boolean; streaming?: boolean } = {}): string =>
  renderToStaticMarkup(createElement(A2UISurfaceView, { surface: value, registry: BASIC_RENDERERS, ...options }));

describe("A2UI 화면 자리", () => {
  test("부품을 뿌리부터 그리고 데이터 모델의 값을 보인다", () => {
    const html = render(surface());
    expect(html).toContain("<strong>어떤 일</strong>");
    const inputs = html.match(/<input[^>]*type="checkbox"[^>]*>/g) ?? [];
    expect(inputs.map((input) => input.includes('checked=""'))).toEqual([true, false]);
    expect(html).toContain("코드·PR 리뷰");
    expect(html).toContain("회의 정리");
    expect(html).toContain("녹음·전사·요약");
    expect(html).toContain("다음");
  });

  test("잠긴 자리는 누를 수 없다", () => {
    const html = render(surface(), { locked: true });
    expect(html).toContain("data-locked");
    expect(html.match(/<(?:input|button)[^>]*(?:\sdisabled=""|aria-disabled="true")/g)?.length).toBeGreaterThanOrEqual(3);
  });

  test("흘러오는 동안 덜 온 자식은 빈 자리로 선다", () => {
    const text = JSON.stringify({ messages: MESSAGES });
    const [partial] = previewSurfaces({}, text.slice(0, text.lastIndexOf('"pick"') - 6));
    const html = render(partial!, { streaming: true });
    expect(html).toContain("어떤 일");
    expect(html).toContain("a2ui-pending");
  });

  test("표에 없는 부품은 이름만 보인다", () => {
    const value = surface();
    const html = render({ ...value, components: { ...value.components, root: { id: "root", component: "Mystery" } } });
    expect(html).toContain("Mystery");
  });
});
