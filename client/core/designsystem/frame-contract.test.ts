import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { FRAME_CSP } from "../session/generated-ui/frame-document.ts";
import {
  APP_LINK, HTML_FRAME_CSP, HTML_FRAME_MESSAGE, PREVIEW_WIDTH, frameContent, frameExternalLink, frameFound, frameHover, frameKey, frameLayout, frameNavigation,
  frameScroll, measuredAtPane, previewPlace, type FrameContent,
} from "./frame-contract.ts";

const directive = (csp: string, name: string): string[] | undefined =>
  new RegExp(`(?:^|; )${name} ([^;]+)`).exec(csp)?.[1]?.split(" ");

describe("HTML 문서 프레임 — 로더", () => {
  const loader = readFileSync(join(import.meta.dir, "../../app/public/html-frame.html"), "utf8");

  test("로더의 CSP 는 코드의 것과 같다", () => {
    expect(/http-equiv="Content-Security-Policy" content="([^"]+)"/.exec(loader)?.[1]).toBe(HTML_FRAME_CSP);
  });

  test("로더는 코드와 같은 메시지 이름을 쓴다", () => {
    expect(loader).toContain(`data.type !== "${HTML_FRAME_MESSAGE.document}"`);
    for (const name of ["find", "reveal"] as const) expect(loader).toContain(`data.type === "${HTML_FRAME_MESSAGE[name]}"`);
    for (const name of ["loader", "size", "link", "navigate", "hover", "scroll", "found", "key", "pointer"] as const) {
      expect(loader).toContain(`type: "${HTML_FRAME_MESSAGE[name]}"`);
    }
  });

  test("로더는 사람의 입력만 넘기고 코어가 단 링크 표식을 읽는다", () => {
    expect(loader.match(/if \(!event\.isTrusted/g)?.length).toBe(2);
    expect(loader).toContain(`getAttribute("data-link-title")`);
    expect(loader).toContain(`getAttribute("data-link-missing")`);
  });

  test("로더는 코어가 바꿔 둔 앱 링크(`#<이름>:…`)를 코드와 같은 식으로 가른다", () => {
    expect(loader).toContain(`var APP_LINK = ${APP_LINK.source.replace(/^/, "/")}/;`);
    expect(APP_LINK.test("#wiki:/wiki/a.html")).toBe(true);
    expect(APP_LINK.test("#meeting:M-1")).toBe(true);
    expect(APP_LINK.test("#wiki-edit:REQ-3")).toBe(true);
    expect(APP_LINK.test("#entry-REQ-3")).toBe(false);
    expect(APP_LINK.test("#요약")).toBe(false);
  });

  test("로더는 다시 써 넣은 문서에서 펼친 칸을 되살리고, 호스트가 덮는 테마를 문서 뒤에 건다", () => {
    expect(loader).toContain(`document.addEventListener("toggle", onToggle, true)`);
    expect(loader).toContain("restoreOpened();");
    expect(loader).toContain(`typeof data.style === "string"`);
  });

  test("CSP — 스크립트는 생성 UI 프레임과 같은 CDN 네 곳, 그림·글꼴은 문서에 든 것만, 그 밖의 연결은 닫는다", () => {
    expect(HTML_FRAME_CSP).toContain("default-src 'none'");
    expect(HTML_FRAME_CSP).not.toContain("'self'");
    expect(directive(HTML_FRAME_CSP, "script-src")).toEqual(directive(FRAME_CSP, "script-src"));
    expect(directive(HTML_FRAME_CSP, "connect-src")).toEqual(directive(FRAME_CSP, "connect-src"));
    expect(directive(HTML_FRAME_CSP, "img-src")).toEqual(["data:", "blob:"]);
    expect(directive(HTML_FRAME_CSP, "font-src")).toEqual(["data:"]);
    expect(directive(HTML_FRAME_CSP, "style-src")).toEqual(["'unsafe-inline'"]);
    expect(HTML_FRAME_CSP).not.toContain("https:;");
    expect(HTML_FRAME_CSP).not.toMatch(/https: /);
  });
});

