import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import type { GeneratedUIContent } from "../../../../shared/session/generated-ui.ts";
import { FRAME_CSP, FRAME_IMPORTS, FRAME_MESSAGE, exportDocument, finalDocument, previewCSS, previewDocument } from "./frame-document.ts";
import { FrameDriver } from "./frame-driver.ts";
import { THEME_TOKENS, composeThemeCSS } from "./theme.ts";

const content = (patch: Partial<GeneratedUIContent> = {}): GeneratedUIContent => ({
  placeholderMessages: [], css: "", cssComplete: false, html: "", htmlComplete: false,
  jsFunctions: "", jsFunctionsComplete: false, jsExpressions: [], jsExpressionsComplete: false, generating: true, ...patch,
});

const complete = (patch: Partial<GeneratedUIContent> = {}): GeneratedUIContent => content({
  css: ".a{}", cssComplete: true, html: "<p>x</p>", htmlComplete: true, jsFunctions: "function f(){}", jsFunctionsComplete: true,
  jsExpressions: ["f()", "g()"], jsExpressionsComplete: true, generating: false, ...patch,
});

function harness(): { driver: FrameDriver; posts: Record<string, unknown>[]; types: () => unknown[] } {
  const posts: Record<string, unknown>[] = [];
  const driver = new FrameDriver((message) => posts.push(message));
  return { driver, posts, types: () => posts.map((message) => message.type) };
}

describe("프레임 문서", () => {
  test("로더의 CSP 는 코드의 것과 같다", () => {
    const loader = readFileSync(join(import.meta.dir, "../../../app/public/genui-frame.html"), "utf8");
    const csp = /http-equiv="Content-Security-Policy" content="([^"]+)"/.exec(loader)?.[1];
    expect(csp).toBe(FRAME_CSP);
    expect(loader).toContain(`data.type !== "${FRAME_MESSAGE.document}"`);
    expect(loader).toContain(`type: "${FRAME_MESSAGE.loader}"`);
  });

  test("CSP 는 스크립트를 CDN 네 곳으로, 그림을 타일·Wikimedia 로 묶고 그 밖의 연결을 닫는다", () => {
    expect(FRAME_CSP).toContain("default-src 'none'");
    expect(FRAME_CSP).not.toContain("'self'");
    expect(FRAME_CSP).toContain("img-src data: blob: https://basemap.nationalmap.gov https://upload.wikimedia.org https://thumb.wikimedia.org");
    expect(/connect-src ([^;]+)/.exec(FRAME_CSP)?.[1]?.split(" ")).toEqual(
      ["https://cdnjs.cloudflare.com", "https://esm.sh", "https://cdn.jsdelivr.net", "https://unpkg.com"],
    );
  });

  test("임포트 맵은 판을 박는다", () => {
    for (const url of Object.values(FRAME_IMPORTS)) expect(url).toMatch(/^https:\/\/esm\.sh\/[a-z0-9.]+@\d+\.\d+\.\d+\/?$/);
    expect(Object.keys(FRAME_IMPORTS)).toEqual(["three", "three/", "gsap", "gsap/", "d3", "d3/", "chart.js", "chart.js/"]);
  });

  test("미리보기 문서에는 런타임·idiomorph·테마가 있고 임포트 맵은 없다", () => {
    const document = previewDocument(":root{--x:1}");
    expect(document).toContain("window.__genui");
    expect(document).toContain("var Idiomorph=");
    expect(document).toContain('<style id="genui-theme">:root{--x:1}</style>');
    expect(document).toContain('<style id="genui-css"></style>');
    expect(document).not.toContain("importmap");
  });

  test("최종 문서의 머리는 런타임 → 임포트 맵 → 애니메이터 → 테마 → css → 생성된 머리 순이다", () => {
    const document = finalDocument({ html: "<head><title>t</title></head><body><p>본문</p></body>", css: ".a{}", themeCSS: ":root{}" });
    const order = ["window.__genui", '<script type="importmap">', "window.createTripAnimator", 'id="genui-theme"', 'id="genui-css"', "<title>t</title>", "<p>본문</p>"]
      .map((marker) => document.indexOf(marker));
    expect(order.every((at) => at >= 0)).toBe(true);
    expect([...order].sort((a, b) => a - b)).toEqual(order);
  });

  test("머리가 없거나 속성이 붙어도 머리 안에 넣는다", () => {
    expect(finalDocument({ html: "<div>x</div>", css: "", themeCSS: "" })).toMatch(/^<!doctype html><head><meta charset="UTF-8"><script>/);
    const attributed = finalDocument({ html: '<HEAD lang="ko"></HEAD><p>y</p>', css: "", themeCSS: "" });
    expect(attributed.indexOf('<HEAD lang="ko">')).toBeLessThan(attributed.indexOf("window.__genui"));
    expect(finalDocument({ html: "<p>z</p>", css: "", themeCSS: "" })).not.toContain('id="genui-css"');
  });

  test("생성된 css·js 의 닫는 태그가 문서를 깨지 않는다", () => {
    const document = finalDocument({ html: "<p>x</p>", css: "a{content:'</style><script>alert(1)</script>'}", themeCSS: "" });
    expect(document).not.toContain("</style><script>alert(1)");
    const exported = exportDocument({ html: "<p>x</p>", css: "", themeCSS: "", jsFunctions: "var s = '</script>';", jsExpressions: ["go()"] });
    expect(exported).toContain("var s = '<\\/script>';");
    expect(exported.indexOf("var s =")).toBeLessThan(exported.indexOf("go()"));
    expect(exported).toContain("window.createTripAnimator");
    expect(exported).not.toContain("window.__genui");
  });

  test("미리보기 css 는 생성된 css 뒤에 html 의 닫힌 style 내용을 잇는다", () => {
    expect(previewCSS(".a{}", "")).toBe(".a{}");
    expect(previewCSS(".a{}", "<style>.b{}</style><style media='x'>.c{}</style>")).toBe(".a{}\n.b{}\n.c{}");
  });
});