describe("frameContent — 프레임이 알린 크기", () => {
  const valid = { type: HTML_FRAME_MESSAGE.size, width: 2000, height: 1500, viewportWidth: 900, viewportHeight: 700, locked: true };

  test("숫자와 잠김 여부를 읽는다", () => {
    expect(frameContent(valid)).toEqual({ width: 2000, height: 1500, viewportWidth: 900, viewportHeight: 700, locked: true });
    expect(frameContent({ ...valid, locked: undefined })?.locked).toBe(false);
  });

  test("다른 메시지·숫자가 아닌 값·터무니없는 값은 버린다 — 프레임의 스크립트는 무엇이든 보낼 수 있다", () => {
    expect(frameContent(undefined)).toBeUndefined();
    expect(frameContent("size")).toBeUndefined();
    expect(frameContent({ ...valid, type: "genui:resize" })).toBeUndefined();
    expect(frameContent({ ...valid, width: "2000" })).toBeUndefined();
    expect(frameContent({ ...valid, height: Number.NaN })).toBeUndefined();
    expect(frameContent({ ...valid, viewportWidth: 0 })).toBeUndefined();
    expect(frameContent({ ...valid, width: 1e9 })).toBeUndefined();
    expect(frameContent({ ...valid, height: -1 })).toBeUndefined();
  });
});

describe("frameNavigation — 프레임이 넘긴 vault 안 링크", () => {
  const valid = { type: HTML_FRAME_MESSAGE.navigate, href: "#wiki:/wiki/concepts/bm25.html#in-hybrid" };

  test("코어가 바꿔 둔 목적지만 받는다", () => {
    expect(frameNavigation(valid)).toBe(valid.href);
  });

  test("다른 메시지·다른 목적지·터무니없는 길이는 버린다 — 프레임의 스크립트는 무엇이든 보낼 수 있다", () => {
    expect(frameNavigation(undefined)).toBeUndefined();
    expect(frameNavigation({ ...valid, type: HTML_FRAME_MESSAGE.link })).toBeUndefined();
    expect(frameNavigation({ ...valid, href: 42 })).toBeUndefined();
    expect(frameNavigation({ ...valid, href: "../../etc/passwd" })).toBeUndefined();
    expect(frameNavigation({ ...valid, href: "https://example.com" })).toBeUndefined();
    expect(frameNavigation({ ...valid, href: `#wiki:/${"a".repeat(5000)}` })).toBeUndefined();
  });
});

describe("frameExternalLink — 프레임이 넘긴 바깥 링크", () => {
  const link = (url: unknown) => frameExternalLink({ type: HTML_FRAME_MESSAGE.link, url });

  test("http·https·mailto 만 받고 단추 이름을 고른다", () => {
    expect(link("http://news.example.com/a?b=1")).toEqual({ url: "http://news.example.com/a?b=1", action: "브라우저에서 열기" });
    expect(link("https://example.com")).toEqual({ url: "https://example.com/", action: "브라우저에서 열기" });
    expect(link("mailto:a@example.com")).toEqual({ url: "mailto:a@example.com", action: "메일 앱에서 열기" });
  });

  test("그 밖의 스킴·모양·길이는 버린다", () => {
    for (const url of ["javascript:alert(1)", "file:///etc/passwd", "data:text/html,x", "#wiki:/a.html", "not a url", 42]) expect(link(url)).toBeUndefined();
    expect(link(`https://example.com/${"a".repeat(5000)}`)).toBeUndefined();
    expect(frameExternalLink({ type: HTML_FRAME_MESSAGE.navigate, url: "https://example.com" })).toBeUndefined();
  });
});

describe("frameKey — 프레임이 넘긴 단축키", () => {
  test("이름이 정해진 넷만 받는다 — 키를 그대로 다시 쏘면 다른 탭의 단축키를 누를 수 있다", () => {
    for (const action of ["back", "forward", "find", "escape"] as const) expect(frameKey({ type: HTML_FRAME_MESSAGE.key, action })).toBe(action);
    expect(frameKey({ type: HTML_FRAME_MESSAGE.key, action: "approve" })).toBeUndefined();
    expect(frameKey({ type: HTML_FRAME_MESSAGE.key, key: "Enter", metaKey: true })).toBeUndefined();
    expect(frameKey({ type: HTML_FRAME_MESSAGE.hover, action: "back" })).toBeUndefined();
  });
});

describe("frameHover — 가리킨 링크의 행선지", () => {
  const hover = (fields: Record<string, unknown>) => frameHover({ type: HTML_FRAME_MESSAGE.hover, ...fields });
  const rect = { x: 10, y: 20, width: 80, height: 18 };

  test("vault 안 문서는 코어가 단 이름과 미리보기 자리, 없는 문서는 그 경로", () => {
    expect(hover({ href: "#wiki:/wiki/a.html", title: "RAG", missing: null, rect })).toEqual({
      text: "RAG", missing: false, preview: { href: "#wiki:/wiki/a.html", rect },
    });
    expect(hover({ href: "#wiki:/wiki/a.html", title: "RAG" })).toEqual({ text: "RAG", missing: false });
    expect(hover({ href: "#wiki:/wiki/none.html", title: null, missing: "wiki/none.html", rect })).toEqual({ text: "없는 문서 · wiki/none.html", missing: true });
  });

  test("바깥 링크는 주소, 그 밖과 벗어남은 null, 다른 메시지는 undefined", () => {
    expect(hover({ href: "https://example.com/a" })).toEqual({ text: "https://example.com/a", missing: false });
    expect(hover({})).toBeNull();
    expect(hover({ href: "javascript:void(0)" })).toBeNull();
    expect(hover({ href: "#wiki:/wiki/a.html" })).toBeNull();
    expect(frameHover({ type: HTML_FRAME_MESSAGE.scroll, href: "https://example.com" })).toBeUndefined();
  });

  test("긴 이름은 자르고 터무니없는 자리는 미리보기를 띄우지 않는다", () => {
    expect(hover({ href: "#wiki:/a.html", title: "가".repeat(400) })!.text).toHaveLength(301);
    expect(hover({ href: "#wiki:/a.html", title: "a", rect: { ...rect, x: Number.NaN } })!.preview).toBeUndefined();
    expect(hover({ href: "#wiki:/a.html", title: "a", rect: { ...rect, y: 1e9 } })!.preview).toBeUndefined();
  });
});

describe("frameScroll·frameFound — 위치와 찾은 수", () => {
  test("위치와 지금 절을 읽고 터무니없는 값은 버린다", () => {
    expect(frameScroll({ type: HTML_FRAME_MESSAGE.scroll, y: 420, section: "basic" })).toEqual({ y: 420, section: "basic" });
    expect(frameScroll({ type: HTML_FRAME_MESSAGE.scroll, y: 0, section: null })).toEqual({ y: 0 });
    expect(frameScroll({ type: HTML_FRAME_MESSAGE.scroll, y: -1 })).toBeUndefined();
    expect(frameScroll({ type: HTML_FRAME_MESSAGE.scroll, y: "1" })).toBeUndefined();
  });

  test("보낸 말에 대한 답만 받는다 — 빨리 친 글자의 늦은 답이 새 말의 수를 덮지 않게", () => {
    const found = { type: HTML_FRAME_MESSAGE.found, query: "rag", count: 12, index: 3, capped: false };
    expect(frameFound(found, "rag")).toEqual({ count: 12, index: 3, capped: false });
    expect(frameFound(found, "ra")).toBeUndefined();
    expect(frameFound({ ...found, count: 0, index: 0 }, "rag")).toEqual({ count: 0, index: 0, capped: false });
    expect(frameFound({ ...found, index: 12 }, "rag")).toBeUndefined();
    expect(frameFound({ ...found, count: 1.5 }, "rag")).toBeUndefined();
  });
});

describe("previewPlace — 미리보기 카드의 자리", () => {
  const pane = { width: 900, height: 700 };
  const rect = { x: 100, y: 200, width: 80, height: 20 };

  test("링크 아래가 기본이고 아래가 모자라면 위에 띄운다", () => {
    expect(previewPlace(rect, pane, undefined)).toEqual({ left: 100, top: 226, above: false });
    expect(previewPlace({ ...rect, y: 600 }, pane, undefined)).toEqual({ left: 100, top: 594, above: true });
  });

  test("창 밖으로 나가지 않게 가로로 당긴다", () => {
    expect(previewPlace({ ...rect, x: 850 }, pane, undefined).left).toBe(900 - PREVIEW_WIDTH - 8);
    expect(previewPlace({ ...rect, x: -40 }, pane, undefined).left).toBe(8);
  });

  test("줄여 띄운 프레임이면 배율과 왼쪽 여백을 건다", () => {
    expect(previewPlace(rect, pane, { width: 2000, height: 1500, scale: 0.5, left: 40 })).toEqual({ left: 90, top: 116, above: false });
  });
});