describe("프레임 구동기", () => {
  test("프레임이 뜨기 전에는 아무것도 보내지 않는다", () => {
    const { driver, posts } = harness();
    driver.update(complete(), "theme");
    expect(posts).toEqual([]);
  });

  test("css 가 닫히기 전에는 프레임에 아무것도 가지 않는다", () => {
    const { driver, posts } = harness();
    driver.receive({ type: FRAME_MESSAGE.loader });
    driver.update(content({ css: ".a{", html: "" }), "theme");
    expect(posts).toEqual([]);
  });

  test("css 가 닫히면 미리보기 문서를 쓰고 준비된 뒤부터 본문을 고쳐 넣는다", () => {
    const { driver, posts, types } = harness();
    driver.receive({ type: FRAME_MESSAGE.loader });
    driver.update(content({ css: ".a{}", cssComplete: true, html: "<p>가" }), "theme");
    expect(types()).toEqual([FRAME_MESSAGE.document]);
    expect(String(posts[0]!.html)).toContain("var Idiomorph=");
    expect(driver.currentStage).toBe("preview");

    driver.update(content({ css: ".a{}", cssComplete: true, html: "<p>가나</p><div cla" }), "theme");
    expect(types()).toEqual([FRAME_MESSAGE.document]);
    driver.receive({ type: FRAME_MESSAGE.ready, kind: "preview" });
    expect(posts.at(-1)).toEqual({ type: FRAME_MESSAGE.preview, css: ".a{}", body: "<p>가나</p>" });

    driver.update(content({ css: ".a{}", cssComplete: true, html: "<p>가나</p><div cla" }), "theme");
    expect(posts).toHaveLength(2);
  });

  test("html 이 닫히면 최종 문서를 한 번 쓰고 함수는 한 번, 식은 온 차례대로 한 번씩 돌린다", () => {
    const { driver, posts, types } = harness();
    driver.receive({ type: FRAME_MESSAGE.loader });
    driver.update(content({ css: ".a{}", cssComplete: true, html: "<p>x</p>", htmlComplete: true, jsFunctions: "function f(){" }), "theme");
    expect(types()).toEqual([FRAME_MESSAGE.document]);
    expect(String(posts[0]!.html)).toContain('<script type="importmap">');
    expect(driver.currentStage).toBe("final");

    driver.receive({ type: FRAME_MESSAGE.ready, kind: "final" });
    expect(posts).toHaveLength(1);

    driver.update(complete({ jsExpressions: ["f()"], jsExpressionsComplete: false, generating: true }), "theme");
    expect(posts.slice(1)).toEqual([{ type: FRAME_MESSAGE.run, code: "function f(){}" }, { type: FRAME_MESSAGE.run, code: "f()" }]);
    expect(driver.isSettled).toBe(false);

    driver.update(complete(), "theme");
    expect(posts.slice(3)).toEqual([{ type: FRAME_MESSAGE.run, code: "g()" }]);
    expect(driver.isSettled).toBe(true);

    driver.update(complete(), "theme");
    expect(posts).toHaveLength(4);
  });

  test("미리보기에서 최종으로 넘어가면 지난 문서의 준비 신호를 믿지 않는다", () => {
    const { driver, posts } = harness();
    driver.receive({ type: FRAME_MESSAGE.loader });
    driver.update(content({ cssComplete: true, html: "<p>a" }), "theme");
    driver.receive({ type: FRAME_MESSAGE.ready, kind: "preview" });
    driver.update(complete(), "theme");
    expect(posts.at(-1)!.type).toBe(FRAME_MESSAGE.document);
    const before = posts.length;
    driver.receive({ type: FRAME_MESSAGE.ready, kind: "preview" });
    expect(posts).toHaveLength(before);
    driver.receive({ type: FRAME_MESSAGE.ready, kind: "final" });
    expect(posts.slice(before).map((message) => message.code)).toEqual(["function f(){}", "f()", "g()"]);
  });

  test("지난 대화의 화면은 한 번에 최종 문서로 되살아난다", () => {
    const { driver, types } = harness();
    driver.update(complete(), "theme");
    driver.receive({ type: FRAME_MESSAGE.loader });
    driver.receive({ type: FRAME_MESSAGE.ready, kind: "final" });
    expect(types()).toEqual([FRAME_MESSAGE.document, FRAME_MESSAGE.run, FRAME_MESSAGE.run, FRAME_MESSAGE.run]);
  });

  test("프레임이 다시 뜨면 처음부터 다시 보낸다", () => {
    const { driver, posts } = harness();
    driver.update(complete(), "theme");
    driver.receive({ type: FRAME_MESSAGE.loader });
    driver.receive({ type: FRAME_MESSAGE.ready, kind: "final" });
    const first = posts.length;
    driver.receive({ type: FRAME_MESSAGE.loader });
    driver.receive({ type: FRAME_MESSAGE.ready, kind: "final" });
    expect(posts.slice(first).map((message) => message.type)).toEqual([FRAME_MESSAGE.document, FRAME_MESSAGE.run, FRAME_MESSAGE.run, FRAME_MESSAGE.run]);
  });

  test("테마가 바뀌면 문서를 다시 쓰지 않고 스타일만 보낸다", () => {
    const { driver, posts } = harness();
    driver.update(complete(), "light");
    driver.receive({ type: FRAME_MESSAGE.loader });
    driver.receive({ type: FRAME_MESSAGE.ready, kind: "final" });
    const before = posts.length;
    driver.update(complete(), "dark");
    expect(posts.slice(before)).toEqual([{ type: FRAME_MESSAGE.theme, css: "dark" }]);
  });

  test("높이는 50~4000 으로 자르고 수가 아니면 버린다", () => {
    const { driver } = harness();
    expect(driver.receive({ type: FRAME_MESSAGE.resize, height: 12 })).toEqual({ kind: "resize", height: 50 });
    expect(driver.receive({ type: FRAME_MESSAGE.resize, height: 1e7 })).toEqual({ kind: "resize", height: 4000 });
    expect(driver.receive({ type: FRAME_MESSAGE.resize, height: "tall" })).toBeUndefined();
    expect(driver.receive({ type: FRAME_MESSAGE.resize, height: Number.POSITIVE_INFINITY })).toBeUndefined();
  });

  test("호스트 호출과 오류는 화면에 넘기고 모르는 메시지는 버린다", () => {
    const { driver, posts } = harness();
    expect(driver.receive({ type: FRAME_MESSAGE.call, id: "1:1", name: "sendPrompt", args: { text: "다음" } }))
      .toEqual({ kind: "call", id: "1:1", name: "sendPrompt", args: { text: "다음" } });
    expect(driver.receive({ type: FRAME_MESSAGE.call, id: 3, name: "x" })).toBeUndefined();
    expect(driver.receive({ type: FRAME_MESSAGE.error, message: "boom" })).toEqual({ kind: "error", message: "boom" });
    expect(driver.receive({ type: "something-else" })).toBeUndefined();
    expect(driver.receive("text")).toBeUndefined();
    driver.reply("1:1", { ok: false, error: "거절" });
    expect(posts).toEqual([{ type: FRAME_MESSAGE.reply, id: "1:1", ok: false, error: "거절" }]);
  });
});

describe("프레임 테마", () => {
  const colors = Object.fromEntries(Object.keys(THEME_TOKENS).map((name) => [name, "rgb(1, 2, 3)"]));

  test("다크 블록을 호스트의 모드에 맞춰 켜고 끈다", () => {
    const light = composeThemeCSS({ dark: false, colors });
    const dark = composeThemeCSS({ dark: true, colors });
    expect(light).not.toContain("prefers-color-scheme");
    expect(light).toContain("@media not all");
    expect(light).toContain("color-scheme: light;");
    expect(dark).toContain("@media all");
    expect(dark).toContain("color-scheme: dark;");
  });

  test("이 앱의 토큰 값이 원본 값 뒤에 와서 덮는다", () => {
    const css = composeThemeCSS({ dark: false, colors: { ...colors, "--color-text-primary": "color(srgb 0.04 0.04 0.04 / 0.9)" } });
    expect(css.lastIndexOf("--color-text-primary: color(srgb 0.04 0.04 0.04 / 0.9);")).toBeGreaterThan(css.indexOf("--color-text-primary: #1a1a1a;"));
    expect(css).toContain("svg .c-purple");
    expect(css).toContain("@keyframes fadeSlideIn");
  });

  test("모르는 변수와 색이 아닌 값은 넣지 않는다", () => {
    const css = composeThemeCSS({ dark: false, colors: { "--evil": "red", "--color-text-primary": "red; } body { display: none" } });
    expect(css).not.toContain("--evil");
    expect(css).not.toContain("display: none");
  });
});