describe("frameLayout — 창과 문서 크기에서 프레임의 배치", () => {
  const pane = { width: 900, height: 700 };
  const at = (content: Partial<FrameContent>): FrameContent =>
    ({ width: 900, height: 700, viewportWidth: 900, viewportHeight: 700, locked: false, ...content });

  test("창에 맞는 문서와 아직 재지 못한 문서는 창 그대로 둔다", () => {
    expect(frameLayout(pane, undefined)).toBeUndefined();
    expect(frameLayout(pane, at({}))).toBeUndefined();
    expect(frameLayout(pane, at({ height: 12000 }))).toBeUndefined();
    expect(frameLayout({ width: 0, height: 0 }, at({ width: 2000, locked: true }))).toBeUndefined();
  });

  test("스크롤할 수 있는 문서는 폭이 넘쳐도 줄이지 않는다 — 프레임 안에서 가로로도 스크롤한다", () => {
    expect(frameLayout(pane, at({ width: 1787, height: 5000 }))).toBeUndefined();
  });

  test("스크롤이 잠긴 문서가 폭만 넘치면 폭에 맞춰 줄이고, 프레임 높이를 늘려 창을 채운다", () => {
    const layout = frameLayout(pane, at({ width: 1200, locked: true }))!;
    expect(layout.width).toBe(1200);
    expect(layout.scale).toBeCloseTo(0.75);
    expect(layout.height * layout.scale).toBeCloseTo(700);
    expect(layout.left).toBe(0);
  });

  test("스크롤이 잠긴 문서(슬라이드)는 통째로 보이게 줄이고 가운데에 둔다", () => {
    const slide = at({ width: 2000, height: 1500, locked: true });
    expect(frameLayout(pane, slide)).toEqual({ width: 2000, height: 1500, scale: 0.45, left: 0 });
    const wide = frameLayout({ width: 1100, height: 600 }, slide)!;
    expect(wide.scale).toBeCloseTo(0.4);
    expect(wide.left).toBeCloseTo((1100 - 2000 * 0.4) / 2);
    const tall = frameLayout(pane, at({ height: 1400, locked: true }))!;
    expect(tall).toMatchObject({ width: 900, height: 1400, scale: 0.5 });
    expect(tall.left).toBeCloseTo(225);
  });

  test("문서보다 큰 창에서는 줄이지 않는다", () => {
    expect(frameLayout({ width: 2400, height: 1800 }, at({ width: 2000, height: 1500, locked: true }))).toBeUndefined();
    expect(frameLayout({ width: 1300, height: 700 }, at({ width: 1200, locked: true }))).toBeUndefined();
  });

  test("끝없이 줄이지 않는다 — 폭을 터무니없이 알린 문서도 읽을 수 있는 배율에서 멈춘다", () => {
    expect(frameLayout(pane, at({ width: 19000, locked: true }))!.scale).toBe(0.1);
  });
});

describe("measuredAtPane — 줄이기 전의 창에서 잰 크기만 기준으로 삼는다", () => {
  const pane = { width: 900, height: 700 };
  const content = (viewportWidth: number, viewportHeight: number): FrameContent =>
    ({ width: 2000, height: 1500, viewportWidth, viewportHeight, locked: true });

  test("창과 같은 크기에서 잰 것만 받는다 (소수점 반올림은 봐준다)", () => {
    expect(measuredAtPane(content(900, 700), pane)).toBe(true);
    expect(measuredAtPane(content(901, 699), pane)).toBe(true);
    expect(measuredAtPane(content(2000, 1500), pane)).toBe(false);
    expect(measuredAtPane(content(900, 1556), pane)).toBe(false);
  });
});
